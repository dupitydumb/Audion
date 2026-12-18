import { derived, get, writable } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { isTauri, type AudioTelemetry, type Track } from '$lib/api/tauri';
import { normalizeStreamBitrateKbps, normalizeStreamFormat } from '$lib/services/stream-format';
import { activeBackend, currentTrack, volume } from '$lib/stores/player';
import { equalizer } from '$lib/stores/equalizer';
import { appSettings } from '$lib/stores/settings';

export type ChainVerdict = 'bit_perfect' | 'lossless' | 'processed';
export type ChainStageStatus = 'untouched' | 'modified' | 'active' | 'bypassed' | 'unknown';
export type ReasonSeverity = 'info' | 'notice' | 'warning';

export interface StructuredReason {
    code: string;
    severity: ReasonSeverity;
    metrics?: Record<string, string | number | boolean | null>;
}

export interface ChainDetail {
    label: string;
    value: string;
}

export interface ChainStage {
    id: string;
    title: string;
    subtitle: string;
    status: ChainStageStatus;
    details: ChainDetail[];
}

export interface AudionChain {
    active: boolean;
    backend: string;
    verdict: ChainVerdict;
    bit_perfect: boolean;
    reasons: string[];
    structured_reasons?: StructuredReason[];
    stages: ChainStage[];
}

const EMPTY_CHAIN: AudionChain = {
    active: false,
    backend: 'none',
    verdict: 'processed',
    bit_perfect: false,
    reasons: ['No track playing'],
    structured_reasons: [],
    stages: [],
};

const nativeChain = writable<AudionChain>(EMPTY_CHAIN);
export const audioTelemetry = writable<AudioTelemetry | null>(null);
let unlistenChain: UnlistenFn | null = null;
let initPromise: Promise<void> | null = null;
let telemetryTimer: ReturnType<typeof setInterval> | null = null;

export async function refreshAudioTelemetry(): Promise<AudioTelemetry | null> {
    if (!isTauri()) {
        audioTelemetry.set(null);
        return null;
    }
    try {
        const snapshot = await invoke<AudioTelemetry>('audio_get_telemetry');
        audioTelemetry.set(snapshot);
        return snapshot;
    } catch {
        return null;
    }
}

export function startTelemetryPolling(intervalMs = 1000): void {
    if (!isTauri()) return;
    if (typeof document === 'undefined' || !document.hidden) {
        void refreshAudioTelemetry();
        void refreshAudioChain();
    }
    if (telemetryTimer) return;
    telemetryTimer = setInterval(() => {
        if (typeof document === 'undefined' || !document.hidden) {
            void refreshAudioTelemetry();
        }
    }, intervalMs);
}

export function stopTelemetryPolling(): void {
    if (telemetryTimer) {
        clearInterval(telemetryTimer);
        telemetryTimer = null;
    }
}

export async function refreshAudioChain(): Promise<void> {
    if (!isTauri()) return;
    try {
        const chain = await invoke<AudionChain>('get_audio_chain');
        nativeChain.set(chain);
    } catch (err) {
        console.warn('[AudionChain] Failed to fetch audio chain:', err);
    }
}

export async function initAudioChainListener(): Promise<void> {
    if (!isTauri()) return;
    if (initPromise) return initPromise;
    initPromise = (async () => {
        if (!unlistenChain) {
            unlistenChain = await listen<AudionChain>('audio_chain_updated', (event) => {
                if (event.payload) {
                    nativeChain.set(event.payload);
                    void refreshAudioTelemetry();
                }
            });
        }
        await Promise.all([refreshAudioChain(), refreshAudioTelemetry()]);
    })();
    return initPromise;
}

export function destroyAudioChainListener(): void {
    if (unlistenChain) {
        unlistenChain();
        unlistenChain = null;
    }
    initPromise = null;
}

