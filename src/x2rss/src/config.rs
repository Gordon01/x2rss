use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Context;
use serde::Deserialize;
use x2rss_core::classify::Topic;
use x2rss_core::llm::LlmConfig;
use x2rss_sources::SourceConfig;

/// Built-in configuration.
const DEFAULT_CONFIG: &str = include_str!("../../../config/default.toml");

/// x2rss configuration file.
#[derive(Debug, Deserialize)]
pub struct Config {
    /// Directory for the database; see [`Config::state_dir`].
    state_dir: Option<PathBuf>,
    /// Proxy for all sources unless a source sets its own.
    pub proxy: Option<String>,
    #[serde(default)]
    pub topics: BTreeMap<String, Topic>,
    pub sources: Vec<SourceConfig>,
    llm: Option<LlmSection>,
    #[serde(default)]
    pub classify: ClassifySection,
}

#[derive(Debug, Deserialize)]
struct LlmSection {
    #[serde(default = "default_server")]
    server: PathBuf,
    model: Option<PathBuf>,
    #[serde(default = "default_threads")]
    threads: usize,
    #[serde(default = "default_context")]
    context: usize,
}

/// Classification settings.
#[derive(Debug, Deserialize)]
pub struct ClassifySection {
    /// Items classified per run.
    #[serde(default = "default_classify_limit")]
    pub limit: usize,
}

impl Default for ClassifySection {
    fn default() -> Self {
        Self {
            limit: default_classify_limit(),
        }
    }
}

fn default_server() -> PathBuf {
    "llama-server".into()
}

fn default_threads() -> usize {
    2
}

fn default_context() -> usize {
    4096
}

fn default_classify_limit() -> usize {
    40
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
            None => toml::from_str(DEFAULT_CONFIG).context("parsing built-in config")?,
        };
        let mut names: Vec<_> = config.sources.iter().map(|s| s.name.as_str()).collect();
        names.sort_unstable();
        if let Some(w) = names.windows(2).find(|w| w[0] == w[1]) {
            anyhow::bail!("duplicate source name {:?}", w[0]);
        }
        for s in &config.sources {
            if let Some(t) = s.topic.as_ref().filter(|t| !config.topics.contains_key(*t)) {
                anyhow::bail!("source {:?} has unknown topic {t:?}", s.name);
            }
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

    /// LLM settings; `model` and `server` override the config file.
    pub fn llm(&self, model: Option<&Path>, server: Option<&Path>) -> anyhow::Result<LlmConfig> {
        let section = self.llm.as_ref();
        let model = model
            .map(Path::to_owned)
            .or_else(|| section.and_then(|s| s.model.clone()))
            .context("no model: set llm.model in the config or pass --model")?;
        Ok(LlmConfig {
            server: server
                .map(Path::to_owned)
                .or_else(|| section.map(|s| s.server.clone()))
                .unwrap_or_else(default_server),
            model,
            threads: section.map_or_else(default_threads, |s| s.threads),
            context: section.map_or_else(default_context, |s| s.context),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_defaults() {
        let c = Config::load(None).unwrap();
        assert!(c.sources.len() > 10);
        assert_eq!(c.topics.len(), 5);
        assert!(c.proxy.is_none());
        assert_eq!(c.classify.limit, 40);
        assert!(c.llm(None, None).is_err());
        let llm = c.llm(Some(Path::new("/m.gguf")), None).unwrap();
        assert_eq!(llm.server, Path::new("llama-server"));
        assert_eq!(llm.threads, 2);
    }
}
