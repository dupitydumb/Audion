<script lang="ts">
    import { modalLifecycle } from "$lib/actions/modalLifecycle";
    import {
        confirmDialogStore,
        closeConfirmDialog,
    } from "$lib/stores/dialogs";
    import { modalBackdropTransition, modalBoxTransition } from "$lib/motion";
    import { onDestroy, tick } from "svelte";
    import { registerBackHandler } from "$lib/stores/mobile";

    let dialogElement: HTMLDivElement;
    let cancelButton: HTMLButtonElement;
    let unregisterBackHandler: (() => void) | null = null;

    $: if ($confirmDialogStore.visible) {
        if ($confirmDialogStore.danger) {
            tick().then(() => cancelButton?.focus());
        }
        if (!unregisterBackHandler) {
            unregisterBackHandler = registerBackHandler(() => {
                closeConfirmDialog(false);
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

    function handleKeydown(e: KeyboardEvent) {
        if (!$confirmDialogStore.visible) return;

        if (e.key === "Escape") {
            closeConfirmDialog(false);
        } else if (e.key === "Enter" && !$confirmDialogStore.danger) {
            closeConfirmDialog(true);
        }
    }
</script>

<svelte:window on:keydown={handleKeydown} />

{#if $confirmDialogStore.visible}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
        class="dialog-overlay"
        transition:modalBackdropTransition
        on:click={() => closeConfirmDialog(false)}
    >
        <div
            class="dialog-box"
            transition:modalBoxTransition
            on:click|stopPropagation
            bind:this={dialogElement}
            role="dialog" use:modalLifecycle={{ trapFocus: false, restoreFocus: true }}
            aria-modal="true"
            aria-labelledby="confirm-dialog-title"
            tabindex="-1"
        >
            <h3 id="confirm-dialog-title" class="dialog-title">{$confirmDialogStore.title}</h3>
            <p class="dialog-message">{$confirmDialogStore.message}</p>

            <div class="dialog-actions">
                <button
                    class="btn-secondary"
                    bind:this={cancelButton}
                    on:click={() => closeConfirmDialog(false)}
                >
                    {$confirmDialogStore.cancelLabel}
                </button>
                {#if $confirmDialogStore.secondaryLabel}
                    <button
                        class="btn-secondary"
                        on:click={() => closeConfirmDialog('library-only')}
                    >
                        {$confirmDialogStore.secondaryLabel}
                    </button>
                {/if}
                <button
                    class="btn-primary"
                    class:danger={$confirmDialogStore.danger}
                    on:click={() => closeConfirmDialog(true)}
                >
                    {$confirmDialogStore.confirmLabel}
                </button>
            </div>
        </div>
    </div>
{/if}

<style>
    .dialog-overlay {
        position: fixed;
        inset: 0;
        padding: calc(16px + var(--safe-area-top, 0px)) 16px calc(16px + var(--safe-area-bottom, 0px));
        background-color: var(--backdrop-modal);
        display: flex;
        align-items: center;
        justify-content: center;
        z-index: var(--z-dialog, 5000);
        backdrop-filter: var(--modal-backdrop-blur, blur(6px));
    }

    :global(html.platform-android) .dialog-overlay {
        backdrop-filter: none;
        -webkit-backdrop-filter: none;
    }

    .dialog-box {
        background-color: var(--bg-elevated);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-lg);
        padding: var(--spacing-lg);
        width: 100%;
        max-width: 400px;
        max-height: 90dvh;
        overflow-y: auto;
        overscroll-behavior: contain;
        box-sizing: border-box;
        box-shadow: var(--shadow-lg);
        display: flex;
        flex-direction: column;
        gap: var(--spacing-md);
    }

    .dialog-title {
        font-size: 1.125rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
        margin: 0;
    }

    .dialog-message {
        font-size: 0.9375rem;
        color: var(--text-secondary);
        margin: 0;
        line-height: var(--line-height-normal);
        white-space: pre-line;
        word-break: break-word;
    }

    .dialog-actions {
        display: flex;
        justify-content: flex-end;
        flex-wrap: wrap;
        gap: var(--spacing-sm);
        margin-top: var(--spacing-sm);
    }

    :global(html.layout-mobile) .dialog-box {
        padding: 20px;
        border-radius: var(--radius-lg);
    }

    :global(html.layout-mobile) .dialog-actions button {
        min-height: 44px;
        flex: 1 1 auto;
    }

    .btn-primary.danger {
        background-color: var(--error-color);
        color: white;
    }

    .btn-primary.danger:hover {
        background-color: #d64250; /* Slightly darker shade */
    }
</style>
