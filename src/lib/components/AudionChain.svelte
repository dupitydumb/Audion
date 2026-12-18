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

    function stageTokens(stage: ChainStage): string[] {
        return stage.subtitle
            .split("•")
            .map((p) => p.trim())
            .filter(Boolean);
    }

    function isMetricToken(token: string): boolean {
        return /\d|→|kHz|Hz|kbps|bit|dB|%/i.test(token);
    }

    function statusChipLabel(stage: ChainStage): string {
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
                <svg class="chain-header-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d="M3 12h3l2-6 4 12 3-8 2 2h4" />
                </svg>
                <div>
                    <h3 class="chain-title">{$_("audionChain.title", { default: "Audion Chain" })}</h3>
                    <p class="chain-subtitle">{$_("audionChain.subtitle", { default: "Live audio signal path" })}</p>
                </div>
            </div>

            {#if $audioChain.active}
                <button
                    type="button"
                    class="verdict-badge"
                    class:bit-perfect={$audioChain.verdict === "bit_perfect"}
                    class:lossless={$audioChain.verdict === "lossless"}
                    class:processed={$audioChain.verdict === "processed"}
                    on:click={() => (showReasons = !showReasons)}
                    aria-expanded={showReasons}
                    title={$audioChain.reasons.length > 0 ? $audioChain.reasons.join(" • ") : verdictLabel($audioChain.verdict)}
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
                {@const isLast = index === $audioChain.stages.length - 1}
                {@const modified = isModified(stage)}
                {@const untouched = stage.status === "untouched"}
                {@const bypassed = stage.status === "bypassed"}
                {@const expanded = expandedStages.has(stage.id)}
                {@const tokens = stageTokens(stage)}
                <li
                    class="chain-stage"
                    class:modified
                    class:untouched
                    class:bypassed
                >
                    <div class="stage-rail">
                        <div
                            class="stage-icon-wrap"
                            class:modified
                            class:untouched
                            class:bypassed
                            aria-hidden="true"
                        >
                            {#if stage.id === "source"}
                                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
                                    <circle cx="12" cy="12" r="8.5" />
                                    <circle cx="12" cy="12" r="2.5" />
                                </svg>
                            {:else if stage.id === "decoder"}
                                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
                                    <rect x="4" y="6" width="16" height="12" rx="2.5" />
                                    <path d="M8 12h2l1.5-3 2 6 1.5-3h1" />
                                </svg>
                            {:else if stage.id === "processing"}
                                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
                                    <path d="M5 7h14M5 12h14M5 17h14" />
                                    <circle cx="9" cy="7" r="1.8" fill="currentColor" />
                                    <circle cx="15" cy="12" r="1.8" fill="currentColor" />
                                    <circle cx="11" cy="17" r="1.8" fill="currentColor" />
                                </svg>
                            {:else if stage.id === "volume"}
                                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
                                    <path d="M5 10v4h4l5 4V6l-5 4H5z" />
                                    <path d="M17.5 9.5a4 4 0 0 1 0 5" />
                                </svg>
                            {:else}
                                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
                                    <rect x="4" y="8" width="16" height="8" rx="2" />
                                    <circle cx="9" cy="12" r="1.3" fill="currentColor" />
                                    <path d="M14 12h3" />
                                </svg>
                            {/if}
                        </div>
                        {#if !isLast}
                            <div
                                class="stage-connector"
                                class:untouched
                                class:modified
                                class:bypassed
                                aria-hidden="true"
                            >
                                <span class="connector-line"></span>
                                <svg class="connector-arrow" viewBox="0 0 10 7" fill="none">
                                    <path d="M1.5 1.5L5 5.5L8.5 1.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
                                </svg>
                            </div>
                        {/if}
                    </div>

                    <div class="stage-node">
                        {#if stage.details.length > 0}
                            <button
                                type="button"
                                class="node-row node-btn"
                                on:click={() => toggleStage(stage.id)}
                                aria-expanded={expanded}
                            >
                                <div class="node-main">
                                    <div class="node-header-line">
                                        <span class="node-title">{stageShortTitle(stage)}</span>
                                        <span class="node-status">{statusChipLabel(stage)}</span>
                                    </div>
                                    {#if tokens.length > 0}
                                        <div class="node-tokens">
                                            {#each tokens as token}
                                                <span class="node-token" class:metric={isMetricToken(token)}>{token}</span>
                                            {/each}
                                        </div>
                                    {/if}
                                </div>
                                <svg class="node-chevron" class:open={expanded} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true">
                                    <path d="M6 4l4 4-4 4" stroke-linecap="round" stroke-linejoin="round" />
                                </svg>
                            </button>
                        {:else}
                            <div class="node-row">
                                <div class="node-main">
                                    <div class="node-header-line">
                                        <span class="node-title">{stageShortTitle(stage)}</span>
                                        <span class="node-status">{statusChipLabel(stage)}</span>
                                    </div>
                                    {#if tokens.length > 0}
                                        <div class="node-tokens">
                                            {#each tokens as token}
                                                <span class="node-token" class:metric={isMetricToken(token)}>{token}</span>
                                            {/each}
                                        </div>
                                    {/if}
                                </div>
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
                    </div>
                </li>
            {/each}
        </ol>
    {/if}
</div>

<style>
    .audion-chain {
        display: flex;
        flex-direction: column;
        gap: 14px;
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
        align-items: center;
        gap: 10px;
    }

    .chain-header-icon {
        width: 20px;
        height: 20px;
        color: var(--accent-primary);
        flex-shrink: 0;
    }

    .chain-title {
        margin: 0;
        font-size: var(--font-size-md, 1rem);
        font-weight: var(--font-weight-bold, 700);
        color: var(--text-primary);
        line-height: 1.2;
    }

    .chain-subtitle {
        margin: 2px 0 0;
        font-size: var(--font-size-xs, 0.75rem);
        color: var(--text-subdued);
    }

    .verdict-badge {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 5px 10px;
        border-radius: var(--radius-full, 9999px);
        border: 1px solid var(--border-subtle, var(--border-color));
        background: var(--surface-subtle, var(--bg-surface));
        color: var(--text-secondary);
        font-size: var(--font-size-xs, 0.75rem);
        font-weight: var(--font-weight-semibold, 600);
        cursor: pointer;
        transition: background-color var(--transition-fast), border-color var(--transition-fast);
    }

    .verdict-badge:focus-visible,
    .node-btn:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
        border-radius: var(--radius-sm, 4px);
    }

    .verdict-badge:hover {
        background: var(--surface-subtle-hover, var(--bg-highlight));
    }

    .verdict-badge.bit-perfect,
    .verdict-badge.lossless {
        color: var(--accent-primary);
        border-color: color-mix(in srgb, var(--accent-primary) 40%, transparent);
        background: var(--accent-subtle, color-mix(in srgb, var(--accent-primary) 14%, transparent));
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
        padding: 10px 12px 10px 26px;
        border-radius: var(--radius-md, 8px);
        background: var(--surface-subtle, var(--bg-surface));
        border: 1px solid var(--border-subtle, var(--border-color));
        font-size: var(--font-size-xs, 0.75rem);
        color: var(--text-secondary);
        display: flex;
        flex-direction: column;
        gap: 4px;
    }

    .chain-empty {
        padding: 28px 16px;
        text-align: center;
        border-radius: var(--radius-md, 8px);
        background: var(--surface-subtle, var(--bg-surface));
        border: 1px solid var(--border-subtle, var(--border-color));
        color: var(--text-subdued);
        font-size: var(--font-size-sm, 0.8125rem);
    }

    .chain-empty p {
        margin: 0;
    }

    .chain-stages {
        list-style: none;
        margin: 0;
        padding: 0;
        display: flex;
        flex-direction: column;
    }

    .chain-stage {
        display: flex;
        align-items: stretch;
        gap: 10px;
    }

    .stage-rail {
        display: flex;
        flex-direction: column;
        align-items: center;
        width: 26px;
        flex-shrink: 0;
        padding-top: 5px;
    }

    .stage-icon-wrap {
        width: 26px;
        height: 26px;
        border-radius: 50%;
        display: flex;
        align-items: center;
        justify-content: center;
        background: var(--bg-surface);
        border: 1.5px solid var(--border-subtle, var(--border-color));
        color: var(--text-secondary);
        flex-shrink: 0;
        transition: border-color var(--transition-fast), color var(--transition-fast), background-color var(--transition-fast);
    }

    .stage-icon-wrap.untouched {
        color: var(--accent-success, #34d399);
        border-color: color-mix(in srgb, var(--accent-success, #34d399) 45%, transparent);
        background: color-mix(in srgb, var(--accent-success, #34d399) 12%, transparent);
    }

    .stage-icon-wrap.modified {
        color: var(--accent-primary);
        border-color: color-mix(in srgb, var(--accent-primary) 50%, transparent);
        background: var(--accent-subtle, color-mix(in srgb, var(--accent-primary) 14%, transparent));
    }

    .stage-icon-wrap.bypassed {
        color: var(--text-subdued);
        border-style: dashed;
        opacity: 0.72;
    }

    .stage-icon-wrap svg {
        width: 13px;
        height: 13px;
    }

    .stage-connector {
        flex: 1;
        display: flex;
        flex-direction: column;
        align-items: center;
        min-height: 14px;
        padding: 2px 0;
        color: var(--text-subdued);
    }

    .stage-connector.untouched {
        color: var(--accent-success, #34d399);
    }

    .stage-connector.modified {
        color: var(--accent-primary);
    }

    .connector-line {
        flex: 1;
        width: 2px;
        background: var(--border-subtle, var(--border-color));
        min-height: 6px;
        border-radius: 1px;
    }

    .stage-connector.untouched .connector-line {
        background: color-mix(in srgb, var(--accent-success, #34d399) 45%, transparent);
    }

    .stage-connector.modified .connector-line {
        background: color-mix(in srgb, var(--accent-primary) 45%, transparent);
    }

    .stage-connector.bypassed .connector-line {
        background: transparent;
        border-left: 1.5px dashed var(--border-subtle, var(--border-color));
    }

    .connector-arrow {
        width: 9px;
        height: 7px;
        flex-shrink: 0;
        margin-top: -1px;
    }

    .stage-node {
        flex: 1;
        min-width: 0;
        margin-bottom: 6px;
        border-radius: 9px;
        border: 1px solid var(--border-subtle, var(--border-color));
        background: var(--bg-surface);
        overflow: hidden;
        transition: border-color var(--transition-fast), background-color var(--transition-fast);
    }

    .chain-stage.untouched .stage-node {
        border-color: color-mix(in srgb, var(--accent-success, #34d399) 24%, var(--border-subtle, var(--border-color)));
    }

    .chain-stage.modified .stage-node {
        border-color: color-mix(in srgb, var(--accent-primary) 28%, var(--border-subtle, var(--border-color)));
    }

    .chain-stage:last-child .stage-node {
        margin-bottom: 0;
    }

    .chain-stage.bypassed .stage-node {
        opacity: 0.72;
        background: var(--bg-base);
        border-style: dashed;
    }

    .node-row {
        width: 100%;
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 8px;
        padding: 8px 10px;
        text-align: left;
    }

    .chain-stage.bypassed .node-row {
        padding: 6px 10px;
    }

    .node-btn {
        background: none;
        border: none;
        color: inherit;
        font: inherit;
        cursor: pointer;
        transition: background-color var(--transition-fast);
    }

    .node-btn:hover {
        background: var(--surface-subtle-hover, var(--bg-highlight));
    }

    .node-main {
        display: flex;
        flex-direction: column;
        min-width: 0;
        flex: 1;
        gap: 5px;
    }

    .node-header-line {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 8px;
        min-width: 0;
    }

    .node-title {
        font-size: 0.77rem;
        font-weight: 650;
        color: var(--text-primary);
        line-height: 1.25;
    }

    .chain-stage.modified .node-title {
        color: var(--accent-primary);
    }

    .node-tokens {
        display: flex;
        flex-wrap: wrap;
        gap: 4px;
        min-width: 0;
    }

    .node-token {
        display: inline-flex;
        align-items: center;
        font-size: 0.68rem;
        line-height: 1.25;
        color: var(--text-secondary);
        background: var(--bg-base);
        border: 1px solid var(--border-subtle, var(--border-color));
        border-radius: 5px;
        padding: 2px 6px;
        max-width: 100%;
        word-break: break-word;
    }

    .node-token.metric {
        font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
        font-variant-numeric: tabular-nums;
        color: var(--text-primary);
    }

    .chain-stage.bypassed .node-token {
        background: transparent;
        border-color: transparent;
        padding: 0;
        color: var(--text-subdued);
    }

    .node-status {
        font-size: 0.63rem;
        font-weight: 600;
        padding: 2px 7px;
        border-radius: 999px;
        background: var(--surface-subtle, var(--bg-base));
        color: var(--text-secondary);
        border: 1px solid var(--border-subtle, var(--border-color));
        white-space: nowrap;
        flex-shrink: 0;
    }

    .chain-stage.untouched .node-status {
        color: var(--accent-success, #34d399);
        border-color: color-mix(in srgb, var(--accent-success, #34d399) 35%, transparent);
        background: color-mix(in srgb, var(--accent-success, #34d399) 10%, transparent);
    }

    .chain-stage.modified .node-status {
        color: var(--accent-primary);
        border-color: color-mix(in srgb, var(--accent-primary) 35%, transparent);
        background: color-mix(in srgb, var(--accent-primary) 10%, transparent);
    }

    .node-chevron {
        width: 13px;
        height: 13px;
        color: var(--text-subdued);
        transition: transform 0.16s ease;
        flex-shrink: 0;
    }

    .node-chevron.open {
        transform: rotate(90deg);
    }

    .stage-details {
        margin: 0;
        padding: 6px 10px;
        border-top: 1px solid var(--border-subtle, var(--border-color));
        background: var(--bg-base);
        display: flex;
        flex-direction: column;
    }

    .stage-detail-row {
        display: flex;
        justify-content: space-between;
        align-items: baseline;
        gap: 12px;
        font-size: 0.7rem;
        padding: 4px 0;
        border-bottom: 1px solid color-mix(in srgb, var(--border-subtle, var(--border-color)) 55%, transparent);
    }

    .stage-detail-row:last-child {
        border-bottom: none;
    }

    .stage-detail-row dt {
        color: var(--text-subdued);
        flex-shrink: 0;
    }

    .stage-detail-row dd {
        margin: 0;
        color: var(--text-primary);
        font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
        font-variant-numeric: tabular-nums;
        text-align: right;
        word-break: break-word;
    }

    :global(html.layout-mobile) .node-btn {
        min-height: 44px;
    }
</style>
