export interface LyricsScriptInfo {
    hasKorean: boolean;
    hasJapanese: boolean;
    canRomanize: boolean;
    primaryLang: 'ko-Latn' | 'ja-Latn' | null;
    badge: '가A' | 'あA' | null;
}

export interface RomanizedLine {
    text: string | null;
    backgroundText: string | null;
}

export interface RomanizeLyricsResponse {
    hasKorean: boolean;
    hasJapanese: boolean;
    lines: RomanizedLine[];
}

const HANGUL_RE = /[\uAC00-\uD7A3\u1100-\u11FF\u3130-\u318F\uA960-\uA97F\uD7B0-\uD7FF]/g;
// Excludes U+30FB (middle dot) and U+30FC (prolonged mark) to avoid misdetecting Chinese transliterated names.
const KANA_RE = /[\u3041-\u3096\u309D-\u309F\u30A1-\u30FA\u30FD-\u30FF\uFF66-\uFF9F]/g;

const EMPTY_SCRIPT_INFO: LyricsScriptInfo = {
    hasKorean: false,
    hasJapanese: false,
    canRomanize: false,
    primaryLang: null,
    badge: null,
};

export function detectLyricsScripts(
    lines: ReadonlyArray<{ text: string; background_text?: string }> | null | undefined,
): LyricsScriptInfo {
    if (!lines || lines.length === 0) return EMPTY_SCRIPT_INFO;

    let hangulCount = 0;
    let kanaCount = 0;

    for (const line of lines) {
        if (line.text) {
            const koMatches = line.text.match(HANGUL_RE);
            if (koMatches) hangulCount += koMatches.length;
            const jaMatches = line.text.match(KANA_RE);
            if (jaMatches) kanaCount += jaMatches.length;
        }
        if (line.background_text) {
            const koBgMatches = line.background_text.match(HANGUL_RE);
            if (koBgMatches) hangulCount += koBgMatches.length;
            const jaBgMatches = line.background_text.match(KANA_RE);
            if (jaBgMatches) kanaCount += jaBgMatches.length;
        }
    }

    const hasKorean = hangulCount > 0;
    const hasJapanese = kanaCount > 0;
    const canRomanize = hasKorean || hasJapanese;

    if (!canRomanize) return EMPTY_SCRIPT_INFO;

    if (hasKorean && hangulCount >= kanaCount) {
        return {
            hasKorean,
            hasJapanese,
            canRomanize,
            primaryLang: 'ko-Latn',
            badge: '가A',
        };
    }

    return {
        hasKorean,
        hasJapanese,
        canRomanize,
        primaryLang: 'ja-Latn',
        badge: 'あA',
    };
}
