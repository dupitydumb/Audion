import { describe, it, expect } from 'vitest';
import { detectLyricsScripts } from './romanize';

describe('detectLyricsScripts', () => {
    it('returns empty info for null, undefined, or empty lines', () => {
        expect(detectLyricsScripts(null).canRomanize).toBe(false);
        expect(detectLyricsScripts(undefined).canRomanize).toBe(false);
        expect(detectLyricsScripts([])).toEqual({
            hasKorean: false,
            hasJapanese: false,
            canRomanize: false,
            primaryLang: null,
            badge: null,
        });
    });

    it('detects Korean Hangul lyrics', () => {
        expect(detectLyricsScripts([{ text: '사랑해 I love you' }])).toEqual({
            hasKorean: true,
            hasJapanese: false,
            canRomanize: true,
            primaryLang: 'ko-Latn',
            badge: '가A',
        });
    });

    it('detects Japanese Kana + Kanji lyrics', () => {
        expect(detectLyricsScripts([{ text: '東京へ行きました' }])).toEqual({
            hasKorean: false,
            hasJapanese: true,
            canRomanize: true,
            primaryLang: 'ja-Latn',
            badge: 'あA',
        });
    });

    it('does not treat pure Chinese Kanji or middle dot as Japanese', () => {
        expect(
            detectLyricsScripts([
                { text: '我爱你' },
                { text: '月亮代表我的心' },
                { text: '泰勒・斯威夫特' },
            ]).canRomanize,
        ).toBe(false);
    });

    it('does not detect English-only lyrics', () => {
        expect(detectLyricsScripts([{ text: 'Hello world' }]).canRomanize).toBe(false);
    });

    it('detects script in background_text vocals', () => {
        const info = detectLyricsScripts([{ text: 'Oh yeah', background_text: '사랑해' }]);
        expect(info.hasKorean).toBe(true);
        expect(info.canRomanize).toBe(true);
        expect(info.badge).toBe('가A');
    });

    it('picks the dominant script on mixed Korean and Japanese lines', () => {
        const jaDominant = detectLyricsScripts([{ text: '안녕 こんにちはせかい' }]);
        expect(jaDominant.hasKorean).toBe(true);
        expect(jaDominant.hasJapanese).toBe(true);
        expect(jaDominant.primaryLang).toBe('ja-Latn');
        expect(jaDominant.badge).toBe('あA');

        const koDominant = detectLyricsScripts([{ text: '사랑하고 있어 あ' }]);
        expect(koDominant.hasKorean).toBe(true);
        expect(koDominant.hasJapanese).toBe(true);
        expect(koDominant.primaryLang).toBe('ko-Latn');
        expect(koDominant.badge).toBe('가A');
    });
});
