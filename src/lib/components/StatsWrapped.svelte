<script lang="ts">
    import { _, locale } from "svelte-i18n";
    import { get } from "svelte/store";
    import { appSettings } from "$lib/stores/settings";
    import { globalProviders } from "$lib/plugins/providers";
    import { tweened } from "svelte/motion";
    import { fade, scale, fly } from "svelte/transition";
    import { cubicOut, backOut } from "svelte/easing";
    import {
        topTracks,
        topArtists,
        topAlbums,
        statsSummary,
    } from "$lib/stores/activity";
    import {
        getTopGenresFromMb,
        proxyFetchBytes,
        saveImageToGallery,
    } from "$lib/api/tauri";
    import { getAlbumCoverFromTracks, resolveTrackCover } from "$lib/stores/library";
    import { failedImageUrls, markImageFailed, clearImageFailed } from "$lib/utils/imageRetry";
    import { isMobile } from "$lib/stores/mobile";
    import { addToast } from "$lib/stores/toast";
    import { formatTrackArtists } from "$lib/utils/artists";
    import Icon from "$lib/components/Icon.svelte";

    export let show = false;
    export let onClose: () => void = () => {};

    type RecapTheme = "poster" | "vinyl" | "polaroid" | "swiss";
    type RecapAspect = "9:16" | "1:1";

    const recapThemes: { id: RecapTheme; label: string }[] = [
        { id: "poster", label: "Poster" },
        { id: "vinyl", label: "Vinyl" },
        { id: "polaroid", label: "Print" },
        { id: "swiss", label: "Swiss" },
    ];

    const slides = [
        { id: "intro", title: "Your Recap" },
        { id: "top-tracks", title: "Top Tracks" },
        { id: "top-artist", title: "Top Artist" },
        { id: "summary", title: "Your Month in Music" },
        { id: "top-genre", title: "Your Sound" },
        { id: "final-recap", title: "The Full Picture" },
    ];

    let currentSlide = 0;
    let slideDir = 1;
    let canvas: HTMLCanvasElement;
    let recapPreviewCanvas: HTMLCanvasElement;
    let isExporting = false;
    let isCopying = false;
    let recapTheme: RecapTheme = "poster";
    let recapAspect: RecapAspect = "9:16";

    // Genre data from MusicBrainz
    let topGenres: [string, number][] = [];
    let genresLoading = false;
    let genresFetched = false;

    const prefersReducedMotion = () =>
        typeof window !== "undefined" &&
        window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;

    const animatedArtistPlays = tweened(0, { duration: 750, easing: cubicOut });
    const animatedMinutes = tweened(0, { duration: 850, easing: cubicOut });
    const animatedTotalPlays = tweened(0, { duration: 850, easing: cubicOut });
    const animatedArtistsCount = tweened(0, { duration: 850, easing: cubicOut });
    const animatedRing = tweened(0, { duration: 950, easing: cubicOut });

    $: summaryMetrics = (() => {
        const totalSeconds = $statsSummary?.total_duration_seconds || 0;
        const mins = Math.floor(totalSeconds / 60);
        const hours = Math.floor(mins / 60);
        const remMins = mins % 60;
        const plays = $statsSummary?.total_plays || 0;
        const avgMins = plays > 0 ? Math.max(0.1, totalSeconds / 60 / plays) : 0;

        let tier = "First Spark";
        let nextGoal = 60;
        if (mins >= 5000) {
            tier = "Sound Devotee";
            nextGoal = 10000;
        } else if (mins >= 1500) {
            tier = "Deep Listener";
            nextGoal = 5000;
        } else if (mins >= 500) {
            tier = "Daily Groove";
            nextGoal = 1500;
        } else if (mins >= 60) {
            tier = "Warm Rotation";
            nextGoal = 500;
        }

        const goalPct = Math.min(
            100,
            Math.max(mins > 0 ? 8 : 0, Math.round((mins / nextGoal) * 100))
        );

        const maxTrackPlays = $topTracks[0]?.play_count || 1;
        const rawBars = Array.from({ length: 7 }, (_, idx) => {
            const track = $topTracks[idx];
            if (!track) return 0.24 + (idx % 3) * 0.1;
            return Math.min(1, Math.max(0.28, track.play_count / maxTrackPlays));
        });

        return {
            mins,
            hours,
            remMins,
            plays,
            avgMins,
            tier,
            nextGoal,
            goalPct,
            artistsCount: $topArtists.length,
            tracksCount: $topTracks.length,
            sparkBars: rawBars,
        };
    })();

    $: if (show && currentSlide === 2) {
        const target = $topArtists[0]?.play_count || 0;
        const dur = prefersReducedMotion() ? 0 : 750;
        animatedArtistPlays.set(0, { duration: 0 });
        animatedArtistPlays.set(target, { duration: dur });
    }

    $: if (show && currentSlide === 3) {
        const dur = prefersReducedMotion() ? 0 : 900;
        animatedMinutes.set(0, { duration: 0 });
        animatedTotalPlays.set(0, { duration: 0 });
        animatedArtistsCount.set(0, { duration: 0 });
        animatedRing.set(0, { duration: 0 });
        animatedMinutes.set(summaryMetrics.mins, { duration: dur });
        animatedTotalPlays.set(summaryMetrics.plays, { duration: dur });
        animatedArtistsCount.set(summaryMetrics.artistsCount, { duration: dur });
        animatedRing.set(summaryMetrics.goalPct / 100, { duration: prefersReducedMotion() ? 0 : 1050 });
    }

    async function fetchGenres() {
        if (genresFetched || genresLoading) return;
        if (get(appSettings).offlineMode || !globalProviders.isProviderEnabled("metadata", "musicbrainz")) {
            return;
        }
        genresLoading = true;
        try {
            topGenres = await getTopGenresFromMb(5);
        } catch (e) {
            console.warn("[StatsWrapped] Genre fetch failed:", e);
        } finally {
            genresLoading = false;
            genresFetched = true;
        }
    }

    // Album cover collage / hero art for shareable recap (deduped by album_id and URL)
    let failedCoverUrls = new Set<string>();
    $: recapCovers = (() => {
        const urls: string[] = [];
        const seenUrls = new Set<string>();
        const seenAlbums = new Set<number>();
        const pushUrl = (u: string | null | undefined, albumId?: number | null) => {
            if (!u || seenUrls.has(u) || failedCoverUrls.has(u)) return;
            if (albumId && seenAlbums.has(albumId)) return;
            seenUrls.add(u);
            if (albumId) seenAlbums.add(albumId);
            urls.push(u);
        };
        for (const entry of $topAlbums) {
            if (urls.length >= 4) break;
            if (entry.album) {
                pushUrl(getAlbumCoverFromTracks(entry.album.id), entry.album.id);
            }
        }
        for (const item of $topTracks) {
            if (urls.length >= 4) break;
            pushUrl(resolveTrackCover(item.track), item.track.album_id);
        }
        return urls;
    })();

    // Best cover art representing #1 Top Artist for Slide 2 spotlight
    $: topArtistCover = (() => {
        const topName = ($topArtists[0]?.artist ?? "").toString().trim().toLowerCase();
        if (!topName) return recapCovers[0] ?? null;
        const albumMatch = $topAlbums.find((e) =>
            (e.album?.artist ?? "").toLowerCase().includes(topName)
        );
        if (albumMatch?.album) {
            const art = getAlbumCoverFromTracks(albumMatch.album.id);
            if (art) return art;
        }
        const trackMatch = $topTracks.find((t) =>
            (formatTrackArtists(t.track) || "").toLowerCase().includes(topName)
        );
        if (trackMatch) return resolveTrackCover(trackMatch.track);
        return recapCovers[0] ?? null;
    })();

    let wasShown = false;
    $: {
        if (show && !wasShown) {
            currentSlide = 0;
            slideDir = 1;
        }
        wasShown = show;
    }

    $: if (show && !genresFetched) fetchGenres();

    function handleKeydown(e: KeyboardEvent) {
        if (!show) return;
        if (e.key === "Escape") {
            e.preventDefault();
            onClose();
        } else if (e.key === "ArrowRight") {
            e.preventDefault();
            nextSlide();
        } else if (e.key === "ArrowLeft") {
            e.preventDefault();
            prevSlide();
        }
    }

    let swipeStartX = 0;
    let swipeStartY = 0;
    function handleSwipeStart(e: TouchEvent) {
        if (e.touches.length !== 1) return;
        swipeStartX = e.touches[0].clientX;
        swipeStartY = e.touches[0].clientY;
    }

    function handleSwipeEnd(e: TouchEvent) {
        if (e.changedTouches.length !== 1) return;
        const dx = e.changedTouches[0].clientX - swipeStartX;
        const dy = e.changedTouches[0].clientY - swipeStartY;
        if (Math.abs(dx) > 48 && Math.abs(dx) > Math.abs(dy) * 1.2) {
            if (dx < 0) nextSlide();
            else prevSlide();
        }
    }

    const monthSlug = new Intl.DateTimeFormat("en", { month: "long" })
        .format(new Date())
        .toLowerCase();

    $: currentMonthName = new Intl.DateTimeFormat($locale || "en", {
        month: "long",
    })
        .format(new Date())
        .replace(/^./u, (c) => c.toUpperCase());

    function goToSlide(index: number) {
        if (index < 0 || index >= slides.length || index === currentSlide) return;
        slideDir = index > currentSlide ? 1 : -1;
        currentSlide = index;
    }

    function nextSlide() {
        if (currentSlide < slides.length - 1) {
            slideDir = 1;
            currentSlide++;
        }
    }

    function prevSlide() {
        if (currentSlide > 0) {
            slideDir = -1;
            currentSlide--;
        }
    }

    function getArtistLabel(playCount: number): string {
        if (playCount > 100) return $_("recap.labelObsession");
        if (playCount > 50) return $_("recap.labelDailyBread");
        if (playCount > 20) return $_("recap.labelMoodMaker");
        return $_("recap.labelNewDiscovery");
    }

    function getFunFact(minutes: number): string {
        if (minutes > 10000) return $_("recap.funFactMoon");
        if (minutes > 5000) return $_("recap.funFactLotr");
        if (minutes > 1000) return $_("recap.funFactGym");
        return $_("recap.funFactStarting");
    }

    function formatMinutes(seconds: number): string {
        return Math.floor(seconds / 60).toLocaleString();
    }

    function isTauriAssetUrl(src: string): boolean {
        return (
            src.startsWith("asset:") ||
            /\/\/(asset|tauri)\.localhost(?::\d+)?\//i.test(src)
        );
    }

    function blobToDataUrl(blob: Blob): Promise<string> {
        return new Promise((resolve, reject) => {
            const reader = new FileReader();
            reader.onload = () => resolve(reader.result as string);
            reader.onerror = () => reject(reader.error);
            reader.readAsDataURL(blob);
        });
    }

    const imageCache = new Map<string, HTMLImageElement>();

    async function loadImage(src: string): Promise<HTMLImageElement> {
        const cached = imageCache.get(src);
        if (cached) return cached;

        const doLoad = async (): Promise<HTMLImageElement> => {
            let finalSrc = src;
            if (isTauriAssetUrl(src)) {
                try {
                    const resp = await fetch(src);
                    if (resp.ok) {
                        finalSrc = await blobToDataUrl(await resp.blob());
                    }
                } catch {
                    // Fall back to direct URL if fetch fails
                }
            } else if (src.startsWith("http")) {
                try {
                    const base64 = await proxyFetchBytes(src);
                    const ext = src.split(".").pop()?.toLowerCase();
                    const mime = ext === "png" ? "image/png" : "image/jpeg";
                    finalSrc = `data:${mime};base64,${base64}`;
                } catch (e) {
                    console.warn("[StatsWrapped] Proxy fetch failed for image:", src, e);
                }
            }

            const img = await new Promise<HTMLImageElement>((resolve, reject) => {
                const el = new Image();
                el.crossOrigin = "anonymous";
                el.onload = () => resolve(el);
                el.onerror = reject;
                el.src = finalSrc;
            });
            imageCache.set(src, img);
            return img;
        };

        return Promise.race([
            doLoad(),
            new Promise<HTMLImageElement>((_, reject) =>
                setTimeout(() => reject(new Error("Image load timeout")), 2000)
            ),
        ]);
    }

    // ─────────────────────────────────────────────────────────────────────────
    // Canvas Helpers (aligned with Share Lyrics card typography & quality)
    // ─────────────────────────────────────────────────────────────────────────
    const CARD_FONT = '"Inter", -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif';
    const MONO_FONT = 'ui-monospace, SFMono-Regular, Menlo, Consolas, monospace';

    function truncateText(ctx: CanvasRenderingContext2D, text: string, maxWidth: number): string {
        if (!text) return "";
        if (ctx.measureText(text).width <= maxWidth) return text;
        const ellipsis = "…";
        let low = 0;
        let high = text.length;
        while (low < high) {
            const mid = Math.ceil((low + high) / 2);
            const candidate = text.slice(0, mid).trimEnd() + ellipsis;
            if (ctx.measureText(candidate).width <= maxWidth) low = mid;
            else high = mid - 1;
        }
        return low > 0 ? text.slice(0, low).trimEnd() + ellipsis : ellipsis;
    }

    function roundRectPath(
        ctx: CanvasRenderingContext2D,
        x: number,
        y: number,
        w: number,
        h: number,
        r: number
    ) {
        const radius = Math.min(r, w / 2, h / 2);
        ctx.beginPath();
        ctx.moveTo(x + radius, y);
        ctx.arcTo(x + w, y, x + w, y + h, radius);
        ctx.arcTo(x + w, y + h, x, y + h, radius);
        ctx.arcTo(x, y + h, x, y, radius);
        ctx.arcTo(x, y, x + w, y, radius);
        ctx.closePath();
    }

    function drawImageCover(
        ctx: CanvasRenderingContext2D,
        img: HTMLImageElement,
        dx: number,
        dy: number,
        dw: number,
        dh: number
    ) {
        const iw = img.naturalWidth || img.width;
        const ih = img.naturalHeight || img.height;
        if (!iw || !ih) return;
        const targetRatio = dw / dh;
        const srcRatio = iw / ih;
        let sx = 0, sy = 0, sw = iw, sh = ih;
        if (srcRatio > targetRatio) {
            sw = ih * targetRatio;
            sx = (iw - sw) / 2;
        } else if (srcRatio < targetRatio) {
            sh = iw / targetRatio;
            sy = (ih - sh) / 2;
        }
        ctx.drawImage(img, sx, sy, sw, sh, dx, dy, dw, dh);
    }

    function drawSoftBlurredCover(
        ctx: CanvasRenderingContext2D,
        img: HTMLImageElement,
        width: number,
        height: number,
        alpha = 0.45
    ) {
        // Fast offscreen downsample blur (WebView-safe, no 70px filter stalls)
        const blurCanvas = document.createElement("canvas");
        blurCanvas.width = 48;
        blurCanvas.height = 48;
        const bctx = blurCanvas.getContext("2d");
        if (!bctx) return;
        bctx.drawImage(img, 0, 0, 48, 48);
        ctx.save();
        ctx.globalAlpha = alpha;
        ctx.imageSmoothingEnabled = true;
        ctx.imageSmoothingQuality = "high";
        const scale = Math.max(width / img.width, height / img.height) * 1.15;
        const sw = img.width * scale;
        const sh = img.height * scale;
        ctx.drawImage(blurCanvas, (width - sw) / 2, (height - sh) / 2, sw, sh);
        ctx.restore();
    }

    function extractCoverAccent(img: HTMLImageElement | null, fallback: string): string {
        if (!img) return fallback;
        try {
            const off = document.createElement("canvas");
            off.width = 4;
            off.height = 4;
            const octx = off.getContext("2d");
            if (!octx) return fallback;
            octx.drawImage(img, 0, 0, 4, 4);
            const data = octx.getImageData(0, 0, 4, 4).data;
            let bestR = 0, bestG = 0, bestB = 0, bestSat = -1;
            for (let i = 0; i < data.length; i += 4) {
                const r = data[i], g = data[i + 1], b = data[i + 2];
                const max = Math.max(r, g, b), min = Math.min(r, g, b);
                const sat = max === 0 ? 0 : (max - min) / max;
                if (max > 60 && sat > bestSat) {
                    bestSat = sat;
                    bestR = r; bestG = g; bestB = b;
                }
            }
            if (bestSat > 0.15) return `rgb(${bestR}, ${bestG}, ${bestB})`;
        } catch {
            // Tainted cover; keep CSS accent fallback
        }
        return fallback;
    }

    function drawCoverGridOrSingle(
        ctx: CanvasRenderingContext2D,
        covers: HTMLImageElement[],
        x: number,
        y: number,
        size: number,
        radius: number,
        accentColor: string
    ) {
        if (covers.length >= 4) {
            const gap = Math.round(size * 0.025);
            const cell = (size - gap) / 2;
            const coords = [
                [x, y],
                [x + cell + gap, y],
                [x, y + cell + gap],
                [x + cell + gap, y + cell + gap],
            ];
            for (let i = 0; i < 4; i++) {
                const [cx, cy] = coords[i];
                ctx.save();
                roundRectPath(ctx, cx, cy, cell, cell, Math.max(8, radius * 0.55));
                ctx.clip();
                drawImageCover(ctx, covers[i], cx, cy, cell, cell);
                ctx.restore();
            }
        } else if (covers.length >= 1) {
            ctx.save();
            roundRectPath(ctx, x, y, size, size, radius);
            ctx.clip();
            drawImageCover(ctx, covers[0], x, y, size, size);
            ctx.restore();
        } else {
            ctx.save();
            roundRectPath(ctx, x, y, size, size, radius);
            ctx.fillStyle = "rgba(255, 255, 255, 0.06)";
            ctx.fill();
            ctx.strokeStyle = accentColor;
            ctx.lineWidth = 3;
            ctx.beginPath();
            ctx.arc(x + size / 2, y + size / 2, size * 0.24, 0, Math.PI * 2);
            ctx.stroke();
            ctx.restore();
        }
    }

    function drawTwoColRankLists(
        ctx: CanvasRenderingContext2D,
        x1: number,
        x2: number,
        y: number,
        colW: number,
        rowStep: number,
        fontSize: number,
        labelColor: string,
        textColor: string,
        accentColor: string,
        maxRows: number
    ) {
        ctx.textAlign = "left";
        ctx.fillStyle = labelColor;
        ctx.font = `800 ${Math.max(16, Math.round(fontSize * 0.62))}px ${CARD_FONT}`;
        ctx.fillText($_("recap.topArtists").toUpperCase(), x1, y);
        ctx.fillText($_("recap.topSongs").toUpperCase(), x2, y);

        const rowStartY = y + Math.round(rowStep * 0.85);

        $topArtists.slice(0, maxRows).forEach((art, i) => {
            const ry = rowStartY + i * rowStep;
            ctx.fillStyle = accentColor;
            ctx.font = `900 ${fontSize}px ${CARD_FONT}`;
            ctx.fillText(`${i + 1}`, x1, ry);

            const raw = (art?.artist ?? $_("common.unknownArtist")).toString();
            ctx.fillStyle = textColor;
            ctx.font = `700 ${fontSize}px ${CARD_FONT}`;
            ctx.fillText(truncateText(ctx, raw, colW - 38), x1 + 36, ry);
        });

        $topTracks.slice(0, maxRows).forEach((item, i) => {
            const ry = rowStartY + i * rowStep;
            ctx.fillStyle = accentColor;
            ctx.font = `900 ${fontSize}px ${CARD_FONT}`;
            ctx.fillText(`${i + 1}`, x2, ry);

            const titleText = item.track.title || $_("common.unknownTrack");
            ctx.fillStyle = textColor;
            ctx.font = `700 ${fontSize}px ${CARD_FONT}`;
            ctx.fillText(truncateText(ctx, titleText, colW - 38), x2 + 36, ry);
        });
    }

    // ─────────────────────────────────────────────────────────────────────────
    // Shareable Recap Card Dispatcher (4 Unique Share-Lyrics-Aligned Layouts)
    // ─────────────────────────────────────────────────────────────────────────
    async function drawFinalRecap(ctx: CanvasRenderingContext2D, width = 1080, height = 1920) {
        const year = new Date().getFullYear().toString();
        const isSquare = height === 1080;
        const cssAccent =
            typeof window !== "undefined"
                ? getComputedStyle(document.documentElement).getPropertyValue("--accent-primary").trim()
                : "";
        const baseAccent = cssAccent || "#1db954";

        const loadedCovers = (
            await Promise.all(recapCovers.slice(0, 4).map((url) => loadImage(url).catch(() => null)))
        ).filter((img): img is HTMLImageElement => img !== null);

        let logoImg: HTMLImageElement | null = null;
        try {
            logoImg = await loadImage("/logo.png");
        } catch {}

        const accentColor = extractCoverAccent(loadedCovers[0] ?? null, baseAccent);
        const minutesVal = formatMinutes($statsSummary?.total_duration_seconds || 0);
        const playsVal = ($statsSummary?.total_plays || 0).toLocaleString();
        const genreVal = topGenres[0] ? topGenres[0][0] : $_("recap.musicFallback");
        const topArtistName = ($topArtists[0]?.artist ?? $_("common.unknownArtist")).toString();
        const topArtistPlays = $topArtists[0]?.play_count ?? 0;

        if (recapTheme === "vinyl") {
            drawVinylRecap(ctx, width, height, isSquare, year, accentColor, loadedCovers, logoImg, minutesVal, playsVal, genreVal, topArtistName, topArtistPlays);
        } else if (recapTheme === "polaroid") {
            drawPolaroidRecap(ctx, width, height, isSquare, year, accentColor, loadedCovers, logoImg, minutesVal, playsVal, genreVal, topArtistName, topArtistPlays);
        } else if (recapTheme === "swiss") {
            drawSwissRecap(ctx, width, height, isSquare, year, accentColor, loadedCovers, minutesVal, playsVal, genreVal, topArtistName, topArtistPlays);
        } else {
            drawPosterRecap(ctx, width, height, isSquare, year, accentColor, loadedCovers, logoImg, minutesVal, playsVal, genreVal, topArtistName, topArtistPlays);
        }
    }

    // THEME 1: EDITORIAL POSTER (Hero artwork bleed + headline + ruled rankings)
    function drawPosterRecap(
        ctx: CanvasRenderingContext2D,
        width: number,
        height: number,
        isSquare: boolean,
        year: string,
        accentColor: string,
        covers: HTMLImageElement[],
        logoImg: HTMLImageElement | null,
        minutesVal: string,
        playsVal: string,
        genreVal: string,
        topArtistName: string,
        topArtistPlays: number
    ) {
        ctx.fillStyle = "#08090d";
        ctx.fillRect(0, 0, width, height);

        if (covers[0]) {
            drawSoftBlurredCover(ctx, covers[0], width, height, 0.52);
        }

        const scrim = ctx.createLinearGradient(0, 0, 0, height);
        scrim.addColorStop(0, "rgba(8, 9, 13, 0.35)");
        scrim.addColorStop(isSquare ? 0.38 : 0.46, "rgba(8, 9, 13, 0.78)");
        scrim.addColorStop(1, "rgba(6, 7, 10, 0.96)");
        ctx.fillStyle = scrim;
        ctx.fillRect(0, 0, width, height);

        const padX = 76;
        const innerW = width - padX * 2;
        const headerY = isSquare ? 68 : 96;

        ctx.textAlign = "left";
        ctx.fillStyle = accentColor;
        ctx.font = `800 22px ${CARD_FONT}`;
        ctx.fillText(`${currentMonthName.toUpperCase()} ${year}`, padX, headerY);

        if (logoImg) {
            ctx.drawImage(logoImg, width - padX - 42, headerY - 30, 42, 42);
        }

        if (isSquare) {
            // 1:1 Square Poster: Left collage + Right Hero Artist & Stat stack, then Top Artists / Songs
            const artSize = 236;
            const artY = headerY + 34;

            ctx.save();
            ctx.shadowColor = "rgba(0,0,0,0.55)";
            ctx.shadowBlur = 32;
            ctx.shadowOffsetY = 12;
            roundRectPath(ctx, padX, artY, artSize, artSize, 20);
            ctx.fillStyle = "#161820";
            ctx.fill();
            ctx.restore();
            drawCoverGridOrSingle(ctx, covers, padX, artY, artSize, 20, accentColor);

            const infoX = padX + artSize + 36;
            const infoW = width - padX - infoX;
            ctx.fillStyle = "rgba(255, 255, 255, 0.58)";
            ctx.font = `700 18px ${CARD_FONT}`;
            ctx.fillText($_("recap.numberOneArtist").toUpperCase(), infoX, artY + 46);

            ctx.fillStyle = "#ffffff";
            ctx.font = `900 48px ${CARD_FONT}`;
            ctx.fillText(truncateText(ctx, topArtistName, infoW), infoX, artY + 102);

            ctx.fillStyle = accentColor;
            ctx.font = `700 24px ${CARD_FONT}`;
            ctx.fillText(`${topArtistPlays} ${$_("recap.plays")}`, infoX, artY + 144);

            ctx.fillStyle = "rgba(255, 255, 255, 0.72)";
            ctx.font = `600 22px ${CARD_FONT}`;
            ctx.fillText(
                truncateText(ctx, `${minutesVal} MIN · ${playsVal} PLAYS · ${genreVal.toUpperCase()}`, infoW),
                infoX,
                artY + 206
            );

            const ruleY = artY + artSize + 38;
            ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
            ctx.lineWidth = 2;
            ctx.beginPath();
            ctx.moveTo(padX, ruleY);
            ctx.lineTo(width - padX, ruleY);
            ctx.stroke();

            const listY = ruleY + 48;
            const colW = innerW * 0.47;
            drawTwoColRankLists(ctx, padX, padX + innerW * 0.52, listY, colW, 58, 28, "rgba(255,255,255,0.5)", "#ffffff", accentColor, 5);

            ctx.fillStyle = "rgba(255, 255, 255, 0.45)";
            ctx.font = `700 20px ${CARD_FONT}`;
            ctx.fillText("AUDION RECAP", padX, height - 48);
        } else {
            // 9:16 Story Poster: Centered 520px cover collage + bold artist hero + divider + 5 rows + 3 stats
            const artSize = 520;
            const artX = (width - artSize) / 2;
            const artY = headerY + 42;

            ctx.save();
            ctx.shadowColor = "rgba(0,0,0,0.65)";
            ctx.shadowBlur = 56;
            ctx.shadowOffsetY = 20;
            roundRectPath(ctx, artX, artY, artSize, artSize, 26);
            ctx.fillStyle = "#161820";
            ctx.fill();
            ctx.restore();
            drawCoverGridOrSingle(ctx, covers, artX, artY, artSize, 26, accentColor);

            const heroY = artY + artSize + 72;
            ctx.fillStyle = "rgba(255, 255, 255, 0.58)";
            ctx.font = `700 22px ${CARD_FONT}`;
            ctx.fillText($_("recap.numberOneArtist").toUpperCase(), padX, heroY);

            ctx.fillStyle = "#ffffff";
            ctx.font = `900 58px ${CARD_FONT}`;
            ctx.fillText(truncateText(ctx, topArtistName, innerW - 180), padX, heroY + 62);

            ctx.textAlign = "right";
            ctx.fillStyle = accentColor;
            ctx.font = `700 26px ${CARD_FONT}`;
            ctx.fillText(`${topArtistPlays} ${$_("recap.plays")}`, width - padX, heroY + 58);
            ctx.textAlign = "left";

            const ruleY = heroY + 96;
            ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
            ctx.lineWidth = 2;
            ctx.beginPath();
            ctx.moveTo(padX, ruleY);
            ctx.lineTo(width - padX, ruleY);
            ctx.stroke();

            const listY = ruleY + 56;
            const colW = innerW * 0.47;
            drawTwoColRankLists(ctx, padX, padX + innerW * 0.52, listY, colW, 74, 34, "rgba(255,255,255,0.5)", "#ffffff", accentColor, 5);

            // Bottom Stat Trio Bar
            const footerRuleY = height - 246;
            ctx.strokeStyle = "rgba(255, 255, 255, 0.14)";
            ctx.beginPath();
            ctx.moveTo(padX, footerRuleY);
            ctx.lineTo(width - padX, footerRuleY);
            ctx.stroke();

            const statCols = [
                { label: $_("recap.minutesListened").toUpperCase(), value: minutesVal, color: "#ffffff" },
                { label: $_("recap.totalPlays").toUpperCase(), value: playsVal, color: "#ffffff" },
                { label: $_("recap.topGenre").toUpperCase(), value: genreVal, color: accentColor },
            ];
            const statY = footerRuleY + 54;
            statCols.forEach((col, c) => {
                const sx = padX + c * (innerW / 3);
                ctx.fillStyle = "rgba(255, 255, 255, 0.52)";
                ctx.font = `800 18px ${CARD_FONT}`;
                ctx.fillText(col.label, sx, statY);
                ctx.fillStyle = col.color;
                ctx.font = `900 40px ${CARD_FONT}`;
                ctx.fillText(truncateText(ctx, col.value, innerW / 3 - 18), sx, statY + 50);
            });

            ctx.textAlign = "center";
            ctx.fillStyle = "rgba(255, 255, 255, 0.4)";
            ctx.font = `700 21px ${CARD_FONT}`;
            ctx.fillText("AUDION", width / 2, height - 62);
        }
    }

    // THEME 2: VINYL SLEEVE (Protruding grooved vinyl with album label + rankings)
    function drawVinylRecap(
        ctx: CanvasRenderingContext2D,
        width: number,
        height: number,
        isSquare: boolean,
        year: string,
        accentColor: string,
        covers: HTMLImageElement[],
        logoImg: HTMLImageElement | null,
        minutesVal: string,
        playsVal: string,
        genreVal: string,
        topArtistName: string,
        topArtistPlays: number
    ) {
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

        const jacketSize = isSquare ? 260 : 440;
        const discR = jacketSize * 0.48;
        const totalAssemblyW = jacketSize * 0.84 + discR;
        const jacketX = (width - totalAssemblyW) / 2;
        const jacketY = isSquare ? 68 : 132;
        const discCx = jacketX + jacketSize * 0.84;
        const discCy = jacketY + jacketSize / 2;

        // Protruding Vinyl Disc
        ctx.save();
        ctx.beginPath();
        ctx.arc(discCx, discCy, discR, 0, Math.PI * 2);
        ctx.fillStyle = "#101013";
        ctx.fill();

        for (let r = discR * 0.54; r < discR * 0.95; r += 8) {
            ctx.beginPath();
            ctx.arc(discCx, discCy, r, 0, Math.PI * 2);
            ctx.strokeStyle = "rgba(255, 255, 255, 0.055)";
            ctx.lineWidth = 1.4;
            ctx.stroke();
        }

        const labelR = discR * 0.36;
        ctx.save();
        ctx.beginPath();
        ctx.arc(discCx, discCy, labelR, 0, Math.PI * 2);
        ctx.clip();
        if (covers[0]) drawImageCover(ctx, covers[0], discCx - labelR, discCy - labelR, labelR * 2, labelR * 2);
        else {
            ctx.fillStyle = accentColor;
            ctx.fillRect(discCx - labelR, discCy - labelR, labelR * 2, labelR * 2);
        }
        ctx.restore();

        ctx.beginPath();
        ctx.arc(discCx, discCy, 8, 0, Math.PI * 2);
        ctx.fillStyle = "#000";
        ctx.fill();
        ctx.restore();

        // Jacket Sleeve
        ctx.save();
        ctx.shadowColor = "rgba(0, 0, 0, 0.78)";
        ctx.shadowBlur = 42;
        ctx.shadowOffsetX = -10;
        ctx.shadowOffsetY = 16;
        roundRectPath(ctx, jacketX, jacketY, jacketSize, jacketSize, 14);
        ctx.fillStyle = "#1b1c22";
        ctx.fill();
        ctx.restore();
        drawCoverGridOrSingle(ctx, covers.slice(0, 1), jacketX, jacketY, jacketSize, 14, accentColor);

        // Sleeve Metadata
        const padX = 80;
        const innerW = width - padX * 2;
        const metaY = jacketY + jacketSize + (isSquare ? 52 : 78);

        ctx.textAlign = "center";
        ctx.fillStyle = accentColor;
        ctx.font = `800 ${isSquare ? 18 : 22}px ${CARD_FONT}`;
        ctx.fillText(`${currentMonthName.toUpperCase()} ${year} · ${$_("recap.numberOneArtist").toUpperCase()}`, width / 2, metaY);

        ctx.fillStyle = "#ffffff";
        ctx.font = `900 ${isSquare ? 40 : 52}px ${CARD_FONT}`;
        ctx.fillText(truncateText(ctx, topArtistName, innerW), width / 2, metaY + (isSquare ? 44 : 58));

        const listY = metaY + (isSquare ? 104 : 138);
        const colW = innerW * 0.47;
        drawTwoColRankLists(
            ctx,
            padX,
            padX + innerW * 0.52,
            listY,
            colW,
            isSquare ? 52 : 76,
            isSquare ? 26 : 34,
            "rgba(255,255,255,0.5)",
            "#ffffff",
            accentColor,
            isSquare ? 4 : 5
        );

        // Centered Stats Footer
        const statY = height - (isSquare ? 68 : 134);
        ctx.textAlign = "center";
        ctx.fillStyle = "rgba(255, 255, 255, 0.78)";
        ctx.font = `700 ${isSquare ? 22 : 28}px ${CARD_FONT}`;
        ctx.fillText(
            truncateText(ctx, `${minutesVal} MIN  ·  ${playsVal} PLAYS  ·  ${genreVal.toUpperCase()}`, innerW),
            width / 2,
            statY
        );

        ctx.fillStyle = "rgba(255, 255, 255, 0.45)";
        ctx.font = `700 20px ${CARD_FONT}`;
        ctx.fillText("AUDION", width / 2, height - (isSquare ? 30 : 62));
    }

    // THEME 3: INSTANT PRINT / POLAROID (Warm archival studio print contrast)
    function drawPolaroidRecap(
        ctx: CanvasRenderingContext2D,
        width: number,
        height: number,
        isSquare: boolean,
        year: string,
        accentColor: string,
        covers: HTMLImageElement[],
        logoImg: HTMLImageElement | null,
        minutesVal: string,
        playsVal: string,
        genreVal: string,
        topArtistName: string,
        topArtistPlays: number
    ) {
        ctx.fillStyle = "#111114";
        ctx.fillRect(0, 0, width, height);
        if (covers[0]) {
            drawSoftBlurredCover(ctx, covers[0], width, height, 0.25);
        }

        if (isSquare) {
            // 1:1 Archival Paper Print Card centered in matte
            const cardX = 68;
            const cardY = 68;
            const cardW = width - cardX * 2;
            const cardH = height - cardY * 2;

            ctx.save();
            ctx.shadowColor = "rgba(0, 0, 0, 0.55)";
            ctx.shadowBlur = 44;
            ctx.shadowOffsetY = 18;
            roundRectPath(ctx, cardX, cardY, cardW, cardH, 10);
            ctx.fillStyle = "#f4f1ea";
            ctx.fill();
            ctx.restore();

            const innerX = cardX + 48;
            const innerW = cardW - 96;
            const artSize = 180;
            const topY = cardY + 48;
            drawCoverGridOrSingle(ctx, covers, innerX, topY, artSize, 8, "#52525b");

            const metaX = innerX + artSize + 30;
            const metaW = innerX + innerW - metaX;
            ctx.textAlign = "left";
            ctx.fillStyle = "#71717a";
            ctx.font = `700 20px ${CARD_FONT}`;
            ctx.fillText(`${currentMonthName.toUpperCase()} ${year}`, metaX, topY + 44);

            ctx.fillStyle = "#18181b";
            ctx.font = `900 42px ${CARD_FONT}`;
            ctx.fillText(truncateText(ctx, topArtistName, metaW), metaX, topY + 98);

            ctx.fillStyle = "#52525b";
            ctx.font = `600 24px ${CARD_FONT}`;
            ctx.fillText(`${topArtistPlays} ${$_("recap.plays")} · ${genreVal}`, metaX, topY + 142);

            const ruleY = topY + artSize + 34;
            ctx.strokeStyle = "rgba(24, 24, 27, 0.14)";
            ctx.lineWidth = 1.5;
            ctx.beginPath();
            ctx.moveTo(innerX, ruleY);
            ctx.lineTo(innerX + innerW, ruleY);
            ctx.stroke();

            drawTwoColRankLists(
                ctx,
                innerX,
                innerX + innerW * 0.52,
                ruleY + 44,
                innerW * 0.47,
                56,
                26,
                "#71717a",
                "#18181b",
                "#18181b",
                5
            );

            ctx.fillStyle = "#71717a";
            ctx.font = `700 20px ${CARD_FONT}`;
            ctx.fillText("AUDION ARCHIVE", innerX, cardY + cardH - 40);
            ctx.textAlign = "right";
            ctx.fillText(`${minutesVal} MIN · ${playsVal} PLAYS`, innerX + innerW, cardY + cardH - 40);
        } else {
            // 9:16 Tilted Instant Polaroid Top + Dark Matte Editorial Summary Bottom
            const frameW = 580;
            const pad = 32;
            const artSize = frameW - pad * 2;
            const frameH = artSize + pad + 148;
            const cx = width / 2;
            const cy = 112 + frameH / 2;

            ctx.save();
            ctx.translate(cx, cy);
            ctx.rotate(-0.03);
            ctx.shadowColor = "rgba(0, 0, 0, 0.65)";
            ctx.shadowBlur = 48;
            ctx.shadowOffsetY = 22;
            roundRectPath(ctx, -frameW / 2, -frameH / 2, frameW, frameH, 8);
            ctx.fillStyle = "#f4f1ea";
            ctx.fill();
            ctx.restore();

            ctx.save();
            ctx.translate(cx, cy);
            ctx.rotate(-0.03);
            const ax = -frameW / 2 + pad;
            const ay = -frameH / 2 + pad;
            drawCoverGridOrSingle(ctx, covers, ax, ay, artSize, 4, "#52525b");

            ctx.textAlign = "left";
            ctx.fillStyle = "#18181b";
            ctx.font = `800 34px ${CARD_FONT}`;
            ctx.fillText(truncateText(ctx, topArtistName, artSize), ax, ay + artSize + 64);

            ctx.fillStyle = "#52525b";
            ctx.font = `600 24px ${CARD_FONT}`;
            ctx.fillText(`${currentMonthName} ${year} · #1 Artist (${topArtistPlays} ${$_("recap.plays")})`, ax, ay + artSize + 104);
            ctx.restore();

            const padX = 88;
            const innerW = width - padX * 2;
            const listY = 112 + frameH + 92;
            drawTwoColRankLists(ctx, padX, padX + innerW * 0.52, listY, innerW * 0.47, 72, 32, "rgba(244,241,234,0.55)", "#f4f1ea", accentColor, 5);

            const footerY = height - 150;
            ctx.textAlign = "center";
            ctx.fillStyle = "#f4f1ea";
            ctx.font = `700 28px ${CARD_FONT}`;
            ctx.fillText(
                truncateText(ctx, `${minutesVal} MIN  ·  ${playsVal} PLAYS  ·  ${genreVal.toUpperCase()}`, innerW),
                width / 2,
                footerY
            );

            ctx.fillStyle = "rgba(244, 241, 234, 0.48)";
            ctx.font = `700 21px ${CARD_FONT}`;
            ctx.fillText("AUDION ARCHIVE PRINT", width / 2, height - 68);
        }
    }

    // THEME 4: SWISS GRID (Architectural type + accent stripe + data density)
    function drawSwissRecap(
        ctx: CanvasRenderingContext2D,
        width: number,
        height: number,
        isSquare: boolean,
        year: string,
        accentColor: string,
        covers: HTMLImageElement[],
        minutesVal: string,
        playsVal: string,
        genreVal: string,
        topArtistName: string,
        topArtistPlays: number
    ) {
        ctx.fillStyle = "#0b0c10";
        ctx.fillRect(0, 0, width, height);

        const padX = 72;
        const innerW = width - padX * 2;
        const topY = isSquare ? 64 : 96;

        ctx.fillStyle = accentColor;
        ctx.fillRect(padX, topY, 92, 8);

        ctx.textAlign = "left";
        ctx.fillStyle = "rgba(255, 255, 255, 0.62)";
        ctx.font = `600 20px ${MONO_FONT}`;
        ctx.fillText(`RECAP // ${currentMonthName.toUpperCase()} ${year}`, padX + 112, topY + 11);

        ctx.textAlign = "right";
        ctx.fillText("AUDION", width - padX, topY + 11);

        const topRuleY = topY + 38;
        ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.moveTo(padX, topRuleY);
        ctx.lineTo(width - padX, topRuleY);
        ctx.stroke();

        // Big Typographic Numbers Row
        const numY = topRuleY + (isSquare ? 88 : 118);
        ctx.textAlign = "left";
        ctx.fillStyle = "#ffffff";
        ctx.font = `900 ${isSquare ? 64 : 84}px ${CARD_FONT}`;
        ctx.fillText(`${minutesVal}m`, padX, numY);
        ctx.fillStyle = accentColor;
        ctx.fillText(`${playsVal}`, padX + innerW * 0.52, numY);

        ctx.fillStyle = "rgba(255, 255, 255, 0.52)";
        ctx.font = `700 18px ${MONO_FONT}`;
        ctx.fillText($_("recap.minutesListened").toUpperCase(), padX, numY + 34);
        ctx.fillText($_("recap.totalPlays").toUpperCase(), padX + innerW * 0.52, numY + 34);

        const midRuleY = numY + (isSquare ? 64 : 86);
        ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
        ctx.beginPath();
        ctx.moveTo(padX, midRuleY);
        ctx.lineTo(width - padX, midRuleY);
        ctx.stroke();

        const listY = midRuleY + (isSquare ? 52 : 76);
        drawTwoColRankLists(
            ctx,
            padX,
            padX + innerW * 0.52,
            listY,
            innerW * 0.47,
            isSquare ? 62 : 96,
            isSquare ? 28 : 36,
            "rgba(255,255,255,0.5)",
            "#ffffff",
            accentColor,
            5
        );

        // Bottom Colophon Strip with Cover Collage + #1 Artist + Top Genre
        const thumbSize = isSquare ? 116 : 164;
        const bottomRuleY = height - (isSquare ? 64 + thumbSize + 24 : 96 + thumbSize + 36);
        ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
        ctx.beginPath();
        ctx.moveTo(padX, bottomRuleY);
        ctx.lineTo(width - padX, bottomRuleY);
        ctx.stroke();

        const thumbY = bottomRuleY + (isSquare ? 24 : 36);
        drawCoverGridOrSingle(ctx, covers, padX, thumbY, thumbSize, 8, accentColor);

        const colX = padX + thumbSize + 28;
        const colW = width - padX - colX;
        ctx.textAlign = "left";
        ctx.fillStyle = "rgba(255, 255, 255, 0.56)";
        ctx.font = `600 18px ${MONO_FONT}`;
        ctx.fillText(`#1 ${$_("recap.topArtist").toUpperCase()} · ${genreVal.toUpperCase()}`, colX, thumbY + (isSquare ? 38 : 54));

        ctx.fillStyle = "#ffffff";
        ctx.font = `900 ${isSquare ? 36 : 48}px ${CARD_FONT}`;
        ctx.fillText(truncateText(ctx, topArtistName, colW), colX, thumbY + (isSquare ? 82 : 112));

        ctx.fillStyle = accentColor;
        ctx.font = `700 ${isSquare ? 20 : 24}px ${MONO_FONT}`;
        ctx.fillText(`${topArtistPlays} ${$_("recap.plays").toUpperCase()}`, colX, thumbY + (isSquare ? 112 : 152));
    }

    async function renderExportCanvas(): Promise<HTMLCanvasElement | null> {
        if (!canvas) return null;
        const ctx = canvas.getContext("2d");
        if (!ctx) return null;
        const exportWidth = 1080;
        const exportHeight = currentSlide === 5 && recapAspect === "1:1" ? 1080 : 1920;
        canvas.width = exportWidth;
        canvas.height = exportHeight;

        if (currentSlide === 5) {
            await drawFinalRecap(ctx, exportWidth, exportHeight);
        } else {
            // Slides 0..4 export in matching editorial poster aesthetic
            await drawFinalRecap(ctx, 1080, 1920);
        }
        return canvas;
    }

    async function getCanvasBlob(): Promise<Blob | null> {
        const rendered = await renderExportCanvas();
        if (!rendered) return null;
        return new Promise((resolve) => {
            rendered.toBlob((blob) => resolve(blob), "image/png");
        });
    }

    async function exportToImage() {
        if (isExporting) return;
        isExporting = true;
        try {
            const rendered = await renderExportCanvas();
            if (!rendered) return;
            const dataUrl = rendered.toDataURL("image/png");
            const base64Data = dataUrl.split(",")[1];
            const fileName = `audion-recap-${monthSlug}.png`;
            await saveImageToGallery(base64Data, fileName);
            addToast("Recap saved to gallery!", "success");
        } catch (error) {
            console.error("Export failed:", error);
            addToast("Failed to save recap image", "error");
        } finally {
            isExporting = false;
        }
    }

    async function copyToClipboard() {
        if (isCopying) return;
        isCopying = true;
        try {
            const blob = await getCanvasBlob();
            if (!blob) throw new Error("Canvas render failed");
            if (navigator.clipboard && (window as any).ClipboardItem) {
                await navigator.clipboard.write([
                    new (window as any).ClipboardItem({ "image/png": blob }),
                ]);
                addToast("Recap copied to clipboard!", "success");
            } else {
                await exportToImage();
            }
        } catch (err) {
            console.error("[StatsWrapped] Clipboard copy failed:", err);
            await exportToImage();
        } finally {
            isCopying = false;
        }
    }

    async function nativeShare() {
        try {
            const blob = await getCanvasBlob();
            if (!blob) return;
            const file = new File([blob], `audion-recap-${monthSlug}.png`, { type: "image/png" });
            if (navigator.canShare && navigator.canShare({ files: [file] })) {
                await navigator.share({
                    files: [file],
                    title: `${currentMonthName} Music Recap`,
                    text: "Check out my Audion listening recap",
                });
            } else {
                await copyToClipboard();
            }
        } catch (err) {
            console.warn("[StatsWrapped] Native share aborted or failed:", err);
        }
    }

    let previewRenderGen = 0;
    async function renderRecapPreview() {
        if (!recapPreviewCanvas || currentSlide !== 5 || !show) return;
        const gen = ++previewRenderGen;
        try {
            const w = 1080;
            const h = recapAspect === "1:1" ? 1080 : 1920;
            const pw = 540;
            const ph = recapAspect === "1:1" ? 540 : 960;
            if (recapPreviewCanvas.width !== pw || recapPreviewCanvas.height !== ph) {
                recapPreviewCanvas.width = pw;
                recapPreviewCanvas.height = ph;
            }

            const offscreen = document.createElement("canvas");
            offscreen.width = pw;
            offscreen.height = ph;
            const octx = offscreen.getContext("2d");
            if (!octx) return;
            octx.scale(0.5, 0.5);
            await drawFinalRecap(octx, w, h);

            if (gen !== previewRenderGen || !recapPreviewCanvas) return;
            const ctx = recapPreviewCanvas.getContext("2d");
            if (!ctx) return;
            ctx.clearRect(0, 0, pw, ph);
            ctx.drawImage(offscreen, 0, 0);
        } catch (err) {
            console.error("[StatsWrapped] Preview render failed:", err);
        }
    }

    $: if (
        show &&
        currentSlide === 5 &&
        recapPreviewCanvas &&
        (recapTheme ||
            recapAspect ||
            recapCovers ||
            $topArtists ||
            $topTracks ||
            $statsSummary ||
            topGenres)
    ) {
        void renderRecapPreview();
    }
