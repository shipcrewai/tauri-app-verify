#![allow(unexpected_cfgs)]

//! macOS capture backend using the WebKit remote inspector and native screen capture.
//!
//! On macOS this module launches a `.app` bundle with the `webkit.developerExtras`
//! preference enabled, connects to the Safari remote inspector, extracts the DOM and
//! computed styles via `Runtime.evaluate`, and captures a screenshot using
//! `CGWindowListCreateImage`.
//!
//! On other platforms the module compiles to a placeholder so that the crate is
//! portable.

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
mod macos_impl {
    use crate::capture::CaptureError;
    use crate::CaptureResult;
    use futures::{SinkExt, StreamExt};
    use objc::runtime::{Class, Object, YES};
    use objc::{class, msg_send, sel, sel_impl};
    use serde_json::Value;
    use std::ffi::CString;
    use std::future::Future;
    use std::os::raw::c_char;
    use std::pin::Pin;
    use std::process::Stdio;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio::process::Command;
    use tokio::time::{sleep, timeout};
    use tokio_tungstenite::tungstenite::Message;
    use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

    /// macOS capture backend.
    pub struct MacOSCaptureBackend;

    impl Default for MacOSCaptureBackend {
        fn default() -> Self {
            Self::new()
        }
    }

    impl MacOSCaptureBackend {
        pub fn new() -> Self {
            Self
        }

        async fn do_capture(&self, url_or_target: &str) -> Result<CaptureResult, CaptureError> {
            if url_or_target.starts_with("http://") || url_or_target.starts_with("https://") {
                capture_url(url_or_target).await
            } else {
                capture_app(url_or_target).await
            }
        }
    }

    impl crate::capture::CaptureBackend for MacOSCaptureBackend {
        fn capture<'a>(
            &'a self,
            url_or_target: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<CaptureResult, CaptureError>> + Send + 'a>>
        {
            Box::pin(self.do_capture(url_or_target))
        }
    }

    fn ns_string(s: &str) -> *mut Object {
        let c_str = CString::new(s).expect("no NUL in string");
        unsafe {
            let bytes: *const c_char = c_str.as_ptr();
            msg_send![class!(NSString), stringWithUTF8String:bytes]
        }
    }

    /// Enable the WebKit developer extras preference so the Safari remote inspector
    /// can attach to the target webview.
    fn enable_developer_extras() {
        unsafe {
            let defaults: *mut Object = msg_send![class!(NSUserDefaults), standardUserDefaults];
            let key = ns_string("WebKitDeveloperExtras");
            let _: () = msg_send![defaults, setBool:YES forKey:key];
        }
    }

    async fn capture_url(url: &str) -> Result<CaptureResult, CaptureError> {
        let (host, port, _path) = parse_http_url(url)?;
        match timeout(
            Duration::from_secs(5),
            TcpStream::connect((host.as_str(), port)),
        )
        .await
        {
            Ok(Ok(_)) => Err(CaptureError::MacOS(
                "URL capture is not implemented by the macOS backend; provide a .app bundle target"
                    .to_string(),
            )),
            Ok(Err(e)) => Err(CaptureError::MacOS(format!(
                "target URL not reachable on macOS: {e}"
            ))),
            Err(_) => Err(CaptureError::MacOS(
                "target URL not reachable on macOS: connection timed out".to_string(),
            )),
        }
    }

