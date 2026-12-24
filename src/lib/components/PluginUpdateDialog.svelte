<script lang="ts">
    import { modalLifecycle } from "$lib/actions/modalLifecycle";
    import { _ } from "svelte-i18n";
    import { createEventDispatcher } from "svelte";
    import {
        pluginStore,
        type PluginUpdateInfo,
    } from "$lib/stores/plugin-store";
    import Icon from "$lib/components/Icon.svelte";
    import { isMobile } from "$lib/stores/mobile";
    import { sheetDragDismiss } from "$lib/actions/sheetDrag";
    import {
        modalBackdropTransition,
        responsiveModalInTransition,
        responsiveModalOutTransition,
    } from "$lib/motion";

    const dispatch = createEventDispatcher();

    function close() {
        dispatch("close");
    }

    // Per-plugin state
    type ItemState = 'idle' | 'loading' | 'success' | 'error';
    let itemStates: Record<string, ItemState> = {};
    let itemBtnEls: Record<string, HTMLButtonElement> = {};

    // Update All button state
    type UpdateAllState = 'idle' | 'loading' | 'success' | 'error';
    let updateAllState: UpdateAllState = 'idle';
    let updateAllBtnEl: HTMLButtonElement;

    // Confetti
    type Particle = { x: number; y: number; color: string; angle: number; speed: number };
    let confettiParticles: Particle[] = [];
    const COLORS = ['var(--accent-primary)', '#ff6b6b', '#ffd93d', '#6bceff', '#ff9f43'];

    function spawnConfetti(btnEl: HTMLButtonElement) {
        const rect = btnEl.getBoundingClientRect();
        confettiParticles = Array.from({ length: 22 }, (_, i) => ({
            x: rect.left + rect.width / 2,
            y: rect.top + rect.height / 2,
            color: COLORS[i % COLORS.length],
            angle: (i / 22) * 360,
            speed: 3 + Math.random() * 4,
        }));
        setTimeout(() => { confettiParticles = []; }, 1500);
    }

    $: updatedCount = Object.values(itemStates).filter(s => s === 'success').length;
    $: totalCount = $pluginStore.pendingUpdates.length;
    $: allDone = updatedCount === totalCount && totalCount > 0;
    $: skipLabel = updatedCount > 0 && !allDone
        ? $_('pluginUpdate.skipRemaining')
        : allDone
        ? $_('pluginUpdate.close')
        : $_('pluginUpdate.notNow');

    async function handleUpdateOne(update: PluginUpdateInfo) {
        if (itemStates[update.name] === 'loading' || itemStates[update.name] === 'success') return;
        itemStates[update.name] = 'loading';
        itemStates = itemStates;

        const success = await pluginStore.updatePlugin(update.name);

        if (success) {
            itemStates[update.name] = 'success';
            itemStates = itemStates;
            if (itemBtnEls[update.name]) spawnConfetti(itemBtnEls[update.name]);

            if (allDone) {
                setTimeout(close, 1800);
            }
        } else {
            itemStates[update.name] = 'error';
            itemStates = itemStates;
            setTimeout(() => {
                itemStates[update.name] = 'idle';
                itemStates = itemStates;
            }, 2500);
        }
    }

    async function handleUpdateAll() {
        if (updateAllState === 'loading') return;
        updateAllState = 'loading';

        const pending = $pluginStore.pendingUpdates.filter(
            u => itemStates[u.name] !== 'success' // skip already updated ones
        );

        let anyFailed = false;

        for (const update of pending) {
            if (itemStates[update.name] === 'success') continue;
            itemStates[update.name] = 'loading';
            itemStates = itemStates;

            const success = await pluginStore.updatePlugin(update.name);

            if (success) {
                itemStates[update.name] = 'success';
                itemStates = itemStates;
            } else {
                itemStates[update.name] = 'error';
                itemStates = itemStates;
                anyFailed = true;
            }
        }

        if (!anyFailed) {
            updateAllState = 'success';
            spawnConfetti(updateAllBtnEl);
            setTimeout(close, 1800);
        } else {
            updateAllState = 'error';
            setTimeout(() => { updateAllState = 'idle'; }, 2500);
        }
    }

    function handleSkip() {
        pluginStore.clearPendingUpdates();
        close();
    }
