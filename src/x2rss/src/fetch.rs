use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use x2rss_sources::{Http, Item, Validators};

use crate::config::Config;

/// Result of fetching one source.
pub struct SourceResult {
    pub name: String,
    pub started_at: DateTime<Utc>,
    pub finished_at: DateTime<Utc>,
    pub items: anyhow::Result<Vec<Item>>,
}

/// Results of a fetch round.
pub struct FetchOutcome {
    /// Per-source results in config order.
    pub results: Vec<SourceResult>,
    /// HTTP cache validators to persist.
    pub validators: Vec<(String, Validators)>,
}

/// Fetches all sources (or only `only`) concurrently; per-source failures are kept in the result.
///
/// `validators` seed conditional requests for unchanged feeds.
pub async fn fetch_all(
    config: &Config,
    only: Option<&str>,
    since: DateTime<Utc>,
    validators: Vec<(String, Validators)>,
) -> anyhow::Result<FetchOutcome> {
    let sources: Vec<_> = config
        .sources
        .iter()
        .filter(|s| only.is_none_or(|n| n == s.name))
        .cloned()
        .collect();
    if let Some(n) = only.filter(|_| sources.is_empty()) {
        anyhow::bail!("unknown source {n:?}");
    }

    let mut clients: HashMap<Option<String>, Arc<Http>> = HashMap::new();
    let mut tasks = tokio::task::JoinSet::new();
    let mut names = HashMap::new();
    for (i, source) in sources.into_iter().enumerate() {
        let proxy = source.proxy.clone().or_else(|| config.proxy.clone());
        let http = match clients.get(&proxy) {
            Some(h) => h.clone(),
            None => {
                let h = Arc::new(Http::new(proxy.as_deref())?);
                h.set_validators(validators.iter().cloned());
                clients.insert(proxy, h.clone());
                h
            }
        };
        let name = source.name.clone();
        let handle = tasks.spawn(async move {
            let started_at = Utc::now();
            let items = source
                .fetch(&http, since)
                .await
                .map_err(anyhow::Error::from);
            SourceResult {
                name: source.name,
                started_at,
                finished_at: Utc::now(),
                items,
            }
        });
        names.insert(handle.id(), (i, name));
    }

    let mut results = Vec::new();
    while let Some(joined) = tasks.join_next_with_id().await {
        let (i, result) = match joined {
            Ok((id, r)) => (names[&id].0, r),
            Err(e) => {
                let (i, name) = names[&e.id()].clone();
                let now = Utc::now();
                let result = SourceResult {
                    name,
                    started_at: now,
                    finished_at: now,
                    items: Err(anyhow::anyhow!("source task failed: {e}")),
                };
                (i, result)
            }
        };
        results.push((i, result));
    }
    results.sort_by_key(|(i, _)| *i);

    Ok(FetchOutcome {
        results: results.into_iter().map(|(_, r)| r).collect(),
        validators: clients.values().flat_map(|h| h.validators()).collect(),
    })
}
