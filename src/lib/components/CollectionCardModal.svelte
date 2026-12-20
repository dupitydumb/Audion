<script lang="ts">
  import { tick, onDestroy } from "svelte";
  import {
    getAlbumArtSrc,
    getPlaylistTracks,
    getTracksByAlbum,
    saveImageToGallery,
    type Track,
  } from "$lib/api/tauri";
  import { resolveTrackCover } from "$lib/stores/library";
  import { customArtworks } from "$lib/stores/customArtwork";
  import { playlistCovers, getPlaylistCoverSync } from "$lib/stores/playlistCovers";
  import { addToast } from "$lib/stores/toast";
  import { registerBackHandler } from "$lib/stores/mobile";
  import type { ShareCollectionTarget } from "$lib/stores/ui";
  import {
    AUDION_ACCENT,
    CARD_FONT,
    drawAudionWatermark,
    drawBlurredCover,
    drawVividBackground,
    extractColorsFromCover,
    fitTitleLines,
    formatTotalDuration,
    formatTrackDuration,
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

  export let target: ShareCollectionTarget | null = null;
  export let onClose: () => void = () => {};

  const initialPrefs = loadCardPreferences();

  let aspectRatio: AspectRatio = initialPrefs.aspectRatio;
  let theme: CardTheme = initialPrefs.theme;
  let fontId: CardFontId = initialPrefs.fontId;
  let textColor: string = initialPrefs.textColor;
  let activeTab: string = "theme";
  let showTrackCount = true;
  let showDuration = true;
  let showTracklist = true;
  let canvas: HTMLCanvasElement;
  let isCopying = false;
  let isSaving = false;
  let loadedTracks: Track[] = [];
  let lastTargetKey = "";
  let renderToken = 0;

  $: open = target !== null;
  $: isAlbum = target?.kind === "album";
  $: collectionTitle = target
    ? target.kind === "album"
      ? target.album.name
      : target.playlist.name
    : "";
  $: collectionSubtitle = target
    ? target.kind === "album"
      ? target.album.artist || "Unknown Artist"
      : "Playlist"
    : "";
  $: headerSubtitle = collectionTitle
    ? `${collectionTitle}${collectionSubtitle ? ` · ${collectionSubtitle}` : ""}`
    : "";
  $: totalDurationSec = loadedTracks.reduce((sum, tr) => sum + (tr.duration || 0), 0);
  $: durationTag = formatTotalDuration(totalDurationSec);
  $: countTag = loadedTracks.length > 0
    ? `${loadedTracks.length} ${loadedTracks.length === 1 ? "track" : "tracks"}`
    : "";

  $: {
    const key = target
      ? `${target.kind}:${target.kind === "album" ? target.album.id : target.playlist.id}`
      : "";
    if (key && key !== lastTargetKey) {
      lastTargetKey = key;
      const latest = loadCardPreferences();
      aspectRatio = latest.aspectRatio;
      theme = latest.theme;
      fontId = latest.fontId;
      textColor = latest.textColor;
      void hydrateAndRender(target!);
    } else if (!key) {
      lastTargetKey = "";
      loadedTracks = [];
    }
  }

  async function hydrateAndRender(currentTarget: ShareCollectionTarget) {
    if (currentTarget.tracks && currentTarget.tracks.length > 0) {
      loadedTracks = currentTarget.tracks;
    } else {
      loadedTracks = [];
      try {
        loadedTracks = currentTarget.kind === "album"
          ? await getTracksByAlbum(currentTarget.album.id)
          : await getPlaylistTracks(currentTarget.playlist.id);
      } catch (err) {
        console.warn("[CollectionCard] Failed to load tracks:", err);
      }
    }
    await tick();
    await renderCard();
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

  function toggleOption(option: "count" | "duration" | "tracklist") {
    if (option === "count") showTrackCount = !showTrackCount;
    else if (option === "duration") showDuration = !showDuration;
    else showTracklist = !showTracklist;
    renderCard();
  }

  function resolvePrimaryCoverSrc(currentTarget: ShareCollectionTarget, tracks: Track[]): string | null {
    if (currentTarget.kind === "album") {
      const custom = $customArtworks[`album:${currentTarget.album.id}`];
      if (custom) return custom;
      const artSrc = getAlbumArtSrc(
        currentTarget.album.art_path || currentTarget.album.art_data || null,
        Boolean(currentTarget.album.art_path)
      );
      if (artSrc) return artSrc;
      for (const tr of tracks) {
        const c = resolveTrackCover(tr);
        if (c) return c;
      }
      return null;
    }

    const customPlaylistCover =
      getPlaylistCoverSync($playlistCovers, currentTarget.playlist.id) ??
      currentTarget.playlist.cover_url ??
      null;
    return customPlaylistCover;
  }

  async function resolveCoverOrCollage(currentTarget: ShareCollectionTarget, tracks: Track[]): Promise<HTMLImageElement[]> {
    const primarySrc = resolvePrimaryCoverSrc(currentTarget, tracks);
    if (primarySrc) {
      try {
        return [await loadCardImage(primarySrc, "CollectionCard")];
      } catch {
        // fall through to collage
      }
    }
    const uniqueUrls: string[] = [];
    const seen = new Set<string>();
    for (const tr of tracks) {
      const c = resolveTrackCover(tr);
      if (c && !seen.has(c)) {
        seen.add(c);
        uniqueUrls.push(c);
        if (uniqueUrls.length >= 4) break;
      }
    }
    const imgs = await Promise.all(
      uniqueUrls.map((u) => loadCardImage(u, "CollectionCard").catch(() => null))
    );
    return imgs.filter((img): img is HTMLImageElement => img !== null);
  }

  function drawCoverArt(
    ctx: CanvasRenderingContext2D,
    images: HTMLImageElement[],
    x: number,
    y: number,
    size: number,
    radius: number,
    fallbackColor = "#181a22"
  ) {
    ctx.save();
    roundRect(ctx, x, y, size, size, radius);
    ctx.fillStyle = fallbackColor;
    ctx.fill();
    roundRect(ctx, x, y, size, size, radius);
    ctx.clip();

    if (images.length === 1 || (images.length > 1 && images.length < 4)) {
      ctx.drawImage(images[0], x, y, size, size);
    } else if (images.length >= 4) {
      const half = size / 2;
      ctx.drawImage(images[0], x, y, half, half);
      ctx.drawImage(images[1], x + half, y, half, half);
      ctx.drawImage(images[2], x, y + half, half, half);
      ctx.drawImage(images[3], x + half, y + half, half, half);
    }
    ctx.restore();
  }

  function getDynamicPalette(images: HTMLImageElement[]): string[] {
    if (images.length > 0) {
      const ext = extractColorsFromCover(images[0]);
      if (ext.length >= 2) return ext;
    }
    return ["#3a2e5c", "#1f2937", "#111827", "#090a0e"];
  }

  async function renderCard() {
    if (!target) return;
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

    const images = await resolveCoverOrCollage(target, loadedTracks);
    if (token !== renderToken) return;

    const kindLabel = target.kind === "album" ? "ALBUM" : "PLAYLIST";
    const metaParts = [
      showTrackCount ? countTag : "",
      showDuration ? durationTag : "",
    ].filter(Boolean);
    const previewTracks = showTracklist ? loadedTracks.slice(0, aspectRatio === "9:16" ? 5 : 4) : [];

    withCardTypography(ctx, fontId, textColor, () => {
      if (theme === "vivid") {
        drawVividCollectionCard(ctx, width, height, kindLabel, collectionTitle, collectionSubtitle, metaParts, previewTracks, images);
      } else if (theme === "vinyl") {
        drawVinylCollectionCard(ctx, width, height, kindLabel, collectionTitle, collectionSubtitle, metaParts, previewTracks, images);
      } else if (theme === "paper") {
        drawPaperCollectionCard(ctx, width, height, kindLabel, collectionTitle, collectionSubtitle, metaParts, previewTracks, images);
      } else if (theme === "polaroid") {
        drawPolaroidCollectionCard(ctx, width, height, kindLabel, collectionTitle, collectionSubtitle, metaParts, previewTracks, images);
      } else if (theme === "swiss") {
        drawSwissCollectionCard(ctx, width, height, kindLabel, collectionTitle, collectionSubtitle, metaParts, previewTracks, images);
      } else {
        drawPosterCollectionCard(ctx, width, height, kindLabel, collectionTitle, collectionSubtitle, metaParts, previewTracks, images);
      }
    });
  }

  function drawTracklistRows(
    ctx: CanvasRenderingContext2D,
    tracks: Track[],
    x: number,
    startY: number,
    width: number,
    rowHeight: number,
    textColor: string,
    mutedColor: string,
    fontSize: number
  ) {
    tracks.forEach((tr, idx) => {
      const y = startY + idx * rowHeight;
      const numStr = String(idx + 1).padStart(2, "0");
      const durStr = formatTrackDuration(tr.duration);

      ctx.textAlign = "left";
      ctx.fillStyle = mutedColor;
      ctx.font = `600 ${Math.round(fontSize * 0.85)}px ui-monospace, SFMono-Regular, Menlo, monospace`;
      ctx.fillText(numStr, x, y);

      const durW = durStr ? 90 : 0;
      const titleX = x + 52;
      const titleMaxW = width - 52 - durW;
      ctx.fillStyle = textColor;
      ctx.font = `600 ${fontSize}px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, tr.title || "Untitled", titleMaxW), titleX, y);

      if (durStr) {
        ctx.textAlign = "right";
        ctx.fillStyle = mutedColor;
        ctx.font = `500 ${Math.round(fontSize * 0.85)}px ui-monospace, SFMono-Regular, Menlo, monospace`;
        ctx.fillText(durStr, x + width, y);
      }
    });
  }

  // ─────────────────────────────────────────────────────────────────────────
  // THEME 1: EDITORIAL POSTER
  // ─────────────────────────────────────────────────────────────────────────
  function drawPosterCollectionCard(
    ctx: CanvasRenderingContext2D,
    width: number,
    height: number,
    kindLabel: string,
    title: string,
    subtitle: string,
    metaParts: string[],
    previewTracks: Track[],
    images: HTMLImageElement[]
  ) {
    const isStory = height > width;
    const palette = getDynamicPalette(images);
    const accent = palette[0] || AUDION_ACCENT;

    ctx.fillStyle = "#090a0e";
    ctx.fillRect(0, 0, width, height);

    if (images.length > 0) {
      drawBlurredCover(ctx, images[0], width, height, { dimAlpha: 0.44, scale: 1.1 });
    } else {
      const grad = ctx.createLinearGradient(0, 0, width, height);
      grad.addColorStop(0, hexToRgba(accent, 0.35));
      grad.addColorStop(1, "#090a0e");
      ctx.fillStyle = grad;
      ctx.fillRect(0, 0, width, height);
    }

    const scrim = ctx.createLinearGradient(0, 0, 0, height);
    scrim.addColorStop(0, "rgba(8, 9, 13, 0.35)");
    scrim.addColorStop(isStory ? 0.45 : 0.38, "rgba(8, 9, 13, 0.72)");
    scrim.addColorStop(1, "rgba(6, 7, 10, 0.94)");
    ctx.fillStyle = scrim;
    ctx.fillRect(0, 0, width, height);

    const marginX = 88;
    const contentW = width - marginX * 2;
    const hasList = previewTracks.length > 0;

    if (isStory) {
      const artSize = hasList ? 560 : 720;
      const artX = (width - artSize) / 2;
      const artY = hasList ? 120 : 210;

      ctx.save();
      ctx.shadowColor = "rgba(0, 0, 0, 0.65)";
      ctx.shadowBlur = 64;
      ctx.shadowOffsetY = 24;
      drawCoverArt(ctx, images, artX, artY, artSize, 26);
      ctx.restore();

      ctx.save();
      roundRect(ctx, artX, artY, artSize, artSize, 26);
      ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
      ctx.lineWidth = 2;
      ctx.stroke();
      ctx.restore();

      const headerY = artY + artSize + 72;
      ctx.textAlign = "left";
      ctx.fillStyle = hexToRgba(accent, 0.95);
      ctx.font = `700 22px ${CARD_FONT}`;
      ctx.fillText(metaParts.length > 0 ? `${kindLabel} · ${metaParts.join(" · ").toUpperCase()}` : kindLabel, marginX, headerY);

      const titleFit = fitTitleLines(ctx, title, contentW, 58, 40, 800, 2);
      const titleLH = titleFit.fontSize * 1.15;
      ctx.fillStyle = "#ffffff";
      ctx.font = `800 ${titleFit.fontSize}px ${CARD_FONT}`;
      titleFit.lines.forEach((line, idx) => {
        ctx.fillText(line, marginX, headerY + 56 + idx * titleLH);
      });

      const subY = headerY + 56 + titleFit.lines.length * titleLH + 6;
      ctx.fillStyle = "rgba(255, 255, 255, 0.72)";
      ctx.font = `500 30px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, subtitle, contentW), marginX, subY);

      if (hasList) {
        const ruleY = subY + 34;
        ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.moveTo(marginX, ruleY);
        ctx.lineTo(width - marginX, ruleY);
        ctx.stroke();

        drawTracklistRows(
          ctx,
          previewTracks,
          marginX,
          ruleY + 62,
          contentW,
          68,
          "rgba(255, 255, 255, 0.9)",
          "rgba(255, 255, 255, 0.48)",
          28
        );
      }
    } else {
      const artSize = hasList ? 220 : 540;
      const artX = hasList ? marginX : (width - artSize) / 2;
      const artY = hasList ? 92 : 104;

      ctx.save();
      ctx.shadowColor = "rgba(0, 0, 0, 0.6)";
      ctx.shadowBlur = 44;
      ctx.shadowOffsetY = 18;
      drawCoverArt(ctx, images, artX, artY, artSize, 18);
      ctx.restore();

      if (hasList) {
        const metaX = marginX + artSize + 38;
        const metaW = width - marginX - metaX;
        ctx.textAlign = "left";
        ctx.fillStyle = hexToRgba(accent, 0.95);
        ctx.font = `700 20px ${CARD_FONT}`;
        ctx.fillText(kindLabel, metaX, artY + 42);

        const titleFit = fitTitleLines(ctx, title, metaW, 44, 32, 800, 2);
        const titleLH = titleFit.fontSize * 1.15;
        ctx.fillStyle = "#ffffff";
        ctx.font = `800 ${titleFit.fontSize}px ${CARD_FONT}`;
        titleFit.lines.forEach((line, idx) => {
          ctx.fillText(line, metaX, artY + 92 + idx * titleLH);
        });

        const subY = artY + 92 + titleFit.lines.length * titleLH + 4;
        ctx.fillStyle = "rgba(255, 255, 255, 0.7)";
        ctx.font = `500 24px ${CARD_FONT}`;
        ctx.fillText(truncateText(ctx, [subtitle, ...metaParts].filter(Boolean).join(" · "), metaW), metaX, subY);

        const ruleY = artY + artSize + 44;
        ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.moveTo(marginX, ruleY);
        ctx.lineTo(width - marginX, ruleY);
        ctx.stroke();

        drawTracklistRows(
          ctx,
          previewTracks,
          marginX,
          ruleY + 64,
          contentW,
          76,
          "rgba(255, 255, 255, 0.9)",
          "rgba(255, 255, 255, 0.48)",
          27
        );
      } else {
        const metaStartY = artY + artSize + 68;
        ctx.textAlign = "left";
        const titleFit = fitTitleLines(ctx, title, contentW, 54, 38, 800, 2);
        const titleLH = titleFit.fontSize * 1.15;
        ctx.fillStyle = "#ffffff";
        ctx.font = `800 ${titleFit.fontSize}px ${CARD_FONT}`;
        titleFit.lines.forEach((line, idx) => {
          ctx.fillText(line, marginX, metaStartY + idx * titleLH);
        });

        const subY = metaStartY + titleFit.lines.length * titleLH + 10;
        ctx.fillStyle = "rgba(255, 255, 255, 0.75)";
        ctx.font = `600 28px ${CARD_FONT}`;
        ctx.fillText(truncateText(ctx, [subtitle, ...metaParts].filter(Boolean).join(" · "), contentW), marginX, subY);
      }
    }

    const footerY = height - (isStory ? 88 : 56);
    ctx.textAlign = "left";
    ctx.fillStyle = "rgba(255, 255, 255, 0.56)";
    ctx.font = `700 22px ${CARD_FONT}`;
    ctx.fillText("AUDION", marginX, footerY);
    ctx.textAlign = "right";
    ctx.fillStyle = hexToRgba(accent, 0.9);
    ctx.fillText(kindLabel, width - marginX, footerY);
  }

  // ─────────────────────────────────────────────────────────────────────────
  // THEME 2: VINYL SLEEVE
  // ─────────────────────────────────────────────────────────────────────────
  function drawVinylCollectionCard(
    ctx: CanvasRenderingContext2D,
    width: number,
    height: number,
    kindLabel: string,
    title: string,
    subtitle: string,
    metaParts: string[],
    previewTracks: Track[],
    images: HTMLImageElement[]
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

    const hasList = previewTracks.length > 0;
    const jacketSize = isSquare ? (hasList ? 300 : 420) : (hasList ? 430 : 540);
    const vinylRadius = jacketSize * 0.48;
    const totalAssemblyWidth = jacketSize * 0.85 + vinylRadius;
    const jacketX = (width - totalAssemblyWidth) / 2;
    const jacketY = isSquare ? (hasList ? 84 : 150) : (hasList ? 160 : 300);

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

    const labelRadius = vinylRadius * 0.36;
    ctx.save();
    ctx.beginPath();
    ctx.arc(vinylCenterX, vinylCenterY, labelRadius, 0, Math.PI * 2);
    ctx.clip();
    if (images.length > 0) {
      ctx.drawImage(
        images[0],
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

    ctx.save();
    ctx.shadowColor = "rgba(0, 0, 0, 0.75)";
    ctx.shadowBlur = 40;
    ctx.shadowOffsetX = -10;
    ctx.shadowOffsetY = 15;
    drawCoverArt(ctx, images, jacketX, jacketY, jacketSize, 12, "#1b1c22");
    ctx.restore();

    ctx.save();
    roundRect(ctx, jacketX, jacketY, jacketSize, jacketSize, 12);
    ctx.strokeStyle = "rgba(255, 255, 255, 0.15)";
    ctx.lineWidth = 2;
    ctx.stroke();
    ctx.restore();

    const metaMaxW = width - 160;
    const metaY = jacketY + jacketSize + (isSquare ? 68 : 96);
    const titleFit = fitTitleLines(ctx, title, metaMaxW, isSquare ? 44 : 56, isSquare ? 34 : 40, 800, 2);
    const titleLH = titleFit.fontSize * 1.15;

    ctx.textAlign = "center";
    ctx.fillStyle = "#ffffff";
    ctx.font = `800 ${titleFit.fontSize}px ${CARD_FONT}`;
    titleFit.lines.forEach((line, idx) => {
      ctx.fillText(line, width / 2, metaY + idx * titleLH);
    });

    const subY = metaY + titleFit.lines.length * titleLH + 10;
    ctx.fillStyle = "rgba(255, 255, 255, 0.72)";
    ctx.font = `500 ${isSquare ? 26 : 30}px ${CARD_FONT}`;
    ctx.fillText(truncateText(ctx, [subtitle, ...metaParts].filter(Boolean).join(" · "), metaMaxW), width / 2, subY);

    if (hasList) {
      const listStartY = subY + (isSquare ? 64 : 96);
      drawTracklistRows(
        ctx,
        previewTracks,
        120,
        listStartY,
        width - 240,
        isSquare ? 54 : 68,
        "rgba(255, 255, 255, 0.88)",
        "rgba(255, 255, 255, 0.45)",
        isSquare ? 24 : 28
      );
    }

    const watermarkY = height - (isSquare ? 48 : 88);
    drawAudionWatermark(ctx, width / 2, watermarkY, {
      color: "rgba(255, 255, 255, 0.56)",
      accent: "rgba(255, 255, 255, 0.72)",
      fontSize: 22,
      align: "center",
    });
  }

  // ─────────────────────────────────────────────────────────────────────────
  // THEME: VIVID GRADIENT
  // ─────────────────────────────────────────────────────────────────────────
  function drawVividCollectionCard(
    ctx: CanvasRenderingContext2D,
    width: number,
    height: number,
    kindLabel: string,
    title: string,
    subtitle: string,
    metaParts: string[],
    previewTracks: Track[],
    images: HTMLImageElement[]
  ) {
    const isStory = height > width;
    const palette = getDynamicPalette(images);
    drawVividBackground(ctx, width, height, palette, images[0] || null);

    const padX = 88;
    const contentW = width - padX * 2;
    const hasList = previewTracks.length > 0;
    const artSize = isStory ? (hasList ? 540 : 720) : (hasList ? 320 : 500);
    const artX = isStory ? (width - artSize) / 2 : padX;
    const artY = isStory ? (hasList ? 140 : 220) : (hasList ? 110 : 96);

    ctx.save();
    ctx.shadowColor = "rgba(0, 0, 0, 0.36)";
    ctx.shadowBlur = 52;
    ctx.shadowOffsetY = 22;
    drawCoverArt(ctx, images, artX, artY, artSize, 24, "rgba(255, 255, 255, 0.14)");
    ctx.restore();

    let nextY = 0;
    if (isStory) {
      const metaY = artY + artSize + 78;
      ctx.textAlign = "left";
      ctx.fillStyle = "rgba(255, 255, 255, 0.78)";
      ctx.font = `700 21px ui-monospace, SFMono-Regular, Menlo, monospace`;
      ctx.fillText([kindLabel, ...metaParts].filter(Boolean).join(" · ").toUpperCase(), padX, metaY);

      const titleFit = fitTitleLines(ctx, title, contentW, 62, 40, 800, 2);
      const titleLH = titleFit.fontSize * 1.14;
      ctx.fillStyle = "#ffffff";
      ctx.font = `800 ${titleFit.fontSize}px ${CARD_FONT}`;
      titleFit.lines.forEach((line, idx) => {
        ctx.fillText(line, padX, metaY + 56 + idx * titleLH);
      });

      const subY = metaY + 56 + titleFit.lines.length * titleLH + 10;
      ctx.fillStyle = "rgba(255, 255, 255, 0.85)";
      ctx.font = `600 32px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, subtitle, contentW), padX, subY);
      nextY = subY + 72;
    } else if (hasList) {
      const tx = artX + artSize + 44;
      const tw = width - padX - tx;
      ctx.textAlign = "left";
      ctx.fillStyle = "rgba(255, 255, 255, 0.78)";
      ctx.font = `700 20px ui-monospace, SFMono-Regular, Menlo, monospace`;
      ctx.fillText([kindLabel, ...metaParts].filter(Boolean).join(" · ").toUpperCase(), tx, artY + 42);

      const titleFit = fitTitleLines(ctx, title, tw, 46, 32, 800, 3);
      const titleLH = titleFit.fontSize * 1.14;
      ctx.fillStyle = "#ffffff";
      ctx.font = `800 ${titleFit.fontSize}px ${CARD_FONT}`;
      titleFit.lines.forEach((line, idx) => {
        ctx.fillText(line, tx, artY + 96 + idx * titleLH);
      });

      const subY = artY + 96 + titleFit.lines.length * titleLH + 10;
      ctx.fillStyle = "rgba(255, 255, 255, 0.85)";
      ctx.font = `600 26px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, subtitle, tw), tx, subY);
      nextY = artY + artSize + 72;
    } else {
      const metaY = artY + artSize + 72;
      const titleFit = fitTitleLines(ctx, title, contentW, 54, 36, 800, 2);
      const titleLH = titleFit.fontSize * 1.14;
      ctx.textAlign = "left";
      ctx.fillStyle = "#ffffff";
      ctx.font = `800 ${titleFit.fontSize}px ${CARD_FONT}`;
      titleFit.lines.forEach((line, idx) => {
        ctx.fillText(line, padX, metaY + idx * titleLH);
      });
      ctx.fillStyle = "rgba(255, 255, 255, 0.84)";
      ctx.font = `600 28px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, subtitle, contentW), padX, metaY + titleFit.lines.length * titleLH + 10);
    }

    if (hasList) {
      drawTracklistRows(
        ctx,
        previewTracks,
        padX,
        nextY,
        contentW,
        isStory ? 74 : 62,
        "#ffffff",
        "rgba(255, 255, 255, 0.68)",
        isStory ? 29 : 25
      );
    }

    const footerY = height - (isStory ? 88 : 54);
    drawAudionWatermark(ctx, padX, footerY, {
      color: "rgba(255, 255, 255, 0.86)",
      accent: "#ffffff",
      fontSize: 22,
      align: "left",
    });

    ctx.textAlign = "right";
    ctx.fillStyle = "rgba(255, 255, 255, 0.72)";
    ctx.font = `600 20px ui-monospace, SFMono-Regular, Menlo, monospace`;
    ctx.fillText(kindLabel, width - padX, footerY);
  }

  // ─────────────────────────────────────────────────────────────────────────
  // THEME: PAPER EDITORIAL
  // ─────────────────────────────────────────────────────────────────────────
  function drawPaperCollectionCard(
    ctx: CanvasRenderingContext2D,
    width: number,
    height: number,
    kindLabel: string,
    title: string,
    subtitle: string,
    metaParts: string[],
    previewTracks: Track[],
    images: HTMLImageElement[]
  ) {
    const isStory = height > width;
    const palette = getDynamicPalette(images);
    const accent = palette[0] || AUDION_ACCENT;
    const hasList = previewTracks.length > 0;

    ctx.fillStyle = "#f7f5f0";
    ctx.fillRect(0, 0, width, height);

    const padX = 88;
    const contentW = width - padX * 2;
    const topY = isStory ? 112 : 74;

    ctx.fillStyle = accent;
    ctx.fillRect(padX, topY, 64, 6);
    ctx.textAlign = "right";
    ctx.fillStyle = "rgba(24, 24, 27, 0.5)";
    ctx.font = `600 20px ui-monospace, SFMono-Regular, Menlo, monospace`;
    ctx.fillText(truncateText(ctx, [kindLabel, ...metaParts].filter(Boolean).join(" · ").toUpperCase(), contentW - 120), width - padX, topY + 10);

    const artSize = isStory ? (hasList ? 520 : 720) : (hasList ? 300 : 500);
    const artX = isStory ? (width - artSize) / 2 : padX;
    const artY = topY + (isStory ? 76 : 52);

    ctx.save();
    ctx.shadowColor = "rgba(24, 24, 27, 0.14)";
    ctx.shadowBlur = 38;
    ctx.shadowOffsetY = 16;
    drawCoverArt(ctx, images, artX, artY, artSize, 14, "#e6e2d8");
    ctx.restore();

    let nextY = 0;
    if (isStory) {
      const metaY = artY + artSize + 72;
      const titleFit = fitTitleLines(ctx, title, contentW, 60, 40, 800, 2);
      const titleLH = titleFit.fontSize * 1.14;
      ctx.textAlign = "left";
      ctx.fillStyle = "#18181b";
      ctx.font = `800 ${titleFit.fontSize}px ${CARD_FONT}`;
      titleFit.lines.forEach((line, idx) => {
        ctx.fillText(line, padX, metaY + idx * titleLH);
      });
      const subY = metaY + titleFit.lines.length * titleLH + 10;
      ctx.fillStyle = "#52525b";
      ctx.font = `600 30px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, subtitle, contentW), padX, subY);
      nextY = subY + 68;
    } else if (hasList) {
      const tx = artX + artSize + 44;
      const tw = width - padX - tx;
      const titleFit = fitTitleLines(ctx, title, tw, 46, 32, 800, 3);
      const titleLH = titleFit.fontSize * 1.14;
      ctx.textAlign = "left";
      ctx.fillStyle = "#18181b";
      ctx.font = `800 ${titleFit.fontSize}px ${CARD_FONT}`;
      titleFit.lines.forEach((line, idx) => {
        ctx.fillText(line, tx, artY + 68 + idx * titleLH);
      });
      ctx.fillStyle = "#52525b";
      ctx.font = `600 26px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, subtitle, tw), tx, artY + 68 + titleFit.lines.length * titleLH + 10);
      nextY = artY + artSize + 72;
    } else {
      const metaY = artY + artSize + 68;
      const titleFit = fitTitleLines(ctx, title, contentW, 52, 34, 800, 2);
      const titleLH = titleFit.fontSize * 1.14;
      ctx.textAlign = "left";
      ctx.fillStyle = "#18181b";
      ctx.font = `800 ${titleFit.fontSize}px ${CARD_FONT}`;
      titleFit.lines.forEach((line, idx) => {
        ctx.fillText(line, padX, metaY + idx * titleLH);
      });
      ctx.fillStyle = "#52525b";
      ctx.font = `600 28px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, subtitle, contentW), padX, metaY + titleFit.lines.length * titleLH + 10);
    }

    if (hasList) {
      ctx.strokeStyle = "rgba(24, 24, 27, 0.12)";
      ctx.lineWidth = 2;
      ctx.beginPath();
      ctx.moveTo(padX, nextY - 32);
      ctx.lineTo(width - padX, nextY - 32);
      ctx.stroke();

      drawTracklistRows(
        ctx,
        previewTracks,
        padX,
        nextY,
        contentW,
        isStory ? 72 : 60,
        "#18181b",
        "#71717a",
        isStory ? 28 : 24
      );
    }

    const footerY = height - (isStory ? 88 : 54);
    ctx.strokeStyle = "rgba(24, 24, 27, 0.12)";
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.moveTo(padX, footerY - 38);
    ctx.lineTo(width - padX, footerY - 38);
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
  // THEME 3: INSTANT PRINT / POLAROID
  // ─────────────────────────────────────────────────────────────────────────
  function drawPolaroidCollectionCard(
    ctx: CanvasRenderingContext2D,
    width: number,
    height: number,
    kindLabel: string,
    title: string,
    subtitle: string,
    metaParts: string[],
    previewTracks: Track[],
    images: HTMLImageElement[]
  ) {
    const isStory = height > width;
    const palette = getDynamicPalette(images);
    const hasList = previewTracks.length > 0;

    ctx.fillStyle = "#111114";
    ctx.fillRect(0, 0, width, height);
    if (images.length > 0) {
      drawBlurredCover(ctx, images[0], width, height, { dimAlpha: 0.72, scale: 1.15 });
    }

    if (isStory) {
      const frameW = hasList ? 640 : 780;
      const pad = 38;
      const artSize = frameW - pad * 2;
      const frameH = artSize + pad + 172;
      const cx = width / 2;
      const cy = (hasList ? 110 : 260) + frameH / 2;

      ctx.save();
      ctx.translate(cx, cy);
      ctx.rotate(-0.025);
      ctx.shadowColor = "rgba(0, 0, 0, 0.65)";
      ctx.shadowBlur = 48;
      ctx.shadowOffsetY = 22;
      roundRect(ctx, -frameW / 2, -frameH / 2, frameW, frameH, 8);
      ctx.fillStyle = "#f4f1ea";
      ctx.fill();
      ctx.restore();

      ctx.save();
      ctx.translate(cx, cy);
      ctx.rotate(-0.025);
      const ax = -frameW / 2 + pad;
      const ay = -frameH / 2 + pad;
      drawCoverArt(ctx, images, ax, ay, artSize, 4, hexToRgba(palette[0] || "#3f3f46", 1));

      ctx.textAlign = "left";
      ctx.fillStyle = "#18181b";
      ctx.font = `700 34px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, title, artSize), ax, ay + artSize + 68);

      ctx.fillStyle = "#52525b";
      ctx.font = `500 24px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, [subtitle, ...metaParts].filter(Boolean).join(" · "), artSize), ax, ay + artSize + 108);
      ctx.restore();

      if (hasList) {
        drawTracklistRows(
          ctx,
          previewTracks,
          104,
          110 + frameH + 108,
          width - 208,
          72,
          "#f4f1ea",
          "rgba(244, 241, 234, 0.56)",
          28
        );
      }

      ctx.textAlign = "center";
      ctx.fillStyle = "rgba(244, 241, 234, 0.5)";
      ctx.font = `700 22px ${CARD_FONT}`;
      ctx.fillText(`AUDION · ${kindLabel}`, width / 2, height - 88);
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

      const innerX = cardX + 52;
      const innerW = cardW - 104;
      const topY = cardY + 52;

      if (hasList) {
        const artSize = 152;
        drawCoverArt(ctx, images, innerX, topY, artSize, 6, "#e4e0d8");

        const metaX = innerX + artSize + 28;
        const metaW = innerX + innerW - metaX;
        ctx.textAlign = "left";
        ctx.fillStyle = "#18181b";
        ctx.font = `800 36px ${CARD_FONT}`;
        ctx.fillText(truncateText(ctx, title, metaW), metaX, topY + 58);

        ctx.fillStyle = "#52525b";
        ctx.font = `500 24px ${CARD_FONT}`;
        ctx.fillText(truncateText(ctx, [subtitle, ...metaParts].filter(Boolean).join(" · "), metaW), metaX, topY + 102);

        ctx.strokeStyle = "rgba(24, 24, 27, 0.14)";
        ctx.lineWidth = 1.5;
        ctx.beginPath();
        ctx.moveTo(innerX, topY + artSize + 36);
        ctx.lineTo(innerX + innerW, topY + artSize + 36);
        ctx.stroke();

        drawTracklistRows(
          ctx,
          previewTracks,
          innerX,
          topY + artSize + 104,
          innerW,
          76,
          "#18181b",
          "#52525b",
          27
        );
      } else {
        const artSize = 520;
        const artX = cardX + (cardW - artSize) / 2;
        drawCoverArt(ctx, images, artX, topY, artSize, 6, "#e4e0d8");

        ctx.textAlign = "left";
        ctx.fillStyle = "#18181b";
        ctx.font = `800 38px ${CARD_FONT}`;
        ctx.fillText(truncateText(ctx, title, innerW), innerX, topY + artSize + 64);

        ctx.fillStyle = "#52525b";
        ctx.font = `500 26px ${CARD_FONT}`;
        ctx.fillText(truncateText(ctx, [subtitle, ...metaParts].filter(Boolean).join(" · "), innerW), innerX, topY + artSize + 108);
      }

      const footerY = cardY + cardH - 44;
      ctx.textAlign = "left";
      ctx.fillStyle = "rgba(24, 24, 27, 0.45)";
      ctx.font = `700 20px ${CARD_FONT}`;
      ctx.fillText("AUDION", innerX, footerY);
      ctx.textAlign = "right";
      ctx.fillText(`${kindLabel} ARCHIVE`, innerX + innerW, footerY);
    }
  }

  // ─────────────────────────────────────────────────────────────────────────
  // THEME 4: SWISS GRID
  // ─────────────────────────────────────────────────────────────────────────
  function drawSwissCollectionCard(
    ctx: CanvasRenderingContext2D,
    width: number,
    height: number,
    kindLabel: string,
    title: string,
    subtitle: string,
    metaParts: string[],
    previewTracks: Track[],
    images: HTMLImageElement[]
  ) {
    const isStory = height > width;
    const palette = getDynamicPalette(images);
    const accent = palette[0] || AUDION_ACCENT;
    const hasList = previewTracks.length > 0;

    ctx.fillStyle = "#0b0c10";
    ctx.fillRect(0, 0, width, height);

    const padX = 76;
    const innerW = width - padX * 2;
    const topY = isStory ? 110 : 72;
    const bottomY = height - (isStory ? 96 : 64);

    ctx.fillStyle = accent;
    ctx.fillRect(padX, topY, 96, 8);

    ctx.textAlign = "left";
    ctx.fillStyle = "rgba(255, 255, 255, 0.56)";
    ctx.font = `600 21px ui-monospace, SFMono-Regular, Menlo, monospace`;
    const headerTag = [kindLabel, ...metaParts].filter(Boolean).join(" · ").toUpperCase();
    ctx.fillText(truncateText(ctx, headerTag, innerW - 220), padX + 116, topY + 12);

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

    const thumbSize = isStory ? (hasList ? 220 : 680) : (hasList ? 160 : 500);
    const thumbY = topRuleY + 44;

    if (hasList) {
      drawCoverArt(ctx, images, padX, thumbY, thumbSize, 8);

      const colX = padX + thumbSize + 32;
      const colW = width - padX - colX;
      const titleFit = fitTitleLines(ctx, title, colW, isStory ? 48 : 40, 30, 800, 2);
      const titleLH = titleFit.fontSize * 1.12;

      ctx.textAlign = "left";
      ctx.fillStyle = "#ffffff";
      ctx.font = `800 ${titleFit.fontSize}px ${CARD_FONT}`;
      titleFit.lines.forEach((line, idx) => {
        ctx.fillText(line, colX, thumbY + 54 + idx * titleLH);
      });

      const subY = thumbY + 54 + titleFit.lines.length * titleLH + 8;
      ctx.fillStyle = "rgba(255, 255, 255, 0.65)";
      ctx.font = `500 ${isStory ? 26 : 22}px ${CARD_FONT}`;
      ctx.fillText(truncateText(ctx, subtitle, colW), colX, subY);

      const listRuleY = thumbY + thumbSize + 40;
      ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
      ctx.lineWidth = 2;
      ctx.beginPath();
      ctx.moveTo(padX, listRuleY);
      ctx.lineTo(width - padX, listRuleY);
      ctx.stroke();

      drawTracklistRows(
        ctx,
        previewTracks,
        padX,
        listRuleY + (isStory ? 76 : 64),
        innerW,
        isStory ? 84 : 74,
        "#ffffff",
        "rgba(255, 255, 255, 0.5)",
        isStory ? 30 : 27
      );
    } else {
      const artX = (width - thumbSize) / 2;
      drawCoverArt(ctx, images, artX, thumbY + 24, thumbSize, 8);

      const bottomRuleY = bottomY - (isStory ? 260 : 184);
      ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
      ctx.lineWidth = 2;
      ctx.beginPath();
      ctx.moveTo(padX, bottomRuleY);
      ctx.lineTo(width - padX, bottomRuleY);
      ctx.stroke();

      const titleY = bottomRuleY + (isStory ? 78 : 58);
      const titleFit = fitTitleLines(ctx, title, innerW, isStory ? 66 : 50, isStory ? 40 : 34, 800, 2);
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
      ctx.fillText(truncateText(ctx, subtitle, innerW), padX, subY);
    }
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
        addToast(`${isAlbum ? "Album" : "Playlist"} card copied to clipboard!`, "success");
      } else {
        await saveImage();
      }
    } catch (err) {
      console.error("[CollectionCard] Clipboard copy failed:", err);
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
      const cleanName = (collectionTitle || (isAlbum ? "Album" : "Playlist")).replace(/[\\/:*?"<>|]/g, "_");
      const fileName = `${cleanName} (${isAlbum ? "Album" : "Playlist"}).png`;

      try {
        await saveImageToGallery(base64Data, fileName);
        addToast(`${isAlbum ? "Album" : "Playlist"} card saved to gallery!`, "success");
      } catch (err) {
        console.warn("[CollectionCard] Gallery save failed, falling back to download:", err);
        const link = document.createElement("a");
        link.download = fileName;
        link.href = dataUrl;
        document.body.appendChild(link);
        link.click();
        link.remove();
        addToast(`${isAlbum ? "Album" : "Playlist"} card downloaded!`, "success");
      }
    } catch (err) {
      console.error("[CollectionCard] Image export failed:", err);
      addToast("Failed to export card", "error");
    } finally {
      isSaving = false;
    }
  }

  async function nativeShare() {
    try {
      const blob = await getCanvasBlob();
      if (!blob) return;
      const file = new File([blob], `Audion_${isAlbum ? "Album" : "Playlist"}.png`, { type: "image/png" });

      if (navigator.canShare && navigator.canShare({ files: [file] })) {
        await navigator.share({
          files: [file],
          title: collectionTitle,
          text: isAlbum
            ? `Listening to ${collectionTitle} by ${collectionSubtitle} on Audion`
            : `Check out the ${collectionTitle} playlist on Audion`,
        });
      } else {
        await copyToClipboard();
      }
    } catch (err) {
      console.warn("[CollectionCard] Native share aborted or failed:", err);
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
  ariaLabel={isAlbum ? "Shareable Album Card" : "Shareable Playlist Card"}
  title={isAlbum ? "Share Album" : "Share Playlist"}
  subtitle={headerSubtitle}
  {aspectRatio}
  {theme}
  {fontId}
  {textColor}
  caption={countTag}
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
      class:on={showTrackCount && Boolean(countTag)}
      disabled={!countTag}
      on:click={() => toggleOption("count")}
    >
      <span class="detail-meta">
        <span class="detail-name">Track count</span>
        <span class="detail-value">{countTag || "Unavailable"}</span>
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
        <span class="detail-name">Total runtime</span>
        <span class="detail-value">{durationTag || "Unavailable"}</span>
      </span>
      <span class="toggle-track" aria-hidden="true"><span class="toggle-knob"></span></span>
    </button>

    <button
      type="button"
      class="detail-row"
      class:on={showTracklist && loadedTracks.length > 0}
      disabled={loadedTracks.length === 0}
      on:click={() => toggleOption("tracklist")}
    >
      <span class="detail-meta">
        <span class="detail-name">Tracklist preview</span>
        <span class="detail-value">
          {loadedTracks.length > 0 ? `Top ${Math.min(loadedTracks.length, aspectRatio === "9:16" ? 5 : 4)}` : "Empty"}
        </span>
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
