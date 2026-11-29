use std::collections::HashMap;
use std::sync::Mutex as SyncMutex;
use std::time::Duration;

use reqwest::header::{ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED};
use reqwest::{Proxy, StatusCode, Url};
use serde::{Deserialize, Serialize};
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

/// HTTP cache validators of a previously fetched URL.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Validators {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

/// Shared HTTP client with an optional proxy, per-host request spacing, and conditional GET.
#[derive(Debug)]
pub struct Http {
    client: reqwest::Client,
    last_request: Mutex<HashMap<String, Instant>>,
    validators: SyncMutex<HashMap<String, Validators>>,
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
            validators: SyncMutex::default(),
        })
    }

    /// Loads cache validators, e.g. persisted from a previous run.
    pub fn set_validators(&self, entries: impl IntoIterator<Item = (String, Validators)>) {
        self.validators.lock().unwrap().extend(entries);
    }

    /// Returns cache validators collected from responses so far.
    pub fn validators(&self) -> Vec<(String, Validators)> {
        let map = self.validators.lock().unwrap();
        map.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    /// GETs `url` and returns the body, respecting per-host spacing.
    ///
    /// Timeouts, connection errors, and 5xx responses are retried once.
    pub async fn get_text(&self, url: Url) -> Result<String, Error> {
        let body = self.get_with_retry(&url, false).await?;
        Ok(body.expect("unconditional GET returns a body"))
    }

    /// Like [`Http::get_text`], but sends stored validators and returns `None` if not modified.
    pub async fn get_if_modified(&self, url: Url) -> Result<Option<String>, Error> {
        self.get_with_retry(&url, true).await
    }

    async fn get_with_retry(&self, url: &Url, conditional: bool) -> Result<Option<String>, Error> {
        match self.get_once(url, conditional).await {
            Err(e) if is_transient(&e) => {
                tracing::warn!(%url, error = %e, "retrying");
                tokio::time::sleep(RETRY_DELAY).await;
                self.get_once(url, conditional).await
            }
            other => other,
        }
    }

    async fn get_once(&self, url: &Url, conditional: bool) -> Result<Option<String>, Error> {
        self.wait_for_host(url).await;
        let mut req = self.client.get(url.clone());
        if conditional {
            let cached = self.validators.lock().unwrap().get(url.as_str()).cloned();
            if let Some(v) = cached {
                if let Some(etag) = v.etag {
                    req = req.header(IF_NONE_MATCH, etag);
                }
                if let Some(lm) = v.last_modified {
                    req = req.header(IF_MODIFIED_SINCE, lm);
                }
            }
        }
        let resp = req.send().await?;
        let status = resp.status();
        if conditional && status == StatusCode::NOT_MODIFIED {
            return Ok(None);
        }
        if status != StatusCode::OK {
            return Err(Error::Status {
                url: url.to_string(),
                status: status.as_u16(),
            });
        }
        if conditional {
            let header = |name| {
                resp.headers()
                    .get(name)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned)
            };
            let v = Validators {
                etag: header(ETAG),
                last_modified: header(LAST_MODIFIED),
            };
            if v != Validators::default() {
                self.validators.lock().unwrap().insert(url.to_string(), v);
            }
        }
        Ok(Some(resp.text().await?))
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
