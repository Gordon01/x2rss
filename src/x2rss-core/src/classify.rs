use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::llm::ChatRequest;

/// A digest topic.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Topic {
    /// Human title used in the feed.
    pub title: Option<String>,
    /// Natural-language description used in prompts.
    pub description: String,
}

/// An item awaiting classification.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub item_id: i64,
    pub title: String,
    pub excerpt: String,
    /// Sources that reported the item.
    pub sources: Vec<String>,
    pub topic_hint: Option<String>,
    pub score: Option<u64>,
}

/// LLM verdict for one item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classification {
    pub topics: Vec<String>,
    pub interest: u8,
}

/// Model name recorded for items rejected without the LLM.
pub const PREFILTER_MODEL: &str = "prefilter";

const EXCERPT_CHARS: usize = 400;

/// Returns `false` for items not worth an LLM call: replies, mentions, and bare short titles.
pub fn worth_classifying(c: &Candidate) -> bool {
    let title = c.title.trim();
    if title.starts_with('@') || title.starts_with("RE:") {
        return false;
    }
    title.chars().count() >= 15 || !c.excerpt.trim().is_empty()
}

/// Builds the classification request for `c`.
pub fn request(topics: &BTreeMap<String, Topic>, c: &Candidate) -> ChatRequest {
    let topic_list: String = topics
        .iter()
        .map(|(name, t)| format!("- {name}: {}\n", t.description))
        .collect();
    let system = format!(
        "You classify tech news items for a technical reader.\nTopics:\n{topic_list}\
         Return at most 2 matching topics, the primary one first, or none; and interest 0-10: how novel and significant \
         the item is for an engineer. Jokes, opinions without news, politics, and personal posts \
         get 0-2 and usually no topic."
    );
    let mut user = format!("Source: {}\n", c.sources.join(", "));
    if let Some(hint) = &c.topic_hint {
        user.push_str(&format!("Source topic: {hint}\n"));
    }
    user.push_str(&format!("Title: {}\n", c.title));
    let excerpt: String = c.excerpt.chars().take(EXCERPT_CHARS).collect();
    user.push_str(&excerpt);

    ChatRequest {
        system: Some(system),
        user,
        schema: Some(schema(topics)),
        temperature: 0.0,
        max_tokens: 60,
    }
}

fn schema(topics: &BTreeMap<String, Topic>) -> Value {
    json!({
        "type": "object",
        "properties": {
            "topics": {
                "type": "array",
                "items": {"enum": topics.keys().collect::<Vec<_>>()},
                "maxItems": 2,
            },
            "interest": {"type": "integer", "minimum": 0, "maximum": 10},
        },
        "required": ["topics", "interest"],
    })
}

/// Parses the model output, dropping unknown and duplicate topics and clamping interest.
pub fn parse(topics: &BTreeMap<String, Topic>, output: &str) -> Option<Classification> {
    #[derive(Deserialize)]
    struct Raw {
        topics: Vec<String>,
        interest: i64,
    }
    let raw: Raw = serde_json::from_str(output.trim()).ok()?;
    let mut found: Vec<String> = Vec::new();
    for t in raw.topics {
        if topics.contains_key(&t) && !found.contains(&t) && found.len() < 2 {
            found.push(t);
        }
    }
    Some(Classification {
        topics: found,
        interest: raw.interest.clamp(0, 10) as u8,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn topics() -> BTreeMap<String, Topic> {
        ["ai", "rust"]
            .into_iter()
            .map(|n| {
                (
                    n.to_owned(),
                    Topic {
                        title: Some(n.to_uppercase()),
                        description: format!("{n} news"),
                    },
                )
            })
            .collect()
    }

    fn candidate(title: &str, excerpt: &str) -> Candidate {
        Candidate {
            item_id: 1,
            title: title.into(),
            excerpt: excerpt.into(),
            sources: vec!["hn".into(), "lobsters".into()],
            topic_hint: Some("rust".into()),
            score: Some(10),
        }
    }

    #[test]
    fn prefilters() {
        assert!(worth_classifying(&candidate(
            "Rust 1.99 released today",
            ""
        )));
        assert!(worth_classifying(&candidate(
            "1/3",
            "A long thread about compilers"
        )));
        assert!(!worth_classifying(&candidate("1/3", "")));
        assert!(!worth_classifying(&candidate("@cstross", "")));
        assert!(!worth_classifying(&candidate(
            "RE: https://example.com/x",
            "text"
        )));
    }

    #[test]
    fn builds_request() {
        let r = request(&topics(), &candidate("Title", &"x".repeat(1000)));
        let system = r.system.unwrap();
        assert!(system.contains("- ai: ai news\n- rust: rust news\n"));
        assert!(
            r.user
                .starts_with("Source: hn, lobsters\nSource topic: rust\nTitle: Title\n")
        );
        assert_eq!(r.user.matches('x').count(), EXCERPT_CHARS);
        assert_eq!(
            r.schema.unwrap()["properties"]["topics"]["items"]["enum"],
            json!(["ai", "rust"])
        );
    }

    #[test]
    fn parses_output() {
        let c = parse(
            &topics(),
            r#" {"topics": ["rust", "go", "rust", "ai", "ai"], "interest": 12} "#,
        )
        .unwrap();
        assert_eq!(c.topics, ["rust", "ai"]);
        assert_eq!(c.interest, 10);
        assert!(parse(&topics(), "not json").is_none());
    }
}
