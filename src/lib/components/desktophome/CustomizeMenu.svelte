<script lang="ts">
    import { homeLayout, homePreset, setHomePreset, toggleSection } from "$lib/stores/homeLayout";
    import { createEventDispatcher } from "svelte";
    import { _ } from "svelte-i18n";
    import Icon from "$lib/components/Icon.svelte";
    import { isMobile } from "$lib/stores/mobile";
    import {
        modalBackdropTransition,
        responsiveModalInTransition,
        responsiveModalOutTransition,
    } from "$lib/motion";

    const dispatch = createEventDispatcher<{ close: void }>();

    function moveSection(index: number, delta: -1 | 1) {
        const target = index + delta;
        if (target < 0 || target >= $homeLayout.length) return;
        const next = [...$homeLayout];
        const [moved] = next.splice(index, 1);
        next.splice(target, 0, moved);
        homeLayout.set(next);
    }

    function handleKeydown(e: KeyboardEvent) {
        if (e.key === "Escape") {
            e.preventDefault();
            dispatch("close");
        }
    }

    let dragItemIndex: number | null = null;
    let dragTargetIndex: number | null = null;
    let itemRects: { top: number; bottom: number }[] = [];
    let sectionsListEl: HTMLElement;

    function getSectionDisplayName(id: string): string {
        switch (id) {
            case 'stats': return $_('home.sections.stats');
            case 'pinned': return $_('home.sections.pinned');
            case 'quickplay': return $_('home.sections.quickplay');
            case 'dailyMixes': return $_('home.sections.dailyMixes', { default: 'Daily Mixes' });
            case 'recent': return $_('home.sections.recent');
            case 'continue': return $_('home.sections.continue');
            case 'added': return $_('home.sections.added');
            case 'topTracks': return $_('home.sections.topTracks');
            case 'topAlbums': return $_('home.sections.topAlbums');
            case 'topArtists': return $_('home.sections.topArtists', { default: 'Top Artists' });
            case 'charts': return $_('home.sections.charts');
            default: return id;
        }
    }

    function startDrag(index: number, e: PointerEvent) {
        e.preventDefault();
        e.stopPropagation();
        (e.target as HTMLElement).setPointerCapture(e.pointerId);

        dragItemIndex = index;
        dragTargetIndex = index;

        if (sectionsListEl) {
            const children = sectionsListEl.children;
            itemRects = [];
            for (let i = 0; i < children.length; i++) {
                const r = children[i].getBoundingClientRect();
                itemRects.push({ top: r.top, bottom: r.bottom });
            }
        }

        document.addEventListener('pointermove', onDragMove);
        document.addEventListener('pointerup', onDragEnd);
    }

    function onDragMove(e: PointerEvent) {
        if (dragItemIndex === null) return;
        e.preventDefault();

        let target = dragItemIndex;
        for (let i = 0; i < itemRects.length; i++) {
            if (e.clientY < (itemRects[i].top + itemRects[i].bottom) / 2) {
                target = i;
                break;
            }
            target = i;
        }

        if (target !== dragTargetIndex) {
            if (dragTargetIndex !== null) {
                const items = [...$homeLayout];
                const [moved] = items.splice(dragItemIndex, 1);
                items.splice(target, 0, moved);
                homeLayout.set(items);
                dragItemIndex = target;
                if (sectionsListEl) {
                    const children = sectionsListEl.children;
                    itemRects = [];
                    for (let i = 0; i < children.length; i++) {
                        const r = children[i].getBoundingClientRect();
                        itemRects.push({ top: r.top, bottom: r.bottom });
                    }
                }
            }
            dragTargetIndex = target;
        }
    }

    function onDragEnd() {
        document.removeEventListener('pointermove', onDragMove);
        document.removeEventListener('pointerup', onDragEnd);
        dragItemIndex = null;
        dragTargetIndex = null;
        itemRects = [];
    }
</script>

<svelte:window on:keydown={handleKeydown} />

<div
    class="customize-overlay"
    class:mobile-menu-backdrop={$isMobile}
    transition:modalBackdropTransition
    role="presentation"
    on:click|self={() => dispatch('close')}
