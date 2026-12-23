<script lang="ts">
    import { onMount } from "svelte";
    import { slide } from "svelte/transition";
    import { _ } from "svelte-i18n";
    import {
        audioChain,
        initAudioChainListener,
        refreshAudioChain,
        type ChainStage,
    } from "$lib/stores/audioChain";

    export let compact: boolean = false;
    export let expandAll: boolean = false;

    let expandedStages = new Set<string>();
    let showReasons = false;
    let prevExpandAll = expandAll;

    $: if (expandAll !== prevExpandAll) {
        prevExpandAll = expandAll;
        expandedStages = expandAll
            ? new Set($audioChain.stages.filter((s) => s.details.length > 0).map((s) => s.id))
            : new Set();
    }

    onMount(() => {
        initAudioChainListener();
        refreshAudioChain();
    });

    function toggleStage(id: string) {
        const next = new Set(expandedStages);
        if (next.has(id)) {
            next.delete(id);
        } else {
            next.add(id);
        }
        expandedStages = next;
    }

    function verdictLabel(verdict: string): string {
        if (verdict === "bit_perfect") {
            return $_("audionChain.verdictBitPerfect", { default: "Bit-Perfect" });
        }
        if (verdict === "lossless") {
            return $_("audionChain.verdictLossless", { default: "Lossless" });
        }
        return $_("audionChain.verdictProcessed", { default: "Processed" });
    }

    function isModified(stage: ChainStage): boolean {
        return stage.status === "modified" || stage.status === "active";
    }

    function stageShortTitle(stage: ChainStage): string {
        if (stage.id === "volume") {
            return $_("audionChain.stageVolume", { default: "Volume" });
        }
        return stage.title;
    }

    function formatStageSubtitle(stage: ChainStage): string {
        return stage.subtitle
            .split("•")
            .map((part) => part.trim())
            .filter(Boolean)
            .join(" · ");
    }

    function statusLabel(stage: ChainStage): string {
        if (stage.status === "bypassed") {
            return $_("audionChain.statusBypassed", { default: "Bypassed" });
        }
        if (stage.status === "untouched") {
            return $_("audionChain.statusUntouched", { default: "Pass-through" });
        }
        if (stage.status === "modified" || stage.status === "active") {
            return $_("audionChain.statusActive", { default: "Active" });
        }
        return $_("audionChain.statusUnknown", { default: "Unknown" });
    }
</script>

<div
    class="audion-chain"
    class:compact
    role="region"
    aria-label={$_("audionChain.title", { default: "Audion Chain" })}