</script>

<svelte:window on:keydown={handleKeydown} />

{#if show}
    <!-- svelte-ignore a11y-click-events-have-key-events a11y-no-static-element-interactions -->
    <div class="wrapped-overlay" on:click={onClose} transition:fade={{ duration: 240 }}>
        <div
            class="wrapped-container slide-{currentSlide}"
            on:click|stopPropagation
            on:touchstart={handleSwipeStart}
            on:touchend={handleSwipeEnd}
        >
            <header class="header">
                <div class="progress-bars" role="tablist" aria-label="Recap slides">
                    {#each slides as s, i}
                        <button
                            type="button"
                            class="bar-btn"
                            role="tab"
                            aria-selected={i === currentSlide}
                            aria-label={s.title}
                            on:click={() => goToSlide(i)}
                        >
                            <span class="bar" class:completed={i < currentSlide} class:active={i === currentSlide}></span>
                        </button>
                    {/each}
                </div>
                <div class="header-top-row">
                    <span class="header-step-label">{slides[currentSlide].title}</span>
                    <button type="button" class="close-btn" on:click={onClose} aria-label="Close">
                        <Icon name="x" size={20} strokeWidth={2.5} />
                    </button>
                </div>
            </header>

            <main class="content-view">
                {#key currentSlide}
                    {#if currentSlide === 0}
                        <div
                            class="slide intro-slide"
                            in:scale={{ duration: 520, start: 0.88, easing: cubicOut }}
                        >
                            <div class="logo-animation">
                                <div class="orb-ring"></div>
                                <div class="orb-ring delay"></div>
                                <div class="audion-orb"></div>
                                <img src="/logo.png" alt="" class="hero-logo" />
                            </div>
                            <div class="intro-text">
                                <span class="intro-kicker" in:fly={{ y: 16, duration: 420, delay: 120 }}>
                                    {currentMonthName.toUpperCase()} EDITION
                                </span>
                                <h2 in:fly={{ y: 32, duration: 520, delay: 220 }}>
                                    {$_("recap.yourRecap")}
                                </h2>
                                <p class="intro-sub" in:fly={{ y: 20, duration: 480, delay: 360 }}>
                                    {$_("recap.aboardAudion", { values: { month: currentMonthName } })}
                                </p>
                            </div>
                            <button
                                type="button"
                                class="intro-start-hint"
                                on:click={nextSlide}
                                in:fade={{ duration: 400, delay: 520 }}
                            >
                                <span>Start Story</span>
                                <Icon name="chevron-right" size={16} />
                            </button>
                        </div>
                    {:else if currentSlide === 1}
                        <div class="slide" in:fly={{ x: slideDir * 44, duration: 360, easing: cubicOut }}>
                            <h2 class="slide-title">{$_("recap.topTracks")}</h2>
                            {#if $topTracks.length === 0}
                                <div class="recap-empty-state">
                                    <Icon name="music" size={32} />
                                    <p>{$_("recap.genreEmptyHint")}</p>
                                </div>
                            {:else}
                                <div class="track-stack">
                                    {#each $topTracks.slice(0, 5) as item, i (`${item.track.id}-${i}`)}
                                        {@const trackCover = resolveTrackCover(item.track)}
                                        <div
                                            class="premium-track-item"
                                            class:top-one={i === 0}
                                            in:fly={{ y: 18, duration: 380, delay: i * 80, easing: cubicOut }}
                                        >
                                            <div class="track-rank-badge" class:accent={i === 0}>{i + 1}</div>
                                            <div class="track-cover-wrapper">
                                                {#if trackCover && !$failedImageUrls.has(trackCover)}
                                                    <img
                                                        src={trackCover}
                                                        alt=""
                                                        on:load={() => clearImageFailed(trackCover)}
                                                        on:error={() => markImageFailed(trackCover)}
                                                    />
                                                {:else}
                                                    <div class="cover-placeholder">
                                                        <Icon name="music" size={20} />
                                                    </div>
                                                {/if}
                                            </div>
                                            <div class="track-meta">
                                                <div class="track-name">{item.track.title}</div>
                                                <div class="track-artist">{formatTrackArtists(item.track)}</div>
                                            </div>
                                            {#if i === 0}
                                                <div class="mini-eq" aria-hidden="true">
                                                    <span></span><span></span><span></span>
                                                </div>
                                            {/if}
                                            <div class="track-plays">
                                                {item.play_count} <small>{$_("recap.plays")}</small>
                                            </div>
                                        </div>
                                    {/each}
                                </div>
                            {/if}
                        </div>
                    {:else if currentSlide === 2}
                        <div class="slide artist-slide" in:scale={{ duration: 440, start: 0.9, easing: cubicOut }}>
                            {#if $topArtists[0]}
                                <div class="artist-spotlight-art" in:scale={{ duration: 600, start: 0.72, easing: backOut }}>
                                    <div class="artist-vinyl-ring"></div>
                                    {#if topArtistCover && !$failedImageUrls.has(topArtistCover)}
                                        <img
                                            src={topArtistCover}
                                            alt={String($topArtists[0].artist)}
                                            class="artist-spot-img"
                                            on:load={() => clearImageFailed(topArtistCover)}
                                            on:error={() => markImageFailed(topArtistCover)}
                                        />
                                    {:else}
                                        <div class="artist-spot-placeholder">
                                            <Icon name="user" size={44} />
                                        </div>
                                    {/if}
                                </div>
                                <span class="personality-label" in:fly={{ y: 12, duration: 360, delay: 180 }}>
                                    {getArtistLabel($topArtists[0]?.play_count || 0)}
                                </span>
                                <h2 class="slide-kicker">{$_("recap.mostListened")}</h2>
                                <div class="artist-name-reveal" in:fly={{ y: 20, duration: 460, delay: 260 }}>
                                    {$topArtists[0].artist}
                                </div>
                                <div class="artist-plays-hero" in:fade={{ duration: 400, delay: 340 }}>
                                    <strong>{Math.round($animatedArtistPlays).toLocaleString()}</strong>
                                    <span>{$_("recap.playsThisMonth")}</span>
                                </div>
                            {:else}
                                <h2 class="slide-title">{$_("recap.mostListened")}</h2>
                                <div class="recap-empty-state">
                                    <Icon name="user" size={32} />
                                    <p>{$_("recap.genreEmptyHint")}</p>
                                </div>
                            {/if}
                        </div>
                    {:else if currentSlide === 3}
                        {@const gaugeRadius = 42}
                        {@const gaugeCirc = 2 * Math.PI * gaugeRadius}
                        <div class="slide summary-slide" in:fly={{ x: slideDir * 44, duration: 380, easing: cubicOut }}>
                            <div class="summary-header-row">
                                <div>
                                    <span class="slide-kicker">{currentMonthName.toUpperCase()} TELEMETRY</span>
                                    <h2 class="slide-title">{$_("recap.theNumbers")}</h2>
                                </div>
                                <span class="tier-pill">{summaryMetrics.tier}</span>
                            </div>

                            <div class="numbers-hero-card" in:scale={{ start: 0.94, duration: 420, delay: 70, easing: cubicOut }}>
                                <div class="hero-card-glow" aria-hidden="true"></div>
                                <div class="hero-metric-col">
                                    <span class="stat-label">{$_("recap.minutesListened")}</span>
                                    <span class="stat-val hero">{Math.round($animatedMinutes).toLocaleString()}</span>
                                    <div class="hero-sub-badges">
                                        <span class="sub-chip">
                                            <Icon name="clock" size={12} />
                                            {#if summaryMetrics.hours > 0}
                                                {summaryMetrics.hours}h {summaryMetrics.remMins}m
                                            {:else}
                                                {summaryMetrics.mins}m active
                                            {/if}
                                        </span>
                                        <span class="sub-chip muted">
                                            ~{summaryMetrics.avgMins.toFixed(1)}m / play
                                        </span>
                                    </div>
                                </div>

                                <div class="time-gauge" aria-label="Listening milestone dial">
                                    <div class="time-gauge-orbit" aria-hidden="true"></div>
                                    <svg viewBox="0 0 100 100" class="gauge-svg">
                                        <circle
                                            cx="50"
                                            cy="50"
                                            r={gaugeRadius}
                                            class="gauge-track"
                                        />
                                        <circle
                                            cx="50"
                                            cy="50"
                                            r={gaugeRadius}
                                            class="gauge-fill"
                                            stroke-dasharray={gaugeCirc}
                                            stroke-dashoffset={gaugeCirc * (1 - $animatedRing)}
                                        />
                                    </svg>
                                    <div class="gauge-center">
                                        <strong>{Math.round($animatedRing * 100)}%</strong>
                                        <span>to {summaryMetrics.nextGoal >= 1000 ? `${summaryMetrics.nextGoal / 1000}k` : summaryMetrics.nextGoal}m</span>
                                    </div>
                                </div>
                            </div>

                            <div class="numbers-mini-grid">
                                <div class="stat-card rhythm-card" in:fly={{ y: 20, duration: 420, delay: 160 }}>
                                    <div class="mini-card-top">
                                        <span class="stat-label">{$_("recap.totalPlays")}</span>
                                        <Icon name="bar-chart" size={14} />
                                    </div>
                                    <span class="stat-val compact">{Math.round($animatedTotalPlays).toLocaleString()}</span>
                                    <div class="play-rhythm-bars" aria-hidden="true">
                                        {#each summaryMetrics.sparkBars as h, idx}
                                            <span
                                                class="rhythm-bar"
                                                class:peak={idx === 0}
                                                style="--bar-h: {Math.round(h * 100)}%; --bar-delay: {220 + idx * 55}ms;"
                                            ></span>
                                        {/each}
                                    </div>
                                </div>

                                <div class="stat-card rotation-card" in:fly={{ y: 20, duration: 420, delay: 230 }}>
                                    <div class="mini-card-top">
                                        <span class="stat-label">In Rotation</span>
                                        <Icon name="disc" size={14} />
                                    </div>
                                    <div class="rotation-figures">
                                        <span class="stat-val compact">{Math.round($animatedArtistsCount)}</span>
                                        <span class="rotation-sub">
                                            artists · {summaryMetrics.tracksCount} tracks
                                        </span>
                                    </div>
                                    {#if recapCovers.length > 0}
                                        <div class="cover-stack" aria-hidden="true">
                                            {#each recapCovers.slice(0, 4).filter((c) => !$failedImageUrls.has(c)) as cover, ci}
                                                <img
                                                    src={cover}
                                                    alt=""
                                                    class="cover-stack-img"
                                                    style="--stack-i: {ci};"
                                                    on:load={() => clearImageFailed(cover)}
                                                    on:error={() => markImageFailed(cover)}
                                                />
                                            {/each}
                                        </div>
                                    {:else}
                                        <div class="cover-stack-empty">
                                            <span>Your mix of sounds</span>
                                        </div>
                                    {/if}
                                </div>
                            </div>

                            <div class="fun-fact-card" in:fly={{ y: 16, duration: 420, delay: 320 }}>
                                <div class="fact-badge" aria-hidden="true">
                                    <Icon name="sparkles" size={16} />
                                </div>
                                <div class="fact-body">
                                    <p class="fun-fact">{getFunFact(summaryMetrics.mins)}</p>
                                    <div class="milestone-progress" aria-hidden="true">
                                        <div
                                            class="milestone-progress-fill"
                                            style="width: {Math.round($animatedRing * 100)}%;"
                                        ></div>
                                    </div>
                                </div>
                            </div>
                        </div>
                    {:else if currentSlide === 4}
                        <div class="slide genre-slide" in:scale={{ duration: 460, start: 0.9, easing: cubicOut }}>
                            <h2 class="slide-kicker">{$_("recap.yourSound")}</h2>
                            {#if genresLoading}
                                <div class="genre-loading">
                                    <div class="genre-spinner"></div>
                                    <span>{$_("recap.discoveringGenres")}</span>
                                </div>
                            {:else if topGenres.length > 0}
                                <div class="genre-wave-wrap">
                                    <div class="genre-wave"></div>
                                    <div class="genre-wave delay"></div>
                                    <div class="top-genre-name" in:fly={{ y: 24, duration: 500, delay: 120 }}>
                                        {topGenres[0][0]}
                                    </div>
                                </div>
                                <p class="genre-label" in:fade={{ duration: 380, delay: 260 }}>
                                    {$_("recap.numberOneGenre")}
                                </p>
                                {#if topGenres.length > 1}
                                    <div class="genre-also" in:fly={{ y: 16, duration: 420, delay: 360 }}>
                                        <span class="also-label">{$_("recap.alsoInto")}</span>
                                        <div class="genre-pill-row">
                                            {#each topGenres.slice(1) as [genre], i}
                                                <span class="genre-pill" in:scale={{ start: 0.85, duration: 300, delay: 420 + i * 80 }}>
                                                    {genre}
                                                </span>
                                            {/each}
                                        </div>
                                    </div>
                                {/if}
                            {:else}
                                <div class="genre-empty">
                                    <p>{$_("recap.genreEmptyHint")}</p>
                                </div>
                            {/if}
                            <p class="mb-credit">{$_("recap.genresViaMusicBrainz")}</p>
                        </div>
                    {:else if currentSlide === 5}
                        <div class="slide final-slide" in:fade={{ duration: 300 }}>
                            <div class="recap-studio">
                                {#key `${recapTheme}-${recapAspect}`}
                                    <div
                                        class="recap-preview-frame"
                                        class:square={recapAspect === "1:1"}
                                        in:scale={{ start: 0.96, duration: 240, easing: cubicOut }}
                                    >
                                        <canvas
                                            bind:this={recapPreviewCanvas}
                                            class="recap-preview-canvas"
                                            aria-label="Shareable recap preview"
                                        ></canvas>
                                    </div>
                                {/key}

                                <!-- Share-Lyrics-Aligned Template & Aspect Controls -->
                                <div class="recap-controls" role="toolbar" aria-label="Recap template options">
                                    <div class="recap-themes-grid" role="group" aria-label="Template">
                                        {#each recapThemes as t (t.id)}
                                            <button
                                                type="button"
                                                class="recap-chip-btn"
                                                class:active={recapTheme === t.id}
                                                on:click={() => (recapTheme = t.id)}
                                            >
                                                {t.label}
                                            </button>
                                        {/each}
                                    </div>
                                    <div class="recap-ratio-group" role="group" aria-label="Aspect ratio">
                                        <button
                                            type="button"
                                            class="recap-ratio-btn"
                                            class:active={recapAspect === "9:16"}
                                            on:click={() => (recapAspect = "9:16")}
                                        >
                                            9:16
                                        </button>
                                        <button
                                            type="button"
                                            class="recap-ratio-btn"
                                            class:active={recapAspect === "1:1"}
                                            on:click={() => (recapAspect = "1:1")}
                                        >
                                            1:1
                                        </button>
                                    </div>
                                </div>
                            </div>
                        </div>
                    {/if}
                {/key}
            </main>

            {#if currentSlide === 5}
                <!-- Share Lyrics Style Action Footer on Result Card -->
                <footer class="share-studio-footer">
                    <button
                        type="button"
                        class="studio-nav-back"
                        on:click={prevSlide}
                        aria-label="Previous slide"
                    >
                        <Icon name="chevron-left" size={20} />
                    </button>
                    <button
                        type="button"
                        class="btn-action secondary"
                        on:click={exportToImage}
                        disabled={isExporting}
                    >
                        <Icon name="download" size={16} />
                        <span>{isExporting ? "Saving…" : "Save"}</span>
                    </button>
                    {#if $isMobile}
                        <button
                            type="button"
                            class="btn-action icon-only"
                            on:click={copyToClipboard}
                            disabled={isCopying}
                            title="Copy image"
                            aria-label="Copy image"
                        >
                            <Icon name="copy" size={16} />
                        </button>
                        <button type="button" class="btn-action primary" on:click={nativeShare}>
                            <Icon name="share" size={16} />
                            <span>Share</span>
                        </button>
                    {:else}
                        <button
                            type="button"
                            class="btn-action icon-only"
                            on:click={nativeShare}
                            title="Share"
                            aria-label="Share"
                        >
                            <Icon name="share" size={16} />
                        </button>
                        <button
                            type="button"
                            class="btn-action primary"
                            on:click={copyToClipboard}
                            disabled={isCopying}
                        >
                            <Icon name="copy" size={16} />
                            <span>{isCopying ? "Copying…" : "Copy image"}</span>
                        </button>
                    {/if}
                </footer>
            {:else}
                <footer class="footer">
                    <button
                        type="button"
                        class="nav-btn"
                        disabled={currentSlide === 0}
                        on:click={prevSlide}
                        aria-label="Previous"
                    >
                        <Icon name="chevron-left" size={24} strokeWidth={2.5} />
                    </button>
                    <button
                        type="button"
                        class="share-btn"
                        on:click={nextSlide}
                    >
                        <span>{currentSlide === 0 ? "Begin Recap" : "Next"}</span>
                        <Icon name="chevron-right" size={18} strokeWidth={2.5} />
                    </button>
                    <button
                        type="button"
                        class="nav-btn"
                        on:click={() => goToSlide(5)}
                        title="Skip to Summary Card"
                        aria-label="Jump to Share Card"
                    >
                        <Icon name="image" size={20} />
                    </button>
                </footer>
            {/if}
        </div>
        <canvas bind:this={canvas} style="display: none;"></canvas>
    </div>
{/if}

<style>
    .wrapped-overlay {
        position: fixed;
        inset: 0;
        background: rgba(5, 6, 9, 0.88);
        backdrop-filter: blur(14px);
        -webkit-backdrop-filter: blur(14px);
        z-index: var(--z-dialog, 5000);
        display: flex;
        justify-content: center;
        align-items: center;
        font-family: inherit;
    }

    .wrapped-container {
        width: 100%;
        max-width: 460px;
        height: 100dvh;
        display: flex;
        flex-direction: column;
        padding: var(--spacing-md) calc(18px + var(--safe-area-right, 0px)) var(--spacing-md) calc(18px + var(--safe-area-left, 0px));
        position: relative;
        overflow: hidden;
        color: #ffffff;
        background: #0a0b10;
        transition: background 0.6s ease;
    }

    .slide-0 {
        background: radial-gradient(circle at 50% 28%, color-mix(in srgb, var(--accent-primary) 22%, #0a0b10) 0%, #0a0b10 72%);
    }
    .slide-1 {
        background: radial-gradient(circle at 18% 18%, color-mix(in srgb, var(--accent-primary) 18%, #0a0b10) 0%, #0a0b10 70%);
    }
    .slide-2 {
        background: radial-gradient(circle at 50% 34%, color-mix(in srgb, var(--accent-primary) 24%, #0a0b10) 0%, #0a0b10 72%);
    }
    .slide-3 {
        background: radial-gradient(circle at 80% 30%, color-mix(in srgb, var(--accent-primary) 20%, #0a0b10) 0%, #0a0b10 70%);
    }
    .slide-4 {
        background: radial-gradient(circle at 50% 50%, color-mix(in srgb, var(--accent-primary) 22%, #0a0b10) 0%, #0a0b10 72%);
    }
    .slide-5 {
        background: #0c0d12;
    }

    :global(html.layout-desktop) .wrapped-container {
        border-radius: 28px;
        aspect-ratio: 9 / 16;
        height: min(92dvh, 840px);
        max-width: min(470px, 92vw);
        border: 1px solid rgba(255, 255, 255, 0.1);
        box-shadow: 0 32px 80px -16px rgba(0, 0, 0, 0.72);
    }

    /* ── Header & Interactive Story Bars ── */
    .header {
        position: relative;
        z-index: 100;
        flex-shrink: 0;
        padding-top: calc(4px + var(--safe-area-top, 0px));
        display: flex;
        flex-direction: column;
        gap: 10px;
    }

    .progress-bars {
        display: flex;
        gap: 6px;
    }

    .bar-btn {
        flex: 1;
        padding: 6px 0;
        background: none;
        border: none;
        cursor: pointer;
        display: flex;
        align-items: center;
    }

    .bar {
        display: block;
        width: 100%;
        height: 4px;
        border-radius: 999px;
        background: rgba(255, 255, 255, 0.2);
        transition: background-color 0.25s ease, transform 0.2s ease;
    }

    .bar.completed {
        background: rgba(255, 255, 255, 0.85);
    }

    .bar.active {
        background: var(--accent-primary, #6C5CE7);
        transform: scaleY(1.25);
    }

    .header-top-row {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
    }

    .header-step-label {
        font-size: 0.75rem;
        font-weight: 700;
        text-transform: uppercase;
        letter-spacing: 0.08em;
        color: rgba(255, 255, 255, 0.62);
    }

    .close-btn {
        background: rgba(255, 255, 255, 0.1);
        border: 1px solid rgba(255, 255, 255, 0.12);
        color: #ffffff;
        width: 40px;
        height: 40px;
        min-width: 40px;
        min-height: 40px;
        border-radius: 50%;
        display: flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
        transition: background-color var(--transition-fast), transform 0.16s ease;
    }

    .close-btn:active {
        transform: scale(0.92);
    }

    /* ── Slide Stage ── */
    .content-view {
        flex: 1;
        min-height: 0;
        display: flex;
        flex-direction: column;
        justify-content: safe center;
        position: relative;
        z-index: 10;
        overflow-y: auto;
        overflow-x: hidden;
        scrollbar-width: none;
        padding: 10px 0;
    }

    .content-view::-webkit-scrollbar {
        display: none;
    }

    .slide {
        display: flex;
        flex-direction: column;
        gap: 16px;
        max-height: 100%;
    }

    .slide-title {
        font-size: clamp(1.65rem, 6vw, 2.2rem);
        font-weight: 900;
        letter-spacing: -0.025em;
        line-height: 1.08;
        margin: 0;
    }

    .slide-kicker {
        font-size: 0.78rem;
        font-weight: 800;
        text-transform: uppercase;
        letter-spacing: 0.1em;
        color: rgba(255, 255, 255, 0.6);
        margin: 0;
    }

    /* ── Slide 0: Intro ── */
    .intro-slide {
        align-items: center;
        text-align: center;
        gap: 20px;
    }

    .logo-animation {
        position: relative;
        width: 148px;
        height: 148px;
        display: flex;
        align-items: center;
        justify-content: center;
    }

    .orb-ring {
        position: absolute;
        inset: 0;
        border-radius: 50%;
        border: 1.5px solid color-mix(in srgb, var(--accent-primary) 55%, transparent);
        animation: pulseRing 2.8s cubic-bezier(0.2, 0.6, 0.3, 1) infinite;
    }

    .orb-ring.delay {
        animation-delay: 1.4s;
    }

    .audion-orb {
        position: absolute;
        inset: 14px;
        background: radial-gradient(circle, color-mix(in srgb, var(--accent-primary) 42%, transparent) 0%, transparent 72%);
        border-radius: 50%;
        animation: breatheOrb 3.2s ease-in-out infinite;
    }

    .hero-logo {
        position: relative;
        z-index: 2;
        width: 78px;
        height: 78px;
        animation: logoFloat 4s ease-in-out infinite;
    }

    .intro-kicker {
        display: inline-block;
        font-size: 0.72rem;
        font-weight: 800;
        letter-spacing: 0.12em;
        color: var(--accent-primary);
        margin-bottom: 8px;
    }

    .intro-text h2 {
        font-size: clamp(2.1rem, 8vw, 3rem);
        font-weight: 900;
        letter-spacing: -0.03em;
        margin: 0 0 8px;
        line-height: 1.04;
    }

    .intro-sub {
        font-size: 0.95rem;
        color: rgba(255, 255, 255, 0.72);
        margin: 0;
    }

    .intro-start-hint {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 10px 18px;
        min-height: 44px;
        border-radius: 999px;
        border: 1px solid rgba(255, 255, 255, 0.16);
        background: var(--surface-subtle);
        color: #ffffff;
        font-size: 0.85rem;
        font-weight: 700;
        cursor: pointer;
    }

    /* ── Slide 1: Top Tracks ── */
    .track-stack {
        display: flex;
        flex-direction: column;
        gap: 10px;
    }

    .premium-track-item {
        display: flex;
        align-items: center;
        gap: 12px;
        background: rgba(255, 255, 255, 0.055);
        padding: 10px 14px;
        border-radius: 14px;
        border: 1px solid var(--border-subtle);
    }

    .premium-track-item.top-one {
        background: color-mix(in srgb, var(--accent-primary) 13%, rgba(255, 255, 255, 0.06));
        border-color: color-mix(in srgb, var(--accent-primary) 42%, transparent);
    }

    .track-rank-badge {
        font-size: 1.15rem;
        font-weight: 900;
        color: rgba(255, 255, 255, 0.52);
        width: 22px;
        text-align: center;
        font-variant-numeric: tabular-nums;
        flex-shrink: 0;
    }

    .track-rank-badge.accent {
        color: var(--accent-primary);
    }

    .track-cover-wrapper {
        width: 50px;
        height: 50px;
        border-radius: 8px;
        overflow: hidden;
        flex-shrink: 0;
        background: var(--surface-subtle);
        display: flex;
        align-items: center;
        justify-content: center;
    }

    .track-cover-wrapper img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    .track-meta {
        flex: 1;
        min-width: 0;
    }

    .track-name {
        font-weight: 700;
        font-size: 0.95rem;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .track-artist {
        font-size: 0.78rem;
        color: rgba(255, 255, 255, 0.68);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .mini-eq {
        display: inline-flex;
        align-items: flex-end;
        gap: 2px;
        height: 14px;
        flex-shrink: 0;
    }

    .mini-eq span {
        width: 2.5px;
        background: var(--accent-primary);
        border-radius: 2px;
        animation: eqDance 0.9s ease-in-out infinite;
    }
    .mini-eq span:nth-child(2) { animation-delay: 0.25s; }
    .mini-eq span:nth-child(3) { animation-delay: 0.45s; }

    .track-plays {
        font-weight: 700;
        font-size: 0.82rem;
        font-variant-numeric: tabular-nums;
        color: rgba(255, 255, 255, 0.88);
        flex-shrink: 0;
    }

    /* ── Slide 2: Top Artist Spotlight ── */
    .artist-slide {
        align-items: center;
        text-align: center;
        gap: 14px;
    }

    .artist-spotlight-art {
        position: relative;
        width: 148px;
        height: 148px;
        display: flex;
        align-items: center;
        justify-content: center;
        margin-bottom: 6px;
    }

    .artist-vinyl-ring {
        position: absolute;
        inset: -8px;
        border-radius: 50%;
        border: 1.5px dashed color-mix(in srgb, var(--accent-primary) 55%, transparent);
        animation: spinSlow 18s linear infinite;
    }

    .artist-spot-img,
    .artist-spot-placeholder {
        width: 100%;
        height: 100%;
        border-radius: 20px;
        object-fit: cover;
        background: var(--surface-subtle);
        box-shadow: 0 20px 44px rgba(0, 0, 0, 0.55);
        display: flex;
        align-items: center;
        justify-content: center;
    }

    .personality-label {
        font-size: 0.72rem;
        text-transform: uppercase;
        letter-spacing: 0.08em;
        background: var(--accent-primary);
        color: var(--text-on-accent, #000000);
        padding: 5px 14px;
        border-radius: var(--radius-full);
        font-weight: 800;
    }

    .artist-name-reveal {
        font-size: clamp(2rem, 8.5vw, 3.3rem);
        font-weight: 900;
        line-height: 1.02;
        letter-spacing: -0.03em;
        word-break: break-word;
    }

    .artist-plays-hero {
        font-size: 1rem;
        color: rgba(255, 255, 255, 0.78);
        display: flex;
        align-items: baseline;
        gap: 8px;
    }

    .artist-plays-hero strong {
        font-size: 1.6rem;
        font-weight: 900;
        color: var(--accent-primary);
        font-variant-numeric: tabular-nums;
    }

    /* ── Slide 3: Kinetic Numbers Bento ── */
    .summary-slide {
        justify-content: center;
        gap: 12px;
    }

    .summary-header-row {
        display: flex;
        align-items: flex-end;
        justify-content: space-between;
        gap: 10px;
    }

    .tier-pill {
        flex-shrink: 0;
        font-size: 0.68rem;
        font-weight: 800;
        letter-spacing: 0.08em;
        text-transform: uppercase;
        padding: 5px 11px;
        border-radius: var(--radius-full);
        background: color-mix(in srgb, var(--accent-primary) 18%, rgba(255, 255, 255, 0.06));
        border: 1px solid color-mix(in srgb, var(--accent-primary) 42%, transparent);
        color: var(--accent-primary);
    }

    .numbers-hero-card {
        position: relative;
        overflow: hidden;
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 14px;
        padding: 18px 18px;
        border-radius: 20px;
        background: linear-gradient(
            135deg,
            color-mix(in srgb, var(--accent-primary) 16%, rgba(255, 255, 255, 0.05)),
            rgba(255, 255, 255, 0.04) 65%
        );
        border: 1px solid color-mix(in srgb, var(--accent-primary) 38%, rgba(255, 255, 255, 0.12));
    }

    .hero-card-glow {
        position: absolute;
        top: -42px;
        right: -32px;
        width: 170px;
        height: 170px;
        border-radius: 50%;
        background: radial-gradient(
            circle,
            color-mix(in srgb, var(--accent-primary) 28%, transparent) 0%,
            transparent 70%
        );
        pointer-events: none;
    }

    .hero-metric-col {
        position: relative;
        z-index: 1;
        display: flex;
        flex-direction: column;
        gap: 4px;
        min-width: 0;
    }

    .hero-sub-badges {
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
        margin-top: 6px;
    }

    .sub-chip {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        padding: 3px 8px;
        border-radius: 999px;
        font-size: 0.7rem;
        font-weight: 700;
        background: rgba(255, 255, 255, 0.1);
        color: #ffffff;
    }

    .sub-chip.muted {
        background: rgba(255, 255, 255, 0.05);
        color: rgba(255, 255, 255, 0.72);
    }

    .time-gauge {
        position: relative;
        width: 96px;
        height: 96px;
        flex-shrink: 0;
        display: flex;
        align-items: center;
        justify-content: center;
    }

    .time-gauge-orbit {
        position: absolute;
        inset: -3px;
        border-radius: 50%;
        border: 1px dashed rgba(255, 255, 255, 0.16);
        animation: spinSlow 24s linear infinite;
        pointer-events: none;
    }

    .gauge-svg {
        width: 100%;
        height: 100%;
        transform: rotate(-90deg);
    }

    .gauge-track {
        fill: none;
        stroke: rgba(255, 255, 255, 0.1);
        stroke-width: 7;
    }

    .gauge-fill {
        fill: none;
        stroke: var(--accent-primary);
        stroke-width: 7;
        stroke-linecap: round;
        filter: drop-shadow(0 0 8px color-mix(in srgb, var(--accent-primary) 55%, transparent));
    }

    .gauge-center {
        position: absolute;
        inset: 0;
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        text-align: center;
        line-height: 1.05;
    }

    .gauge-center strong {
        font-size: 1.05rem;
        font-weight: 900;
        font-variant-numeric: tabular-nums;
    }

    .gauge-center span {
        font-size: 0.62rem;
        font-weight: 700;
        color: rgba(255, 255, 255, 0.62);
        text-transform: uppercase;
        letter-spacing: 0.04em;
    }

    .numbers-mini-grid {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 10px;
    }

    .stat-card {
        background: rgba(255, 255, 255, 0.055);
        border: 1px solid rgba(255, 255, 255, 0.1);
        padding: 14px;
        border-radius: 18px;
        display: flex;
        flex-direction: column;
        justify-content: space-between;
        gap: 8px;
        min-height: 126px;
    }

    .mini-card-top {
        display: flex;
        align-items: center;
        justify-content: space-between;
        color: rgba(255, 255, 255, 0.62);
    }

    .stat-val {
        font-size: clamp(2.1rem, 8.5vw, 3.1rem);
        font-weight: 900;
        line-height: 0.98;
        font-variant-numeric: tabular-nums;
        letter-spacing: -0.03em;
    }

    .stat-val.compact {
        font-size: clamp(1.75rem, 6.5vw, 2.3rem);
    }

    .stat-label {
        text-transform: uppercase;
        letter-spacing: 0.06em;
        font-size: 0.7rem;
        color: rgba(255, 255, 255, 0.68);
        font-weight: 700;
    }

    .play-rhythm-bars {
        display: flex;
        align-items: flex-end;
        gap: 5px;
        height: 30px;
        padding-top: 4px;
    }

    .rhythm-bar {
        flex: 1;
        height: var(--bar-h, 50%);
        border-radius: 4px 4px 2px 2px;
        background: rgba(255, 255, 255, 0.22);
        transform-origin: bottom;
        animation: barRise 520ms cubic-bezier(0.22, 1, 0.36, 1) var(--bar-delay, 200ms) both;
    }

    .rhythm-bar.peak {
        background: var(--accent-primary);
        box-shadow: 0 0 12px color-mix(in srgb, var(--accent-primary) 50%, transparent);
    }

    .rotation-figures {
        display: flex;
        align-items: baseline;
        gap: 6px;
        flex-wrap: wrap;
    }

    .rotation-sub {
        font-size: 0.72rem;
        font-weight: 600;
        color: rgba(255, 255, 255, 0.62);
    }

    .cover-stack {
        display: flex;
        align-items: center;
        padding-left: 2px;
    }

    .cover-stack-img {
        width: 30px;
        height: 30px;
        border-radius: 8px;
        object-fit: cover;
        border: 2px solid #14171c;
        box-shadow: 0 4px 10px rgba(0, 0, 0, 0.4);
        margin-left: -8px;
        background: rgba(255, 255, 255, 0.1);
    }

    .cover-stack-img:first-child {
        margin-left: 0;
        z-index: 4;
    }
    .cover-stack-img:nth-child(2) { z-index: 3; }
    .cover-stack-img:nth-child(3) { z-index: 2; }
    .cover-stack-img:nth-child(4) { z-index: 1; }

    .cover-stack-empty {
        font-size: 0.72rem;
        color: rgba(255, 255, 255, 0.45);
    }

    .fun-fact-card {
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 12px 14px;
        border-radius: 16px;
        background: rgba(255, 255, 255, 0.045);
        border: 1px solid var(--border-subtle);
    }

    .fact-badge {
        width: 34px;
        height: 34px;
        border-radius: 10px;
        flex-shrink: 0;
        display: flex;
        align-items: center;
        justify-content: center;
        background: color-mix(in srgb, var(--accent-primary) 18%, transparent);
        color: var(--accent-primary);
    }

    .fact-body {
        flex: 1;
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 7px;
    }

    .fun-fact {
        font-size: 0.85rem;
        font-weight: 600;
        color: rgba(255, 255, 255, 0.9);
        margin: 0;
        line-height: 1.38;
    }

    .milestone-progress {
        height: 4px;
        border-radius: 999px;
        background: rgba(255, 255, 255, 0.1);
        overflow: hidden;
    }

    .milestone-progress-fill {
        height: 100%;
        border-radius: 999px;
        background: linear-gradient(
            90deg,
            var(--accent-primary),
            color-mix(in srgb, var(--accent-primary) 60%, #ffffff)
        );
    }

    /* ── Slide 4: Genre Sound Waves ── */
    .genre-slide {
        align-items: center;
        text-align: center;
        justify-content: center;
        gap: 14px;
    }

    .genre-wave-wrap {
        position: relative;
        padding: 36px 24px;
        display: flex;
        align-items: center;
        justify-content: center;
    }

    .genre-wave {
        position: absolute;
        width: 190px;
        height: 190px;
        border-radius: 50%;
        border: 1px solid color-mix(in srgb, var(--accent-primary) 42%, transparent);
        animation: pulseRing 3s ease-out infinite;
        pointer-events: none;
    }

    .genre-wave.delay {
        animation-delay: 1.5s;
    }

    .top-genre-name {
        position: relative;
        z-index: 2;
        font-size: clamp(2.1rem, 8.5vw, 3.2rem);
        font-weight: 900;
        line-height: 1.05;
        color: var(--accent-primary);
        overflow-wrap: anywhere;
    }

    .genre-label {
        font-size: 0.78rem;
        color: rgba(255, 255, 255, 0.7);
        text-transform: uppercase;
        letter-spacing: 0.08em;
        margin: 0;
    }

    .genre-also {
        display: flex;
        flex-direction: column;
        align-items: center;
        gap: 8px;
        margin-top: 8px;
    }

    .also-label {
        font-size: 0.72rem;
        text-transform: uppercase;
        letter-spacing: 0.08em;
        color: rgba(255, 255, 255, 0.6);
    }

    .genre-pill-row {
        display: flex;
        flex-wrap: wrap;
        justify-content: center;
        gap: 8px;
    }

    .genre-pill {
        background: color-mix(in srgb, var(--accent-primary) 16%, transparent);
        border: 1px solid color-mix(in srgb, var(--accent-primary) 40%, transparent);
        color: #ffffff;
        padding: 6px 14px;
        border-radius: var(--radius-full);
        font-size: 0.82rem;
        font-weight: 600;
    }

    .mb-credit {
        font-size: 0.68rem;
        color: rgba(255, 255, 255, 0.45);
        text-transform: uppercase;
        letter-spacing: 0.06em;
        margin-top: auto;
    }

    /* ── Slide 5: Share Lyrics Aligned Studio ── */
    .final-slide {
        flex: 1;
        min-height: 0;
        justify-content: center;
    }

    .recap-studio {
        width: 100%;
        height: 100%;
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        gap: 12px;
        min-height: 0;
    }

    .recap-preview-frame {
        flex: 1 1 auto;
        min-height: 0;
        width: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
    }

    .recap-preview-canvas {
        max-height: 100%;
        max-width: 100%;
        width: auto;
        height: auto;
        border-radius: 16px;
        box-shadow: 0 18px 48px rgba(0, 0, 0, 0.6);
        border: 1px solid rgba(255, 255, 255, 0.12);
    }

    .recap-controls {
        width: 100%;
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 8px;
        flex-shrink: 0;
    }

    .recap-themes-grid {
        flex: 1;
        display: grid;
        grid-template-columns: repeat(4, minmax(0, 1fr));
        gap: 6px;
    }

    .recap-chip-btn {
        min-width: 0;
        min-height: 38px;
        padding: 0 6px;
        border-radius: 9px;
        border: 1px solid rgba(255, 255, 255, 0.12);
        background: rgba(255, 255, 255, 0.05);
        color: rgba(255, 255, 255, 0.72);
        font: inherit;
        font-size: 0.76rem;
        font-weight: 600;
        cursor: pointer;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        transition: border-color 0.15s ease, background 0.15s ease, color 0.15s ease;
    }

    .recap-chip-btn.active {
        border-color: var(--accent-primary, #6C5CE7);
        background: color-mix(in srgb, var(--accent-primary, #6C5CE7) 16%, transparent);
        color: var(--accent-primary, #6C5CE7);
    }

    .recap-ratio-group {
        flex-shrink: 0;
        display: grid;
        grid-template-columns: auto auto;
        padding: 3px;
        border-radius: 10px;
        background: var(--surface-subtle);
        border: 1px solid var(--border-subtle);
        gap: 2px;
    }

    .recap-ratio-btn {
        min-height: 32px;
        padding: 0 10px;
        border: 0;
        border-radius: 7px;
        background: transparent;
        color: rgba(255, 255, 255, 0.65);
        font: inherit;
        font-size: 0.74rem;
        font-weight: 600;
        cursor: pointer;
    }

    .recap-ratio-btn.active {
        background: #0d0e13;
        color: #ffffff;
    }

    /* ── Footers ── */
    .footer,
    .share-studio-footer {
        z-index: 100;
        flex-shrink: 0;
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 10px 0 calc(8px + var(--safe-area-bottom, 0px));
        border-top: 1px solid rgba(255, 255, 255, 0.07);
    }

    .footer {
        justify-content: space-between;
    }

    .nav-btn,
    .studio-nav-back {
        background: var(--surface-subtle);
        border: 1px solid rgba(255, 255, 255, 0.12);
        color: #ffffff;
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: 12px;
        display: flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
        transition: background-color 0.15s ease, transform 0.15s ease;
    }

    .nav-btn:disabled {
        opacity: 0.25;
        cursor: not-allowed;
    }

    .share-btn {
        flex: 1;
        background: var(--accent-primary, #6C5CE7);
        color: var(--text-on-accent, #000000);
        border: none;
        padding: 0 20px;
        height: 44px;
        border-radius: 12px;
        font-weight: 700;
        font-size: 0.9rem;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 6px;
        cursor: pointer;
    }

    .btn-action {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 8px;
        min-height: 44px;
        padding: 0 14px;
        border: none;
        border-radius: 10px;
        font: inherit;
        font-size: 0.82rem;
        font-weight: 650;
        cursor: pointer;
        transition: filter 0.15s ease, background 0.15s ease;
    }

    .btn-action.primary {
        flex: 1;
        background: var(--accent-primary, #6C5CE7);
        color: var(--text-on-accent, #000000);
    }

    .btn-action.secondary {
        background: var(--surface-subtle);
        color: #ffffff;
    }

    .btn-action.icon-only {
        min-width: 44px;
        padding: 0 12px;
        background: var(--surface-subtle);
        color: #ffffff;
    }

    .btn-action:disabled {
        opacity: 0.5;
        cursor: default;
    }

    .recap-empty-state,
    .genre-empty,
    .genre-loading {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        text-align: center;
        gap: 12px;
        padding: 28px 16px;
        color: rgba(255, 255, 255, 0.72);
    }

    .genre-spinner {
        width: 30px;
        height: 30px;
        border: 3px solid rgba(255, 255, 255, 0.15);
        border-top-color: var(--accent-primary);
        border-radius: 50%;
        animation: spinSlow 0.9s linear infinite;
    }

    @keyframes pulseRing {
        0% { transform: scale(0.85); opacity: 0.65; }
        100% { transform: scale(1.45); opacity: 0; }
    }

    @keyframes breatheOrb {
        0%, 100% { transform: scale(0.95); opacity: 0.8; }
        50% { transform: scale(1.1); opacity: 1; }
    }

    @keyframes logoFloat {
        0%, 100% { transform: translateY(0); }
        50% { transform: translateY(-6px); }
    }

    @keyframes spinSlow {
        to { transform: rotate(360deg); }
    }

    @keyframes eqDance {
        0%, 100% { height: 35%; }
        50% { height: 100%; }
    }

    @keyframes barRise {
        from { transform: scaleY(0.08); opacity: 0.25; }
        to { transform: scaleY(1); opacity: 1; }
    }

    @media (max-width: 430px) {
        .recap-controls {
            flex-direction: column;
            align-items: stretch;
        }

        .recap-themes-grid {
            grid-template-columns: repeat(2, minmax(0, 1fr));
        }

        .recap-ratio-group {
            align-self: flex-end;
        }

        .recap-chip-btn,
        .recap-ratio-btn {
            min-height: 44px;
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .orb-ring,
        .audion-orb,
        .hero-logo,
        .artist-vinyl-ring,
        .time-gauge-orbit,
        .rhythm-bar,
        .genre-wave,
        .genre-spinner,
        .mini-eq span {
            animation: none !important;
        }
    }
</style>
