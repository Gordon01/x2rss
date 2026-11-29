# Pipeline

```
 sources ──fetch (every 3 h)──► SQLite ──digest (daily)──► feeds/*.xml ──► nginx
                                  │                ▲
                                  └── llama.cpp ───┘ (one-shot subprocess)
```

## 1. Fetch (every 3 h)

1. For each enabled source, fetch new items since its last successful run (or 24 h).
2. Canonicalize URLs and upsert items; refresh `score` and `comments` of items already stored, since scores grow after first sight.
3. Record per-source status and timing.

## 2. Filter (daily)

Window: items first seen since the previous digest. Drop:

- items already published in any digest;
- non-English items (source language field, or a cheap ASCII/stop-word heuristic for feeds);
- items with empty titles;
- Hacker News items below `min_score`.

## 3. Rank (daily, no LLM)

Normalized score per item:

- Scored sources: `score / p90(score of that source over the last 14 days)`, capped at 3, so a source's top items score about 1.
- Feeds: `weight × 0.5`.
- Bonus: +0.25 per additional source that linked the same URL.
- Recency decay: × 0.5 for items older than 24 h at digest time.

The top `classifyLimit` items (default 150) proceed. Items with `topic_hint` skip classification but still receive an interest score.

## 4. Classify (Qwen3-1.7B)

Per item, input is the topic list with descriptions plus title, excerpt, source, and tags. Output, constrained by a llama.cpp JSON grammar:

```json
{ "topics": ["rust"], "interest": 7 }
```

- `topics` may be empty; such items are dropped unless `misc` is enabled.
- `interest` 0–10: novelty and significance for a technical reader.
- Results are cached per item and model, so re-runs do not repeat work.

## 5. Select

Per topic: final rank = `normalized score × (0.5 + interest / 10)`; take the top `postsPerDigest` (default 10). Near-duplicate titles within a topic are collapsed.

## 6. Summarize (Qwen3-4B)

Per topic with selected items: 3–5 bullets highlighting the notable news, each citing item numbers like `[3]`. Topics with no items emit nothing that day.

## 7. Render

- Atom feed per topic at `feeds/<topic>.xml`, keeping the last `feedDays` (default 30) items.
- Item title: `<Topic> digest — YYYY-MM-DD`; id: `tag:x2rss,<date>:<topic>`.
- Content (HTML): summary bullets, then a numbered list of items, each with title link, source, author, score, and discussion link.
- `feeds/index.opml` lists all topic feeds.
- Writes are atomic (temp file + rename).

## Failure handling

- Source failure: skip, log, continue. If a source fails for 3 days, the next digest of each topic gets a short note at the end.
- LLM failure or timeout: use score-only ranking, omit the summary, keep publishing.
- Digest runs are idempotent per date: re-running replaces that date's item.

## LLM budget

Classification: ~150 items × ~250 prompt tokens + ~20 output tokens. Summaries: 5 topics × ~2k prompt tokens + ~200 output tokens. Target under 30 minutes per day on 2 vCPUs; the exact model is chosen after benchmarking on `cloud`.
