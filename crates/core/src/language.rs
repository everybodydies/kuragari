//! Language codes, as videos and servers write them.

/// Whether two codes mean one language: "ja" and "jpn", "ger" and "deu",
/// "pt-BR" and "por".
pub fn same_language(a: &str, b: &str) -> bool {
    let plain = |code: &str| code.trim().split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
    let (a, b) = (plain(a), plain(b));
    a == b || LANG_CODES.iter().any(|codes| [&a, &b].iter().all(|c| codes.split(' ').any(|code| code == c.as_str())))
}

/// Every code for the language `code` stands for, for mpv, which may not know
/// that they are the same: "ja" is "ja,jpn".
pub fn all_codes(code: &str) -> String {
    let code = code.trim().to_ascii_lowercase();
    let codes = LANG_CODES.iter().find(|codes| codes.split(' ').any(|c| c == code));
    codes.map_or(code, |codes| codes.replace(' ', ","))
}

/// The languages in a list of codes, each by its shortest code and once:
/// "ja,jpn,en" is "ja" and "en".
pub fn languages(codes: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for code in codes.split(',').map(str::trim).filter(|c| !c.is_empty()) {
        let all = all_codes(code);
        let shortest = all.split(',').next().unwrap_or_default().to_string();
        if !found.contains(&shortest) {
            found.push(shortest);
        }
    }
    found
}

/// The codes of each language with a two-letter one: ISO 639-1, 639-2 and,
/// where it differs, the older bibliographic code.
const LANG_CODES: &[&str] = &[
    "aa aar", "ab abk", "ae ave", "af afr", "ak aka", "am amh", "an arg", "ar ara", "as asm", "av ava",
    "ay aym", "az aze", "ba bak", "be bel", "bg bul", "bi bis", "bm bam", "bn ben", "bo bod tib", "br bre",
    "bs bos", "ca cat", "ce che", "ch cha", "co cos", "cr cre", "cs ces cze", "cu chu", "cv chv",
    "cy cym wel", "da dan", "de deu ger", "dv div", "dz dzo", "ee ewe", "el ell gre", "en eng", "eo epo",
    "es spa", "et est", "eu eus baq", "fa fas per", "ff ful", "fi fin", "fj fij", "fo fao", "fr fra fre",
    "fy fry", "ga gle", "gd gla", "gl glg", "gn grn", "gu guj", "gv glv", "ha hau", "he heb", "hi hin",
    "ho hmo", "hr hrv", "ht hat", "hu hun", "hy hye arm", "hz her", "ia ina", "id ind", "ie ile", "ig ibo",
    "ii iii", "ik ipk", "io ido", "is isl ice", "it ita", "iu iku", "ja jpn", "jv jav", "ka kat geo",
    "kg kon", "ki kik", "kj kua", "kk kaz", "kl kal", "km khm", "kn kan", "ko kor", "kr kau", "ks kas",
    "ku kur", "kv kom", "kw cor", "ky kir", "la lat", "lb ltz", "lg lug", "li lim", "ln lin", "lo lao",
    "lt lit", "lu lub", "lv lav", "mg mlg", "mh mah", "mi mri mao", "mk mkd mac", "ml mal", "mn mon",
    "mr mar", "ms msa may", "mt mlt", "my mya bur", "na nau", "nb nob", "nd nde", "ne nep", "ng ndo",
    "nl nld dut", "nn nno", "no nor", "nr nbl", "nv nav", "ny nya", "oc oci", "oj oji", "om orm", "or ori",
    "os oss", "pa pan", "pi pli", "pl pol", "ps pus", "pt por", "qu que", "rm roh", "rn run", "ro ron rum",
    "ru rus", "rw kin", "sa san", "sc srd", "sd snd", "se sme", "sg sag", "si sin", "sk slk slo", "sl slv",
    "sm smo", "sn sna", "so som", "sq sqi alb", "sr srp", "ss ssw", "st sot", "su sun", "sv swe", "sw swa",
    "ta tam", "te tel", "tg tgk", "th tha", "ti tir", "tk tuk", "tl tgl", "tn tsn", "to ton", "tr tur",
    "ts tso", "tt tat", "tw twi", "ty tah", "ug uig", "uk ukr", "ur urd", "uz uzb", "ve ven", "vi vie",
    "vo vol", "wa wln", "wo wol", "xh xho", "yi yid", "yo yor", "za zha", "zh zho chi", "zu zul",
];

#[cfg(test)]
mod tests {
    #[test]
    fn one_language_has_several_codes() {
        use super::same_language;
        assert!(same_language("ja", "jpn") && same_language("ger", "deu") && same_language("bul", "BG"));
        assert!(same_language("pt-BR", "por") && same_language("fil", "fil"));
        assert_eq!((super::all_codes("JA").as_str(), super::all_codes("fil").as_str()), ("ja,jpn", "fil"));
        assert_eq!(super::languages(" jpn,ja, EN ,,fil"), ["ja", "en", "fil"]);
        assert!(!same_language("en", "jpn") && !same_language("", "eng") && !same_language("xx", "yy"));
    }
}
