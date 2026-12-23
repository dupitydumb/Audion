import type { AudioTelemetry, Track } from '$lib/api/tauri';
import type { AudionChain, ReasonSeverity, StructuredReason } from '$lib/stores/audioChain';
import type { SettingsDeepLinkTarget } from '$lib/stores/settingsNavigation';

export type VerdictTone = 'bit_perfect' | 'lossless' | 'processed' | 'warning' | 'idle';

export interface VerdictPresentation {
    tone: VerdictTone;
    glyph: '●' | '▲' | '✖';
    labelKey: string;
    defaultLabel: string;
    summaryKey: string;
    defaultSummary: string;
    summaryValues?: Record<string, string | number>;
}

export interface AdvisorAction {
    labelKey: string;
    defaultLabel: string;
    target: SettingsDeepLinkTarget;
}

export interface AdvisorTip {
    code: string;
    severity: ReasonSeverity;
    titleKey: string;
    defaultTitle: string;
    titleValues?: Record<string, string | number>;
    tipKey: string;
    defaultTip: string;
    tipValues?: Record<string, string | number>;
    action?: AdvisorAction;
}

export interface AdvisorContext {
    chain: AudionChain;
    telemetry: AudioTelemetry | null;
    track: Track | null;
    isMobile: boolean;
    isTauri: boolean;
    backend: string;
}

const SEVERITY_ORDER: Record<ReasonSeverity, number> = {
    warning: 0,
    notice: 1,
    info: 2,
};

export function formatHzShort(hz?: number | null): string {
    if (!hz || hz <= 0) return '—';
    if (hz >= 1000) {
        const khz = hz % 1000 === 0 ? String(hz / 1000) : (hz / 1000).toFixed(1);
        return `${khz} kHz`;
    }
    return `${hz} Hz`;
}

export function formatBytes(bytes?: number | null): string | null {
    if (!bytes || bytes <= 0 || !Number.isFinite(bytes)) return null;
    if (bytes >= 1024 * 1024 * 1024) {
        return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
    }
    if (bytes >= 1024 * 1024) {
        return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
    }
    if (bytes >= 1024) {
        return `${Math.round(bytes / 1024)} KB`;
    }
    return `${bytes} B`;
}

export function buildVerdictPresentation(ctx: AdvisorContext): VerdictPresentation {
    if (!ctx.track || !ctx.chain.active) {
        return {
            tone: 'idle',
            glyph: '●',
            labelKey: 'stats.verdictIdleLabel',
            defaultLabel: 'Idle',
            summaryKey: 'stats.verdictIdleSummary',
            defaultSummary: 'Start playing a track to inspect live audio quality, stream buffering, and hardware output.',
        };
    }

    const t = ctx.telemetry;
    const hasFallbackWarning = Boolean(
        t?.output_fallback_active || t?.exclusive_suspended || t?.exclusive_error
    );

    if (hasFallbackWarning) {
        return {
            tone: 'warning',
            glyph: '✖',
            labelKey: 'stats.verdictWarningLabel',
            defaultLabel: t?.output_fallback_active ? 'Fallback Active' : 'Exclusive Suspended',
            summaryKey: 'stats.verdictWarningSummary',
            defaultSummary: t?.output_fallback_active
                ? 'Your preferred output device was unavailable, so Audion routed audio to a fallback device.'
                : 'Exclusive hardware access was paused and audio is currently routed through the shared OS mixer.',
        };
    }

    if (ctx.chain.verdict === 'bit_perfect') {
        return {
            tone: 'bit_perfect',
            glyph: '●',
            labelKey: 'stats.verdictBitPerfectLabel',
            defaultLabel: 'Bit-Perfect',
            summaryKey: 'stats.verdictBitPerfectSummary',
            defaultSummary: 'Audio is reaching your output device untouched at its original sample rate and bit depth.',
        };
    }

    if (ctx.chain.verdict === 'lossless') {
        if (ctx.telemetry?.rate_match_active) {
            return {
                tone: 'lossless',
                glyph: '●',
                labelKey: 'stats.verdictRateMatchedLabel',
                defaultLabel: 'Lossless (Rate-Matched)',
                summaryKey: 'stats.verdictRateMatchedSummary',
                defaultSummary: 'CoreAudio matched your USB DAC to the track sample rate with no software resampling; the iOS system mixer remains active.',
            };
        }
        return {
            tone: 'lossless',
            glyph: '●',
            labelKey: 'stats.verdictLosslessLabel',
            defaultLabel: 'Lossless',
            summaryKey: 'stats.verdictLosslessSummary',
            defaultSummary: 'Lossless audio is playing with no resampling or DSP effects; only the OS mixer or volume is in the path.',
        };
    }

    if (ctx.backend === 'html5') {
        return {
            tone: 'processed',
            glyph: '▲',
            labelKey: 'stats.verdictHtml5Label',
            defaultLabel: 'WebAudio',
            summaryKey: 'stats.verdictHtml5Summary',
            defaultSummary: 'Playback is handled by the WebView audio engine through your OS mixer.',
        };
    }

    return {
        tone: 'processed',
        glyph: '▲',
        labelKey: 'stats.verdictProcessedLabel',
        defaultLabel: 'Processed',
        summaryKey: 'stats.verdictProcessedSummary',
        defaultSummary: 'Active audio processing, resampling, or lossy compression is shaping the signal before output.',
    };
}

