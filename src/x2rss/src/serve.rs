use std::path::{Path, PathBuf};
use std::sync::Arc;

use poem::{
    EndpointExt, Route, Server, get, handler,
    http::StatusCode,
    web::{Data, Html, Path as WebPath},
};

/// One static feed file.
#[derive(Clone)]
struct FeedDir {
    dir: PathBuf,
}

impl FeedDir {
    fn path(&self, name: &str) -> Option<PathBuf> {
        let name = name.trim_start_matches('/');
        if name.is_empty()
            || name.contains('/')
            || name.contains("\\")
            || name == "."
            || name == ".."
        {
            return None;
        }
        Some(self.dir.join(name))
    }
}

#[handler]
async fn health() -> &'static str {
    "ok"
}

#[handler]
async fn index(Data(feed_dir): Data<&Arc<FeedDir>>) -> poem::Result<Html<String>> {
    let mut links = String::new();
    let mut files: Vec<_> = std::fs::read_dir(&feed_dir.dir)
        .map_err(|e| poem::Error::from_string(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR))?
        .filter_map(Result::ok)
        .collect();
    files.sort_by_key(|e| e.file_name());
    for f in files {
        let name = f.file_name();
        let name = name.to_string_lossy();
        if let Some(topic) = name.strip_suffix(".xml") {
            links.push_str(&format!(
                "<li><a href=\"/{name}\">{topic}</a> — <a href=\"/{name}\">Atom feed</a></li>\n"
            ));
        }
    }
    if feed_dir.path("index.opml").is_some() {
        links.push_str("<li><a href=\"/index.opml\">All feeds (OPML)</a></li>\n");
    }
    Ok(Html(format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>x2rss</title></head><body><h1>x2rss</h1><ul>{links}</ul></body></html>"
    )))
}

#[handler]
async fn file(
    req: &poem::Request,
    WebPath(name): WebPath<String>,
    Data(feed_dir): Data<&Arc<FeedDir>>,
) -> poem::Result<poem::Response> {
    let path = feed_dir
        .path(&name)
        .ok_or_else(|| poem::Error::from_string("not found", StatusCode::NOT_FOUND))?;
    let metadata = tokio::fs::metadata(&path)
        .await
        .map_err(|_| poem::Error::from_string("not found", StatusCode::NOT_FOUND))?;
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|_| poem::Error::from_string("not found", StatusCode::NOT_FOUND))?;
    let etag = format!(
        "\"{:x}-{:x}-{:x}\"",
        metadata.len(),
        metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs()),
        0
    );
    if req
        .headers()
        .get(poem::http::header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        == Some(etag.as_str())
    {
        return Ok(poem::Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header("etag", &etag)
            .body(Vec::<u8>::new()));
    }
    let content_type = if name.ends_with(".xml") {
        "application/atom+xml; charset=utf-8"
    } else if name.ends_with(".opml") {
        "text/x-opml; charset=utf-8"
    } else {
        "application/octet-stream"
    };
    Ok(poem::Response::builder()
        .status(StatusCode::OK)
        .header("content-type", content_type)
        .header("etag", etag)
        .body(bytes))
}

/// Serves static Atom feeds and OPML at `listen`.
pub async fn serve(dir: &Path, listen: &str) -> anyhow::Result<()> {
    let app = Route::new()
        .at("/healthz", get(health))
        .at(
            "/",
            get(index).data(Arc::new(FeedDir {
                dir: dir.to_owned(),
            })),
        )
        .at(
            "/:name",
            get(file).data(Arc::new(FeedDir {
                dir: dir.to_owned(),
            })),
        );
    Server::new(poem::listener::TcpListener::bind(listen))
        .run(app)
        .await
        .map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use poem::http::{Method, StatusCode, header};
    use poem::test::TestClient;

    use super::*;

    fn app(dir: &Path) -> Route {
        Route::new()
            .at("/healthz", get(health))
            .at(
                "/",
                get(index).data(Arc::new(FeedDir {
                    dir: dir.to_owned(),
                })),
            )
            .at(
                "/:name",
                get(file).data(Arc::new(FeedDir {
                    dir: dir.to_owned(),
                })),
            )
    }

    #[tokio::test]
    async fn serves_health_index_and_feed_with_cache_headers() {
        let dir = std::env::temp_dir().join(format!("x2rss-serve-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ai.xml"), "<feed></feed>").unwrap();
        std::fs::write(dir.join("index.opml"), "<opml></opml>").unwrap();

        let c = TestClient::new(app(&dir));
        assert_eq!(c.get("/healthz").send().await.0.status(), StatusCode::OK);
        let root = c.get("/").send().await;
        assert_eq!(root.0.status(), StatusCode::OK);
        let mut body = root.0.into_body();
        assert!(body.into_string().await.unwrap().contains("/ai.xml"));

        let feed = c.get("/ai.xml").send().await;
        assert_eq!(feed.0.status(), StatusCode::OK);
        assert_eq!(
            feed.0.headers().get(header::CONTENT_TYPE).unwrap(),
            "application/atom+xml; charset=utf-8"
        );
        assert!(
            feed.0.headers().contains_key(header::ETAG)
                || feed.0.headers().contains_key(header::LAST_MODIFIED)
        );

        let etag = feed.0.headers().get(header::ETAG).cloned();
        if let Some(etag) = etag {
            let mut req = c.request(Method::GET, "/ai.xml");
            req = req.header(header::IF_NONE_MATCH, etag);
            assert_eq!(req.send().await.0.status(), StatusCode::NOT_MODIFIED);
        }

        let missing = c.get("/missing.xml").send().await;
        assert_eq!(missing.0.status(), StatusCode::NOT_FOUND);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
