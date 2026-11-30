//! Storage and digest pipeline for x2rss.

mod canonical;
pub mod classify;
pub mod digest;
pub mod feed;
pub mod llm;
mod store;

pub use canonical::canonical_url;
pub use store::{Error, RunStatus, SourceStatus, Store};