function mapReasonToTip(reason: StructuredReason, ctx: AdvisorContext): AdvisorTip | null {
    const m = reason.metrics ?? {};
    const exclusiveSupported = Boolean(ctx.telemetry?.exclusive_supported) && !ctx.isMobile && ctx.isTauri;
    const desktopNative = !ctx.isMobile && ctx.isTauri && ctx.backend === 'native';

    switch (reason.code) {
        case 'output_fallback':
            return {
                code: reason.code,
                severity: 'warning',
                titleKey: 'stats.reasonOutputFallbackTitle',
                defaultTitle: 'Using a fallback audio device',
                tipKey: 'stats.reasonOutputFallbackTip',
                defaultTip: String(m.reason ?? 'Your selected output device could not be opened, so Audion switched to an available device.'),
                action: desktopNative
                    ? {
                          labelKey: 'stats.actionCheckOutputDevice',
                          defaultLabel: 'Check Output Device',
                          target: { tab: 'sound', targetElementId: 'setting-output-device' },
                      }
                    : undefined,
            };

        case 'exclusive_suspended':
            return {
                code: reason.code,
                severity: 'warning',
                titleKey: 'stats.reasonExclusiveSuspendedTitle',
                defaultTitle: 'Exclusive mode is temporarily suspended',
                tipKey: 'stats.reasonExclusiveSuspendedTip',
                defaultTip: 'Your DAC was released while idle or interrupted by the OS, so playback is currently using the shared mixer.',
                action: exclusiveSupported
                    ? {
                          labelKey: 'stats.actionOpenExclusiveMode',
                          defaultLabel: 'Open Exclusive Mode',
                          target: { tab: 'sound', targetElementId: 'setting-exclusive-mode' },
                      }
                    : undefined,
            };

        case 'exclusive_fallback':
            return {
                code: reason.code,
                severity: 'warning',
                titleKey: 'stats.reasonExclusiveFallbackTitle',
                defaultTitle: 'Exclusive access was refused by the device',
                tipKey: 'stats.reasonExclusiveFallbackTip',
                defaultTip: String(m.reason ?? 'Another app may be holding the device, or the sample rate is unsupported in exclusive mode.'),
                action: exclusiveSupported
                    ? {
                          labelKey: 'stats.actionOpenExclusiveMode',
                          defaultLabel: 'Open Exclusive Mode',
                          target: { tab: 'sound', targetElementId: 'setting-exclusive-mode' },
                      }
                    : undefined,
            };

        case 'bit_depth_truncation': {
            const srcBits = Number(m.source_bit_depth ?? 24);
            const dstBits = Number(m.output_bit_depth ?? 16);
            return {
                code: reason.code,
                severity: 'warning',
                titleKey: 'stats.reasonBitDepthTitle',
                defaultTitle: 'Audio bit depth is being reduced ({src}-bit → {dst}-bit)',
                titleValues: { src: srcBits, dst: dstBits },
                tipKey: 'stats.reasonBitDepthTip',
                defaultTip: exclusiveSupported
                    ? 'Your output format is narrower than the track. Enable Exclusive Mode or raise your OS output format.'
                    : 'Your output format is narrower than the source track.',
                action: exclusiveSupported
                    ? {
                          labelKey: 'stats.actionOpenExclusiveMode',
                          defaultLabel: 'Open Exclusive Mode',
                          target: { tab: 'sound', targetElementId: 'setting-exclusive-mode' },
                      }
                    : undefined,
            };
        }

        case 'resampling': {
            const srcRate = formatHzShort(Number(m.source_rate_hz ?? 0));
            const dstRate = formatHzShort(Number(m.device_rate_hz ?? 0));
            return {
                code: reason.code,
                severity: 'notice',
                titleKey: 'stats.reasonResamplingTitle',
                defaultTitle: 'Audio is being resampled ({src} → {dst})',
                titleValues: { src: srcRate, dst: dstRate },
                tipKey: exclusiveSupported
                    ? 'stats.reasonResamplingTipExclusive'
                    : 'stats.reasonResamplingTipGeneric',
                defaultTip: exclusiveSupported
                    ? `Your track is ${srcRate} while your output device is locked at ${dstRate}. Enable Exclusive Mode to match the track rate automatically.`
                    : `Your track (${srcRate}) is converted to match your output hardware (${dstRate}).`,
                action: exclusiveSupported
                    ? {
                          labelKey: 'stats.actionOpenExclusiveMode',
                          defaultLabel: 'Open Exclusive Mode',
                          target: { tab: 'sound', targetElementId: 'setting-exclusive-mode' },
                      }
                    : undefined,
            };
        }

        case 'lossy_source': {
            const codec = String(m.codec ?? ctx.track?.format ?? 'Lossy').toUpperCase();
            return {
                code: reason.code,
                severity: 'notice',
                titleKey: 'stats.reasonLossySourceTitle',
                defaultTitle: 'Playing a lossy {codec} source',
                titleValues: { codec },
                tipKey: 'stats.reasonLossySourceTip',
                defaultTip: 'This file or stream uses lossy compression, so some high-frequency detail was removed during encoding.',
            };
        }

        case 'channel_conversion': {
            const srcCh = Number(m.source_channels ?? 2);
            const dstCh = Number(m.output_channels ?? 2);
            return {
                code: reason.code,
                severity: 'notice',
                titleKey: 'stats.reasonChannelConversionTitle',
                defaultTitle: 'Channels are being mapped ({src} ch → {dst} ch)',
                titleValues: { src: srcCh, dst: dstCh },
                tipKey: 'stats.reasonChannelConversionTip',
                defaultTip: 'The track channel layout differs from your output device, so Audion mixes channels to match.',
                action: desktopNative
                    ? {
                          labelKey: 'stats.actionCheckOutputDevice',
                          defaultLabel: 'Check Output Device',
                          target: { tab: 'sound', targetElementId: 'setting-output-device' },
                      }
                    : undefined,
            };
        }

        case 'ios_rate_match_active': {
            const hz = Number(m.sample_rate ?? ctx.telemetry?.device_sample_rate ?? 0);
            const rateStr = hz ? formatHzShort(hz) : 'native rate';
            return {
                code: reason.code,
                severity: 'info',
                titleKey: 'stats.reasonIosRateMatchTitle',
                defaultTitle: 'USB DAC sample rate matched ({rate})',
                titleValues: { rate: rateStr },
                tipKey: 'stats.reasonIosRateMatchTip',
                defaultTip: 'CoreAudio locked your USB DAC to the track\'s native sample rate so Audion\'s resampler is bypassed, while iOS\'s mandatory system mixer stays active.',
            };
        }

        case 'shared_mode':
            return {
                code: reason.code,
                severity: 'info',
                titleKey: 'stats.reasonSharedModeTitle',
                defaultTitle: 'Playing through the shared OS audio mixer',
                tipKey: exclusiveSupported
                    ? 'stats.reasonSharedModeTipExclusive'
                    : 'stats.reasonSharedModeTipGeneric',
                defaultTip: exclusiveSupported
                    ? 'Your OS mixer lets other apps play at the same time. Enable Exclusive Mode for direct hardware output.'
                    : 'Audio passes through the system mixer so notifications and other apps can play alongside music.',
                action: exclusiveSupported
                    ? {
                          labelKey: 'stats.actionOpenExclusiveMode',
                          defaultLabel: 'Open Exclusive Mode',
                          target: { tab: 'sound', targetElementId: 'setting-exclusive-mode' },
                      }
                    : undefined,
            };

        case 'eq_active': {
            const bands = Number(m.active_bands ?? ctx.telemetry?.eq_active_band_count ?? 0);
            const preamp = Number(m.preamp_db ?? ctx.telemetry?.eq_preamp_db ?? 0);
            return {
                code: reason.code,
                severity: 'info',
                titleKey: 'stats.reasonEqActiveTitle',
                defaultTitle: 'Equalizer is shaping the sound',
                tipKey: 'stats.reasonEqActiveTip',
                defaultTip: bands > 0
                    ? `${bands} EQ band${bands === 1 ? '' : 's'} active${Math.abs(preamp) > 0.05 ? ` (${preamp > 0 ? '+' : ''}${preamp.toFixed(1)} dB preamp)` : ''}.`
                    : 'Equalizer preamp or curve is currently modifying frequency response.',
                action: {
                    labelKey: 'stats.actionOpenEqualizer',
                    defaultLabel: 'Open Equalizer',
                    target: { tab: 'sound', targetElementId: 'setting-equalizer', openEqEditor: true },
                },
            };
        }

        case 'replay_gain_active': {
            const gainDb = m.gain_db !== undefined && m.gain_db !== null ? Number(m.gain_db) : null;
            const gainLabel = gainDb !== null ? `${gainDb > 0 ? '+' : ''}${gainDb.toFixed(1)} dB` : '';
            return {
                code: reason.code,
                severity: 'info',
                titleKey: 'stats.reasonReplayGainTitle',
                defaultTitle: gainLabel ? 'ReplayGain normalized loudness ({gain})' : 'ReplayGain loudness normalization is on',
                titleValues: gainLabel ? { gain: gainLabel } : undefined,
                tipKey: 'stats.reasonReplayGainTip',
                defaultTip: 'Playback gain is adjusted using track loudness tags so albums and playlists stay at a consistent volume.',
                action: {
                    labelKey: 'stats.actionOpenReplayGain',
                    defaultLabel: 'Open ReplayGain',
                    target: { tab: 'sound', targetElementId: 'setting-replay-gain' },
                },
            };
        }

        case 'limiter_active':
            return {
                code: reason.code,
                severity: 'info',
                titleKey: 'stats.reasonLimiterTitle',
                defaultTitle: 'Safety Limiter is protecting against clipping',
                tipKey: 'stats.reasonLimiterTip',
                defaultTip: 'Soft-limits peaks near 0 dBFS so EQ boosts or loud masters do not distort.',
                action: {
                    labelKey: 'stats.actionOpenLimiter',
                    defaultLabel: 'Open Limiter',
                    target: { tab: 'sound', targetElementId: 'setting-limiter' },
                },
            };

        case 'software_volume': {
            const pct = Number(m.volume_pct ?? 100);
            return {
                code: reason.code,
                severity: 'info',
                titleKey: 'stats.reasonSoftwareVolumeTitle',
                defaultTitle: 'App volume is scaled to {pct}%',
                titleValues: { pct },
                tipKey: 'stats.reasonSoftwareVolumeTip',
                defaultTip: 'Set Audion volume to 100% and adjust your DAC or system volume for unity-gain playback.',
            };
        }

        case 'crossfade_active':
            return {
                code: reason.code,
                severity: 'info',
                titleKey: 'stats.reasonCrossfadeTitle',
                defaultTitle: 'Crossfade is enabled between tracks',
                tipKey: 'stats.reasonCrossfadeTip',
                defaultTip: 'Track transitions blend smoothly instead of playing strictly gapless.',
                action: {
                    labelKey: 'stats.actionOpenCrossfade',
                    defaultLabel: 'Open Crossfade',
                    target: { tab: 'playback', targetElementId: 'setting-crossfade' },
                },
            };

        case 'skip_silence_active':
            return {
                code: reason.code,
                severity: 'info',
                titleKey: 'stats.reasonSkipSilenceTitle',
                defaultTitle: 'Skip Silence is trimming quiet intros/outros',
                tipKey: 'stats.reasonSkipSilenceTip',
                defaultTip: 'Silent gaps at the start or end of tracks are skipped automatically.',
                action: {
                    labelKey: 'stats.actionOpenSkipSilence',
                    defaultLabel: 'Open Skip Silence',
                    target: { tab: 'playback', targetElementId: 'setting-skip-silence' },
                },
            };

        case 'automix_active':
            return {
                code: reason.code,
                severity: 'info',
                titleKey: 'stats.reasonAutomixTitle',
                defaultTitle: 'Automix bass handoff is active',
                tipKey: 'stats.reasonAutomixTip',
                defaultTip: 'Sub-bass frequencies are swapped during crossfades to keep transitions clean.',
                action: {
                    labelKey: 'stats.actionOpenAutomix',
                    defaultLabel: 'Open Automix',
                    target: { tab: 'playback', targetElementId: 'setting-automix' },
                },
            };

        case 'html5_pipeline':
            return {
                code: reason.code,
                severity: 'info',
                titleKey: 'stats.reasonHtml5Title',
                defaultTitle: 'Using WebView HTML5 audio backend',
                tipKey: ctx.isTauri && !ctx.isMobile ? 'stats.reasonHtml5TipDesktop' : 'stats.reasonHtml5TipMobile',
                defaultTip: ctx.isTauri && !ctx.isMobile
                    ? 'Hardware exclusive mode and native decoder telemetry require Compatibility Mode to be turned off.'
                    : 'Playback runs through the platform media engine; hardware exclusive metrics are unavailable here.',
                action: ctx.isTauri && !ctx.isMobile
                    ? {
                          labelKey: 'stats.actionCheckOutputDriver',
                          defaultLabel: 'Check Output Driver',
                          target: { tab: 'sound', targetElementId: 'setting-compatibility-mode' },
                      }
                    : undefined,
            };

        default:
            return null;
    }
}

