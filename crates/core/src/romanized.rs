//! Japanese titles in Latin letters, for those who can't read them.
//!
//! AniList knows how a title is read. Where it doesn't help, only katakana can
//! be converted (Hepburn): kanji have several readings, and hiragana titles
//! are sentences whose words nobody marked.

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

fn is_japanese(c: char) -> bool {
    // Hiragana, katakana (also the narrow ones) and kanji.
    matches!(c, '\u{3041}'..='\u{30ff}' | '\u{31f0}'..='\u{31ff}' | '\u{ff66}'..='\u{ff9f}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '々')
}

fn is_kana(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{3096}' | '\u{30a1}'..='\u{30fa}' | '\u{ff66}'..='\u{ff9d}')
}

/// Only the letters and digits, so that "ONE PIECE" and "One Piece!" or
/// "Sākuru" and "Sakuru" are the same.
fn plain(title: &str) -> String {
    title.nfkd().filter(|c| !is_combining_mark(*c) && c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn same(a: &str, b: &str) -> bool {
    a == b || (!plain(a).is_empty() && plain(a) == plain(b))
}

fn syllable(kana: char) -> Option<&'static str> {
    Some(match kana {
        'ア' | 'ァ' => "a", 'イ' | 'ィ' => "i", 'ウ' | 'ゥ' => "u", 'エ' | 'ェ' => "e", 'オ' | 'ォ' | 'ヲ' => "o",
        'カ' => "ka", 'キ' => "ki", 'ク' => "ku", 'ケ' => "ke", 'コ' => "ko",
        'ガ' => "ga", 'ギ' => "gi", 'グ' => "gu", 'ゲ' => "ge", 'ゴ' => "go",
        'サ' => "sa", 'シ' => "shi", 'ス' => "su", 'セ' => "se", 'ソ' => "so",
        'ザ' => "za", 'ジ' | 'ヂ' => "ji", 'ズ' | 'ヅ' => "zu", 'ゼ' => "ze", 'ゾ' => "zo",
        'タ' => "ta", 'チ' => "chi", 'ツ' => "tsu", 'テ' => "te", 'ト' => "to",
        'ダ' => "da", 'デ' => "de", 'ド' => "do",
        'ナ' => "na", 'ニ' => "ni", 'ヌ' => "nu", 'ネ' => "ne", 'ノ' => "no",
        'ハ' => "ha", 'ヒ' => "hi", 'フ' => "fu", 'ヘ' => "he", 'ホ' => "ho",
        'バ' => "ba", 'ビ' => "bi", 'ブ' => "bu", 'ベ' => "be", 'ボ' => "bo",
        'パ' => "pa", 'ピ' => "pi", 'プ' => "pu", 'ペ' => "pe", 'ポ' => "po",
        'マ' => "ma", 'ミ' => "mi", 'ム' => "mu", 'メ' => "me", 'モ' => "mo",
        'ヤ' => "ya", 'ユ' => "yu", 'ヨ' => "yo",
        'ラ' => "ra", 'リ' => "ri", 'ル' => "ru", 'レ' => "re", 'ロ' => "ro",
        'ワ' => "wa", 'ン' => "n", 'ヴ' => "vu",
        _ => return None,
    })
}

/// Two that are read as one: "シャ" is "sha", "ティ" is "ti".
fn joined(kana: char, small: char) -> Option<String> {
    let vowel = match small {
        'ャ' | 'ァ' => 'a',
        'ィ' => 'i',
        'ュ' | 'ゥ' => 'u',
        'ェ' => 'e',
        'ョ' | 'ォ' => 'o',
        _ => return None,
    };
    let start = match (kana, small) {
        ('シ', 'ャ' | 'ュ' | 'ェ' | 'ョ') => "sh",
        ('チ', 'ャ' | 'ュ' | 'ェ' | 'ョ') => "ch",
        ('ジ' | 'ヂ', 'ャ' | 'ュ' | 'ェ' | 'ョ') => "j",
        ('キ', 'ャ' | 'ュ' | 'ェ' | 'ョ') => "ky",
        ('ギ', 'ャ' | 'ュ' | 'ェ' | 'ョ') => "gy",
        ('ニ', 'ャ' | 'ュ' | 'ェ' | 'ョ') => "ny",
        ('ヒ', 'ャ' | 'ュ' | 'ェ' | 'ョ') => "hy",
        ('ビ', 'ャ' | 'ュ' | 'ェ' | 'ョ') => "by",
        ('ピ', 'ャ' | 'ュ' | 'ェ' | 'ョ') => "py",
        ('ミ', 'ャ' | 'ュ' | 'ェ' | 'ョ') => "my",
        ('リ', 'ャ' | 'ュ' | 'ェ' | 'ョ') => "ry",
        ('フ', 'ァ' | 'ィ' | 'ェ' | 'ォ') => "f",
        ('フ', 'ャ' | 'ュ' | 'ョ') => "fy",
        ('ヴ', 'ァ' | 'ィ' | 'ェ' | 'ォ') => "v",
        ('ヴ', 'ャ' | 'ュ' | 'ョ') => "vy",
        ('ツ', 'ァ' | 'ィ' | 'ェ' | 'ォ') => "ts",
        ('テ', 'ィ') | ('ト', 'ゥ') => "t",
        ('デ', 'ィ') | ('ド', 'ゥ') => "d",
        ('テ', 'ュ') => "ty",
        ('デ', 'ュ') => "dy",
        ('ウ', 'ィ' | 'ェ' | 'ォ') => "w",
        ('ク', 'ァ' | 'ィ' | 'ェ' | 'ォ') => "kw",
        ('グ', 'ァ' | 'ィ' | 'ェ' | 'ォ') => "gw",
        ('イ', 'ェ') => "y",
        _ => return None,
    };
    Some(format!("{start}{vowel}"))
}

/// "スピリットサークル" -> "Supirittosākuru". Nothing for a title without
/// katakana, or with anything else that has to be read.
fn of_katakana(title: &str) -> Option<String> {
    let text: Vec<char> = title.nfkc().collect();
    if !text.iter().any(|c| is_kana(*c)) {
        return None;
    }
    let mut out = String::new();
    // A small "ッ" doubles the consonant after it.
    let mut double = false;
    let mut after_kana = false;
    let mut i = 0;
    while let Some(&c) = text.get(i) {
        i += 1;
        if c == 'ッ' {
            double = true;
            continue;
        }
        if c == 'ー' {
            double = false;
            let long = match out.chars().last()?.to_ascii_lowercase() {
                'a' | 'i' | 'u' | 'e' | 'o' => '\u{304}',
                // Drawn out further: "アーー".
                '\u{304}' => continue,
                _ => return None,
            };
            out.push(long);
            continue;
        }
        let next = text.get(i).copied();
        let pair = next.and_then(|n| joined(c, n));
        i += usize::from(pair.is_some());
        let Some(mut read) = pair.or_else(|| syllable(c).map(str::to_owned)) else {
            // Not katakana: a space, a sign, or Latin letters as they are.
            if is_japanese(c) && c != '・' || c.is_alphabetic() && !c.is_ascii() && c.nfd().next().is_none_or(|b| !b.is_ascii()) {
                return None;
            }
            if after_kana && c.is_alphanumeric() {
                out.push(' ');
            }
            out.push(if c == '・' { ' ' } else { c });
            (double, after_kana) = (false, false);
            continue;
        };
        if double && !read.starts_with(['a', 'i', 'u', 'e', 'o', 'n']) {
            read.insert(0, if read.starts_with("ch") { 't' } else { read.as_bytes()[0].into() });
        }
        double = false;
        if c == 'ン' && next.is_some_and(|n| "アイウエオヤユヨ".contains(n)) {
            read.push('\'');
        }
        if !after_kana {
            if out.chars().last().is_some_and(char::is_alphanumeric) {
                out.push(' ');
            }
            read[..1].make_ascii_uppercase();
        }
        out.push_str(&read);
        after_kana = true;
    }
    Some(out.nfc().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" "))
}

/// `original`, and below it how it is read, unless the page's `title` says so
/// already.
pub fn with_reading(original: &str, title: &str) -> String {
    match of_katakana(original).filter(|r| !same(r, title)) {
        Some(read) => format!("{original}\n{read}"),
        None => original.to_owned(),
    }
}

/// The name with kana in it: of an anime, the Japanese one.
pub fn japanese<'a>(names: &[&'a str]) -> Option<&'a str> {
    names.iter().copied().find(|n| n.chars().any(is_kana))
}

