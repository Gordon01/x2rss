use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use x2rss_sources::{Http, Item};

use crate::config::Config;

/// Result of fetching one source.
pub struct SourceResult {
    pub name: String,
    pub items: anyhow::Result<Vec<Item>>,
}

/// Fetches all sources (or only `only`) concurrently; per-source failures are kept in the result.
pub async fn fetch_all(
    config: &Config,
    only: Option<&str>,
    since: DateTime<Utc>,
) -> anyhow::Result<Vec<SourceResult>> {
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
                clients.insert(proxy, h.clone());
                h
            }
        };
        let name = source.name.clone();
        let handle = tasks.spawn(async move {
            let items = source
                .fetch(&http, since)
                .await
                .map_err(anyhow::Error::from);
            SourceResult {
                name: source.name,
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
                let items = Err(anyhow::anyhow!("source task failed: {e}"));
                (i, SourceResult { name, items })
            }
        };
        results.push((i, result));
    }
    results.sort_by_key(|(i, _)| *i);
    Ok(results.into_iter().map(|(_, r)| r).collect())
}

/// Prints items as a table, then per-source counts and errors.
pub fn print_table(results: &[SourceResult], now: DateTime<Utc>) {
    let name_w = results.iter().map(|r| r.name.len()).max().unwrap_or(0);
    for r in results {
        let Ok(items) = &r.items else { continue };
        let mut items: Vec<_> = items.iter().collect();
        items.sort_by_key(|i| (Reverse(i.score), Reverse(i.published_at)));
        for i in items {
            println!(
                "{:name_w$}  {:>6}  {:>5}  {:9}  {:>4}  {:60}  {}",
                r.name,
                i.score.map_or("-".into(), |s| s.to_string()),
                i.comments.map_or("-".into(), |c| c.to_string()),
                i.topic_hint.as_deref().unwrap_or("-"),
                age(now - i.published_at),
                fit(&i.title, 60),
                i.url,
            );
        }
    }
    eprintln!();
    let mut total = 0;
    for r in results {
        match &r.items {
            Ok(items) => {
                total += items.len();
                eprintln!("{:name_w$}  {:>4} items", r.name, items.len());
            }
            Err(e) => eprintln!("{:name_w$}  ERROR {e:#}", r.name),
        }
    }
    eprintln!("{:name_w$}  {total:>4} items", "total");
}

/// Prints each item as one JSON line.
pub fn print_json(results: &[SourceResult]) -> anyhow::Result<()> {
    for r in results {
        match &r.items {
            Ok(items) => {
                for i in items {
                    println!("{}", serde_json::to_string(i)?);
                }
            }
            Err(e) => eprintln!("{}: {e:#}", r.name),
        }
    }
    Ok(())
}

fn age(d: chrono::TimeDelta) -> String {
    match d.num_minutes() {
        m if m < 60 => format!("{}m", m.max(0)),
        m if m < 48 * 60 => format!("{}h", m / 60),
        m => format!("{}d", m / (24 * 60)),
    }
}

fn fit(s: &str, width: usize) -> String {
    match s.char_indices().nth(width) {
        Some((i, _)) => format!(
            "{}…",
            &s[..s[..i].char_indices().last().map_or(0, |(j, _)| j)]
        ),
        None => s.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_age() {
        assert_eq!(age(chrono::TimeDelta::minutes(5)), "5m");
        assert_eq!(age(chrono::TimeDelta::hours(30)), "30h");
        assert_eq!(age(chrono::TimeDelta::days(3)), "3d");
    }

    #[test]
    fn fits() {
        assert_eq!(fit("abc", 5), "abc");
        assert_eq!(fit("héllo world", 5), "héll…");
    }
}