>
    {#if !compact}
        <div class="chain-header">
            <div class="chain-title-group">
                <h3 class="chain-title">{$_("audionChain.title", { default: "Audion Chain" })}</h3>
                <p class="chain-subtitle">{$_("audionChain.subtitle", { default: "Live audio signal path" })}</p>
            </div>

            {#if $audioChain.active}
                <button
                    type="button"
                    class="verdict-toggle"
                    class:bit-perfect={$audioChain.verdict === "bit_perfect"}
                    class:lossless={$audioChain.verdict === "lossless"}
                    class:processed={$audioChain.verdict === "processed"}
                    on:click={() => (showReasons = !showReasons)}
                    aria-expanded={showReasons}
                    title={$audioChain.reasons.length > 0 ? $audioChain.reasons.join(" · ") : verdictLabel($audioChain.verdict)}
                >
                    <span class="verdict-dot" aria-hidden="true"></span>
                    <span>{verdictLabel($audioChain.verdict)}</span>
                    {#if $audioChain.reasons.length > 0}
                        <svg class="verdict-chevron" class:open={showReasons} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true">
                            <path d="M4 6l4 4 4-4" stroke-linecap="round" stroke-linejoin="round" />
                        </svg>
                    {/if}
                </button>
            {/if}
        </div>

        {#if showReasons && $audioChain.active && $audioChain.reasons.length > 0}
            <ul class="verdict-reasons" aria-label={$_("audionChain.reasonsLabel", { default: "Signal path notes" })}>
                {#each $audioChain.reasons as reason}
                    <li>{reason}</li>
                {/each}
            </ul>
        {/if}
    {/if}

    {#if !$audioChain.active || $audioChain.stages.length === 0}
        <div class="chain-empty">
            <p>{$_("audionChain.empty", { default: "Play a track to inspect its live signal path." })}</p>
        </div>
    {:else}
        <ol class="chain-stages">
            {#each $audioChain.stages as stage, index (stage.id)}
                {@const isFirst = index === 0}
                {@const isLast = index === $audioChain.stages.length - 1}
                {@const modified = isModified(stage)}
                {@const untouched = stage.status === "untouched"}
                {@const bypassed = stage.status === "bypassed"}
                {@const expanded = expandedStages.has(stage.id)}
                {@const subtitle = formatStageSubtitle(stage)}
                <li
                    class="chain-stage"
                    class:first={isFirst}
                    class:last={isLast}
                    class:modified
                    class:untouched
                    class:bypassed
                    class:expanded
                >
                    {#if stage.details.length > 0}
                        <button
                            type="button"
                            class="stage-row stage-btn"
                            on:click={() => toggleStage(stage.id)}
                            aria-expanded={expanded}
                        >
                            <span class="signal-rail" aria-hidden="true">
                                <span class="signal-node"></span>
                            </span>
                            <span class="stage-label-col">
                                <span class="stage-title">{stageShortTitle(stage)}</span>
                                <span class="stage-status">{statusLabel(stage)}</span>
                            </span>
                            {#if subtitle}
                                <span class="stage-spec">{subtitle}</span>
                            {/if}
                            <svg class="stage-chevron" class:open={expanded} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true">
                                <path d="M6 4l4 4-4 4" stroke-linecap="round" stroke-linejoin="round" />
                            </svg>
                        </button>
                    {:else}
                        <div class="stage-row">
                            <span class="signal-rail" aria-hidden="true">
                                <span class="signal-node"></span>
                            </span>
                            <span class="stage-label-col">
                                <span class="stage-title">{stageShortTitle(stage)}</span>
                                <span class="stage-status">{statusLabel(stage)}</span>
                            </span>
                            {#if subtitle}
                                <span class="stage-spec">{subtitle}</span>
                            {/if}
                        </div>
                    {/if}

                    {#if expanded && stage.details.length > 0}
                        <dl class="stage-details" transition:slide={{ duration: 150 }}>
                            {#each stage.details as item}
                                <div class="stage-detail-row">
                                    <dt>{item.label}</dt>
                                    <dd>{item.value}</dd>
                                </div>
                            {/each}
                        </dl>
                    {/if}
                </li>
            {/each}
        </ol>
    {/if}
</div>

<style>
    .audion-chain {
        display: flex;
        flex-direction: column;
        gap: 12px;
        color: var(--text-primary);
    }

    .chain-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
        flex-wrap: wrap;
    }

    .chain-title-group {
        display: flex;
        flex-direction: column;
        gap: 2px;
    }

    .chain-title {
        margin: 0;
        font-size: var(--font-size-md, 1rem);
        font-weight: var(--font-weight-bold, 700);
        color: var(--text-primary);
        line-height: 1.2;
    }

    .chain-subtitle {
        margin: 0;
        font-size: var(--font-size-xs, 0.75rem);
        color: var(--text-subdued);
    }

    .verdict-toggle {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 5px 10px;
        border-radius: var(--radius-full, 9999px);
        border: none;
        background: var(--bg-surface);
        color: var(--text-secondary);
        font-size: var(--font-size-xs, 0.75rem);
        font-weight: var(--font-weight-semibold, 600);
        cursor: pointer;
        transition: background-color var(--transition-fast);
    }

    .verdict-toggle:hover {
        background: var(--surface-subtle-hover, var(--bg-highlight));
    }

    .verdict-toggle:focus-visible,
    .stage-btn:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: -2px;
    }

    .verdict-toggle.bit-perfect {
        color: var(--accent-success, var(--accent-primary));
    }

    .verdict-toggle.lossless,
    .verdict-toggle.processed {
        color: var(--accent-primary);
    }

    .verdict-dot {
        width: 7px;
        height: 7px;
        border-radius: 50%;
        background: currentColor;
    }

    .verdict-chevron {
        width: 12px;
        height: 12px;
        transition: transform 0.18s ease;
    }

    .verdict-chevron.open {
        transform: rotate(180deg);
    }

    .verdict-reasons {
        margin: 0;
        padding: 10px 14px 10px 28px;
        border-radius: var(--radius-md, 10px);
        background: var(--bg-surface);
        font-size: var(--font-size-xs, 0.75rem);
        color: var(--text-secondary);
        display: flex;
        flex-direction: column;
        gap: 4px;
    }

    .chain-empty {
        padding: 20px 14px;
        text-align: center;
        border-radius: var(--radius-md, 10px);
        background: var(--bg-surface);
        color: var(--text-subdued);
        font-size: var(--font-size-sm, 0.8125rem);
    }

    .chain-empty p {
        margin: 0;
    }

    /* Single flat routing panel — no nested bordered cards */
    .chain-stages {
        list-style: none;
        margin: 0;
        padding: 0;
        background: var(--bg-surface);
        border-radius: var(--radius-md, 10px);
        overflow: hidden;
    }

    .chain-stage {
        position: relative;
        --stage-node-center-y: 24px;
    }

    /* Continuous rail line spans the full <li> height, including expanded details */
    .chain-stage::before {
        content: "";
        position: absolute;
        left: 17.25px;
        top: 0;
        bottom: 0;
        width: 1.5px;
        background: color-mix(in srgb, var(--text-subdued) 28%, transparent);
        pointer-events: none;
    }

    .chain-stage.first::before {
        top: var(--stage-node-center-y);
    }

    .chain-stage.last::before {
        bottom: auto;
        height: var(--stage-node-center-y);
    }

    .chain-stage.first.last::before {
        display: none;
    }

    .chain-stage:not(.last) {
        border-bottom: 1px solid color-mix(in srgb, var(--border-subtle, var(--border-color)) 50%, transparent);
    }

    .stage-row {
        width: 100%;
        display: flex;
        align-items: center;
        gap: 10px;
        padding: 0 12px;
        min-height: 48px;
        text-align: left;
    }

    .stage-btn {
        background: transparent;
        border: none;
        color: inherit;
        font: inherit;
        cursor: pointer;
        transition: background-color var(--transition-fast);
    }

    .stage-btn:hover {
        background: var(--surface-subtle-hover, var(--bg-highlight));
    }

    /* Minimal vertical signal rail: 7px node dot centered on ::before stem */
    .signal-rail {
        position: relative;
        width: 12px;
        align-self: stretch;
        display: flex;
        align-items: center;
        justify-content: center;
        flex-shrink: 0;
    }

    .signal-node {
        position: relative;
        z-index: 1;
        width: 7px;
        height: 7px;
        border-radius: 50%;
        flex-shrink: 0;
        background: var(--text-subdued);
    }

    .chain-stage.untouched .signal-node {
        background: var(--accent-success, var(--accent-primary));
    }

    .chain-stage.modified .signal-node {
        background: var(--accent-primary);
    }

    .chain-stage.bypassed .signal-node {
        background: var(--bg-surface);
        border: 1.5px solid color-mix(in srgb, var(--text-subdued) 65%, transparent);
    }

    .stage-label-col {
        display: flex;
        flex-direction: column;
        gap: 1px;
        min-width: 82px;
        flex-shrink: 0;
        padding: 9px 0;
    }

    .stage-title {
        font-size: 0.8rem;
        font-weight: 600;
        color: var(--text-primary);
        line-height: 1.25;
    }

    .chain-stage.bypassed .stage-title {
        color: var(--text-secondary);
        font-weight: 500;
    }

    .stage-status {
        font-size: 0.68rem;
        color: var(--text-subdued);
        line-height: 1.2;
    }

    .chain-stage.modified .stage-status {
        color: var(--accent-primary);
        font-weight: 600;
    }

    .stage-spec {
        flex: 1;
        min-width: 0;
        font-size: 0.74rem;
        color: var(--text-secondary);
        font-variant-numeric: tabular-nums;
        text-align: right;
        line-height: 1.3;
        padding: 9px 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .chain-stage.bypassed .stage-spec {
        color: var(--text-subdued);
    }

    .stage-chevron {
        width: 13px;
        height: 13px;
        color: var(--text-subdued);
        transition: transform 0.16s ease, color var(--transition-fast);
        flex-shrink: 0;
    }

    .stage-chevron.open {
        transform: rotate(90deg);
        color: var(--accent-primary);
    }

    /* Aligned inline detail drawer — same surface, no nested card */
    .stage-details {
        margin: 0;
        padding: 2px 14px 10px 34px;
        display: flex;
        flex-direction: column;
    }

    .stage-detail-row {
        display: flex;
        justify-content: space-between;
        align-items: baseline;
        gap: 12px;
        font-size: 0.73rem;
        padding: 4px 0;
    }

    .stage-detail-row dt {
        color: var(--text-subdued);
        flex-shrink: 0;
    }

    .stage-detail-row dd {
        margin: 0;
        color: var(--text-primary);
        font-family: inherit;
        font-variant-numeric: tabular-nums;
        text-align: right;
        word-break: break-word;
    }

    :global(html.layout-mobile) .chain-stage {
        --stage-node-center-y: 25px;
    }

    :global(html.layout-mobile) .stage-btn {
        min-height: 50px;
    }
</style>
