use chrono::{DateTime, Utc};
use reqwest::Url;

use crate::text::{strip_html, truncate};
use crate::{Error, Http, Item};

/// Entries of an RSS 2.0, Atom, or JSON Feed.
#[derive(Debug, Clone)]
pub struct Feed {
    pub name: String,
    pub url: Url,
}

impl Feed {
    pub fn new(name: impl Into<String>, url: Url) -> Self {
        Self {
            name: name.into(),
            url,
        }
    }

    /// Fetches entries published after `since`; entries without a date are always returned.
    ///
    /// Returns nothing if the feed is unchanged since the last fetch.
    pub async fn fetch(&self, http: &Http, since: DateTime<Utc>) -> Result<Vec<Item>, Error> {
        let Some(body) = http.get_if_modified(self.url.clone()).await? else {
            return Ok(Vec::new());
        };
        let items = parse(&self.name, body.as_bytes())?;
        Ok(items
            .into_iter()
            .filter(|(i, undated)| *undated || i.published_at > since)
            .map(|(i, _)| i)
            .collect())
    }
}

/// Parses a feed into items, each paired with whether its date was missing.
fn parse(source: &str, body: &[u8]) -> Result<Vec<(Item, bool)>, Error> {
    let feed = feed_rs::parser::parse(body).map_err(|e| Error::Feed(e.to_string()))?;
    let now = Utc::now();
    Ok(feed
        .entries
        .into_iter()
        .filter_map(|e| {
            let url = e
                .links
                .iter()
                .find(|l| l.rel.as_deref().is_none_or(|r| r == "alternate"))
                .or(e.links.first())?
                .href
                .clone();
            let title = strip_html(&e.title?.content);
            if title.is_empty() {
                return None;
            }
            let html = e
                .summary
                .map(|s| s.content)
                .or_else(|| e.content.and_then(|c| c.body))
                .unwrap_or_default();
            let date = e.published.or(e.updated);
            let item = Item {
                source: source.to_owned(),
                id: if e.id.is_empty() { url.clone() } else { e.id },
                url,
                discussion_url: None,
                title,
                excerpt: truncate(&strip_html(&html), Item::EXCERPT_LEN),
                author: e.authors.into_iter().next().map(|a| a.name),
                published_at: date.unwrap_or(now),
                score: None,
                comments: None,
                tags: e.categories.into_iter().map(|c| c.term).collect(),
                topic_hint: None,
            };
            Some((item, date.is_none()))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rss() {
        let items = parse("lwn", include_bytes!("../tests/fixtures/lwn.rss")).unwrap();
        assert_eq!(items.len(), 3);
        let (a, undated) = &items[0];
        assert!(!undated);
        assert_eq!(a.id, "https://lwn.net/Articles/1110189/");
        assert_eq!(a.url, "https://lwn.net/Articles/1110189/");
        assert_eq!(a.title, "Security updates for Friday");
        assert_eq!(
            a.excerpt,
            "Security updates have been issued by AlmaLinux (gdm, ghostscript) and Debian (exim4, kernel)."
        );
        assert_eq!(a.author.as_deref(), Some("jzb"));
        assert_eq!(a.published_at.to_rfc3339(), "2026-11-27T14:12:40+00:00");
        assert_eq!(a.score, None);
        assert!(items[2].1, "item without pubDate is marked undated");
    }

    #[test]
    fn parses_atom() {
        let items = parse("twir", include_bytes!("../tests/fixtures/twir.atom")).unwrap();
        assert_eq!(items.len(), 2);
        let (a, _) = &items[0];
        assert_eq!(
            a.url,
            "https://this-week-in-rust.org/blog/2026/11/25/this-week-in-rust-679/"
        );
        assert_eq!(a.title, "This Week in Rust 679");
        assert!(
            a.excerpt
                .starts_with("Hello and welcome to another issue of This Week in Rust!")
        );
        assert_eq!(a.author.as_deref(), Some("TWiR Contributors"));
        assert_eq!(a.published_at.to_rfc3339(), "2026-11-25T05:00:00+00:00");
        assert_eq!(a.tags, ["newsletter"]);

        let (b, undated) = &items[1];
        assert!(!undated, "updated is used when published is missing");
        assert_eq!(b.excerpt, "Only content here.");
    }

    #[test]
    fn rejects_garbage() {
        assert!(matches!(parse("x", b"not a feed"), Err(Error::Feed(_))));
    }
}
