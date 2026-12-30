<script lang="ts">
    import { onDestroy } from "svelte";
    import { _ } from "svelte-i18n";
    import {
        IS_PLAYSTORE,
        showUpgradeModal,
        upgradeModalContext,
        openSubscribePortal,
        showLoginModal,
        loginModalMode,
        isOnTrial,
        trialDaysLeft,
        type BillingCycle,
    } from "$lib/stores/sync";
    import { isMobile, registerBackHandler } from "$lib/stores/mobile";
    import {
        modalBackdropTransition,
        responsiveModalInTransition,
        responsiveModalOutTransition,
    } from "$lib/motion";
    import { modalLifecycle } from "$lib/actions/modalLifecycle";
    import { sheetDragDismiss } from "$lib/actions/sheetDrag";
    import { portal } from "$lib/actions/portal";
    import { addToast } from "$lib/stores/toast";
    import Icon from "$lib/components/Icon.svelte";

    let billingCycle: BillingCycle = "annual";
    let openingPortal = false;
    let unregisterBackHandler: (() => void) | null = null;

    $: if ($showUpgradeModal) {
        if (!unregisterBackHandler) {
            unregisterBackHandler = registerBackHandler(() => {
                close();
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

    function close() {
        showUpgradeModal.set(false);
    }

    function handleKeydown(e: KeyboardEvent) {
        if (e.key === "Escape" && $showUpgradeModal) {
            close();
        }
    }

    async function handleCheckout() {
        if (openingPortal) return;
        openingPortal = true;
        try {
            await openSubscribePortal(billingCycle);
            close();
        } catch (err) {
            addToast(String(err), "error");
        } finally {
            openingPortal = false;
        }
    }

    function handleSelfHost() {
        close();
        loginModalMode.set("custom_server");
        showLoginModal.set(true);
    }

    $: contextSubtitle = (() => {
        if ($upgradeModalContext === "limit") {
            return $_("upgradeModal.subtitleLimit", {
                default:
                    "You've reached the free cloud sync cap. Upgrade for unlimited syncing across every device.",
            });
        }
        if ($upgradeModalContext === "value") {
            return $_("upgradeModal.subtitleValue", {
                default:
                    "Your library is syncing smoothly. Lock in unlimited cross-device sync and support open-source development.",
            });
        }
        if ($upgradeModalContext === "trial" && $isOnTrial && $trialDaysLeft > 0) {
            return $_("upgradeModal.subtitleTrialDays", {
                values: { days: $trialDaysLeft },
                default: `${$trialDaysLeft} days left in your 14-day free trial. Keep unlimited sync without interruption.`,
            });
        }
        return $_("upgradeModal.subtitleDefault", {
            default:
                "Zero-config cloud sync hosted on Audion servers. Local playback and self-hosting stay free forever.",
        });
    })();
</script>

<svelte:window on:keydown={handleKeydown} />

{#if !IS_PLAYSTORE && $showUpgradeModal}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
        class="overlay"
        class:mobile-menu-backdrop={$isMobile}
        use:portal
        transition:modalBackdropTransition
        on:click={close}
    >
        <div
            class="modal"
            class:mobile-menu-sheet={$isMobile}
            use:sheetDragDismiss={{ enabled: $isMobile, onClose: close }}
            in:responsiveModalInTransition
            out:responsiveModalOutTransition
            on:click|stopPropagation
            role="dialog"
            tabindex="-1"
            use:modalLifecycle={{ trapFocus: false, restoreFocus: true }}
            aria-modal="true"
            aria-label={$_("upgradeModal.title", { default: "Audion Sync Plans" })}
        >
            {#if $isMobile}
                <div class="sheet-handle-zone" aria-hidden="true">
                    <div class="sheet-handle"></div>
                </div>
            {/if}

            <div class="modal-top-bar">
                <div class="modal-header-content">
                    <div class="title-row">
                        <h2>{$_("upgradeModal.title", { default: "Audion Sync" })}</h2>
                        <span class="trial-pill">
                            <Icon name="sparkles" size={11} />
                            {$_("auth.cloudSyncBadge", { default: "14-Day Free Trial" })}
                        </span>
                    </div>
                    <p class="subtitle">{contextSubtitle}</p>
                </div>
                <button
                    type="button"
                    class="close-btn"
                    on:click={close}
                    aria-label={$_("common.close", { default: "Close" })}
                    title="Close (Esc)"
                >
                    <Icon name="x" size={18} />
                </button>
            </div>

            <div class="modal-body">
                <!-- Billing cadence selector (Annual default) -->
                <div class="billing-toggle" role="radiogroup" aria-label={$_("upgradeModal.billingCycle", { default: "Billing cycle" })}>
                    <button
                        type="button"
                        role="radio"
                        aria-checked={billingCycle === "annual"}
                        class="cycle-card"
                        class:active={billingCycle === "annual"}
                        on:click={() => (billingCycle = "annual")}
                    >
                        <div class="cycle-top">
                            <span class="cycle-name">{$_("upgradeModal.annual", { default: "Annual" })}</span>
                            <span class="save-badge">{$_("upgradeModal.saveBadge", { default: "Save 17%" })}</span>
                        </div>
                        <div class="cycle-price">
                            <span class="price-main">$2.49</span>
                            <span class="price-unit">/mo</span>
                        </div>
                        <div class="cycle-sub">
                            {$_("upgradeModal.billedAnnually", { default: "$29.99 billed yearly" })}
                        </div>
                    </button>

                    <button
                        type="button"
                        role="radio"
                        aria-checked={billingCycle === "monthly"}
                        class="cycle-card"
                        class:active={billingCycle === "monthly"}
                        on:click={() => (billingCycle = "monthly")}
                    >
                        <div class="cycle-top">
                            <span class="cycle-name">{$_("upgradeModal.monthly", { default: "Monthly" })}</span>
                        </div>
                        <div class="cycle-price">
                            <span class="price-main">$2.99</span>
                            <span class="price-unit">/mo</span>
                        </div>
                        <div class="cycle-sub">
                            {$_("upgradeModal.billedMonthly", { default: "Flexible, cancel anytime" })}
                        </div>
                    </button>
                </div>

                <!-- Included benefits -->
                <ul class="benefit-list">
                    <li>
                        <span class="benefit-icon"><Icon name="check" size={14} /></span>
                        <span>{$_("upgradeModal.benefit1", { default: "Unlimited tracks, playlists, likes, and listening history sync" })}</span>
                    </li>
                    <li>
                        <span class="benefit-icon"><Icon name="check" size={14} /></span>
                        <span>{$_("upgradeModal.benefit2", { default: "Sync seamlessly across Windows, macOS, Linux, and Android" })}</span>
                    </li>
                    <li>
                        <span class="benefit-icon"><Icon name="check" size={14} /></span>
                        <span>{$_("upgradeModal.benefit3", { default: "Zero server setup — managed updates & encrypted sync relay" })}</span>
                    </li>
                    <li>
                        <span class="benefit-icon"><Icon name="shield" size={14} /></span>
                        <span>{$_("upgradeModal.benefit4", { default: "GPL-3.0 open source — local playback, EQ/DSP, and plugins stay free forever" })}</span>
                    </li>
                </ul>

                <!-- Primary Checkout CTA -->
                <button
                    type="button"
                    class="checkout-btn"
                    disabled={openingPortal}
                    on:click={handleCheckout}
                >
                    <span>
                        {#if openingPortal}
                            {$_("upgradeModal.openingCheckout", { default: "Opening secure web checkout..." })}
                        {:else if billingCycle === "annual"}
                            {$_("upgradeModal.ctaAnnual", { default: "Continue with Annual ($29.99/yr)" })}
                        {:else}
                            {$_("upgradeModal.ctaMonthly", { default: "Continue with Monthly ($2.99/mo)" })}
                        {/if}
                    </span>
                    <Icon name="external-link" size={15} />
                </button>

                <p class="checkout-note">
                    {$_("upgradeModal.checkoutNote", {
                        default: "Opens in your browser with automatic account sign-in. Regional pricing & local currencies applied at checkout.",
                    })}
                </p>

                <!-- Self-host trust footer -->
                <div class="selfhost-row">
                    <div class="selfhost-info">
                        <Icon name="server" size={15} />
                        <span>{$_("upgradeModal.selfHostPrompt", { default: "Prefer running your own server?" })}</span>
                    </div>
                    <button type="button" class="selfhost-btn" on:click={handleSelfHost}>
                        {$_("upgradeModal.selfHostCta", { default: "Self-host free" })}
                    </button>
                </div>
            </div>
        </div>
    </div>
{/if}

<style>
    .overlay {
        position: fixed;
        inset: 0;
        background: rgba(0, 0, 0, 0.64);
        backdrop-filter: blur(8px);
        -webkit-backdrop-filter: blur(8px);
        display: flex;
        align-items: center;
        justify-content: center;
        z-index: var(--z-modal, 8000);
        padding: 16px;
    }

    .overlay.mobile-menu-backdrop {
        align-items: flex-end;
        padding: 0;
    }

    .modal {
        width: 100%;
        max-width: 460px;
        max-height: min(90vh, 680px);
        overflow-y: auto;
        background: var(--bg-elevated, #18181b);
        border: 1px solid var(--border-subtle, rgba(255, 255, 255, 0.1));
        border-radius: var(--radius-xl, 16px);
        box-shadow: var(--shadow-xl, 0 24px 64px rgba(0, 0, 0, 0.5));
        color: var(--text-primary);
    }

    .modal.mobile-menu-sheet {
        max-width: 100%;
        border-radius: 20px 20px 0 0;
        border-bottom: none;
        padding-bottom: max(16px, var(--safe-area-bottom, 0px));
    }

    .sheet-handle-zone {
        display: flex;
        justify-content: center;
        padding: 10px 0 2px;
    }

    .sheet-handle {
        width: 36px;
        height: 4px;
        border-radius: 999px;
        background: var(--border-subtle, rgba(255, 255, 255, 0.2));
    }

    .modal-top-bar {
        display: flex;
        align-items: flex-start;
        justify-content: space-between;
        gap: 12px;
        padding: 20px 20px 12px;
    }

    .title-row {
        display: flex;
        align-items: center;
        gap: 8px;
        flex-wrap: wrap;
    }

    .modal-header-content h2 {
        margin: 0;
        font-size: 1.15rem;
        font-weight: 700;
        color: var(--text-primary);
    }

    .trial-pill {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        padding: 3px 8px;
        border-radius: 999px;
        font-size: 0.6875rem;
        font-weight: 700;
        background: color-mix(in srgb, var(--accent-primary) 18%, transparent);
        color: var(--accent-primary);
        white-space: nowrap;
    }

    .subtitle {
        margin: 6px 0 0;
        font-size: 0.8125rem;
        line-height: 1.45;
        color: var(--text-subdued);
    }

    .close-btn {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 32px;
        height: 32px;
        border: none;
        border-radius: var(--radius-md, 8px);
        background: transparent;
        color: var(--text-subdued);
        cursor: pointer;
        flex-shrink: 0;
    }

    .close-btn:hover {
        background: var(--bg-highlight);
        color: var(--text-primary);
    }

    .modal-body {
        padding: 4px 20px 20px;
        display: flex;
        flex-direction: column;
        gap: 16px;
    }

    .billing-toggle {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 10px;
    }

    .cycle-card {
        display: flex;
        flex-direction: column;
        align-items: flex-start;
        gap: 4px;
        padding: 12px 14px;
        border-radius: var(--radius-lg, 12px);
        border: 1.5px solid var(--border-subtle);
        background: color-mix(in srgb, var(--bg-surface, var(--bg-elevated)) 65%, transparent);
        color: var(--text-primary);
        cursor: pointer;
        text-align: left;
        transition: border-color 0.15s ease, background-color 0.15s ease;
    }

    .cycle-card:hover {
        border-color: color-mix(in srgb, var(--accent-primary) 50%, var(--border-subtle));
    }

    .cycle-card.active {
        border-color: var(--accent-primary);
        background: color-mix(in srgb, var(--accent-primary) 10%, transparent);
    }

    .cycle-top {
        width: 100%;
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 6px;
    }

    .cycle-name {
        font-size: 0.8125rem;
        font-weight: 600;
        color: var(--text-primary);
    }

    .save-badge {
        padding: 2px 6px;
        border-radius: 999px;
        font-size: 0.6875rem;
        font-weight: 700;
        background: var(--accent-primary);
        color: var(--text-on-accent, #000);
        white-space: nowrap;
    }

    .cycle-price {
        display: flex;
        align-items: baseline;
        gap: 2px;
        margin-top: 2px;
    }

    .price-main {
        font-size: 1.35rem;
        font-weight: 700;
        letter-spacing: -0.02em;
        color: var(--text-primary);
    }

    .price-unit {
        font-size: 0.8125rem;
        color: var(--text-subdued);
    }

    .cycle-sub {
        font-size: 0.75rem;
        color: var(--text-subdued);
    }

    .benefit-list {
        list-style: none;
        margin: 0;
        padding: 0;
        display: flex;
        flex-direction: column;
        gap: 9px;
    }

    .benefit-list li {
        display: flex;
        align-items: flex-start;
        gap: 10px;
        font-size: 0.8125rem;
        line-height: 1.4;
        color: var(--text-secondary, var(--text-primary));
    }

    .benefit-icon {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        color: var(--accent-primary);
        margin-top: 2px;
        flex-shrink: 0;
    }

    .checkout-btn {
        width: 100%;
        min-height: 44px;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 8px;
        padding: 10px 16px;
        border: none;
        border-radius: var(--radius-md, 10px);
        background: var(--accent-primary);
        color: var(--text-on-accent, #000);
        font-size: 0.875rem;
        font-weight: 700;
        cursor: pointer;
        transition: background-color 0.15s ease, opacity 0.15s ease;
    }

    .checkout-btn:hover {
        background: var(--accent-hover);
    }

    .checkout-btn:disabled {
        opacity: 0.65;
        cursor: wait;
    }

    .checkout-note {
        margin: -6px 0 0;
        font-size: 0.75rem;
        line-height: 1.4;
        color: var(--text-subdued);
        text-align: center;
    }

    .selfhost-row {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
        padding-top: 12px;
        border-top: 1px solid var(--border-subtle);
    }

    .selfhost-info {
        display: inline-flex;
        align-items: center;
        gap: 8px;
        font-size: 0.8125rem;
        color: var(--text-subdued);
    }

    .selfhost-btn {
        padding: 6px 12px;
        border-radius: var(--radius-md, 8px);
        border: 1px solid var(--border-subtle);
        background: transparent;
        color: var(--text-primary);
        font-size: 0.75rem;
        font-weight: 600;
        cursor: pointer;
        white-space: nowrap;
    }

    .selfhost-btn:hover {
        background: var(--bg-highlight);
    }

    .checkout-btn:focus-visible,
    .cycle-card:focus-visible,
    .selfhost-btn:focus-visible,
    .close-btn:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
    }
</style>
