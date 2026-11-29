use std::path::{Path, PathBuf};

use anyhow::Context;
use serde::Deserialize;
use x2rss_sources::SourceConfig;

/// Built-in source list.
const DEFAULT_SOURCES: &str = include_str!("../../../config/sources.toml");

/// x2rss configuration file.
#[derive(Debug, Deserialize)]
pub struct Config {
    /// Directory for the database; see [`Config::state_dir`].
    state_dir: Option<PathBuf>,
    /// Proxy for all sources unless a source sets its own.
    pub proxy: Option<String>,
    pub sources: Vec<SourceConfig>,
}

impl Config {
    /// Loads `path`, or the built-in defaults if `None`.
    pub fn load(path: Option<&Path>) -> anyhow::Result<Self> {
        let config: Self = match path {
            Some(p) => {
                let text = std::fs::read_to_string(p)
                    .with_context(|| format!("reading {}", p.display()))?;
                toml::from_str(&text).with_context(|| format!("parsing {}", p.display()))?
            }
            None => toml::from_str(DEFAULT_SOURCES).context("parsing built-in sources")?,
        };
        let mut names: Vec<_> = config.sources.iter().map(|s| s.name.as_str()).collect();
        names.sort_unstable();
        if let Some(w) = names.windows(2).find(|w| w[0] == w[1]) {
            anyhow::bail!("duplicate source name {:?}", w[0]);
        }
        Ok(config)
    }

    /// State directory: `override_dir`, else the config value, else systemd's
    /// `$STATE_DIRECTORY`, else `./x2rss-state`.
    pub fn state_dir(&self, override_dir: Option<&Path>) -> PathBuf {
        override_dir
            .map(Path::to_owned)
            .or_else(|| self.state_dir.clone())
            .or_else(|| std::env::var_os("STATE_DIRECTORY").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("x2rss-state"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_defaults() {
        let c = Config::load(None).unwrap();
        assert!(c.sources.len() > 10);
        assert!(c.proxy.is_none());
    }
}
