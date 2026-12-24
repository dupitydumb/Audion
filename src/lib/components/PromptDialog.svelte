<script lang="ts">
    import { modalLifecycle } from "$lib/actions/modalLifecycle";
    import { promptDialogStore, closePromptDialog } from "$lib/stores/dialogs";
    import { modalBackdropTransition, modalBoxTransition } from "$lib/motion";
    import { onDestroy, tick } from "svelte";
    import { registerBackHandler } from "$lib/stores/mobile";

    let inputElement: HTMLInputElement;
    let unregisterBackHandler: (() => void) | null = null;

    $: if ($promptDialogStore.visible) {
        if (!unregisterBackHandler) {
            unregisterBackHandler = registerBackHandler(() => {
                closePromptDialog(null);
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

    $: if ($promptDialogStore.visible) {
        focusInput();
    }

    async function focusInput() {
        await tick();
        if (inputElement) {
            inputElement.focus();
            inputElement.select();
        }
    }

    function handleKeydown(e: KeyboardEvent) {
        if (!$promptDialogStore.visible) return;

        if (e.key === "Escape") {
            closePromptDialog(null);
        } else if (e.key === "Enter") {
            closePromptDialog($promptDialogStore.value);
        }
    }

    function handleConfirm() {
        closePromptDialog($promptDialogStore.value);
    }

    function handleCancel() {
        closePromptDialog(null);
    }
</script>

<svelte:window on:keydown={handleKeydown} />

{#if $promptDialogStore.visible}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
        class="dialog-overlay"
        transition:modalBackdropTransition
        on:click={handleCancel}
    >
        <div
            class="dialog-box"
            transition:modalBoxTransition
            on:click|stopPropagation
            role="dialog" use:modalLifecycle={{ trapFocus: false, restoreFocus: true }}
            aria-modal="true"
            aria-labelledby="prompt-dialog-title"
            tabindex="-1"
        >
            <h3 id="prompt-dialog-title" class="dialog-title">{$promptDialogStore.title}</h3>
            <p class="dialog-message">{$promptDialogStore.message}</p>

            <div class="input-container">
                <input
                    type="text"
                    class="prompt-input"
                    bind:value={$promptDialogStore.value}
                    bind:this={inputElement}
                    placeholder={$promptDialogStore.placeholder}
                />
            </div>

            <div class="dialog-actions">
                <button class="btn-secondary" on:click={handleCancel}>
                    {$promptDialogStore.cancelLabel}
                </button>
                <button class="btn-primary" on:click={handleConfirm}>
                    {$promptDialogStore.confirmLabel}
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
    }

    .input-container {
        width: 100%;
    }

    .prompt-input {
        width: 100%;
        background-color: var(--bg-surface, var(--bg-base));
        border: 1px solid var(--border-color);
        border-radius: var(--radius-sm);
        padding: var(--spacing-sm) var(--spacing-md);
        color: var(--text-primary);
        font-size: 0.9375rem;
        outline: none;
        transition: border-color 0.2s;
        box-sizing: border-box;
    }

    .prompt-input:focus {
        border-color: var(--accent-primary);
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

    :global(html.layout-mobile) .prompt-input {
        min-height: 44px;
        font-size: 1rem;
    }

    :global(html.layout-mobile) .dialog-actions button {
        min-height: 44px;
        flex: 1 1 auto;
    }
</style>
