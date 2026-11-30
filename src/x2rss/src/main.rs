mod classify;
mod config;
mod digest;
mod fetch;
mod probe;
mod serve;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use chrono::{TimeDelta, Utc};
use clap::{Parser, Subcommand};
use x2rss_core::{RunStatus, Store};

use crate::config::Config;

/// Daily per-topic RSS digests of tech news.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Config file; defaults to the built-in source list.
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// State directory; overrides the config and `$STATE_DIRECTORY`.
    #[arg(long, global = true)]
    state_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Fetch sources and print the items without storing them.
    Probe {
        /// Only this source.
        #[arg(long)]
        source: Option<String>,
        /// Look-back window, e.g. `30m`, `6h`, `2d`.
        #[arg(long, default_value = "24h", value_parser = parse_window)]
        since: TimeDelta,
        /// Print one JSON item per line.
        #[arg(long)]
        json: bool,
    },
    /// Fetch sources into the database.
    Fetch {
        /// Only this source.
        #[arg(long)]
        source: Option<String>,
        /// Look-back window; items already stored get their scores refreshed.
        #[arg(long, default_value = "48h", value_parser = parse_window)]
        since: TimeDelta,
    },
    /// Classify recently fetched items with the local LLM.
    Classify {
        /// Maximum items to classify; defaults to `classify.limit`.
        #[arg(long)]
        limit: Option<usize>,
        /// Only items first seen within this window.
        #[arg(long, default_value = "48h", value_parser = parse_window)]
        since: TimeDelta,
        /// GGUF model; overrides `llm.model`.
        #[arg(long)]
        model: Option<PathBuf>,
        /// `llama-server` executable; overrides `llm.server`.
        #[arg(long)]
        llama_server: Option<PathBuf>,
    },
    /// Build today's digests and rewrite the feeds.
    Digest {
        /// Digest date; defaults to today (UTC).
        #[arg(long)]
        date: Option<chrono::NaiveDate>,
        /// Skip LLM summaries.
        #[arg(long)]
        no_summary: bool,
        /// GGUF model; overrides `llm.model`.
        #[arg(long)]
        model: Option<PathBuf>,
        /// `llama-server` executable; overrides `llm.server`.
        #[arg(long)]
        llama_server: Option<PathBuf>,
    },
    /// Rewrite the feeds from stored digests.
    Render,
    /// Serve the Atom feeds, OPML index, and health check.
    Serve {
        /// Address to listen on.
        #[arg(long, default_value = "0.0.0.0:7337")]
        listen: String,
    },
    /// Show the status of recent source runs.
    Sources,
}

/// Exit code when some sources failed but others succeeded.
const EXIT_PARTIAL: u8 = 2;

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    match run(Cli::parse()).await {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> anyhow::Result<ExitCode> {
    let config = Config::load(cli.config.as_deref())?;
    let state_dir = config.state_dir(cli.state_dir.as_deref());
    let feeds_dir = state_dir.join("feeds");
    let open_store = || -> anyhow::Result<Store> {
        let dir = &state_dir;
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let path = dir.join("state.db");
        Store::open(&path).with_context(|| format!("opening {}", path.display()))
    };

    match cli.command {
        Command::Probe {
            source,
            since,
            json,
        } => {
            let now = Utc::now();
            let outcome =
                fetch::fetch_all(&config, source.as_deref(), now - since, Vec::new()).await?;
            if json {
                probe::print_json(&outcome.results)?;
            } else {
                probe::print_table(&outcome.results, now);
            }
            Ok(exit_code(&outcome.results))
        }
        Command::Fetch { source, since } => {
            let mut store = open_store()?;
            let now = Utc::now();
            let outcome = fetch::fetch_all(
                &config,
                source.as_deref(),
                now - since,
                store.http_validators()?,
            )
            .await?;
            for r in &outcome.results {
                let status = match &r.items {
                    Ok(items) => {
                        let new_items = store.record_items(&r.name, items, r.finished_at)?;
                        println!(
                            "{:20} {:>4} fetched {:>4} new",
                            r.name,
                            items.len(),
                            new_items
                        );
                        RunStatus::Ok {
                            fetched: items.len(),
                            new_items,
                        }
                    }
                    Err(e) => {
                        println!("{:20} ERROR {e:#}", r.name);
                        RunStatus::Failed(format!("{e:#}"))
                    }
                };
                store.record_run(&r.name, r.started_at, r.finished_at, &status)?;
            }
            store.save_http_validators(&outcome.validators)?;
            println!("{:20} {:>4} items stored", "total", store.item_count()?);
            Ok(exit_code(&outcome.results))
        }
        Command::Classify {
            limit,
            since,
            model,
            llama_server,
        } => {
            let llm = config.llm(model.as_deref(), llama_server.as_deref())?;
            let store = open_store()?;
            let limit = limit.unwrap_or(config.classify.limit);
            let ok = classify::run(&store, &config, &llm, Utc::now() - since, limit).await?;
            Ok(if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(EXIT_PARTIAL)
            })
        }
        Command::Digest {
            date,
            no_summary,
            model,
            llama_server,
        } => {
            let llm = if no_summary {
                None
            } else {
                Some(config.llm(model.as_deref(), llama_server.as_deref())?)
            };
            let mut store = open_store()?;
            let date = date.unwrap_or_else(|| Utc::now().date_naive());
            digest::run(&mut store, &config, llm.as_ref(), date).await?;
            digest::render(&store, &config, &feeds_dir)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Render => {
            digest::render(&open_store()?, &config, &feeds_dir)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Serve { listen } => {
            serve::serve(&feeds_dir, &listen).await?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Sources => {
            let store = open_store()?;
            let now = Utc::now();
            let status = store.source_status()?;
            println!(
                "{:20} {:>6}  {:>8}  {:>8}  error",
                "source", "items", "last ok", "failures"
            );
            for s in &config.sources {
                match status.iter().find(|st| st.source == s.name) {
                    Some(st) => println!(
                        "{:20} {:>6}  {:>8}  {:>8}  {}",
                        st.source,
                        st.items,
                        st.last_ok.map_or("never".into(), |t| probe::age(now - t)),
                        st.failures,
                        st.last_error.as_deref().unwrap_or(""),
                    ),
                    None => println!("{:20} {:>6}  {:>8}  {:>8}", s.name, 0, "never", 0),
                }
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn exit_code(results: &[fetch::SourceResult]) -> ExitCode {
    if results.iter().any(|r| r.items.is_err()) {
        ExitCode::from(EXIT_PARTIAL)
    } else {
        ExitCode::SUCCESS
    }
}

fn parse_window(s: &str) -> anyhow::Result<TimeDelta> {
    let (num, unit) = s.split_at(s.len().saturating_sub(1));
    let n: i64 = num
        .parse()
        .with_context(|| format!("invalid window {s:?}"))?;
    match unit {
        "m" => Ok(TimeDelta::minutes(n)),
        "h" => Ok(TimeDelta::hours(n)),
        "d" => Ok(TimeDelta::days(n)),
        _ => anyhow::bail!("window must end with m, h, or d: {s:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_window() {
        assert_eq!(parse_window("30m").unwrap(), TimeDelta::minutes(30));
        assert_eq!(parse_window("6h").unwrap(), TimeDelta::hours(6));
        assert_eq!(parse_window("2d").unwrap(), TimeDelta::days(2));
        assert!(parse_window("2w").is_err());
        assert!(parse_window("h").is_err());
    }
}
