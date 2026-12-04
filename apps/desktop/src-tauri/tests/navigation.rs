//! TP-IPC-04: no webview ever navigates to a remote URL (security model T10; security review
//! 2026-12-03). The main window stays on Corral's own pages; a link to anywhere else, followed by
//! the webview, is refused. Opening a provider's key page goes through `open_key_page`, which
//! hands the URL to the browser, never the webview.

use corral_desktop_lib::navigation::stays_in_app;
use tauri::Url;

fn url(s: &str) -> Url {
    Url::parse(s).expect("a URL")
}

#[test]
fn tp_ipc_04_the_app_s_own_pages_load() {
    for ok in [
        "tauri://localhost",
        "tauri://localhost/",
        "tauri://localhost/index.html",
        "tauri://localhost/assets/index-4f2a.js",
        "about:blank",
    ] {
        assert!(stays_in_app(&url(ok), None), "{ok} should load");
    }
}

#[test]
fn tp_ipc_04_anywhere_else_is_refused() {
    for bad in [
        "https://example.com/",
        "http://example.com/",
        "https://console.x.ai/",
        "tauri://evil.example/",
        "tauri://localhost.evil.example/",
        "http://localhost:1420/",
        "http://127.0.0.1:1420/",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "about:srcdoc",
        "ipc://localhost/approve_checkpoint",
    ] {
        assert!(!stays_in_app(&url(bad), None), "{bad} should be refused");
    }
}

#[test]
fn tp_ipc_04_the_dev_server_loads_only_in_a_dev_build_and_only_on_its_own_port() {
    let dev = url("http://localhost:1420");
    assert!(stays_in_app(&url("http://localhost:1420/"), Some(&dev)));
    assert!(stays_in_app(
        &url("http://localhost:1420/src/main.tsx"),
        Some(&dev)
    ));
    assert!(!stays_in_app(&url("http://localhost:1421/"), Some(&dev)));
    assert!(!stays_in_app(&url("https://localhost:1420/"), Some(&dev)));
    assert!(!stays_in_app(&url("http://127.0.0.1:1420/"), Some(&dev)));
    assert!(!stays_in_app(&url("https://example.com/"), Some(&dev)));
}
