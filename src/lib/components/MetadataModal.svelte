<script lang="ts">
    import { onMount, onDestroy } from "svelte";
    import { _ } from "svelte-i18n";
    import { registerBackHandler } from "$lib/stores/mobile";
    import { getTrackCoverSrc, type Track } from "$lib/api/tauri";
    import { addToast } from "$lib/stores/toast";
    import Icon from "$lib/components/Icon.svelte";

    export let track: Track;
    export let onClose: () => void;

    let unregisterBackHandler: (() => void) | null = null;
    let copiedPath = false;

    $: coverSrc = getTrackCoverSrc(track);

    onMount(() => {
        unregisterBackHandler = registerBackHandler(() => {
            onClose();
            return true;
        });
    });

    onDestroy(() => {
        if (unregisterBackHandler) {
            unregisterBackHandler();
            unregisterBackHandler = null;
        }
    });

    async function copyPath() {
        if (!track.path) return;
        try {
            await navigator.clipboard.writeText(track.path);
            copiedPath = true;
            addToast($_('common.copiedToClipboard', { default: 'Path copied to clipboard' }), 'success', 2000);
            setTimeout(() => { copiedPath = false; }, 1500);
        } catch {
            addToast($_('common.copyFailed', { default: 'Failed to copy path' }), 'error');
        }
    }

    // Parse metadata_json into a display-friendly object
    $: metadata = (() => {
        if (!track.metadata_json) return null;
        try {
            return JSON.parse(track.metadata_json) as Record<string, string>;
        } catch {
            return null;
        }
    })();

    // Friendly labels for known keys
    const KEY_LABELS: Record<string, string> = {
        TrackTitle: "Title",
        TrackArtist: "Artist",
        AlbumTitle: "Album",
        AlbumArtist: "Album Artist",
        Composer: "Composer",
        Genre: "Genre",
        TrackNumber: "Track #",
        TrackTotal: "Total Tracks",
        DiscNumber: "Disc #",
        DiscTotal: "Total Discs",
        Year: "Year",
        Bpm: "BPM",
        Isrc: "ISRC",
        Label: "Label",
        CatalogNumber: "Catalog #",
        Comment: "Comment",
        Lyrics: "Lyrics",
        Conductor: "Conductor",
        Language: "Language",
        Publisher: "Publisher",
        EncoderSettings: "Encoder Settings",
    };

    function formatKey(key: string): string {
        return KEY_LABELS[key] ?? key.replace(/([A-Z])/g, " $1").trim();
    }

    function handleBackdropClick(e: MouseEvent) {
        if ((e.target as HTMLElement).classList.contains("modal-backdrop")) {
            onClose();
        }
    }

    function handleKeydown(e: KeyboardEvent) {
        if (e.key === "Escape") onClose();
    }
</script>

<svelte:window on:keydown={handleKeydown} />

