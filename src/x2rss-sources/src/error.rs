/// Errors returned by sources.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The proxy URL is invalid.
    #[error("invalid proxy URL {0:?}")]
    Proxy(String),
    /// The server returned a non-success status.
    #[error("HTTP {status} from {url}")]
    Status { url: String, status: u16 },
    /// Transport failure.
    #[error(transparent)]
    Http(#[from] reqwest::Error),
    /// The response could not be parsed.
    #[error("invalid response from {source_name}")]
    Parse {
        source_name: &'static str,
        #[source]
        source: serde_json::Error,
    },
}
