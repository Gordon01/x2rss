/// Converts an HTML fragment to plain text: drops tags, decodes common entities, collapses whitespace.
pub(crate) fn strip_html(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut tag: Option<String> = None;
    for c in html.chars() {
        match (&mut tag, c) {
            (None, '<') => tag = Some(String::new()),
            (None, c) => out.push(c),
            (Some(t), '>') => {
                if is_block_tag(t) {
                    out.push(' ');
                }
                tag = None;
            }
            (Some(t), c) => t.push(c),
        }
    }
    collapse_whitespace(&decode_entities(&out))
}

fn is_block_tag(tag: &str) -> bool {
    let name: String = tag
        .trim_start_matches('/')
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    matches!(
        name.as_str(),
        "p" | "br"
            | "div"
            | "li"
            | "ul"
            | "ol"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "tr"
            | "td"
            | "blockquote"
            | "pre"
            | "hr"
    )
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest
            .char_indices()
            .take(12)
            .find_map(|(i, c)| (c == ';').then_some(i))
        else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let decoded = match &rest[1..end] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            e if e.starts_with("#x") || e.starts_with("#X") => u32::from_str_radix(&e[2..], 16)
                .ok()
                .and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Splits an HTML fragment into plain-text lines at paragraph and line breaks.
pub(crate) fn html_lines(html: &str) -> Vec<String> {
    let mut s = html.to_owned();
    for br in ["</p>", "<br>", "<br/>", "<br />", "</li>"] {
        s = s.replace(br, "\n");
    }
    s.lines()
        .map(strip_html)
        .filter(|l| !l.is_empty())
        .collect()
}

/// Truncates to at most `max` characters, appending `…` if cut.
pub(crate) fn truncate(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", s[..i].trim_end()),
        None => s.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_html() {
        assert_eq!(
            strip_html("<p>Hi &amp; <b>bye</b>!</p><p>x&#x27;s &#39; &unknown;</p>"),
            "Hi & bye! x's ' &unknown;"
        );
        assert_eq!(strip_html("a & b"), "a & b");
        assert_eq!(strip_html("& नमस्ते दुनिया; ok"), "& नमस्ते दुनिया; ok");
    }

    #[test]
    fn splits_html_lines() {
        assert_eq!(
            html_lines("<p>One</p><p>Two<br>Three</p><ul><li>a</li></ul>"),
            ["One", "Two", "Three", "a"]
        );
    }

    #[test]
    fn truncates() {
        assert_eq!(truncate("héllo", 10), "héllo");
        assert_eq!(truncate("héllo world", 5), "héllo…");
    }
}
