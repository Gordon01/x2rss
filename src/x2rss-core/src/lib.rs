//! Storage and digest pipeline for x2rss.

mod canonical;
mod store;

pub use canonical::canonical_url;
pub use store::{Error, RunStatus, SourceStatus, Store};
