<script lang="ts">
  export let id: string | undefined = undefined;
  export let label: string;
  export let description: string | undefined = undefined;
  export let disabled: boolean = false;
  export let disabledReason: string | undefined = false ? undefined : undefined;
  export let danger: boolean = false;
  export let controlLayout: "inline" | "stack" = "inline";
</script>

<div
  class="setting-row"
  class:disabled
  class:danger
  class:stack-mobile={controlLayout === "stack"}
  {id}
>
  <div class="setting-row-info">
    <span class="setting-row-label">
      {label}
    </span>
    {#if description || (disabled && disabledReason)}
      <span class="setting-row-desc">
        {disabled && disabledReason ? disabledReason : description}
      </span>
    {/if}
  </div>
  <div class="setting-row-control">
    <slot />
  </div>
</div>

<style>
  .setting-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 14px 16px;
    border-bottom: 1px solid var(--border-color);
    min-height: 54px;
    background: transparent;
    transition: background-color var(--transition-fast);
  }

  .setting-row:last-child {
    border-bottom: none;
  }

  .setting-row.disabled {
    opacity: 0.5;
    pointer-events: none;
  }

  .setting-row.danger .setting-row-label {
    color: var(--error-color, #ef4444);
  }

  .setting-row-info {
    display: flex;
    flex-direction: column;
    gap: 3px;
    max-width: min(60ch, 100%);
    flex: 1;
    min-width: 0;
  }

  .setting-row-label {
    font-size: 0.9375rem;
    font-weight: 500;
    color: var(--text-primary);
    line-height: 1.3;
    margin: 0;
    user-select: text;
    min-width: 0;
    overflow-wrap: break-word;
  }

  .setting-row-desc {
    font-size: 0.8125rem;
    font-weight: 400;
    color: var(--text-secondary);
    line-height: 1.4;
    margin: 0;
    user-select: text;
    min-width: 0;
    overflow-wrap: break-word;
  }

  .setting-row-control {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    flex-shrink: 0;
    max-width: 100%;
    min-height: 44px;
  }

  /* On mobile, inline rows stay side-by-side (switches/compact badges);
     only stack rows explicitly marked controlLayout="stack" (sliders, selects, segments). */
  :global(html.layout-mobile) .setting-row {
    flex-direction: row;
    align-items: center;
    gap: 12px;
    padding: 14px 16px;
  }

  :global(html.layout-mobile) .setting-row-control {
    width: auto;
    justify-content: flex-end;
    min-height: 44px;
  }

  :global(html.layout-mobile) .setting-row.stack-mobile {
    flex-direction: column;
    align-items: stretch;
    gap: 10px;
  }

  :global(html.layout-mobile) .setting-row.stack-mobile .setting-row-control {
    width: 100%;
    justify-content: flex-start;
    flex-wrap: wrap;
    min-height: auto;
  }
</style>

