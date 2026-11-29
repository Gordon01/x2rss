//! Live checks against real APIs; run with `cargo test -- --ignored`.

use chrono::{Duration, Utc};
use x2rss_sources::{HackerNews, Http, Lobsters};

#[tokio::test]
#[ignore = "network"]
async fn live_sources() {
    let http = Http::new(std::env::var("X2RSS_PROXY").ok().as_deref()).unwrap();
    let since = Utc::now() - Duration::hours(24);

    let hn = HackerNews::new("hn", 100)
        .fetch(&http, since)
        .await
        .unwrap();
    assert!(!hn.is_empty());
    assert!(
        hn.iter()
            .all(|i| i.score >= Some(100) && i.published_at > since)
    );

    let lob = Lobsters::new("lobsters", Default::default())
        .fetch(&http, since)
        .await
        .unwrap();
    assert!(!lob.is_empty());
    println!("hn: {}, lobsters: {}", hn.len(), lob.len());
}
