<script lang="ts">
    import BaseModal from "$lib/components/ui/BaseModal.svelte";
    import { promptDialogStore, closePromptDialog } from "$lib/stores/dialogs";
    import { tick } from "svelte";

    let inputElement: HTMLInputElement;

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
        if (e.key === "Enter") {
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

<BaseModal
    open={$promptDialogStore.visible}
    maxWidth="400px"
    zIndex="var(--z-dialog, 5000)"
    ariaLabelledBy="prompt-dialog-title"
    showCloseButton={false}
    mobileBottomSheet={false}
    trapFocus={false}
    on:close={handleCancel}
>
    <div class="dialog-body">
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
</BaseModal>

<style>
    .dialog-body {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-md);
        padding: 4px 0;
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

    :global(html.layout-mobile) .prompt-input {
        min-height: 44px;
        font-size: 1rem;
    }

    :global(html.layout-mobile) .dialog-actions button {
        min-height: 44px;
        flex: 1 1 auto;
    }
</style>
