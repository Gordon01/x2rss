use std::collections::HashMap;
use std::path::Path;

use chrono::{DateTime, NaiveDate, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use x2rss_sources::{Item, Validators};

use crate::canonical_url;
use crate::classify::{Candidate, Classification};
use crate::digest::{DigestCandidate, Observation, StoredDigest};

/// Storage errors.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error("database schema version {0} is newer than this x2rss supports")]
    NewerSchema(i64),
}

/// Ordered schema migrations; index + 1 is the resulting `user_version`.
const MIGRATIONS: &[&str] = &[
    r#"
CREATE TABLE items (
    id INTEGER PRIMARY KEY,
    canonical_url TEXT NOT NULL UNIQUE,
    url TEXT NOT NULL,
    title TEXT NOT NULL,
    excerpt TEXT NOT NULL,
    author TEXT,
    published_at TEXT NOT NULL,
    first_seen TEXT NOT NULL
);
CREATE TABLE observations (
    source TEXT NOT NULL,
    source_id TEXT NOT NULL,
    item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    discussion_url TEXT,
    score INTEGER,
    comments INTEGER,
    tags TEXT NOT NULL,
    topic_hint TEXT,
    first_seen TEXT NOT NULL,
    last_seen TEXT NOT NULL,
    PRIMARY KEY (source, source_id)
);
CREATE INDEX observations_item ON observations(item_id);
CREATE TABLE source_runs (
    id INTEGER PRIMARY KEY,
    source TEXT NOT NULL,
    started_at TEXT NOT NULL,
    finished_at TEXT NOT NULL,
    ok INTEGER NOT NULL,
    fetched INTEGER NOT NULL,
    new_items INTEGER NOT NULL,
    error TEXT
);
CREATE INDEX source_runs_source ON source_runs(source, finished_at);
CREATE TABLE http_cache (
    url TEXT PRIMARY KEY,
    etag TEXT,
    last_modified TEXT
);
"#,
    r#"
CREATE TABLE classifications (
    item_id INTEGER PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
    model TEXT NOT NULL,
    topics TEXT NOT NULL,
    interest INTEGER NOT NULL,
    classified_at TEXT NOT NULL
);
"#,
    r#"
CREATE TABLE digests (
    topic TEXT NOT NULL,
    date TEXT NOT NULL,
    created_at TEXT NOT NULL,
    summary TEXT,
    html TEXT NOT NULL,
    PRIMARY KEY (topic, date)
);
CREATE TABLE digest_items (
    topic TEXT NOT NULL,
    date TEXT NOT NULL,
    item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    PRIMARY KEY (topic, date, item_id),
    FOREIGN KEY (topic, date) REFERENCES digests(topic, date) ON DELETE CASCADE
);
CREATE INDEX digest_items_item ON digest_items(item_id);
"#,
];

/// Outcome of one source fetch, for [`Store::record_run`].
#[derive(Debug, Clone)]
pub enum RunStatus {
    Ok { fetched: usize, new_items: usize },
    Failed(String),
}

/// Recent state of one source.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceStatus {
    pub source: String,
    pub last_run: DateTime<Utc>,
    /// Error of the last run, if it failed.
    pub last_error: Option<String>,
    pub last_ok: Option<DateTime<Utc>>,
    /// Consecutive failed runs up to now.
    pub failures: u32,
    /// Items observed from this source in total.
    pub items: u64,
}

/// SQLite-backed state.
pub struct Store {
    conn: Connection,
}

impl Store {
    /// Opens or creates the database and applies pending migrations.
    pub fn open(path: &Path) -> Result<Self, Error> {
        Self::init(Connection::open(path)?)
    }

