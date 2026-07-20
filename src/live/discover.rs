use crate::live::error::LiveError;
use serde::Deserialize;

/// A page exposed by the Safari remote inspector.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct InspectorPage {
    pub id: String,
    pub title: String,
    pub url: String,
    #[serde(rename = "webSocketDebuggerUrl")]
    pub web_socket_debugger_url: String,
    #[serde(rename = "thumbnailUrl")]
    pub thumbnail_url: Option<String>,
}

pub const DEFAULT_INSPECTOR_URL: &str = "http://127.0.0.1:9222/json";

/// Fetch the inspector page list from the given inspector endpoint.
pub async fn fetch_inspector_pages(inspector_url: &str) -> Result<Vec<InspectorPage>, LiveError> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()?;
    let response = client.get(inspector_url).send().await?;
    let pages: Vec<InspectorPage> = response.json().await?;
    Ok(pages)
}

/// Find the page that most likely belongs to the running Tauri app for `repo_key`.
///
/// The heuristic prefers pages whose URL or title contains the repo key. It
/// ignores empty `about:blank` placeholder pages and also accepts a repo key
/// split into words (e.g. `my-tauri-app` matches `My Tauri App`).
pub fn find_tauri_page(pages: &[InspectorPage], repo_key: &str) -> Option<InspectorPage> {
    let normalized_key = repo_key.to_ascii_lowercase();
    let tokens: Vec<&str> = normalized_key
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();

    pages
        .iter()
        .find(|p| {
            if p.url.is_empty() || p.url.starts_with("about:blank") {
                return false;
            }
            let haystack = format!("{} {}", p.url, p.title).to_ascii_lowercase();
            if haystack.contains(&normalized_key) {
                return true;
            }
            if !tokens.is_empty() {
                return tokens.iter().all(|t| haystack.contains(t));
            }
            false
        })
        .cloned()
}

/// Discover the inspector page for a running Tauri dev server on the default
/// Safari remote inspector endpoint (`localhost:9222`).
pub async fn find_target_page(repo_key: &str) -> Result<InspectorPage, LiveError> {
    find_target_page_at(DEFAULT_INSPECTOR_URL, repo_key).await
}

/// Discover the inspector page using a custom inspector endpoint.
pub async fn find_target_page_at(
    inspector_url: &str,
    repo_key: &str,
) -> Result<InspectorPage, LiveError> {
    let pages = fetch_inspector_pages(inspector_url)
        .await
        .map_err(|e| LiveError::NoDevServer {
            repo_key: repo_key.to_string(),
            message: format!("could not reach Safari inspector at {inspector_url}: {e}"),
        })?;
    find_tauri_page(&pages,
        repo_key,
    )
    .ok_or_else(|| LiveError::NoDevServer {
        repo_key: repo_key.to_string(),
        message: "no inspector page matched the running Tauri app; ensure the dev server is running with webkit.developerExtras enabled".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_pages() -> Vec<InspectorPage> {
        vec![
            InspectorPage {
                id: "page-1".to_string(),
                title: "about:blank".to_string(),
                url: "about:blank".to_string(),
                web_socket_debugger_url: "ws://127.0.0.1:9222/devtools/page/1".to_string(),
                thumbnail_url: None,
            },
            InspectorPage {
                id: "page-2".to_string(),
                title: "My Tauri App".to_string(),
                url: "http://localhost:1420/".to_string(),
                web_socket_debugger_url: "ws://127.0.0.1:9222/devtools/page/2".to_string(),
                thumbnail_url: None,
            },
        ]
    }

    #[test]
    fn find_tauri_page_matches_title_and_url() {
        let pages = mock_pages();
        let page = find_tauri_page(&pages, "my-tauri-app").expect("should match");
        assert_eq!(page.id, "page-2");
    }

    #[test]
    fn find_tauri_page_ignores_blank_pages() {
        let pages = mock_pages();
        assert!(find_tauri_page(&pages, "page-1").is_none());
    }

    #[tokio::test]
    async fn fetch_inspector_pages_parses_mock_json() {
        let json = r#"[
            {"id":"1","title":"about:blank","url":"about:blank","webSocketDebuggerUrl":"ws://127.0.0.1:9222/devtools/page/1"},
            {"id":"2","title":"Tauri Demo","url":"http://localhost:1420/","webSocketDebuggerUrl":"ws://127.0.0.1:9222/devtools/page/2"}
        ]"#;

        let server = axum::serve(
            tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap(),
            axum::Router::new().route(
                "/json",
                axum::routing::get(|| async {
                    axum::response::Response::builder()
                        .header("content-type", "application/json")
                        .body(json.to_string())
                        .unwrap()
                }),
            ),
        );
        let addr = server.local_addr().unwrap();
        tokio::spawn(async move { server.await.unwrap() });

        let url = format!("http://{addr}/json");
        let pages = fetch_inspector_pages(&url).await.unwrap();
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[1].title, "Tauri Demo");
    }

    #[tokio::test]
    async fn find_target_page_at_returns_no_dev_server_for_empty_list() {
        let server = axum::serve(
            tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap(),
            axum::Router::new().route("/json", axum::routing::get(|| async { "[]" })),
        );
        let addr = server.local_addr().unwrap();
        tokio::spawn(async move { server.await.unwrap() });

        let url = format!("http://{addr}/json");
        let err = find_target_page_at(&url, "my-app")
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("no dev server found"));
        assert!(err.contains("webkit.developerExtras"));
    }
}
