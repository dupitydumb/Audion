<script lang="ts">
  import { _ } from "svelte-i18n";
  import { onMount, onDestroy } from "svelte";
  import { fade, fly, scale } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import { get } from "svelte/store";
  import { appSettings } from "$lib/stores/settings";
  import { globalProviders } from "$lib/plugins/providers";
  import {
    isInspectorOpen,
    activeInspectorTab,
    closeInspector,
    type InspectorTab,
  } from "$lib/stores/inspector";
  import { isBackgroundFrozen } from "$lib/stores/offstage";
  import {
    currentTrack,
    isPlaying,
    queue,
    queueIndex,
    clearUpcoming,
  } from "$lib/stores/player";
  import {
    albums,
    resolveTrackCover,
  } from "$lib/stores/library";
  import { failedImageUrls, markImageFailed, clearImageFailed } from "$lib/utils/imageRetry";
  import { customArtworks } from "$lib/stores/customArtwork";
  import {
    lyricsData,
    lyricsLoading,
    lyricsError,
    availableSources,
    selectedSource,
    initLyricsSync,
    destroyLyricsSync,
    switchLyricsSource,
    fetchLyricsForTrack,
    importLyricsContent,
    lyricsStore,
    lyricsScriptInfo,
    lyricsRomanizationEnabled,
    lyricsRomanizationLoading,
    toggleLyricsRomanization,
    type LyricsQueryOverride,
  } from "$lib/stores/lyrics";
  import { LYRICS_SOURCES, type LyricsSource } from "$lib/lyrics";
  import {
    isTauri,
    getAlbum,
    getAudioTelemetry,
    getArtistMusicBrainzInfo,
    type AudioTelemetry,
    type MbArtistInfo,
    type Track,
  } from "$lib/api/tauri";
  import { goToAlbumDetail, goToArtistDetail } from "$lib/stores/view";
  import { likedTrackIds, toggleLike } from "$lib/stores/liked";
  import { isFullScreen, isStatsForNerdsOpen, toggleFullScreen } from "$lib/stores/ui";
  import { addToast } from "$lib/stores/toast";
  import Icon from "$lib/components/Icon.svelte";
  import ArtistLinks from "$lib/components/ArtistLinks.svelte";
  import AudioQualityBadge from "$lib/components/AudioQualityBadge.svelte";
  import LyricsView from "$lib/components/LyricsView.svelte";
  import LyricCardModal from "$lib/components/LyricCardModal.svelte";
  import QueuePanel from "$lib/components/QueuePanel.svelte";

  // =========================================================================
  // Telemetry & Audio Specs
  // =========================================================================
  let telemetry: AudioTelemetry | null = null;
  let telemetryInterval: ReturnType<typeof setInterval> | null = null;

  async function fetchTelemetry() {
    if (!isTauri()) return;
    try {
      const data = await getAudioTelemetry();
      if (data) {
        telemetry = data;
      }
    } catch {
      // ignore
    }
  }

  function fetchIfVisible() {
    if (typeof document !== 'undefined' && document.hidden) return;
    void fetchTelemetry();
  }

  function startTelemetryPolling() {
    if (telemetryInterval) return;
    fetchIfVisible();
    telemetryInterval = setInterval(fetchIfVisible, 3000);
  }

  function stopTelemetryPolling() {
    if (telemetryInterval) {
      clearInterval(telemetryInterval);
      telemetryInterval = null;
    }
  }

  $: if ($isInspectorOpen && $activeInspectorTab === "now_playing" && $isPlaying && !$isBackgroundFrozen) {
    startTelemetryPolling();
    if ($currentTrack?.id) {
      fetchIfVisible();
    }
  } else {
    stopTelemetryPolling();
    if ($isInspectorOpen && $activeInspectorTab === "now_playing" && $currentTrack?.id && !$isBackgroundFrozen) {
      fetchIfVisible();
    }
  }

  // =========================================================================
  // Cover Art Resolution
  // =========================================================================
  let albumArt: string | null = null;
  let coverAnimKey = "placeholder";

  function preloadCoverUrl(url: string): Promise<void> {
    if (typeof Image === "undefined") return Promise.resolve();
    return new Promise((resolve) => {
      const img = new Image();
      img.onload = () => {
        if (typeof img.decode === "function") {
          img.decode().catch(() => {}).finally(() => resolve());
        } else {
          resolve();
        }
      };
      img.onerror = () => resolve();
      img.src = url;
    });
  }

  $: if ($currentTrack) {
    void loadCover($currentTrack, $customArtworks);
  } else {
    albumArt = null;
    coverAnimKey = "placeholder";
  }

  // Preload next track's cover so clicking Next animates immediately
  $: if ($isInspectorOpen && $queue.length > 0) {
    const nextTrackObj = $queue[$queueIndex + 1];
    if (nextTrackObj) {
      const nextSrc = resolveTrackCover(nextTrackObj);
      if (nextSrc) {
        const pre = new Image();
        pre.src = nextSrc;
      }
    }
  }

  async function loadCover(track: Track, _customs?: unknown) {
    try {
      let src = resolveTrackCover(track);
      if (!src && track.album_id) {
        const album = await getAlbum(track.album_id);
        if (get(currentTrack)?.id !== track.id) return;
        src = resolveTrackCover(track, album);
      }
      if (src) {
        await preloadCoverUrl(src);
        if (get(currentTrack)?.id !== track.id) return;
      }
      albumArt = src;
      coverAnimKey = `${track.id}:${src || "placeholder"}`;
    } catch {
      if (get(currentTrack)?.id !== track.id) return;
      albumArt = null;
      coverAnimKey = `${track.id}:placeholder`;
    }
  }

  // =========================================================================
  // Artist MusicBrainz Bio & Info
  // =========================================================================
  let mbInfo: MbArtistInfo | null = null;
  let loadingBio = false;
  let lastBioArtist = "";
  let bioExpanded = false;

  $: isCurrentLiked = $currentTrack ? $likedTrackIds.has($currentTrack.id) : false;

  async function fetchArtistBio(artistName?: string | null) {
    if (!artistName || !isTauri()) {
      mbInfo = null;
      return;
    }
    if (get(appSettings).offlineMode || !globalProviders.isProviderEnabled("metadata", "musicbrainz")) {
      mbInfo = null;
      return;
    }
    const cleanName = artistName.trim();
    if (!cleanName || cleanName === lastBioArtist) return;
    lastBioArtist = cleanName;
    bioExpanded = false;
    loadingBio = true;
    try {
      mbInfo = await getArtistMusicBrainzInfo(cleanName);
    } catch {
      mbInfo = null;
    } finally {
      loadingBio = false;
    }
  }

  $: if ($isInspectorOpen && $activeInspectorTab === "now_playing" && $currentTrack?.artist) {
    void fetchArtistBio($currentTrack.artist);
  } else if (!$currentTrack?.artist) {
    mbInfo = null;
    lastBioArtist = "";
  }

  // Format sample rate into clean readable string
  function formatSampleRate(hz?: number | null): string {
    if (!hz || hz <= 0) return "—";
    if (hz >= 1000) {
      const khz = (hz / 1000).toFixed(hz % 1000 === 0 ? 0 : 1);
      return `${khz} kHz`;
    }
    return `${hz} Hz`;
  }

  const LOSSLESS_CODECS = new Set([
    "FLAC",
    "ALAC",
    "WAV",
    "AIFF",
    "DSD",
    "PCM",
  ]);

  $: rawCodec = (telemetry?.codec && telemetry.codec !== "None" ? telemetry.codec : $currentTrack?.format || "").toUpperCase();
  $: isLossless = LOSSLESS_CODECS.has(rawCodec);
  $: bitDepthDisplay = telemetry?.bit_depth
    ? `${telemetry.bit_depth}-bit`
    : "—";
  $: sampleRateDisplay = telemetry?.sample_rate
    ? formatSampleRate(telemetry.sample_rate)
    : "—";
  $: channelsDisplay = telemetry?.channels
    ? telemetry.channels === 1
      ? "Mono (1 ch)"
      : telemetry.channels === 2
      ? "Stereo (2 ch)"
      : `${telemetry.channels} ch`
    : "—";

  // =========================================================================
  // Lyrics Handling & Source Menu
  // =========================================================================
  let sourceMenuOpen = false;

  $: ALL_SOURCE_LABELS = {
    user: $_("lyrics.imported", { default: "Imported" }),
    embedded: $_("lyrics.embedded", { default: "Embedded" }),
    ...Object.fromEntries(
      LYRICS_SOURCES.map((s: LyricsSource) => [s.id, s.label])
    ),
  } as Record<string, string>;

  $: showSourcePicker =
    LYRICS_SOURCES.length > 1 || $availableSources.includes("embedded");
  $: activeSourceLabel = $lyricsData
    ? ALL_SOURCE_LABELS[$lyricsData.source] ?? $lyricsData.source
    : $selectedSource
    ? ALL_SOURCE_LABELS[$selectedSource] ?? $selectedSource
    : "";

  $: hasLineSync =
    !!$lyricsData &&
    !$lyricsData.hasWordSync &&
    !$lyricsData.hasSyllableSync &&
    $lyricsData.lines.some((l) => l.time > 0);

  function handleClearUpcoming() {
    if (upcomingCount <= 0) return;
    if (confirm($_("player.clearUpcomingConfirm", { default: "Clear all upcoming tracks from the queue?" }))) {
      clearUpcoming();
    }
  }

  async function handleSourceSelect(sourceId: string) {
    sourceMenuOpen = false;
    if ($lyricsData?.source === sourceId) return;
    selectedSource.set(sourceId);
    await switchLyricsSource(sourceId);
  }

  async function handleDeleteSource(sourceId: string, label: string, event: MouseEvent) {
    event.stopPropagation();
    const ok = await lyricsStore.deleteLyricsForSource(sourceId);
    if (ok) {
      addToast(`Deleted ${label} lyrics`, "success");
    } else {
      addToast(`Failed to delete ${label} lyrics`, "error");
    }
  }

  // Lyric Card Modal & Lyrics Import
  let showLyricCardModal = false;
  const IMPORT_ACCEPT = ".lrc,.ttml,.xml,.srt,.json";

  async function handleImportLyrics() {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = IMPORT_ACCEPT;
    input.style.display = "none";
    document.body.appendChild(input);
    input.click();
    await new Promise((resolve) => {
      input.onchange = resolve;
    });
    const file = input.files?.[0];
    document.body.removeChild(input);
    if (!file) return;

    const reader = new FileReader();
    reader.onload = async (e) => {
      const content = e.target?.result as string;
      if (!content) return;
      const ext = file.name.split(".").pop()?.toLowerCase() ?? "lrc";
      const format: "lrc" | "ttml" | "srt" | "json" =
        ext === "ttml" || ext === "xml"
          ? "ttml"
          : ext === "srt"
            ? "srt"
            : ext === "json"
              ? "json"
              : "lrc";
      await importLyricsContent(content, format);
      addToast($_("lyrics.importedSuccess", { default: "Lyrics imported successfully" }), "success");
    };
    reader.readAsText(file);
  }

  // Custom search query for lyrics
  $: defaultQueryText = $currentTrack
    ? `${$currentTrack.title || "Unknown"} - ${$currentTrack.artist || "Unknown"}`
    : "";

  let customQueryInput = "";
  let customQueryChanged = false;
  let customQueryTrackPath: string | null = null;
  let customQueryDebounce: ReturnType<typeof setTimeout> | null = null;

  $: if ($currentTrack && $currentTrack.path !== customQueryTrackPath) {
    customQueryTrackPath = $currentTrack.path;
    customQueryInput = defaultQueryText;
    customQueryChanged = false;
  }

  function handleCustomQueryInput() {
    customQueryChanged = false;
    if (customQueryDebounce) clearTimeout(customQueryDebounce);
    customQueryDebounce = setTimeout(() => {
      const trimmed = customQueryInput.trim();
      customQueryChanged = trimmed.length > 0 && trimmed !== defaultQueryText.trim();
    }, 200);
  }

  async function retryWithCustomQuery() {
    if (!$currentTrack) return;
    if (customQueryDebounce) clearTimeout(customQueryDebounce);

    const resolved = customQueryInput
      .replace(/\$title/gi, $currentTrack.title ?? "")
      .replace(/\$artist/gi, $currentTrack.artist ?? "")
      .replace(/\$album/gi, $currentTrack.album ?? "")
      .trim();

    if (!resolved) return;

    let title = resolved;
    let artist: string | undefined;
    const sepIdx = resolved.indexOf(" - ");
    if (sepIdx !== -1) {
      title = resolved.slice(0, sepIdx).trim();
      artist = resolved.slice(sepIdx + 3).trim();
    }

    customQueryChanged = false;
    const override: LyricsQueryOverride = { title, artist };
    await fetchLyricsForTrack(override);
  }

  // =========================================================================
  // Tab Switch Direction
  // =========================================================================
  const TAB_ORDER: Record<InspectorTab, number> = {
    now_playing: 0,
    lyrics: 1,
    queue: 2,
  };
  let tabDirection = 1;

  function selectTab(next: InspectorTab) {
    const prevIdx = TAB_ORDER[$activeInspectorTab] ?? 0;
    const nextIdx = TAB_ORDER[next] ?? 0;
    if (nextIdx !== prevIdx) {
      tabDirection = nextIdx > prevIdx ? 1 : -1;
      activeInspectorTab.set(next);
    }
  }

  // =========================================================================
  // Queue stats
  // =========================================================================
  $: upcomingCount = Math.max(0, $queue.length - $queueIndex - 1);

  // Lifecycle
  onMount(() => {
    initLyricsSync();
  });

  onDestroy(() => {
    stopTelemetryPolling();
    destroyLyricsSync();
    if (customQueryDebounce) clearTimeout(customQueryDebounce);
  });