    /// Opens a fresh in-memory database.
    pub fn open_in_memory() -> Result<Self, Error> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self, Error> {
        conn.busy_timeout(std::time::Duration::from_secs(30))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let known = MIGRATIONS.len() as i64;
        if version > known {
            return Err(Error::NewerSchema(version));
        }
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", i as i64 + 1)?;
            tx.commit()?;
        }
        Ok(Self { conn })
    }

    /// Stores items from `source`, merging by canonical URL and refreshing scores.
    ///
    /// Returns the number of items not seen before from any source.
    pub fn record_items(
        &mut self,
        source: &str,
        items: &[Item],
        now: DateTime<Utc>,
    ) -> Result<usize, Error> {
        let tx = self.conn.transaction()?;
        let mut new_items = 0;
        for item in items {
            let key = canonical_url(&item.url);
            let existing: Option<i64> = tx
                .query_row(
                    "SELECT id FROM items WHERE canonical_url = ?1",
                    [&key],
                    |r| r.get(0),
                )
                .optional()?;
            let item_id = match existing {
                Some(id) => {
                    tx.execute(
                        "UPDATE items SET excerpt = ?2 WHERE id = ?1 AND excerpt = ''",
                        params![id, item.excerpt],
                    )?;
                    id
                }
                None => {
                    tx.execute(
                        "INSERT INTO items (canonical_url, url, title, excerpt, author, published_at, first_seen)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        params![key, item.url, item.title, item.excerpt, item.author, item.published_at, now],
                    )?;
                    new_items += 1;
                    tx.last_insert_rowid()
                }
            };
            tx.execute(
                "INSERT INTO observations
                   (source, source_id, item_id, discussion_url, score, comments, tags, topic_hint, first_seen, last_seen)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
                 ON CONFLICT (source, source_id) DO UPDATE SET
                   discussion_url = excluded.discussion_url,
                   score = excluded.score,
                   comments = excluded.comments,
                   tags = excluded.tags,
                   topic_hint = excluded.topic_hint,
                   last_seen = excluded.last_seen",
                params![
                    source,
                    item.id,
                    item_id,
                    item.discussion_url,
                    item.score.map(|s| s as i64),
                    item.comments.map(|c| c as i64),
                    serde_json::to_string(&item.tags).expect("tags serialize"),
                    item.topic_hint,
                    now,
                ],
            )?;
        }
        tx.commit()?;
        Ok(new_items)
    }

    /// Records the outcome of fetching `source`.
    pub fn record_run(
        &self,
        source: &str,
        started_at: DateTime<Utc>,
        finished_at: DateTime<Utc>,
        status: &RunStatus,
    ) -> Result<(), Error> {
        let (ok, fetched, new_items, error) = match status {
            RunStatus::Ok { fetched, new_items } => {
                (true, *fetched as i64, *new_items as i64, None)
            }
            RunStatus::Failed(e) => (false, 0, 0, Some(e.as_str())),
        };
        self.conn.execute(
            "INSERT INTO source_runs (source, started_at, finished_at, ok, fetched, new_items, error)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![source, started_at, finished_at, ok, fetched, new_items, error],
        )?;
        Ok(())
    }

    /// Returns the status of every source that has run at least once, by name.
    pub fn source_status(&self) -> Result<Vec<SourceStatus>, Error> {
        let mut stmt = self.conn.prepare(
            "SELECT r.source, r.finished_at, r.ok, r.error,
                    (SELECT MAX(finished_at) FROM source_runs WHERE source = r.source AND ok),
                    (SELECT COUNT(*) FROM source_runs WHERE source = r.source AND NOT ok AND finished_at >
                        COALESCE((SELECT MAX(finished_at) FROM source_runs WHERE source = r.source AND ok), '')),
                    (SELECT COUNT(*) FROM observations WHERE source = r.source)
             FROM source_runs r
             WHERE r.id = (SELECT MAX(id) FROM source_runs WHERE source = r.source)
             ORDER BY r.source",
        )?;
        let rows = stmt.query_map([], |r| {
            let ok: bool = r.get(2)?;
            Ok(SourceStatus {
                source: r.get(0)?,
                last_run: r.get(1)?,
                last_error: if ok { None } else { r.get(3)? },
                last_ok: r.get(4)?,
                failures: r.get(5)?,
                items: r.get::<_, i64>(6)?.max(0) as u64,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Returns all stored HTTP cache validators.
    pub fn http_validators(&self) -> Result<Vec<(String, Validators)>, Error> {
        let mut stmt = self
            .conn
            .prepare("SELECT url, etag, last_modified FROM http_cache")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get(0)?,
                Validators {
                    etag: r.get(1)?,
                    last_modified: r.get(2)?,
                },
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Saves HTTP cache validators, replacing existing entries for the same URLs.
    pub fn save_http_validators(&mut self, entries: &[(String, Validators)]) -> Result<(), Error> {
        let tx = self.conn.transaction()?;
        for (url, v) in entries {
            tx.execute(
                "INSERT OR REPLACE INTO http_cache (url, etag, last_modified) VALUES (?1, ?2, ?3)",
                params![url, v.etag, v.last_modified],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Returns unclassified items first seen at or after `since`.
    ///
    /// Unscored items (curated feeds) come first, then items by score relative to the average
    /// score of their source, so that sources with different scales compete fairly.
    pub fn classification_candidates(
        &self,
        since: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<Candidate>, Error> {
        let mut stmt = self.conn.prepare(
            "WITH source_avg AS (
                 SELECT source, MAX(AVG(score), 1.0) AS avg FROM observations
                 WHERE score IS NOT NULL GROUP BY source
             )
             SELECT i.id, i.title, i.excerpt, group_concat(o.source, ','), max(o.topic_hint), max(o.score),
                    max(o.score * 1.0 / a.avg) AS relative
             FROM items i
             JOIN observations o ON o.item_id = i.id
             LEFT JOIN source_avg a ON a.source = o.source
             WHERE i.first_seen >= ?1
               AND NOT EXISTS (SELECT 1 FROM classifications c WHERE c.item_id = i.id)
             GROUP BY i.id
             ORDER BY relative IS NOT NULL, relative DESC, i.id
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![since, limit as i64], |r| {
            let sources: String = r.get(3)?;
            Ok(Candidate {
                item_id: r.get(0)?,
                title: r.get(1)?,
                excerpt: r.get(2)?,
                sources: sources.split(',').map(str::to_owned).collect(),
                topic_hint: r.get(4)?,
                score: r.get::<_, Option<i64>>(5)?.map(|s| s.max(0) as u64),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Number of unclassified items first seen at or after `since`.
    pub fn unclassified_count(&self, since: DateTime<Utc>) -> Result<u64, Error> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM items i WHERE i.first_seen >= ?1
               AND NOT EXISTS (SELECT 1 FROM classifications c WHERE c.item_id = i.id)",
            [since],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as u64)
    }

    /// Stores the classification of an item, replacing an earlier one.
    pub fn save_classification(
        &self,
        item_id: i64,
        model: &str,
        c: &Classification,
        now: DateTime<Utc>,
    ) -> Result<(), Error> {
        self.conn.execute(
            "INSERT OR REPLACE INTO classifications (item_id, model, topics, interest, classified_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                item_id,
                model,
                serde_json::to_string(&c.topics).expect("topics serialize"),
                c.interest,
                now
            ],
        )?;
        Ok(())
    }

    /// Returns classified, on-topic items first seen at or after `since` that are not part of
    /// a digest for another date than `date`.
    pub fn digest_candidates(
        &self,
        since: DateTime<Utc>,
        date: NaiveDate,
    ) -> Result<Vec<DigestCandidate>, Error> {
        let mut stmt = self.conn.prepare(
            "SELECT i.id, i.title, i.url, i.excerpt, i.author, i.published_at, c.topics, c.interest,
                    o.source, o.score, o.comments, o.discussion_url
             FROM items i
             JOIN classifications c ON c.item_id = i.id
             JOIN observations o ON o.item_id = i.id
             WHERE i.first_seen >= ?1 AND c.topics != '[]'
               AND NOT EXISTS (SELECT 1 FROM digest_items d WHERE d.item_id = i.id AND d.date != ?2)
             ORDER BY i.id, o.source",
        )?;
        let mut rows = stmt.query(params![since, date])?;
        let mut out: Vec<DigestCandidate> = Vec::new();
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let obs = Observation {
                source: r.get(8)?,
                score: r.get::<_, Option<i64>>(9)?.map(|s| s.max(0) as u64),
                comments: r.get::<_, Option<i64>>(10)?.map(|s| s.max(0) as u64),
                discussion_url: r.get(11)?,
            };
            if let Some(last) = out.last_mut().filter(|c| c.item_id == id) {
                last.observations.push(obs);
                continue;
            }
            let topics: String = r.get(6)?;
            out.push(DigestCandidate {
                item_id: id,
                title: r.get(1)?,
                url: r.get(2)?,
                excerpt: r.get(3)?,
                author: r.get(4)?,
                published_at: r.get(5)?,
                topics: serde_json::from_str(&topics).unwrap_or_default(),
                interest: r.get::<_, i64>(7)?.clamp(0, 10) as u8,
                observations: vec![obs],
            });
        }
        Ok(out)
    }

    /// Scores observed per source since `since`, for normalization.
    pub fn source_scores(&self, since: DateTime<Utc>) -> Result<HashMap<String, Vec<u64>>, Error> {
        let mut stmt = self.conn.prepare(
            "SELECT source, score FROM observations WHERE score IS NOT NULL AND last_seen >= ?1",
        )?;
        let mut rows = stmt.query([since])?;
        let mut out: HashMap<String, Vec<u64>> = HashMap::new();
        while let Some(r) = rows.next()? {
            out.entry(r.get(0)?)
                .or_default()
                .push(r.get::<_, i64>(1)?.max(0) as u64);
        }
        Ok(out)
    }

    /// Creation time of the latest digest for a date before `date`.
    pub fn previous_digest_time(&self, date: NaiveDate) -> Result<Option<DateTime<Utc>>, Error> {
        Ok(self.conn.query_row(
            "SELECT MAX(created_at) FROM digests WHERE date < ?1",
            [date],
            |r| r.get(0),
        )?)
    }

    /// Stores the digest of `topic` for `date`, replacing an earlier one for the same date.
    pub fn save_digest(
        &mut self,
        topic: &str,
        date: NaiveDate,
        summary: Option<&str>,
        html: &str,
        item_ids: &[i64],
        now: DateTime<Utc>,
    ) -> Result<(), Error> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM digests WHERE topic = ?1 AND date = ?2",
            params![topic, date],
        )?;
        tx.execute(
            "INSERT INTO digests (topic, date, created_at, summary, html) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![topic, date, now, summary, html],
        )?;
        for (pos, id) in item_ids.iter().enumerate() {
            tx.execute(
                "INSERT INTO digest_items (topic, date, item_id, position) VALUES (?1, ?2, ?3, ?4)",
                params![topic, date, id, pos as i64],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Latest `limit` digests of `topic`, newest first.
    pub fn digests(&self, topic: &str, limit: usize) -> Result<Vec<StoredDigest>, Error> {
        let mut stmt = self.conn.prepare(
            "SELECT date, created_at, html FROM digests WHERE topic = ?1 ORDER BY date DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![topic, limit as i64], |r| {
            Ok(StoredDigest {
                topic: topic.to_owned(),
                date: r.get(0)?,
                created_at: r.get(1)?,
                html: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Number of distinct stored items.
    pub fn item_count(&self) -> Result<u64, Error> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM items", [], |r| r.get::<_, i64>(0))?
            .max(0) as u64)
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;

    use super::*;

    fn item(source: &str, id: &str, url: &str, score: u64) -> Item {
        Item {
            source: source.into(),
            id: id.into(),
            url: url.into(),
            discussion_url: None,
            title: format!("title {id}"),
            excerpt: String::new(),
            author: None,
            published_at: Utc::now(),
            score: Some(score),
            comments: None,
            tags: vec!["t".into()],
            topic_hint: None,
        }
    }

    #[test]
    fn merges_items_by_canonical_url() {
        let mut s = Store::open_in_memory().unwrap();
        let now = Utc::now();
        let hn = [item(
            "hn",
            "1",
            "https://www.example.com/a?utm_source=hn",
            10,
        )];
        assert_eq!(s.record_items("hn", &hn, now).unwrap(), 1);
        let lob = [item("lobsters", "x", "http://example.com/a/", 5)];
        assert_eq!(s.record_items("lobsters", &lob, now).unwrap(), 0);
        assert_eq!(s.item_count().unwrap(), 1);

        let hn = [item("hn", "1", "https://www.example.com/a", 99)];
        assert_eq!(s.record_items("hn", &hn, now).unwrap(), 0);
        let score: i64 = s
            .conn
            .query_row(
                "SELECT score FROM observations WHERE source = 'hn'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(score, 99);
    }

    #[test]
    fn reports_source_status() {
        let s = Store::open_in_memory().unwrap();
        let t0 = Utc::now();
        let t = |m| t0 + TimeDelta::minutes(m);
        s.record_run(
            "hn",
            t(0),
            t(1),
            &RunStatus::Ok {
                fetched: 3,
                new_items: 3,
            },
        )
        .unwrap();
        s.record_run("hn", t(10), t(11), &RunStatus::Failed("boom".into()))
            .unwrap();
        s.record_run("hn", t(20), t(21), &RunStatus::Failed("bang".into()))
            .unwrap();
        s.record_run(
            "lwn",
            t(0),
            t(1),
            &RunStatus::Ok {
                fetched: 0,
                new_items: 0,
            },
        )
        .unwrap();

        let st = s.source_status().unwrap();
        assert_eq!(st.len(), 2);
        assert_eq!(st[0].source, "hn");
        assert_eq!(st[0].last_error.as_deref(), Some("bang"));
        assert_eq!(st[0].failures, 2);
        assert_eq!(st[0].last_ok, Some(t(1)));
        assert_eq!(st[1].failures, 0);
        assert_eq!(st[1].last_error, None);
    }

    #[test]
    fn selects_and_saves_classifications() {
        let mut s = Store::open_in_memory().unwrap();
        let now = Utc::now();
        let mut hinted = item("lwn", "l", "https://lwn.net/1", 0);
        hinted.score = None;
        hinted.topic_hint = Some("linux".into());
        s.record_items(
            "hn",
            &[
                item("hn", "1", "https://a.dev/x", 5),
                item("hn", "2", "https://b.dev/y", 50),
            ],
            now,
        )
        .unwrap();
        s.record_items(
            "lobsters",
            &[item("lobsters", "q", "https://a.dev/x/", 9)],
            now,
        )
        .unwrap();
        s.record_items("lwn", &[hinted], now).unwrap();

        let c = s
            .classification_candidates(now - TimeDelta::hours(1), 10)
            .unwrap();
        let titles: Vec<_> = c.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["title l", "title 2", "title 1"]);
        assert_eq!(c[0].topic_hint.as_deref(), Some("linux"));
        assert_eq!(c[2].sources, ["hn", "lobsters"]);
        assert_eq!(c[2].score, Some(9));
        assert!(
            s.classification_candidates(now + TimeDelta::hours(1), 10)
                .unwrap()
                .is_empty()
        );

        let verdict = Classification {
            topics: vec!["linux".into()],
            interest: 7,
        };
        s.save_classification(c[0].item_id, "m", &verdict, now)
            .unwrap();
        assert_eq!(s.unclassified_count(now - TimeDelta::hours(1)).unwrap(), 2);
        assert_eq!(
            s.classification_candidates(now - TimeDelta::hours(1), 1)
                .unwrap()[0]
                .title,
            "title 2"
        );
    }

    #[test]
    fn ranks_candidates_relative_to_source() {
        let mut s = Store::open_in_memory().unwrap();
        let now = Utc::now();
        let big = [
            item("hn", "1", "https://a.dev/1", 1000),
            item("hn", "2", "https://a.dev/2", 10),
        ];
        let small = [
            item("masto", "3", "https://b.dev/3", 5),
            item("masto", "4", "https://b.dev/4", 1),
        ];
        s.record_items("hn", &big, now).unwrap();
        s.record_items("masto", &small, now).unwrap();
        let c = s
            .classification_candidates(now - TimeDelta::hours(1), 10)
            .unwrap();
        let titles: Vec<_> = c.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["title 1", "title 3", "title 4", "title 2"]);
    }

    #[test]
    fn stores_digests() {
        let mut s = Store::open_in_memory().unwrap();
        let now = Utc::now();
        let hn = [
            item("hn", "1", "https://a.dev/1", 10),
            item("hn", "2", "https://a.dev/2", 20),
        ];
        s.record_items("hn", &hn, now).unwrap();
        s.record_items(
            "lobsters",
            &[item("lobsters", "x", "https://a.dev/1", 7)],
            now,
        )
        .unwrap();
        let mut ids: Vec<i64> = s
            .classification_candidates(now - TimeDelta::hours(1), 10)
            .unwrap()
            .iter()
            .map(|c| c.item_id)
            .collect();
        ids.sort();
        let on_topic = Classification {
            topics: vec!["rust".into()],
            interest: 7,
        };
        let off_topic = Classification {
            topics: vec![],
            interest: 1,
        };
        s.save_classification(ids[0], "m", &on_topic, now).unwrap();
        s.save_classification(ids[1], "m", &off_topic, now).unwrap();

        let d1 = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let d2 = d1.succ_opt().unwrap();
        let since = now - TimeDelta::hours(1);
        let c = s.digest_candidates(since, d1).unwrap();
        assert_eq!(c.len(), 1, "off-topic item excluded");
        assert_eq!(c[0].observations.len(), 2);
        assert_eq!(c[0].topics, ["rust"]);

        s.save_digest("rust", d1, Some("sum"), "<p>a</p>", &[c[0].item_id], now)
            .unwrap();
        s.save_digest("rust", d1, None, "<p>b</p>", &[c[0].item_id], now)
            .unwrap();
        assert_eq!(
            s.digest_candidates(since, d1).unwrap().len(),
            1,
            "same date re-run"
        );
        assert!(
            s.digest_candidates(since, d2).unwrap().is_empty(),
            "published earlier"
        );
        assert_eq!(s.previous_digest_time(d2).unwrap(), Some(now));
        assert_eq!(s.previous_digest_time(d1).unwrap(), None);

        let stored = s.digests("rust", 10).unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].html, "<p>b</p>");
        assert_eq!(s.source_scores(since).unwrap()["hn"].len(), 2);
    }

    #[test]
    fn round_trips_validators() {
        let mut s = Store::open_in_memory().unwrap();
        let v = Validators {
            etag: Some("\"e\"".into()),
            last_modified: None,
        };
        s.save_http_validators(&[("https://a".into(), v.clone())])
            .unwrap();
        assert_eq!(s.http_validators().unwrap(), [("https://a".to_owned(), v)]);
    }

    #[test]
    fn migrates_once() {
        let dir = std::env::temp_dir().join(format!("x2rss-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.db");
        Store::open(&path).unwrap();
        let s = Store::open(&path).unwrap();
        assert_eq!(s.item_count().unwrap(), 0);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