/// What else a title is called, at most `most` names. The one in its own
/// language comes first if it can be put in Latin letters, which are below
/// it. `original`: that one. `romaji`: how it is read, if the service knows.
pub fn other_titles(title: &str, others: &[&str], original: Option<&str>, romaji: Option<&str>, most: usize) -> String {
    let mut names: Vec<&str> = Vec::new();
    for name in others.iter().copied().filter(|n| !n.trim().is_empty() && !same(n, title)) {
        if !names.iter().any(|n| same(n, name)) {
            names.push(name);
        }
    }
    let original = original.filter(|o| names.contains(o));
    let read = original.and_then(|o| {
        let known = romaji.filter(|r| !r.trim().is_empty() && !same(r, o)).map(str::to_owned);
        Some((o, known.filter(|r| !same(r, title)).or_else(|| of_katakana(o).filter(|r| !same(r, title)))?))
    });
    let Some((original, read)) = read else { return names.into_iter().take(most).collect::<Vec<_>>().join(" · ") };
    let rest = names.into_iter().filter(|n| *n != original && !same(n, &read)).take(most.saturating_sub(2));
    let below: Vec<&str> = std::iter::once(read.as_str()).chain(rest).collect();
    format!("{original}\n{}", below.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn katakana_in_latin_letters() {
        for (title, read) in [
            ("スピリットサークル", "Supirittosākuru"),
            ("カウボーイビバップ", "Kaubōibibappu"),
            ("マッチ", "Matchi"),
            ("シャングリラ・フロンティア", "Shangurira Furontia"),
            ("ヴァイオレット・エヴァーガーデン", "Vaioretto Evāgāden"),
            ("チェンソーマン", "Chensōman"),
            ("デュエル", "Dyueru"),
            ("シンエヴァ", "Shin'eva"),
            ("ｽﾊﾟｲ", "Supai"),
            ("TVアニメ2", "TV Anime 2"),
            ("アーー!", "Ā!"),
            ("エッ", "E"),
        ] {
            assert_eq!(of_katakana(title).as_deref(), Some(read), "{title}");
        }
    }

    /// Kanji, hiragana, Korean, and what isn't a word.
    #[test]
    fn nothing_is_guessed() {
        for title in ["鬼滅の刃", "ひぐらしのなくころに", "ゴールデンカムイ 最終章", "진격의 거인", "SPY×FAMILY", "", "ー", "ャ", "ンー", "・"] {
            assert_eq!(of_katakana(title), None, "{title}");
        }
    }

    #[test]
    fn reading_goes_below_the_original() {
        // AniList's own reading is the title already.
        let circle = "スピリットサークル";
        let all = ["Spirit Circle", "Spirit Circle", circle];
        assert_eq!(other_titles("Spirit Circle", &all, Some(circle), Some("Spirit Circle"), 4), "スピリットサークル\nSupirittosākuru");
        let slayer = ["Kimetsu no Yaiba", "Demon Slayer", "鬼滅の刃"];
        assert_eq!(other_titles("Demon Slayer", &slayer, Some("鬼滅の刃"), Some("Kimetsu no Yaiba"), 4), "鬼滅の刃\nKimetsu no Yaiba");
        // The title is how it's read.
        assert_eq!(other_titles("Kimetsu no Yaiba", &slayer, Some("鬼滅の刃"), Some("Kimetsu no Yaiba"), 4), "Demon Slayer · 鬼滅の刃");
        // The title is the original.
        assert_eq!(other_titles("鬼滅の刃", &slayer, Some("鬼滅の刃"), Some("Kimetsu no Yaiba"), 4), "Kimetsu no Yaiba · Demon Slayer");
        assert_eq!(other_titles("Naruto", &["Ninja", "ナルト"], Some("ナルト"), None, 4), "Ninja · ナルト");
        let many = ["A", "B", "C", "D", circle];
        assert_eq!(other_titles("Circle", &many, japanese(&many), None, 4), "スピリットサークル\nSupirittosākuru · A · B");
        // A film from elsewhere has a Japanese name too.
        assert_eq!(other_titles("Circle", &many, None, None, 5), "A · B · C · D · スピリットサークル");
        assert_eq!(other_titles("X", &[], None, None, 4), "");
    }

    #[test]
    fn original_title_of_a_file() {
        assert_eq!(with_reading("パプリカ", "Paprika"), "パプリカ\nPapurika");
        assert_eq!(with_reading("ナルト", "NARUTO"), "ナルト");
        assert_eq!(with_reading("Amélie", "Amelie"), "Amélie");
    }

    proptest! {
        #[test]
        fn any_title_is_read_or_left(title in "[ァ-ヿｦ-ﾟぁ-んa-z0-9 ・亜é!]{0,12}") {
            if let Some(read) = of_katakana(&title) {
                prop_assert!(!read.chars().any(is_japanese), "{} -> {}", title, read);
            }
        }
    }
}
