//! News sources for x2rss: fetching and parsing into common [`Item`]s.

mod bluesky;
mod error;
mod hackernews;
mod http;
mod item;
mod lobsters;
mod source;
mod text;

pub use bluesky::Bluesky;
pub use error::Error;
pub use hackernews::HackerNews;
pub use http::Http;
pub use item::Item;
pub use lobsters::Lobsters;
pub use source::{SourceConfig, SourceKind};
