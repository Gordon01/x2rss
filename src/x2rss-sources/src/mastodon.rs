use chrono::{DateTime, Utc};
use reqwest::Url;
use serde::Deserialize;

use crate::text::{html_lines, truncate};
use crate::{Error, Http, Item};

const PAGE_SIZE: usize = 40;
const MAX_PAGES: usize = 5;
const TITLE_LEN: usize = 120;

/// Mastodon statuses from public hashtag timelines of one instance.
#[derive(Debug, Clone)]
pub struct Mastodon {
    pub name: String,
    /// Instance origin, e.g. `https://fosstodon.org`.
    pub instance: Url,
    /// Hashtags without `#`.
    pub tags: Vec<String>,
    /// Minimum engagement score (favourites + 2 × boosts).
    pub min_score: u64,
}

impl Mastodon {
    pub fn new(name: impl Into<String>, instance: Url, tags: Vec<String>, min_score: u64) -> Self {
        Self {
            name: name.into(),
            instance,
            tags,
            min_score,
        }
    }

    /// Fetches statuses created after `since` for every tag, paging back up to a limit.
    pub async fn fetch(&self, http: &Http, since: DateTime<Utc>) -> Result<Vec<Item>, Error> {
        let mut items: Vec<Item> = Vec::new();
        for tag in &self.tags {
            let mut max_id: Option<String> = None;
            for _ in 0..MAX_PAGES {
                let mut url = self
                    .instance
                    .join(&format!("/api/v1/timelines/tag/{tag}"))
                    .unwrap();
                url.query_pairs_mut()
                    .append_pair("limit", &PAGE_SIZE.to_string());
                if let Some(id) = &max_id {
                    url.query_pairs_mut().append_pair("max_id", id);
                }
                let statuses = parse(&http.get_text(url).await?)?;
                let full_page = statuses.len() == PAGE_SIZE;
                let reached_since = statuses.last().is_none_or(|s| s.created_at <= since);
                max_id = statuses.last().map(|s| s.id.clone());
                for item in statuses
                    .into_iter()
                    .filter(|s| s.created_at > since)
                    .filter_map(|s| s.into_item(&self.name))
                {
                    if item.score >= Some(self.min_score) && !items.iter().any(|i| i.id == item.id)
                    {
                        items.push(item);
                    }
                }
                if reached_since || !full_page {
                    break;
                }
            }
        }
        Ok(items)
    }
}

#[derive(Deserialize)]
struct Status {
    id: String,
    created_at: DateTime<Utc>,
    language: Option<String>,
    url: Option<String>,
    uri: String,
    content: String,
    account: Account,
    favourites_count: u64,
    reblogs_count: u64,
    replies_count: u64,
    #[serde(default)]
    tags: Vec<Tag>,
    card: Option<Card>,
}

#[derive(Deserialize)]
struct Account {
    acct: String,
    #[serde(default)]
    display_name: String,
}

#[derive(Deserialize)]
struct Tag {
    name: String,
}

#[derive(Deserialize)]
struct Card {
    url: String,
    #[serde(default)]
    title: String,
}

impl Status {
    fn into_item(self, source: &str) -> Option<Item> {
        if self
            .language
            .as_deref()
            .is_some_and(|l| !l.starts_with("en"))
        {
            return None;
        }
        let lines = html_lines(&self.content);
        let status_url = self.url.unwrap_or(self.uri.clone());
        let first = truncate(lines.first()?, TITLE_LEN);
        let (url, discussion_url, title) = match self.card.filter(|c| !c.url.is_empty()) {
            Some(card) => {
                let title = if card.title.is_empty() {
                    first
                } else {
                    card.title
                };
                (card.url, Some(status_url), title)
            }
            None => (status_url, None, first),
        };
        let author = if self.account.display_name.is_empty() {
            self.account.acct
        } else {
            self.account.display_name
        };
        Some(Item {
            source: source.to_owned(),
            id: self.uri,
            url,
            discussion_url,
            title,
            excerpt: truncate(&lines.join(" "), Item::EXCERPT_LEN),
            author: Some(author),
            published_at: self.created_at,
            score: Some(self.favourites_count + 2 * self.reblogs_count),
            comments: Some(self.replies_count),
            tags: self.tags.into_iter().map(|t| t.name).collect(),
            topic_hint: None,
        })
    }
}

fn parse(body: &str) -> Result<Vec<Status>, Error> {
    serde_json::from_str(body).map_err(|source| Error::Parse {
        source_name: "mastodon",
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fixture() {
        let statuses = parse(include_str!("../tests/fixtures/mastodon_tag.json")).unwrap();
        assert_eq!(statuses.len(), 3);
        let items: Vec<_> = statuses
            .into_iter()
            .filter_map(|s| s.into_item("fosstodon"))
            .collect();
        assert_eq!(items.len(), 2, "non-English status is dropped");

        let card = &items[0];
        assert_eq!(card.url, "https://github.com/SamiLehtinen/vcopy");
        assert_eq!(
            card.discussion_url.as_deref(),
            Some("https://pleroma.envs.net/objects/588ff4d5-2dc5-4ccd-ac9f-72f09798ca32")
        );
        assert!(card.title.starts_with("GitHub - SamiLehtinen/vcopy"));
        assert!(
            card.excerpt
                .starts_with("vcopy v0.4.0 is out Faster large-file copies")
        );

        let plain = &items[1];
        assert_eq!(
            plain.url,
            "https://mastodon.social/@beyondthecode/117701945555261097"
        );
        assert_eq!(plain.discussion_url, None);
        assert!(plain.title.starts_with("Sponsor: 🎮 ClanNode"));
        assert_eq!(plain.score, Some(2));
    }
}
