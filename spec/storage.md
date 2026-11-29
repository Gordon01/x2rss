# Storage

SQLite at `/var/lib/x2rss/state.db`, accessed only by x2rss. Schema migrations are embedded and applied on startup.

| Table | Content |
| --- | --- |
| `items` | Canonical URL, title, excerpt, author, published/first-seen times, language. |
| `observations` | Item id, source, source-native id, discussion URL, score, comments, tags, topic hint, last updated. |
| `classifications` | Item id, model id, topics, interest. |
| `digests` | Topic, date, rendered HTML, item ids. |
| `source_runs` | Source, time, status, item count, error. |
| `http_cache` | URL, ETag, Last-Modified. |

Retention: items and observations older than `retentionDays` (default 60) are deleted unless referenced by a digest still in a feed.

Feeds are written to `/var/lib/x2rss/feeds/`; they are derived data and can be regenerated from `digests`.
