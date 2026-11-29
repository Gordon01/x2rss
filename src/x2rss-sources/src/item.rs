use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// A news item produced by a source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// Source instance name, e.g. `hn`.
    pub source: String,
    /// Stable id within the source.
    pub id: String,
    /// Link to the content.
    pub url: String,
    /// Comments page, if different from `url`.
    pub discussion_url: Option<String>,
    pub title: String,
    /// Plain-text excerpt, at most [`Item::EXCERPT_LEN`] characters.
    pub excerpt: String,
    pub author: Option<String>,
    pub published_at: DateTime<Utc>,
    /// Source-native engagement score; `None` for unscored sources.
    pub score: Option<u64>,
    pub comments: Option<u64>,
    pub tags: Vec<String>,
    /// Topic fixed by configuration or tag mapping.
    pub topic_hint: Option<String>,
}

impl Item {
    /// Maximum excerpt length in characters.
    pub const EXCERPT_LEN: usize = 500;
}
