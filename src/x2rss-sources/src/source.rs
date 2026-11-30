use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::Deserialize;

use reqwest::Url;

use crate::{Bluesky, Error, Feed, HackerNews, Http, Item, Lobsters, Mastodon};

/// Configuration of one source instance, as read from the x2rss config file.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceConfig {
    /// Unique instance name, e.g. `hn`.
    pub name: String,
    /// Proxy for this source, overriding the global one.
    pub proxy: Option<String>,
    /// Topic for all items of this source, unless the source sets a more specific one.
    pub topic: Option<String>,
    #[serde(flatten)]
    pub kind: SourceKind,
}

/// Source kind and its options.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum SourceKind {
    Hackernews {
        #[serde(default = "default_hn_min_score")]
        min_score: u64,
    },
    Lobsters {
        #[serde(default)]
        tag_topics: BTreeMap<String, String>,
    },
    Bluesky {
        queries: Vec<String>,
        #[serde(default = "default_bsky_min_score")]
        min_score: u64,
    },
    Mastodon {
        /// Instance origin, e.g. `https://fosstodon.org`.
        instance: String,
        tags: Vec<String>,
        #[serde(default = "default_mastodon_min_score")]
        min_score: u64,
    },
    /// RSS 2.0, Atom, or JSON Feed.
    Rss {
        url: String,
        /// Ranking weight for unscored feed items.
        #[serde(default = "default_weight")]
        weight: f64,
    },
}

fn default_weight() -> f64 {
    1.0
}

fn default_mastodon_min_score() -> u64 {
    2
}

fn default_hn_min_score() -> u64 {
    100
}

fn default_bsky_min_score() -> u64 {
    10
}

impl SourceConfig {
    /// Fetches items published after `since`.
    pub async fn fetch(&self, http: &Http, since: DateTime<Utc>) -> Result<Vec<Item>, Error> {
        let name = &self.name;
        let mut items = match &self.kind {
            SourceKind::Hackernews { min_score } => {
                HackerNews::new(name, *min_score).fetch(http, since).await?
            }
            SourceKind::Lobsters { tag_topics } => {
                Lobsters::new(name, tag_topics.clone())
                    .fetch(http, since)
                    .await?
            }
            SourceKind::Bluesky { queries, min_score } => {
                Bluesky::new(name, queries.clone(), *min_score)
                    .fetch(http, since)
                    .await?
            }
            SourceKind::Mastodon {
                instance,
                tags,
                min_score,
            } => {
                let instance = Url::parse(instance)
                    .map_err(|_| Error::Config(format!("invalid instance URL {instance:?}")))?;
                Mastodon::new(name, instance, tags.clone(), *min_score)
                    .fetch(http, since)
                    .await?
            }
            SourceKind::Rss { url, .. } => {
                let url = Url::parse(url)
                    .map_err(|_| Error::Config(format!("invalid feed URL {url:?}")))?;
                Feed::new(name, url).fetch(http, since).await?
            }
        };
        dedup_by_id(&mut items);
        if let Some(topic) = &self.topic {
            for item in items.iter_mut().filter(|i| i.topic_hint.is_none()) {
                item.topic_hint = Some(topic.clone());
            }
        }
        Ok(items)
    }
}

/// Keeps the first item of each id; paginated listings can repeat items when rankings shift.
fn dedup_by_id(items: &mut Vec<Item>) {
    let mut seen = std::collections::HashSet::new();
    items.retain(|i| seen.insert(i.id.clone()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedups_by_id() {
        let item = |id: &str, title: &str| Item {
            source: "s".into(),
            id: id.into(),
            url: "u".into(),
            discussion_url: None,
            title: title.into(),
            excerpt: String::new(),
            author: None,
            published_at: Utc::now(),
            score: None,
            comments: None,
            tags: Vec::new(),
            topic_hint: None,
        };
        let mut items = vec![item("a", "1"), item("b", "2"), item("a", "3")];
        dedup_by_id(&mut items);
        let titles: Vec<_> = items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["1", "2"]);
    }

    #[test]
    fn deserializes() {
        let json = r#"[
            {"name": "hn", "kind": "hackernews"},
            {"name": "lob", "kind": "lobsters", "proxy": "socks5h://p:1", "tag_topics": {"rust": "rust"}},
            {"name": "bsky-rust", "kind": "bluesky", "topic": "rust", "queries": ["rustlang"]},
            {"name": "fosstodon", "kind": "mastodon", "instance": "https://fosstodon.org", "tags": ["rust"]},
            {"name": "lwn", "kind": "rss", "url": "https://lwn.net/headlines/rss", "topic": "linux"}
        ]"#;
        let s: Vec<SourceConfig> = serde_json::from_str(json).unwrap();
        assert!(matches!(
            s[0].kind,
            SourceKind::Hackernews { min_score: 100 }
        ));
        assert_eq!(s[1].proxy.as_deref(), Some("socks5h://p:1"));
        assert!(
            matches!(&s[1].kind, SourceKind::Lobsters { tag_topics } if tag_topics["rust"] == "rust")
        );
        assert_eq!(s[2].topic.as_deref(), Some("rust"));
        assert!(matches!(&s[4].kind, SourceKind::Rss { weight, .. } if *weight == 1.0));
        assert!(
            matches!(&s[2].kind, SourceKind::Bluesky { queries, min_score: 10 } if queries == &["rustlang"])
        );
    }
}