</script>

<div
    class="modal-overlay"
    class:mobile-menu-backdrop={$isMobile}
    on:click={close}
    transition:modalBackdropTransition
    role="presentation"
>
    <div
        class="modal-content"
        class:mobile-menu-sheet={$isMobile}
        use:sheetDragDismiss={{ enabled: $isMobile, onClose: close }}
        use:modalLifecycle={{ onEscape: close }}
        on:click|stopPropagation
        in:responsiveModalInTransition
        out:responsiveModalOutTransition
        role="dialog"
        aria-modal="true"
    >
        {#if $isMobile}
            <div class="sheet-handle-zone" aria-hidden="true">
                <div class="sheet-handle"></div>
            </div>
        {/if}
        <div class="modal-header">
            <h2>{$_('pluginUpdate.title')}</h2>
            <button class="close-btn" on:click={close} aria-label="Close">
                <Icon name="x" size={24} />
            </button>
        </div>

        <div class="modal-body">
            <p class="description">
                {$_('pluginUpdate.description')}
            </p>

            <div class="update-list">
                {#each $pluginStore.pendingUpdates as update}
                    {@const state = itemStates[update.name] ?? 'idle'}
                    <div class="update-item" class:done={state === 'success'}>
                        <div class="update-info">
                            <span class="plugin-name">{update.name}</span>
                            <div class="version-info">
                                <span class="old-version"
                                    >v{update.current_version}</span
                                >
                                <span class="arrow">→</span>
                                <span class="new-version"
                                    >v{update.new_version}</span
                                >
                            </div>
                        </div>
                        <div class="item-actions">
                            <a href={update.repo_url} target="_blank" rel="noopener noreferrer" class="changelog-link">
                                {$_('pluginUpdate.changelogLink')}
                            </a>
                            <button
                                class="btn-update-one"
                                class:loading={state === 'loading'}
                                class:success={state === 'success'}
                                class:error={state === 'error'}
                                disabled={state === 'loading' || state === 'success'}
                                bind:this={itemBtnEls[update.name]}
                                on:click={() => handleUpdateOne(update)}
                            >
                                {#if state === 'loading'}
                                    <Icon name="loader" size={14} />
                                {:else if state === 'success'}
                                    <Icon name="check" size={14} />
                                {:else if state === 'error'}
                                    <Icon name="x" size={14} />
                                {:else}
                                    {$_('pluginUpdate.updateBtn')}
                                {/if}
                            </button>
                        </div>
                    </div>
                {/each}
            </div>
        </div>

        <div class="modal-footer">
            <button class="btn-secondary" on:click={handleSkip}>
                {skipLabel}
            </button>
            <button
                class="btn-primary"
                class:loading={updateAllState === 'loading'}
                class:success={updateAllState === 'success'}
                class:error={updateAllState === 'error'}
                disabled={updateAllState === 'loading' || updateAllState === 'success' || allDone}
                bind:this={updateAllBtnEl}
                on:click={handleUpdateAll}
            >
                {#if updateAllState === 'loading'}
                    <Icon name="loader" size={16} />
                    {$_('pluginUpdate.updating')}
                {:else if updateAllState === 'success'}
                    <Icon name="check" size={16} />
                    {$_('pluginUpdate.done')}
                {:else if updateAllState === 'error'}
                    <Icon name="x" size={16} />
                    {$_('pluginUpdate.someFailed')}
                {:else if allDone}
                    {$_('pluginUpdate.allUpdated')}
                {:else}
                    {updatedCount > 0
                        ? $_('pluginUpdate.updateAllRemaining', { values: { count: totalCount - updatedCount } })
                        : $_('pluginUpdate.updateAll')}
                {/if}
            </button>
        </div>
    </div>
</div>

<!-- Confetti -->
{#each confettiParticles as p, i}
    <div
        class="confetti-particle"
        style="left: {p.x}px; top: {p.y}px; background: {p.color}; --angle: {p.angle}deg; --speed: {p.speed}; animation-delay: {i * 0.03}s;"
    ></div>
{/each}

<style>
    .modal-overlay {
        position: fixed;
        inset: 0;
        background-color: var(--backdrop-modal);
        display: flex;
        align-items: center;
        justify-content: center;
        z-index: var(--z-modal, 4000);
        backdrop-filter: var(--modal-backdrop-blur, blur(6px));
        padding: calc(16px + var(--safe-area-top, 0px)) 16px calc(16px + var(--safe-area-bottom, 0px));
    }

    :global(html.platform-android) .modal-overlay {
        backdrop-filter: none;
        -webkit-backdrop-filter: none;
    }

    .modal-content {
        background-color: var(--bg-elevated);
        width: 100%;
        max-width: 500px;
        max-height: 90dvh;
        border-radius: var(--radius-lg);
        border: 1px solid var(--border-color);
        display: flex;
        flex-direction: column;
        box-shadow:
            0 20px 25px -5px rgba(0, 0, 0, 0.1),
            0 10px 10px -5px rgba(0, 0, 0, 0.04);
        overflow: hidden;
    }

    .modal-header {
        padding: var(--spacing-lg);
        border-bottom: 1px solid var(--border-color);
        display: flex;
        justify-content: space-between;
        align-items: center;
        background-color: var(--bg-elevated);
    }

    .modal-header h2 {
        margin: 0;
        font-size: 1.25rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
    }

    .close-btn {
        background: none;
        border: none;
        color: var(--text-subdued);
        cursor: pointer;
        padding: 4px;
        border-radius: var(--radius-sm);
        transition: background-color 0.2s, border-color 0.2s, color 0.2s, opacity 0.2s, transform 0.2s;
    }

    .close-btn:hover {
        color: var(--text-primary);
        background-color: var(--surface-subtle-hover);
    }

    .modal-body {
        padding: var(--spacing-lg);
        overflow-y: auto;
        flex: 1;
        min-height: 0;
        max-height: 60dvh;
        overscroll-behavior-y: contain;
    }

    .description {
        color: var(--text-secondary);
        margin-top: 0;
        margin-bottom: var(--spacing-lg);
        font-size: 0.9375rem;
    }

    .update-list {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-sm);
    }

    .update-item {
        background-color: var(--surface-subtle);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        padding: var(--spacing-md);
        display: flex;
        align-items: center;
        justify-content: space-between;
        transition: border-color 0.2s, opacity 0.2s;
    }

    .update-item.done {
        opacity: 0.5;
        border-color: var(--accent-primary);
    }

    .update-info {
        display: flex;
        flex-direction: column;
        gap: 4px;
    }

    .plugin-name {
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
        font-size: 0.9375rem;
    }

    .version-info {
        display: flex;
        align-items: center;
        gap: 8px;
        font-size: var(--font-size-sm);
    }

    .old-version { color: var(--text-subdued); }
    .arrow { color: var(--text-subdued); }
    .new-version { color: var(--accent-success); font-weight: var(--font-weight-semibold); }

    .item-actions {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
    }

    .changelog-link {
        color: var(--accent-primary);
        font-size: var(--font-size-sm);
        text-decoration: none;
    }

    .changelog-link:hover { text-decoration: underline; }

    .btn-update-one {
        padding: 5px 12px;
        border-radius: var(--radius-sm);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-medium);
        background-color: var(--bg-elevated);
        color: var(--text-primary);
        border: 1px solid var(--border-color);
        cursor: pointer;
        transition: background-color 0.2s;
        display: flex;
        align-items: center;
        gap: 5px;
        min-width: 70px;
        justify-content: center;
    }

    .btn-update-one:hover:not(:disabled) { background-color: var(--bg-highlight); }
    .btn-update-one:disabled { cursor: not-allowed; }
    .btn-update-one.success { background-color: rgba(30,215,96,0.15); border-color: var(--accent-primary); color: var(--accent-primary); }
    .btn-update-one.error { background-color: rgba(239,68,68,0.15); border-color: var(--accent-error); color: var(--accent-error); }
    .btn-update-one.loading { opacity: 0.75; }

    .modal-footer {
        padding: var(--spacing-lg);
        border-top: 1px solid var(--border-color);
        display: flex;
        justify-content: flex-end;
        gap: var(--spacing-md);
        background-color: var(--bg-elevated);
    }

    .btn-primary {
        padding: 8px 16px;
        border-radius: var(--radius-sm);
        font-weight: var(--font-weight-medium);
        font-size: var(--font-size-base);
        cursor: pointer;
        transition: background-color 0.2s, border-color 0.2s, color 0.2s, opacity 0.2s, transform 0.2s;
        background-color: var(--accent-primary);
        color: var(--text-on-accent, #000000);
        border: none;
        display: flex;
        align-items: center;
        gap: 6px;
        min-width: 120px;
        justify-content: center;
    }

    .btn-primary:hover:not(:disabled) { opacity: 0.9; }
    .btn-primary:disabled { opacity: 0.5; cursor: not-allowed; }
    .btn-primary.success { background-color: var(--accent-primary); }
    .btn-primary.error { background-color: var(--accent-error); }

    .btn-secondary {
        padding: 8px 16px;
        border-radius: var(--radius-sm);
        font-weight: var(--font-weight-medium);
        font-size: var(--font-size-base);
        cursor: pointer;
        transition: background-color 0.2s, border-color 0.2s, color 0.2s, opacity 0.2s, transform 0.2s;
        background-color: transparent;
        color: var(--text-secondary);
        border: 1px solid var(--border-color);
    }

    .btn-secondary:hover {
        background-color: var(--surface-subtle);
        color: var(--text-primary);
    }

    .spin { animation: spin 0.8s linear infinite; }

    @keyframes spin { to { transform: rotate(360deg); } }

    .check-path {
        stroke-dasharray: 30;
        stroke-dashoffset: 30;
        animation: draw-check 0.5s ease forwards;
    }

    @keyframes draw-check { to { stroke-dashoffset: 0; } }

    .confetti-particle {
        position: fixed;
        width: 7px;
        height: 7px;
        border-radius: 2px;
        pointer-events: none;
        z-index: var(--z-modal, 4000);
        animation: confetti-burst 1.2s ease-out forwards;
    }

    @keyframes confetti-burst {
        0% { transform: translate(0,0) rotate(0deg) scale(1); opacity: 1; }
        100% {
            transform:
                translate(
                    calc(cos(var(--angle)) * calc(var(--speed) * 30px)),
                    calc(sin(var(--angle)) * calc(var(--speed) * 30px) - 80px)
                )
                rotate(720deg) scale(0);
            opacity: 0;
        }
    }

    :global(html.layout-mobile) .modal-header {
        padding: var(--spacing-md);
        gap: var(--spacing-sm);
    }

    :global(html.layout-mobile) .close-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        display: flex;
        align-items: center;
        justify-content: center;
    }

    :global(html.layout-mobile) .modal-body {
        padding: var(--spacing-md);
        max-height: none;
    }

    :global(html.layout-mobile) .update-item {
        flex-direction: column;
        align-items: stretch;
        gap: var(--spacing-sm);
    }

    :global(html.layout-mobile) .item-actions {
        justify-content: space-between;
    }

    :global(html.layout-mobile) .changelog-link,
    :global(html.layout-mobile) .btn-update-one {
        min-height: 44px;
        display: inline-flex;
        align-items: center;
    }

    :global(html.layout-mobile) .modal-footer {
        padding: var(--spacing-md) var(--spacing-md) calc(var(--spacing-md) + var(--safe-area-bottom, 0px));
        gap: var(--spacing-sm);
    }

    :global(html.layout-mobile) .btn-primary,
    :global(html.layout-mobile) .btn-secondary {
        min-height: 44px;
        flex: 1;
    }
</style>
