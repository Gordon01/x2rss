mod config;
mod probe;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use chrono::{TimeDelta, Utc};
use clap::{Parser, Subcommand};

use crate::config::Config;

/// Daily per-topic RSS digests of tech news.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Config file; defaults to the built-in source list.
    #[arg(long, global = true)]
    config: Option<PathBuf>,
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
}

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
    match cli.command {
        Command::Probe {
            source,
            since,
            json,
        } => {
            let now = Utc::now();
            let results = probe::fetch_all(&config, source.as_deref(), now - since).await?;
            if json {
                probe::print_json(&results)?;
            } else {
                probe::print_table(&results, now);
            }
            let failed = results.iter().any(|r| r.items.is_err());
            Ok(if failed {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            })
        }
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
