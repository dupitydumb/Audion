import { describe, it, expect } from 'vitest';
import { AUTOEQ_PROFILES, searchAutoEqProfiles, type HeadphoneFormFactor } from './autoeq-presets';

const VALID_FORM_FACTORS = new Set<HeadphoneFormFactor>(['IEM', 'Over-Ear', 'TWS', 'On-Ear']);
const VALID_FILTER_TYPES = new Set(['peaking', 'lowShelf', 'highShelf', 'lowPass', 'highPass']);

describe('AutoEQ Headphone Database (Wave 1)', () => {
    it('contains at least 35 unique, well-formed parametric EQ profiles', () => {
        expect(AUTOEQ_PROFILES.length).toBeGreaterThanOrEqual(35);

        const seenIds = new Set<string>();
        for (const profile of AUTOEQ_PROFILES) {
            expect(profile.id).toBeTruthy();
            expect(seenIds.has(profile.id)).toBe(false);
            seenIds.add(profile.id);

            expect(profile.brand.trim().length).toBeGreaterThan(0);
            expect(profile.model.trim().length).toBeGreaterThan(0);
            expect(VALID_FORM_FACTORS.has(profile.type)).toBe(true);
            expect(Number.isFinite(profile.preampDb)).toBe(true);
            expect(profile.preampDb).toBeLessThanOrEqual(0);
            expect(profile.preampDb).toBeGreaterThanOrEqual(-15);

            expect(profile.bands.length).toBeGreaterThanOrEqual(4);
            for (const band of profile.bands) {
                expect(band.frequency).toBeGreaterThanOrEqual(20);
                expect(band.frequency).toBeLessThanOrEqual(20000);
                expect(band.q).toBeGreaterThan(0);
                expect(band.gain).toBeGreaterThanOrEqual(-15);
                expect(band.gain).toBeLessThanOrEqual(15);
                expect(VALID_FILTER_TYPES.has(band.filterType)).toBe(true);
                expect(band.enabled).toBe(true);
            }
        }
    });

    it('supports case-insensitive multi-token search and form-factor filtering', () => {
        expect(searchAutoEqProfiles('', 'All').length).toBe(AUTOEQ_PROFILES.length);

        const sonyXm5 = searchAutoEqProfiles('sony xm5');
        expect(sonyXm5.length).toBeGreaterThanOrEqual(2); // WH-1000XM5 + WF-1000XM5
        expect(sonyXm5.some((p) => p.id === 'sony-wh1000xm5')).toBe(true);
        expect(sonyXm5.some((p) => p.id === 'sony-wf1000xm5')).toBe(true);

        const sonyTws = searchAutoEqProfiles('sony xm5', 'TWS');
        expect(sonyTws.map((p) => p.id)).toEqual(['sony-wf1000xm5']);

        const iems = searchAutoEqProfiles('', 'IEM');
        expect(iems.length).toBeGreaterThan(0);
        expect(iems.every((p) => p.type === 'IEM')).toBe(true);

        expect(searchAutoEqProfiles('nonexistent-headphone-xyz')).toEqual([]);
    });
});
