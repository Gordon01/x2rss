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
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Directory for the database; see [`Config::state_dir`].
    state_dir: Option<PathBuf>,
    /// Public base URL of the feeds, used in Atom self links and OPML.
    #[serde(default = "default_public_url")]
    pub public_url: String,
    /// Proxy for all sources unless a source sets its own.
    pub proxy: Option<String>,
    #[serde(default)]
    pub topics: BTreeMap<String, Topic>,
    pub sources: Vec<SourceConfig>,
    llm: Option<LlmSection>,
    #[serde(default)]
    pub classify: ClassifySection,
    #[serde(default)]
    pub digest: DigestSection,
}

/// Digest settings.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DigestSection {
    /// Items per topic digest.
    #[serde(default = "default_posts_per_digest")]
    pub posts_per_digest: usize,
    /// Minimum LLM interest for publication.
    #[serde(default = "default_min_interest")]
    pub min_interest: u8,
    /// Days of digests kept in each feed.
    #[serde(default = "default_feed_days")]
    pub feed_days: usize,
}

impl Default for DigestSection {
    fn default() -> Self {
        Self {
            posts_per_digest: default_posts_per_digest(),
            min_interest: default_min_interest(),
            feed_days: default_feed_days(),
        }
    }
}

fn default_public_url() -> String {
    "http://localhost".into()
}

fn default_posts_per_digest() -> usize {
    10
}

fn default_min_interest() -> u8 {
    4
}

fn default_feed_days() -> usize {
    30
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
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

fn merge_toml(default: &mut toml::Value, user: toml::Value) {
    let toml::Value::Table(d) = default else {
        return;
    };
    let toml::Value::Table(u) = user else {
        return;
    };
    for (key, value) in u {
        if key == "topics" || key == "sources" {
            d.insert(key, value);
            continue;
        }
        match (d.get_mut(&key), value) {
            (Some(toml::Value::Table(existing)), toml::Value::Table(incoming)) => {
                let mut nested = toml::Value::Table(existing.clone());
                merge_toml(&mut nested, toml::Value::Table(incoming));
                *existing = match nested {
                    toml::Value::Table(t) => t,
                    _ => unreachable!(),
                };
            }
            (_, incoming) => {
                d.insert(key, incoming);
            }
        }
    }
}

impl Config {
    /// Loads `path`, merging it over the built-in defaults if `Some`.
    pub fn load(path: Option<&Path>) -> anyhow::Result<Self> {
        let config: Self = match path {
            Some(p) => {
                let text = std::fs::read_to_string(p)
                    .with_context(|| format!("reading {}", p.display()))?;
                let mut default: toml::Value =
                    toml::from_str(DEFAULT_CONFIG).context("parsing built-in config")?;
                let user: toml::Value =
                    toml::from_str(&text).with_context(|| format!("parsing {}", p.display()))?;
                merge_toml(&mut default, user);
                default
                    .try_into()
                    .context("merging built-in and user config")?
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

    /// Ranking weights of unscored sources.
    pub fn source_weights(&self) -> std::collections::HashMap<String, f64> {
        self.sources
            .iter()
            .filter_map(|s| match s.kind {
                x2rss_sources::SourceKind::Rss { weight, .. } => Some((s.name.clone(), weight)),
                _ => None,
            })
            .collect()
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
    fn layers_user_over_defaults() {
        let dir = std::env::temp_dir().join(format!("x2rss-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.toml");
        std::fs::write(
            &p,
            "public_url = \"http://example:7337\"\n[digest]\nposts_per_digest = 3\n",
        )
        .unwrap();
        let c = Config::load(Some(&p)).unwrap();
        assert_eq!(c.public_url, "http://example:7337");
        assert_eq!(c.digest.posts_per_digest, 3);
        assert_eq!(c.digest.feed_days, 30);
        assert_eq!(c.topics.len(), 5);
        assert!(c.sources.len() > 10);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn replaces_sources_and_topics() {
        let dir = std::env::temp_dir().join(format!("x2rss-config-replace-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.toml");
        std::fs::write(
            &p,
            "[topics.rust]\ndescription = \"Rust only\"\n[[sources]]\nname = \"hn\"\nkind = \"hackernews\"\n",
        )
        .unwrap();
        let c = Config::load(Some(&p)).unwrap();
        assert_eq!(c.topics.len(), 1);
        assert_eq!(c.sources.len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn loads_defaults() {
        let c = Config::load(None).unwrap();
        assert!(c.sources.len() > 10);
        assert_eq!(c.topics.len(), 5);
        assert!(c.proxy.is_none());
        assert_eq!(c.classify.limit, 40);
        assert_eq!(c.digest.posts_per_digest, 10);
        assert_eq!(c.source_weights()["lwn"], 1.0);
        assert!(c.llm(None, None).is_err());
        let llm = c.llm(Some(Path::new("/m.gguf")), None).unwrap();
        assert_eq!(llm.server, Path::new("llama-server"));
        assert_eq!(llm.threads, 2);
    }
}
