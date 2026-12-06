<script lang="ts">
  import { tick, onDestroy } from "svelte";
  import { fade } from "svelte/transition";
  import { currentTrack, currentTime } from "$lib/stores/player";
  import { lyricsData, activeLine } from "$lib/stores/lyrics";
  import { albumPalette, meshColors } from "$lib/stores/palette";
  import { resolveTrackCover } from "$lib/stores/library";
  import { proxyFetchBytes, saveImageToGallery } from "$lib/api/tauri";
  import { addToast } from "$lib/stores/toast";
  import { isMobile, registerBackHandler } from "$lib/stores/mobile";
  import {
    modalBackdropTransition,
    responsiveModalInTransition,
    responsiveModalOutTransition,
  } from "$lib/motion";
  import Icon from "$lib/components/Icon.svelte";
  import { sheetDragDismiss } from "$lib/actions/sheetDrag";

  export let open: boolean = false;
  export let onClose: () => void = () => { open = false; };
  export let initialLineIndex: number = -1;

  type AspectRatio = "1:1" | "9:16";
  type CardTheme = "poster" | "vinyl" | "polaroid" | "swiss";

  const themes: { id: CardTheme; label: string; long: string }[] = [
    { id: "poster", label: "Poster", long: "Editorial Poster" },
    { id: "vinyl", label: "Vinyl", long: "Vinyl Sleeve" },
    { id: "polaroid", label: "Print", long: "Instant Print" },
    { id: "swiss", label: "Swiss", long: "Swiss Grid" },
  ];

  let aspectRatio: AspectRatio = "1:1";
  let theme: CardTheme = "poster";
  let selectedIndices: number[] = [];
  let canvas: HTMLCanvasElement;
  let linesListEl: HTMLDivElement | null = null;
  let isCopying = false;
  let isSaving = false;
  let wasOpen = false;

  $: lines = $lyricsData?.lines?.filter(l => l.text && l.text.trim().length > 0) || [];

  $: if (open && !wasOpen) {
    wasOpen = true;
    initSelection();
  } else if (!open && wasOpen) {
    wasOpen = false;
    selectedIndices = [];
  }

  $: if (open && lines.length > 0 && selectedIndices.length === 0) {
    initSelection();
  }

  function initSelection() {
    if (lines.length === 0) return;
    let target = -1;

    // 1. Explicit initialLineIndex passed as prop
    if (initialLineIndex >= 0 && initialLineIndex < lines.length) {
      target = initialLineIndex;
    }
    // 2. Active sung line from lyrics store
    else if ($activeLine >= 0 && $lyricsData?.lines) {
      const activeRaw = $lyricsData.lines[$activeLine];
      if (activeRaw) {
        const found = lines.findIndex(l => l === activeRaw || (l.time === activeRaw.time && l.text === activeRaw.text));
        if (found >= 0) {
          target = found;
        }
      }
    }

    // 3. Fallback based on current audio playback position
    if (target < 0) {
      const now = $currentTime;
      for (let i = lines.length - 1; i >= 0; i--) {
        if (lines[i].time <= now) {
          target = i;
          break;
        }
      }
    }

    if (target < 0 || target >= lines.length) {
      target = 0;
    }

    // Auto-select the currently active sung lyric line (and up to 2 subsequent lines if space permits)
    const count = Math.min(2, lines.length - target);
    selectedIndices = Array.from({ length: Math.max(1, count) }, (_, i) => target + i);
    renderCard();

    // Auto-scroll the lines selector to center the active sung line
    tick().then(() => {
      if (linesListEl) {
        const activeBtn = linesListEl.querySelector('.line-item.selected') as HTMLElement | null;
        if (activeBtn) {
          activeBtn.scrollIntoView({ block: 'center', behavior: 'smooth' });
        }
      }
    });
  }

  function toggleLine(index: number) {
    if (selectedIndices.includes(index)) {
      if (selectedIndices.length <= 1) {
        addToast("Select at least 1 lyric line", "warning");
        return;
      }
      selectedIndices = selectedIndices.filter(i => i !== index);
    } else {
      if (selectedIndices.length >= 5) {
        addToast("Maximum 5 lines per lyric card", "info");
        return;
      }
      selectedIndices = [...selectedIndices, index].sort((a, b) => a - b);
    }
    renderCard();
  }

  function setAspectRatio(ratio: AspectRatio) {
    if (aspectRatio === ratio) return;
    aspectRatio = ratio;
    renderCard();
  }

  function setTheme(t: CardTheme) {
    if (theme === t) return;
    theme = t;
    renderCard();
  }

  // Tauri serves local files from http(s)://asset.localhost/... (v2) or
  // asset://localhost/... — not tauri.localhost (that is the webview origin).
  function isTauriAssetUrl(src: string): boolean {
    return src.startsWith("asset:") || /\/\/(asset|tauri)\.localhost(?::\d+)?\//i.test(src);
  }

  function blobToDataUrl(blob: Blob): Promise<string> {
    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(reader.result as string);
      reader.onerror = () => reject(reader.error);
      reader.readAsDataURL(blob);
    });
  }

  async function loadImage(src: string): Promise<HTMLImageElement> {
    // Normalize covers to data: URLs where possible. Remote hosts go through
    // Rust (no CORS); asset-protocol files are fetched by the webview. A data:
    // URL never taints the canvas, so toBlob/toDataURL keep working when the
    // card is exported on Windows and on mobile.
    let finalSrc = src;
    if (src.startsWith("http") && !isTauriAssetUrl(src)) {
      try {
        const base64 = await proxyFetchBytes(src);
        const ext = src.split("?")[0].split(".").pop()?.toLowerCase();
        const mime = ext === "png" ? "image/png" : ext === "webp" ? "image/webp" : "image/jpeg";
        finalSrc = `data:${mime};base64,${base64}`;
      } catch (e) {
        console.warn("[LyricCard] Failed to proxy fetch cover:", e);
      }
    } else if (isTauriAssetUrl(src)) {
      try {
        const res = await fetch(src);
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        finalSrc = await blobToDataUrl(await res.blob());
      } catch (e) {
        // Fall back to the raw asset URL: preview still renders (raw asset
        // images load without CORS), only export would be blocked if tainted.
        console.warn("[LyricCard] Failed to inline asset cover:", e);
      }
    }
    return new Promise((resolve, reject) => {
      const img = new Image();
      img.onload = () => resolve(img);
      img.onerror = reject;
      img.src = finalSrc;
    });
  }

  function roundRect(
    ctx: CanvasRenderingContext2D,
    x: number,
    y: number,
    w: number,
    h: number,
    r: number
  ) {
    ctx.beginPath();
    ctx.moveTo(x + r, y);
    ctx.lineTo(x + w - r, y);
    ctx.quadraticCurveTo(x + w, y, x + w, y + r);
    ctx.lineTo(x + w, y + h - r);
    ctx.quadraticCurveTo(x + w, y + h, x + w - r, y + h);
    ctx.lineTo(x + r, y + h);
    ctx.quadraticCurveTo(x, y + h, x, y + h - r);
    ctx.lineTo(x, y + r);
    ctx.quadraticCurveTo(x, y, x + r, y);
    ctx.closePath();
  }

  const CARD_FONT = '"Inter", -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif';

  function getWrappedLines(ctx: CanvasRenderingContext2D, text: string, maxWidth: number): string[] {
    const words = text.split(/\s+/).filter(Boolean);
    if (words.length === 0) return [""];
    const result: string[] = [];
    let current = "";
    for (let n = 0; n < words.length; n++) {
      const testLine = current ? `${current} ${words[n]}` : words[n];
      if (ctx.measureText(testLine).width > maxWidth && current) {
        result.push(current);
        current = words[n];
      } else {
        current = testLine;
      }
    }
    if (current) result.push(current);
    return result;
  }

  function truncateText(ctx: CanvasRenderingContext2D, text: string, maxWidth: number): string {
    if (!text) return "";
    if (ctx.measureText(text).width <= maxWidth) return text;
    const ellipsis = "…";
    let low = 0;
    let high = text.length;
    while (low < high) {
      const mid = Math.ceil((low + high) / 2);
      const candidate = text.slice(0, mid).trimEnd() + ellipsis;
      if (ctx.measureText(candidate).width <= maxWidth) {
        low = mid;
      } else {
        high = mid - 1;
      }
    }
    return low > 0 ? text.slice(0, low).trimEnd() + ellipsis : ellipsis;
  }

  function formatDurationTag(sec: number | null | undefined): string {
    if (!sec || !Number.isFinite(sec) || sec <= 0) return "";
    const mins = Math.floor(sec / 60);
    const secs = Math.floor(sec % 60);
    return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
  }

  function fitLyricsLayout(
    ctx: CanvasRenderingContext2D,
    lyrics: string[],
    maxWidth: number,
    initialFontSize: number,
    maxHeight: number,
    minFontSize = 24,
    lineHeightRatio = 1.28,
    paragraphGapRatio = 0.28,
    fontWeight = 700
  ) {
    let fontSize = initialFontSize;
    while (fontSize >= minFontSize) {
      ctx.font = `${fontWeight} ${fontSize}px ${CARD_FONT}`;
      const lineHeight = fontSize * lineHeightRatio;
      const paragraphGap = fontSize * paragraphGapRatio;
      const blocks = lyrics.map((line) => getWrappedLines(ctx, line, maxWidth));
      const totalVisualLines = blocks.reduce((sum, b) => sum + b.length, 0);
      const totalHeight =
        totalVisualLines * lineHeight + Math.max(0, blocks.length - 1) * paragraphGap;
      if (totalHeight <= maxHeight || fontSize === minFontSize) {
        return { fontSize, lineHeight, paragraphGap, blocks, totalHeight };
      }
      fontSize -= 2;
    }
    return {
      fontSize: minFontSize,
      lineHeight: minFontSize * lineHeightRatio,
      paragraphGap: minFontSize * paragraphGapRatio,
      blocks: [lyrics],
      totalHeight: maxHeight,
    };
  }

  function hexToRgba(hex: string, alpha: number): string {
    if (!hex) return `rgba(63, 63, 70, ${alpha})`;
    if (hex.startsWith("rgb")) {
      return hex.replace("rgb(", "rgba(").replace(")", `, ${alpha})`);
    }
    const clean = hex.replace("#", "");
    if (clean.length === 6) {
      const r = parseInt(clean.substring(0, 2), 16);
      const g = parseInt(clean.substring(2, 4), 16);
      const b = parseInt(clean.substring(4, 6), 16);
      return `rgba(${r}, ${g}, ${b}, ${alpha})`;
    }
    return `rgba(63, 63, 70, ${alpha})`;
  }

  function extractColorsFromCover(img: HTMLImageElement): string[] {
    try {
      const off = document.createElement("canvas");
      off.width = 4;
      off.height = 4;
      const octx = off.getContext("2d");
      if (!octx) return [];
      octx.drawImage(img, 0, 0, 4, 4);
      const data = octx.getImageData(0, 0, 4, 4).data;
      const hexes: string[] = [];
      for (let i = 0; i < data.length; i += 16) {
        const r = data[i], g = data[i + 1], b = data[i + 2];
        hexes.push(`rgb(${r}, ${g}, ${b})`);
      }
      return hexes;
    } catch {
      return [];
    }
  }

  function getDynamicPalette(coverImg: HTMLImageElement | null): string[] {
    if ($meshColors && $meshColors.some(c => c && c !== "#0a0a0a")) {
      return $meshColors;
    }
    if ($albumPalette && $albumPalette.length > 0) {
      return $albumPalette.map(p => p.hex);
    }
    if (coverImg) {
      const sampled = extractColorsFromCover(coverImg);
      if (sampled.length > 0) return sampled;
    }
    return ["#27272a", "#3f3f46", "#52525b", "#18181b"];
  }

  let renderToken = 0;

  async function renderCard() {
    const token = ++renderToken;
    await tick();
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    // High-DPI canvas smoothing & rendering quality
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "high";

    // Canvas cannot use a webfont until it is loaded; without this the first
    // render after opening can fall back to a system font.
    try {
      await document.fonts?.ready;
    } catch {
      /* font loading unsupported */
    }

    const width = 1080;
    const height = aspectRatio === "1:1" ? 1080 : 1920;
    canvas.width = width;
    canvas.height = height;

    const track = $currentTrack;
    const title = track?.title || "Unknown Title";
    const artist = track?.artist || "Unknown Artist";
    const album = track?.album || "";
    const coverSrc = track ? resolveTrackCover(track) : null;

    let coverImg: HTMLImageElement | null = null;
    if (coverSrc) {
      try {
        coverImg = await loadImage(coverSrc);
      } catch (e) {
        coverImg = null;
      }
    }

    // A newer render started while the cover was loading (theme/ratio/line
    // toggled quickly) — discard this one so the canvas shows the last choice.
    if (token !== renderToken) return;

    const selectedLyrics = selectedIndices
      .map(i => lines[i]?.text)
      .filter(Boolean);
    const activeTimeTag = formatDurationTag(
      selectedIndices.length > 0 ? lines[selectedIndices[0]]?.time : $currentTime
    );

    if (theme === "vinyl") {
      drawVinylCard(ctx, width, height, title, artist, album, coverImg, selectedLyrics);
    } else if (theme === "polaroid") {
      drawPolaroidCard(ctx, width, height, title, artist, album, coverImg, selectedLyrics);
    } else if (theme === "swiss") {
      drawSwissCard(ctx, width, height, title, artist, album, coverImg, selectedLyrics, activeTimeTag);
    } else {
      drawPosterCard(ctx, width, height, title, artist, album, coverImg, selectedLyrics);
    }
  }

  function drawLyricsBlocks(
    ctx: CanvasRenderingContext2D,
    blocks: string[][],
    x: number,
    startY: number,
    lineHeight: number,
    paragraphGap: number
  ) {
    let cursorY = startY;
    for (let b = 0; b < blocks.length; b++) {
      for (const visualLine of blocks[b]) {
        ctx.fillText(visualLine, x, cursorY);
        cursorY += lineHeight;
      }
      if (b < blocks.length - 1) {
        cursorY += paragraphGap;
      }
    }
  }

  // ─────────────────────────────────────────────────────────────────────────
  // THEME 1: EDITORIAL POSTER (Full-bleed artwork fade + editorial quote)
  // ─────────────────────────────────────────────────────────────────────────
  function drawPosterCard(
    ctx: CanvasRenderingContext2D,
    width: number,
    height: number,
    title: string,
    artist: string,
    album: string,
    coverImg: HTMLImageElement | null,
    selectedLyrics: string[]
  ) {
    const isStory = height > width;
    const palette = getDynamicPalette(coverImg);
    const accent = palette[0] || "#1db954";

    ctx.fillStyle = "#090a0e";
    ctx.fillRect(0, 0, width, height);

    if (coverImg) {
      // Soft atmospheric artwork bleed across the full frame
      ctx.save();
      const bgScale = Math.max(width / coverImg.width, height / coverImg.height) * 1.1;
      const bsw = coverImg.width * bgScale;
      const bsh = coverImg.height * bgScale;
      ctx.filter = "blur(68px) brightness(0.42) saturate(1.45)";
      ctx.drawImage(coverImg, (width - bsw) / 2, (height - bsh) / 2, bsw, bsh);
      ctx.restore();
    } else {
      const grad = ctx.createLinearGradient(0, 0, width, height);
      grad.addColorStop(0, hexToRgba(accent, 0.35));
      grad.addColorStop(1, "#090a0e");
      ctx.fillStyle = grad;
      ctx.fillRect(0, 0, width, height);
    }

    // Deep vertical scrim so text sits in dark contrast
    const scrim = ctx.createLinearGradient(0, 0, 0, height);
    scrim.addColorStop(0, "rgba(8, 9, 13, 0.38)");
    scrim.addColorStop(isStory ? 0.48 : 0.35, "rgba(8, 9, 13, 0.72)");
    scrim.addColorStop(1, "rgba(6, 7, 10, 0.94)");
    ctx.fillStyle = scrim;
    ctx.fillRect(0, 0, width, height);

    const marginX = 88;
    const contentW = width - marginX * 2;
    const totalLines = selectedLyrics.length;

    if (isStory) {
      // 9:16 Portrait Poster: large centered cover showcase in upper frame + rule + big quote
      const artSize = 600;
      const artX = (width - artSize) / 2;
      const artY = 128;

      ctx.save();
      ctx.shadowColor = "rgba(0, 0, 0, 0.65)";
      ctx.shadowBlur = 64;
      ctx.shadowOffsetY = 24;
      roundRect(ctx, artX, artY, artSize, artSize, 26);
      ctx.fillStyle = "#14161d";
      ctx.fill();
      if (coverImg) {
        roundRect(ctx, artX, artY, artSize, artSize, 26);
        ctx.clip();
        ctx.drawImage(coverImg, artX, artY, artSize, artSize);
      }
      ctx.restore();

      ctx.save();
      roundRect(ctx, artX, artY, artSize, artSize, 26);
      ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
      ctx.lineWidth = 2;
      ctx.stroke();
      ctx.restore();

      // Divider rule & Track Header
      const headerY = artY + artSize + 72;
      ctx.textAlign = "left";
      ctx.fillStyle = "rgba(255, 255, 255, 0.62)";
      ctx.font = `600 26px ${CARD_FONT}`;
      const kicker = truncateText(ctx, (album ? `${artist} — ${album}` : artist).toUpperCase(), contentW);
      ctx.fillText(kicker, marginX, headerY);

      ctx.fillStyle = "#ffffff";
      ctx.font = `800 48px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, title, contentW), marginX, headerY + 56);

      ctx.strokeStyle = "rgba(255, 255, 255, 0.18)";
      ctx.lineWidth = 2;
      ctx.beginPath();
      ctx.moveTo(marginX, headerY + 86);
      ctx.lineTo(width - marginX, headerY + 86);
      ctx.stroke();

      // Generous Lyrics Zone
      const lyricsTop = headerY + 122;
      const footerY = height - 88;
      const maxLyricsH = footerY - 86 - lyricsTop;
      const targetSize = totalLines <= 2 ? 64 : totalLines <= 3 ? 54 : 46;
      const layout = fitLyricsLayout(ctx, selectedLyrics, contentW, targetSize, maxLyricsH, 28, 1.25, 0.26, 700);

      const cursorY = lyricsTop + Math.max(0, (maxLyricsH - layout.totalHeight) / 2) + layout.fontSize * 0.85;
      ctx.fillStyle = "#ffffff";
      ctx.font = `700 ${layout.fontSize}px ${CARD_FONT}`;
      ctx.textAlign = "left";
      drawLyricsBlocks(ctx, layout.blocks, marginX, cursorY, layout.lineHeight, layout.paragraphGap);

      // Footer bar
      ctx.fillStyle = "rgba(255, 255, 255, 0.45)";
      ctx.font = `700 22px ${CARD_FONT}`;
      ctx.fillText("AUDION", marginX, footerY);
      ctx.textAlign = "right";
      ctx.fillStyle = hexToRgba(accent, 0.9);
      ctx.fillText("LYRIC POSTER", width - marginX, footerY);
    } else {
      // 1:1 Square Poster: sharp album cover top-left alongside editorial title block, rule, large lyrics
      const artSize = 188;
      const artY = 92;

      ctx.save();
      ctx.shadowColor = "rgba(0, 0, 0, 0.55)";
      ctx.shadowBlur = 32;
      ctx.shadowOffsetY = 12;
      roundRect(ctx, marginX, artY, artSize, artSize, 18);
      ctx.fillStyle = "#181a22";
      ctx.fill();
      if (coverImg) {
        roundRect(ctx, marginX, artY, artSize, artSize, 18);
        ctx.clip();
        ctx.drawImage(coverImg, marginX, artY, artSize, artSize);
      }
      ctx.restore();

      const metaX = marginX + artSize + 36;
      const metaMaxW = width - marginX - metaX;
      ctx.textAlign = "left";
      ctx.fillStyle = "rgba(255, 255, 255, 0.62)";
      ctx.font = `600 24px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, artist.toUpperCase(), metaMaxW), metaX, artY + 62);

      ctx.fillStyle = "#ffffff";
      ctx.font = `800 42px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, title, metaMaxW), metaX, artY + 114);

      if (album) {
        ctx.fillStyle = "rgba(255, 255, 255, 0.52)";
        ctx.font = `500 24px ${CARD_FONT}`;
        ctx.fillText(truncateText(ctx, album, metaMaxW), metaX, artY + 154);
      }

      const ruleY = artY + artSize + 44;
      ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
      ctx.lineWidth = 2;
      ctx.beginPath();
      ctx.moveTo(marginX, ruleY);
      ctx.lineTo(width - marginX, ruleY);
      ctx.stroke();

      const lyricsTop = ruleY + 34;
      const footerY = height - 64;
      const maxLyricsH = footerY - 56 - lyricsTop;
      const targetSize = totalLines <= 2 ? 56 : totalLines <= 3 ? 46 : 40;
      const layout = fitLyricsLayout(ctx, selectedLyrics, contentW, targetSize, maxLyricsH, 24, 1.24, 0.25, 700);
      const cursorY = lyricsTop + Math.max(0, (maxLyricsH - layout.totalHeight) / 2) + layout.fontSize * 0.85;

      ctx.fillStyle = "#ffffff";
      ctx.font = `700 ${layout.fontSize}px ${CARD_FONT}`;
      drawLyricsBlocks(ctx, layout.blocks, marginX, cursorY, layout.lineHeight, layout.paragraphGap);

      ctx.fillStyle = "rgba(255, 255, 255, 0.5)";
      ctx.font = `700 21px ${CARD_FONT}`;
      ctx.fillText("AUDION", marginX, footerY);
      ctx.textAlign = "right";
      ctx.fillStyle = "rgba(255, 255, 255, 0.35)";
      ctx.fillText(`${selectedLyrics.length} LINES`, width - marginX, footerY);
    }
  }

  // ─────────────────────────────────────────────────────────────────────────
  // THEME 2: VINYL SLEEVE (Classic vinyl disc + jacket assembly)
  // ─────────────────────────────────────────────────────────────────────────
  function drawVinylCard(
    ctx: CanvasRenderingContext2D,
    width: number,
    height: number,
    title: string,
    artist: string,
    album: string,
    coverImg: HTMLImageElement | null,
    selectedLyrics: string[]
  ) {
    const isSquare = height === 1080;

    const bgGrad = ctx.createLinearGradient(0, 0, 0, height);
    bgGrad.addColorStop(0, "#121318");
    bgGrad.addColorStop(0.5, "#0b0c10");
    bgGrad.addColorStop(1, "#18161f");
    ctx.fillStyle = bgGrad;
    ctx.fillRect(0, 0, width, height);

    const lightGrad = ctx.createRadialGradient(width * 0.5, 0, 50, width * 0.5, 0, width * 0.85);
    lightGrad.addColorStop(0, "rgba(255, 230, 200, 0.14)");
    lightGrad.addColorStop(1, "rgba(0, 0, 0, 0)");
    ctx.fillStyle = lightGrad;
    ctx.fillRect(0, 0, width, height);

    // ── Vinyl + Sleeve Assembly ──
    const jacketSize = isSquare ? 300 : 440;
    const vinylRadius = jacketSize * 0.48;
    const totalAssemblyWidth = jacketSize * 0.85 + vinylRadius;
    const jacketX = (width - totalAssemblyWidth) / 2;
    const jacketY = isSquare ? 90 : 170;

    const vinylCenterX = jacketX + jacketSize * 0.85;
    const vinylCenterY = jacketY + jacketSize / 2;

    ctx.save();
    ctx.beginPath();
    ctx.arc(vinylCenterX, vinylCenterY, vinylRadius, 0, Math.PI * 2);
    ctx.fillStyle = "#111113";
    ctx.fill();

    for (let r = vinylRadius * 0.55; r < vinylRadius * 0.95; r += 7) {
      ctx.beginPath();
      ctx.arc(vinylCenterX, vinylCenterY, r, 0, Math.PI * 2);
      ctx.strokeStyle = "rgba(255, 255, 255, 0.05)";
      ctx.lineWidth = 1.2;
      ctx.stroke();
    }

    const glareGrad = ctx.createLinearGradient(
      vinylCenterX - vinylRadius, vinylCenterY - vinylRadius,
      vinylCenterX + vinylRadius, vinylCenterY + vinylRadius
    );
    glareGrad.addColorStop(0, "rgba(255, 255, 255, 0.12)");
    glareGrad.addColorStop(0.5, "rgba(255, 255, 255, 0)");
    glareGrad.addColorStop(1, "rgba(255, 255, 255, 0.12)");
    ctx.fillStyle = glareGrad;
    ctx.beginPath();
    ctx.arc(vinylCenterX, vinylCenterY, vinylRadius, 0, Math.PI * 2);
    ctx.fill();

    const labelRadius = vinylRadius * 0.36;
    ctx.save();
    ctx.beginPath();
    ctx.arc(vinylCenterX, vinylCenterY, labelRadius, 0, Math.PI * 2);
    ctx.clip();
    if (coverImg) {
      ctx.drawImage(
        coverImg,
        vinylCenterX - labelRadius, vinylCenterY - labelRadius,
        labelRadius * 2, labelRadius * 2
      );
    } else {
      ctx.fillStyle = "#d9383a";
      ctx.fill();
    }
    ctx.restore();

    ctx.beginPath();
    ctx.arc(vinylCenterX, vinylCenterY, 8, 0, Math.PI * 2);
    ctx.fillStyle = "#000000";
    ctx.fill();
    ctx.restore();

    // Album Jacket (Sleeve) on Top
    ctx.save();
    ctx.shadowColor = "rgba(0, 0, 0, 0.75)";
    ctx.shadowBlur = 40;
    ctx.shadowOffsetX = -10;
    ctx.shadowOffsetY = 15;
    roundRect(ctx, jacketX, jacketY, jacketSize, jacketSize, 12);
    ctx.fillStyle = "#1b1c22";
    ctx.fill();
    if (coverImg) {
      roundRect(ctx, jacketX, jacketY, jacketSize, jacketSize, 12);
      ctx.clip();
      ctx.drawImage(coverImg, jacketX, jacketY, jacketSize, jacketSize);
    }
    ctx.restore();

    ctx.save();
    roundRect(ctx, jacketX, jacketY, jacketSize, jacketSize, 12);
    ctx.strokeStyle = "rgba(255, 255, 255, 0.15)";
    ctx.lineWidth = 2;
    ctx.stroke();
    ctx.restore();

    const metaMaxW = width - 160;
    const metaY = jacketY + jacketSize + (isSquare ? 58 : 82);
    ctx.textAlign = "center";
    ctx.fillStyle = "#ffffff";
    ctx.font = `700 ${isSquare ? 38 : 44}px ${CARD_FONT}`;
    ctx.fillText(truncateText(ctx, title, metaMaxW), width / 2, metaY);

    ctx.fillStyle = "rgba(255, 255, 255, 0.7)";
    ctx.font = `500 ${isSquare ? 26 : 30}px ${CARD_FONT}`;
    ctx.fillText(truncateText(ctx, album ? `${artist} · ${album}` : artist, metaMaxW), width / 2, metaY + (isSquare ? 42 : 48));

    const lyricsAreaTop = metaY + (isSquare ? 84 : 118);
    const watermarkY = height - (isSquare ? 48 : 96);
    const lyricsAreaBottom = watermarkY - 48;
    const maxLyricsHeight = Math.max(100, lyricsAreaBottom - lyricsAreaTop);
    const maxLyricsWidth = width - 180;
    const totalLines = selectedLyrics.length;
    const targetFontSize = isSquare
      ? (totalLines <= 2 ? 46 : totalLines <= 3 ? 38 : 32)
      : (totalLines <= 2 ? 60 : totalLines <= 3 ? 50 : 42);

    const layout = fitLyricsLayout(ctx, selectedLyrics, maxLyricsWidth, targetFontSize, maxLyricsHeight, 24);
    const cursorY =
      lyricsAreaTop + Math.max(0, (maxLyricsHeight - layout.totalHeight) / 2) + layout.fontSize * 0.85;

    ctx.textAlign = "center";
    ctx.fillStyle = "#ffffff";
    ctx.font = `700 ${layout.fontSize}px ${CARD_FONT}`;
    drawLyricsBlocks(ctx, layout.blocks, width / 2, cursorY, layout.lineHeight, layout.paragraphGap);

    ctx.fillStyle = "rgba(255, 255, 255, 0.56)";
    ctx.font = `700 22px ${CARD_FONT}`;
    ctx.textAlign = "center";
    ctx.fillText("AUDION", width / 2, watermarkY);
  }

  // ─────────────────────────────────────────────────────────────────────────
  // THEME 3: INSTANT PRINT / POLAROID (Warm ivory archival print contrast)
  // ─────────────────────────────────────────────────────────────────────────
  function drawPolaroidCard(
    ctx: CanvasRenderingContext2D,
    width: number,
    height: number,
    title: string,
    artist: string,
    album: string,
    coverImg: HTMLImageElement | null,
    selectedLyrics: string[]
  ) {
    const isStory = height > width;
    const palette = getDynamicPalette(coverImg);

    // Rich dark studio matte backdrop with whisper of cover hue
    ctx.fillStyle = "#111114";
    ctx.fillRect(0, 0, width, height);
    if (coverImg) {
      ctx.save();
      const s = Math.max(width / coverImg.width, height / coverImg.height) * 1.15;
      ctx.filter = "blur(90px) brightness(0.22) saturate(1.1)";
      ctx.drawImage(coverImg, (width - coverImg.width * s) / 2, (height - coverImg.height * s) / 2, coverImg.width * s, coverImg.height * s);
      ctx.restore();
    }

    if (isStory) {
      // 9:16 Story: tactile tilted Polaroid instant print at top + crisp gallery caption & warm paper lyrics block below
      const frameW = 620;
      const pad = 34;
      const artSize = frameW - pad * 2;
      const frameH = artSize + pad + 148;
      const cx = width / 2;
      const cy = 120 + frameH / 2;

      ctx.save();
      ctx.translate(cx, cy);
      ctx.rotate(-0.032); // subtle -1.8deg tactile tilt

      ctx.shadowColor = "rgba(0, 0, 0, 0.65)";
      ctx.shadowBlur = 48;
      ctx.shadowOffsetY = 22;
      roundRect(ctx, -frameW / 2, -frameH / 2, frameW, frameH, 8);
      ctx.fillStyle = "#f4f1ea";
      ctx.fill();
      ctx.restore();

      ctx.save();
      ctx.translate(cx, cy);
      ctx.rotate(-0.032);
      const ax = -frameW / 2 + pad;
      const ay = -frameH / 2 + pad;
      if (coverImg) {
        ctx.drawImage(coverImg, ax, ay, artSize, artSize);
      } else {
        ctx.fillStyle = hexToRgba(palette[0] || "#3f3f46", 1);
        ctx.fillRect(ax, ay, artSize, artSize);
      }

      ctx.textAlign = "left";
      ctx.fillStyle = "#18181b";
      ctx.font = `700 32px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, title, artSize), ax, ay + artSize + 64);

      ctx.fillStyle = "#52525b";
      ctx.font = `500 24px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, artist, artSize), ax, ay + artSize + 102);
      ctx.restore();

      // Lyrics rendered directly on the dark studio gallery mat underneath
      const marginX = 96;
      const contentW = width - marginX * 2;
      const lyricsTop = 120 + frameH + 86;
      const footerY = height - 88;
      const maxLyricsH = footerY - 82 - lyricsTop;
      const targetSize = selectedLyrics.length <= 2 ? 56 : selectedLyrics.length <= 3 ? 48 : 40;
      const layout = fitLyricsLayout(ctx, selectedLyrics, contentW, targetSize, maxLyricsH, 26, 1.32, 0.28, 600);
      const cursorY = lyricsTop + Math.max(0, (maxLyricsH - layout.totalHeight) / 2) + layout.fontSize * 0.85;

      ctx.textAlign = "center";
      ctx.fillStyle = "#f4f1ea";
      ctx.font = `600 ${layout.fontSize}px ${CARD_FONT}`;
      drawLyricsBlocks(ctx, layout.blocks, width / 2, cursorY, layout.lineHeight, layout.paragraphGap);

      ctx.fillStyle = "rgba(244, 241, 234, 0.5)";
      ctx.font = `700 22px ${CARD_FONT}`;
      ctx.fillText("AUDION", width / 2, footerY);
    } else {
      // 1:1 Square: Full archival warm paper card inside studio matte
      const cardX = 84;
      const cardY = 84;
      const cardW = width - cardX * 2;
      const cardH = height - cardY * 2;

      ctx.save();
      ctx.shadowColor = "rgba(0, 0, 0, 0.55)";
      ctx.shadowBlur = 44;
      ctx.shadowOffsetY = 18;
      roundRect(ctx, cardX, cardY, cardW, cardH, 10);
      ctx.fillStyle = "#f4f1ea";
      ctx.fill();
      ctx.restore();

      const innerX = cardX + 52;
      const innerW = cardW - 104;
      const artSize = 136;
      const topY = cardY + 52;

      ctx.save();
      roundRect(ctx, innerX, topY, artSize, artSize, 6);
      ctx.fillStyle = "#e4e0d8";
      ctx.fill();
      if (coverImg) {
        roundRect(ctx, innerX, topY, artSize, artSize, 6);
        ctx.clip();
        ctx.drawImage(coverImg, innerX, topY, artSize, artSize);
      }
      ctx.restore();

      const metaX = innerX + artSize + 28;
      const metaW = innerX + innerW - metaX;
      ctx.textAlign = "left";
      ctx.fillStyle = "#18181b";
      ctx.font = `700 34px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, title, metaW), metaX, topY + 56);

      ctx.fillStyle = "#52525b";
      ctx.font = `500 24px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, album ? `${artist} · ${album}` : artist, metaW), metaX, topY + 96);

      ctx.strokeStyle = "rgba(24, 24, 27, 0.14)";
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.moveTo(innerX, topY + artSize + 36);
      ctx.lineTo(innerX + innerW, topY + artSize + 36);
      ctx.stroke();

      const lyricsTop = topY + artSize + 68;
      const footerY = cardY + cardH - 44;
      const maxLyricsH = footerY - 52 - lyricsTop;
      const targetSize = selectedLyrics.length <= 2 ? 48 : selectedLyrics.length <= 3 ? 40 : 34;
      const layout = fitLyricsLayout(ctx, selectedLyrics, innerW, targetSize, maxLyricsH, 24, 1.3, 0.26, 700);
      const cursorY = lyricsTop + Math.max(0, (maxLyricsH - layout.totalHeight) / 2) + layout.fontSize * 0.85;

      ctx.fillStyle = "#18181b";
      ctx.font = `700 ${layout.fontSize}px ${CARD_FONT}`;
      drawLyricsBlocks(ctx, layout.blocks, innerX, cursorY, layout.lineHeight, layout.paragraphGap);

      ctx.fillStyle = "rgba(24, 24, 27, 0.45)";
      ctx.font = `700 20px ${CARD_FONT}`;
      ctx.fillText("AUDION", innerX, footerY);
      ctx.textAlign = "right";
      ctx.fillText("ARCHIVE PRINT", innerX + innerW, footerY);
    }
  }

  // ─────────────────────────────────────────────────────────────────────────
  // THEME 4: SWISS GRID (Bold architectural typography + album accent stripe)
  // ─────────────────────────────────────────────────────────────────────────
  function drawSwissCard(
    ctx: CanvasRenderingContext2D,
    width: number,
    height: number,
    title: string,
    artist: string,
    album: string,
    coverImg: HTMLImageElement | null,
    selectedLyrics: string[],
    timeTag: string
  ) {
    const isStory = height > width;
    const palette = getDynamicPalette(coverImg);
    const accent = palette[0] || "#1db954";

    ctx.fillStyle = "#0b0c10";
    ctx.fillRect(0, 0, width, height);

    const padX = 76;
    const innerW = width - padX * 2;
    const topY = isStory ? 110 : 72;
    const bottomY = height - (isStory ? 96 : 64);

    // Top structural accent bar + index header
    ctx.fillStyle = accent;
    ctx.fillRect(padX, topY, 96, 8);

    ctx.textAlign = "left";
    ctx.fillStyle = "rgba(255, 255, 255, 0.56)";
    ctx.font = `600 21px ui-monospace, SFMono-Regular, Menlo, monospace`;
    ctx.fillText(timeTag ? `NO. ${timeTag}` : "LYRIC EXCERPT", padX + 116, topY + 12);

    ctx.textAlign = "right";
    ctx.fillStyle = "rgba(255, 255, 255, 0.56)";
    ctx.fillText("AUDION", width - padX, topY + 12);

    const topRuleY = topY + 42;
    ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.moveTo(padX, topRuleY);
    ctx.lineTo(width - padX, topRuleY);
    ctx.stroke();

    // Footer Metadata Dock height
    const thumbSize = isStory ? 112 : 84;
    const footerBoxH = thumbSize + 36;
    const bottomRuleY = bottomY - footerBoxH;

    // Massive Display Typography Lyrics Region filling the middle frame
    const lyricsTop = topRuleY + 44;
    const lyricsBottom = bottomRuleY - 40;
    const maxLyricsH = lyricsBottom - lyricsTop;
    const totalLines = selectedLyrics.length;
    const targetSize = isStory
      ? (totalLines <= 2 ? 84 : totalLines <= 3 ? 72 : 58)
      : (totalLines <= 2 ? 66 : totalLines <= 3 ? 54 : 44);

    const layout = fitLyricsLayout(ctx, selectedLyrics, innerW, targetSize, maxLyricsH, 26, 1.15, 0.24, 800);
    const cursorY = lyricsTop + Math.max(0, (maxLyricsH - layout.totalHeight) / 2) + layout.fontSize * 0.84;

    ctx.textAlign = "left";
    ctx.fillStyle = "#ffffff";
    ctx.font = `800 ${layout.fontSize}px ${CARD_FONT}`;
    drawLyricsBlocks(ctx, layout.blocks, padX, cursorY, layout.lineHeight, layout.paragraphGap);

    // Bottom Architectural Rule + Compact Cover Colophon
    ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.moveTo(padX, bottomRuleY);
    ctx.lineTo(width - padX, bottomRuleY);
    ctx.stroke();

    const thumbY = bottomRuleY + 28;
    ctx.save();
    roundRect(ctx, padX, thumbY, thumbSize, thumbSize, 6);
    ctx.fillStyle = "#181a20";
    ctx.fill();
    if (coverImg) {
      roundRect(ctx, padX, thumbY, thumbSize, thumbSize, 6);
      ctx.clip();
      ctx.drawImage(coverImg, padX, thumbY, thumbSize, thumbSize);
    }
    ctx.restore();

    const colX = padX + thumbSize + 24;
    const colW = width - padX - colX;
    ctx.textAlign = "left";
    ctx.fillStyle = "#ffffff";
    ctx.font = `700 ${isStory ? 34 : 30}px ${CARD_FONT}`;
    ctx.fillText(truncateText(ctx, title, colW), colX, thumbY + (isStory ? 44 : 36));

    ctx.fillStyle = "rgba(255, 255, 255, 0.65)";
    ctx.font = `500 ${isStory ? 25 : 22}px ${CARD_FONT}`;
    ctx.fillText(truncateText(ctx, album ? `${artist} · ${album}` : artist, colW), colX, thumbY + (isStory ? 84 : 68));
  }

  async function getCanvasBlob(): Promise<Blob | null> {
    if (!canvas) return null;
    return new Promise((resolve) => {
      canvas.toBlob((blob) => resolve(blob), "image/png");
    });
  }

  async function copyToClipboard() {
    if (isCopying) return;
    isCopying = true;
    try {
      const blob = await getCanvasBlob();
      if (!blob) throw new Error("Canvas render failed");

      if (navigator.clipboard && (window as any).ClipboardItem) {
        await navigator.clipboard.write([
          new (window as any).ClipboardItem({ "image/png": blob })
        ]);
        addToast("Lyric card copied to clipboard!", "success");
      } else {
        // Fallback: download
        await saveImage();
      }
    } catch (err) {
      console.error("[LyricCard] Clipboard copy failed:", err);
      // Image clipboard writes are unsupported on some WebViews (Android),
      // so save to the gallery instead of failing outright.
      await saveImage();
    } finally {
      isCopying = false;
    }
  }

  async function saveImage() {
    if (isSaving || !canvas) return;
    isSaving = true;
    try {
      const dataUrl = canvas.toDataURL("image/png");
      const base64Data = dataUrl.split(",")[1];
      const track = $currentTrack;
      const cleanTitle = (track?.title || "Lyrics").replace(/[\\/:*?"<>|]/g, "_");
      const cleanArtist = (track?.artist || "Audion").replace(/[\\/:*?"<>|]/g, "_");
      const fileName = `${cleanArtist} - ${cleanTitle} (Lyrics).png`;

      try {
        await saveImageToGallery(base64Data, fileName);
        addToast("Lyric card saved to gallery!", "success");
      } catch (err) {
        console.warn("[LyricCard] Gallery save failed, falling back to download:", err);
        const link = document.createElement("a");
        link.download = fileName;
        link.href = dataUrl;
        document.body.appendChild(link);
        link.click();
        link.remove();
        addToast("Lyric card downloaded!", "success");
      }
    } catch (err) {
      console.error("[LyricCard] Image export failed:", err);
      addToast("Failed to export lyric card", "error");
    } finally {
      isSaving = false;
    }
  }

  async function nativeShare() {
    try {
      const blob = await getCanvasBlob();
      if (!blob) return;
      const file = new File([blob], "Audion_Lyrics.png", { type: "image/png" });

      if (navigator.canShare && navigator.canShare({ files: [file] })) {
        await navigator.share({
          files: [file],
          title: `${$currentTrack?.title} Lyrics`,
          text: `Check out these lyrics on Audion`,
        });
      } else {
        await copyToClipboard();
      }
    } catch (err) {
      console.warn("[LyricCard] Native share aborted or failed:", err);
    }
  }

  $: if (open) {
    tick().then(() => renderCard());
  }

  let unregisterBackHandler: (() => void) | null = null;

  $: if (open) {
    if (!unregisterBackHandler) {
      unregisterBackHandler = registerBackHandler(() => {
        onClose();
        return true;
      });
    }
  } else if (unregisterBackHandler) {
    unregisterBackHandler();
    unregisterBackHandler = null;
  }

  onDestroy(() => {
    if (unregisterBackHandler) {
      unregisterBackHandler();
      unregisterBackHandler = null;
    }
  });

  function handleWindowKeydown(e: KeyboardEvent) {
    if (open && e.key === "Escape") {
      e.preventDefault();
      onClose();
    }
  }
</script>

<svelte:window on:keydown={handleWindowKeydown} />

{#if open}
  <div
    class="lyric-card-overlay"
    class:mobile-menu-backdrop={$isMobile}
    transition:modalBackdropTransition
    role="presentation"
    on:click|self={onClose}
  >
    <div
      class="lyric-card-modal"
      class:mobile-menu-sheet={$isMobile}
      use:sheetDragDismiss={{ enabled: $isMobile, onClose }}
      in:responsiveModalInTransition
      out:responsiveModalOutTransition
      role="dialog"
      aria-modal="true"
      aria-label="Shareable Lyric Card"
    >
      {#if $isMobile}
        <div class="sheet-handle-zone" aria-hidden="true">
          <div class="sheet-handle"></div>
        </div>
      {/if}
      <header class="modal-header">
        <div class="header-left">
          <Icon name="image" size={18} />
          <div class="header-text">
            <span class="modal-title">Lyric Card</span>
            {#if $currentTrack?.title}
              <span class="modal-subtitle">{$currentTrack.title}{$currentTrack.artist ? ` · ${$currentTrack.artist}` : ""}</span>
            {/if}
          </div>
        </div>
        <button class="btn-close" on:click={onClose} aria-label="Close">
          <Icon name="x" size={18} />
        </button>
      </header>

      <div class="modal-body">
        <section class="preview-panel">
          <div class="canvas-frame" class:story={aspectRatio === "9:16"}>
            <canvas bind:this={canvas}></canvas>
          </div>

          {#if $isMobile}
            <!-- Keep theme & format controls pinned right beneath the live preview on mobile -->
            <div class="mobile-style-bar">
              <div class="mobile-style-top">
                <span class="preview-caption">
                  {selectedIndices.length} line{selectedIndices.length === 1 ? "" : "s"} · {aspectRatio === "1:1" ? "Square" : "Story"}
                </span>
                <div class="segmented mobile-ratio-toggle">
                  <button
                    class="segment"
                    class:active={aspectRatio === "1:1"}
                    on:click={() => setAspectRatio("1:1")}
                  >
                    <span>1:1</span>
                  </button>
                  <button
                    class="segment"
                    class:active={aspectRatio === "9:16"}
                    on:click={() => setAspectRatio("9:16")}
                  >
                    <span>9:16</span>
                  </button>
                </div>
              </div>
              <div class="theme-chips">
                {#each themes as t (t.id)}
                  <button
                    class="theme-chip"
                    class:active={theme === t.id}
                    on:click={() => setTheme(t.id)}
                    title={t.long}
                  >
                    {t.label}
                  </button>
                {/each}
              </div>
            </div>
          {:else}
            <span class="preview-caption">
              {selectedIndices.length} line{selectedIndices.length === 1 ? "" : "s"} · {aspectRatio === "1:1" ? "square" : "story"}
            </span>
          {/if}
        </section>

        <section class="controls-panel">
          <div class="control-section lines-section">
            <div class="lines-header">
              <span class="control-label">Choose lines</span>
              <span class="lines-count">{selectedIndices.length}/5</span>
            </div>
            <div class="lines-list" bind:this={linesListEl}>
              {#if lines.length === 0}
                <div class="lines-empty">No synced or plain lyric lines available for this track.</div>
              {:else}
                {#each lines as line, idx}
                  <button
                    type="button"
                    class="line-item"
                    class:selected={selectedIndices.includes(idx)}
                    on:click={() => toggleLine(idx)}
                  >
                    <span class="line-check">
                      {#if selectedIndices.includes(idx)}
                        <Icon name="check" size={12} />
                      {/if}
                    </span>
                    <span class="line-text">{line.text}</span>
                  </button>
                {/each}
              {/if}
            </div>
          </div>

          {#if !$isMobile}
            <div class="options-row">
              <div class="control-section">
                <span class="control-label">Format</span>
                <div class="segmented">
                  <button
                    class="segment"
                    class:active={aspectRatio === "1:1"}
                    on:click={() => setAspectRatio("1:1")}
                  >
                    <span>Square</span><small>1:1</small>
                  </button>
                  <button
                    class="segment"
                    class:active={aspectRatio === "9:16"}
                    on:click={() => setAspectRatio("9:16")}
                  >
                    <span>Story</span><small>9:16</small>
                  </button>
                </div>
              </div>

              <div class="control-section">
                <span class="control-label">Theme</span>
                <div class="theme-chips">
                  {#each themes as t (t.id)}
                    <button
                      class="theme-chip"
                      class:active={theme === t.id}
                      on:click={() => setTheme(t.id)}
                      title={t.long}
                    >
                      {t.label}
                    </button>
                  {/each}
                </div>
              </div>
            </div>
          {/if}
        </section>
      </div>

      <footer class="action-bar">
        <button class="btn-action secondary" on:click={saveImage} disabled={isSaving}>
          <Icon name="download" size={16} />
          <span>{isSaving ? "Saving…" : "Save"}</span>
        </button>
        {#if $isMobile}
          <button class="btn-action icon-only" on:click={copyToClipboard} disabled={isCopying} title="Copy image" aria-label="Copy image">
            <Icon name="copy" size={16} />
          </button>
          <button class="btn-action primary" on:click={nativeShare}>
            <Icon name="share" size={16} />
            <span>Share</span>
          </button>
        {:else}
          <button class="btn-action icon-only" on:click={nativeShare} title="Share" aria-label="Share">
            <Icon name="share" size={16} />
          </button>
          <button class="btn-action primary" on:click={copyToClipboard} disabled={isCopying}>
            <Icon name="copy" size={16} />
            <span>{isCopying ? "Copying…" : "Copy image"}</span>
          </button>
        {/if}
      </footer>
    </div>
  </div>
{/if}

<style>
  .lyric-card-overlay {
    position: fixed;
    inset: 0;
    z-index: var(--z-modal, 4000);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: calc(16px + var(--safe-area-top, 0px)) 16px calc(16px + var(--safe-area-bottom, 0px));
    background: rgba(6, 7, 10, 0.78);
    backdrop-filter: blur(14px);
    -webkit-backdrop-filter: blur(14px);
    overscroll-behavior: contain;
  }

  .lyric-card-modal {
    display: flex;
    flex-direction: column;
    width: 100%;
    max-width: 860px;
    max-height: min(90dvh, 760px);
    /* the composer is a fixed dark surface in both app themes so the preview
       stays the visual anchor; do not follow --bg-elevated here */
    background: rgba(22, 23, 30, 0.97);
    border: 1px solid rgba(255, 255, 255, 0.1);
    border-radius: 20px;
    box-shadow: 0 28px 80px rgba(0, 0, 0, 0.65);
    overflow: hidden;
  }

  /* ── Header ─────────────────────────────────────────────── */
  .modal-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 15px 18px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.07);
    flex: 0 0 auto;
  }

  .header-left {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
    color: var(--accent-primary, #1db954);
  }

  .header-text {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }

  .modal-title {
    font-size: 0.95rem;
    font-weight: 650;
    color: #fff;
    line-height: 1.2;
  }

  .modal-subtitle {
    font-size: 0.75rem;
    color: rgba(255, 255, 255, 0.68);
    line-height: 1.2;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .btn-close {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 40px;
    height: 40px;
    margin-right: -6px;
    border: none;
    border-radius: 10px;
    background: transparent;
    color: rgba(255, 255, 255, 0.6);
    cursor: pointer;
    transition: background 0.15s ease, color 0.15s ease;
  }

  .btn-close:hover {
    background: rgba(255, 255, 255, 0.08);
    color: #fff;
  }

  /* ── Body ───────────────────────────────────────────────── */
  .modal-body {
    display: grid;
    grid-template-columns: minmax(0, 1.1fr) minmax(0, 1fr);
    gap: 24px;
    padding: 20px;
    overflow-y: auto;
    min-height: 0;
    overscroll-behavior: contain;
  }

  .preview-panel {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    min-width: 0;
  }

  .canvas-frame {
    display: flex;
    width: 100%;
    max-width: 340px;
    aspect-ratio: 1 / 1;
    border-radius: 14px;
    overflow: hidden;
    background: #0b0c10;
    box-shadow: 0 16px 44px rgba(0, 0, 0, 0.5);
  }

  .canvas-frame.story {
    aspect-ratio: 9 / 16;
    max-width: 230px;
  }

  .canvas-frame canvas {
    display: block;
    width: 100%;
    height: 100%;
  }

  .preview-caption {
    font-size: 0.72rem;
    color: rgba(255, 255, 255, 0.68);
    letter-spacing: 0.02em;
  }

  .controls-panel {
    display: flex;
    flex-direction: column;
    gap: 18px;
    min-width: 0;
  }

  .control-section {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }

  .control-label {
    font-size: 0.7rem;
    font-weight: 650;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: rgba(255, 255, 255, 0.68);
  }

  /* ── Format segmented control ───────────────────────────── */
  .segmented {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 4px;
    padding: 4px;
    border-radius: 12px;
    background: rgba(255, 255, 255, 0.05);
    border: 1px solid rgba(255, 255, 255, 0.06);
  }

  .segment {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-height: 38px;
    padding: 0 10px;
    border: 0;
    border-radius: 9px;
    background: transparent;
    color: rgba(255, 255, 255, 0.6);
    font: inherit;
    font-size: 0.8rem;
    font-weight: 600;
    line-height: 1;
    cursor: pointer;
    transition: background 0.15s ease, color 0.15s ease;
  }

  .segment small {
    font-size: 0.65rem;
    font-weight: 500;
    line-height: 1;
    opacity: 0.6;
  }

  .segment.active {
    background: #0d0e13;
    color: #fff;
    box-shadow: 0 2px 10px rgba(0, 0, 0, 0.35);
  }

  /* ── Format + theme rows ────────────────────────────────── */
  .options-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 14px;
  }

  .theme-chips {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 6px;
  }

  .theme-chip {
    min-width: 0;
    min-height: 38px;
    padding: 0 6px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    border-radius: 9px;
    border: 1px solid rgba(255, 255, 255, 0.1);
    background: rgba(255, 255, 255, 0.04);
    color: rgba(255, 255, 255, 0.72);
    font: inherit;
    font-size: 0.75rem;
    font-weight: 600;
    line-height: 1;
    cursor: pointer;
    transition: border-color 0.15s ease, background 0.15s ease, color 0.15s ease;
  }

  .theme-chip:hover {
    background: rgba(255, 255, 255, 0.08);
    color: #ffffff;
  }

  .theme-chip.active {
    border-color: var(--accent-primary, #1db954);
    background: color-mix(in srgb, var(--accent-primary, #1db954) 14%, transparent);
    color: var(--accent-primary, #1db954);
  }

  /* ── Line selector: the primary control ─────────────────── */
  .lines-section {
    flex: 1 1 auto;
    min-height: 0;
  }

  .lines-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .lines-count {
    font-size: 0.72rem;
    font-weight: 600;
    color: rgba(255, 255, 255, 0.68);
  }

  .lines-empty {
    padding: 20px 12px;
    text-align: center;
    font-size: 0.82rem;
    color: rgba(255, 255, 255, 0.68);
    background: rgba(255, 255, 255, 0.03);
    border-radius: 9px;
  }

  .lines-list {
    display: flex;
    flex-direction: column;
    gap: 4px;
    max-height: min(42dvh, 340px);
    overflow-y: auto;
    padding-right: 2px;
    overscroll-behavior: contain;
    scrollbar-width: thin;
  }

  .line-item {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    width: 100%;
    min-height: 40px;
    padding: 9px 12px;
    border-radius: 9px;
    border: 1px solid transparent;
    background: rgba(255, 255, 255, 0.02);
    color: rgba(255, 255, 255, 0.8);
    font: inherit;
    font-size: 0.85rem;
    text-align: left;
    cursor: pointer;
    transition: background 0.12s ease, border-color 0.12s ease;
  }

  .line-item:hover {
    background: rgba(255, 255, 255, 0.05);
  }

  .line-item.selected {
    background: color-mix(in srgb, var(--accent-primary, #1db954) 14%, transparent);
    border-color: color-mix(in srgb, var(--accent-primary, #1db954) 40%, transparent);
    color: #fff;
  }

  .line-check {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 18px;
    height: 18px;
    margin-top: 1px;
    border-radius: 5px;
    border: 1px solid rgba(255, 255, 255, 0.22);
    color: #000;
  }

  .line-item.selected .line-check {
    background: var(--accent-primary, #1db954);
    border-color: var(--accent-primary, #1db954);
  }

  .line-text {
    flex: 1;
    min-width: 0;
    line-height: 1.38;
    word-break: break-word;
  }

  /* ── Actions ────────────────────────────────────────────── */
  .action-bar {
    display: flex;
    gap: 8px;
    padding: 14px 18px calc(14px + var(--safe-area-bottom, 0px));
    border-top: 1px solid rgba(255, 255, 255, 0.07);
    flex: 0 0 auto;
  }

  .btn-action {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    min-height: 40px;
    padding: 0 16px;
    border: none;
    border-radius: 10px;
    font: inherit;
    font-size: 0.8rem;
    font-weight: 650;
    cursor: pointer;
    transition: filter 0.15s ease, background 0.15s ease;
  }

  .btn-action.primary {
    flex: 1;
    background: var(--accent-primary, #1db954);
    color: var(--text-on-accent, #000000);
  }

  .btn-action.primary:hover:not(:disabled) {
    filter: brightness(1.08);
  }

  .btn-action.secondary {
    background: rgba(255, 255, 255, 0.08);
    color: #fff;
  }

  .btn-action.secondary:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.13);
  }

  .btn-action.icon-only {
    padding: 0 12px;
    background: rgba(255, 255, 255, 0.06);
    color: #fff;
  }

  .btn-action.icon-only:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.12);
  }

  .btn-action:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .lyric-card-modal button:focus-visible {
    outline: 2px solid var(--accent-primary, #1db954);
    outline-offset: 2px;
  }

  /* ── Phone: single scroll list below a pinned preview + style bar ── */
  :global(html.layout-mobile) .lyric-card-modal.mobile-menu-sheet {
    max-height: 92dvh;
    height: 92dvh;
    padding-bottom: 0;
  }

  :global(html.layout-mobile) .modal-header {
    position: relative;
    padding: 4px 16px 10px;
  }

  :global(html.layout-mobile) .btn-close {
    width: 44px;
    height: 44px;
    min-width: 44px;
    min-height: 44px;
  }

  :global(html.layout-mobile) .modal-body {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 12px 16px 8px;
    overflow: hidden;
    flex: 1 1 auto;
    min-height: 0;
  }

  :global(html.layout-mobile) .preview-panel {
    flex: 0 0 auto;
    gap: 10px;
  }

  :global(html.layout-mobile) .canvas-frame {
    width: auto;
    height: clamp(148px, 24dvh, 210px);
    max-width: 100%;
    aspect-ratio: 1 / 1;
  }

  :global(html.layout-mobile) .canvas-frame.story {
    width: auto;
    height: clamp(160px, 26dvh, 224px);
    max-width: 100%;
    aspect-ratio: 9 / 16;
  }

  .mobile-style-bar {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 8px;
    width: 100%;
  }

  .mobile-style-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .mobile-style-bar .theme-chips {
    width: 100%;
    gap: 6px;
  }

  .mobile-ratio-toggle {
    display: grid;
    grid-template-columns: auto auto;
    padding: 3px;
    border-radius: 10px;
  }

  .mobile-ratio-toggle .segment {
    min-height: 36px;
    padding: 0 12px;
    font-size: 0.75rem;
  }

  :global(html.layout-mobile) .controls-panel {
    flex: 1 1 auto;
    min-height: 0;
    gap: 0;
  }

  :global(html.layout-mobile) .lines-section {
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  :global(html.layout-mobile) .lines-list {
    flex: 1 1 auto;
    max-height: none;
    min-height: 0;
    overflow-y: auto;
    scrollbar-width: none;
    padding-bottom: 6px;
  }

  :global(html.layout-mobile) .lines-list::-webkit-scrollbar {
    display: none;
  }

  :global(html.layout-mobile) .theme-chip,
  :global(html.layout-mobile) .line-item {
    min-height: 44px;
  }

  :global(html.layout-mobile) .btn-action.icon-only {
    min-width: 46px;
    padding: 0 14px;
  }

  :global(html.layout-mobile) .action-bar {
    padding: 12px 16px calc(12px + var(--safe-area-bottom, 0px));
  }

  :global(html.layout-mobile) .btn-action {
    min-height: 46px;
    font-size: 0.85rem;
  }

  :global(html.layout-mobile) .btn-action.secondary {
    flex: 0 0 auto;
  }
</style>