>
    <div
        class="customize-menu"
        class:mobile-menu-sheet={$isMobile}
        in:responsiveModalInTransition
        out:responsiveModalOutTransition
        role="dialog"
        aria-modal="true"
        aria-label="Customize Home Layout"
    >
        {#if $isMobile}
            <div class="sheet-handle-zone" aria-hidden="true">
                <div class="sheet-handle"></div>
            </div>
        {/if}
        <div class="customize-header">
            <h3>{$_('home.customizeTitle')}</h3>
            <button type="button" class="close-btn" on:click={() => dispatch('close')} aria-label="Close">
                <Icon name="x" size={18} />
            </button>
        </div>
        <div class="customize-body">
            <div class="preset-group">
                <span class="preset-group-label">{$_('home.preset.label', { default: 'Home Layout' })}</span>
                <div class="preset-segmented" role="radiogroup" aria-label={$_('home.preset.label', { default: 'Home Layout' })}>
                    <button
                        type="button"
                        role="radio"
                        aria-checked={$homePreset === 'editorial'}
                        class="preset-option"
                        class:active={$homePreset === 'editorial'}
                        on:click={() => setHomePreset('editorial')}
                    >
                        <span class="preset-title">{$_('home.preset.editorial', { default: 'Editorial' })}</span>
                        <span class="preset-hint">{$_('home.preset.editorialHint', { default: 'Featured album spotlight with varied shelf layouts' })}</span>
                    </button>
                    <button
                        type="button"
                        role="radio"
                        aria-checked={$homePreset === 'classic'}
                        class="preset-option"
                        class:active={$homePreset === 'classic'}
                        on:click={() => setHomePreset('classic')}
                    >
                        <span class="preset-title">{$_('home.preset.classic', { default: 'Classic' })}</span>
                        <span class="preset-hint">{$_('home.preset.classicHint', { default: 'Compact quick-play grid with uniform shelves' })}</span>
                    </button>
                </div>
            </div>
            <p class="customize-instructions">{$_('home.customizeHint')}</p>
            <div class="sections-list" bind:this={sectionsListEl}>
                {#each $homeLayout as section, i (section.id)}
                    <div
                        class="section-item"
                        class:dragging={dragItemIndex === i}
                    >
                        <span
                            class="drag-handle"
                            role="button"
                            tabindex="0"
                            aria-label="Drag to reorder"
                            on:pointerdown={(e) => startDrag(i, e)}
                        >
                            <Icon name="drag-handle" size={16} />
                        </span>
                        <span class="section-name">{getSectionDisplayName(section.id)}</span>
                        {#if $isMobile}
                            <div class="reorder-step-btns">
                                <button
                                    type="button"
                                    class="step-btn"
                                    disabled={i === 0}
                                    aria-label="Move up"
                                    on:click={() => moveSection(i, -1)}
                                >
                                    <Icon name="chevron-up" size={14} />
                                </button>
                                <button
                                    type="button"
                                    class="step-btn"
                                    disabled={i === $homeLayout.length - 1}
                                    aria-label="Move down"
                                    on:click={() => moveSection(i, 1)}
                                >
                                    <Icon name="chevron-down" size={14} />
                                </button>
                            </div>
                        {/if}
                        <label class="switch-container">
                            <input
                                type="checkbox"
                                checked={section.visible}
                                on:change={() => toggleSection(section.id)}
                            />
                            <span class="slider"></span>
                        </label>
                    </div>
                {/each}
            </div>
        </div>
    </div>
</div>

<style>
    .customize-overlay {
        position: fixed;
        inset: 0;
        display: flex;
        align-items: center;
        justify-content: center;
        padding: calc(16px + var(--safe-area-top, 0px)) 16px calc(16px + var(--safe-area-bottom, 0px));
        background: rgba(0, 0, 0, 0.55);
        backdrop-filter: blur(6px);
        z-index: var(--z-modal, 4000);
    }

    .customize-menu {
        width: 420px;
        max-width: 100%;
        max-height: min(85dvh, 560px);
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        border-radius: 16px;
        padding: 20px;
        box-shadow: var(--shadow-lg);
        display: flex;
        flex-direction: column;
        gap: 14px;
    }

    .customize-header {
        display: flex;
        justify-content: space-between;
        align-items: center;
        border-bottom: 1px solid var(--border-color);
        padding-bottom: 12px;
    }

    .preset-group {
        display: flex;
        flex-direction: column;
        gap: 8px;
        margin-bottom: 14px;
    }

    .preset-group-label {
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold, 600);
        color: var(--text-subdued);
    }

    .preset-segmented {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 8px;
    }

    .preset-option {
        display: flex;
        flex-direction: column;
        align-items: flex-start;
        gap: 3px;
        padding: 10px 12px;
        min-height: 44px;
        border-radius: var(--radius-md, 8px);
        border: 1px solid var(--border-subtle, var(--border-color));
        background: var(--bg-surface);
        color: var(--text-primary);
        text-align: left;
        cursor: pointer;
        transition: border-color var(--transition-fast), background-color var(--transition-fast);
    }

    .preset-option:hover {
        background: var(--bg-highlight);
    }

    .preset-option.active {
        border-color: var(--accent-primary);
        background: var(--accent-subtle);
    }

    .preset-option:focus-visible {
        outline: 2px solid var(--accent-hover, var(--accent-primary));
        outline-offset: 2px;
    }

    .preset-title {
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold, 600);
        color: var(--text-primary);
    }

    .preset-hint {
        font-size: 0.72rem;
        line-height: 1.3;
        color: var(--text-subdued);
    }

    .customize-header h3 {
        font-size: 1.125rem;
        font-weight: 700;
        color: var(--text-primary);
        margin: 0;
    }

    .customize-header .close-btn {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 36px;
        height: 36px;
        border-radius: 8px;
        background: none;
        border: none;
        color: var(--text-secondary);
        cursor: pointer;
        padding: 0;
    }

    .customize-header .close-btn:hover {
        color: var(--text-primary);
        background: var(--bg-highlight);
    }

    .customize-body {
        display: flex;
        flex-direction: column;
        min-height: 0;
        flex: 1 1 auto;
    }

    .reorder-step-btns {
        display: flex;
        align-items: center;
        gap: 4px;
    }

    .step-btn {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 36px;
        height: 36px;
        border-radius: 8px;
        border: 1px solid var(--border-color);
        background: var(--bg-elevated);
        color: var(--text-secondary);
        cursor: pointer;
    }

    .step-btn:disabled {
        opacity: 0.3;
        cursor: default;
    }

    :global(html.layout-mobile) .customize-menu.mobile-menu-sheet {
        width: 100%;
        padding: 4px 16px calc(16px + var(--safe-area-bottom, 0px));
        max-height: 82dvh;
    }

    :global(html.layout-mobile) .customize-header .close-btn {
        width: 44px;
        height: 44px;
    }

    :global(html.layout-mobile) .sections-list {
        max-height: none;
    }

    :global(html.layout-mobile) .drag-handle {
        display: none;
    }

    :global(html.layout-mobile) .section-item {
        cursor: default;
        padding: 10px 12px;
    }

    .customize-instructions {
        font-size: var(--font-size-sm);
        color: var(--text-secondary);
        margin: 0 0 8px 0;
        line-height: 1.4;
    }

    .sections-list {
        display: flex;
        flex-direction: column;
        gap: 8px;
        max-height: 360px;
        overflow-y: auto;
        padding-right: 4px;
    }

    .section-item {
        display: flex;
        align-items: center;
        gap: 12px;
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: 8px;
        padding: 12px 16px;
        cursor: grab;
        transition: background-color 0.2s ease, border-color 0.2s ease, color 0.2s ease, opacity 0.2s ease, transform 0.2s ease;
    }

    .section-item:active {
        cursor: grabbing;
        background: var(--bg-highlight);
        border-color: var(--border-color);
    }

    .section-item.dragging {
        opacity: 0.4;
        background: var(--bg-highlight);
        border-color: var(--accent-primary);
        transform: scale(0.97);
    }

    .drag-handle {
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-secondary);
        user-select: none;
        touch-action: none;
        cursor: grab;
    }

    .drag-handle:active {
        cursor: grabbing;
    }

    .section-name {
        flex-grow: 1;
        font-weight: 500;
        color: var(--text-primary);
        font-size: var(--font-size-base);
        user-select: none;
    }

    .switch-container {
        position: relative;
        display: inline-block;
        width: 44px;
        height: 24px;
        flex-shrink: 0;
    }

    .switch-container input {
        opacity: 0;
        width: 0;
        height: 0;
    }

    .slider {
        position: absolute;
        cursor: pointer;
        top: 0;
        left: 0;
        right: 0;
        bottom: 0;
        background-color: var(--bg-highlight);
        transition: .3s;
        border-radius: 24px;
        border: 1px solid var(--border-color);
    }

    .slider:before {
        position: absolute;
        content: "";
        height: 18px;
        width: 18px;
        left: 2px;
        bottom: 2px;
        background-color: var(--text-primary);
        transition: .3s;
        border-radius: 50%;
    }

    input:checked + .slider {
        background-color: var(--accent-primary);
    }

    input:checked + .slider:before {
        transform: translateX(20px);
    }
</style>
