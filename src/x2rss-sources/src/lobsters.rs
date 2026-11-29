use std::collections::BTreeMap;

use chrono::{DateTime, FixedOffset, Utc};
use reqwest::Url;
use serde::Deserialize;

use crate::text::truncate;
use crate::{Error, Http, Item};

const DEFAULT_BASE: &str = "https://lobste.rs";
const PAGES: u32 = 2;

/// Lobsters stories from the "hottest" listing.
#[derive(Debug, Clone)]
pub struct Lobsters {
    pub name: String,
    /// Maps Lobsters tags to topics; the first matching tag sets [`Item::topic_hint`].
    pub tag_topics: BTreeMap<String, String>,
    pub base_url: Url,
}

impl Lobsters {
    pub fn new(name: impl Into<String>, tag_topics: BTreeMap<String, String>) -> Self {
        Self {
            name: name.into(),
            tag_topics,
            base_url: Url::parse(DEFAULT_BASE).unwrap(),
        }
    }

    /// Fetches hot stories created after `since`.
    pub async fn fetch(&self, http: &Http, since: DateTime<Utc>) -> Result<Vec<Item>, Error> {
        let mut items = Vec::new();
        for page in 1..=PAGES {
            let mut url = self.base_url.join("/hottest.json").unwrap();
            url.query_pairs_mut().append_pair("page", &page.to_string());
            items.extend(
                parse(&http.get_text(url).await?)?
                    .into_iter()
                    .map(|s| s.into_item(self))
                    .filter(|i| i.published_at > since),
            );
        }
        Ok(items)
    }
}

#[derive(Deserialize)]
struct Story {
    short_id: String,
    created_at: DateTime<FixedOffset>,
    title: String,
    url: String,
    score: i64,
    comment_count: u64,
    #[serde(default)]
    description_plain: String,
    submitter_user: Option<String>,
    tags: Vec<String>,
    comments_url: String,
}

impl Story {
    fn into_item(self, source: &Lobsters) -> Item {
        let topic_hint = self
            .tags
            .iter()
            .find_map(|t| source.tag_topics.get(t))
            .cloned();
        let has_url = !self.url.is_empty();
        Item {
            source: source.name.clone(),
            id: self.short_id,
            url: if has_url {
                self.url
            } else {
                self.comments_url.clone()
            },
            discussion_url: has_url.then_some(self.comments_url),
            title: self.title,
            excerpt: truncate(
                &self
                    .description_plain
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
                Item::EXCERPT_LEN,
            ),
            author: self.submitter_user,
            published_at: self.created_at.with_timezone(&Utc),
            score: Some(self.score.max(0) as u64),
            comments: Some(self.comment_count),
            tags: self.tags,
            topic_hint,
        }
    }
}

fn parse(body: &str) -> Result<Vec<Story>, Error> {
    serde_json::from_str(body).map_err(|source| Error::Parse {
        source_name: "lobsters",
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fixture() {
        let src = Lobsters::new(
            "lobsters",
            BTreeMap::from([
                ("css".into(), "it".into()),
                ("design".into(), "computers".into()),
            ]),
        );
        let items: Vec<_> = parse(include_str!("../tests/fixtures/lobsters_hottest.json"))
            .unwrap()
            .into_iter()
            .map(|s| s.into_item(&src))
            .collect();
        assert_eq!(items.len(), 3);

        let a = &items[0];
        assert_eq!(a.id, "jjotej");
        assert_eq!(
            a.url,
            "https://xetera.dev/article/post-quantum-crypto-is-breaking-gov-censors"
        );
        assert_eq!(
            a.discussion_url.as_deref(),
            Some("https://lobste.rs/s/jjotej/post_quantum_cryptography_is_breaking")
        );
        assert_eq!(a.score, Some(39));
        assert_eq!(a.tags, ["cryptography", "networking"]);
        assert_eq!(a.topic_hint, None);
        assert_eq!(a.published_at.to_rfc3339(), "2026-11-29T17:12:33.642+00:00");

        let text_post = &items[1];
        assert_eq!(
            text_post.url,
            "https://lobste.rs/s/i4igjb/would_you_reconsider_your_tufte_css"
        );
        assert_eq!(text_post.discussion_url, None);
        assert_eq!(text_post.topic_hint.as_deref(), Some("it"));

        assert!(
            items[2]
                .excerpt
                .starts_with("Some time ago I received a grant")
        );
    }
}