function buildHtml5Chain(): AudionChain {
    const track = get(currentTrack);
    if (!track) return EMPTY_CHAIN;

    const eq = get(equalizer);
    const settings = get(appSettings);
    const vol = get(volume);
    const fmt = normalizeStreamFormat(track.format) || (track.format ? track.format.toUpperCase() : 'Stream');
    const bitrate = normalizeStreamBitrateKbps(track.bitrate, fmt);
    const isUnity = Math.abs(vol - 1.0) <= 0.001;

    const reasons: string[] = ['HTML5 / WebView audio pipeline (OS mixer active)'];
    const structured_reasons: StructuredReason[] = [
        { code: 'html5_pipeline', severity: 'info' },
    ];
    if (eq.enabled) {
        reasons.push('WebAudio Equalizer active');
        structured_reasons.push({ code: 'eq_active', severity: 'info' });
    }
    if (settings.replayGainEnabled) {
        reasons.push('ReplayGain enabled');
        structured_reasons.push({ code: 'replay_gain_active', severity: 'info' });
    }
    if (settings.crossfadeSeconds > 0) {
        reasons.push(`Crossfade enabled (${settings.crossfadeSeconds}s)`);
        structured_reasons.push({
            code: 'crossfade_active',
            severity: 'info',
            metrics: { seconds: settings.crossfadeSeconds, active: false },
        });
    }
    if (!isUnity) {
        const pct = Math.round(vol * 100);
        reasons.push(`Software volume scaling (${pct}%)`);
        structured_reasons.push({
            code: 'software_volume',
            severity: 'info',
            metrics: { volume_pct: pct },
        });
    }

    return {
        active: true,
        backend: 'html5',
        verdict: 'processed',
        bit_perfect: false,
        reasons,
        structured_reasons,
        stages: [
            {
                id: 'source',
                title: 'Source',
                subtitle: `${fmt}${bitrate ? ` • ${bitrate} kbps` : ' • Unknown bitrate'}`,
                status: 'unknown',
                details: [
                    { label: 'Format', value: fmt },
                    { label: 'Bitrate', value: bitrate ? `${bitrate} kbps` : 'Unknown' },
                    { label: 'Bit Depth', value: 'Unknown' },
                ],
            },
            {
                id: 'decoder',
                title: 'Decoder',
                subtitle: 'WebView Media Engine • Unknown internal format',
                status: 'unknown',
                details: [
                    { label: 'Decoder', value: 'Browser / WebView HTML5' },
                    { label: 'Decoded Format', value: 'Unknown' },
                ],
            },
            {
                id: 'processing',
                title: 'Processing',
                subtitle: eq.enabled ? 'WebAudio EQ • ReplayGain' : 'WebAudio / Browser Mixer',
                status: eq.enabled || settings.replayGainEnabled || settings.crossfadeSeconds > 0 ? 'modified' : 'bypassed',
                details: [
                    { label: 'Equalizer', value: eq.enabled ? 'Active' : 'Off' },
                    { label: 'ReplayGain', value: settings.replayGainEnabled ? 'Enabled' : 'Off' },
                    { label: 'Crossfade', value: settings.crossfadeSeconds > 0 ? `${settings.crossfadeSeconds}s` : 'Off' },
                ],
            },
            {
                id: 'volume',
                title: 'Volume Control',
                subtitle: isUnity ? 'Software • 100% (Unity Gain)' : `Software • ${Math.round(vol * 100)}%`,
                status: isUnity ? 'untouched' : 'modified',
                details: [
                    { label: 'Mode', value: 'Software (HTMLAudioElement)' },
                    { label: 'Gain', value: isUnity ? '100% (Unity Gain)' : `${Math.round(vol * 100)}%` },
                ],
            },
            {
                id: 'output',
                title: 'Output',
                subtitle: 'OS Audio Mixer (Shared)',
                status: 'modified',
                details: [
                    { label: 'Host API', value: 'WebView -> OS Mixer' },
                    { label: 'Bit Depth / Rate', value: 'Unknown (OS managed)' },
                ],
            },
        ],
    };
}

export function enrichNativeChainWithTrack(native: AudionChain, track?: Track | null): AudionChain {
    if (!native.active || !track) return native;
    const bitrate = normalizeStreamBitrateKbps(track.bitrate, track.format);
    if (!bitrate) return native;

    let changed = false;
    const stages = native.stages.map((stage) => {
        if (stage.id !== 'source') return stage;
        changed = true;
        const bitrateLabel = `${bitrate} kbps`;
        const subtitle = stage.subtitle.includes(' • Unknown • ')
            ? stage.subtitle.replace(' • Unknown • ', ` • ${bitrateLabel} • `)
            : stage.subtitle.includes('kbps')
              ? stage.subtitle
              : `${stage.subtitle} • ${bitrateLabel}`;

        const hasBitrateDetail = stage.details.some((d) => d.label === 'Bitrate');
        const details = hasBitrateDetail
            ? stage.details
            : (() => {
                  const next = [...stage.details];
                  const qualityIdx = next.findIndex((d) => d.label === 'Quality');
                  const insertAt = qualityIdx >= 0 ? qualityIdx + 1 : next.length;
                  next.splice(insertAt, 0, { label: 'Bitrate', value: bitrateLabel });
                  return next;
              })();

        return {
            ...stage,
            subtitle,
            details,
        };
    });

    return changed ? { ...native, stages } : native;
}

export const audioChain = derived(
    [nativeChain, activeBackend, currentTrack, equalizer, appSettings, volume],
    ([$native, $backend, $track]) => {
        if (!$track) return EMPTY_CHAIN;
        if ($backend === 'html5') return buildHtml5Chain();
        return enrichNativeChainWithTrack($native, $track);
    }
);
