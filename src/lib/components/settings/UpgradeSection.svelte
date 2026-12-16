<script lang="ts">
  import { _ } from "svelte-i18n";
  import { authState, isSupporter, isOnTrial, trialDaysLeft } from "$lib/stores/sync";
  import { slide } from "svelte/transition";
  import { createEventDispatcher } from "svelte";
  import Icon from "$lib/components/Icon.svelte";

  export let open: boolean = false;
  const dispatch = createEventDispatcher();

  function formatSupporterUntil(ts: number | null): string {
    if (ts === null) return $_('settings.activeSubscription');
    const d = new Date(ts);
    return d.toLocaleDateString(undefined, {
      year: "numeric",
      month: "long",
      day: "numeric",
    });
  }
</script>

<section class="settings-section" aria-labelledby="upgrade-heading">
  <button class="accordion-trigger" on:click={() => dispatch('toggle')} aria-expanded={open}>
    <Icon name="zap" size="lg" className="accordion-icon" />
    <div class="accordion-header-info">
      <span class="accordion-title">{$_('settings.upgrade')}</span>
      <span class="accordion-subtitle">{$_('settings.upgradeSubtitle')}</span>
    </div>
    <Icon name="chevron-down" size={16} className="accordion-chevron {open ? 'rotated' : ''}" />
  </button>
  {#if open}
    <div class="section-body" transition:slide|local>
      <div class="settings-card upgrade-card">
    {#if !$isSupporter}
      <div class="card-header-row">
        <div class="card-title-group">
          <h3 class="setting-title">{$_('settings.unlimitedSync')}</h3>
          <span class="setting-description">{$_('settings.unlimitedSyncDesc')}</span>
        </div>
      </div>
      <a href="https://ko-fi.com/N4N5UMNR1" target="_blank" rel="noreferrer" class="btn-primary-compact" style="margin-top: var(--spacing-sm); text-align: center;">{$_('settings.supportOnKofi')}</a>
    {:else if $isOnTrial}
      <div class="card-header-row">
        <div class="card-title-group">
          <h3 class="setting-title">{$_('settings.trialActive', { default: '7-Day Free Trial' })}</h3>
          <span class="setting-description">{$_('settings.trialActiveDesc', { default: 'Full access to cloud sync and supporter features is active.' })}</span>
        </div>
        <span class="upgrade-meta-tag">{$trialDaysLeft} {$_('settings.daysLeft', { default: 'days left' })}</span>
      </div>
      <p class="notice-text-sm" style="margin-top: var(--spacing-sm)">
        {#if $authState.supporter_until}
          {$_('settings.validUntil')} {formatSupporterUntil($authState.supporter_until)}
        {/if}
      </p>
      <a href="https://ko-fi.com/N4N5UMNR1" target="_blank" rel="noreferrer" class="btn-primary-compact" style="margin-top: var(--spacing-sm); text-align: center;">{$_('settings.supportToKeepAccess', { default: 'Keep Access — Support on Ko-fi' })}</a>
    {:else}
      <div class="card-header-row">
        <div class="card-title-group">
          <h3 class="setting-title">{$_('settings.supporterStatus')}</h3>
          <span class="setting-description">{$_('settings.proBenefitsActive')}</span>
        </div>
        <span class="upgrade-meta-tag is-pro">{$_('settings.pro')}</span>
      </div>
      <p class="notice-text-sm" style="margin-top: var(--spacing-sm)">
        {#if $authState.supporter_until}
          {$_('settings.validUntil')} {formatSupporterUntil($authState.supporter_until)}
        {:else}
          {$_('settings.activePerpetual')}
        {/if}
      </p>
    {/if}
    </div>
  </div>
  {/if}
</section>

<style>
  .upgrade-meta-tag {
    display: inline-flex;
    align-items: center;
    padding: 2px 8px;
    border-radius: var(--radius-sm, 4px);
    font-size: 0.6875rem;
    font-weight: 700;
    letter-spacing: 0.05em;
    background: var(--surface-subtle);
    color: var(--text-secondary);
    border: 1px solid var(--border-subtle);
    font-variant-numeric: tabular-nums;
    flex-shrink: 0;
  }

  .upgrade-meta-tag.is-pro {
    background: color-mix(in srgb, var(--accent-primary) 12%, transparent);
    color: var(--accent-primary);
    border-color: color-mix(in srgb, var(--accent-primary) 32%, transparent);
  }
</style>
