use kirimoji::{Model, Script, Units};

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RomanizeLineInput {
    pub text: String,
    pub background_text: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RomanizedLineOutput {
    pub text: Option<String>,
    pub background_text: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RomanizeLyricsResponse {
    pub has_korean: bool,
    pub has_japanese: bool,
    pub lines: Vec<RomanizedLineOutput>,
}

#[tauri::command]
pub async fn romanize_lyrics_cmd(
    lines: Vec<RomanizeLineInput>,
) -> Result<RomanizeLyricsResponse, String> {
    tokio::task::spawn_blocking(move || romanize_lyrics(&lines))
        .await
        .map_err(|e| format!("Romanization task failed: {}", e))
}

fn is_hangul(c: char) -> bool {
    ('\u{AC00}'..='\u{D7A3}').contains(&c)
        || ('\u{1100}'..='\u{11FF}').contains(&c)
        || ('\u{3130}'..='\u{318F}').contains(&c)
        || ('\u{A960}'..='\u{A97F}').contains(&c)
        || ('\u{D7B0}'..='\u{D7FF}').contains(&c)
}

fn is_hangul_syllable(c: char) -> bool {
    ('\u{AC00}'..='\u{D7A3}').contains(&c)
}

// Excludes U+30FB (middle dot) and U+30FC (prolonged mark) because Chinese transliterated names use U+30FB.
fn is_kana(c: char) -> bool {
    ('\u{3041}'..='\u{3096}').contains(&c)
        || ('\u{309D}'..='\u{309F}').contains(&c)
        || ('\u{30A1}'..='\u{30FA}').contains(&c)
        || ('\u{30FD}'..='\u{30FF}').contains(&c)
        || ('\u{FF66}'..='\u{FF9F}').contains(&c)
}

fn is_kanji(c: char) -> bool {
    ('\u{4E00}'..='\u{9FFF}').contains(&c)
        || ('\u{3400}'..='\u{4DBF}').contains(&c)
        || ('\u{F900}'..='\u{FAFF}').contains(&c)
        || matches!(c, '々' | '〆' | 'ヶ')
}

pub fn romanize_lyrics(lines: &[RomanizeLineInput]) -> RomanizeLyricsResponse {
    let mut has_korean = false;
    let mut has_japanese = false;

    for line in lines {
        for c in line.text.chars().chain(
            line.background_text
                .as_deref()
                .into_iter()
                .flat_map(|s| s.chars()),
        ) {
            if is_hangul(c) {
                has_korean = true;
            } else if is_kana(c) {
                has_japanese = true;
            }
            if has_korean && has_japanese {
                break;
            }
        }
        if has_korean && has_japanese {
            break;
        }
    }

    if !has_korean && !has_japanese {
        return RomanizeLyricsResponse {
            has_korean: false,
            has_japanese: false,
            lines: vec![
                RomanizedLineOutput {
                    text: None,
                    background_text: None,
                };
                lines.len()
            ],
        };
    }

    let out_lines = lines
        .iter()
        .map(|line| RomanizedLineOutput {
            text: romanize_single_text(&line.text, has_japanese),
            background_text: line
                .background_text
                .as_deref()
                .and_then(|bg| romanize_single_text(bg, has_japanese)),
        })
        .collect();

    RomanizeLyricsResponse {
        has_korean,
        has_japanese,
        lines: out_lines,
    }
}

fn normalize_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn romanize_single_text(s: &str, track_has_japanese: bool) -> Option<String> {
    if s.trim().is_empty() {
        return None;
    }

    let line_has_hangul = s.chars().any(is_hangul);
    // Pure-Kanji lines only romanize inside tracks that contain Kana, avoiding Chinese lyrics.
    let line_has_ja =
        s.chars().any(is_kana) || (track_has_japanese && s.chars().any(is_kanji));

    if !line_has_hangul && !line_has_ja {
        return None;
    }

    let raw = if line_has_hangul && !line_has_ja {
        romanize_korean_text(s)
    } else if line_has_ja && !line_has_hangul {
        romanize_japanese_text(s)
    } else {
        romanize_mixed_line(s, track_has_japanese)
    };

    let normalized_out = normalize_ws(&raw);
    let normalized_in = normalize_ws(s);
    if normalized_out.is_empty() || normalized_out.eq_ignore_ascii_case(&normalized_in) {
        None
    } else {
        Some(normalized_out)
    }
}

fn romanize_mixed_line(s: &str, track_has_japanese: bool) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.char_indices().peekable();

    while let Some((start, first)) = chars.next() {
        let run_is_hangul = is_hangul(first);
        let mut end = start + first.len_utf8();

        while let Some(&(idx, c)) = chars.peek() {
            if is_hangul(c) != run_is_hangul {
                break;
            }
            end = idx + c.len_utf8();
            chars.next();
        }

        let slice = &s[start..end];
        if run_is_hangul {
            out.push_str(&romanize_korean_text(slice));
        } else {
            let trimmed = slice.trim();
            let has_ja = trimmed.chars().any(is_kana)
                || (track_has_japanese && trimmed.chars().any(is_kanji));
            if has_ja {
                let lead_len = slice.len() - slice.trim_start().len();
                let trail_len = slice.len() - slice.trim_end().len();
                out.push_str(&slice[..lead_len]);
                out.push_str(&romanize_japanese_text(trimmed));
                out.push_str(&slice[slice.len() - trail_len..]);
            } else {
                out.push_str(slice);
            }
        }
    }

    out
}

fn romanize_japanese_text(s: &str) -> String {
    Model::bundled().read_with(s, Units::Short, Script::Latin)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Coda {
    None,
    K,
    N,
    T,
    L,
    M,
    P,
    Ng,
}

#[derive(Clone, Copy, Debug)]
struct Syllable {
    onset: usize,
    vowel: usize,
    final_jamo: usize,
    liquid_onset: bool,
    coda: Coda,
}

const ONSETS: [&str; 19] = [
    "g", "kk", "n", "d", "tt", "r", "m", "b", "pp", "s", "ss", "", "j", "jj", "ch", "k", "t", "p",
    "h",
];

const VOWELS: [&str; 21] = [
    "a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo", "we",
    "wi", "yu", "eu", "ui", "i",
];

fn compat_jamo_to_latin(c: char) -> Option<&'static str> {
    Some(match c {
        'ㄱ' => "g",
        'ㄲ' => "kk",
        'ㄴ' => "n",
        'ㄷ' => "d",
        'ㄸ' => "tt",
        'ㄹ' => "l",
        'ㅁ' => "m",
        'ㅂ' => "b",
        'ㅃ' => "pp",
        'ㅅ' => "s",
        'ㅆ' => "ss",
        'ㅇ' => "ng",
        'ㅈ' => "j",
        'ㅉ' => "jj",
        'ㅊ' => "ch",
        'ㅋ' => "k",
        'ㅌ' => "t",
        'ㅍ' => "p",
        'ㅎ' => "h",
        'ㅏ' => "a",
        'ㅐ' => "ae",
        'ㅑ' => "ya",
        'ㅒ' => "yae",
        'ㅓ' => "eo",
        'ㅔ' => "e",
        'ㅕ' => "yeo",
        'ㅖ' => "ye",
        'ㅗ' => "o",
        'ㅘ' => "wa",
        'ㅙ' => "wae",
        'ㅚ' => "oe",
        'ㅛ' => "yo",
        'ㅜ' => "u",
        'ㅝ' => "wo",
        'ㅞ' => "we",
        'ㅟ' => "wi",
        'ㅠ' => "yu",
        'ㅡ' => "eu",
        'ㅢ' => "ui",
        'ㅣ' => "i",
        _ => return None,
    })
}

fn neutralize_final(final_jamo: usize) -> Coda {
    match final_jamo {
        0 => Coda::None,
        1 | 2 | 3 | 9 | 24 => Coda::K,
        4 | 5 | 6 => Coda::N,
        7 | 19 | 20 | 22 | 23 | 25 | 27 => Coda::T,
        8 | 11 | 12 | 13 | 15 => Coda::L,
        10 | 16 => Coda::M,
        14 | 17 | 18 | 26 => Coda::P,
        21 => Coda::Ng,
        _ => Coda::None,
    }
}

fn single_liaison_onset(final_jamo: usize) -> Option<usize> {
    Some(match final_jamo {
        1 => 0,
        2 => 1,
        4 => 2,
        7 => 3,
        8 => 5,
        16 => 6,
        17 => 7,
        19 => 9,
        20 => 10,
        22 => 12,
        23 => 14,
        24 => 15,
        25 => 16,
        26 => 17,
        _ => return None,
    })
}

fn double_liaison_split(final_jamo: usize) -> Option<(usize, usize)> {
    Some(match final_jamo {
        3 => (1, 9),
        5 => (4, 12),
        9 => (8, 0),
        10 => (8, 6),
        11 => (8, 7),
        12 => (8, 9),
        13 => (8, 16),
        14 => (8, 17),
        18 => (17, 9),
        _ => return None,
    })
}

fn romanize_korean_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut word = Vec::new();

    for c in s.chars() {
        if is_hangul_syllable(c) {
            let idx = (c as u32 - 0xAC00) as usize;
            word.push(Syllable {
                onset: idx / (21 * 28),
                vowel: (idx / 28) % 21,
                final_jamo: idx % 28,
                liquid_onset: false,
                coda: Coda::None,
            });
            continue;
        }

        if !word.is_empty() {
            flush_korean_word(&mut word, &mut out);
        }

        if let Some(latin) = compat_jamo_to_latin(c) {
            out.push_str(latin);
        } else {
            out.push(c);
        }
    }

    if !word.is_empty() {
        flush_korean_word(&mut word, &mut out);
    }

    out
}

