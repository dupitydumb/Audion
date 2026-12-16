<script lang="ts">
    import { _ } from "svelte-i18n";
    import { isMobile } from "$lib/stores/mobile";
    import { addToast } from "$lib/stores/toast";
    import { contextMenu } from "$lib/stores/ui";
    import {
        isPlaying,
        playbackContext,
        togglePlay,
        addToQueue,
    } from "$lib/stores/player";
    import {
        playlistGenerators,
        playGeneratedPlaylist,
        generatePlaylistTracks,
        saveTracksAsPlaylist,
        getGeneratorDefaultParams,
        generatorNeedsInput,
        type RegisteredPlaylistGenerator,
    } from "$lib/plugins/playlist-generators";
    import MediaCard from "$lib/components/MediaCard.svelte";
    import Icon from "$lib/components/Icon.svelte";
    import PlaylistGeneratorModal from "./PlaylistGeneratorModal.svelte";

    let modalOpen = false;
    let activeGeneratorKey: string | null = null;
    let playingKey: string | null = null;

    function openModal(generatorKey: string | null = null) {
        activeGeneratorKey = generatorKey;
        modalOpen = true;
    }

    function isGeneratorActive(gen: RegisteredPlaylistGenerator): boolean {
        return (
            $playbackContext?.type === "playlist" &&
            ($playbackContext.displayName === gen.name || $playbackContext.displayName === gen.id)
        );
    }

    async function handleQuickPlay(gen: RegisteredPlaylistGenerator) {
        if (isGeneratorActive(gen)) {
            togglePlay();
            return;
        }
        if (generatorNeedsInput(gen.paramsSchema)) {
            openModal(gen.key);
            return;
        }
        if (playingKey) return;
        playingKey = gen.key;
        try {
            const defaults = getGeneratorDefaultParams(gen.paramsSchema);
            const ok = await playGeneratedPlaylist(gen.key, defaults);
            if (!ok) {
                addToast($_("home.generatorNoMatches"), "info");
                openModal(gen.key);
            }
        } catch (err) {
            addToast(
                err instanceof Error ? err.message : "Failed to generate playlist",
                "error"
            );
        } finally {
            playingKey = null;
        }
    }

    async function handleQuickQueue(gen: RegisteredPlaylistGenerator) {
        if (generatorNeedsInput(gen.paramsSchema)) {
            openModal(gen.key);
            return;
        }
        try {
            const defaults = getGeneratorDefaultParams(gen.paramsSchema);
            const { tracks } = await generatePlaylistTracks(gen.key, defaults);
            if (tracks.length === 0) {
                addToast($_("home.generatorNoMatches"), "info");
                return;
            }
            addToQueue(tracks);
            addToast(
                $_("home.addedTracksToQueue", { values: { count: tracks.length } }),
                "success"
            );
        } catch (err) {
            addToast(
                err instanceof Error ? err.message : "Failed to generate playlist",
                "error"
            );
        }
    }

    async function handleQuickSave(gen: RegisteredPlaylistGenerator) {
        if (generatorNeedsInput(gen.paramsSchema)) {
            openModal(gen.key);
            return;
        }
        try {
            const defaults = getGeneratorDefaultParams(gen.paramsSchema);
            const { tracks } = await generatePlaylistTracks(gen.key, defaults);
            if (tracks.length === 0) {
                addToast($_("home.generatorNoMatches"), "info");
                return;
            }
            const { addedCount } = await saveTracksAsPlaylist(gen.name, tracks, gen.coverUrl);
            addToast(
                $_("home.savedGeneratedPlaylist", {
                    values: { name: gen.name, count: addedCount },
                }),
                "success"
            );
        } catch (err) {
            addToast(
                err instanceof Error ? err.message : "Failed to save playlist",
                "error"
            );
        }
    }

    function openCardContextMenu(gen: RegisteredPlaylistGenerator, e: MouseEvent) {
        e.preventDefault();
        const isActive = isGeneratorActive(gen);
        contextMenu.set({
            visible: true,
            x: e.clientX,
            y: e.clientY,
            items: [
                {
                    label: isActive && $isPlaying ? $_("common.pause") : $_("common.play"),
                    icon: isActive && $isPlaying ? "pause" : "play",
                    action: () => handleQuickPlay(gen),
                },
                {
                    label: $_("contextMenu.addToQueue"),
                    icon: "list-music",
                    action: () => handleQuickQueue(gen),
                },
                { type: "separator" },
                {
                    label: $_("home.customizeAndGenerate"),
                    icon: "sliders",
                    action: () => openModal(gen.key),
                },
                {
                    label: $_("home.savePlaylist"),
                    icon: "plus",
                    action: () => handleQuickSave(gen),
                },
            ],
        });
    }

    function getCoverStyle(gen: RegisteredPlaylistGenerator): string {
        if (gen.accentColor) {
            return `background: linear-gradient(135deg, ${gen.accentColor}, var(--bg-highlight));`;
        }
        let hash = 0;
        for (let i = 0; i < gen.id.length; i++) {
            hash = (hash * 31 + gen.id.charCodeAt(i)) | 0;
        }
        const hue = Math.abs(hash) % 360;
        return `background: linear-gradient(135deg, color-mix(in srgb, var(--accent-primary) 55%, hsl(${hue} 45% 24%)), var(--bg-highlight));`;
    }

    const ALLOWED_ICONS = new Set(["sparkles", "list-music", "sliders", "disc", "music", "heart-filled"]);

    function getCoverIcon(gen: RegisteredPlaylistGenerator): "sparkles" | "list-music" | "sliders" | "disc" | "music" | "heart-filled" {
        if (gen.icon && ALLOWED_ICONS.has(gen.icon)) {
            return gen.icon as any;
        }
        const id = gen.id;
        if (id.includes("liked")) return "heart-filled";
        if (id.includes("era") || id.includes("throwback")) return "disc";
        if (id.includes("rule")) return "sliders";
        if (id.includes("smart") || id.includes("discovery")) return "sparkles";
        if (id.includes("mood") || id.includes("genre")) return "music";
        return "list-music";
    }

    function handleMobileCardKeydown(e: KeyboardEvent, gen: RegisteredPlaylistGenerator) {
        if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            openModal(gen.key);
        }
    }
