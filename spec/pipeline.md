# Pipeline

```
           every 3 h                                 daily
 sources ──► fetch ──► classify ──► SQLite ──► digest (select, summarize, render) ──► feeds/*.xml ──► nginx
                          │                       │
                          └──── llama-server ─────┘ (started on demand, stopped after)
```

## 1. Fetch (every 3 h)

1. For each enabled source, fetch items published in the last `fetch_window` (default 48 h).
2. Canonicalize URLs and upsert items; refresh `score` and `comments` of items already stored, since scores grow after first sight.
3. Record per-source run status and timing.

## 2. Classify (after every fetch)

Classification runs right after each fetch, so the CPU cost is spread over the day in small batches.

### Candidates

Unclassified items first seen within `fetch_window`. Unscored items (curated feeds) come first, then items by score relative to the average score of their source, so sources with different scales compete fairly. Items that never make the cut age out of the window unclassified and are not published. At most `classify.limit` (default 40) per run; the rest wait for the next run.

### Pre-filter (no LLM)

Recorded as `topics = [], interest = 0` with model `prefilter`, so they are not retried:

- titles shorter than 15 characters with an empty excerpt;
- titles starting with `@` or `RE:` (replies and mentions).

### LLM

Per item, the prompt contains the topic list with descriptions, then source, topic hint, title, and up to 400 characters of excerpt. Output is constrained by a JSON schema:

```json
{ "topics": ["rust"], "interest": 7 }
```

- `topics` may be empty; such items are not published unless `misc` is enabled.
- `interest` 0–10: novelty and significance for an engineer; jokes, opinions without news, politics, and personal posts score 0–2.
- Results are stored per item with the model name.

## 3. Select (daily)

Window: items first seen since the previous digest that were not published before.

Normalized score per item:

- Scored sources: `score / p90(score of that source over the last 14 days)`, capped at 3, so a source's top items score about 1.
- Feeds: `weight × 0.5`.
- Bonus: +0.25 per additional source that linked the same URL.

Per topic: final rank = `normalized score × (0.5 + interest / 10)`; items with `interest < classify.min_interest` (default 4) are dropped; take the top `posts_per_digest` (default 10). Near-duplicate titles within a topic are collapsed.

## 4. Summarize (daily)

Per topic with selected items: 3–5 bullets highlighting the notable news, each citing item numbers like `[3]`. Topics with no items emit nothing that day.

## 5. Render

- Atom feed per topic at `feeds/<topic>.xml`, keeping the last `feed_days` (default 30) items.
- Item title: `<Topic> digest — YYYY-MM-DD`; id: `tag:x2rss,<date>:<topic>`.
- Content (HTML): summary bullets, then a numbered list of items, each with title link, source, author, score, and discussion link.
- `feeds/index.opml` lists all topic feeds.
- Writes are atomic (temp file + rename).

## Failure handling

- Source failure: skip, log, continue. If a source fails for 3 days, the next digest of each topic gets a short note at the end.
- LLM failure or timeout during classification: items stay unclassified and are retried next run.
- LLM failure during the digest: score-only ranking over classified items, no summary, keep publishing.
- Digest runs are idempotent per date: re-running replaces that date's item.

## LLM

Model: Qwen3.5-4B Q4_K_M (2.7 GB), served by `llama-server` with thinking disabled, temperature 0 for classification and 0.3 for summaries.

Measured on `cloud` (2 vCPU Cascade Lake, AVX-512) on 2026-11-30:

| Model | Prompt t/s | Generation t/s | Classify per item | Summary per topic |
| --- | --- | --- | --- | --- |
| Qwen3.5-2B Q4_K_M | 52 | 8.4 | ~5 s | — |
| Qwen3.5-4B Q4_K_M | 16 | 4.4 | ~13 s | ~55 s |

The 2B model gave nearly every item a topic and interest 6–8, so it cannot separate news from noise; the 4B model scored noise 0–3 and news 6–8. Daily budget with 4B: ~150 items × 13 s ≈ 32 min spread over 8 fetch runs (~4 min each), plus ~5 min of summaries.
