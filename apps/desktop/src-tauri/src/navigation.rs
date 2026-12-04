//! The main window stays on Corral's own pages (security model T10, TP-IPC-04; security review
//! 2026-12-03). A link the webview would follow to anywhere else, a remote site, a file, a
//! `data:` page, is refused, so a page that isn't Corral's never runs with the window's
//! capabilities. Links to the outside go through Rust (`open_key_page`), which hands them to the
//! browser.

use tauri::Url;
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{Manager, Runtime};

/// Whether the webview may load `url`: Corral's bundled pages (`tauri://localhost`), a blank
/// page, and in a dev build the dev server at exactly `dev` (scheme, host and port).
pub fn stays_in_app(url: &Url, dev: Option<&Url>) -> bool {
    match url.scheme() {
        "tauri" => url.host_str() == Some("localhost") && url.port().is_none(),
        "about" => url.path() == "blank",
        _ => dev.is_some_and(|dev| {
            url.scheme() == dev.scheme()
                && url.host_str() == dev.host_str()
                && url.port_or_known_default() == dev.port_or_known_default()
        }),
    }
}

/// The plugin that refuses every other navigation. A dev build allows `tauri.conf.json`'s
/// `devUrl`; a release build allows nothing else.
pub fn guard<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("navigation-guard")
        .on_navigation(|webview, url| {
            let dev = if cfg!(debug_assertions) {
                webview.config().build.dev_url.clone()
            } else {
                None
            };
            let ok = stays_in_app(url, dev.as_ref());
            if !ok {
                eprintln!("corral: refused to load {} in the window", url.scheme());
            }
            ok
        })
        .build()
}
