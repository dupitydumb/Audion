<script lang="ts">
    import { _ } from "svelte-i18n";
    import { onMount, onDestroy } from "svelte";
    import {
        lyricsData,
        lyricsLoading,
        lyricsError,
        lyricsVisible,
        availableSources,
        selectedSource,
        initLyricsSync,
        destroyLyricsSync,
        fetchLyricsForTrack,
        switchLyricsSource,
        lyricsStore,
        lyricsScriptInfo,
        lyricsRomanizationEnabled,
        lyricsRomanizationLoading,
        toggleLyricsRomanization,
        type LyricsQueryOverride,
    } from "$lib/stores/lyrics";
    import { currentTrack } from "$lib/stores/player";
    import { isFullScreen } from "$lib/stores/ui";
    import { isMobile, registerBackHandler } from "$lib/stores/mobile";
    import { addToast } from "$lib/stores/toast";
    import { importLyricsContent } from "$lib/stores/lyrics";
    import { popoverInTransition, popoverOutTransition } from "$lib/motion";
    import { LYRICS_SOURCES, type LyricsSource } from "$lib/lyrics";
    import LyricsView from "./LyricsView.svelte";
    import LyricCardModal from "./LyricCardModal.svelte";
    import Icon from "$lib/components/Icon.svelte";
    import { seenHints, dismissHint } from "$lib/stores/onboarding";

    let showLyricCardModal = false;

    // -------------------------------------------------------------------------
    // lyrics rendering (word/syllable sync, scroll, alignment) now lives in LyricsView.svelte
    // -------------------------------------------------------------------------

    /** sizing handoff to LyricsView . mobile gets smaller line/active sizes */
    $: lyricsViewStyle = $isMobile
        ? '--lyrics-font-size: 1.1rem; --lyrics-active-font-size: 1.2rem;'
        : '';

    // -------------------------------------------------------------------------
    // Source picker
    // -------------------------------------------------------------------------

    $: ALL_SOURCE_LABELS = {
        user:     $_('lyrics.imported'),
        embedded: $_('lyrics.embedded'),
        ...Object.fromEntries(LYRICS_SOURCES.map((s: LyricsSource) => [s.id, s.label])),
    } as Record<string, string>;

    $: showSourcePicker = LYRICS_SOURCES.length > 1 || $availableSources.includes('embedded');
    $: activeSourceLabel  = $lyricsData
        ? (ALL_SOURCE_LABELS[$lyricsData.source] ?? $lyricsData.source)
        : ($selectedSource ? (ALL_SOURCE_LABELS[$selectedSource] ?? $selectedSource) : '');

    /**
     * True when the result has timestamped lines but no word or syllable sync.
     * Derived from existing data
     */
    $: hasLineSync = !!$lyricsData
        && !$lyricsData.hasWordSync
        && !$lyricsData.hasSyllableSync
        && $lyricsData.lines.some(l => l.time > 0);

    /**
     * True when displaying unsynced embedded tag lyrics . no timestamps at all.
     * In this mode we suppress active/past/distance classes and auto-scroll.
     */
     $: isUnsynced = !!$lyricsData && (
        (($lyricsData.source as string) === 'embedded' && !($lyricsData as any).synced)
        || (!$lyricsData.hasWordSync && !$lyricsData.hasSyllableSync && !hasLineSync)
    );

    let sourceMenuOpen = false;
    function toggleSourceMenu()  { sourceMenuOpen = !sourceMenuOpen; }
    function closeSourceMenu()   { sourceMenuOpen = false; }

    // Close the menu whenever a search completes (loading -> done)
    $: if (!$lyricsLoading) sourceMenuOpen = false;

    function showPaxKeyToast(message: string) {
        addToast(message, "error", 4000);
    }

    let _appleKeyToastShown = false;
    $: if ($selectedSource === 'applejson' && !$lyricsLoading) {
        const key = localStorage.getItem('qobuz_pax_api_key')?.trim() ?? '';
        if (!key && !_appleKeyToastShown) {
            _appleKeyToastShown = true;
            showPaxKeyToast('Configure a lyrics API key in your plugin settings for reliable syllable-synced lyrics.');
        }
    }

    async function handleSourceSelect(sourceId: string) {
        sourceMenuOpen = false;
        if ($lyricsData?.source === sourceId) return;

        if (sourceId === 'genius') {
            const key = localStorage.getItem('qobuz_pax_api_key')?.trim() ?? '';
            if (!key) {
                showPaxKeyToast('These lyrics require an API key configured in your plugin settings.');
                return;
            }
        }

        if (sourceId === 'applejson') {
            const key = localStorage.getItem('qobuz_pax_api_key')?.trim() ?? '';
            if (!key) {
                showPaxKeyToast('Configure a lyrics API key in your plugin settings for reliable syllable-synced lyrics.');
            }
        }

        selectedSource.set(sourceId);
        await switchLyricsSource(sourceId);
    }

    // ===============================================
    // delete a source's cached lyrics file (dropdown delete button)
    // ===============================================

    async function handleDeleteSource(sourceId: string, label: string, event: MouseEvent) {
        event.stopPropagation();
        const ok = await lyricsStore.deleteLyricsForSource(sourceId);
        if (ok) {
            addToast(`Deleted ${label} lyrics`, 'success');
        } else {
            addToast(`Failed to delete ${label} lyrics`, 'error');
        }
    }

    // =================================================
    // custom search query (shown on no lyrics found screen)
    // ==============================================
    /** the default query text derived from track metadata, e.g. Title - Artist */
    $: defaultQueryText = $currentTrack
        ? `${$currentTrack.title || "Unknown"} - ${$currentTrack.artist || "Unknown"}`
        : "";

    let customQueryInput = "";
    let customQueryChanged = false;
    let customQueryTrackPath: string | null = null;
    let customQueryDebounce: ReturnType<typeof setTimeout> | null = null;

    // reset the box to the default query whenever the track actually changes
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
        }, 500);
    }

    /**
     * resolve $title / $artist / $album tokens into real metadata
     * then split on " - " (same shape as the default query text) to derive title/artist for the override
     * re walks the full auto-mode priority chain with this query
     */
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

    // -------------------------------------------------------------------------
    // Import (.lrc, .ttml, .srt)
    // -------------------------------------------------------------------------

    /** Formats the file input accepts. */
    const IMPORT_ACCEPT = ".lrc,.ttml,.xml,.srt,.json";

    async function handleImportLyrics() {
        const input = document.createElement("input");
        input.type    = "file";
        input.accept  = IMPORT_ACCEPT;
        input.style.display = "none";
        document.body.appendChild(input);
        input.click();
        await new Promise(resolve => { input.onchange = resolve; });
        const file = input.files?.[0];
        document.body.removeChild(input);
        if (!file) return;

        const reader = new FileReader();
        reader.onload = async (e) => {
            const content = e.target?.result as string;
            // Determine format from file extension
            const ext = file.name.split('.').pop()?.toLowerCase() ?? 'lrc';
            const format: 'lrc' | 'ttml' | 'srt' | 'json' =
                (ext === 'ttml' || ext === 'xml') ? 'ttml' :
                ext === 'srt' ? 'srt' :
                ext === 'json' ? 'json' :
                'lrc';
            await importLyricsContent(content, format);
        };
        reader.readAsText(file);
    }

    // -------------------------------------------------------------------------
    // Lifecycle
    // -------------------------------------------------------------------------

    $: mobileOverlayOpen = $isMobile && $lyricsVisible && !$isFullScreen;

    let unregisterBack: (() => void) | null = null;
    $: if (mobileOverlayOpen && !unregisterBack) {
        unregisterBack = registerBackHandler(() => {
            if (showLyricCardModal) {
                showLyricCardModal = false;
                return true;
            }
            if (sourceMenuOpen) {
                sourceMenuOpen = false;
                return true;
            }
            lyricsVisible.set(false);
            return true;
        });
    } else if (!mobileOverlayOpen && unregisterBack) {
        unregisterBack();
        unregisterBack = null;
    }

    onMount(() => {
        initLyricsSync();
        return () => destroyLyricsSync();
    });

    onDestroy(() => {
        if (unregisterBack) {
            unregisterBack();
            unregisterBack = null;
        }
    });
