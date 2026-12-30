<script lang="ts">
    import { modalLifecycle } from "$lib/actions/modalLifecycle";
  import { createEventDispatcher, onDestroy, onMount } from "svelte";
  import { _ } from "svelte-i18n";
  import { ensureAndroidLanPermission } from "$lib/stores/transfer";
  import jsQR from "jsqr";
  import Icon from "$lib/components/Icon.svelte";
  import { isMobile } from "$lib/stores/mobile";
  import { sheetDragDismiss } from "$lib/actions/sheetDrag";

  const dispatch = createEventDispatcher<{ scan: string; close: void }>();

  let videoEl: HTMLVideoElement | null = null;
  let canvasEl: HTMLCanvasElement | null = null;
  let fileInputEl: HTMLInputElement | null = null;

  let stream: MediaStream | null = null;
  let rafId: number | null = null;
  let scanning = false;
  let cameraError: string | null = null;
  let photoError: string | null = null;
  let detected = false;

  // Prefer native BarcodeDetector when available (Android WebView / Chromium); fall back to jsQR (iOS / Desktop)
  let barcodeDetector: { detect: (source: ImageBitmapSource) => Promise<Array<{ rawValue: string }>> } | null = null;

  onMount(async () => {
    try {
      const win = window as unknown as {
        BarcodeDetector?: new (opts: { formats: string[] }) => {
          detect: (source: ImageBitmapSource) => Promise<Array<{ rawValue: string }>>;
        };
      };
      if (typeof win.BarcodeDetector === "function") {
        barcodeDetector = new win.BarcodeDetector({ formats: ["qr_code"] });
      }
    } catch {
      barcodeDetector = null;
    }
    await startCamera();
  });

  onDestroy(() => {
    stopCamera();
  });

  function close() {
    stopCamera();
    dispatch("close");
  }

  function handleKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") close();
  }

  function stopCamera() {
    scanning = false;
    if (rafId !== null) {
      cancelAnimationFrame(rafId);
      rafId = null;
    }
    if (stream) {
      for (const track of stream.getTracks()) {
        track.stop();
      }
      stream = null;
    }
    if (videoEl) {
      videoEl.srcObject = null;
    }
  }

  async function openCameraStream(): Promise<MediaStream> {
    const attempts: MediaStreamConstraints[] = [
      {
        video: {
          facingMode: { ideal: "environment" },
          width: { ideal: 1280 },
          height: { ideal: 720 },
        },
        audio: false,
      },
      {
        video: { facingMode: "environment" },
        audio: false,
      },
      {
        video: true,
        audio: false,
      },
    ];

    let lastErr: unknown;
    for (let i = 0; i < attempts.length; i++) {
      try {
        return await navigator.mediaDevices.getUserMedia(attempts[i]);
      } catch (err) {
        lastErr = err;
        const name = err instanceof Error ? err.name : "";
        if (name === "NotAllowedError" || name === "PermissionDeniedError") {
          throw err;
        }
        // Retry with looser constraints on OverconstrainedError / TypeError / NotFoundError
        if (i === attempts.length - 1) throw err;
      }
    }
    throw lastErr ?? new Error("Camera unavailable");
  }

  async function startCamera() {
    cameraError = null;
    if (!navigator.mediaDevices?.getUserMedia) {
      cameraError = $_("transfer.cameraUnavailable");
      return;
    }

    try {
      const granted = await ensureAndroidLanPermission("camera");
      if (!granted) {
        cameraError = $_("transfer.cameraDenied", {
          values: { error: "Camera permission denied — check Settings → Audion → Camera" },
        });
        return;
      }

      stream = await openCameraStream();

      if (!videoEl) {
        stopCamera();
        return;
      }

      videoEl.muted = true;
      videoEl.playsInline = true;
      videoEl.setAttribute("playsinline", "true");
      videoEl.setAttribute("webkit-playsinline", "true");
      videoEl.srcObject = stream;
      await videoEl.play();
      scanning = true;
      tickScan();
    } catch (err) {
      const name = err instanceof Error ? err.name : "";
      const msg = err instanceof Error ? err.message : String(err);
      if (name === "NotAllowedError" || name === "PermissionDeniedError") {
        cameraError = $_("transfer.cameraDenied", {
          values: { error: `${msg} — check Settings → Audion → Camera` },
        });
      } else {
        cameraError = $_("transfer.cameraDenied", { values: { error: msg } });
      }
    }
  }

  function emitResult(raw: string) {
    if (detected || !raw.trim()) return;
    detected = true;
    stopCamera();
    dispatch("scan", raw.trim());
  }

  async function tickScan() {
    if (!scanning || detected || !videoEl || !canvasEl) return;

    if (videoEl.readyState >= videoEl.HAVE_CURRENT_DATA && videoEl.videoWidth > 0) {
      try {
        if (barcodeDetector) {
          const results = await barcodeDetector.detect(videoEl);
          if (results.length > 0 && results[0].rawValue) {
            emitResult(results[0].rawValue);
            return;
          }
        } else {
          const width = videoEl.videoWidth;
          const height = videoEl.videoHeight;
          const scale = Math.min(1, 640 / Math.max(width, height));
          const cw = Math.max(1, Math.round(width * scale));
          const ch = Math.max(1, Math.round(height * scale));
          canvasEl.width = cw;
          canvasEl.height = ch;
          const ctx = canvasEl.getContext("2d", { willReadFrequently: true });
          if (ctx) {
            ctx.drawImage(videoEl, 0, 0, cw, ch);
            const imageData = ctx.getImageData(0, 0, cw, ch);
            const code = jsQR(imageData.data, imageData.width, imageData.height, {
              inversionAttempts: "dontInvert",
            });
            if (code?.data) {
              emitResult(code.data);
              return;
            }
          }
        }
      } catch {
        // Ignore single-frame decode failures and keep scanning
      }
    }

    if (scanning && !detected) {
      rafId = requestAnimationFrame(tickScan);
    }
  }

  function openPhotoPicker() {
    photoError = null;
    fileInputEl?.click();
  }

  async function handlePhotoSelected(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = "";
    if (!file || !canvasEl) return;

    photoError = null;
    try {
      const url = URL.createObjectURL(file);
      const img = new Image();
      await new Promise<void>((resolve, reject) => {
        img.onload = () => resolve();
        img.onerror = () => reject(new Error("Invalid image"));
        img.src = url;
      });
      URL.revokeObjectURL(url);

      const scale = Math.min(1, 1024 / Math.max(img.naturalWidth, img.naturalHeight));
      const cw = Math.max(1, Math.round(img.naturalWidth * scale));
      const ch = Math.max(1, Math.round(img.naturalHeight * scale));
      canvasEl.width = cw;
      canvasEl.height = ch;
      const ctx = canvasEl.getContext("2d", { willReadFrequently: true });
      if (!ctx) {
        photoError = $_("transfer.qrNotFound");
        return;
      }
      ctx.drawImage(img, 0, 0, cw, ch);
      const imageData = ctx.getImageData(0, 0, cw, ch);
      const code = jsQR(imageData.data, imageData.width, imageData.height, {
        inversionAttempts: "attemptBoth",
      });
      if (code?.data) {
        emitResult(code.data);
      } else {
        photoError = $_("transfer.qrNotFound");
      }
    } catch {
      photoError = $_("transfer.qrNotFound");
    }
  }
