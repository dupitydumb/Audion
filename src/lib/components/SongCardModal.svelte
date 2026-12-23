<script lang="ts">
  import { tick, onDestroy } from "svelte";
  import { currentTrack } from "$lib/stores/player";
  import { albumPalette, meshColors } from "$lib/stores/palette";
  import { resolveTrackCover } from "$lib/stores/library";
  import { saveImageToGallery, type Track } from "$lib/api/tauri";
  import { addToast } from "$lib/stores/toast";
  import { registerBackHandler } from "$lib/stores/mobile";
  import {
    AUDION_ACCENT,
    CARD_FONT,
    drawAudionWatermark,
    drawBlurredCover,
    drawVividBackground,
    extractColorsFromCover,
    fitTitleLines,
    formatDurationTag,
    hexToRgba,
    loadCardImage,
    loadCardPreferences,
    roundRect,
    saveCardPreferences,
    truncateText,
    withCardTypography,
    type AspectRatio,
    type CardFontId,
    type CardTheme,
  } from "$lib/shareCard/helpers";
  import ShareCardShell from "$lib/shareCard/ShareCardShell.svelte";

  export let open: boolean = false;
  export let track: Track | null = null;
  export let onClose: () => void = () => { open = false; };

  const initialPrefs = loadCardPreferences();

  let aspectRatio: AspectRatio = initialPrefs.aspectRatio;
  let theme: CardTheme = initialPrefs.theme;
  let fontId: CardFontId = initialPrefs.fontId;
  let textColor: string = initialPrefs.textColor;
  let activeTab: string = "theme";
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
  $: headerSubtitle = activeTrack?.title
    ? `${activeTrack.title}${activeTrack.artist ? ` · ${activeTrack.artist}` : ""}`
    : "";

  $: if (open && !wasOpen) {
    wasOpen = true;
    const latest = loadCardPreferences();
    aspectRatio = latest.aspectRatio;
    theme = latest.theme;
    fontId = latest.fontId;
    textColor = latest.textColor;
    tick().then(() => renderCard());
  } else if (!open && wasOpen) {
    wasOpen = false;
  }

  $: if (open && activeTrack) {
    tick().then(() => renderCard());
  }

  function persistPrefs() {
    saveCardPreferences({ aspectRatio, theme, fontId, textColor });
  }

  function setAspectRatio(ratio: AspectRatio) {
    if (aspectRatio === ratio) return;
    aspectRatio = ratio;
    persistPrefs();
    renderCard();
  }

  function setTheme(t: CardTheme) {
    if (theme === t) return;
    theme = t;
    persistPrefs();
    renderCard();
  }

  function setFontId(id: CardFontId) {
    if (fontId === id) return;
    fontId = id;
    persistPrefs();
    renderCard();
  }

  function setTextColor(color: string) {
    if (textColor === color) return;
    textColor = color;
    persistPrefs();
    renderCard();
  }

  function toggleOption(option: "album" | "duration" | "quality") {
    if (option === "album") showAlbum = !showAlbum;
    else if (option === "duration") showDuration = !showDuration;
    else showQuality = !showQuality;
    renderCard();
  }

  function formatQualityTag(t: Track | null): string {
    if (!t) return "";
    const fmt = t.format ? t.format.toUpperCase() : "";
    const kbps = t.bitrate && t.bitrate > 0 ? `${Math.round(t.bitrate)} kbps` : "";
    if (fmt && kbps) return `${fmt} · ${kbps}`;
    return fmt || kbps || "";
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
        coverImg = await loadCardImage(coverSrc, "SongCard");
      } catch {
        coverImg = null;
      }
    }

    if (token !== renderToken) return;

    withCardTypography(ctx, fontId, textColor, () => {
      if (theme === "vivid") {
        drawVividSongCard(ctx, width, height, title, artist, album, duration, quality, coverImg);
      } else if (theme === "vinyl") {
        drawVinylSongCard(ctx, width, height, title, artist, album, duration, quality, coverImg);
      } else if (theme === "paper") {
        drawPaperSongCard(ctx, width, height, title, artist, album, duration, quality, coverImg);
      } else if (theme === "polaroid") {
        drawPolaroidSongCard(ctx, width, height, title, artist, album, duration, quality, coverImg);
      } else if (theme === "swiss") {
        drawSwissSongCard(ctx, width, height, title, artist, album, duration, quality, coverImg);
      } else {
        drawPosterSongCard(ctx, width, height, title, artist, album, duration, quality, coverImg);
      }
    });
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
    const accent = palette[0] || AUDION_ACCENT;

    ctx.fillStyle = "#090a0e";
    ctx.fillRect(0, 0, width, height);

    if (coverImg) {
      drawBlurredCover(ctx, coverImg, width, height, { dimAlpha: 0.42, scale: 1.1 });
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

    drawAudionWatermark(ctx, marginX, footerY, {
      color: "rgba(255, 255, 255, 0.62)",
      accent,
      fontSize: 22,
      align: "left",
    });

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
    drawAudionWatermark(ctx, width / 2, watermarkY, {
      color: "rgba(255, 255, 255, 0.56)",
      accent: "rgba(255, 255, 255, 0.72)",
      fontSize: 22,
      align: "center",
    });
  }

  // ─────────────────────────────────────────────────────────────────────────
  // THEME: VIVID GRADIENT (Bold duotone cover-palette wash + crisp white type)
  // ─────────────────────────────────────────────────────────────────────────
  function drawVividSongCard(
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
    drawVividBackground(ctx, width, height, palette, coverImg);

    const padX = 88;
    const contentW = width - padX * 2;
    const artSize = isStory ? 740 : 540;
    const artX = (width - artSize) / 2;
    const artY = isStory ? 230 : 112;

    ctx.save();
    ctx.shadowColor = "rgba(0, 0, 0, 0.38)";
    ctx.shadowBlur = 60;
    ctx.shadowOffsetY = 26;
    roundRect(ctx, artX, artY, artSize, artSize, 28);
    ctx.fillStyle = "rgba(255, 255, 255, 0.14)";
    ctx.fill();
    if (coverImg) {
      roundRect(ctx, artX, artY, artSize, artSize, 28);
      ctx.clip();
      ctx.drawImage(coverImg, artX, artY, artSize, artSize);
    }
    ctx.restore();

    ctx.save();
    roundRect(ctx, artX, artY, artSize, artSize, 28);
    ctx.strokeStyle = "rgba(255, 255, 255, 0.28)";
    ctx.lineWidth = 2;
    ctx.stroke();
    ctx.restore();

    const metaY = artY + artSize + (isStory ? 110 : 74);
    const titleFit = fitTitleLines(ctx, title, contentW, isStory ? 68 : 54, isStory ? 44 : 36, 800, 2);
    const titleLH = titleFit.fontSize * 1.14;
    ctx.textAlign = "left";
    ctx.fillStyle = "#ffffff";
    ctx.font = `800 ${titleFit.fontSize}px ${CARD_FONT}`;
    titleFit.lines.forEach((line, idx) => {
      ctx.fillText(line, padX, metaY + idx * titleLH);
    });

    const artistY = metaY + titleFit.lines.length * titleLH + 12;
    ctx.fillStyle = "rgba(255, 255, 255, 0.88)";
    ctx.font = `600 ${isStory ? 36 : 30}px ${CARD_FONT}`;
    ctx.fillText(truncateText(ctx, artist, contentW), padX, artistY);

    if (album) {
      ctx.fillStyle = "rgba(255, 255, 255, 0.68)";
      ctx.font = `500 ${isStory ? 28 : 23}px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, album, contentW), padX, artistY + (isStory ? 42 : 34));
    }

    const chips = [duration, quality].filter(Boolean);
    const footerY = height - (isStory ? 92 : 58);
    drawAudionWatermark(ctx, padX, footerY, {
      color: "rgba(255, 255, 255, 0.86)",
      accent: "#ffffff",
      fontSize: 22,
      align: "left",
    });

    if (chips.length > 0) {
      ctx.textAlign = "right";
      ctx.fillStyle = "rgba(255, 255, 255, 0.78)";
      ctx.font = `600 21px ${CARD_FONT}`;
      ctx.fillText(chips.join(" · "), width - padX, footerY);
    }
  }

  // ─────────────────────────────────────────────────────────────────────────
  // THEME: PAPER EDITORIAL (Clean light archival layout, flat & crisp)
  // ─────────────────────────────────────────────────────────────────────────
  function drawPaperSongCard(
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
    const accent = palette[0] || AUDION_ACCENT;

    ctx.fillStyle = "#f7f5f0";
    ctx.fillRect(0, 0, width, height);

    const padX = 88;
    const contentW = width - padX * 2;
    const topY = isStory ? 116 : 76;

    ctx.fillStyle = accent;
    ctx.fillRect(padX, topY, 64, 6);
    ctx.textAlign = "right";
    ctx.fillStyle = "rgba(24, 24, 27, 0.48)";
    ctx.font = `600 20px ui-monospace, SFMono-Regular, Menlo, monospace`;
    const metaTag = [duration, quality].filter(Boolean).join(" · ") || "NOW PLAYING";
    ctx.fillText(truncateText(ctx, metaTag, contentW - 120), width - padX, topY + 10);

    const artSize = isStory ? 760 : 540;
    const artX = (width - artSize) / 2;
    const artY = topY + (isStory ? 96 : 56);

    ctx.save();
    ctx.shadowColor = "rgba(24, 24, 27, 0.16)";
    ctx.shadowBlur = 42;
    ctx.shadowOffsetY = 18;
    roundRect(ctx, artX, artY, artSize, artSize, 16);
    ctx.fillStyle = "#e6e2d8";
    ctx.fill();
    if (coverImg) {
      roundRect(ctx, artX, artY, artSize, artSize, 16);
      ctx.clip();
      ctx.drawImage(coverImg, artX, artY, artSize, artSize);
    }
    ctx.restore();

    const metaY = artY + artSize + (isStory ? 104 : 68);
    const titleFit = fitTitleLines(ctx, title, contentW, isStory ? 66 : 52, isStory ? 42 : 34, 800, 2);
    const titleLH = titleFit.fontSize * 1.14;
    ctx.textAlign = "left";
    ctx.fillStyle = "#18181b";
    ctx.font = `800 ${titleFit.fontSize}px ${CARD_FONT}`;
    titleFit.lines.forEach((line, idx) => {
      ctx.fillText(line, padX, metaY + idx * titleLH);
    });

    const artistY = metaY + titleFit.lines.length * titleLH + 12;
    ctx.fillStyle = "#52525b";
    ctx.font = `600 ${isStory ? 34 : 28}px ${CARD_FONT}`;
    ctx.fillText(truncateText(ctx, album ? `${artist} · ${album}` : artist, contentW), padX, artistY);

    const footerY = height - (isStory ? 92 : 58);
    ctx.strokeStyle = "rgba(24, 24, 27, 0.12)";
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.moveTo(padX, footerY - 40);
    ctx.lineTo(width - padX, footerY - 40);
    ctx.stroke();

    drawAudionWatermark(ctx, padX, footerY, {
      color: "rgba(24, 24, 27, 0.62)",
      accent,
      fontSize: 22,
      align: "left",
    });

    ctx.textAlign = "right";
    ctx.fillStyle = "rgba(24, 24, 27, 0.45)";
    ctx.font = `600 19px ui-monospace, SFMono-Regular, Menlo, monospace`;
    ctx.fillText("EDITION", width - padX, footerY);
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
      drawBlurredCover(ctx, coverImg, width, height, { dimAlpha: 0.72, scale: 1.15 });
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
    const accent = palette[0] || AUDION_ACCENT;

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

    drawAudionWatermark(ctx, width - padX, topY + 12, {
      color: "rgba(255, 255, 255, 0.62)",
      accent,
      fontSize: 21,
      align: "right",
    });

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

</script>

<ShareCardShell
  {open}
  ariaLabel="Shareable Song Card"
  title="Share Song"
  subtitle={headerSubtitle}
  {aspectRatio}
  {theme}
  {fontId}
  {textColor}
  caption={durationTag}
  tabs={[
    { id: "theme", label: "Theme" },
    { id: "text", label: "Text" },
    { id: "details", label: "Details" },
  ]}
  {activeTab}
  {isSaving}
  {isCopying}
  {onClose}
  onAspectRatioChange={setAspectRatio}
  onThemeChange={setTheme}
  onFontChange={setFontId}
  onTextColorChange={setTextColor}
  onTabChange={(id) => (activeTab = id)}
  onSave={saveImage}
  onCopy={copyToClipboard}
  onShare={nativeShare}
>
  <canvas bind:this={canvas} slot="canvas"></canvas>

  <div slot="extra-tab" class="detail-list">
    <button
      type="button"
      class="detail-row"
      class:on={showAlbum && Boolean(activeTrack?.album)}
      disabled={!activeTrack?.album}
      on:click={() => toggleOption("album")}
    >
      <span class="detail-meta">
        <span class="detail-name">Album name</span>
        <span class="detail-value">{activeTrack?.album || "Unavailable"}</span>
      </span>
      <span class="toggle-track" aria-hidden="true"><span class="toggle-knob"></span></span>
    </button>

    <button
      type="button"
      class="detail-row"
      class:on={showDuration && Boolean(durationTag)}
      disabled={!durationTag}
      on:click={() => toggleOption("duration")}
    >
      <span class="detail-meta">
        <span class="detail-name">Track length</span>
        <span class="detail-value">{durationTag || "Unavailable"}</span>
      </span>
      <span class="toggle-track" aria-hidden="true"><span class="toggle-knob"></span></span>
    </button>

    <button
      type="button"
      class="detail-row"
      class:on={showQuality && Boolean(qualityTag)}
      disabled={!qualityTag}
      on:click={() => toggleOption("quality")}
    >
      <span class="detail-meta">
        <span class="detail-name">Audio format</span>
        <span class="detail-value">{qualityTag || "Unavailable"}</span>
      </span>
      <span class="toggle-track" aria-hidden="true"><span class="toggle-knob"></span></span>
    </button>
  </div>
</ShareCardShell>

<style>
  .detail-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .detail-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    width: 100%;
    min-height: 48px;
    padding: 10px 12px;
    border-radius: 12px;
    border: 1px solid rgba(255, 255, 255, 0.08);
    background: rgba(255, 255, 255, 0.035);
    color: #fff;
    cursor: pointer;
    text-align: left;
    transition: background 0.14s ease, border-color 0.14s ease;
  }

  .detail-row:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.075);
  }

  .detail-row:disabled {
    opacity: 0.42;
    cursor: not-allowed;
  }

  .detail-meta {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  .detail-name {
    font-size: 0.84rem;
    font-weight: 600;
    color: #fff;
  }

  .detail-value {
    font-size: 0.74rem;
    color: rgba(255, 255, 255, 0.52);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .toggle-track {
    position: relative;
    width: 38px;
    height: 22px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.16);
    flex-shrink: 0;
    transition: background 0.16s ease;
  }

  .toggle-knob {
    position: absolute;
    top: 3px;
    left: 3px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: rgba(255, 255, 255, 0.72);
    transition: transform 0.16s ease, background 0.16s ease;
  }

  .detail-row.on .toggle-track {
    background: rgba(255, 255, 255, 0.92);
  }

  .detail-row.on .toggle-knob {
    transform: translateX(16px);
    background: #14151b;
  }
</style>
