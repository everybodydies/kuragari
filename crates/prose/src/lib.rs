//! Descriptions as plain text. AniList writes them in HTML, and Jellyfin's
//! plugins, Simkl and others pass on what they got from such a place, now and
//! then with the tags themselves escaped. The clients of all services read their
//! descriptions through here, so the apps never see any of it.

use std::borrow::Cow;

use serde::{Deserialize, Deserializer};

/// The tags that are taken out. Anything else in angle brackets may be a name,
/// such as `<Infinite Dendrogram>`, and stays.
#[rustfmt::skip]
const TAGS: &[&str] = &[
    "a", "abbr", "b", "big", "blockquote", "br", "center", "cite", "code", "dd", "del", "div", "dl", "dt", "em", "font", "h1", "h2", "h3", "h4",
    "h5", "h6", "hr", "i", "iframe", "img", "ins", "li", "mark", "ol", "p", "pre", "q", "s", "small", "span", "strike", "strong", "sub", "sup",
    "table", "tbody", "td", "th", "thead", "tr", "tt", "u", "ul",
];

/// How often text is unescaped at most: `&amp;lt;i&amp;gt;` takes two rounds.
const ROUNDS: usize = 3;

/// `text` without tags and with its entities as characters. Breaks and
/// paragraphs become lines, with never more than one blank line between them.
/// Text that holds no HTML stays as it is.
pub fn plain(text: &str) -> String {
    let mut plain = without_tags(text);
    for _ in 0..ROUNDS {
        // After the tags: a `&gt;` in an attribute doesn't end its tag.
        let next = without_tags(&html_escape::decode_html_entities(&plain)).into_owned();
        if next == plain {
            break;
        }
        plain = Cow::Owned(next);
    }
    if plain == text { text.to_owned() } else { tidy(&plain) }
}

fn without_tags(text: &str) -> Cow<'_, str> {
    if !text.contains('<') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some((_, after)) = rest.strip_prefix("<!--").and_then(|r| r.split_once("-->")) {
            rest = after;
            continue;
        }
        let Some((name, after)) = tag(rest) else {
            out.push('<');
            rest = &rest[1..];
            continue;
        };
        rest = after;
        match name.as_str() {
            "br" => {
                out.push('\n');
                // The same break again, for whoever reads the source.
                rest = rest.strip_prefix("\r\n").or(rest.strip_prefix('\n')).unwrap_or(rest);
            }
            "p" | "blockquote" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "hr" | "ul" | "ol" | "table" => out.push_str("\n\n"),
            "div" | "li" | "tr" | "dt" | "dd" => out.push('\n'),
            "td" | "th" => out.push(' '),
            _ => {}
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// The name of the tag that `text` starts with, and what follows it.
fn tag(text: &str) -> Option<(String, &str)> {
    let text = text.strip_prefix('<')?;
    let text = text.strip_prefix('/').unwrap_or(text);
    let (name, mut rest) = text.split_at(text.find(|c: char| !c.is_ascii_alphanumeric())?);
    let name = name.to_ascii_lowercase();
    if !TAGS.contains(&name.as_str()) {
        return None;
    }
    loop {
        let next = rest.trim_start();
        let next = next.strip_prefix('/').unwrap_or(next).trim_start();
        if let Some(after) = next.strip_prefix('>') {
            return Some((name, after));
        }
        // An attribute stands apart, and has a value: `<I am a Hero>` isn't an `<i>`.
        if next.len() == rest.len() {
            return None;
        }
        let (attribute, after) = next.split_at(next.find(|c: char| !(c.is_ascii_alphanumeric() || "-_:".contains(c)))?);
        if attribute.is_empty() {
            return None;
        }
        rest = match after.trim_start().strip_prefix('=').map(str::trim_start) {
            Some(value) => match value.chars().next()? {
                quote @ ('"' | '\'') => value[1..].split_once(quote)?.1,
                _ => &value[value.find(|c: char| c.is_whitespace() || c == '>')?..],
            },
            None if matches!(name.as_str(), "br" | "hr") => after,
            None => return None,
        };
    }
}

/// Lines trimmed, and never more than one blank line between them.
pub fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blank = false;
    // A non-breaking space is one to `trim` too, but would keep a line from wrapping.
    for line in text.replace('\u{a0}', " ").lines().map(str::trim) {
        if line.is_empty() {
            blank = true;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank { "\n\n" } else { "\n" });
        }
        blank = false;
        out.push_str(line);
    }
    out
}

