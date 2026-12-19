<script lang="ts">
    import { seenHints, dismissHint } from "$lib/stores/onboarding";
    import { fade, fly } from "svelte/transition";
    import { _ } from "svelte-i18n";
    import Icon from "$lib/components/Icon.svelte";

    export let id: string;
    export let text: string;
    export let icon: string = "info";
    export let show: boolean = true;
    export let placement: "floating-top" | "inline" = "floating-top";

    $: visible = show && !$seenHints.includes(id);

    function handleDismiss(e: Event) {
        e.stopPropagation();
        dismissHint(id);
    }
</script>

{#if visible}
    <div
        class="feature-hint"
        class:floating-top={placement === "floating-top"}
        class:inline={placement === "inline"}
        role="status"
        aria-live="polite"
        in:fly={{ y: 6, duration: 180 }}
        out:fade={{ duration: 140 }}
    >
        <span class="hint-icon" aria-hidden="true">
            <Icon name={icon} size={14} />
        </span>
        <span class="hint-text">{text}</span>
        <button
            type="button"
            class="hint-dismiss"
            on:click={handleDismiss}
            aria-label={$_("common.close", { default: "Dismiss tip" })}
            title={$_("common.close", { default: "Dismiss tip" })}
        >
            <Icon name="x" size={12} />
        </button>
    </div>
{/if}

<style>
    .feature-hint {
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 6px 8px 6px 10px;
        border-radius: var(--radius-full, 9999px);
        background: color-mix(in srgb, var(--bg-elevated) 95%, transparent);
        backdrop-filter: blur(12px);
        -webkit-backdrop-filter: blur(12px);
        border: 1px solid color-mix(in srgb, var(--accent-primary) 30%, var(--border-subtle));
        box-shadow: var(--shadow-md, 0 6px 18px rgba(0, 0, 0, 0.25));
        color: var(--text-primary);
        font-size: 0.75rem;
        line-height: 1.3;
        pointer-events: auto;
        max-width: min(92vw, 360px);
    }

    .feature-hint.floating-top {
        position: absolute;
        left: 50%;
        bottom: calc(100% + 8px);
        transform: translateX(-50%);
        z-index: 30;
        white-space: nowrap;
    }

    .feature-hint.inline {
        position: relative;
        max-width: none;
    }

    .hint-icon {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        color: var(--accent-primary);
        flex-shrink: 0;
    }

    .hint-text {
        min-width: 0;
        flex: 1 1 auto;
    }

    .hint-dismiss {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 22px;
        height: 22px;
        padding: 0;
        border: none;
        border-radius: var(--radius-full, 9999px);
        background: transparent;
        color: var(--text-subdued);
        cursor: pointer;
        flex-shrink: 0;
    }

    .hint-dismiss:hover {
        background: var(--bg-highlight);
        color: var(--text-primary);
    }

    .hint-dismiss:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
    }

    :global(html.layout-mobile) .hint-dismiss {
        min-width: 32px;
        min-height: 32px;
    }

    @media (max-width: 380px) {
        .feature-hint.floating-top {
            white-space: normal;
            text-align: center;
            border-radius: var(--radius-lg, 12px);
            width: max-content;
            max-width: calc(100vw - 24px);
        }
    }
</style>
