<script lang="ts">
  import { tick, onDestroy } from "svelte";
  import {
    getAlbumArtSrc,
    getPlaylistTracks,
    getTracksByAlbum,
    proxyFetchBytes,
    saveImageToGallery,
    type Track,
  } from "$lib/api/tauri";
  import { resolveTrackCover } from "$lib/stores/library";
  import { customArtworks } from "$lib/stores/customArtwork";
  import { playlistCovers, getPlaylistCoverSync } from "$lib/stores/playlistCovers";
  import { addToast } from "$lib/stores/toast";
  import { isMobile, registerBackHandler } from "$lib/stores/mobile";
  import type { ShareCollectionTarget } from "$lib/stores/ui";
  import {
    modalBackdropTransition,
    responsiveModalInTransition,
    responsiveModalOutTransition,
  } from "$lib/motion";
  import Icon from "$lib/components/Icon.svelte";
  import { sheetDragDismiss } from "$lib/actions/sheetDrag";

  export let target: ShareCollectionTarget | null = null;
  export let onClose: () => void = () => {};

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

  function toggleOption(option: "count" | "duration" | "tracklist") {
    if (option === "count") showTrackCount = !showTrackCount;
    else if (option === "duration") showDuration = !showDuration;
    else showTracklist = !showTracklist;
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
        console.warn("[CollectionCard] Failed to proxy fetch cover:", e);
      }
    } else if (isTauriAssetUrl(src)) {
      try {
        const res = await fetch(src);
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        finalSrc = await blobToDataUrl(await res.blob());
      } catch (e) {
        console.warn("[CollectionCard] Failed to inline asset cover:", e);
      }
    }
    return new Promise((resolve, reject) => {
      const img = new Image();
      img.onload = () => resolve(img);
      img.onerror = reject;
      img.src = finalSrc;
    });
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
        return [await loadImage(primarySrc)];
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
      uniqueUrls.map((u) => loadImage(u).catch(() => null))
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

  function formatTotalDuration(sec: number): string {
    if (!sec || !Number.isFinite(sec) || sec <= 0) return "";
    const totalMins = Math.round(sec / 60);
    if (totalMins < 60) return `${Math.max(1, totalMins)} min`;
    const hrs = Math.floor(totalMins / 60);
    const mins = totalMins % 60;
    return mins > 0 ? `${hrs} hr ${mins} min` : `${hrs} hr`;
  }

  function formatTrackDuration(sec: number | null | undefined): string {
    if (!sec || !Number.isFinite(sec) || sec <= 0) return "";
    const mins = Math.floor(sec / 60);
    const secs = Math.floor(sec % 60);
    return `${mins}:${String(secs).padStart(2, "0")}`;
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

    if (theme === "vinyl") {
      drawVinylCollectionCard(ctx, width, height, kindLabel, collectionTitle, collectionSubtitle, metaParts, previewTracks, images);
    } else if (theme === "polaroid") {
      drawPolaroidCollectionCard(ctx, width, height, kindLabel, collectionTitle, collectionSubtitle, metaParts, previewTracks, images);
    } else if (theme === "swiss") {
      drawSwissCollectionCard(ctx, width, height, kindLabel, collectionTitle, collectionSubtitle, metaParts, previewTracks, images);
    } else {
      drawPosterCollectionCard(ctx, width, height, kindLabel, collectionTitle, collectionSubtitle, metaParts, previewTracks, images);
    }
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
    const accent = palette[0] || "#1db954";

    ctx.fillStyle = "#090a0e";
    ctx.fillRect(0, 0, width, height);

    if (images.length > 0) {
      ctx.save();
      const bgScale = Math.max(width / images[0].width, height / images[0].height) * 1.1;
      const bsw = images[0].width * bgScale;
      const bsh = images[0].height * bgScale;
      ctx.filter = "blur(68px) brightness(0.42) saturate(1.45)";
      ctx.drawImage(images[0], (width - bsw) / 2, (height - bsh) / 2, bsw, bsh);
      ctx.restore();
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
    ctx.fillStyle = "rgba(255, 255, 255, 0.56)";
    ctx.font = `700 22px ${CARD_FONT}`;
    ctx.textAlign = "center";
    ctx.fillText(`AUDION · ${kindLabel}`, width / 2, watermarkY);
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
      ctx.save();
      const s = Math.max(width / images[0].width, height / images[0].height) * 1.15;
      ctx.filter = "blur(90px) brightness(0.22) saturate(1.1)";
      ctx.drawImage(images[0], (width - images[0].width * s) / 2, (height - images[0].height * s) / 2, images[0].width * s, images[0].height * s);
      ctx.restore();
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
    const accent = palette[0] || "#1db954";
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
    class="collection-card-overlay"
    class:mobile-menu-backdrop={$isMobile}
    transition:modalBackdropTransition
    role="presentation"
    on:click|self={onClose}
  >
    <div
      class="collection-card-modal"
      class:mobile-menu-sheet={$isMobile}
      use:sheetDragDismiss={{ enabled: $isMobile, onClose }}
      in:responsiveModalInTransition
      out:responsiveModalOutTransition
      role="dialog"
      aria-modal="true"
      aria-label={isAlbum ? "Shareable Album Card" : "Shareable Playlist Card"}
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
            <span class="modal-title">{isAlbum ? "Share Album" : "Share Playlist"}</span>
            {#if collectionTitle}
              <span class="modal-subtitle">{collectionTitle}{collectionSubtitle ? ` · ${collectionSubtitle}` : ""}</span>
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
                  {aspectRatio === "1:1" ? "Square" : "Story"}{countTag ? ` · ${countTag}` : ""}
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
              {aspectRatio === "1:1" ? "Square (1:1)" : "Story (9:16)"}{countTag ? ` · ${countTag}` : ""}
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
                class:selected={showTrackCount}
                disabled={!countTag}
                on:click={() => toggleOption("count")}
              >
                <span class="detail-check">
                  {#if showTrackCount && countTag}
                    <Icon name="check" size={12} />
                  {/if}
                </span>
                <span class="detail-text">
                  <span class="detail-name">Track count</span>
                  <span class="detail-value">{countTag || "Unavailable"}</span>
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
                  <span class="detail-name">Total runtime</span>
                  <span class="detail-value">{durationTag || "Unavailable"}</span>
                </span>
              </button>

              <button
                type="button"
                class="detail-toggle"
                class:selected={showTracklist}
                disabled={loadedTracks.length === 0}
                on:click={() => toggleOption("tracklist")}
              >
                <span class="detail-check">
                  {#if showTracklist && loadedTracks.length > 0}
                    <Icon name="check" size={12} />
                  {/if}
                </span>
                <span class="detail-text">
                  <span class="detail-name">Tracklist preview</span>
                  <span class="detail-value">{loadedTracks.length > 0 ? `Top ${Math.min(loadedTracks.length, aspectRatio === "9:16" ? 5 : 4)}` : "Empty"}</span>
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
  .collection-card-overlay {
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

  .collection-card-modal {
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

  .collection-card-overlay.mobile-menu-backdrop {
    align-items: flex-end;
    padding: 0;
    background: rgba(0, 0, 0, 0.65);
    backdrop-filter: none;
    -webkit-backdrop-filter: none;
  }

  .collection-card-modal.mobile-menu-sheet {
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

  .collection-card-modal.mobile-menu-sheet .modal-body {
    grid-template-columns: 1fr;
    gap: 14px;
    padding: 14px 16px;
  }

  .collection-card-modal.mobile-menu-sheet .preview-panel {
    padding: 12px;
  }

  .collection-card-modal.mobile-menu-sheet .canvas-frame {
    max-width: 240px;
  }

  .collection-card-modal.mobile-menu-sheet .canvas-frame.story {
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

  .collection-card-modal.mobile-menu-sheet .action-bar {
    padding: 12px 16px calc(12px + var(--safe-area-bottom, 0px));
  }

  .collection-card-modal.mobile-menu-sheet .action-bar .btn-action.primary,
  .collection-card-modal.mobile-menu-sheet .action-bar .btn-action.secondary {
    flex: 1;
    min-height: 44px;
  }

  .collection-card-modal.mobile-menu-sheet .action-bar .btn-action.icon-only {
    width: 44px;
    height: 44px;
  }
</style>
