import { describe, it, expect } from 'vitest';
import {
    buildAdvisorTips,
    buildDiagnosticsText,
    buildVerdictPresentation,
    formatBytes,
    type AdvisorContext,
} from './stats-advisor';
import type { AudionChain } from '$lib/stores/audioChain';

const sampleTrack = {
    id: 1,
    path: '/music/test.flac',
    title: 'Midnight City',
    artist: 'M83',
    format: 'FLAC',
    bitrate: 1024,
} as any;

const baseChain: AudionChain = {
    active: true,
    backend: 'native',
    verdict: 'bit_perfect',
    bit_perfect: true,
    reasons: [],
    structured_reasons: [],
    stages: [],
};

const baseTelemetry = {
    path: '/music/test.flac',
    codec: 'FLAC',
    bit_depth: 24,
    sample_rate: 96000,
    channels: 2,
    device_sample_rate: 96000,
    device_channels: 2,
    resampler_active: false,
    output_device: 'FiiO K7',
    output_device_id: 'fiio-k7',
    requested_output_device: 'fiio-k7',
    output_fallback_active: false,
    output_fallback_reason: null,
    is_external_dac: true,
    dac_badge: 'USB DAC',
    replay_gain_db: null,
    limiter_enabled: false,
    exclusive_requested: true,
    exclusive_active: true,
    exclusive_supported: true,
    exclusive_suspended: false,
    exclusive_backend: 'wasapi-exclusive',
    exclusive_format: 's24le',
    exclusive_error: null,
} as any;

describe('stats-advisor', () => {
    it('returns idle verdict when no track is playing', () => {
        const verdict = buildVerdictPresentation({
            chain: { ...baseChain, active: false },
            telemetry: null,
            track: null,
            isMobile: false,
            isTauri: true,
            backend: 'none',
        });
        expect(verdict.tone).toBe('idle');
        expect(verdict.defaultLabel).toBe('Idle');
    });

    it('returns bit_perfect verdict for pure exclusive lossless playback', () => {
        const verdict = buildVerdictPresentation({
            chain: baseChain,
            telemetry: baseTelemetry,
            track: sampleTrack,
            isMobile: false,
            isTauri: true,
            backend: 'native',
        });
        expect(verdict.tone).toBe('bit_perfect');
        expect(verdict.glyph).toBe('●');
    });

    it('elevates warning verdict when output fallback or exclusive suspension occurs', () => {
        const verdict = buildVerdictPresentation({
            chain: { ...baseChain, verdict: 'lossless', bit_perfect: false },
            telemetry: { ...baseTelemetry, output_fallback_active: true },
            track: sampleTrack,
            isMobile: false,
            isTauri: true,
            backend: 'native',
        });
        expect(verdict.tone).toBe('warning');
        expect(verdict.glyph).toBe('✖');
    });

    it('sorts advisor tips by severity and includes desktop exclusive deep-links', () => {
        const ctx: AdvisorContext = {
            chain: {
                ...baseChain,
                verdict: 'processed',
                bit_perfect: false,
                structured_reasons: [
                    { code: 'eq_active', severity: 'info', metrics: { active_bands: 2, preamp_db: -1.5 } },
                    { code: 'resampling', severity: 'notice', metrics: { source_rate_hz: 44100, device_rate_hz: 48000 } },
                    { code: 'output_fallback', severity: 'warning', metrics: { reason: 'DAC unplugged' } },
                ],
            },
            telemetry: { ...baseTelemetry, exclusive_active: false, output_fallback_active: true },
            track: sampleTrack,
            isMobile: false,
            isTauri: true,
            backend: 'native',
        };

        const tips = buildAdvisorTips(ctx);
        expect(tips.map((t) => t.code)).toEqual(['output_fallback', 'resampling', 'eq_active']);
        expect(tips[0].action?.target).toEqual({ tab: 'sound', targetElementId: 'setting-output-device' });
        expect(tips[1].action?.target).toEqual({ tab: 'sound', targetElementId: 'setting-exclusive-mode' });
        expect(tips[2].action?.target).toEqual({ tab: 'sound', targetElementId: 'setting-equalizer', openEqEditor: true });
    });

    it('suppresses desktop-only exclusive mode actions on mobile', () => {
        const ctx: AdvisorContext = {
            chain: {
                ...baseChain,
                verdict: 'processed',
                bit_perfect: false,
                structured_reasons: [
                    { code: 'resampling', severity: 'notice', metrics: { source_rate_hz: 44100, device_rate_hz: 48000 } },
                    { code: 'shared_mode', severity: 'info' },
                ],
            },
            telemetry: { ...baseTelemetry, exclusive_active: false, exclusive_supported: true },
            track: sampleTrack,
            isMobile: true,
            isTauri: true,
            backend: 'native',
        };

        const tips = buildAdvisorTips(ctx);
        expect(tips[0].action).toBeUndefined();
        expect(tips[1].action).toBeUndefined();
    });

    it('formats byte sizes and diagnostics clipboard text cleanly', () => {
        expect(formatBytes(44669337)).toBe('42.6 MB');
        expect(formatBytes(null)).toBeNull();

        const verdict = buildVerdictPresentation({
            chain: baseChain,
            telemetry: baseTelemetry,
            track: sampleTrack,
            isMobile: false,
            isTauri: true,
            backend: 'native',
        });
        const text = buildDiagnosticsText({
            verdict,
            trackTitle: 'Midnight City',
            trackArtist: 'M83',
            codec: 'FLAC',
            container: 'FLAC',
            sampleRateHz: 96000,
            bitDepth: 24,
            bitrateKbps: 2840,
            channels: 'Stereo',
            sourceLabel: 'Local File (42.6 MB)',
            outputDevice: 'FiiO K7',
            dacBadge: 'USB DAC',
            outputMode: 'Exclusive',
            backendLabel: 'Native Rust (Rodio / Symphonia)',
            tips: [],
        });
        expect(text).toContain('Verdict: ● Bit-Perfect');
        expect(text).toContain('FiiO K7 [USB DAC] · Exclusive');
    });

    it('renders Lossless (Rate-Matched) verdict and tip for iOS USB DAC rate matching', () => {
        const ctx: AdvisorContext = {
            chain: {
                ...baseChain,
                verdict: 'lossless',
                bit_perfect: false,
                structured_reasons: [
                    { code: 'ios_rate_match_active', severity: 'info', metrics: { sample_rate: 96000 } },
                ],
            },
            telemetry: {
                ...baseTelemetry,
                exclusive_active: false,
                exclusive_mode_kind: 'rate_match',
                rate_match_active: true,
            },
            track: sampleTrack,
            isMobile: true,
            isTauri: true,
            backend: 'native',
        };

        const verdict = buildVerdictPresentation(ctx);
        expect(verdict.tone).toBe('lossless');
        expect(verdict.defaultLabel).toBe('Lossless (Rate-Matched)');

        const tips = buildAdvisorTips(ctx);
        expect(tips).toHaveLength(1);
        expect(tips[0].code).toBe('ios_rate_match_active');
        expect(tips[0].action).toBeUndefined();
    });
});
