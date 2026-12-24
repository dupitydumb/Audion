<script lang="ts">
    import BaseModal from "$lib/components/ui/BaseModal.svelte";
    import {
        confirmDialogStore,
        closeConfirmDialog,
    } from "$lib/stores/dialogs";
    import { tick } from "svelte";

    let cancelButton: HTMLButtonElement;

    $: if ($confirmDialogStore.visible && $confirmDialogStore.danger) {
        tick().then(() => cancelButton?.focus());
    }

    function handleKeydown(e: KeyboardEvent) {
        if (!$confirmDialogStore.visible) return;
        if (e.key === "Enter" && !$confirmDialogStore.danger) {
            closeConfirmDialog(true);
        }
    }
</script>

<svelte:window on:keydown={handleKeydown} />

<BaseModal
    open={$confirmDialogStore.visible}
    maxWidth="400px"
    zIndex="var(--z-dialog, 5000)"
    ariaLabelledBy="confirm-dialog-title"
    showCloseButton={false}
    mobileBottomSheet={false}
    trapFocus={false}
    on:close={() => closeConfirmDialog(false)}
>
    <div class="dialog-body">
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

    :global(html.layout-mobile) .dialog-actions button {
        min-height: 44px;
        flex: 1 1 auto;
    }

    .btn-primary.danger {
        background-color: var(--error-color);
        color: white;
    }

    .btn-primary.danger:hover {
        background-color: #d64250;
    }
</style>