</script>

<svelte:window on:click={() => (sourceMenuOpen = false)} />

{#if $isInspectorOpen}
<aside
  class="right-inspector-dock"
  aria-label="Inspector Dock"
  in:fly={{ x: 40, duration: 200, easing: cubicOut }}
  out:fly={{ x: 40, duration: 150, easing: cubicOut }}
>
  <!-- Segmented Header Tabs -->
  <header class="inspector-header">
    <div class="segmented-control" role="tablist">
      <button
        class="tab-btn"
        class:active={$activeInspectorTab === "now_playing"}
        role="tab"
        aria-selected={$activeInspectorTab === "now_playing"}
        on:click={() => selectTab("now_playing")}
      >
        <Icon name="music" size={14} />
        <span>Now Playing</span>
      </button>

      <button
        class="tab-btn"
        class:active={$activeInspectorTab === "lyrics"}
        role="tab"
        aria-selected={$activeInspectorTab === "lyrics"}
        on:click={() => selectTab("lyrics")}
      >
        <Icon name="lyrics" size={14} />
        <span>Lyrics</span>
      </button>

      <button
        class="tab-btn"
        class:active={$activeInspectorTab === "queue"}
        role="tab"
        aria-selected={$activeInspectorTab === "queue"}
        on:click={() => selectTab("queue")}
      >
        <Icon name="queue" size={14} />
        <span>Queue</span>
        {#if upcomingCount > 0}
          <span class="tab-badge">{upcomingCount}</span>
        {/if}
      </button>
    </div>

    <button
      class="close-btn"
      on:click={closeInspector}
      title="Close inspector"
      aria-label="Close inspector"
    >
      <Icon name="x" size={16} />
    </button>
  </header>

  <div class="inspector-tab-viewport">
  <!-- TAB 1: NOW PLAYING -->
  {#if $activeInspectorTab === "now_playing"}
    <div
      class="inspector-scrollable tab-pane"
      in:fly={{ x: tabDirection * 32, duration: 220, easing: cubicOut }}
      out:fly={{ x: tabDirection * -32, duration: 160, easing: cubicOut }}
    >
      {#if $currentTrack}
        <div class="now-playing-content">
          <!-- Album Cover Art -->
          <div class="dock-cover-wrapper">
            {#key coverAnimKey}
              {#if albumArt && !$failedImageUrls.has(albumArt)}
                <img
                  src={albumArt}
                  alt={$currentTrack.album || "Album artwork"}
                  class="dock-cover-image"
                  loading="eager"
                  in:scale={{ duration: 380, start: 0.92, opacity: 0, easing: cubicOut }}
                  out:scale={{ duration: 260, start: 1.04, opacity: 0, easing: cubicOut }}
                  on:load={() => clearImageFailed(albumArt)}
                  on:error={() => markImageFailed(albumArt)}
                />
              {:else}
                <div
                  class="dock-cover-placeholder"
                  in:scale={{ duration: 320, start: 0.94, opacity: 0, easing: cubicOut }}
                  out:fade={{ duration: 200 }}
                >
                  <Icon name="music" size={48} />
                </div>
              {/if}
            {/key}
          </div>

          <!-- Track Metadata -->
          <div class="track-header">
            <h2 class="track-title" title={$currentTrack.title}>
              {$currentTrack.title || $_("player.unknownTitle", { default: "Unknown Title" })}
            </h2>
            <div class="track-artist-row">
              <ArtistLinks
                artist={$currentTrack.artist || $_("common.unknownArtist", { default: "Unknown Artist" })}
                artists={$currentTrack.artists}
                chipClass="inspector-artist-chip"
                marquee
                marqueeTrigger="hover"
                resetKey={$currentTrack.id}
                on:select={(e) => goToArtistDetail(e.detail)}
              />
            </div>
            {#if $currentTrack.album}
              <button
                class="track-album-link"
                on:click={() => $currentTrack?.album_id && goToAlbumDetail($currentTrack.album_id)}
                title="View album"
              >
                {$currentTrack.album}
              </button>
            {/if}
          </div>

          <!-- Quick Actions -->
          <div class="quick-actions-row" role="toolbar" aria-label="Track quick actions">
            <button
              type="button"
              class="quick-action-btn"
              class:active={isCurrentLiked}
              on:click={() => $currentTrack && toggleLike($currentTrack.id)}
              title={isCurrentLiked ? "Remove from Liked Songs" : "Add to Liked Songs"}
            >
              <Icon name={isCurrentLiked ? "heart-filled" : "heart"} size={14} />
              <span>{isCurrentLiked ? "Liked" : "Like"}</span>
            </button>
            <button
              type="button"
              class="quick-action-btn"
              on:click={() => selectTab("lyrics")}
              title="View synced lyrics"
            >
              <Icon name="lyrics" size={14} />
              <span>Lyrics</span>
            </button>
            <button
              type="button"
              class="quick-action-btn"
              class:active={$isStatsForNerdsOpen}
              on:click={() => isStatsForNerdsOpen.update((v) => !v)}
              title="Inspect Audio Chain"
            >
              <Icon name="sliders" size={14} />
              <span>Audio Chain</span>
            </button>
            <button
              type="button"
              class="quick-action-btn"
              on:click={() => toggleFullScreen()}
              title="Toggle fullscreen player"
            >
              <Icon name="fullscreen" size={14} />
            </button>
          </div>

          <!-- Audio Specifications Card -->
          <section class="specs-card">
            <div class="specs-card-header">
              <span class="specs-card-title">Audio Specs</span>
              <AudioQualityBadge variant="compact" />
            </div>

            <div class="specs-grid">
              <div class="spec-tile">
                <span class="spec-label">Format</span>
                <span class="spec-value highlight">
                  {rawCodec || "Audio"}
                  {#if isLossless}
                    <span class="lossless-pill">Lossless</span>
                  {/if}
                </span>
              </div>

              <div class="spec-tile">
                <span class="spec-label">Bit Depth</span>
                <span class="spec-value">{bitDepthDisplay}</span>
              </div>

              <div class="spec-tile">
                <span class="spec-label">Sample Rate</span>
                <span class="spec-value">{sampleRateDisplay}</span>
              </div>

              <div class="spec-tile">
                <span class="spec-label">Channels</span>
                <span class="spec-value">{channelsDisplay}</span>
              </div>

              {#if $currentTrack.bitrate}
                <div class="spec-tile">
                  <span class="spec-label">Bitrate</span>
                  <span class="spec-value">{$currentTrack.bitrate} kbps</span>
                </div>
              {/if}

              {#if telemetry}
                <div class="spec-tile spec-tile-wide">
                  <span class="spec-label">Output</span>
                  <span class="spec-value">
                    {telemetry.output_device} ({formatSampleRate(telemetry.device_sample_rate)})
                    {#if telemetry.exclusive_active}
                      <span class="lossless-pill">Exclusive</span>
                    {:else if telemetry.rate_match_active}
                      <span class="lossless-pill">Rate-Matched</span>
                    {:else if telemetry.resampler_active}
                      <span class="resampled-pill">Resampled</span>
                    {/if}
                  </span>
                  {#if telemetry.output_fallback_active && telemetry.output_fallback_reason}
                    <span class="spec-fallback-warn">{telemetry.output_fallback_reason}</span>
                  {/if}
                </div>
              {/if}
            </div>
          </section>

          <!-- Artist Bio / Summary -->
          <section class="bio-card">
            <h3 class="bio-card-title">About the Artist</h3>
            {#if $currentTrack.artist}
              <div class="bio-artist-name">{$currentTrack.artist}</div>
            {/if}

            {#if loadingBio}
              <div class="bio-loading">
                <div class="loading-spinner-sm"></div>
                <span>Loading artist summary...</span>
              </div>
            {:else if mbInfo}
              {#if mbInfo.disambiguation}
                <p class="bio-disambiguation">{mbInfo.disambiguation}</p>
              {/if}

              {#if mbInfo.genres && mbInfo.genres.length > 0}
                <div class="genres-row">
                  {#each mbInfo.genres.slice(0, 5) as genre}
                    <span class="genre-tag">{genre}</span>
                  {/each}
                </div>
              {/if}

              {#if mbInfo.bio}
                <p class="bio-text" class:expanded={bioExpanded}>{mbInfo.bio}</p>
                {#if mbInfo.bio.length > 220}
                  <button
                    type="button"
                    class="bio-toggle-btn"
                    on:click={() => (bioExpanded = !bioExpanded)}
                  >
                    {bioExpanded ? "Show less" : "Show more"}
                  </button>
                {/if}
              {:else}
                <p class="bio-empty">No biography found for this artist.</p>
              {/if}

              {#if mbInfo.wikipedia_url}
                <a
                  href={mbInfo.wikipedia_url}
                  target="_blank"
                  rel="noreferrer"
                  class="wiki-link"
                >
                  <Icon name="external-link" size={13} />
                  <span>Wikipedia Article</span>
                </a>
              {/if}
            {:else}
              <p class="bio-empty">No artist summary available.</p>
            {/if}
          </section>
        </div>
      {:else}
        <div class="inspector-idle">
          <Icon name="music" size={44} />
          <p>No track currently playing</p>
        </div>
      {/if}
    </div>
  {/if}

  <!-- TAB 2: LYRICS -->
  {#if $activeInspectorTab === "lyrics"}
    <div
      class="lyrics-tab-container tab-pane"
      in:fly={{ x: tabDirection * 32, duration: 220, easing: cubicOut }}
      out:fly={{ x: tabDirection * -32, duration: 160, easing: cubicOut }}
    >
      <!-- Persistent Lyrics Action Header: Source Picker, Share, Import -->
      <div class="lyrics-sub-header">
        <div class="lyrics-header-left">
          {#if showSourcePicker}
            <div
              class="source-picker"
              role="none"
              on:click|stopPropagation={() => (sourceMenuOpen = !sourceMenuOpen)}
            >
              <button
                class="source-pill"
                class:open={sourceMenuOpen}
                aria-haspopup="listbox"
                aria-expanded={sourceMenuOpen}
                title={$_("lyrics.switchSource", { default: "Switch lyrics source" })}
              >
                <span class="source-pill-label">{activeSourceLabel}</span>
                <Icon name="chevron-down" size={12} />
              </button>

              {#if sourceMenuOpen}
                <ul class="source-menu" role="listbox">
                  {#if $availableSources.includes("user")}
                    {@const isActive = $lyricsData?.source === "user"}
                    {@const isCached = $availableSources.includes("user")}
                    <li
                      class="source-menu-item"
                      class:active={isActive}
                      role="option"
                      tabindex="0"
                      aria-selected={isActive}
                      on:click={() => handleSourceSelect("user")}
                      on:keydown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); handleSourceSelect("user"); } }}
                    >
                      <span class="source-menu-label">{$_("lyrics.imported")}</span>
                      <span class="source-menu-format">
                        {#if $lyricsData?.source === "user" && $lyricsData?.format}
                          {$lyricsData.format.toUpperCase()}
                        {/if}
                      </span>
                      {#if isActive}
                        <Icon name="check" size={13} className="source-menu-check" />
                      {/if}
                      <button
                        class="source-menu-delete"
                        disabled={!isCached}
                        title={isCached ? "Delete imported lyrics file" : "No cached file"}
                        aria-label={`Delete ${$_("lyrics.imported")} lyrics`}
                        on:click={(e) => handleDeleteSource("user", $_("lyrics.imported"), e)}
                      >
                        <Icon name="trash" size={12} />
                      </button>
                    </li>
                  {/if}

                  {#if $availableSources.includes("embedded")}
                    {@const isActive = $lyricsData?.source === "embedded"}
                    <li
                      class="source-menu-item"
                      class:active={isActive}
                      role="option"
                      tabindex="0"
                      aria-selected={isActive}
                      on:click={() => handleSourceSelect("embedded")}
                      on:keydown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); handleSourceSelect("embedded"); } }}
                    >
                      <span class="source-menu-label">{$_("lyrics.embedded")}</span>
                      <span class="source-menu-format">
                        {#if $lyricsData?.source === "embedded" && $lyricsData?.format}
                          {$lyricsData.format.toUpperCase()}
                        {/if}
                      </span>
                      {#if isActive}
                        <Icon name="check" size={13} className="source-menu-check" />
                      {/if}
                    </li>
                  {/if}

                  {#each LYRICS_SOURCES as src}
                    {@const isActive = $lyricsData?.source === src.id}
                    {@const isCached = $availableSources.includes(src.id)}
                    <li
                      class="source-menu-item"
                      class:active={isActive}
                      role="option"
                      tabindex="0"
                      aria-selected={isActive}
                      on:click={() => handleSourceSelect(src.id)}
                      on:keydown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); handleSourceSelect(src.id); } }}
                    >
                      <span class="source-menu-label">{src.label}</span>
                      <span class="source-menu-format">{src.format.toUpperCase()}</span>
                      {#if isActive}
                        <Icon name="check" size={13} className="source-menu-check" />
                      {:else if isCached}
                        <span class="source-menu-cached" title={$_("lyrics.cached")}>●</span>
                      {/if}
                      <button
                        class="source-menu-delete"
                        disabled={!isCached}
                        title={isCached ? `Delete ${src.label} lyrics file` : "No cached file"}
                        aria-label={`Delete ${src.label} lyrics`}
                        on:click={(e) => handleDeleteSource(src.id, src.label, e)}
                      >
                        <Icon name="trash" size={12} />
                      </button>
                    </li>
                  {/each}
                </ul>
              {/if}
            </div>
          {/if}
        </div>

        <div class="lyrics-header-actions">
          {#if $lyricsData?.lines && $lyricsData.lines.length > 0 && $lyricsScriptInfo.canRomanize}
            <button
              type="button"
              class="romanize-toggle-btn"
              class:active={$lyricsRomanizationEnabled}
              class:loading={$lyricsRomanizationLoading}
              aria-pressed={$lyricsRomanizationEnabled}
              aria-busy={$lyricsRomanizationLoading}
              aria-label={$_("lyrics.romanize", { default: "Romanize lyrics" })}
              title={$_("lyrics.romanize", { default: "Romanize lyrics" })}
              on:click={toggleLyricsRomanization}
            >
              <span aria-hidden="true">{$lyricsScriptInfo.badge ?? "Aa"}</span>
            </button>
          {/if}

          <!-- Share Lyric Card Button -->
          {#if $lyricsData?.lines && $lyricsData.lines.length > 0}
            <button
              class="lyrics-action-btn"
              title={$_("lyrics.shareCard", { default: "Share Lyric Card" })}
              aria-label="Share Lyric Card"
              on:click={() => (showLyricCardModal = true)}
            >
              <Icon name="share" size={16} />
            </button>
          {/if}

          <!-- Import Lyrics File Button -->
          <button
            class="lyrics-action-btn"
            title={$_("lyrics.importTooltip", { default: "Import lyrics file (.lrc, .ttml, .srt, .json)" })}
            aria-label="Import lyrics file"
            on:click={handleImportLyrics}
          >
            <Icon name="download" size={16} />
          </button>
        </div>
      </div>

      {#if $lyricsLoading}
        <div class="inspector-idle">
          <div class="loading-spinner"></div>
          <p>{$_("lyrics.searching", { default: "Searching lyrics..." })}</p>
        </div>
      {:else if $lyricsData && $lyricsData.lines.length > 0}
        <div class="lyrics-view-embed">
          <LyricsView paused={$isFullScreen} style="--lyrics-font-size: 1.15rem; --lyrics-active-font-size: 1.3rem;" />
        </div>

        <footer class="lyrics-dock-footer">
          <span class="lyrics-format-badge">
            {#if ($lyricsData.source as string) === "user"}
              {$_("lyrics.imported", { default: "Imported" })} · {$lyricsData.format.toUpperCase()}
            {:else if ($lyricsData.source as string) === "embedded"}
              {$_("lyrics.embeddedTag", { default: "Embedded Tag" })}
            {:else}
              {activeSourceLabel} · {$lyricsData.format?.toUpperCase() || ""}
            {/if}
            {#if $lyricsData.hasSyllableSync}
              · {$_("lyrics.syllableSync", { default: "Syllable Sync" })}
            {:else if $lyricsData.hasWordSync}
              · {$_("lyrics.wordSync", { default: "Word Sync" })}
            {:else if hasLineSync}
              · {$_("lyrics.lineSync", { default: "Line Sync" })}
            {:else}
              · {$_("lyrics.unsynced", { default: "Unsynced" })}
            {/if}
            {#if $lyricsRomanizationEnabled && $lyricsScriptInfo.canRomanize}
              · {$_("lyrics.romanized", { default: "Romanized" })}
            {/if}
          </span>
        </footer>
      {:else if $lyricsError && !$lyricsData}
        <div class="inspector-idle error-state">
          <Icon name="music" size={38} />
          <p class="error-title">
            {$_("lyrics.notFound", { default: "No lyrics found" })}
          </p>
          {#if $currentTrack}
            <p class="error-track">
              {$currentTrack.title} — {$currentTrack.artist}
            </p>
            <div class="custom-query-box">
              <input
                type="text"
                class="query-input"
                bind:value={customQueryInput}
                on:input={handleCustomQueryInput}
                on:keydown={(e) =>
                  e.key === "Enter" && customQueryChanged && retryWithCustomQuery()}
                placeholder={defaultQueryText}
              />
              {#if customQueryChanged}
                <button
                  class="retry-btn"
                  on:click={retryWithCustomQuery}
                  title="Retry with this query"
                >
                  <Icon name="refresh" size={13} />
                  <span>Retry</span>
                </button>
              {/if}
            </div>

            <div class="empty-import-action">
              <button class="empty-import-btn" on:click={handleImportLyrics}>
                <Icon name="download" size={14} />
                <span>Import Lyrics File (.lrc, .ttml)</span>
              </button>
            </div>
          {/if}

          {#if showSourcePicker}
            <div class="fallback-sources">
              <span>Try other sources:</span>
              <div class="source-buttons">
                {#each LYRICS_SOURCES as src}
                  <button
                    class="source-quick-btn"
                    on:click={() => handleSourceSelect(src.id)}
                  >
                    {src.label}
                  </button>
                {/each}
              </div>
            </div>
          {/if}
        </div>
      {:else}
        <div class="inspector-idle">
          <Icon name="lyrics" size={40} />
          <p>{$_("lyrics.idle", { default: "Play a track to view lyrics" })}</p>
          {#if $currentTrack}
            <button class="empty-import-btn" on:click={handleImportLyrics} style="margin-top: 12px;">
              <Icon name="download" size={14} />
              <span>Import Lyrics File</span>
            </button>
          {/if}
        </div>
      {/if}
    </div>
  {/if}

  <!-- TAB 3: QUEUE -->
  {#if $activeInspectorTab === "queue"}
    <div
      class="queue-tab-container tab-pane"
      in:fly={{ x: tabDirection * 32, duration: 220, easing: cubicOut }}
      out:fly={{ x: tabDirection * -32, duration: 160, easing: cubicOut }}
    >
      <div class="queue-sub-header">
        <span class="queue-summary-label">
          Next Up <strong>({upcomingCount})</strong>
        </span>

        {#if upcomingCount > 0}
          <button
            class="clear-queue-action"
            on:click={handleClearUpcoming}
            title={$_("player.clearUpcoming", { default: "Clear upcoming tracks" })}
          >
            <Icon name="trash" size={13} />
            <span>Clear</span>
          </button>
        {/if}
      </div>

      <div class="queue-dock-embed">
        <QueuePanel hideheader={true} forceVisible={true} />
      </div>
    </div>
  {/if}
  </div>
</aside>
{/if}

<LyricCardModal
  bind:open={showLyricCardModal}
  onClose={() => (showLyricCardModal = false)}
/>

<style>
  .right-inspector-dock {
    width: 380px;
    min-width: 320px;
    max-width: 440px;
    height: 100%;
    min-height: 0;
    background: linear-gradient(
      180deg,
      var(--bg-elevated) 0%,
      var(--bg-base) 100%
    );
    border-left: 1px solid var(--border-color);
    display: flex;
    flex-direction: column;
    position: relative;
    z-index: 1;
    flex-shrink: 0;
    contain: layout style paint;
    will-change: transform, opacity;
  }

  .inspector-tab-viewport {
    flex: 1;
    min-height: 0;
    position: relative;
    overflow: hidden;
    display: grid;
    grid-template-columns: 1fr;
    grid-template-rows: 1fr;
  }

  .tab-pane {
    grid-area: 1 / 1;
    width: 100%;
    height: 100%;
    min-height: 0;
  }

  /* Segmented Header */
  .inspector-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--spacing-sm);
    padding: var(--spacing-sm) var(--spacing-md);
    border-bottom: 1px solid var(--border-color);
    flex-shrink: 0;
    background: var(--bg-elevated);
  }

  .segmented-control {
    display: flex;
    align-items: center;
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-full);
    padding: 3px;
    gap: 3px;
    flex: 1;
  }

  .tab-btn {
    flex: 1;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 6px 10px;
    border-radius: var(--radius-full);
    font-size: 0.8rem;
    font-weight: 500;
    color: var(--text-secondary);
    background: transparent;
    border: none;
    cursor: pointer;
    transition: background-color 0.18s ease, border-color 0.18s ease, color 0.18s ease, opacity 0.18s ease, transform 0.18s ease;
    white-space: nowrap;
  }

  .tab-btn:hover {
    color: var(--text-primary);
  }

  .tab-btn.active {
    background: var(--bg-elevated);
    color: var(--text-primary);
    font-weight: 600;
    box-shadow: 0 1px 4px rgba(0, 0, 0, 0.15);
  }

  .tab-badge {
    background: var(--accent-primary);
    color: #fff;
    font-size: 0.65rem;
    font-weight: 700;
    padding: 1px 5px;
    border-radius: var(--radius-full);
    line-height: 1.2;
  }

  .close-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 30px;
    height: 30px;
    border-radius: var(--radius-sm);
    background: transparent;
    border: none;
    color: var(--text-secondary);
    cursor: pointer;
    transition: background-color 0.15s ease, border-color 0.15s ease, color 0.15s ease, opacity 0.15s ease, transform 0.15s ease;
  }

  .close-btn:hover {
    background: var(--surface-subtle-hover);
    color: var(--text-primary);
  }

  /* Content area scrollable */
  .inspector-scrollable {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overflow-x: hidden;
    padding: var(--spacing-md);
    display: flex;
    flex-direction: column;
    gap: var(--spacing-lg);
  }

  .now-playing-content {
    display: flex;
    flex-direction: column;
    gap: var(--spacing-md);
  }

  /* Album Art */
  .dock-cover-wrapper {
    position: relative;
    width: 100%;
    max-width: 320px;
    aspect-ratio: 1 / 1;
    min-height: 200px;
    margin: 0 auto;
    border-radius: var(--radius-lg);
    overflow: hidden;
    box-shadow: 0 10px 28px rgba(0, 0, 0, 0.35);
    background: var(--bg-surface);
    flex-shrink: 0;
  }

  .dock-cover-image {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    aspect-ratio: 1 / 1;
    object-fit: cover;
    display: block;
    transition: transform 0.3s ease;
  }

  .dock-cover-placeholder {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    aspect-ratio: 1 / 1;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-subdued);
    background: var(--bg-surface);
  }

  /* Track Header */
  .track-header {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .track-title {
    font-size: 1.15rem;
    font-weight: 700;
    color: var(--text-primary);
    line-height: 1.25;
    word-break: break-word;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .track-artist-row {
    font-size: 0.92rem;
    color: var(--text-secondary);
  }

  :global(.inspector-artist-chip) {
    font-size: 0.92rem !important;
    color: var(--text-secondary) !important;
  }

  .track-album-link {
    font-size: 0.82rem;
    color: var(--text-subdued);
    background: none;
    border: none;
    padding: 0;
    text-align: left;
    cursor: pointer;
    width: fit-content;
    transition: color 0.15s ease;
  }

  .track-album-link:hover {
    color: var(--text-secondary);
    text-decoration: underline;
    text-underline-offset: 2px;
  }

  .quick-actions-row {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }

  .quick-action-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 30px;
    padding: 0 10px;
    border-radius: var(--radius-full);
    border: 1px solid var(--border-subtle);
    background: var(--bg-surface);
    color: var(--text-secondary);
    font-size: 0.76rem;
    font-weight: 500;
    cursor: pointer;
    transition: background-color 0.15s ease, border-color 0.15s ease, color 0.15s ease, opacity 0.15s ease, transform 0.15s ease;
  }

  .quick-action-btn:hover {
    background: var(--surface-subtle-hover);
    color: var(--text-primary);
    border-color: var(--border-color);
  }

  .quick-action-btn.active {
    color: var(--accent-primary);
    border-color: rgba(var(--accent-primary-rgb, 29, 185, 84), 0.4);
    background: rgba(var(--accent-primary-rgb, 29, 185, 84), 0.12);
  }

  .track-album-link:hover {
    color: var(--accent-primary);
  }

  /* Audio Specs Card */
  .specs-card {
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: var(--spacing-sm) var(--spacing-md);
    display: flex;
    flex-direction: column;
    gap: var(--spacing-sm);
  }

  .specs-card-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .specs-card-title {
    font-size: 0.78rem;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--text-subdued);
  }

  .specs-grid {
    display: grid;
    grid-template-columns: repeat(2, 1fr);
    gap: var(--spacing-xs) var(--spacing-md);
  }

  .spec-tile {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .spec-tile-wide {
    grid-column: 1 / -1;
    padding-top: 4px;
    border-top: 1px solid var(--border-subtle);
  }

  .resampled-pill {
    background: rgba(245, 158, 11, 0.15);
    color: var(--accent-warning);
    border: 1px solid rgba(245, 158, 11, 0.35);
    font-size: 0.65rem;
    font-weight: 700;
    padding: 1px 5px;
    border-radius: var(--radius-full);
    text-transform: uppercase;
  }

  .spec-fallback-warn {
    font-size: 0.72rem;
    color: var(--accent-warning);
    line-height: 1.3;
  }

  .spec-label {
    font-size: 0.72rem;
    color: var(--text-subdued);
  }

  .spec-value {
    font-size: 0.85rem;
    font-weight: 600;
    color: var(--text-primary);
    display: inline-flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    font-variant-numeric: tabular-nums;
  }

  .lossless-pill {
    background: rgba(30, 215, 96, 0.15);
    color: var(--accent-primary);
    border: 1px solid rgba(30, 215, 96, 0.3);
    font-size: 0.65rem;
    font-weight: 700;
    padding: 1px 5px;
    border-radius: var(--radius-full);
    text-transform: uppercase;
  }

  /* Bio Card */
  .bio-card {
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: var(--spacing-md);
    display: flex;
    flex-direction: column;
    gap: var(--spacing-sm);
  }

  .bio-card-title {
    font-size: 0.74rem;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-subdued);
  }

  .bio-artist-name {
    font-size: 0.95rem;
    font-weight: 600;
    color: var(--text-primary);
    margin-top: -2px;
  }

  .bio-disambiguation {
    font-size: 0.8rem;
    color: var(--text-subdued);
    font-style: italic;
  }

  .genres-row {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .genre-tag {
    font-size: 0.7rem;
    background: var(--bg-elevated);
    border: none;
    padding: 3px 9px;
    border-radius: var(--radius-full);
    color: var(--text-secondary);
  }

  .bio-text {
    font-size: 0.84rem;
    line-height: 1.5;
    color: var(--text-secondary);
    display: -webkit-box;
    -webkit-line-clamp: 5;
    line-clamp: 5;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .bio-text.expanded {
    display: block;
    overflow: visible;
  }

  .bio-toggle-btn {
    background: none;
    border: none;
    padding: 0;
    width: fit-content;
    font-size: 0.76rem;
    font-weight: 600;
    color: var(--accent-primary);
    cursor: pointer;
  }

  .bio-toggle-btn:hover {
    text-decoration: underline;
  }

  .bio-empty {
    font-size: 0.82rem;
    color: var(--text-subdued);
    font-style: italic;
  }

  .bio-loading {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 0.8rem;
    color: var(--text-subdued);
  }

  .wiki-link {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 0.8rem;
    color: var(--accent-primary);
    text-decoration: none;
    margin-top: 4px;
    width: fit-content;
  }

  .wiki-link:hover {
    text-decoration: underline;
  }

  /* Lyrics Tab */
  .lyrics-tab-container {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    position: relative;
  }

  .lyrics-sub-header {
    padding: 8px var(--spacing-md);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--spacing-sm);
    flex-shrink: 0;
    position: relative;
    border-bottom: 1px solid var(--border-color);
    min-height: 44px;
    box-sizing: border-box;
  }

  .lyrics-header-left {
    display: flex;
    align-items: center;
    gap: var(--spacing-xs);
    min-width: 0;
  }

  .lyrics-header-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-left: auto;
  }

  .lyrics-action-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border-radius: var(--radius-sm);
    background: transparent;
    border: none;
    color: var(--text-secondary);
    cursor: pointer;
    transition: background-color 0.15s ease, border-color 0.15s ease, color 0.15s ease, opacity 0.15s ease, transform 0.15s ease;
  }

  .lyrics-action-btn:hover {
    background: var(--surface-subtle-hover);
    color: var(--text-primary);
  }

  .romanize-toggle-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    height: 28px;
    min-width: 34px;
    padding: 0 8px;
    border-radius: var(--radius-sm);
    background: transparent;
    border: 1px solid color-mix(in srgb, var(--text-primary) 48%, var(--bg-elevated));
    color: var(--text-secondary);
    font-size: 0.72rem;
    font-weight: 700;
    letter-spacing: 0.02em;
    cursor: pointer;
    flex-shrink: 0;
    transition: background-color 0.15s ease, border-color 0.15s ease, color 0.15s ease, opacity 0.15s ease;
  }

  .romanize-toggle-btn:hover:not(.active) {
    background: var(--surface-subtle-hover);
    color: var(--text-primary);
    border-color: var(--text-secondary);
  }

  .romanize-toggle-btn.active {
    background: var(--accent-primary);
    border-color: var(--accent-primary);
    color: var(--text-on-accent, #ffffff);
  }

  .romanize-toggle-btn.loading {
    opacity: 0.75;
    cursor: progress;
  }

  .romanize-toggle-btn:focus-visible {
    outline: 2px solid var(--accent-primary);
    outline-offset: 2px;
  }

  .empty-import-action {
    margin-top: 10px;
    display: flex;
    justify-content: center;
  }

  .empty-import-btn {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 6px 14px;
    border-radius: var(--radius-full);
    background: var(--bg-surface);
    border: 1px solid var(--border-color);
    color: var(--text-primary);
    font-size: 0.82rem;
    font-weight: 500;
    cursor: pointer;
    transition: background-color 0.15s ease, border-color 0.15s ease, color 0.15s ease, opacity 0.15s ease, transform 0.15s ease;
  }

  .empty-import-btn:hover {
    background: var(--surface-subtle-hover);
    border-color: var(--accent-primary);
    color: var(--accent-primary);
  }

  .lyrics-view-embed {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    position: relative;
  }

  .lyrics-dock-footer {
    padding: 6px var(--spacing-md);
    border-top: 1px solid var(--border-color);
    background: var(--bg-surface);
    flex-shrink: 0;
  }

  .lyrics-format-badge {
    font-size: 0.72rem;
    color: var(--text-subdued);
  }

  /* Queue Tab */
  .queue-tab-container {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .queue-sub-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: var(--spacing-xs) var(--spacing-md);
    border-bottom: 1px solid var(--border-color);
    background: var(--bg-surface);
    flex-shrink: 0;
  }

  .queue-summary-label {
    font-size: 0.82rem;
    color: var(--text-secondary);
  }

  .clear-queue-action {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 4px 8px;
    font-size: 0.75rem;
    color: var(--text-secondary);
    background: transparent;
    border: 1px solid var(--border-color);
    border-radius: var(--radius-sm);
    cursor: pointer;
    transition: background-color 0.15s ease, border-color 0.15s ease, color 0.15s ease, opacity 0.15s ease, transform 0.15s ease;
  }

  .clear-queue-action:hover {
    background: var(--surface-subtle-hover);
    color: var(--text-primary);
  }

  .queue-dock-embed {
    flex: 1;
    min-height: 0;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  /* Global overrides for embedded QueuePanel inside inspector */
  :global(.right-inspector-dock .queue-panel) {
    width: 100% !important;
    min-width: 0 !important;
    max-width: none !important;
    height: 100% !important;
    background: transparent !important;
    border: none !important;
    border-left: none !important;
    position: relative !important;
    inset: auto !important;
    box-shadow: none !important;
    top: 0 !important;
  }

  :global(.right-inspector-dock .queue-panel .queue-content) {
    padding: var(--spacing-sm) var(--spacing-md) !important;
  }

  /* Idle and error states */
  .inspector-idle {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--spacing-md);
    padding: var(--spacing-xl);
    color: var(--text-subdued);
    text-align: center;
  }

  .error-state {
    gap: var(--spacing-sm);
  }

  .error-title {
    font-size: 0.95rem;
    font-weight: 600;
    color: var(--text-primary);
  }

  .error-track {
    font-size: 0.82rem;
    color: var(--text-secondary);
  }

  .custom-query-box {
    display: flex;
    gap: 6px;
    margin-top: 8px;
    width: 100%;
    max-width: 280px;
  }

  .query-input {
    flex: 1;
    background: var(--bg-surface);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-sm);
    padding: 6px 10px;
    font-size: 0.8rem;
    color: var(--text-primary);
  }

  .retry-btn {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 6px 10px;
    background: var(--accent-primary);
    color: #fff;
    border: none;
    border-radius: var(--radius-sm);
    font-size: 0.78rem;
    cursor: pointer;
  }

  .fallback-sources {
    margin-top: var(--spacing-sm);
    font-size: 0.78rem;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .source-buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    justify-content: center;
  }

  .source-quick-btn {
    font-size: 0.72rem;
    padding: 4px 8px;
    background: var(--bg-surface);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-sm);
    color: var(--text-secondary);
    cursor: pointer;
  }

  .source-quick-btn:hover {
    color: var(--text-primary);
    border-color: var(--accent-primary);
  }

  /* Source pill */
  .source-picker {
    position: relative;
  }

  .source-pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    background: var(--bg-surface);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-full);
    padding: 4px 10px;
    font-size: 0.75rem;
    color: var(--text-secondary);
    cursor: pointer;
    transition: background-color 0.15s ease, border-color 0.15s ease, color 0.15s ease, opacity 0.15s ease, transform 0.15s ease;
  }

  .source-pill:hover,
  .source-pill.open {
    color: var(--text-primary);
    border-color: var(--border-highlight);
  }

  .source-menu {
    position: absolute;
    top: calc(100% + 4px);
    left: 0;
    right: auto;
    min-width: 220px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-lg);
    list-style: none;
    padding: 4px;
    margin: 0;
    z-index: 50;
    transform-origin: top left;
    animation: popoverIn 0.18s var(--ease-spring-smooth, cubic-bezier(0.16, 1, 0.3, 1));
  }

  .source-menu-item {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 8px 6px 10px;
    font-size: 0.78rem;
    color: var(--text-secondary);
    border-radius: var(--radius-sm);
    cursor: pointer;
  }

  .source-menu-item:hover {
    background: var(--surface-subtle-hover);
    color: var(--text-primary);
  }

  .source-menu-item.active {
    color: var(--accent-primary);
    font-weight: 600;
  }

  .source-menu-label {
    flex: 1;
  }

  .source-menu-format {
    font-size: 0.62rem;
    font-weight: var(--font-weight-bold, 700);
    letter-spacing: 0.4px;
    color: var(--text-subdued);
    background: var(--bg-highlight);
    border-radius: 3px;
    padding: 1px 4px;
    flex-shrink: 0;
  }

  :global(.source-menu-check) {
    color: var(--accent-primary);
    flex-shrink: 0;
  }

  .source-menu-cached {
    font-size: 0.5rem;
    color: var(--accent-primary);
    opacity: 0.5;
    flex-shrink: 0;
  }

  .source-menu-delete {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 22px;
    height: 22px;
    flex-shrink: 0;
    border-radius: var(--radius-full);
    background: transparent;
    border: none;
    color: var(--error-color, #e05555);
    cursor: pointer;
    padding: 2px;
    transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
  }

  .source-menu-delete:hover:not(:disabled) {
    background: rgba(224, 85, 85, 0.15);
    color: var(--error-color, #ff4d4d);
  }

  .source-menu-delete:disabled {
    color: var(--text-subdued);
    opacity: 0.3;
    cursor: not-allowed;
  }

  /* Spinners */
  .loading-spinner {
    width: 32px;
    height: 32px;
    border: 3px solid var(--bg-surface);
    border-top-color: var(--accent-primary);
    border-radius: 50%;
    animation: spin 1s linear infinite;
  }

  .loading-spinner-sm {
    width: 14px;
    height: 14px;
    border: 2px solid var(--bg-surface);
    border-top-color: var(--accent-primary);
    border-radius: 50%;
    animation: spin 1s linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
