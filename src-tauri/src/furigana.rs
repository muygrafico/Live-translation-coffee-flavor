//! Furigana: the hiragana readings of the kanji in a line of Japanese, for the original-speech
//! line shown under a translation. Tokenised on this computer with an embedded IPADIC
//! dictionary; nothing is sent anywhere.

use std::borrow::Cow;
use std::sync::OnceLock;

use lindera::dictionary::load_dictionary;
use lindera::mode::Mode;
use lindera::segmenter::Segmenter;
use serde::Serialize;

/// One run of the line: its text, and how to read it when it holds kanji.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RubySeg {
    pub base: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reading: Option<String>,
}

/// IPADIC's details: part of speech ×4, conjugation type and form, base form, then the reading
/// in katakana.
const READING_FIELD: usize = 7;

fn segmenter() -> Option<&'static Segmenter> {
    static SEGMENTER: OnceLock<Option<Segmenter>> = OnceLock::new();
    SEGMENTER
        .get_or_init(|| {
            let dictionary = load_dictionary("embedded://ipadic")
                .map_err(|error| tracing::warn!(%error, "furigana dictionary did not load"))
                .ok()?;
            Some(Segmenter::new(Mode::Normal, dictionary, None))
        })
        .as_ref()
}

/// Load the dictionary now, off the path of the first caption.
pub fn warm_up() {
    let _ = segmenter();
}

fn is_kana(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{309F}' | '\u{30A0}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}')
}

fn is_kanji(c: char) -> bool {
    matches!(c, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '々' | '〆')
}

/// Whether the text is Japanese: it holds kana, which Chinese does not.
pub fn is_japanese(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c, '\u{3041}'..='\u{3096}' | '\u{30A1}'..='\u{30FA}'))
}

fn to_hiragana(katakana: &str) -> String {
    katakana
        .chars()
        .map(|c| match c {
            '\u{30A1}'..='\u{30F6}' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            other => other,
        })
        .collect()
}

/// Split `text` into runs, with a hiragana reading on each run that holds kanji. Text that is
/// not Japanese, or that cannot be tokenised, gives `None`, and is shown as it is.
pub fn annotate(text: &str) -> Option<Vec<RubySeg>> {
    if !is_japanese(text) {
        return None;
    }
    let segmenter = segmenter()?;
    let tokens = segmenter
        .segment(Cow::Borrowed(text))
        .map_err(|error| tracing::warn!(%error, "furigana segmentation failed"))
        .ok()?;
    let mut runs = Vec::with_capacity(tokens.len());
    for mut token in tokens {
        let base = token.surface.to_string();
        let reading = if base.chars().any(is_kanji) {
            token
                .details()
                .get(READING_FIELD)
                .map(|r| to_hiragana(r))
                .filter(|r| !r.is_empty() && r != "*" && r.chars().all(is_kana))
        } else {
            None
        };
        runs.push(RubySeg { base, reading });
    }
    Some(runs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading_of<'a>(runs: &'a [RubySeg], base: &str) -> Option<&'a str> {
        runs.iter()
            .find(|r| r.base == base)
            .and_then(|r| r.reading.as_deref())
    }

    #[test]
    fn kanji_get_hiragana_readings_and_kana_are_left_alone() {
        let runs = annotate("今日は天気がいい").unwrap();
        assert_eq!(reading_of(&runs, "今日"), Some("きょう"));
        assert_eq!(reading_of(&runs, "天気"), Some("てんき"));
        assert!(
            runs.iter()
                .find(|r| r.base == "は")
                .unwrap()
                .reading
                .is_none()
        );
        assert_eq!(
            runs.iter().map(|r| r.base.as_str()).collect::<String>(),
            "今日は天気がいい"
        );
    }

    #[test]
    fn other_languages_are_not_annotated() {
        assert!(annotate("Hello, world").is_none());
        assert!(annotate("今天天气很好").is_none());
        assert!(annotate("").is_none());
    }

    #[test]
    fn katakana_becomes_hiragana() {
        assert_eq!(to_hiragana("キョウ"), "きょう");
    }
}
