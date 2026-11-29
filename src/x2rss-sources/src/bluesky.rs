use chrono::{DateTime, SecondsFormat, Utc};
use reqwest::Url;
use serde::Deserialize;

use crate::text::truncate;
use crate::{Error, Http, Item};

const DEFAULT_BASE: &str = "https://api.bsky.app";
const TITLE_LEN: usize = 120;

/// Bluesky posts from unauthenticated top search.
#[derive(Debug, Clone)]
pub struct Bluesky {
    pub name: String,
    /// Search queries; results are merged.
    pub queries: Vec<String>,
    /// Minimum engagement score (likes + 2 × reposts + quotes).
    pub min_score: u64,
    pub base_url: Url,
}

impl Bluesky {
    pub fn new(name: impl Into<String>, queries: Vec<String>, min_score: u64) -> Self {
        Self {
            name: name.into(),
            queries,
            min_score,
            base_url: Url::parse(DEFAULT_BASE).unwrap(),
        }
    }

    /// Fetches top English posts created after `since` for every query.
    pub async fn fetch(&self, http: &Http, since: DateTime<Utc>) -> Result<Vec<Item>, Error> {
        let mut items: Vec<Item> = Vec::new();
        for q in &self.queries {
            let mut url = self
                .base_url
                .join("/xrpc/app.bsky.feed.searchPosts")
                .unwrap();
            url.query_pairs_mut()
                .append_pair("q", q)
                .append_pair("sort", "top")
                .append_pair("lang", "en")
                .append_pair("since", &since.to_rfc3339_opts(SecondsFormat::Secs, true))
                .append_pair("limit", "100");
            for item in parse(&http.get_text(url).await?)?
                .posts
                .into_iter()
                .filter_map(|p| p.into_item(&self.name))
            {
                if item.score >= Some(self.min_score) && !items.iter().any(|i| i.id == item.id) {
                    items.push(item);
                }
            }
        }
        Ok(items)
    }
}

#[derive(Deserialize)]
struct Response {
    posts: Vec<Post>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Post {
    uri: String,
    author: Author,
    record: Record,
    embed: Option<Embed>,
    #[serde(default)]
    like_count: u64,
    #[serde(default)]
    repost_count: u64,
    #[serde(default)]
    reply_count: u64,
    #[serde(default)]
    quote_count: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Author {
    handle: String,
    display_name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    created_at: DateTime<Utc>,
    #[serde(default)]
    text: String,
    langs: Option<Vec<String>>,
    #[serde(default)]
    facets: Vec<Facet>,
}

#[derive(Deserialize)]
struct Facet {
    #[serde(default)]
    features: Vec<Feature>,
}

#[derive(Deserialize)]
struct Feature {
    tag: Option<String>,
}

#[derive(Deserialize)]
struct Embed {
    external: Option<External>,
}

#[derive(Deserialize)]
struct External {
    uri: String,
    title: String,
    #[serde(default)]
    description: String,
}

impl Post {
    fn into_item(self, source: &str) -> Option<Item> {
        if self
            .record
            .langs
            .as_ref()
            .is_some_and(|l| !l.iter().any(|l| l.starts_with("en")))
        {
            return None;
        }
        let rkey = self.uri.rsplit('/').next()?;
        let post_url = format!(
            "https://bsky.app/profile/{}/post/{rkey}",
            self.author.handle
        );
        let text = self.record.text.trim();
        let external = self.embed.and_then(|e| e.external);

        let (url, discussion_url, title, excerpt) = match external {
            Some(ext) => {
                let title = if ext.title.is_empty() {
                    first_line(text)
                } else {
                    ext.title
                };
                let excerpt = [text, ext.description.as_str()]
                    .join("\n")
                    .trim()
                    .to_owned();
                (ext.uri, Some(post_url), title, excerpt)
            }
            None => (post_url, None, first_line(text), text.to_owned()),
        };
        if title.is_empty() {
            return None;
        }
        Some(Item {
            source: source.to_owned(),
            id: self.uri,
            url,
            discussion_url,
            title,
            excerpt: truncate(
                &excerpt.split_whitespace().collect::<Vec<_>>().join(" "),
                Item::EXCERPT_LEN,
            ),
            author: Some(
                self.author
                    .display_name
                    .filter(|n| !n.is_empty())
                    .unwrap_or(self.author.handle),
            ),
            published_at: self.record.created_at,
            score: Some(self.like_count + 2 * self.repost_count + self.quote_count),
            comments: Some(self.reply_count),
            tags: self
                .record
                .facets
                .into_iter()
                .flat_map(|f| f.features)
                .filter_map(|f| f.tag)
                .collect(),
            topic_hint: None,
        })
    }
}

fn first_line(text: &str) -> String {
    truncate(
        text.lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or_default(),
        TITLE_LEN,
    )
}

fn parse(body: &str) -> Result<Response, Error> {
    serde_json::from_str(body).map_err(|source| Error::Parse {
        source_name: "bluesky",
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fixture() {
        let items: Vec<_> = parse(include_str!("../tests/fixtures/bsky.json"))
            .unwrap()
            .posts
            .into_iter()
            .filter_map(|p| p.into_item("bsky"))
            .collect();
        assert_eq!(items.len(), 2);

        let video = &items[0];
        assert_eq!(
            video.url,
            "https://bsky.app/profile/dekirisu.com/post/3n3flyx5dlc2p"
        );
        assert_eq!(video.discussion_url, None);
        assert_eq!(video.title, "🐿️ added input labels for tab navigation");
        assert_eq!(video.score, Some(14));
        assert_eq!(video.author.as_deref(), Some("Dekirisu"));
        assert_eq!(video.tags, ["gamedev", "rustlang", "bevyengine", "noAI"]);

        let link = &items[1];
        assert_eq!(
            link.url,
            "https://www.gamingonlinux.com/2026/11/linux-mint-27-beta-brings-full-wayland-support-to-cinnamon/"
        );
        assert_eq!(
            link.discussion_url.as_deref(),
            Some("https://bsky.app/profile/gamingonlinux.com/post/3n3cij2a2a32t")
        );
        assert_eq!(
            link.title,
            "Linux Mint 27 Beta brings full Wayland support to Cinnamon"
        );
        assert!(link.excerpt.ends_with(
            "ships with Linux kernel 7.0, with a Beta release now available to try out."
        ));
    }

    #[test]
    fn drops_non_english() {
        let body = r#"{"posts":[{"uri":"at://d/app.bsky.feed.post/k","author":{"handle":"h"},
            "record":{"createdAt":"2026-11-28T21:02:16Z","text":"Hallo","langs":["de"]}}]}"#;
        assert!(
            parse(body)
                .unwrap()
                .posts
                .into_iter()
                .all(|p| p.into_item("b").is_none())
        );
    }
}
