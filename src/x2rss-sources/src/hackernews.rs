use chrono::{DateTime, Utc};
use reqwest::Url;
use serde::Deserialize;

use crate::text::{strip_html, truncate};
use crate::{Error, Http, Item};

const DEFAULT_BASE: &str = "https://hn.algolia.com";
const MAX_PAGES: u32 = 5;

/// Hacker News stories via the Algolia search API.
#[derive(Debug, Clone)]
pub struct HackerNews {
    pub name: String,
    /// Minimum points for a story to be returned.
    pub min_score: u64,
    pub base_url: Url,
}

impl HackerNews {
    pub fn new(name: impl Into<String>, min_score: u64) -> Self {
        Self {
            name: name.into(),
            min_score,
            base_url: Url::parse(DEFAULT_BASE).unwrap(),
        }
    }

    /// Fetches stories created after `since` with at least `min_score` points.
    pub async fn fetch(&self, http: &Http, since: DateTime<Utc>) -> Result<Vec<Item>, Error> {
        let mut items = Vec::new();
        for page in 0..MAX_PAGES {
            let mut url = self.base_url.join("/api/v1/search_by_date").unwrap();
            url.query_pairs_mut()
                .append_pair("tags", "story")
                .append_pair(
                    "numericFilters",
                    &format!(
                        "points>={},created_at_i>{}",
                        self.min_score,
                        since.timestamp()
                    ),
                )
                .append_pair("hitsPerPage", "100")
                .append_pair("page", &page.to_string());
            let response = parse(&http.get_text(url).await?)?;
            items.extend(
                response
                    .hits
                    .into_iter()
                    .filter_map(|h| h.into_item(&self.name)),
            );
            if page + 1 >= response.nb_pages {
                break;
            }
        }
        Ok(items)
    }
}

#[derive(Deserialize)]
struct Response {
    hits: Vec<Hit>,
    #[serde(rename = "nbPages", default)]
    nb_pages: u32,
}

#[derive(Deserialize)]
struct Hit {
    #[serde(rename = "objectID")]
    id: String,
    title: Option<String>,
    url: Option<String>,
    author: Option<String>,
    points: Option<u64>,
    num_comments: Option<u64>,
    created_at_i: i64,
    story_text: Option<String>,
}

impl Hit {
    fn into_item(self, source: &str) -> Option<Item> {
        let discussion = format!("https://news.ycombinator.com/item?id={}", self.id);
        let url = self.url.filter(|u| !u.is_empty());
        Some(Item {
            source: source.to_owned(),
            discussion_url: url.is_some().then(|| discussion.clone()),
            url: url.unwrap_or(discussion),
            title: self.title.filter(|t| !t.is_empty())?,
            excerpt: truncate(
                &strip_html(self.story_text.as_deref().unwrap_or_default()),
                Item::EXCERPT_LEN,
            ),
            author: self.author,
            published_at: DateTime::from_timestamp(self.created_at_i, 0)?,
            score: self.points,
            comments: self.num_comments,
            tags: Vec::new(),
            topic_hint: None,
            id: self.id,
        })
    }
}

fn parse(body: &str) -> Result<Response, Error> {
    serde_json::from_str(body).map_err(|source| Error::Parse {
        source_name: "hackernews",
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fixture() {
        let r = parse(include_str!("../tests/fixtures/hn_front_page.json")).unwrap();
        let items: Vec<_> = r
            .hits
            .into_iter()
            .filter_map(|h| h.into_item("hn"))
            .collect();
        assert_eq!(items.len(), 3);

        let a = &items[0];
        assert_eq!(a.id, "50686688");
        assert_eq!(
            a.url,
            "https://github.com/google-antigravity/antigravity-cli/issues/1890"
        );
        assert_eq!(
            a.discussion_url.as_deref(),
            Some("https://news.ycombinator.com/item?id=50686688")
        );
        assert_eq!(a.score, Some(547));
        assert_eq!(a.author.as_deref(), Some("bloopernova"));
        assert_eq!(a.published_at.to_rfc3339(), "2026-11-29T10:46:31+00:00");

        let ask = &items[2];
        assert_eq!(ask.url, "https://news.ycombinator.com/item?id=50690685");
        assert_eq!(ask.discussion_url, None);
        assert_eq!(ask.excerpt, "What do you think about \"this\"?");
    }

    #[test]
    fn rejects_garbage() {
        assert!(matches!(parse("{}"), Err(Error::Parse { .. })));
    }
}
