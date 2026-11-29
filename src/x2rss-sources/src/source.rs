use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::Deserialize;

use crate::{Error, HackerNews, Http, Item, Lobsters};

/// Configuration of one source instance, as read from the x2rss config file.
#[derive(Debug, Clone, Deserialize)]
pub struct SourceConfig {
    /// Unique instance name, e.g. `hn`.
    pub name: String,
    /// Proxy for this source, overriding the global one.
    pub proxy: Option<String>,
    #[serde(flatten)]
    pub kind: SourceKind,
}

/// Source kind and its options.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum SourceKind {
    Hackernews {
        #[serde(default = "default_min_score")]
        min_score: u64,
    },
    Lobsters {
        #[serde(default)]
        tag_topics: BTreeMap<String, String>,
    },
}

fn default_min_score() -> u64 {
    100
}

impl SourceConfig {
    /// Fetches items published after `since`.
    pub async fn fetch(&self, http: &Http, since: DateTime<Utc>) -> Result<Vec<Item>, Error> {
        match &self.kind {
            SourceKind::Hackernews { min_score } => {
                HackerNews::new(&self.name, *min_score)
                    .fetch(http, since)
                    .await
            }
            SourceKind::Lobsters { tag_topics } => {
                Lobsters::new(&self.name, tag_topics.clone())
                    .fetch(http, since)
                    .await
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes() {
        let json = r#"[
            {"name": "hn", "kind": "hackernews"},
            {"name": "lob", "kind": "lobsters", "proxy": "socks5h://p:1", "tag_topics": {"rust": "rust"}}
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
    }
}