</script>

{#if $playlistGenerators.length > 0}
    {#if $isMobile}
        <section class="carousel-section">
            <h2 class="mobile-section-title">{$_("home.sections.generatedPlaylists")}</h2>
            <div class="carousel-container" role="list">
                {#each $playlistGenerators as gen (gen.key)}
                    {@const isNowPlaying = isGeneratorActive(gen) && $isPlaying}
                    {@const isPaused = isGeneratorActive(gen) && !$isPlaying}
                    <div
                        class="spotify-card"
                        class:active={isNowPlaying || isPaused}
                        role="button"
                        tabindex="0"
                        aria-label={gen.name}
                        on:click={() => openModal(gen.key)}
                        on:keydown={(e) => handleMobileCardKeydown(e, gen)}
                    >
                        <div class="card-art">
                            {#if gen.coverUrl}
                                <img src={gen.coverUrl} alt={gen.name} loading="lazy" decoding="async" />
                            {:else}
                                <div class="generator-cover" style={getCoverStyle(gen)}>
                                    <Icon name={getCoverIcon(gen)} size={36} />
                                </div>
                            {/if}
                            <button
                                type="button"
                                class="mobile-play-fab"
                                disabled={playingKey === gen.key}
                                aria-label={isNowPlaying ? $_("common.pause") : $_("common.play")}
                                on:click|stopPropagation={() => handleQuickPlay(gen)}
                            >
                                <Icon
                                    name={playingKey === gen.key ? "refresh-cw" : (isNowPlaying ? "pause" : "play")}
                                    size={15}
                                />
                            </button>
                        </div>
                        <div class="card-info">
                            <span class="card-title truncate-text" class:accent={isNowPlaying || isPaused}>{gen.name}</span>
                            <span class="card-subtitle truncate-text">{gen.pluginName}</span>
                        </div>
                    </div>
                {/each}
            </div>
        </section>
    {:else}
        <section class="home-section">
            <h2 class="section-title">{$_("home.sections.generatedPlaylists")}</h2>
            <div class="carousel-row" role="list">
                {#each $playlistGenerators as gen (gen.key)}
                    {@const isNowPlaying = isGeneratorActive(gen) && $isPlaying}
                    {@const isPaused = isGeneratorActive(gen) && !$isPlaying}
                    <div
                        class="carousel-card-wrapper"
                        role="listitem"
                        on:contextmenu={(e) => openCardContextMenu(gen, e)}
                    >
                        <MediaCard
                            {isNowPlaying}
                            {isPaused}
                            playTooltip={generatorNeedsInput(gen.paramsSchema) ? $_("home.customizeAndGenerate") : $_("common.play")}
                            resumeTooltip={$_("common.resume")}
                            pauseTooltip={$_("common.pause")}
                            primaryText={gen.name}
                            secondaryText={gen.pluginName}
                            ariaLabel={gen.name}
                            on:play={() => handleQuickPlay(gen)}
                            on:pause={togglePlay}
                            on:click={() => openModal(gen.key)}
                        >
                            <svelte:fragment slot="cover">
                                {#if gen.coverUrl}
                                    <img src={gen.coverUrl} alt={gen.name} loading="lazy" decoding="async" />
                                {:else}
                                    <div class="generator-cover" style={getCoverStyle(gen)}>
                                        <Icon name={getCoverIcon(gen)} size={40} />
                                    </div>
                                {/if}
                            </svelte:fragment>
                        </MediaCard>
                    </div>
                {/each}
            </div>
        </section>
    {/if}
{/if}

{#if modalOpen}
    <PlaylistGeneratorModal
        initialGeneratorKey={activeGeneratorKey}
        on:close={() => (modalOpen = false)}
    />
{/if}

<style>
    .home-section {
        margin-bottom: var(--spacing-xl);
    }

    .section-title {
        font-size: 1.4rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        margin: 0 0 var(--spacing-md) 0;
    }

    .spotify-card:focus-visible,
    .mobile-play-fab:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: var(--radius-sm);
    }

    .carousel-row {
        display: flex;
        gap: var(--spacing-md);
        overflow-x: auto;
        overscroll-behavior-x: contain;
        padding-bottom: var(--spacing-sm);
        scrollbar-width: thin;
        scrollbar-color: var(--surface-subtle-hover) transparent;
    }

    .carousel-card-wrapper {
        width: 160px;
        flex-shrink: 0;
    }

    .generator-cover {
        width: 100%;
        height: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-primary);
    }

    .card-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    /* Mobile carousel styles matching MobileHome playlist cards */
    .carousel-section {
        margin-bottom: var(--spacing-lg);
    }

    .mobile-section-title {
        font-size: 1.1875rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        padding: 0 var(--home-pad-x);
        margin: 0 0 var(--spacing-sm);
    }

    .carousel-container {
        display: flex;
        overflow-x: auto;
        gap: 12px;
        padding: 2px var(--home-pad-x) var(--spacing-sm);
        scroll-padding-inline: var(--home-pad-x);
        scroll-snap-type: x mandatory;
        -webkit-overflow-scrolling: touch;
        scrollbar-width: none;
    }

    .carousel-container::-webkit-scrollbar {
        display: none;
    }

    .spotify-card {
        flex: 0 0 auto;
        width: 148px;
        scroll-snap-align: start;
        background-color: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        padding: 10px;
        cursor: pointer;
        display: flex;
        flex-direction: column;
        gap: var(--spacing-sm);
        transition: background-color var(--transition-fast), border-color var(--transition-fast);
    }

    .spotify-card.active {
        border-color: color-mix(in srgb, var(--accent-primary) 55%, var(--border-color));
    }

    .spotify-card:active {
        background-color: var(--bg-highlight);
    }

    .card-art {
        position: relative;
        width: 100%;
        aspect-ratio: 1;
        border-radius: var(--radius-sm);
        overflow: hidden;
        background: var(--bg-highlight);
    }

    .mobile-play-fab {
        position: absolute;
        right: 6px;
        bottom: 6px;
        width: 34px;
        height: 34px;
        border-radius: var(--radius-full);
        background: var(--accent-primary);
        color: var(--text-on-accent);
        border: none;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
        box-shadow: var(--shadow-md);
    }

    .card-info {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
    }

    .card-title {
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
    }

    .card-title.accent {
        color: var(--accent-primary);
    }

    .card-subtitle {
        font-size: var(--font-size-xs);
        color: var(--text-subdued);
    }

    .truncate-text {
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }
</style>