/// For serde's `deserialize_with`: a description that may be `null`.
pub fn optional<'de, D: Deserializer<'de>>(de: D) -> Result<Option<String>, D::Error> {
    Ok(Option::<String>::deserialize(de)?.map(|t| plain(&t)))
}

/// The same for several, such as taglines.
pub fn several<'de, D: Deserializer<'de>>(de: D) -> Result<Vec<String>, D::Error> {
    Ok(Option::<Vec<String>>::deserialize(de)?.unwrap_or_default().iter().map(|t| plain(t)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn html_becomes_plain_text() {
        for (html, text) in [
            ("Tabata Yuuki.<br>Asta and Yuno", "Tabata Yuuki.\nAsta and Yuno"),
            ("One.<br/>Two.<BR />Three.<br>\nFour.<br>\r\nFive.", "One.\nTwo.\nThree.\nFour.\nFive."),
            ("One.<br><br>\nTwo.<br>\n<br>\n<br>Three.", "One.\n\nTwo.\n\nThree."),
            ("<p>One.</p><p class=\"x\">Two.</p>", "One.\n\nTwo."),
            ("<ul><li>One</li><li>Two</li></ul>", "One\n\nTwo"),
            ("A <i>quiet</i> <b>town</b>, <a href=\"https://x.y/?a=1\">here</a>.", "A quiet town, here."),
            ("Tom &amp; Jerry &#039;meet&#039; at the caf&eacute;&nbsp;&hellip; &#x2014;", "Tom & Jerry 'meet' at the café … —"),
            ("&lt;i&gt;Gold&lt;/i&gt;&lt;br /&gt;Silver", "Gold\nSilver"),
            ("&amp;lt;i&amp;gt;Gold&amp;lt;/i&amp;gt; &amp;amp; silver", "Gold & silver"),
            ("一<br>二", "一\n二"),
            ("a<br / >b<br clear>c<br clear=all>d<!-- <b> -->e", "a\nb\nc\nde"),
            ("<h5>T</h5>x<table><tr><td>c</td><td>d</td></tr></table><del>e</del>", "T\n\nx\n\nc  d\n\ne"),
            ("<a title=\"1 &gt; 2\" href='u>v' rel=x>k</a>", "k"),
        ] {
            assert_eq!(plain(html), text, "{html}");
        }
    }

    #[test]
    fn what_only_looks_like_html_stays() {
        for text in [
            "",
            "1 < 2 & 3 > 2; AT&T, R&B; <3",
            "He plays <Infinite Dendrogram> and reads <I am a Hero>.",
            "Cut off <br",
            "if a<b and c=1, d>e, or a<b, c>d, or <a href=\"x>y",
            "  Two\n\n\nlines, left as the server has them. ",
        ] {
            assert_eq!(plain(text), text);
        }
    }

    proptest! {
        /// Kept descriptions are read again.
        #[test]
        fn a_second_time_changes_nothing(text in "([a-z/\n é]|<br>|</?i>|<p>|&lt;3|&nbsp;|&eacute;|&lt;b&gt;){0,12}") {
            let once = plain(&text);
            prop_assert_eq!(plain(&once), once);
        }

        #[test]
        fn any_text_can_be_read(text in "[<>/&;=\"' \na-cé一]{0,40}") {
            plain(&text);
        }
    }
}
