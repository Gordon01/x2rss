use std::path::Path;
use std::time::Instant;

use anyhow::Context;
use chrono::{NaiveDate, TimeDelta, Utc};
use x2rss_core::Store;
use x2rss_core::digest::{self, Ranking};
use x2rss_core::feed;
use x2rss_core::llm::{LlamaServer, LlmConfig};

use crate::config::Config;

/// Window used when no earlier digest exists.
const FIRST_WINDOW: TimeDelta = TimeDelta::hours(24);
/// Score history used to normalize sources.
const SCORE_HISTORY: TimeDelta = TimeDelta::days(14);

/// Builds the digests of `date` for all topics; `llm` = `None` skips summaries.
pub async fn run(
    store: &mut Store,
    config: &Config,
    llm: Option<&LlmConfig>,
    date: NaiveDate,
) -> anyhow::Result<()> {
    let now = Utc::now();
    let since = now - FIRST_WINDOW;
    let candidates = store.digest_candidates(since)?;
    let ranking = Ranking::new(
        &store.source_scores(now - SCORE_HISTORY)?,
        config.source_weights(),
    );
    println!(
        "digest {date}: {} classified items since {}",
        candidates.len(),
        since.format("%Y-%m-%d %H:%M UTC")
    );

    let selections: Vec<_> = config
        .topics
        .iter()
        .map(|(name, topic)| {
            let items = digest::select(
                &candidates,
                name,
                config.digest.min_interest,
                config.digest.posts_per_digest,
                &ranking,
            );
            (name, topic, items)
        })
        .collect();

    let has_items = selections.iter().any(|(_, _, items)| !items.is_empty());
    let server = match llm.filter(|_| has_items) {
        Some(cfg) => match LlamaServer::start(cfg).await {
            Ok(s) => Some(s),
            Err(e) => {
                eprintln!("summaries disabled: {e:#}");
                None
            }
        },
        None => None,
    };

    for (name, topic, items) in &selections {
        if items.is_empty() {
            println!("{name:12} no items");
            continue;
        }
        let t = Instant::now();
        let summary = match &server {
            Some(s) => match s.chat(&digest::summary_request(name, topic, items)).await {
                Ok(text) => Some(text),
                Err(e) => {
                    eprintln!("{name}: summary failed: {e:#}");
                    None
                }
            },
            None => None,
        };
        let html = digest::render_html(summary.as_deref(), items);
        let ids: Vec<i64> = items.iter().map(|c| c.item_id).collect();
        store.save_digest(name, date, summary.as_deref(), &html, &ids, Utc::now())?;
        println!(
            "{name:12} {:>2} items, summary {} ({:.0?})",
            items.len(),
            if summary.is_some() { "yes" } else { "no" },
            t.elapsed()
        );
    }
    if let Some(s) = server {
        s.stop().await;
    }
    Ok(())
}

/// Rewrites all topic feeds and the OPML index in `dir`.
pub fn render(store: &Store, config: &Config, dir: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let now = Utc::now();
    for name in config.topics.keys() {
        let digests = store.digests(name, config.digest.feed_days)?;
        let title = config
            .topics
            .get(name)
            .and_then(|topic| topic.title.as_deref())
            .unwrap_or(name);
        write_atomic(
            &dir.join(format!("{name}.xml")),
            &feed::atom(name, title, &config.public_url, &digests, now),
        )?;
    }
    write_atomic(
        &dir.join("index.opml"),
        &feed::opml(
            config
                .topics
                .iter()
                .map(|(name, topic)| (name.as_str(), topic.title.as_deref().unwrap_or(name))),
            &config.public_url,
        ),
    )?;
    println!("feeds written to {}", dir.display());
    Ok(())
}

fn write_atomic(path: &Path, content: &str) -> anyhow::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, content).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("renaming to {}", path.display()))?;
    Ok(())
}
