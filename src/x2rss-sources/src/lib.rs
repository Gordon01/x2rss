//! News sources for x2rss: fetching and parsing into common [`Item`]s.

mod bluesky;
mod error;
mod feed;
mod hackernews;
mod http;
mod item;
mod lobsters;
mod mastodon;
mod source;
mod text;

pub use bluesky::Bluesky;
pub use error::Error;
pub use feed::Feed;
pub use hackernews::HackerNews;
pub use http::{Http, Validators};
pub use item::Item;
pub use lobsters::Lobsters;
pub use mastodon::Mastodon;
pub use source::{SourceConfig, SourceKind};
