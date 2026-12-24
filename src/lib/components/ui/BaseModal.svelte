<script lang="ts">
    import { createEventDispatcher } from 'svelte';
    import { portal } from '$lib/actions/portal';
    import { modalLifecycle } from '$lib/actions/modalLifecycle';
    import { modalBackdropTransition, modalBoxTransition } from '$lib/motion';
    import Icon from '$lib/components/Icon.svelte';

    export let open = false;
    export let title = '';
    export let ariaLabel = '';
    export let ariaLabelledBy = '';
    export let maxWidth = '560px';
    export let zIndex = 'var(--z-modal, 4000)';
    export let canClose = true;
    export let closeOnBackdrop = true;
    export let showCloseButton = true;
    export let handleBack = true;
    export let trapFocus = true;
    export let mobileBottomSheet = true;

    const dispatch = createEventDispatcher<{ close: void }>();

    function requestClose() {
        if (!canClose) return;
        dispatch('close');
    }
</script>

{#if open}
    <div
        class="base-modal-backdrop"
        class:mobile-sheet={mobileBottomSheet}
        style:--base-modal-z={zIndex}
        use:portal
        transition:modalBackdropTransition
        role="presentation"
        on:click|self={() => {
            if (closeOnBackdrop) requestClose();
        }}
    >
        <div
            class="base-modal"
            class:mobile-sheet={mobileBottomSheet}
            style:--base-modal-max-width={maxWidth}
            transition:modalBoxTransition
            role="dialog"
            aria-modal="true"
            aria-label={ariaLabelledBy ? undefined : (ariaLabel || title || 'Dialog')}
            aria-labelledby={ariaLabelledBy || undefined}
            tabindex="-1"
            use:modalLifecycle={{
                onEscape: requestClose,
                canClose,
                handleBack,
                trapFocus,
            }}
        >
            {#if $$slots.header || title || showCloseButton}
                <div class="base-modal-header">
                    {#if $$slots.header}
                        <slot name="header" />
                    {:else}
                        <h2 class="base-modal-title">{title}</h2>
                    {/if}
                    {#if showCloseButton}
                        <button
                            type="button"
                            class="base-modal-close"
                            on:click={requestClose}
                            disabled={!canClose}
                            aria-label="Close"
                        >
                            <Icon name="x" size={18} />
                        </button>
                    {/if}
                </div>
            {/if}

            {#if $$slots.subheader}
                <div class="base-modal-subheader">
                    <slot name="subheader" />
                </div>
            {/if}

            <div class="base-modal-body">
                <slot />
            </div>

            {#if $$slots.footer}
                <div class="base-modal-footer">
                    <slot name="footer" />
                </div>
            {/if}
        </div>
    </div>
{/if}

<style>
    .base-modal-backdrop {
        position: fixed;
        inset: 0;
        background: var(--backdrop-modal, rgba(0, 0, 0, 0.6));
        backdrop-filter: var(--modal-backdrop-blur, blur(6px));
        -webkit-backdrop-filter: var(--modal-backdrop-blur, blur(6px));
        display: flex;
        align-items: center;
        justify-content: center;
        z-index: var(--base-modal-z, var(--z-modal, 4000));
        padding: calc(16px + var(--safe-area-top, 0px)) 16px calc(16px + var(--safe-area-bottom, 0px));
    }

    :global(html.platform-android) .base-modal-backdrop {
        backdrop-filter: none;
        -webkit-backdrop-filter: none;
    }

    .base-modal {
        width: min(var(--base-modal-max-width, 560px), 100%);
        max-height: 90dvh;
        display: flex;
        flex-direction: column;
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-lg, 14px);
        overflow: hidden;
        color: var(--text-primary);
        box-shadow: var(--shadow-lg, 0 20px 50px rgba(0, 0, 0, 0.45));
        box-sizing: border-box;
    }

    .base-modal-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
        padding: 16px 20px;
        border-bottom: 1px solid var(--border-color);
    }

    .base-modal-title {
        margin: 0;
        font-size: 1rem;
        font-weight: 600;
        color: var(--text-primary);
    }

    .base-modal-close {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 32px;
        height: 32px;
        border-radius: 8px;
        border: none;
        background: transparent;
        color: var(--text-secondary);
        cursor: pointer;
        flex-shrink: 0;
        transition: background 0.15s ease, color 0.15s ease;
    }

    .base-modal-close:hover:not(:disabled) {
        background: var(--bg-highlight, rgba(255, 255, 255, 0.08));
        color: var(--text-primary);
    }

    .base-modal-close:disabled {
        opacity: 0.4;
        cursor: not-allowed;
    }

    .base-modal-subheader {
        flex-shrink: 0;
    }

    .base-modal-body {
        flex: 1 1 auto;
        overflow-y: auto;
        overscroll-behavior: contain;
        padding: 16px 20px;
    }

    .base-modal-footer {
        display: flex;
        align-items: center;
        justify-content: flex-end;
        gap: 10px;
        padding: 14px 20px;
        border-top: 1px solid var(--border-color);
    }

    @media (max-width: 640px) {
        .base-modal-backdrop.mobile-sheet {
            align-items: flex-end;
            padding: 0;
        }

        .base-modal.mobile-sheet {
            width: 100%;
            max-height: 92dvh;
            border-bottom-left-radius: 0;
            border-bottom-right-radius: 0;
            padding-bottom: env(safe-area-inset-bottom, 0px);
        }
    }
</style>
