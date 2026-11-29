# Sources

Every source implements one trait and produces `Item`s. Network access goes through a shared HTTP client with an optional proxy.

## Item

| Field | Description |
| --- | --- |
| `source` | Source instance name, e.g. `hn`, `lobsters`, `rss:lwn`. |
| `id` | Stable id within the source. |
| `url` | Link to the content (article, post). |
| `discussion_url` | Comments page, if different from `url`. |
| `title` | Title; for social posts, the first line of text. |
| `excerpt` | Up to ~500 characters of text or summary. |
| `author` | Display name or handle. |
| `published_at` | Publication time (UTC). |
| `score` | Source-native engagement (points, likes + reposts, ...); `None` for feeds. |
| `comments` | Comment count if known. |
| `tags` | Source-provided tags. |
| `topic_hint` | Topic assigned by configuration or tag mapping; skips LLM classification when set. |

Items with the same canonical URL (scheme/`www`/tracking parameters stripped) from different sources are merged, keeping the highest normalized score and all discussion links.

## Common options

Every source has `name`, `kind`, and optional `topic` (sets the topic hint of all its items unless the source sets a more specific one) and `proxy`.

## Source kinds

### Hacker News

- API: `https://hn.algolia.com/api/v1/search?tags=front_page` and `search_by_date?tags=story&numericFilters=points>N,created_at_i>T`.
- Score: points; comments: `num_comments`; discussion: `https://news.ycombinator.com/item?id=<id>`.
- Options: `min_score` (default 100).

### Lobsters

- API: `https://lobste.rs/hottest.json`, `https://lobste.rs/newest.json`.
- Score: `score`; comments: `comment_count`; discussion: `comments_url`; tags: `tags`.
- Options: `tag_topics` mapping tag to topic; unmapped items go to LLM classification.

### Bluesky

- API: `https://api.bsky.app/xrpc/app.bsky.feed.searchPosts?q=<query>&sort=top&lang=en&since=<t>` (unauthenticated).
- Score: `likeCount + 2 * repostCount + quoteCount`; url: `https://bsky.app/profile/<handle>/post/<rkey>`.
- Options: `queries` (list of search strings), `min_score` (default 10).
- Fallback: `app.bsky.feed.getAuthorFeed` for a list of handles, validated with `com.atproto.identity.resolveHandle`.

### Mastodon

- API: `https://<instance>/api/v1/timelines/tag/<tag>?limit=40`.
- Score: `favourites_count + 2 * reblogs_count`; excerpt: `content` with HTML stripped; link card URL used as `url` when present, status URL as `discussion_url`.
- Options: `instance`, `tags`, `min_score` (default 2). Non-`en` statuses are dropped.

### RSS/Atom

- Any RSS 2.0 or Atom feed.
- No score; ranking relies on the LLM interest score and per-feed weight.
- Options: `url`, `weight` (default 1.0).
- Entries without a date are always returned; storage deduplicates them.

## Initial source list

All URLs verified from `cloud` on 2026-11-30. The Register was dropped: it serves an HTML bot challenge instead of its feed.

| Name | Kind | Target | Topic |
| --- | --- | --- | --- |
| `hn` | Hacker News | stories with `min_score = 100` | LLM |
| `lobsters` | Lobsters | hottest | tag map below, else LLM |
| `bsky-rust`, `bsky-linux`, `bsky-ai` | Bluesky | `rustlang`, `rust language`; `linux kernel`, `nixos`; `"open weights"`, `llama.cpp`, `"hugging face"` | per source |
| `fosstodon` | Mastodon | fosstodon.org: `rust`, `rustlang`, `linux`, `nixos` | per tag |
| `hachyderm` | Mastodon | hachyderm.io: `llm`, `ai`, `hardware` | per tag |
| `twir` | RSS | `https://this-week-in-rust.org/atom.xml` | rust |
| `rust-blog` | RSS | `https://blog.rust-lang.org/feed.xml` | rust |
| `inside-rust` | RSS | `https://blog.rust-lang.org/inside-rust/feed.xml` | rust |
| `lwn` | RSS | `https://lwn.net/headlines/rss` | linux |
| `kernel` | RSS | `https://www.kernel.org/feeds/kdist.xml` | linux |
| `nixos-announce` | RSS | `https://discourse.nixos.org/c/announcements/8.rss` | linux |
| `phoronix` | RSS | `https://www.phoronix.com/rss.php` | LLM (computers/linux) |
| `simonw` | RSS | `https://simonwillison.net/atom/everything/` | ai |
| `hf-blog` | RSS | `https://huggingface.co/blog/feed.xml` | ai |
| `ars` | RSS | `https://feeds.arstechnica.com/arstechnica/index` | LLM |

Lobsters tag map: `rust` → rust; `linux`, `nix`, `unix` → linux; `ai`, `ml` → ai; `hardware`, `retrocomputing` → computers; everything else → LLM.

## Politeness

- `User-Agent: x2rss/<version> (+<homepage>)`.
- One request at a time per host, at least 1 s apart; honor `Retry-After`.
- Conditional GET (`ETag`/`Last-Modified`) for RSS.
- Timeouts, connection errors, and 5xx responses are retried once after 5 s.
- A failing source is logged and skipped; others continue.
