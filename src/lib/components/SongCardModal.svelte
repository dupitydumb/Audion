<script lang="ts">
  import { tick, onDestroy } from "svelte";
  import { currentTrack } from "$lib/stores/player";
  import { albumPalette, meshColors } from "$lib/stores/palette";
  import { resolveTrackCover } from "$lib/stores/library";
  import { proxyFetchBytes, saveImageToGallery, type Track } from "$lib/api/tauri";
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
  export let track: Track | null = null;
  export let onClose: () => void = () => { open = false; };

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
  let showAlbum = true;
  let showDuration = true;
  let showQuality = true;
  let canvas: HTMLCanvasElement;
  let isCopying = false;
  let isSaving = false;
  let wasOpen = false;
  let renderToken = 0;

  $: activeTrack = track || $currentTrack;
  $: durationTag = formatDurationTag(activeTrack?.duration);
  $: qualityTag = formatQualityTag(activeTrack);

  $: if (open && !wasOpen) {
    wasOpen = true;
    tick().then(() => renderCard());
  } else if (!open && wasOpen) {
    wasOpen = false;
  }

  $: if (open && activeTrack) {
    tick().then(() => renderCard());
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

  function toggleOption(option: "album" | "duration" | "quality") {
    if (option === "album") showAlbum = !showAlbum;
    else if (option === "duration") showDuration = !showDuration;
    else showQuality = !showQuality;
    renderCard();
  }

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
    let finalSrc = src;
    if (src.startsWith("http") && !isTauriAssetUrl(src)) {
      try {
        const base64 = await proxyFetchBytes(src);
        const ext = src.split("?")[0].split(".").pop()?.toLowerCase();
        const mime = ext === "png" ? "image/png" : ext === "webp" ? "image/webp" : "image/jpeg";
        finalSrc = `data:${mime};base64,${base64}`;
      } catch (e) {
        console.warn("[SongCard] Failed to proxy fetch cover:", e);
      }
    } else if (isTauriAssetUrl(src)) {
      try {
        const res = await fetch(src);
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        finalSrc = await blobToDataUrl(await res.blob());
      } catch (e) {
        console.warn("[SongCard] Failed to inline asset cover:", e);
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

  function fitTitleLines(
    ctx: CanvasRenderingContext2D,
    text: string,
    maxWidth: number,
    initialFontSize: number,
    minFontSize: number,
    fontWeight = 800,
    maxLines = 2
  ) {
    let fontSize = initialFontSize;
    while (fontSize >= minFontSize) {
      ctx.font = `${fontWeight} ${fontSize}px ${CARD_FONT}`;
      const lines = getWrappedLines(ctx, text, maxWidth);
      if (lines.length <= maxLines) {
        return { fontSize, lines };
      }
      fontSize -= 2;
    }
    ctx.font = `${fontWeight} ${minFontSize}px ${CARD_FONT}`;
    const wrapped = getWrappedLines(ctx, text, maxWidth);
    const clamped = wrapped.slice(0, maxLines);
    if (wrapped.length > maxLines) {
      clamped[maxLines - 1] = truncateText(ctx, clamped[maxLines - 1] + " " + wrapped.slice(maxLines).join(" "), maxWidth);
    }
    return { fontSize: minFontSize, lines: clamped };
  }

  function formatDurationTag(sec: number | null | undefined): string {
    if (!sec || !Number.isFinite(sec) || sec <= 0) return "";
    const mins = Math.floor(sec / 60);
    const secs = Math.floor(sec % 60);
    return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
  }

  function formatQualityTag(t: Track | null): string {
    if (!t) return "";
    const fmt = t.format ? t.format.toUpperCase() : "";
    const kbps = t.bitrate && t.bitrate > 0 ? `${Math.round(t.bitrate)} kbps` : "";
    if (fmt && kbps) return `${fmt} · ${kbps}`;
    return fmt || kbps || "";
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
        hexes.push(`#${((1 << 24) + (r << 16) + (g << 8) + b).toString(16).slice(1)}`);
      }
      return hexes;
    } catch {
      return [];
    }
  }

  function getDynamicPalette(coverImg: HTMLImageElement | null): string[] {
    if (!track || track.id === $currentTrack?.id) {
      if ($meshColors && $meshColors.some(c => c && c !== "#0a0a0a")) {
        return $meshColors;
      }
      if ($albumPalette && $albumPalette.length > 0) {
        return $albumPalette.map(p => p.hex);
      }
    }
    if (coverImg) {
      const ext = extractColorsFromCover(coverImg);
      if (ext.length >= 2) return ext;
    }
    return ["#3a2e5c", "#1f2937", "#111827", "#090a0e"];
  }

  async function renderCard() {
    const token = ++renderToken;
    await tick();
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "high";
    try {
      await document.fonts?.ready;
    } catch {}

    const width = 1080;
    const height = aspectRatio === "1:1" ? 1080 : 1920;
    canvas.width = width;
    canvas.height = height;

    const t = activeTrack;
    const title = t?.title || "Unknown Title";
    const artist = t?.artist || "Unknown Artist";
    const album = showAlbum ? (t?.album || "") : "";
    const duration = showDuration ? formatDurationTag(t?.duration) : "";
    const quality = showQuality ? formatQualityTag(t) : "";
    const coverSrc = t ? resolveTrackCover(t) : null;

    let coverImg: HTMLImageElement | null = null;
    if (coverSrc) {
      try {
        coverImg = await loadImage(coverSrc);
      } catch {
        coverImg = null;
      }
    }

    if (token !== renderToken) return;

    if (theme === "vinyl") {
      drawVinylSongCard(ctx, width, height, title, artist, album, duration, quality, coverImg);
    } else if (theme === "polaroid") {
      drawPolaroidSongCard(ctx, width, height, title, artist, album, duration, quality, coverImg);
    } else if (theme === "swiss") {
      drawSwissSongCard(ctx, width, height, title, artist, album, duration, quality, coverImg);
    } else {
      drawPosterSongCard(ctx, width, height, title, artist, album, duration, quality, coverImg);
    }
  }

  // ─────────────────────────────────────────────────────────────────────────
  // THEME 1: EDITORIAL POSTER (Full-bleed artwork bleed + large cover + bold title)
  // ─────────────────────────────────────────────────────────────────────────
  function drawPosterSongCard(
    ctx: CanvasRenderingContext2D,
    width: number,
    height: number,
    title: string,
    artist: string,
    album: string,
    duration: string,
    quality: string,
    coverImg: HTMLImageElement | null
  ) {
    const isStory = height > width;
    const palette = getDynamicPalette(coverImg);
    const accent = palette[0] || "#1db954";

    ctx.fillStyle = "#090a0e";
    ctx.fillRect(0, 0, width, height);

    if (coverImg) {
      ctx.save();
      const bgScale = Math.max(width / coverImg.width, height / coverImg.height) * 1.1;
      const bsw = coverImg.width * bgScale;
      const bsh = coverImg.height * bgScale;
      ctx.filter = "blur(68px) brightness(0.44) saturate(1.45)";
      ctx.drawImage(coverImg, (width - bsw) / 2, (height - bsh) / 2, bsw, bsh);
      ctx.restore();
    } else {
      const grad = ctx.createLinearGradient(0, 0, width, height);
      grad.addColorStop(0, hexToRgba(accent, 0.35));
      grad.addColorStop(1, "#090a0e");
      ctx.fillStyle = grad;
      ctx.fillRect(0, 0, width, height);
    }

    const scrim = ctx.createLinearGradient(0, 0, 0, height);
    scrim.addColorStop(0, "rgba(8, 9, 13, 0.32)");
    scrim.addColorStop(isStory ? 0.52 : 0.45, "rgba(8, 9, 13, 0.70)");
    scrim.addColorStop(1, "rgba(6, 7, 10, 0.94)");
    ctx.fillStyle = scrim;
    ctx.fillRect(0, 0, width, height);

    const marginX = 88;
    const contentW = width - marginX * 2;
    const artSize = isStory ? 760 : 560;
    const artX = (width - artSize) / 2;
    const artY = isStory ? 220 : 108;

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

    // Title & Metadata Block
    const metaStartY = artY + artSize + (isStory ? 104 : 68);
    const titleFit = fitTitleLines(ctx, title, contentW, isStory ? 66 : 54, isStory ? 44 : 38, 800, 2);
    const titleLineHeight = titleFit.fontSize * 1.15;

    ctx.textAlign = "left";
    ctx.fillStyle = "#ffffff";
    ctx.font = `800 ${titleFit.fontSize}px ${CARD_FONT}`;
    titleFit.lines.forEach((line, idx) => {
      ctx.fillText(line, marginX, metaStartY + idx * titleLineHeight);
    });

    const artistY = metaStartY + titleFit.lines.length * titleLineHeight + 10;
    ctx.fillStyle = "rgba(255, 255, 255, 0.78)";
    ctx.font = `600 ${isStory ? 36 : 30}px ${CARD_FONT}`;
    ctx.fillText(truncateText(ctx, artist, contentW), marginX, artistY);

    if (album) {
      ctx.fillStyle = "rgba(255, 255, 255, 0.54)";
      ctx.font = `500 ${isStory ? 28 : 23}px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, album, contentW), marginX, artistY + (isStory ? 42 : 34));
    }

    // Optional metadata pills (duration / quality)
    const chips = [duration, quality].filter(Boolean);
    if (chips.length > 0 && isStory) {
      const chipY = artistY + (album ? 86 : 48);
      let cursorX = marginX;
      ctx.font = `600 22px ${CARD_FONT}`;
      for (const chip of chips) {
        const textW = ctx.measureText(chip).width;
        const pillW = textW + 34;
        const pillH = 44;
        ctx.save();
        roundRect(ctx, cursorX, chipY, pillW, pillH, 22);
        ctx.fillStyle = "rgba(255, 255, 255, 0.10)";
        ctx.fill();
        ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
        ctx.lineWidth = 1.5;
        ctx.stroke();
        ctx.restore();

        ctx.fillStyle = "rgba(255, 255, 255, 0.86)";
        ctx.fillText(chip, cursorX + 17, chipY + 29);
        cursorX += pillW + 14;
      }
    }

    // Footer bar
    const footerY = height - (isStory ? 88 : 56);
    ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.moveTo(marginX, footerY - 40);
    ctx.lineTo(width - marginX, footerY - 40);
    ctx.stroke();

    ctx.textAlign = "left";
    ctx.fillStyle = "rgba(255, 255, 255, 0.56)";
    ctx.font = `700 22px ${CARD_FONT}`;
    ctx.fillText("AUDION", marginX, footerY);

    ctx.textAlign = "right";
    ctx.fillStyle = hexToRgba(accent, 0.92);
    const rightTag = !isStory && chips.length > 0 ? chips.join(" · ") : "NOW PLAYING";
    ctx.fillText(rightTag, width - marginX, footerY);
  }

  // ─────────────────────────────────────────────────────────────────────────
  // THEME 2: VINYL SLEEVE (Classic vinyl disc + jacket assembly)
  // ─────────────────────────────────────────────────────────────────────────
  function drawVinylSongCard(
    ctx: CanvasRenderingContext2D,
    width: number,
    height: number,
    title: string,
    artist: string,
    album: string,
    duration: string,
    quality: string,
    coverImg: HTMLImageElement | null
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

    const jacketSize = isSquare ? 440 : 560;
    const vinylRadius = jacketSize * 0.48;
    const totalAssemblyWidth = jacketSize * 0.85 + vinylRadius;
    const jacketX = (width - totalAssemblyWidth) / 2;
    const jacketY = isSquare ? 150 : 320;

    const vinylCenterX = jacketX + jacketSize * 0.85;
    const vinylCenterY = jacketY + jacketSize / 2;

    ctx.save();
    ctx.beginPath();
    ctx.arc(vinylCenterX, vinylCenterY, vinylRadius, 0, Math.PI * 2);
    ctx.fillStyle = "#111113";
    ctx.fill();

    for (let r = vinylRadius * 0.52; r < vinylRadius * 0.95; r += 7) {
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
    ctx.arc(vinylCenterX, vinylCenterY, 9, 0, Math.PI * 2);
    ctx.fillStyle = "#000000";
    ctx.fill();
    ctx.restore();

    // Album Jacket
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
    const metaY = jacketY + jacketSize + (isSquare ? 108 : 148);
    const titleFit = fitTitleLines(ctx, title, metaMaxW, isSquare ? 52 : 62, isSquare ? 36 : 42, 800, 2);
    const titleLH = titleFit.fontSize * 1.15;

    ctx.textAlign = "center";
    ctx.fillStyle = "#ffffff";
    ctx.font = `800 ${titleFit.fontSize}px ${CARD_FONT}`;
    titleFit.lines.forEach((line, idx) => {
      ctx.fillText(line, width / 2, metaY + idx * titleLH);
    });

    const subY = metaY + titleFit.lines.length * titleLH + 12;
    ctx.fillStyle = "rgba(255, 255, 255, 0.74)";
    ctx.font = `500 ${isSquare ? 30 : 34}px ${CARD_FONT}`;
    ctx.fillText(truncateText(ctx, album ? `${artist} · ${album}` : artist, metaMaxW), width / 2, subY);

    const chips = [duration, quality].filter(Boolean);
    if (chips.length > 0) {
      ctx.fillStyle = "rgba(255, 255, 255, 0.48)";
      ctx.font = `600 ${isSquare ? 22 : 25}px ui-monospace, SFMono-Regular, Menlo, monospace`;
      ctx.fillText(chips.join("  ·  "), width / 2, subY + (isSquare ? 52 : 62));
    }

    const watermarkY = height - (isSquare ? 56 : 96);
    ctx.fillStyle = "rgba(255, 255, 255, 0.56)";
    ctx.font = `700 22px ${CARD_FONT}`;
    ctx.textAlign = "center";
    ctx.fillText("AUDION", width / 2, watermarkY);
  }

  // ─────────────────────────────────────────────────────────────────────────
  // THEME 3: INSTANT PRINT / POLAROID (Warm ivory archival print contrast)
  // ─────────────────────────────────────────────────────────────────────────
  function drawPolaroidSongCard(
    ctx: CanvasRenderingContext2D,
    width: number,
    height: number,
    title: string,
    artist: string,
    album: string,
    duration: string,
    quality: string,
    coverImg: HTMLImageElement | null
  ) {
    const isStory = height > width;
    const palette = getDynamicPalette(coverImg);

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
      const frameW = 780;
      const pad = 44;
      const artSize = frameW - pad * 2;
      const frameH = artSize + pad + 260;
      const cx = width / 2;
      const cy = height / 2 - 40;

      ctx.save();
      ctx.translate(cx, cy);
      ctx.rotate(-0.022);

      ctx.shadowColor = "rgba(0, 0, 0, 0.65)";
      ctx.shadowBlur = 54;
      ctx.shadowOffsetY = 24;
      roundRect(ctx, -frameW / 2, -frameH / 2, frameW, frameH, 10);
      ctx.fillStyle = "#f4f1ea";
      ctx.fill();
      ctx.restore();

      ctx.save();
      ctx.translate(cx, cy);
      ctx.rotate(-0.022);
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
      ctx.font = `800 42px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, title, artSize), ax, ay + artSize + 78);

      ctx.fillStyle = "#52525b";
      ctx.font = `500 30px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, album ? `${artist} · ${album}` : artist, artSize), ax, ay + artSize + 124);

      const chips = [duration, quality].filter(Boolean);
      ctx.fillStyle = "rgba(24, 24, 27, 0.45)";
      ctx.font = `700 21px ui-monospace, SFMono-Regular, Menlo, monospace`;
      ctx.fillText(chips.join(" · ") || "NOW PLAYING", ax, ay + artSize + 190);
      ctx.textAlign = "right";
      ctx.fillText("AUDION", ax + artSize, ay + artSize + 190);
      ctx.restore();

      ctx.textAlign = "center";
      ctx.fillStyle = "rgba(244, 241, 234, 0.5)";
      ctx.font = `700 22px ${CARD_FONT}`;
      ctx.fillText("ARCHIVE PRINT", width / 2, height - 88);
    } else {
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

      const pad = 52;
      const innerX = cardX + pad;
      const innerW = cardW - pad * 2;
      const artSize = 540;
      const artX = cardX + (cardW - artSize) / 2;
      const topY = cardY + pad;

      ctx.save();
      roundRect(ctx, artX, topY, artSize, artSize, 6);
      ctx.fillStyle = "#e4e0d8";
      ctx.fill();
      if (coverImg) {
        roundRect(ctx, artX, topY, artSize, artSize, 6);
        ctx.clip();
        ctx.drawImage(coverImg, artX, topY, artSize, artSize);
      }
      ctx.restore();

      const textY = topY + artSize + 64;
      ctx.textAlign = "left";
      ctx.fillStyle = "#18181b";
      ctx.font = `800 40px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, title, innerW), innerX, textY);

      ctx.fillStyle = "#52525b";
      ctx.font = `500 27px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, album ? `${artist} · ${album}` : artist, innerW), innerX, textY + 46);

      const footerY = cardY + cardH - 44;
      const chips = [duration, quality].filter(Boolean);
      ctx.fillStyle = "rgba(24, 24, 27, 0.45)";
      ctx.font = `700 20px ${CARD_FONT}`;
      ctx.fillText("AUDION", innerX, footerY);
      ctx.textAlign = "right";
      ctx.fillText(chips.length > 0 ? chips.join(" · ") : "ARCHIVE PRINT", innerX + innerW, footerY);
    }
  }

  // ─────────────────────────────────────────────────────────────────────────
  // THEME 4: SWISS GRID (Bold architectural typography + album accent stripe)
  // ─────────────────────────────────────────────────────────────────────────
  function drawSwissSongCard(
    ctx: CanvasRenderingContext2D,
    width: number,
    height: number,
    title: string,
    artist: string,
    album: string,
    duration: string,
    quality: string,
    coverImg: HTMLImageElement | null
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
    const headerTag = [duration ? `LEN ${duration}` : "", quality].filter(Boolean).join(" · ") || "TRACK SELECTION";
    ctx.fillText(truncateText(ctx, headerTag, innerW - 240), padX + 116, topY + 12);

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

    // Artwork block
    const artSize = isStory ? 760 : 540;
    const artX = (width - artSize) / 2;
    const artY = topRuleY + (isStory ? 76 : 44);

    ctx.save();
    roundRect(ctx, artX, artY, artSize, artSize, 8);
    ctx.fillStyle = "#181a20";
    ctx.fill();
    if (coverImg) {
      roundRect(ctx, artX, artY, artSize, artSize, 8);
      ctx.clip();
      ctx.drawImage(coverImg, artX, artY, artSize, artSize);
    }
    ctx.restore();

    // Bottom Architectural Rule + Display Title
    const bottomRuleY = bottomY - (isStory ? 260 : 184);
    ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.moveTo(padX, bottomRuleY);
    ctx.lineTo(width - padX, bottomRuleY);
    ctx.stroke();

    const titleY = bottomRuleY + (isStory ? 78 : 58);
    const titleFit = fitTitleLines(ctx, title, innerW, isStory ? 68 : 52, isStory ? 42 : 34, 800, 2);
    const titleLH = titleFit.fontSize * 1.12;

    ctx.textAlign = "left";
    ctx.fillStyle = "#ffffff";
    ctx.font = `800 ${titleFit.fontSize}px ${CARD_FONT}`;
    titleFit.lines.forEach((line, idx) => {
      ctx.fillText(line, padX, titleY + idx * titleLH);
    });

    const subY = titleY + titleFit.lines.length * titleLH + 12;
    ctx.fillStyle = "rgba(255, 255, 255, 0.68)";
    ctx.font = `500 ${isStory ? 32 : 25}px ${CARD_FONT}`;
    ctx.fillText(truncateText(ctx, album ? `${artist} · ${album}` : artist, innerW), padX, subY);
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
        addToast("Song card copied to clipboard!", "success");
      } else {
        await saveImage();
      }
    } catch (err) {
      console.error("[SongCard] Clipboard copy failed:", err);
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
      const cleanTitle = (activeTrack?.title || "Song").replace(/[\\/:*?"<>|]/g, "_");
      const cleanArtist = (activeTrack?.artist || "Audion").replace(/[\\/:*?"<>|]/g, "_");
      const fileName = `${cleanArtist} - ${cleanTitle}.png`;

      try {
        await saveImageToGallery(base64Data, fileName);
        addToast("Song card saved to gallery!", "success");
      } catch (err) {
        console.warn("[SongCard] Gallery save failed, falling back to download:", err);
        const link = document.createElement("a");
        link.download = fileName;
        link.href = dataUrl;
        document.body.appendChild(link);
        link.click();
        link.remove();
        addToast("Song card downloaded!", "success");
      }
    } catch (err) {
      console.error("[SongCard] Image export failed:", err);
      addToast("Failed to export song card", "error");
    } finally {
      isSaving = false;
    }
  }

  async function nativeShare() {
    try {
      const blob = await getCanvasBlob();
      if (!blob) return;
      const file = new File([blob], "Audion_Song.png", { type: "image/png" });
      const title = activeTrack?.title || "Song";
      const artist = activeTrack?.artist || "";

      if (navigator.canShare && navigator.canShare({ files: [file] })) {
        await navigator.share({
          files: [file],
          title: artist ? `${title} — ${artist}` : title,
          text: artist ? `Listening to ${title} by ${artist} on Audion` : `Listening to ${title} on Audion`,
        });
      } else {
        await copyToClipboard();
      }
    } catch (err) {
      console.warn("[SongCard] Native share aborted or failed:", err);
    }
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
    class="song-card-overlay"
    class:mobile-menu-backdrop={$isMobile}
    transition:modalBackdropTransition
    role="presentation"
    on:click|self={onClose}
  >
    <div
      class="song-card-modal"
      class:mobile-menu-sheet={$isMobile}
      use:sheetDragDismiss={{ enabled: $isMobile, onClose }}
      in:responsiveModalInTransition
      out:responsiveModalOutTransition
      role="dialog"
      aria-modal="true"
      aria-label="Shareable Song Card"
    >
      {#if $isMobile}
        <div class="sheet-handle-zone" aria-hidden="true">
          <div class="sheet-handle"></div>
        </div>
      {/if}
      <header class="modal-header">
        <div class="header-left">
          <Icon name="share" size={18} />
          <div class="header-text">
            <span class="modal-title">Share Song</span>
            {#if activeTrack?.title}
              <span class="modal-subtitle">{activeTrack.title}{activeTrack.artist ? ` · ${activeTrack.artist}` : ""}</span>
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
            <div class="mobile-style-bar">
              <div class="mobile-style-top">
                <span class="preview-caption">
                  {aspectRatio === "1:1" ? "Square" : "Story"}{durationTag ? ` · ${durationTag}` : ""}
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
              {aspectRatio === "1:1" ? "Square (1:1)" : "Story (9:16)"}{durationTag ? ` · ${durationTag}` : ""}
            </span>
          {/if}
        </section>

        <section class="controls-panel">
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

          <div class="control-section details-section">
            <span class="control-label">Card details</span>
            <div class="detail-toggles">
              <button
                type="button"
                class="detail-toggle"
                class:selected={showAlbum}
                disabled={!activeTrack?.album}
                on:click={() => toggleOption("album")}
              >
                <span class="detail-check">
                  {#if showAlbum && activeTrack?.album}
                    <Icon name="check" size={12} />
                  {/if}
                </span>
                <span class="detail-text">
                  <span class="detail-name">Album name</span>
                  <span class="detail-value">{activeTrack?.album || "Unavailable"}</span>
                </span>
              </button>

              <button
                type="button"
                class="detail-toggle"
                class:selected={showDuration}
                disabled={!durationTag}
                on:click={() => toggleOption("duration")}
              >
                <span class="detail-check">
                  {#if showDuration && durationTag}
                    <Icon name="check" size={12} />
                  {/if}
                </span>
                <span class="detail-text">
                  <span class="detail-name">Track length</span>
                  <span class="detail-value">{durationTag || "Unavailable"}</span>
                </span>
              </button>

              <button
                type="button"
                class="detail-toggle"
                class:selected={showQuality}
                disabled={!qualityTag}
                on:click={() => toggleOption("quality")}
              >
                <span class="detail-check">
                  {#if showQuality && qualityTag}
                    <Icon name="check" size={12} />
                  {/if}
                </span>
                <span class="detail-text">
                  <span class="detail-name">Audio format</span>
                  <span class="detail-value">{qualityTag || "Unavailable"}</span>
                </span>
              </button>
            </div>
          </div>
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
  .song-card-overlay {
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

  .song-card-modal {
    display: flex;
    flex-direction: column;
    width: 100%;
    max-width: 820px;
    max-height: min(90dvh, 720px);
    background: rgba(22, 23, 30, 0.97);
    border: 1px solid rgba(255, 255, 255, 0.1);
    border-radius: 20px;
    box-shadow: 0 28px 80px rgba(0, 0, 0, 0.65);
    overflow: hidden;
  }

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
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .btn-close {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 32px;
    height: 32px;
    border-radius: 50%;
    border: none;
    background: rgba(255, 255, 255, 0.06);
    color: rgba(255, 255, 255, 0.65);
    cursor: pointer;
    flex-shrink: 0;
    transition: background 0.15s ease, color 0.15s ease;
  }

  .btn-close:hover {
    background: rgba(255, 255, 255, 0.12);
    color: #fff;
  }

  .modal-body {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: 20px;
    padding: 20px;
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
  }

  .preview-panel {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
    padding: 16px;
    background: rgba(0, 0, 0, 0.34);
    border: 1px solid rgba(255, 255, 255, 0.06);
    border-radius: 14px;
    min-height: 0;
  }

  .canvas-frame {
    position: relative;
    width: 100%;
    max-width: 340px;
    aspect-ratio: 1 / 1;
    border-radius: 12px;
    overflow: hidden;
    box-shadow: 0 18px 44px rgba(0, 0, 0, 0.55);
    background: #0d0e13;
  }

  .canvas-frame.story {
    max-width: 225px;
    aspect-ratio: 9 / 16;
  }

  .canvas-frame canvas {
    display: block;
    width: 100%;
    height: 100%;
  }

  .preview-caption {
    font-size: 0.72rem;
    color: rgba(255, 255, 255, 0.55);
    letter-spacing: 0.02em;
  }

  .controls-panel {
    display: flex;
    flex-direction: column;
    gap: 18px;
    min-width: 0;
    min-height: 0;
    justify-content: center;
  }

  .options-row {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .control-section {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .control-label {
    font-size: 0.74rem;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: rgba(255, 255, 255, 0.55);
  }

  .segmented {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 4px;
    padding: 4px;
    border-radius: 10px;
    background: rgba(255, 255, 255, 0.05);
    border: 1px solid rgba(255, 255, 255, 0.07);
  }

  .segment {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 7px 10px;
    border-radius: 7px;
    border: none;
    background: transparent;
    color: rgba(255, 255, 255, 0.68);
    font-size: 0.8rem;
    font-weight: 600;
    cursor: pointer;
    transition: background 0.15s ease, color 0.15s ease;
  }

  .segment small {
    font-size: 0.7rem;
    opacity: 0.65;
    font-weight: 500;
  }

  .segment.active {
    background: rgba(255, 255, 255, 0.12);
    color: #fff;
  }

  .theme-chips {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 6px;
  }

  .theme-chip {
    padding: 8px 6px;
    border-radius: 9px;
    border: 1px solid rgba(255, 255, 255, 0.09);
    background: rgba(255, 255, 255, 0.04);
    color: rgba(255, 255, 255, 0.72);
    font-size: 0.78rem;
    font-weight: 600;
    cursor: pointer;
    text-align: center;
    transition: background 0.15s ease, border-color 0.15s ease, color 0.15s ease;
  }

  .theme-chip:hover {
    background: rgba(255, 255, 255, 0.09);
    color: #fff;
  }

  .theme-chip.active {
    background: var(--accent-primary, #1db954);
    border-color: var(--accent-primary, #1db954);
    color: var(--text-on-accent, #000);
  }

  .detail-toggles {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .detail-toggle {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 9px 11px;
    border-radius: 10px;
    border: 1px solid rgba(255, 255, 255, 0.07);
    background: rgba(255, 255, 255, 0.035);
    color: rgba(255, 255, 255, 0.85);
    cursor: pointer;
    text-align: left;
    transition: background 0.14s ease, border-color 0.14s ease;
  }

  .detail-toggle:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.075);
  }

  .detail-toggle.selected:not(:disabled) {
    background: rgba(255, 255, 255, 0.09);
    border-color: rgba(255, 255, 255, 0.18);
  }

  .detail-toggle:disabled {
    opacity: 0.42;
    cursor: not-allowed;
  }

  .detail-check {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 18px;
    height: 18px;
    border-radius: 5px;
    border: 1px solid rgba(255, 255, 255, 0.25);
    background: rgba(255, 255, 255, 0.04);
    color: var(--text-on-accent, #000);
    flex-shrink: 0;
  }

  .detail-toggle.selected:not(:disabled) .detail-check {
    background: var(--accent-primary, #1db954);
    border-color: var(--accent-primary, #1db954);
  }

  .detail-text {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 10px;
    flex: 1;
    min-width: 0;
  }

  .detail-name {
    font-size: 0.82rem;
    font-weight: 600;
    color: #fff;
    flex-shrink: 0;
  }

  .detail-value {
    font-size: 0.74rem;
    color: rgba(255, 255, 255, 0.55);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .action-bar {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 10px;
    padding: 14px 18px;
    border-top: 1px solid rgba(255, 255, 255, 0.07);
    background: rgba(0, 0, 0, 0.2);
    flex: 0 0 auto;
  }

  .btn-action {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    height: 40px;
    padding: 0 16px;
    border-radius: 10px;
    border: 1px solid transparent;
    font-size: 0.84rem;
    font-weight: 650;
    cursor: pointer;
    transition: transform 0.12s ease, background 0.15s ease, opacity 0.15s ease;
  }

  .btn-action:active:not(:disabled) {
    transform: scale(0.97);
  }

  .btn-action:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .btn-action.secondary {
    background: rgba(255, 255, 255, 0.07);
    border-color: rgba(255, 255, 255, 0.1);
    color: #fff;
  }

  .btn-action.secondary:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.13);
  }

  .btn-action.icon-only {
    width: 40px;
    padding: 0;
    background: rgba(255, 255, 255, 0.07);
    border-color: rgba(255, 255, 255, 0.1);
    color: #fff;
  }

  .btn-action.icon-only:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.13);
  }

  .btn-action.primary {
    background: var(--accent-primary, #1db954);
    color: var(--text-on-accent, #000);
  }

  .btn-action.primary:hover:not(:disabled) {
    filter: brightness(1.06);
  }

  /* ── Mobile Bottom Sheet Layout ────────────────────────── */
  .song-card-overlay.mobile-menu-backdrop {
    align-items: flex-end;
    padding: 0;
    background: rgba(0, 0, 0, 0.65);
    backdrop-filter: none;
    -webkit-backdrop-filter: none;
  }

  .song-card-modal.mobile-menu-sheet {
    max-width: 100%;
    max-height: 92dvh;
    border-radius: 22px 22px 0 0;
    border-bottom: none;
  }

  .sheet-handle-zone {
    display: flex;
    justify-content: center;
    padding: 10px 0 4px;
    flex-shrink: 0;
  }

  .sheet-handle {
    width: 36px;
    height: 4px;
    border-radius: 2px;
    background: rgba(255, 255, 255, 0.25);
  }

  .song-card-modal.mobile-menu-sheet .modal-body {
    grid-template-columns: 1fr;
    gap: 14px;
    padding: 14px 16px;
  }

  .song-card-modal.mobile-menu-sheet .preview-panel {
    padding: 12px;
  }

  .song-card-modal.mobile-menu-sheet .canvas-frame {
    max-width: 240px;
  }

  .song-card-modal.mobile-menu-sheet .canvas-frame.story {
    max-width: 165px;
  }

  .mobile-style-bar {
    display: flex;
    flex-direction: column;
    gap: 10px;
    width: 100%;
  }

  .mobile-style-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }

  .mobile-ratio-toggle {
    width: auto;
    min-width: 112px;
  }

  .mobile-ratio-toggle .segment {
    padding: 5px 10px;
    font-size: 0.74rem;
  }

  .song-card-modal.mobile-menu-sheet .action-bar {
    padding: 12px 16px calc(12px + var(--safe-area-bottom, 0px));
  }

  .song-card-modal.mobile-menu-sheet .action-bar .btn-action.primary,
  .song-card-modal.mobile-menu-sheet .action-bar .btn-action.secondary {
    flex: 1;
    min-height: 44px;
  }

  .song-card-modal.mobile-menu-sheet .action-bar .btn-action.icon-only {
    width: 44px;
    height: 44px;
  }
</style>
