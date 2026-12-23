import { writable } from 'svelte/store';
import { isFullScreen, isStatsForNerdsOpen } from '$lib/stores/ui';
import { goToSettings } from '$lib/stores/view';

export interface SettingsDeepLinkTarget {
    tab: string;
    targetElementId?: string;
    openEqEditor?: boolean;
}

/**
 * Pending navigation target consumed by Settings.svelte when mounted or active.
 */
export const pendingSettingsTarget = writable<SettingsDeepLinkTarget | null>(null);

/**
 * Close Stats for Nerds (and fullscreen player if open), switch to Settings,
 * and highlight the requested setting row.
 */
export function navigateToAudioSetting(target: SettingsDeepLinkTarget): void {
    isStatsForNerdsOpen.set(false);
    isFullScreen.set(false);
    pendingSettingsTarget.set(target);
    goToSettings();
}
