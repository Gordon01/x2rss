use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use chrono::{DateTime, NaiveDate, Utc};

use crate::classify::Topic;
use crate::llm::ChatRequest;

/// One source's view of an item.
#[derive(Debug, Clone, PartialEq)]
pub struct Observation {
    pub source: String,
    pub score: Option<u64>,
    pub comments: Option<u64>,
    pub discussion_url: Option<String>,
}

/// A classified item eligible for a digest.
#[derive(Debug, Clone, PartialEq)]
pub struct DigestCandidate {
    pub item_id: i64,
    pub title: String,
    pub url: String,
    pub excerpt: String,
    pub author: Option<String>,
    pub published_at: DateTime<Utc>,
    /// Topics from classification, primary first.
    pub topics: Vec<String>,
    pub interest: u8,
    pub observations: Vec<Observation>,
}

impl DigestCandidate {
    /// Primary topic, if any.
    pub fn primary_topic(&self) -> Option<&str> {
        self.topics.first().map(String::as_str)
    }
}

/// A stored digest of one topic and date.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredDigest {
    pub topic: String,
    pub date: NaiveDate,
    pub created_at: DateTime<Utc>,
    pub html: String,
}

/// Inputs for ranking.
#[derive(Debug, Clone, Default)]
pub struct Ranking {
    /// 90th-percentile score per scored source.
    pub p90: HashMap<String, f64>,
    /// Weight per unscored source; missing sources weigh 1.0.
    pub weights: HashMap<String, f64>,
}

impl Ranking {
    /// Builds ranking inputs from recent scores per source.
    pub fn new(scores: &HashMap<String, Vec<u64>>, weights: HashMap<String, f64>) -> Self {
        let p90 = scores
            .iter()
            .filter_map(|(s, v)| percentile(v, 0.9).map(|p| (s.clone(), p.max(1.0))))
            .collect();
        Self { p90, weights }
    }

    /// Source-normalized popularity: about 1 for a source's top items, capped at 3.
    pub fn normalized_score(&self, c: &DigestCandidate) -> f64 {
        let best = c
            .observations
            .iter()
            .map(|o| match o.score {
                Some(score) => {
                    let p90 = self.p90.get(&o.source).copied().unwrap_or(1.0);
                    (score as f64 / p90).min(3.0)
                }
                None => self.weights.get(&o.source).copied().unwrap_or(1.0) * 0.5,
            })
            .fold(0.0, f64::max);
        let sources: HashSet<_> = c.observations.iter().map(|o| &o.source).collect();
        best + 0.25 * (sources.len().saturating_sub(1)) as f64
    }

    /// Final rank combining popularity and LLM interest.
    pub fn rank(&self, c: &DigestCandidate) -> f64 {
        self.normalized_score(c) * (0.5 + f64::from(c.interest) / 10.0)
    }
}

fn percentile(values: &[u64], p: f64) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut v = values.to_vec();
    v.sort_unstable();
    let idx = ((v.len() - 1) as f64 * p).round() as usize;
    Some(v[idx] as f64)
}

/// Picks up to `limit` items whose primary topic is `topic`, best first, skipping near-duplicates.
pub fn select<'a>(
    candidates: &'a [DigestCandidate],
    topic: &str,
    min_interest: u8,
    limit: usize,
    ranking: &Ranking,
) -> Vec<&'a DigestCandidate> {
    let mut ranked: Vec<_> = candidates
        .iter()
        .filter(|c| c.primary_topic() == Some(topic) && c.interest >= min_interest)
        .map(|c| (ranking.rank(c), c))
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.item_id.cmp(&b.1.item_id)));

    let mut picked: Vec<&DigestCandidate> = Vec::new();
    let mut seen: Vec<HashSet<String>> = Vec::new();
    for (_, c) in ranked {
        let words = title_words(&c.title);
        if seen.iter().any(|w| similarity(w, &words) >= 0.6) {
            continue;
        }
        seen.push(words);
        picked.push(c);
        if picked.len() == limit {
            break;
        }
    }
    picked
}

fn title_words(title: &str) -> HashSet<String> {
    title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 2)
        .map(str::to_lowercase)
        .collect()
}

fn similarity(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    let union = a.union(b).count();
    if union == 0 {
        return 0.0;
    }
    a.intersection(b).count() as f64 / union as f64
}

/// Builds the summary request for a topic's selected items.
pub fn summary_request(name: &str, topic: &Topic, items: &[&DigestCandidate]) -> ChatRequest {
    let mut list = String::new();
    for (n, c) in items.iter().enumerate() {
        let sources: Vec<_> = c.observations.iter().map(|o| o.source.as_str()).collect();
        let _ = writeln!(list, "[{}] {} ({})", n + 1, c.title, sources.join(", "));
        let excerpt: String = c.excerpt.chars().take(200).collect();
        if !excerpt.is_empty() {
            let _ = writeln!(list, "    {excerpt}");
        }
    }
    ChatRequest {
        system: None,
        user: format!(
            "Today's top items for the topic '{name}' ({}):\n{list}\n\
             Write 3 to 5 short bullet points summarizing the most notable news for an engineer. \
             Cite items by their number like [2]. Only state facts present in the items. \
             No introduction, no conclusion.",
            topic.description
        ),
        schema: None,
        temperature: 0.3,
        max_tokens: 400,
    }
}

