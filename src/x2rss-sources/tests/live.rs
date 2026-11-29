//! Live checks against real APIs; run with `cargo test -- --ignored`.

use chrono::{Duration, Utc};
use x2rss_sources::{Bluesky, HackerNews, Http, Lobsters, Mastodon};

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

    let bsky = Bluesky::new("bsky", vec!["rustlang".into(), "linux kernel".into()], 10)
        .fetch(&http, since)
        .await
        .unwrap();
    assert!(bsky.iter().all(|i| i.published_at > since));
    println!(
        "hn: {}, lobsters: {}, bluesky: {}",
        hn.len(),
        lob.len(),
        bsky.len()
    );

    let instance = "https://fosstodon.org".parse().unwrap();
    let masto = Mastodon::new(
        "fosstodon",
        instance,
        vec!["rust".into(), "linux".into()],
        2,
    )
    .fetch(&http, since)
    .await
    .unwrap();
    assert!(masto.iter().all(|i| i.published_at > since));
    println!("mastodon: {}", masto.len());
}