</script>

<!-- Close source menu when clicking anywhere outside it -->
<svelte:window on:click={closeSourceMenu} />

{#if true}
    <aside class="lyrics-panel" class:mobile={$isMobile} class:closed={!$lyricsVisible || ($isMobile && $isFullScreen)}>

        <!-- Header --------------------------------------------------------- -->
        <header class="lyrics-header">
            <h3>{$_('player.lyrics')}</h3>

            <div class="header-actions">

                <!-- Source picker -->
                {#if showSourcePicker}
                    <div
                        class="source-picker"
                        role="none"
                        on:click|stopPropagation={toggleSourceMenu}
                    >
                        <button
                            class="source-pill"
                            class:open={sourceMenuOpen}
                            aria-haspopup="listbox"
                            aria-expanded={sourceMenuOpen}
                            title={$_('lyrics.switchSource')}
                        >
                            <span class="source-pill-label">{activeSourceLabel}</span>
                            <Icon name="chevron-down" size={12} className="source-pill-chevron" />
                        </button>

                        {#if sourceMenuOpen}
                            <ul class="source-menu" role="listbox" aria-label="Lyrics source" in:popoverInTransition out:popoverOutTransition>
                                {#if $availableSources.includes('user')}
                                    {@const isActive = $lyricsData?.source === 'user'}
                                    {@const isCached = $availableSources.includes('user')}
                                    <li
                                        class="source-menu-item"
                                        class:active={isActive}
                                        role="option"
                                        aria-selected={isActive}
                                        tabindex="0"
                                        on:click={() => handleSourceSelect('user')}
                                        on:keydown={(e) => e.key === 'Enter' && handleSourceSelect('user')}
                                    >
                                        <span class="source-menu-label">{$_('lyrics.imported')}</span>
                                        <span class="source-menu-format">
                                            {#if $lyricsData?.source === 'user' && $lyricsData?.format}
                                                {$lyricsData.format.toUpperCase()}
                                            {/if}
                                        </span>
                                        {#if isActive}
                                            <Icon name="check" size={14} className="source-menu-check" />
                                        {/if}
                                        <button
                                            class="source-menu-delete"
                                            disabled={!isCached}
                                            title={isCached ? 'Delete imported lyrics file' : 'No cached file'}
                                            aria-label={`Delete ${$_('lyrics.imported')} lyrics`}
                                            on:click={(e) => handleDeleteSource('user', $_('lyrics.imported'), e)}
                                        >
                                            <Icon name="trash" size={13} />
                                        </button>
                                    </li>
                                {/if}
                                {#if $availableSources.includes('embedded')}
                                    {@const isActive = $lyricsData?.source === 'embedded'}
                                    <li
                                        class="source-menu-item"
                                        class:active={isActive}
                                        role="option"
                                        aria-selected={isActive}
                                        tabindex="0"
                                        on:click={() => handleSourceSelect('embedded')}
                                        on:keydown={(e) => e.key === 'Enter' && handleSourceSelect('embedded')}
                                    >
                                        <span class="source-menu-label">{$_('lyrics.embedded')}</span>
                                        <span class="source-menu-format">
                                            {#if $lyricsData?.source === 'embedded' && $lyricsData?.format}
                                                {$lyricsData.format.toUpperCase()}
                                            {/if}
                                        </span>
                                        {#if isActive}
                                            <Icon name="check" size={14} className="source-menu-check" />
                                        {/if}
                                    </li>
                                {/if}
                                {#each LYRICS_SOURCES as source}
                                    {@const isActive = $lyricsData?.source === source.id}
                                    {@const isCached = $availableSources.includes(source.id)}
                                    <li
                                        class="source-menu-item"
                                        class:active={isActive}
                                        role="option"
                                        aria-selected={isActive}
                                        tabindex="0"
                                        on:click={() => handleSourceSelect(source.id)}
                                        on:keydown={(e) => e.key === 'Enter' && handleSourceSelect(source.id)}
                                    >
                                        <span class="source-menu-label">{source.label}</span>
                                        <span class="source-menu-format">{source.format.toUpperCase()}</span>
                                        {#if isActive}
                                            <Icon name="check" size={14} className="source-menu-check" />
                                        {:else if isCached}
                                            <span class="source-menu-cached" title={$_('lyrics.cached')}>●</span>
                                        {/if}
                                        <button
                                            class="source-menu-delete"
                                            disabled={!isCached}
                                            title={isCached ? `Delete ${source.label} lyrics file` : 'No cached file'}
                                            aria-label={`Delete ${source.label} lyrics`}
                                            on:click={(e) => handleDeleteSource(source.id, source.label, e)}
                                        >
                                            <Icon name="trash" size={13} />
                                        </button>
                                    </li>
                                {/each}
                            </ul>
                        {/if}
                    </div>
                {/if}

                <!-- Romanization toggle (shown only when Korean or Japanese is detected) -->
                {#if $lyricsData?.lines && $lyricsData.lines.length > 0 && $lyricsScriptInfo.canRomanize}
                    <button
                        type="button"
                        class="romanize-btn"
                        class:active={$lyricsRomanizationEnabled}
                        class:loading={$lyricsRomanizationLoading}
                        aria-pressed={$lyricsRomanizationEnabled}
                        aria-busy={$lyricsRomanizationLoading}
                        aria-label={$_('lyrics.romanize', { default: 'Romanize lyrics' })}
                        title={$_('lyrics.romanize', { default: 'Romanize lyrics' })}
                        on:click={toggleLyricsRomanization}
                    >
                        <span aria-hidden="true">{$lyricsScriptInfo.badge ?? 'Aa'}</span>
                    </button>
                {/if}

                <!-- Share Lyric Card -->
                {#if $lyricsData?.lines && $lyricsData.lines.length > 0}
                    <button
                        class="icon-btn share-card-hint-btn"
                        title={$_('lyrics.shareCard') || 'Share Lyric Card'}
                        aria-label="Share Lyric Card"
                        on:click={() => {
                            dismissHint("lyric-card-share");
                            showLyricCardModal = true;
                        }}
                    >
                        <Icon name="share" size={19} />
                        {#if !$seenHints.includes("lyric-card-share")}
                            <span class="hint-dot" aria-hidden="true"></span>
                        {/if}
                    </button>
                {/if}

                <!-- Import button -->
                <button
                    class="icon-btn"
                    title={$_('lyrics.importTooltip')}
                    aria-label="Import lyrics file"
                    on:click={handleImportLyrics}
                >
                    <Icon name="download" size={20} />
                </button>

                <!-- Close -->
                <button
                    class="close-btn"
                    on:click={() => lyricsVisible.set(false)}
                    title={$_('lyrics.closePanel')}
                    aria-label="Close lyrics panel"
                >
                    <Icon name="x" size={20} />
                </button>
            </div>
        </header>

        <!-- Content -------------------------------------------------------- -->
        {#if $lyricsLoading}
            <div class="lyrics-content">
                <div class="lyrics-status">
                    <div class="loading-spinner"></div>
                    <span>{$_('lyrics.searching')}</span>
                </div>
            </div>

        {:else if $lyricsError && !$lyricsData}
            <div class="lyrics-content">
                <div class="lyrics-status">
                    <Icon name="music" size={48} />
                    <span>{$_('lyrics.notFound')}</span>
                    {#if $currentTrack}
                        <span class="lyrics-track-info">
                            {$currentTrack.title || $_('common.unknown')} - {$currentTrack.artist ||
                                $_('common.unknown')}
                        </span>
                        <div class="custom-query-block">
                            <span class="custom-query-hint">Try a different query?</span>
                            <div class="custom-query-row">
                                <input
                                    type="text"
                                    class="custom-query-input"
                                    bind:value={customQueryInput}
                                    on:input={handleCustomQueryInput}
                                    on:keydown={(e) => e.key === 'Enter' && customQueryChanged && retryWithCustomQuery()}
                                    placeholder={defaultQueryText}
                                    aria-label="Custom lyrics search query"
                                />
                                {#if customQueryChanged}
                                    <button
                                        class="custom-query-retry"
                                        on:click={retryWithCustomQuery}
                                        title="Retry with this query"
                                        aria-label="Retry with this query"
                                    >
                                        <Icon name="refresh" size={14} />
                                        Retry
                                    </button>
                                {/if}
                            </div>
                            <span class="custom-query-tip">Pro tip: use $title, $artist, or $album to keep the real metadata while customizing your query.</span>
                        </div>
                    {/if}

                    {#if showSourcePicker}
                        <div class="no-lyrics-sources">
                            <span class="no-lyrics-hint">{$_('lyrics.trySource')}</span>
                            <div class="no-lyrics-source-btns">
                                {#if $availableSources.includes('user')}
                                    <button class="source-try-btn" on:click={() => handleSourceSelect('user')}>
                                        {$_('lyrics.imported')}
                                    </button>
                                {/if}
                                {#if $availableSources.includes('embedded')}
                                    <button class="source-try-btn" on:click={() => handleSourceSelect('embedded')}>
                                        {$_('lyrics.embedded')}
                                    </button>
                                {/if}
                                {#each LYRICS_SOURCES as source}
                                    <button
                                        class="source-try-btn"
                                        on:click={() => handleSourceSelect(source.id)}
                                    >{source.label}</button>
                                {/each}
                            </div>
                        </div>
                    {/if}
                </div>
            </div>

        {:else if $lyricsData && $lyricsData.lines.length > 0}
            <LyricsView style={lyricsViewStyle} />

        {:else if !$currentTrack}
            <div class="lyrics-content">
                <div class="lyrics-status">
                    <Icon name="music" size={48} />
                    <span>{$_('lyrics.idle')}</span>
                </div>
            </div>
        {/if}


        <!-- Footer --------------------------------------------------------- -->
        {#if $lyricsData}
            <footer class="lyrics-footer">
                <span class="lyrics-source">
                    {#if ($lyricsData.source as string) === 'user'}
                        {$_('lyrics.imported')} · {$lyricsData.format.toUpperCase()}{#if $lyricsData.hasSyllableSync} · {$_('lyrics.syllableSync')}{:else if $lyricsData.hasWordSync} · {$_('lyrics.wordSync')}{:else if hasLineSync} · {$_('lyrics.lineSync')}{/if}
                    {:else if ($lyricsData.source as string) === 'embedded'}
                        {$_('lyrics.embeddedTag')} · {($lyricsData as any).synced ? $_('lyrics.lineSync') : $_('lyrics.unsynced')}
                    {:else}
                        {ALL_SOURCE_LABELS[$lyricsData.source] ?? $lyricsData.source}
                        · {$lyricsData.format.toUpperCase()}
                        {#if $lyricsData.hasSyllableSync} · {$_('lyrics.syllableSync')}
                        {:else if $lyricsData.hasWordSync} · {$_('lyrics.wordSync')}
                        {:else if hasLineSync} · {$_('lyrics.lineSync')}
                        {:else} · {$_('lyrics.unsynced')}
                        {/if}
                    {/if}
                    {#if $lyricsRomanizationEnabled && $lyricsScriptInfo.canRomanize} · {$_('lyrics.romanized', { default: 'Romanized' })}{/if}
                </span>
            </footer>
        {/if}

    </aside>

    <LyricCardModal
        bind:open={showLyricCardModal}
        onClose={() => showLyricCardModal = false}
    />
{/if}

<style>
    /* ------------------------------------------------------------------ */
    /* Panel shell                                                          */
    /* ------------------------------------------------------------------ */
    .lyrics-panel {
        /* Theme-aware lyrics colors - light theme default */
        --lyrics-inactive: rgba(0, 0, 0, 0.4);
        --lyrics-near: rgba(0, 0, 0, 0.5);
        --lyrics-mid: rgba(0, 0, 0, 0.35);
        --lyrics-far: rgba(0, 0, 0, 0.25);
        --lyrics-past-near: rgba(0, 0, 0, 0.45);
        --lyrics-past-mid: rgba(0, 0, 0, 0.3);
        --lyrics-past-far: rgba(0, 0, 0, 0.2);

        width: 350px;
        min-width: 300px;
        max-width: 400px;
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
        animation: slideIn 0.3s ease;
        transition: width 0.3s cubic-bezier(0.25, 0.1, 0.25, 1),
                    min-width 0.3s cubic-bezier(0.25, 0.1, 0.25, 1),
                    max-width 0.3s cubic-bezier(0.25, 0.1, 0.25, 1),
                    opacity 0.25s ease,
                    border-left 0.3s ease;
    }

    /* Dark theme overrides */
    :global([data-theme="dark"]) .lyrics-panel {
        --lyrics-inactive: rgba(255, 255, 255, 0.4);
        --lyrics-near: rgba(255, 255, 255, 0.5);
        --lyrics-mid: rgba(255, 255, 255, 0.35);
        --lyrics-far: rgba(255, 255, 255, 0.25);
        --lyrics-past-near: rgba(255, 255, 255, 0.45);
        --lyrics-past-mid: rgba(255, 255, 255, 0.3);
        --lyrics-past-far: rgba(255, 255, 255, 0.2);
    }

    .lyrics-panel.closed {
        width: 0 !important;
        min-width: 0 !important;
        max-width: 0 !important;
        opacity: 0;
        padding: 0;
        border-left: none;
        overflow: hidden;
        pointer-events: none;
    }

    @keyframes slideIn {
        from {
            opacity: 0;
            transform: translateX(20px);
        }
        to {
            opacity: 1;
            transform: translateX(0);
        }
    }

    /* ------------------------------------------------------------------ */
    /* Header                                                               */
    /* ------------------------------------------------------------------ */
    .lyrics-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        padding: var(--spacing-md);
        border-bottom: 1px solid var(--border-color);
        flex-shrink: 0;
    }

    .lyrics-header h3 {
        font-size: var(--font-size-md);
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
    }

    .header-actions {
        display: flex;
        align-items: center;
        gap: 0.35rem;
    }

    /* ------------------------------------------------------------------ */
    /* Source picker                                                        */
    /* ------------------------------------------------------------------ */
    .source-picker { position: relative; }

    .source-pill {
        display: flex;
        align-items: center;
        gap: 4px;
        padding: 4px 10px;
        border-radius: var(--radius-full);
        background: var(--bg-highlight);
        border: 1px solid var(--border-color);
        color: var(--text-secondary);
        font-size: 0.72rem;
        font-weight: var(--font-weight-semibold);
        letter-spacing: 0.3px;
        text-transform: uppercase;
        cursor: pointer;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
        white-space: nowrap;
    }

    .source-pill:hover,
    .source-pill.open {
        background: var(--bg-base);
        color: var(--text-primary);
        border-color: var(--accent-primary);
    }

    .source-pill :global(.source-pill-chevron) {
        opacity: 0.6;
        transition: transform var(--transition-fast);
        flex-shrink: 0;
    }
    .source-pill.open :global(.source-pill-chevron) { transform: rotate(180deg); }

    .source-menu {
        position: absolute;
        top: calc(100% + 6px);
        right: 0;
        min-width: 260px;
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        box-shadow: var(--shadow-lg);
        padding: 4px;
        z-index: 200;
        list-style: none;
    }

    @keyframes menuIn {
        from { opacity: 0; transform: translateY(-4px) scale(0.97); }
        to   { opacity: 1; transform: translateY(0) scale(1); }
    }

    .source-menu-item {
        display: flex;
        align-items: center;
        gap: 6px;
        padding: 8px 8px 8px 12px;
        border-radius: calc(var(--radius-md) - 2px);
        font-size: 0.82rem;
        font-weight: var(--font-weight-medium);
        color: var(--text-secondary);
        cursor: pointer;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
    }
    .source-menu-item:hover { background: var(--bg-highlight); color: var(--text-primary); }
    .source-menu-item.active { color: var(--text-primary); font-weight: var(--font-weight-semibold); }

    .source-menu-label  { flex: 1; }

    .source-menu-format {
        font-size: 0.65rem;
        font-weight: var(--font-weight-bold);
        letter-spacing: 0.4px;
        color: var(--text-subdued);
        background: var(--bg-highlight);
        border-radius: 3px;
        padding: 1px 4px;
        flex-shrink: 0;
    }

    .source-menu-item :global(.source-menu-check)  { color: var(--accent-primary); flex-shrink: 0; }

    .source-menu-cached {
        font-size: 0.5rem;
        color: var(--accent-primary);
        opacity: 0.5;
        flex-shrink: 0;
    }

    /* delete button . red, greyed out when there's no cached file */
    .source-menu-delete {
        display: flex;
        align-items: center;
        justify-content: center;
        width: 24px;
        height: 24px;
        flex-shrink: 0;
        border-radius: var(--radius-full);
        color: #e05555;
        background: transparent;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
        margin-left: 2px;
    }
    .source-menu-delete:hover:not(:disabled) {
        background: rgba(224, 85, 85, 0.15);
        color: #ff4d4d;
    }
    .source-menu-delete:disabled {
        color: var(--text-subdued);
        opacity: 0.3;
        cursor: not-allowed;
    }

    /* ------------------------------------------------------------------ */
    /* Header icon buttons                                                  */
    /* ------------------------------------------------------------------ */
    .icon-btn,
    .close-btn {
        display: flex;
        align-items: center;
        justify-content: center;
        width: 36px;
        height: 36px;
        border-radius: var(--radius-full);
        color: var(--text-secondary);
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
    }
    .icon-btn:hover,
    .close-btn:hover {
        color: var(--text-primary);
        background-color: var(--surface-subtle-hover);
        transform: scale(1.05);
    }
    .icon-btn:focus-visible,
    .close-btn:focus-visible,
    .source-pill:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
    }

    .romanize-btn {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        height: 32px;
        min-width: 38px;
        padding: 0 9px;
        border-radius: var(--radius-full);
        background: transparent;
        border: 1px solid color-mix(in srgb, var(--text-primary) 48%, var(--bg-elevated));
        color: var(--text-secondary);
        font-size: 0.74rem;
        font-weight: 700;
        letter-spacing: 0.02em;
        cursor: pointer;
        flex-shrink: 0;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast);
    }
    .romanize-btn:hover:not(.active) {
        background: var(--surface-subtle-hover);
        color: var(--text-primary);
        border-color: var(--text-secondary);
    }
    .romanize-btn.active {
        background: var(--accent-primary);
        border-color: var(--accent-primary);
        color: var(--text-on-accent, #ffffff);
    }
    .romanize-btn.loading {
        opacity: 0.75;
        cursor: progress;
    }
    .romanize-btn:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
    }

    /* ------------------------------------------------------------------ */
    /* Content area                                                         */
    /* ------------------------------------------------------------------ */
    /*
     * this .lyrics-content is only used for the loading/error/no track fallback states below
     actual lyrics list has its own copy of this rule
     */
    .lyrics-content {
        flex: 1;
        overflow-y: auto;
        padding: var(--spacing-xl) var(--spacing-md);
        mask-image: linear-gradient(
            to bottom,
            transparent 0%,
            black 8%,
            black 90%,
            transparent 100%
        );
        -webkit-mask-image: linear-gradient(
            to bottom, transparent 0%, black 8%, black 90%, transparent 100%
        );
    }

    /* ------------------------------------------------------------------ */
    /* Status states                                                        */
    /* ------------------------------------------------------------------ */
    .lyrics-status {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        height: 100%;
        gap: var(--spacing-md);
        color: var(--text-subdued);
        text-align: center;
    }

    .loading-spinner {
        width: 32px;
        height: 32px;
        border: 3px solid var(--bg-highlight);
        border-top-color: var(--accent-primary);
        border-radius: 50%;
        animation: spin 1s linear infinite;
    }

    @keyframes spin {
        to {
            transform: rotate(360deg);
        }
    }

    .lyrics-track-info {
        font-size: var(--font-size-xs);
        opacity: 0.7;
    }

    .custom-query-block {
        display: flex;
        flex-direction: column;
        align-items: center;
        gap: 6px;
        margin-top: var(--spacing-sm);
        width: 100%;
        max-width: 320px;
    }

    .custom-query-hint {
        font-size: 0.72rem;
        opacity: 0.6;
        text-transform: uppercase;
        letter-spacing: 0.4px;
    }

    .custom-query-row {
        display: flex;
        align-items: center;
        gap: 6px;
        width: 100%;
    }

    .custom-query-input {
        flex: 1;
        min-width: 0;
        padding: 7px 12px;
        border-radius: var(--radius-full);
        border: 1px solid var(--border-color);
        background: var(--bg-highlight);
        color: var(--text-primary);
        font-size: 0.8rem;
        text-align: center;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
    }
    .custom-query-input::placeholder { color: var(--text-subdued); }
    .custom-query-input:focus {
        outline: none;
        border-color: var(--accent-primary);
        background: var(--bg-base);
    }

    .custom-query-retry {
        display: flex;
        align-items: center;
        gap: 5px;
        flex-shrink: 0;
        padding: 7px 12px;
        border-radius: var(--radius-full);
        border: 1px solid var(--accent-primary);
        background: var(--accent-primary);
        color: #fff;
        font-size: 0.78rem;
        font-weight: 600;
        cursor: pointer;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
        animation: menuIn 0.15s ease;
    }
    .custom-query-retry:hover { filter: brightness(1.1); }

    .custom-query-tip {
        font-size: 0.68rem;
        opacity: 0.5;
        text-align: center;
        line-height: 1.3;
    }

    .no-lyrics-sources {
        display: flex;
        flex-direction: column;
        align-items: center;
        gap: 8px;
        margin-top: var(--spacing-sm);
    }
    .no-lyrics-hint {
        font-size: 0.72rem;
        opacity: 0.6;
        text-transform: uppercase;
        letter-spacing: 0.4px;
    }
    .no-lyrics-source-btns {
        display: flex;
        gap: 6px;
        flex-wrap: wrap;
        justify-content: center;
    }
    .source-try-btn {
        padding: 5px 12px;
        border-radius: var(--radius-full);
        border: 1px solid var(--border-color);
        background: var(--bg-highlight);
        color: var(--text-secondary);
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
    }
    .source-try-btn:hover { background: var(--accent-primary); color: #fff; border-color: var(--accent-primary); }


    /* ------------------------------------------------------------------ */
    /* Footer                                                               */
    /* ------------------------------------------------------------------ */
    .lyrics-footer {
        padding: var(--spacing-sm) var(--spacing-md);
        border-top: 1px solid var(--border-color);
        flex-shrink: 0;
        opacity: 0.5;
        transition: opacity var(--transition-fast);
    }

    .lyrics-footer:hover {
        opacity: 1;
    }

    .lyrics-source {
        font-size: 0.65rem;
        color: var(--text-subdued);
        text-transform: uppercase;
        letter-spacing: 0.5px;
    }

    /* ------------------------------------------------------------------ */
    /* Mobile                                                               */
    /* ------------------------------------------------------------------ */
    .lyrics-panel.mobile {
        position: fixed;
        top: 0;
        left: 0;
        right: 0;
        bottom: 0;
        width: 100%;
        max-width: 100%;
        min-width: 0;
        z-index: var(--z-panel, 2100);
        border-left: none;
        border-radius: 0;
        animation: none;
        transform: translate3d(0, 0, 0);
        opacity: 1;
        will-change: transform, opacity;
        contain: layout style;
        transition:
            transform 0.32s cubic-bezier(0.32, 0.72, 0, 1),
            opacity 0.22s ease;
    }

    .lyrics-panel.mobile.closed {
        width: 100% !important;
        min-width: 0 !important;
        max-width: 100% !important;
        padding: 0;
        border-left: none;
        opacity: 0;
        transform: translate3d(0, 100%, 0);
        pointer-events: none;
    }

    @media (prefers-reduced-motion: reduce) {
        .lyrics-panel.mobile,
        .source-pill :global(.source-pill-chevron) {
            transition: none;
        }
    }
    .lyrics-panel.mobile .lyrics-header {
        padding: var(--spacing-md);
        padding-top: calc(var(--spacing-md) + var(--safe-area-top, 0px));
    }

    .lyrics-panel.mobile .lyrics-content {
        padding-bottom: calc(var(--spacing-xl) + var(--safe-area-bottom, 0px));
    }

    .lyrics-panel.mobile .lyrics-footer {
        opacity: 1;
        padding-bottom: calc(var(--spacing-sm) + var(--safe-area-bottom, 0px));
    }

    .lyrics-panel.mobile .icon-btn,
    .lyrics-panel.mobile .close-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
    }

    .lyrics-panel.mobile .romanize-btn {
        min-width: 44px;
        min-height: 44px;
        height: 44px;
        padding: 0 10px;
    }

    @media (max-width: 400px) {
        .lyrics-panel.mobile .lyrics-header {
            flex-wrap: wrap;
            row-gap: 6px;
        }
        .lyrics-panel.mobile .source-pill-label {
            max-width: 84px;
            overflow: hidden;
            text-overflow: ellipsis;
        }
    }

    .lyrics-panel.mobile .source-pill {
        min-height: 36px;
    }

    .lyrics-panel.mobile .source-menu-delete {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
    }

    .lyrics-panel.mobile .custom-query-input {
        font-size: 1rem;
    }

    /* .lyric-line sizing for mobile is handled via
    --lyrics-font-size/--lyrics-active-font-size custom properties passed to LyricsView
     * (see lyricsViewStyle) */
    .lyrics-panel.mobile .source-menu {
        right: 0;
        left: auto;
        max-width: calc(100vw - 32px);
    }

    .share-card-hint-btn {
        position: relative;
    }

    .hint-dot {
        position: absolute;
        top: 4px;
        right: 4px;
        width: 7px;
        height: 7px;
        border-radius: var(--radius-full, 9999px);
        background: var(--accent-primary);
        box-shadow: 0 0 0 2px var(--bg-base);
        pointer-events: none;
    }

</style>
