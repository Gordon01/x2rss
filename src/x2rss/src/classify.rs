use std::time::Instant;

use anyhow::Context;
use chrono::{DateTime, Utc};
use x2rss_core::Store;
use x2rss_core::classify::{self, Classification, PREFILTER_MODEL};
use x2rss_core::llm::{LlamaServer, LlmConfig};

use crate::config::Config;

/// Consecutive LLM failures after which the run is aborted.
const MAX_FAILURES: usize = 3;

/// Classifies up to `limit` unclassified items first seen since `since`.
///
/// Returns `false` if some items could not be classified.
pub async fn run(
    store: &Store,
    config: &Config,
    llm: &LlmConfig,
    since: DateTime<Utc>,
    limit: usize,
) -> anyhow::Result<bool> {
    let now = Utc::now();
    let (keep, skip): (Vec<_>, Vec<_>) = store
        .classification_candidates(since, limit)?
        .into_iter()
        .partition(classify::worth_classifying);
    let rejected = Classification {
        topics: Vec::new(),
        interest: 0,
    };
    for c in &skip {
        store.save_classification(c.item_id, PREFILTER_MODEL, &rejected, now)?;
    }
    println!("{} prefiltered, {} to classify", skip.len(), keep.len());
    if keep.is_empty() {
        return Ok(true);
    }

    let started = Instant::now();
    let server = LlamaServer::start(llm)
        .await
        .with_context(|| format!("starting {}", llm.server.display()))?;
    println!("llama-server ready in {:.0?}", started.elapsed());

    let mut failures = 0;
    let mut ok = true;
    for c in &keep {
        let t = Instant::now();
        let verdict = match server.chat(&classify::request(&config.topics, c)).await {
            Ok(out) => classify::parse(&config.topics, &out)
                .with_context(|| format!("invalid model output {out:?}")),
            Err(e) => Err(e.into()),
        };
        match verdict {
            Ok(v) => {
                failures = 0;
                store.save_classification(c.item_id, server.model_name(), &v, Utc::now())?;
                let title: String = c.title.chars().take(80).collect();
                println!(
                    "{:5.1}s {:>2} {:16} {title}",
                    t.elapsed().as_secs_f32(),
                    v.interest,
                    v.topics.join(","),
                );
            }
            Err(e) => {
                ok = false;
                failures += 1;
                eprintln!("item {}: {e:#}", c.item_id);
                if failures >= MAX_FAILURES {
                    eprintln!("aborting after {MAX_FAILURES} consecutive failures");
                    break;
                }
            }
        }
    }
    server.stop().await;
    println!(
        "done in {:.0?}, {} unclassified remain",
        started.elapsed(),
        store.unclassified_count(since)?
    );
    Ok(ok)
}