</script>

<svelte:window on:keydown={handleKeydown} />

<div
  class="qr-backdrop"
  class:mobile={$isMobile}
  role="presentation"
  on:click|self={close}
>
  <div
    class="qr-dialog"
    class:mobile={$isMobile}
    use:sheetDragDismiss={{ enabled: $isMobile, onClose: close }}
    role="dialog" use:modalLifecycle={{ trapFocus: true, restoreFocus: true }}
    aria-modal="true"
    aria-label={$_("transfer.scanQrTitle")}
  >
    <header class="qr-header">
      <div class="qr-title">
        <Icon name="qr-code" size={18} />
        <h3>{$_("transfer.scanQrTitle")}</h3>
      </div>
      <button class="icon-btn" on:click={close} aria-label={$_("transfer.close")}>
        <Icon name="x" size={18} />
      </button>
    </header>

    <div class="qr-body">
      <div class="viewfinder">
        <!-- playsinline + muted are required for inline camera preview on iOS WKWebView -->
        <video bind:this={videoEl} playsinline muted autoplay class:hidden={!!cameraError}></video>
        {#if !cameraError}
          <div class="reticle" aria-hidden="true"></div>
        {:else}
          <div class="camera-fallback">
            <Icon name="camera" size={28} />
            <p>{cameraError}</p>
          </div>
        {/if}
      </div>

      <canvas bind:this={canvasEl} class="sr-canvas" aria-hidden="true"></canvas>
      <input
        bind:this={fileInputEl}
        type="file"
        accept="image/*"
        class="sr-canvas"
        on:change={handlePhotoSelected}
      />

      {#if photoError}
        <p class="error-text">{photoError}</p>
      {/if}

      <p class="hint">{$_("transfer.scanQrHint")}</p>

      <div class="qr-actions">
        <button type="button" class="btn-secondary" on:click={openPhotoPicker}>
          {$_("transfer.scanFromPhoto")}
        </button>
        <button type="button" class="btn-secondary" on:click={close}>
          {$_("transfer.cancel")}
        </button>
      </div>
    </div>
  </div>
</div>

<style>
  .qr-backdrop {
    position: fixed;
    inset: 0;
    background: var(--backdrop-modal);
    backdrop-filter: var(--modal-backdrop-blur, blur(6px));
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: calc(var(--z-modal, 4000) + 1);
    padding: 16px;
  }

  .qr-backdrop.mobile {
    padding: 0;
    align-items: flex-end;
  }

  .qr-dialog {
    width: min(440px, 100%);
    background: var(--bg-elevated, #18181b);
    color: var(--text-primary, #f4f4f5);
    border: 1px solid var(--border-color, rgba(255, 255, 255, 0.14));
    border-radius: var(--radius-lg, 12px);
    overflow: hidden;
    box-shadow: 0 24px 60px rgba(0, 0, 0, 0.55);
  }

  .qr-dialog.mobile {
    width: 100%;
    max-height: 92dvh;
    border-radius: 24px 24px 0 0;
    padding-bottom: var(--safe-area-bottom, env(safe-area-inset-bottom, 12px));
  }

  .qr-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 12px 16px;
    border-bottom: 1px solid var(--border-color, rgba(255, 255, 255, 0.08));
  }

  .qr-title {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .qr-title h3 {
    margin: 0;
    font-size: 0.96rem;
    font-weight: 650;
  }

  .icon-btn {
    background: transparent;
    border: none;
    color: var(--text-secondary, #a1a1aa);
    cursor: pointer;
    padding: 6px;
    border-radius: 8px;
    min-width: 44px;
    min-height: 44px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }

  .qr-body {
    padding: 14px 16px 16px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .viewfinder {
    position: relative;
    width: 100%;
    aspect-ratio: 1 / 1;
    max-height: 55dvh;
    background: #09090b;
    border-radius: 12px;
    overflow: hidden;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  video {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  video.hidden {
    display: none;
  }

  .reticle {
    position: absolute;
    width: 64%;
    aspect-ratio: 1 / 1;
    border: 2px solid var(--accent-primary, #6C5CE7);
    border-radius: var(--radius-lg, 12px);
    box-shadow: 0 0 0 9999px rgba(0, 0, 0, 0.35);
    pointer-events: none;
  }

  .camera-fallback {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    padding: 20px;
    text-align: center;
    color: var(--text-secondary, #a1a1aa);
    font-size: 0.85rem;
  }

  .camera-fallback p {
    margin: 0;
  }

  .sr-canvas {
    display: none;
  }

  .hint {
    margin: 0;
    font-size: 0.82rem;
    color: var(--text-secondary, #a1a1aa);
    text-align: center;
  }

  .error-text {
    margin: 0;
    font-size: 0.82rem;
    color: #f87171;
    text-align: center;
  }

  .qr-actions {
    display: flex;
    gap: 8px;
  }

  .btn-secondary {
    flex: 1;
    min-height: 40px;
    border: none;
    border-radius: 8px;
    padding: 8px 14px;
    font-size: 0.84rem;
    font-weight: 600;
    background: rgba(255, 255, 255, 0.1);
    color: var(--text-primary, #fff);
    cursor: pointer;
  }
</style>
