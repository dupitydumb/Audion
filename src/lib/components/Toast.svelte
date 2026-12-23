<script lang="ts">
    import { toastInTransition, toastOutTransition } from "$lib/motion";
    import type { Toast } from "$lib/stores/toast";
    import { toasts } from "$lib/stores/toast";
    import Icon from "$lib/components/Icon.svelte";

    export let toast: Toast;

    function close() {
        toasts.remove(toast.id);
    }
</script>

<div
    class="toast {toast.type}"
    in:toastInTransition
    out:toastOutTransition
    role="alert"
>
    <div class="icon-badge">
        {#if toast.type === "error"}
            <Icon name="alert-circle" size={16} />
        {:else if toast.type === "success"}
            <Icon name="check" size={16} />
        {:else if toast.type === "warning"}
            <Icon name="alert-triangle" size={16} />
        {:else}
            <Icon name="info" size={16} />
        {/if}
    </div>
    <span class="message">{toast.message}</span>
    {#if toast.count && toast.count > 1}
        <span class="count-badge" aria-label="{toast.count} occurrences">×{toast.count}</span>
    {/if}
    <button class="close-btn" on:click={close} aria-label="Dismiss">
        <Icon name="x" size={16} />
    </button>
</div>

<style>
    .toast {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        min-width: 280px;
        max-width: 420px;
        background-color: var(--bg-surface);
        color: var(--text-primary);
        padding: 10px 12px;
        border-radius: var(--radius-full);
        box-shadow: var(--shadow-lg);
        pointer-events: auto;
        border: 1px solid var(--border-color);
    }

    /* ── Type-specific tinted backgrounds ── */
    .toast.success {
        background-color: var(--accent-primary);
        border-color: var(--accent-primary);
        color: var(--text-on-accent, #000000);
    }

    .toast.error {
        background-color: var(--accent-error, var(--error-color));
        border-color: var(--accent-error, var(--error-color));
        color: #ffffff;
    }

    .toast.warning {
        background-color: var(--accent-warning, #ffae42);
        border-color: var(--accent-warning, #ffae42);
        color: #1a1a1a;
    }

    .toast.info {
        background-color: var(--bg-surface);
        border-color: var(--border-color);
    }

    /* ── Icon badge ── */
    .icon-badge {
        display: flex;
        align-items: center;
        justify-content: center;
        width: 28px;
        height: 28px;
        border-radius: var(--radius-full);
        flex-shrink: 0;
        background-color: color-mix(in srgb, currentColor 14%, transparent);
        color: inherit;
    }

    .toast.info .icon-badge {
        background-color: var(--accent-subtle);
        color: var(--accent-primary);
    }

    /* ── Message ── */
    .message {
        flex: 1;
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-medium);
        line-height: 1.3;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
        color: inherit;
    }

    .count-badge {
        flex-shrink: 0;
        font-size: 0.72rem;
        font-weight: var(--font-weight-bold, 700);
        line-height: 1;
        padding: 3px 7px;
        border-radius: var(--radius-full);
        background-color: color-mix(in srgb, currentColor 18%, transparent);
        color: inherit;
        font-variant-numeric: tabular-nums;
    }

    /* ── Close button ── */
    .close-btn {
        display: flex;
        align-items: center;
        justify-content: center;
        width: 28px;
        height: 28px;
        min-width: 28px;
        min-height: 28px;
        border-radius: var(--radius-full);
        flex-shrink: 0;
        color: inherit;
        opacity: 0.72;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
        background: transparent;
        border: none;
        cursor: pointer;
        padding: 0;
    }

    .close-btn:hover {
        opacity: 1;
        background-color: color-mix(in srgb, currentColor 14%, transparent);
    }

    .toast.info .close-btn:hover {
        background-color: var(--bg-highlight);
    }

    /* ── Mobile ── */
    :global(html.layout-mobile) .toast {
        min-width: 0;
        max-width: calc(100vw - 32px - var(--safe-area-left, 0px) - var(--safe-area-right, 0px));
        width: auto;
        padding: 10px 14px;
        border-radius: var(--radius-lg);
    }

    :global(html.layout-mobile) .message {
        display: -webkit-box;
        -webkit-box-orient: vertical;
        -webkit-line-clamp: 3;
        line-clamp: 3;
        white-space: normal;
        overflow: hidden;
        text-overflow: ellipsis;
        overflow-wrap: anywhere;
        max-height: calc(1.3em * 3);
    }

    :global(html.layout-mobile) .close-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        margin: -6px -6px -6px 0;
    }
</style>
