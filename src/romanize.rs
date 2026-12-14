//! Romanize CJK and other non-Latin lyrics so they render with any font.
//!
//! Chinese -> pinyin with tone marks.
//! Japanese -> Hepburn romaji (kana + kanji via the ib-romaji JMdict index).
//! Everything else non-Latin -> deunicode transliteration.

use pinyin::ToPinyin;

fn is_han(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF)
}

fn is_kana(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x31F0..=0x31FF)
}

fn is_latin(c: char) -> bool {
    let u = c as u32;
    u <= 0x024F || (0x1E00..=0x1EFF).contains(&u) || (0x2000..=0x206F).contains(&u)
}

fn tidy(s: String) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            space = true;
            continue;
        }
        if space && !out.is_empty() && !out.ends_with('-') {
            out.push(' ');
        }
        space = false;
        out.push(c);
    }
    out.trim().to_string()
}

fn chinese(text: &str) -> String {
    let mut out = String::new();
    for (ch, py) in text.chars().zip(text.to_pinyin()) {
        match py {
            Some(p) => {
                if out.chars().last().map(|c| c.is_alphanumeric()).unwrap_or(false) {
                    out.push(' ');
                }
                out.push_str(p.with_tone());
            }
            None => match ch {
                '，' | '、' => out.push_str(", "),
                '。' => out.push_str(". "),
                '！' => out.push_str("! "),
                '？' => out.push_str("? "),
                '；' => out.push_str("; "),
                '：' => out.push_str(": "),
                _ => out.push(ch),
            },
        }
    }
    tidy(out)
}

fn japanese(text: &str) -> String {
    static ROMANIZER: std::sync::OnceLock<Option<sabiyomi::Sabiyomi>> = std::sync::OnceLock::new();
    let romanizer = ROMANIZER.get_or_init(|| sabiyomi::Sabiyomi::new().ok());
    if let Some(r) = romanizer {
        let opts = sabiyomi::Options {
            to: sabiyomi::Target::Romaji,
            mode: sabiyomi::Mode::Spaced,
            ..Default::default()
        };
        if let Ok(out) = r.convert(text, &opts) {
            return tidy(out);
        }
    }
    text.to_string()
}

pub fn has_cjk(s: &str) -> bool {
    s.chars().any(|c| is_han(c) || is_kana(c))
}

/// Returns a Latin-script version of `text`, or the original when it is already Latin.
pub fn romanize(text: &str) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    let has_kana = text.chars().any(is_kana);
    let has_han = text.chars().any(is_han);
    if has_kana {
        return japanese(text);
    }
    if has_han {
        return chinese(text);
    }
    let foreign = text
        .chars()
        .any(|c| !c.is_ascii() && !is_latin(c) && !c.is_whitespace() && !c.is_ascii_punctuation());
    if foreign {
        return tidy(deunicode::deunicode(text));
    }
    text.to_string()
}