export function buildAdvisorTips(ctx: AdvisorContext): AdvisorTip[] {
    if (!ctx.track || !ctx.chain.active) return [];
    const structured = ctx.chain.structured_reasons ?? [];
    const tips: AdvisorTip[] = [];
    const seen = new Set<string>();

    for (const reason of structured) {
        if (seen.has(reason.code)) continue;
        const tip = mapReasonToTip(reason, ctx);
        if (tip) {
            seen.add(reason.code);
            tips.push(tip);
        }
    }

    return tips.sort((a, b) => SEVERITY_ORDER[a.severity] - SEVERITY_ORDER[b.severity]);
}

export interface DiagnosticsCopyInput {
    verdict: VerdictPresentation;
    trackTitle: string;
    trackArtist: string;
    codec: string;
    container?: string | null;
    sampleRateHz?: number | null;
    bitDepth?: number | null;
    bitrateKbps?: number | null;
    channels?: string | null;
    sourceLabel: string;
    outputDevice: string;
    dacBadge?: string | null;
    outputMode: string;
    backendLabel: string;
    tips: AdvisorTip[];
}

export function buildDiagnosticsText(input: DiagnosticsCopyInput): string {
    const lines: string[] = [
        `Audion Audio Diagnostics`,
        `Verdict: ${input.verdict.glyph} ${input.verdict.defaultLabel}`,
        `Track: ${input.trackTitle} — ${input.trackArtist}`,
        `Format: ${input.codec}${input.container ? ` (${input.container})` : ''}`,
        `Resolution: ${formatHzShort(input.sampleRateHz)}${input.bitDepth ? ` · ${input.bitDepth}-bit` : ''}${input.bitrateKbps ? ` · ${input.bitrateKbps} kbps` : ''}${input.channels ? ` · ${input.channels}` : ''}`,
        `Source: ${input.sourceLabel}`,
        `Output: ${input.outputDevice}${input.dacBadge ? ` [${input.dacBadge}]` : ''} · ${input.outputMode}`,
        `Backend: ${input.backendLabel}`,
    ];
    if (input.tips.length > 0) {
        lines.push(`Active Notes:`);
        for (const tip of input.tips) {
            lines.push(`- [${tip.severity.toUpperCase()}] ${tip.defaultTitle}`);
        }
    }
    return lines.join('\n');
}
