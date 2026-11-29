use std::collections::HashMap;
use std::time::Duration;

use reqwest::{Proxy, StatusCode, Url};
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::Error;

/// Minimum delay between requests to the same host.
const HOST_INTERVAL: Duration = Duration::from_secs(1);

const RETRY_DELAY: Duration = Duration::from_secs(5);

fn is_transient(e: &Error) -> bool {
    match e {
        Error::Http(e) => e.is_timeout() || e.is_connect() || e.is_request() || e.is_body(),
        Error::Status { status, .. } => *status >= 500,
        _ => false,
    }
}

/// Shared HTTP client with an optional proxy and per-host request spacing.
#[derive(Debug)]
pub struct Http {
    client: reqwest::Client,
    last_request: Mutex<HashMap<String, Instant>>,
}

impl Http {
    /// Creates a client; `proxy` is an `http://`, `https://`, or `socks5h://` URL.
    pub fn new(proxy: Option<&str>) -> Result<Self, Error> {
        let mut builder = reqwest::Client::builder()
            .user_agent(concat!(
                "x2rss/",
                env!("CARGO_PKG_VERSION"),
                " (+https://github.com/Gordon01/x2rss)"
            ))
            .timeout(Duration::from_secs(30));
        if let Some(p) = proxy {
            builder = builder.proxy(Proxy::all(p).map_err(|_| Error::Proxy(p.to_owned()))?);
        }
        Ok(Self {
            client: builder.build()?,
            last_request: Mutex::default(),
        })
    }

    /// GETs `url` and returns the body, respecting per-host spacing.
    ///
    /// Timeouts, connection errors, and 5xx responses are retried once.
    pub async fn get_text(&self, url: Url) -> Result<String, Error> {
        match self.get_once(&url).await {
            Err(e) if is_transient(&e) => {
                tracing::warn!(%url, error = %e, "retrying");
                tokio::time::sleep(RETRY_DELAY).await;
                self.get_once(&url).await
            }
            other => other,
        }
    }

    async fn get_once(&self, url: &Url) -> Result<String, Error> {
        self.wait_for_host(url).await;
        let resp = self.client.get(url.clone()).send().await?;
        let status = resp.status();
        if status != StatusCode::OK {
            return Err(Error::Status {
                url: url.to_string(),
                status: status.as_u16(),
            });
        }
        Ok(resp.text().await?)
    }

    async fn wait_for_host(&self, url: &Url) {
        let host = url.host_str().unwrap_or_default().to_owned();
        let mut last = self.last_request.lock().await;
        if let Some(prev) = last.get(&host) {
            tokio::time::sleep_until(*prev + HOST_INTERVAL).await;
        }
        last.insert(host, Instant::now());
    }
}