<!-- svelte-ignore a11y-click-events-have-key-events a11y-no-static-element-interactions -->
<div class="modal-backdrop" on:click={handleBackdropClick}>
    <div
        class="modal"
        role="dialog"
        aria-modal="true"
        aria-label="Track metadata"
    >
        <header class="modal-header">
            <div class="cover-thumb">
                {#if coverSrc}
                    <img src={coverSrc} alt={track.album ?? track.title ?? ''} />
                {:else}
                    <Icon name="music" size={22} />
                {/if}
            </div>
            <div class="modal-title">
                <h2>{track.title ?? $_('common.unknownTrack')}</h2>
                <p class="subtitle">
                    {track.artist ?? $_('common.unknownArtist')}{track.album
                        ? " · " + track.album
                        : ""}
                </p>
                {#if track.format || track.bitrate || track.duration}
                    <div class="spec-pills">
                        {#if track.format}
                            <span class="spec-pill">{track.format.toUpperCase()}</span>
                        {/if}
                        {#if track.bitrate}
                            <span class="spec-pill">{track.bitrate} kbps</span>
                        {/if}
                        {#if track.duration}
                            <span class="spec-pill">
                                {Math.floor(track.duration / 60)}:{String(Math.floor(track.duration % 60)).padStart(2, "0")}
                            </span>
                        {/if}
                    </div>
                {/if}
            </div>
            <button class="close-btn" on:click={onClose} aria-label="Close">
                <Icon name="x" size={18} />
            </button>
        </header>

        <div class="modal-body">
            <!-- Core info always shown -->
            {#if track.date_added || track.path}
                <section class="metadata-section">
                    <h3 class="section-label">{$_('metadata.fileInfo')}</h3>
                    <div class="metadata-grid">
                        {#if track.date_added}
                            <div class="metadata-row">
                                <span class="meta-key">{$_('trackList.dateAdded')}</span>
                                <span class="meta-value">
                                    {new Date(track.date_added).toLocaleDateString()}
                                </span>
                            </div>
                        {/if}
                        {#if track.path}
                            <div class="metadata-row file-path-row">
                                <span class="meta-key">{$_('metadata.path')}</span>
                                <div class="path-value-wrap">
                                    <span class="meta-value path">{track.path}</span>
                                    <button
                                        type="button"
                                        class="copy-path-btn"
                                        on:click={copyPath}
                                        title={$_('common.copy', { default: 'Copy path' })}
                                        aria-label={$_('common.copy', { default: 'Copy path' })}
                                    >
                                        <Icon name={copiedPath ? "check" : "copy"} size={14} />
                                    </button>
                                </div>
                            </div>
                        {/if}
                    </div>
                </section>
            {/if}

            <!-- Embedded tags -->
            {#if metadata && Object.keys(metadata).length > 0}
                <section class="metadata-section">
                    <h3 class="section-label">{$_('metadata.embeddedTags')}</h3>
                    <div class="metadata-grid">
                        {#each Object.entries(metadata) as [key, value]}
                            {#if value && key !== "Lyrics"}
                                <div class="metadata-row">
                                    <span class="meta-key"
                                        >{$_(`metadata.field.${key}`, { default: formatKey(key) })}</span
                                    >
                                    <span class="meta-value">{value}</span>
                                </div>
                            {/if}
                        {/each}
                    </div>
                </section>

                <!-- Lyrics shown separately if present -->
                {#if metadata["Lyrics"]}
                    <section class="metadata-section">
                        <h3 class="section-label">{$_('metadata.embeddedLyrics')}</h3>
                        <pre class="lyrics-block">{metadata["Lyrics"]}</pre>
                    </section>
                {/if}
            {:else}
                <div class="no-metadata">
                    <span>{$_('metadata.noMetadata')}</span>
                </div>
            {/if}
        </div>
    </div>
</div>

<style>
    .modal-backdrop {
        position: fixed;
        inset: 0;
        background: rgba(0, 0, 0, 0.6);
        backdrop-filter: blur(6px);
        display: flex;
        align-items: center;
        justify-content: center;
        z-index: var(--z-modal, 4000);
        padding: calc(16px + var(--safe-area-top, 0px)) 16px calc(16px + var(--safe-area-bottom, 0px));
    }

    .modal {
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-lg);
        width: min(680px, 100%);
        max-height: 90dvh;
        display: flex;
        flex-direction: column;
        overflow: hidden;
        box-shadow: var(--shadow-lg);
        animation: modal-in 0.2s cubic-bezier(0.16, 1, 0.3, 1) both;
    }

    @keyframes modal-in {
        from {
            opacity: 0;
            transform: scale(0.96) translateY(8px);
        }
        to {
            opacity: 1;
            transform: scale(1) translateY(0);
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .modal {
            animation: none;
        }
    }

    .modal-header {
        display: flex;
        align-items: center;
        gap: 0.9rem;
        padding: 1.15rem 1.25rem 1rem;
        border-bottom: 1px solid var(--border-color);
        flex-shrink: 0;
        position: relative;
    }

    .cover-thumb {
        width: 54px;
        height: 54px;
        border-radius: var(--radius-md);
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        overflow: hidden;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        flex-shrink: 0;
    }

    .cover-thumb img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .modal-title {
        flex: 1;
        min-width: 0;
    }

    .modal-title h2 {
        margin: 0;
        font-size: 1.05rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .subtitle {
        margin: 0.15rem 0 0;
        font-size: 0.82rem;
        color: var(--text-secondary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .spec-pills {
        display: flex;
        flex-wrap: wrap;
        gap: 0.35rem;
        margin-top: 0.45rem;
    }

    .spec-pill {
        font-size: 0.7rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-secondary);
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-sm);
        padding: 0.12rem 0.45rem;
        line-height: 1.3;
    }

    .close-btn {
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        color: var(--text-secondary);
        cursor: pointer;
        border-radius: 50%;
        width: 32px;
        height: 32px;
        min-width: 32px;
        min-height: 32px;
        display: flex;
        align-items: center;
        justify-content: center;
        align-self: flex-start;
        flex-shrink: 0;
        transition:
            background var(--transition-fast),
            color var(--transition-fast);
    }

    .close-btn:hover {
        background: var(--bg-highlight);
        color: var(--text-primary);
    }

    .modal-body {
        padding: 1rem 1.25rem 1.25rem;
        overflow-y: auto;
        overscroll-behavior: contain;
        display: flex;
        flex-direction: column;
        gap: 1.25rem;
    }

    .section-label {
        font-size: 0.68rem;
        font-weight: var(--font-weight-semibold);
        text-transform: uppercase;
        letter-spacing: 0.1em;
        color: var(--text-subdued);
        margin: 0 0 0.5rem;
    }

    .metadata-grid {
        display: flex;
        flex-direction: column;
        gap: 0;
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        overflow: hidden;
    }

    .metadata-row {
        display: grid;
        grid-template-columns: minmax(115px, 32%) 1fr;
        align-items: baseline;
        gap: 0.75rem;
        padding: 0.52rem 0.85rem;
        border-bottom: 1px solid var(--border-color);
        transition: background var(--transition-fast);
    }

    .metadata-row:last-child {
        border-bottom: none;
    }

    .metadata-row:hover {
        background: var(--bg-surface);
    }

    .meta-key {
        font-size: 0.78rem;
        color: var(--text-secondary);
    }

    .meta-value {
        font-size: 0.83rem;
        color: var(--text-primary);
        word-break: break-word;
        min-width: 0;
        user-select: text;
    }

    .file-path-row {
        align-items: center;
    }

    .path-value-wrap {
        display: flex;
        align-items: center;
        gap: 0.5rem;
        min-width: 0;
    }

    .path {
        flex: 1;
        font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
        font-size: 0.73rem;
        color: var(--text-secondary);
        word-break: break-all;
    }

    .copy-path-btn {
        background: transparent;
        border: 1px solid var(--border-color);
        color: var(--text-secondary);
        border-radius: var(--radius-sm);
        width: 26px;
        height: 26px;
        display: flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
        flex-shrink: 0;
        transition:
            background var(--transition-fast),
            color var(--transition-fast);
    }

    .copy-path-btn:hover {
        background: var(--bg-highlight);
        color: var(--text-primary);
    }

    .lyrics-block {
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        padding: 1rem;
        font-size: 0.82rem;
        color: var(--text-secondary);
        line-height: 1.7;
        white-space: pre-wrap;
        user-select: text;
        margin: 0;
        max-height: 200px;
        overflow-y: auto;
    }

    .no-metadata {
        padding: 1.5rem;
        text-align: center;
        color: var(--text-subdued);
        font-size: 0.85rem;
        background: var(--bg-surface);
        border-radius: var(--radius-md);
    }

    /* ── Mobile: bottom-sheet style ── */
    :global(html.layout-mobile) .modal-backdrop {
        padding: var(--safe-area-top, 16px) 0 0;
        align-items: flex-end;
    }

    :global(html.layout-mobile) .modal {
        border-radius: var(--radius-lg) var(--radius-lg) 0 0;
        width: 100%;
        max-height: 90dvh;
        border-bottom: none;
        padding-bottom: var(--safe-area-bottom, 0px);
    }

    @keyframes modal-in-mobile {
        from {
            opacity: 0;
            transform: translateY(40px) scale(0.96);
        }
        to {
            opacity: 1;
            transform: translateY(0) scale(1);
        }
    }

    :global(html.layout-mobile) .modal {
        animation-name: modal-in-mobile;
        animation-duration: 0.32s;
        animation-timing-function: var(--ease-spring-smooth, cubic-bezier(0.16, 1, 0.3, 1));
    }

    :global(html.layout-mobile) .modal-header {
        padding: 1.15rem 1rem 0.75rem;
    }

    /* Drag handle hint */
    :global(html.layout-mobile) .modal-header::before {
        content: "";
        position: absolute;
        top: 0.45rem;
        left: 50%;
        transform: translateX(-50%);
        width: 36px;
        height: 4px;
        border-radius: 2px;
        background: var(--bg-highlight);
    }

    :global(html.layout-mobile) .modal-body {
        padding: 0.75rem 1rem 1rem;
    }

    :global(html.layout-mobile) .close-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
    }

    :global(html.layout-mobile) .lyrics-block {
        max-height: none;
        overflow-y: visible;
    }

    :global(html.layout-mobile) .meta-key {
        min-width: 0;
        font-size: var(--font-size-xs);
    }

    :global(html.layout-mobile) .copy-path-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
    }

    :global(html.layout-mobile) .meta-value {
        font-size: 0.8rem;
    }

    :global(html.layout-mobile) .metadata-row {
        grid-template-columns: minmax(90px, 35%) 1fr;
        padding: 0.55rem 0.75rem;
        gap: 0.5rem;
    }
</style>
