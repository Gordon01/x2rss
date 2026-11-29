use url::Url;

/// Query parameters that only track referrals and never change the content.
const TRACKING_PARAMS: &[&str] = &[
    "fbclid", "gclid", "igshid", "mc_cid", "mc_eid", "ref", "ref_src", "ref_url", "si", "source",
];

/// Returns a key identifying the same content across sources.
///
/// Drops scheme, `www.`, fragment, tracking parameters, and a trailing slash; sorts the query.
/// Unparsable URLs are returned unchanged.
pub fn canonical_url(url: &str) -> String {
    let Ok(u) = Url::parse(url.trim()) else {
        return url.trim().to_owned();
    };
    let host = u.host_str().unwrap_or_default().to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
    let path = u.path().trim_end_matches('/');

    let mut query: Vec<(String, String)> = u
        .query_pairs()
        .filter(|(k, _)| !k.starts_with("utm_") && !TRACKING_PARAMS.contains(&k.as_ref()))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    query.sort();
    let query = if query.is_empty() {
        String::new()
    } else {
        let mut s = url::form_urlencoded::Serializer::new(String::new());
        s.extend_pairs(&query);
        format!("?{}", s.finish())
    };
    format!("{host}{port}{path}{query}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonicalizes() {
        assert_eq!(
            canonical_url("https://www.Example.com/a/b/?utm_source=x&b=2&a=1#frag"),
            "example.com/a/b?a=1&b=2"
        );
        assert_eq!(canonical_url("http://example.com/"), "example.com");
        assert_eq!(
            canonical_url("https://news.ycombinator.com/item?id=1"),
            "news.ycombinator.com/item?id=1"
        );
        assert_eq!(canonical_url("https://x.dev:8080/p?ref=hn"), "x.dev:8080/p");
        assert_eq!(canonical_url("not a url"), "not a url");
    }
}