    async fn capture_app(target: &str) -> Result<CaptureResult, CaptureError> {
        let path = std::path::Path::new(target);
        if !path.exists() {
            return Err(CaptureError::MacOS(format!(
                "app bundle not found: {target}"
            )));
        }
        if !path.is_dir() || !path.extension().map(|e| e == "app").unwrap_or(false) {
            return Err(CaptureError::MacOS(format!(
                "target is not a macOS .app bundle: {target}"
            )));
        }

        enable_developer_extras();

        let _child = Command::new("open")
            .arg("-n")
            .arg(target)
            .stderr(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .map_err(|e| CaptureError::MacOS(format!("failed to launch app: {e}")))?;

        // Give the target app time to start the remote inspector service.
        sleep(Duration::from_millis(1500)).await;

        let inspector = discover_safari_inspector().await.map_err(|e| {
            CaptureError::MacOS(format!("Safari remote inspector not reachable: {e}"))
        })?;

        let (ws_stream, _) = connect_async(&inspector.web_socket_debugger_url)
            .await
            .map_err(|e| CaptureError::MacOS(format!("inspector WebSocket failed: {e}")))?;

        let mut ws_stream = ws_stream;

        let dom_json = evaluate_script(
            &mut ws_stream,
            r#"
            (function build(el) {
                var sel = el.tagName.toLowerCase();
                if (el.id) sel += '#' + el.id;
                if (el.className) {
                    var classes = el.className.split(' ').filter(Boolean);
                    if (classes.length) sel += '.' + classes.join('.');
                }
                return { selector: sel, children: Array.from(el.children).map(build) };
            })(document.documentElement)
            "#,
        )
        .await?;

        let styles_json = evaluate_script(
            &mut ws_stream,
            r#"
            (function() {
                var styles = {};
                document.querySelectorAll('*').forEach(function(el) {
                    var sel = el.tagName.toLowerCase();
                    if (el.id) sel += '#' + el.id;
                    if (el.className) {
                        var classes = el.className.split(' ').filter(Boolean);
                        if (classes.length) sel += '.' + classes.join('.');
                    }
                    var cs = window.getComputedStyle(el);
                    styles[sel] = {
                        color: cs.color,
                        backgroundColor: cs.backgroundColor,
                        fontSize: cs.fontSize
                    };
                });
                return styles;
            })()
            "#,
        )
        .await?;

        let screenshot_png = capture_app_window(&inspector).await?;

        Ok(CaptureResult {
            screenshot_png,
            dom_json,
            styles_json,
        })
    }

    struct InspectorPage {
        web_socket_debugger_url: String,
    }

    async fn discover_safari_inspector() -> Result<InspectorPage, CaptureError> {
        let json = http_get_json("http://127.0.0.1:9222/json")
            .await
            .map_err(|e| CaptureError::NotReachable(format!("inspector discovery failed: {e}")))?;
        let pages = json.as_array().ok_or_else(|| {
            CaptureError::MacOS("invalid inspector response: expected JSON array".to_string())
        })?;
        let page = pages.first().ok_or_else(|| {
            CaptureError::MacOS("no inspector pages available on localhost:9222".to_string())
        })?;
        let url = page["webSocketDebuggerUrl"]
            .as_str()
            .ok_or_else(|| {
                CaptureError::MacOS("inspector page missing webSocketDebuggerUrl".to_string())
            })?
            .to_string();
        Ok(InspectorPage {
            web_socket_debugger_url: url,
        })
    }

    async fn http_get_json(url: &str) -> Result<Value, CaptureError> {
        let (host, port, path) = parse_http_url(url)?;
        let mut stream = TcpStream::connect((host.as_str(), port))
            .await
            .map_err(|e| CaptureError::NotReachable(format!("tcp connect failed: {e}")))?;
        let request = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
        let (mut read, mut write) = stream.split();
        write.write_all(request.as_bytes()).await?;
        write.shutdown().await.ok();
        let mut buf = Vec::new();
        read.read_to_end(&mut buf).await?;
        let text = String::from_utf8_lossy(&buf);
        let body = text.split("\r\n\r\n").nth(1).unwrap_or("");
        serde_json::from_str(body)
            .map_err(|e| CaptureError::ParseError(format!("inspector json: {e}")))
    }

    fn parse_http_url(url: &str) -> Result<(String, u16, String), CaptureError> {
        let url = url.strip_prefix("http://").ok_or_else(|| {
            CaptureError::ParseError(
                "only http:// URLs are supported for inspector discovery".to_string(),
            )
        })?;
        let (host_port, path) = url
            .split_once('/')
            .map(|(h, p)| (h, format!("/{p}")))
            .unwrap_or((url, "/".to_string()));
        let (host, port) = host_port
            .split_once(':')
            .map(|(h, p)| (h.to_string(), p.parse().unwrap_or(80)))
            .unwrap_or((host_port.to_string(), 80));
        Ok((host, port, path))
    }

    async fn evaluate_script(
        ws: &mut WebSocketStream<MaybeTlsStream<TcpStream>>,
        script: &str,
    ) -> Result<String, CaptureError> {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let msg = serde_json::json!({
            "id": id,
            "method": "Runtime.evaluate",
            "params": {
                "expression": script,
                "returnByValue": true
            }
        });
        let text = serde_json::to_string(&msg)
            .map_err(|e| CaptureError::ParseError(format!("request serialization: {e}")))?;
        ws.send(Message::Text(text.into()))
            .await
            .map_err(|e| CaptureError::MacOS(format!("inspector send failed: {e}")))?;

        while let Some(msg) = ws.next().await {
            let msg =
                msg.map_err(|e| CaptureError::MacOS(format!("inspector recv failed: {e}")))?;
            if let Message::Text(text) = msg {
                let value: Value = serde_json::from_str(&text)
                    .map_err(|e| CaptureError::ParseError(format!("eval response: {e}")))?;
                if value.get("id").and_then(|v| v.as_u64()) == Some(id) {
                    if let Some(result) = value.get("result").and_then(|r| r.get("result")) {
                        if let Some(val) = result.get("value") {
                            if let Some(s) = val.as_str() {
                                return Ok(s.to_string());
                            }
                            return Ok(val.to_string());
                        }
                    }
                    if let Some(error) = value.get("error") {
                        return Err(CaptureError::MacOS(format!(
                            "Runtime.evaluate error: {error}"
                        )));
                    }
                    return Ok(value.to_string());
                }
            }
        }
        Err(CaptureError::MacOS(
            "inspector closed before response".to_string(),
        ))
    }

    async fn capture_app_window(_inspector: &InspectorPage) -> Result<Vec<u8>, CaptureError> {
        tokio::task::spawn_blocking(capture_screen_png)
            .await
            .map_err(|e| CaptureError::MacOS(format!("screenshot task failed: {e}")))?
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct CGSize {
        width: f64,
        height: f64,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    #[allow(clippy::duplicated_attributes)] // both CoreGraphics and AppKit are required frameworks
    #[link(name = "CoreGraphics", kind = "framework")]
    #[link(name = "AppKit", kind = "framework")]
    extern "C" {
        fn CGWindowListCreateImage(
            screen_bounds: CGRect,
            window_option: u32,
            window_id: u32,
            image_options: u32,
        ) -> *mut Object;
    }

    pub fn capture_screen_png() -> Result<Vec<u8>, CaptureError> {
        unsafe {
            let bitmap_class = Class::get("NSBitmapImageRep").ok_or_else(|| {
                CaptureError::MacOS(
                    "NSBitmapImageRep is not available (AppKit not loaded)".to_string(),
                )
            })?;

            let bounds = CGRect {
                origin: CGPoint { x: 0.0, y: 0.0 },
                size: CGSize {
                    width: 0.0,
                    height: 0.0,
                },
            };
            let cg_image = CGWindowListCreateImage(bounds, 0, 0, 0);
            if cg_image.is_null() {
                return Err(CaptureError::MacOS(
                    "screen capture returned no image".to_string(),
                ));
            }
            let bitmap: *mut Object = msg_send![bitmap_class, alloc];
            let bitmap: *mut Object = msg_send![bitmap, initWithCGImage:cg_image];
            if bitmap.is_null() {
                return Err(CaptureError::MacOS(
                    "failed to create NSBitmapImageRep".to_string(),
                ));
            }
            let png_data: *mut Object = msg_send![
                bitmap,
                representationUsingType: 4_usize // NSBitmapImageFileTypePNG
                    properties: std::ptr::null_mut::<Object>()
            ];
            if png_data.is_null() {
                return Err(CaptureError::MacOS(
                    "failed to encode screenshot PNG".to_string(),
                ));
            }
            let len: usize = msg_send![png_data, length];
            let bytes: *const u8 = msg_send![png_data, bytes];
            let vec = std::slice::from_raw_parts(bytes, len).to_vec();
            let _: () = msg_send![bitmap, release];
            Ok(vec)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::capture::CaptureBackend as _;

        #[test]
        fn parse_http_url_handles_localhost_inspector() {
            let (host, port, path) = parse_http_url("http://127.0.0.1:9222/json").unwrap();
            assert_eq!(host, "127.0.0.1");
            assert_eq!(port, 9222);
            assert_eq!(path, "/json");
        }

        #[test]
        fn parse_http_url_defaults_port_and_path() {
            let (host, port, path) = parse_http_url("http://example.com").unwrap();
            assert_eq!(host, "example.com");
            assert_eq!(port, 80);
            assert_eq!(path, "/");
        }

        #[tokio::test]
        async fn capture_nonexistent_app_returns_macos_error() {
            let backend = MacOSCaptureBackend::new();
            let err = backend
                .capture("/nonexistent/path/TotallyFake.app")
                .await
                .unwrap_err();
            let msg = err.to_string();
            assert!(
                msg.contains("Safari remote inspector not reachable")
                    || msg.contains("app bundle not found")
                    || msg.contains("target is not a macOS"),
                "expected macOS-specific error, got {msg}"
            );
        }
    }
}

#[cfg(target_os = "macos")]
pub use macos_impl::MacOSCaptureBackend;

#[cfg(target_os = "macos")]
pub use macos_impl::capture_screen_png;

#[cfg(not(target_os = "macos"))]
pub struct MacOSCaptureBackend;

#[cfg(not(target_os = "macos"))]
pub fn capture_screen_png() -> Result<Vec<u8>, crate::capture::CaptureError> {
    Err(crate::capture::CaptureError::NotSupported(
        "screen capture is only implemented on macOS in this release".to_string(),
    ))
}

#[cfg(not(target_os = "macos"))]
impl Default for MacOSCaptureBackend {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(target_os = "macos"))]
impl MacOSCaptureBackend {
    pub fn new() -> Self {
        Self
    }
}
