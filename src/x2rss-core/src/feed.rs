use std::fmt::Write;

use chrono::{DateTime, Utc};

use crate::digest::{StoredDigest, escape};

/// Renders an Atom feed of one topic's digests, newest first.
pub fn atom(
    topic: &str,
    topic_title: &str,
    public_url: &str,
    digests: &[StoredDigest],
    now: DateTime<Utc>,
) -> String {
    let base = public_url.trim_end_matches('/');
    let self_url = format!("{base}/{topic}.xml");
    let updated = digests.first().map_or(now, |d| d.created_at);
    let mut xml = String::new();
    let _ = write!(
        xml,
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <feed xmlns=\"http://www.w3.org/2005/Atom\">\n\
         <title>{title}</title>\n\
         <id>tag:x2rss,2026:{topic}</id>\n\
         <link rel=\"self\" href=\"{self_url}\"/>\n\
         <updated>{updated}</updated>\n\
         <generator uri=\"https://github.com/Gordon01/x2rss\">x2rss</generator>\n",
        title = escape(&feed_title(topic_title)),
        topic = escape(topic),
        self_url = escape(&self_url),
        updated = updated.to_rfc3339(),
    );
    for d in digests {
        let _ = write!(
            xml,
            "<entry>\n\
             <title>{title}</title>\n\
             <id>tag:x2rss,{date}:{topic}</id>\n\
             <updated>{updated}</updated>\n\
             <author><name>x2rss</name></author>\n\
             <content type=\"html\">{content}</content>\n\
             </entry>\n",
            title = escape(&format!("{} digest — {}", topic_title, d.date)),
            date = d.date,
            topic = escape(topic),
            updated = d.created_at.to_rfc3339(),
            content = escape(&d.html),
        );
    }
    xml.push_str("</feed>\n");
    xml
}

/// Renders an OPML list of all topic feeds.
pub fn opml<'a>(topics: impl IntoIterator<Item = (&'a str, &'a str)>, public_url: &str) -> String {
    let base = public_url.trim_end_matches('/');
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<opml version=\"2.0\">\n\
         <head><title>x2rss</title></head>\n<body>\n",
    );
    for (topic, title) in topics {
        let _ = writeln!(
            xml,
            "<outline type=\"rss\" text=\"{text}\" title=\"{title}\" xmlUrl=\"{url}\"/>",
            text = escape(title),
            title = escape(title),
            url = escape(&format!("{base}/{topic}.xml")),
        );
    }
    xml.push_str("</body>\n</opml>\n");
    xml
}

fn feed_title(topic: &str) -> String {
    format!("x2rss: {}", capitalize(topic))
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;

    #[test]
    fn renders_atom() {
        let now = DateTime::parse_from_rfc3339("2026-11-30T03:00:00Z")
            .unwrap()
            .to_utc();
        let d = StoredDigest {
            topic: "rust".into(),
            date: NaiveDate::from_ymd_opt(2026, 11, 30).unwrap(),
            created_at: now,
            html: "<p>a & b</p>".into(),
        };
        let xml = atom("rust", "Rust", "http://1.2.3.4/", &[d], now);
        assert!(xml.contains("<title>x2rss: Rust</title>"));
        assert!(xml.contains("<link rel=\"self\" href=\"http://1.2.3.4/rust.xml\"/>"));
        assert!(xml.contains("<id>tag:x2rss,2026-11-30:rust</id>"));
        assert!(xml.contains("<title>Rust digest — 2026-11-30</title>"));
        assert!(xml.contains("<content type=\"html\">&lt;p&gt;a &amp; b&lt;/p&gt;</content>"));
        assert!(xml.contains("<updated>2026-11-30T03:00:00+00:00</updated>"));
    }

    #[test]
    fn renders_opml() {
        let xml = opml([("ai", "AI"), ("rust", "Rust")], "http://h");
        assert!(xml.contains("xmlUrl=\"http://h/ai.xml\""));
        assert!(xml.contains("text=\"Rust\""));
    }
}
