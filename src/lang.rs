//! Which way round to translate.
//!
//! The app does not ask: it looks at the text. Mostly Chinese characters go to
//! English, anything else goes to Chinese. A pair given by hand wins over
//! both, for when the guess would be wrong.

/// A translation pair and the two letters the panel shows for it.
pub fn direction(text: &str, forced: Option<&str>) -> (&'static str, &'static str) {
    if let Some(pair) = forced {
        return match pair {
            "en_zh" => ("en_zh", "ZH"),
            _ => ("zh_en", "EN"),
        };
    }

    let mut han = 0usize;
    let mut latin = 0usize;
    for c in text.chars() {
        if matches!(c as u32, 0x3400..=0x9FFF | 0xF900..=0xFAFF) {
            han += 1;
        } else if c.is_ascii_alphabetic() {
            latin += 1;
        }
    }

    if han > 0 && han >= latin {
        ("zh_en", "EN")
    } else {
        ("en_zh", "ZH")
    }
}

/// The pair for two ends named by the window's language boxes.
pub fn pair_between(from: &str, to: &str) -> Option<&'static str> {
    match (from, to) {
        ("Chinese", "English") => Some("zh_en"),
        ("English", "Chinese") => Some("en_zh"),
        _ => None,
    }
}

/// The two ends of a pair, so the boxes can show the pair in use.
pub fn ends(pair: &str) -> (&'static str, &'static str) {
    match pair {
        "en_zh" => ("English", "Chinese"),
        _ => ("Chinese", "English"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chinese_goes_to_english() {
        assert_eq!(direction("这个村子里已经没有人了。", None), ("zh_en", "EN"));
    }

    #[test]
    fn english_goes_to_chinese() {
        assert_eq!(
            direction("The guard is asleep.", None),
            ("en_zh", "ZH")
        );
    }

    #[test]
    fn a_forced_pair_wins() {
        assert_eq!(direction("这个村子", Some("en_zh")), ("en_zh", "ZH"));
        assert_eq!(direction("hello", Some("zh_en")), ("zh_en", "EN"));
    }

    #[test]
    fn boxes_make_a_pair_only_when_the_ends_differ() {
        assert_eq!(pair_between("Chinese", "English"), Some("zh_en"));
        assert_eq!(pair_between("English", "Chinese"), Some("en_zh"));
        assert_eq!(pair_between("Chinese", "Chinese"), None);
    }

    #[test]
    fn a_pair_reads_back_as_its_ends() {
        assert_eq!(ends("zh_en"), ("Chinese", "English"));
        assert_eq!(ends("en_zh"), ("English", "Chinese"));
    }
}
