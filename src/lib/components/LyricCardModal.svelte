<script lang="ts">
  import { tick, onDestroy } from "svelte";
  import { currentTrack, currentTime } from "$lib/stores/player";
  import { lyricsData, activeLine } from "$lib/stores/lyrics";
  import { albumPalette, meshColors } from "$lib/stores/palette";
  import { resolveTrackCover } from "$lib/stores/library";
  import { saveImageToGallery } from "$lib/api/tauri";
  import { addToast } from "$lib/stores/toast";
  import { registerBackHandler } from "$lib/stores/mobile";
  import Icon from "$lib/components/Icon.svelte";
  import {
    AUDION_ACCENT,
    CARD_FONT,
    drawAudionWatermark,
    drawBlurredCover,
    drawVividBackground,
    extractColorsFromCover,
    fitLyricsLayout,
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
  export let onClose: () => void = () => { open = false; };
  export let initialLineIndex: number = -1;

  const initialPrefs = loadCardPreferences();

  let aspectRatio: AspectRatio = initialPrefs.aspectRatio;
  let theme: CardTheme = initialPrefs.theme;
  let fontId: CardFontId = initialPrefs.fontId;
  let textColor: string = initialPrefs.textColor;
  let activeTab: string = "lines";
  let selectedIndices: number[] = [];
  let canvas: HTMLCanvasElement;
  let linesListEl: HTMLDivElement | null = null;
  let isCopying = false;
  let isSaving = false;
  let wasOpen = false;

  $: lines = $lyricsData?.lines?.filter(l => l.text && l.text.trim().length > 0) || [];
  $: headerSubtitle = $currentTrack?.title
    ? `${$currentTrack.title}${$currentTrack.artist ? ` · ${$currentTrack.artist}` : ""}`
    : "";

  $: if (open && !wasOpen) {
    wasOpen = true;
    const latest = loadCardPreferences();
    aspectRatio = latest.aspectRatio;
    theme = latest.theme;
    fontId = latest.fontId;
    textColor = latest.textColor;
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
        coverImg = await loadCardImage(coverSrc, "LyricCard");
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

    withCardTypography(ctx, fontId, textColor, () => {
      if (theme === "vivid") {
        drawVividLyricCard(ctx, width, height, title, artist, album, coverImg, selectedLyrics, activeTimeTag);
      } else if (theme === "vinyl") {
        drawVinylCard(ctx, width, height, title, artist, album, coverImg, selectedLyrics);
      } else if (theme === "paper") {
        drawPaperLyricCard(ctx, width, height, title, artist, album, coverImg, selectedLyrics, activeTimeTag);
      } else if (theme === "polaroid") {
        drawPolaroidCard(ctx, width, height, title, artist, album, coverImg, selectedLyrics);
      } else if (theme === "swiss") {
        drawSwissCard(ctx, width, height, title, artist, album, coverImg, selectedLyrics, activeTimeTag);
      } else {
        drawPosterCard(ctx, width, height, title, artist, album, coverImg, selectedLyrics);
      }
    });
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
    const accent = palette[0] || AUDION_ACCENT;

    ctx.fillStyle = "#090a0e";
    ctx.fillRect(0, 0, width, height);

    if (coverImg) {
      drawBlurredCover(ctx, coverImg, width, height, { dimAlpha: 0.44, scale: 1.1 });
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

    drawAudionWatermark(ctx, width / 2, watermarkY, {
      color: "rgba(255, 255, 255, 0.56)",
      accent: "rgba(255, 255, 255, 0.72)",
      fontSize: 22,
      align: "center",
    });
  }

  // ─────────────────────────────────────────────────────────────────────────
  // THEME: VIVID GRADIENT (Bold color-wash quote card)
  // ─────────────────────────────────────────────────────────────────────────
  function drawVividLyricCard(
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
    drawVividBackground(ctx, width, height, palette, coverImg);

    const padX = 88;
    const contentW = width - padX * 2;
    const topY = isStory ? 120 : 84;

    // Header: compact cover + track info
    const thumbSize = isStory ? 96 : 80;
    ctx.save();
    roundRect(ctx, padX, topY, thumbSize, thumbSize, 14);
    ctx.fillStyle = "rgba(255, 255, 255, 0.16)";
    ctx.fill();
    if (coverImg) {
      roundRect(ctx, padX, topY, thumbSize, thumbSize, 14);
      ctx.clip();
      ctx.drawImage(coverImg, padX, topY, thumbSize, thumbSize);
    }
    ctx.restore();

    const metaX = padX + thumbSize + 24;
    const metaW = contentW - thumbSize - 24;
    ctx.textAlign = "left";
    ctx.fillStyle = "#ffffff";
    ctx.font = `800 ${isStory ? 34 : 28}px ${CARD_FONT}`;
    ctx.fillText(truncateText(ctx, title, metaW), metaX, topY + (isStory ? 44 : 36));
    ctx.fillStyle = "rgba(255, 255, 255, 0.8)";
    ctx.font = `500 ${isStory ? 26 : 22}px ${CARD_FONT}`;
    ctx.fillText(truncateText(ctx, album ? `${artist} · ${album}` : artist, metaW), metaX, topY + (isStory ? 80 : 66));

    // Dominant lyric quote
    const lyricsTop = topY + thumbSize + (isStory ? 110 : 64);
    const footerY = height - (isStory ? 96 : 62);
    const maxLyricsH = footerY - 84 - lyricsTop;
    const targetFont = isStory ? 68 : 56;
    const layout = fitLyricsLayout(
      ctx,
      selectedLyrics,
      contentW,
      targetFont,
      maxLyricsH,
      28,
      1.26,
      0.34,
      800
    );
    const cursorY =
      lyricsTop + Math.max(0, (maxLyricsH - layout.totalHeight) / 2) + layout.fontSize * 0.84;

    ctx.textAlign = "left";
    ctx.fillStyle = "#ffffff";
    ctx.font = `800 ${layout.fontSize}px ${CARD_FONT}`;
    drawLyricsBlocks(ctx, layout.blocks, padX, cursorY, layout.lineHeight, layout.paragraphGap);

    drawAudionWatermark(ctx, padX, footerY, {
      color: "rgba(255, 255, 255, 0.86)",
      accent: "#ffffff",
      fontSize: 22,
      align: "left",
    });

    if (timeTag) {
      ctx.textAlign = "right";
      ctx.fillStyle = "rgba(255, 255, 255, 0.72)";
      ctx.font = `600 20px ui-monospace, SFMono-Regular, Menlo, monospace`;
      ctx.fillText(timeTag, width - padX, footerY);
    }
  }

  // ─────────────────────────────────────────────────────────────────────────
  // THEME: PAPER EDITORIAL (Clean light archival quote layout)
  // ─────────────────────────────────────────────────────────────────────────
  function drawPaperLyricCard(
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
    const accent = palette[0] || AUDION_ACCENT;

    ctx.fillStyle = "#f7f5f0";
    ctx.fillRect(0, 0, width, height);

    const padX = 88;
    const contentW = width - padX * 2;
    const topY = isStory ? 116 : 78;

    ctx.fillStyle = accent;
    ctx.fillRect(padX, topY, 64, 6);
    ctx.textAlign = "right";
    ctx.fillStyle = "rgba(24, 24, 27, 0.48)";
    ctx.font = `600 20px ui-monospace, SFMono-Regular, Menlo, monospace`;
    ctx.fillText(timeTag ? `NO. ${timeTag}` : "LYRIC EXCERPT", width - padX, topY + 10);

    // Lyric quote centered in generous paper whitespace
    const quoteTop = topY + (isStory ? 120 : 72);
    const footerDockH = isStory ? 220 : 176;
    const maxLyricsH = height - footerDockH - quoteTop;
    const layout = fitLyricsLayout(
      ctx,
      selectedLyrics,
      contentW,
      isStory ? 66 : 52,
      maxLyricsH,
      26,
      1.3,
      0.34,
      800
    );
    const cursorY =
      quoteTop + Math.max(0, (maxLyricsH - layout.totalHeight) / 2) + layout.fontSize * 0.84;

    ctx.textAlign = "left";
    ctx.fillStyle = "#18181b";
    ctx.font = `800 ${layout.fontSize}px ${CARD_FONT}`;
    drawLyricsBlocks(ctx, layout.blocks, padX, cursorY, layout.lineHeight, layout.paragraphGap);

    // Bottom editorial rule + cover/meta + brand
    const ruleY = height - (isStory ? 196 : 156);
    ctx.strokeStyle = "rgba(24, 24, 27, 0.12)";
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.moveTo(padX, ruleY);
    ctx.lineTo(width - padX, ruleY);
    ctx.stroke();

    const thumbSize = isStory ? 90 : 74;
    const thumbY = ruleY + 26;
    ctx.save();
    roundRect(ctx, padX, thumbY, thumbSize, thumbSize, 10);
    ctx.fillStyle = "#e6e2d8";
    ctx.fill();
    if (coverImg) {
      roundRect(ctx, padX, thumbY, thumbSize, thumbSize, 10);
      ctx.clip();
      ctx.drawImage(coverImg, padX, thumbY, thumbSize, thumbSize);
    }
    ctx.restore();

    const tx = padX + thumbSize + 22;
    ctx.textAlign = "left";
    ctx.fillStyle = "#18181b";
    ctx.font = `700 ${isStory ? 30 : 26}px ${CARD_FONT}`;
    ctx.fillText(truncateText(ctx, title, contentW - thumbSize - 220), tx, thumbY + (isStory ? 38 : 32));
    ctx.fillStyle = "#52525b";
    ctx.font = `500 ${isStory ? 24 : 21}px ${CARD_FONT}`;
    ctx.fillText(truncateText(ctx, album ? `${artist} · ${album}` : artist, contentW - thumbSize - 220), tx, thumbY + (isStory ? 72 : 60));

    drawAudionWatermark(ctx, width - padX, thumbY + Math.round(thumbSize / 2) + 8, {
      color: "rgba(24, 24, 27, 0.62)",
      accent,
      fontSize: 20,
      align: "right",
    });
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
      drawBlurredCover(ctx, coverImg, width, height, { dimAlpha: 0.72, scale: 1.15 });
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
    ctx.fillText(timeTag ? `NO. ${timeTag}` : "LYRIC EXCERPT", padX + 116, topY + 12);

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

</script>

<ShareCardShell
  {open}
  ariaLabel="Shareable Lyric Card"
  title="Share Lyrics"
  subtitle={headerSubtitle}
  {aspectRatio}
  {theme}
  {fontId}
  {textColor}
  caption={`${selectedIndices.length} ${selectedIndices.length === 1 ? "line" : "lines"}`}
  tabs={[
    { id: "lines", label: "Lines", badge: `${selectedIndices.length}/5` },
    { id: "theme", label: "Theme" },
    { id: "text", label: "Text" },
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

  <div slot="extra-tab" class="lines-list" bind:this={linesListEl}>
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
          <span class="line-check" aria-hidden="true">
            {#if selectedIndices.includes(idx)}
              <Icon name="check" size={12} />
            {/if}
          </span>
          <span class="line-text">{line.text}</span>
        </button>
      {/each}
    {/if}
  </div>
</ShareCardShell>

<style>
  .lines-empty {
    padding: 20px 12px;
    text-align: center;
    font-size: 0.82rem;
    color: rgba(255, 255, 255, 0.58);
    background: rgba(255, 255, 255, 0.03);
    border-radius: 10px;
  }

  .lines-list {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .line-item {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    width: 100%;
    min-height: 42px;
    padding: 9px 12px;
    border-radius: 10px;
    border: 1px solid rgba(255, 255, 255, 0.06);
    background: rgba(255, 255, 255, 0.025);
    color: rgba(255, 255, 255, 0.78);
    font: inherit;
    font-size: 0.84rem;
    text-align: left;
    cursor: pointer;
    transition: background 0.12s ease, border-color 0.12s ease, color 0.12s ease;
  }

  .line-item:hover {
    background: rgba(255, 255, 255, 0.06);
    color: #fff;
  }

  .line-item.selected {
    background: rgba(255, 255, 255, 0.11);
    border-color: rgba(255, 255, 255, 0.28);
    color: #fff;
  }

  .line-check {
    flex: 0 0 auto;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 18px;
    height: 18px;
    margin-top: 2px;
    border-radius: 5px;
    border: 1px solid rgba(255, 255, 255, 0.24);
    color: #14151b;
  }

  .line-item.selected .line-check {
    background: #fff;
    border-color: #fff;
  }

  .line-text {
    flex: 1;
    min-width: 0;
    line-height: 1.38;
    word-break: break-word;
  }
</style>