fn flush_korean_word(syls: &mut Vec<Syllable>, out: &mut String) {
    let len = syls.len();

    // Palatalization, h-deletion/aspiration, and liaison across adjacent syllables.
    for i in 0..len.saturating_sub(1) {
        let f = syls[i].final_jamo;
        let next_onset = syls[i + 1].onset;
        let next_vowel = syls[i + 1].vowel;

        if next_onset == 11 && next_vowel == 20 {
            match f {
                7 => {
                    syls[i].final_jamo = 0;
                    syls[i + 1].onset = 12;
                    continue;
                }
                25 => {
                    syls[i].final_jamo = 0;
                    syls[i + 1].onset = 14;
                    continue;
                }
                13 => {
                    syls[i].final_jamo = 8;
                    syls[i + 1].onset = 14;
                    continue;
                }
                _ => {}
            }
        }

        if next_onset == 11 {
            match f {
                27 => {
                    syls[i].final_jamo = 0;
                    continue;
                }
                6 => {
                    syls[i].final_jamo = 0;
                    syls[i + 1].onset = 2;
                    continue;
                }
                15 => {
                    syls[i].final_jamo = 0;
                    syls[i + 1].onset = 5;
                    continue;
                }
                _ => {}
            }
        }

        if matches!(f, 27 | 6 | 15) && matches!(next_onset, 0 | 3 | 7 | 12) {
            syls[i].final_jamo = match f {
                27 => 0,
                6 => 4,
                15 => 8,
                _ => unreachable!(),
            };
            syls[i + 1].onset = match next_onset {
                0 => 15,
                3 => 16,
                7 => 17,
                12 => 14,
                _ => unreachable!(),
            };
            continue;
        }

        if next_onset == 18 {
            let aspirated = match f {
                1 | 2 | 24 => Some((0, 15)),
                9 => Some((8, 15)),
                7 | 19 | 20 | 25 => Some((0, 16)),
                22 | 23 => Some((0, 14)),
                5 => Some((4, 14)),
                17 | 26 => Some((0, 17)),
                11 | 14 => Some((8, 17)),
                _ => None,
            };
            if let Some((new_final, new_onset)) = aspirated {
                syls[i].final_jamo = new_final;
                syls[i + 1].onset = new_onset;
                continue;
            }
        }

        // Final ng (21) never liaises onto the following vowel onset.
        if next_onset == 11 && f != 0 && f != 21 {
            if let Some(moved) = single_liaison_onset(f) {
                syls[i].final_jamo = 0;
                syls[i + 1].onset = moved;
            } else if let Some((kept, moved)) = double_liaison_split(f) {
                syls[i].final_jamo = kept;
                syls[i + 1].onset = moved;
            }
        }
    }

    for syl in syls.iter_mut() {
        syl.coda = neutralize_final(syl.final_jamo);
    }

    for i in 0..len.saturating_sub(1) {
        let coda = syls[i].coda;
        let next_onset = syls[i + 1].onset;

        if (coda == Coda::N && next_onset == 5) || (coda == Coda::L && next_onset == 2) {
            syls[i].coda = Coda::L;
            syls[i + 1].onset = 5;
            syls[i + 1].liquid_onset = true;
            continue;
        }

        if coda == Coda::L && next_onset == 5 {
            syls[i + 1].liquid_onset = true;
            continue;
        }

        if next_onset == 5 {
            match coda {
                Coda::M | Coda::Ng => syls[i + 1].onset = 2,
                Coda::K => {
                    syls[i].coda = Coda::Ng;
                    syls[i + 1].onset = 2;
                }
                Coda::P => {
                    syls[i].coda = Coda::M;
                    syls[i + 1].onset = 2;
                }
                Coda::T => {
                    syls[i].coda = Coda::N;
                    syls[i + 1].onset = 2;
                }
                _ => {}
            }
            continue;
        }

        if matches!(next_onset, 2 | 6) {
            syls[i].coda = match coda {
                Coda::K => Coda::Ng,
                Coda::T => Coda::N,
                Coda::P => Coda::M,
                other => other,
            };
        }
    }

    for syl in syls.iter() {
        if syl.onset == 5 && syl.liquid_onset {
            out.push('l');
        } else {
            out.push_str(ONSETS[syl.onset]);
        }
        out.push_str(VOWELS[syl.vowel]);
        let coda_str = match syl.coda {
            Coda::None => "",
            Coda::K => "k",
            Coda::N => "n",
            Coda::T => "t",
            Coda::L => "l",
            Coda::M => "m",
            Coda::P => "p",
            Coda::Ng => "ng",
        };
        out.push_str(coda_str);
    }

    syls.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> RomanizeLineInput {
        RomanizeLineInput {
            text: text.to_string(),
            background_text: None,
        }
    }

    #[test]
    fn korean_phonological_rules() {
        let cases = [
            ("사랑해", "saranghae"),
            ("있어", "isseo"),
            ("없어", "eopseo"),
            ("좋아", "joa"),
            ("많아", "mana"),
            ("싫어", "sireo"),
            ("같이", "gachi"),
            ("굳이", "guji"),
            ("합니다", "hamnida"),
            ("있는", "inneun"),
            ("한국말", "hangungmal"),
            ("몰라", "molla"),
            ("신라", "silla"),
            ("설날", "seollal"),
            ("축하", "chuka"),
            ("못해", "motae"),
            ("좋다", "jota"),
            ("많다", "manta"),
            ("싫다", "silta"),
            ("사랑해 I love you", "saranghae I love you"),
        ];

        for (input, expected) in cases {
            assert_eq!(
                romanize_korean_text(input),
                expected,
                "failed for Korean input {input}"
            );
        }
    }

    #[test]
    fn japanese_hepburn_and_kanji_only_line() {
        let res = romanize_lyrics(&[
            line("東京へ行きました"),
            line("君の名は"),
            line("運命"),
        ]);
        assert!(!res.has_korean);
        assert!(res.has_japanese);
        assert_eq!(res.lines[0].text.as_deref(), Some("tōkyō e ikimashita"));
        assert_eq!(res.lines[1].text.as_deref(), Some("kimi no na wa"));
        assert_eq!(res.lines[2].text.as_deref(), Some("unmei"));
    }

    #[test]
    fn chinese_and_english_are_not_detected() {
        let zh = romanize_lyrics(&[
            line("我爱你"),
            line("月亮代表我的心"),
            line("泰勒・斯威夫特"),
        ]);
        assert!(!zh.has_korean);
        assert!(!zh.has_japanese);
        assert!(zh.lines.iter().all(|l| l.text.is_none()));

        let en = romanize_lyrics(&[line("Hello world")]);
        assert!(!en.has_korean);
        assert!(!en.has_japanese);
        assert_eq!(en.lines[0].text, None);
    }

    #[test]
    fn skips_pure_english_refrain_inside_korean_song() {
        let res = romanize_lyrics(&[line("사랑해"), line("Oh baby yeah")]);
        assert!(res.has_korean);
        assert!(!res.has_japanese);
        assert_eq!(res.lines[0].text.as_deref(), Some("saranghae"));
        assert_eq!(res.lines[1].text, None);
    }

    #[test]
    fn mixed_korean_and_japanese_line() {
        let res = romanize_lyrics(&[line("안녕 こんにちは")]);
        assert!(res.has_korean);
        assert!(res.has_japanese);
        assert_eq!(res.lines[0].text.as_deref(), Some("annyeong konnichiwa"));
    }
}