/// Renders a digest as HTML: optional summary bullets, then the numbered item list.
pub fn render_html(summary: Option<&str>, items: &[&DigestCandidate]) -> String {
    let mut html = String::new();
    let bullets: Vec<&str> = summary
        .into_iter()
        .flat_map(str::lines)
        .map(|l| l.trim().trim_start_matches(['*', '-', '•']).trim())
        .filter(|l| !l.is_empty())
        .collect();
    if !bullets.is_empty() {
        html.push_str("<ul>\n");
        for b in bullets {
            let _ = writeln!(html, "<li>{}</li>", escape(&strip_markdown(b)));
        }
        html.push_str("</ul>\n");
    }
    html.push_str("<ol>\n");
    for c in items {
        let _ = write!(
            html,
            "<li><a href=\"{}\">{}</a><br>",
            escape(&c.url),
            escape(&c.title)
        );
        let mut meta: Vec<String> = Vec::new();
        for o in &c.observations {
            let mut m = escape(&o.source);
            if let Some(s) = o.score {
                let _ = write!(m, " {s}↑");
            }
            if let Some(n) = o.comments {
                let _ = write!(m, " {n}💬");
            }
            if let Some(d) = &o.discussion_url {
                m = format!("<a href=\"{}\">{m}</a>", escape(d));
            }
            meta.push(m);
        }
        if let Some(a) = &c.author {
            meta.push(format!("by {}", escape(a)));
        }
        let _ = write!(html, "<small>{}</small>", meta.join(" · "));
        let excerpt: String = c.excerpt.chars().take(240).collect();
        if !excerpt.is_empty() {
            let ellipsis = if c.excerpt.chars().count() > 240 {
                "…"
            } else {
                ""
            };
            let _ = write!(html, "<br>{}{ellipsis}", escape(&excerpt));
        }
        html.push_str("</li>\n");
    }
    html.push_str("</ol>\n");
    html
}

fn strip_markdown(s: &str) -> String {
    s.replace("**", "").replace('`', "")
}

/// Escapes text for HTML and XML.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(
        id: i64,
        title: &str,
        topic: &str,
        interest: u8,
        obs: &[(&str, Option<u64>)],
    ) -> DigestCandidate {
        DigestCandidate {
            item_id: id,
            title: title.into(),
            url: format!("https://e.dev/{id}"),
            excerpt: String::new(),
            author: None,
            published_at: Utc::now(),
            topics: vec![topic.into()],
            interest,
            observations: obs
                .iter()
                .map(|(s, score)| Observation {
                    source: (*s).into(),
                    score: *score,
                    comments: None,
                    discussion_url: None,
                })
                .collect(),
        }
    }

    fn ranking() -> Ranking {
        let scores = HashMap::from([("hn".to_owned(), (1..=100).collect::<Vec<u64>>())]);
        Ranking::new(&scores, HashMap::from([("lwn".to_owned(), 2.0)]))
    }

    #[test]
    fn normalizes_scores() {
        let r = ranking();
        assert_eq!(r.p90["hn"], 90.0);
        assert_eq!(
            r.normalized_score(&cand(1, "a", "t", 5, &[("hn", Some(45))])),
            0.5
        );
        assert_eq!(
            r.normalized_score(&cand(1, "a", "t", 5, &[("hn", Some(900))])),
            3.0
        );
        assert_eq!(
            r.normalized_score(&cand(1, "a", "t", 5, &[("lwn", None)])),
            1.0
        );
        assert_eq!(
            r.normalized_score(&cand(1, "a", "t", 5, &[("rss", None)])),
            0.5
        );
        let both = cand(1, "a", "t", 5, &[("hn", Some(45)), ("lwn", None)]);
        assert_eq!(r.normalized_score(&both), 1.25);
    }

    #[test]
    fn selects_by_topic_interest_and_rank() {
        let c = [
            cand(1, "Rust 1.99 released", "rust", 8, &[("hn", Some(90))]),
            cand(
                2,
                "Rust 1.99 is released today",
                "rust",
                8,
                &[("hn", Some(10))],
            ),
            cand(3, "Some rust opinion", "rust", 3, &[("hn", Some(90))]),
            cand(4, "Kernel news", "linux", 9, &[("hn", Some(90))]),
            cand(5, "Async traits deep dive", "rust", 6, &[("hn", Some(45))]),
        ];
        let picked: Vec<_> = select(&c, "rust", 4, 10, &ranking())
            .iter()
            .map(|c| c.item_id)
            .collect();
        assert_eq!(
            picked,
            [1, 5],
            "near-duplicate 2, low interest 3, other topic 4 dropped"
        );
        assert_eq!(select(&c, "rust", 4, 1, &ranking()).len(), 1);
    }

    #[test]
    fn renders_html() {
        let mut c = cand(1, "A <b> title", "rust", 8, &[("hn", Some(90))]);
        c.observations[0].comments = Some(3);
        c.observations[0].discussion_url = Some("https://news.ycombinator.com/item?id=1".into());
        c.excerpt = "x".repeat(300);
        let html = render_html(Some("* **First** point [1]\n\n- second"), &[&c]);
        assert!(html.starts_with("<ul>\n<li>First point [1]</li>\n<li>second</li>\n</ul>\n<ol>\n"));
        assert!(html.contains("<a href=\"https://e.dev/1\">A &lt;b&gt; title</a>"));
        assert!(html.contains("<a href=\"https://news.ycombinator.com/item?id=1\">hn 90↑ 3💬</a>"));
        assert!(html.contains(&format!("{}…", "x".repeat(240))));
        assert!(!render_html(None, &[&c]).contains("<ul>"));
    }

    #[test]
    fn builds_summary_request() {
        let c = cand(
            1,
            "Title",
            "rust",
            8,
            &[("hn", Some(1)), ("lobsters", Some(2))],
        );
        let topic = Topic {
            title: Some("Rust".into()),
            description: "Rust news".into(),
        };
        let r = summary_request("rust", &topic, &[&c]);
        assert!(r.user.contains("topic 'rust' (Rust news)"));
        assert!(r.user.contains("[1] Title (hn, lobsters)\n"));
    }
}
