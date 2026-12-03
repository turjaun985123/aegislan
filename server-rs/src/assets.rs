//! Embedded web UI assets. The bytes are the very same files the C++
//! build embeds via `tools/embed_web.py` (from `server/web/`), included
//! here with `include_bytes!`. Text assets get the same treatment as the
//! Python embedder: exactly one trailing "\n" is appended iff missing.
//! Binary assets (.woff2/.png) are embedded verbatim.

pub struct Asset {
    pub path: &'static str,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

fn text_asset(bytes: &[u8]) -> Vec<u8> {
    let mut v = bytes.to_vec();
    if !v.ends_with(b"\n") {
        v.push(b'\n');
    }
    v
}

pub fn assets() -> Vec<Asset> {
    let mk = |path: &'static str, ct: &'static str, body: Vec<u8>| Asset {
        path,
        content_type: ct,
        body,
    };
    vec![
        mk("/", "text/html; charset=utf-8", text_asset(include_bytes!("../../server/web/index.html"))),
        mk("/404.html", "text/html; charset=utf-8", text_asset(include_bytes!("../../server/web/404.html"))),
        mk("/assets/app.css", "text/css; charset=utf-8", text_asset(include_bytes!("../../server/web/app.css"))),
        mk("/assets/app.js", "text/javascript; charset=utf-8", text_asset(include_bytes!("../../server/web/app.js"))),
        mk("/logo.svg", "image/svg+xml", text_asset(include_bytes!("../../server/web/logo.svg"))),
        mk("/favicon.svg", "image/svg+xml", text_asset(include_bytes!("../../server/web/favicon.svg"))),
        mk("/favicon-32.png", "image/png", include_bytes!("../../server/web/favicon-32.png").to_vec()),
        mk("/apple-touch-icon.png", "image/png", include_bytes!("../../server/web/apple-touch-icon.png").to_vec()),
        mk("/icon-192.png", "image/png", include_bytes!("../../server/web/icon-192.png").to_vec()),
        mk("/manifest.webmanifest", "application/manifest+json", text_asset(include_bytes!("../../server/web/manifest.webmanifest"))),
        mk("/assets/fonts/fraunces.woff2", "font/woff2", include_bytes!("../../server/web/fonts/fraunces.woff2").to_vec()),
        mk("/assets/fonts/fraunces-italic.woff2", "font/woff2", include_bytes!("../../server/web/fonts/fraunces-italic.woff2").to_vec()),
        mk("/assets/fonts/instrument-sans.woff2", "font/woff2", include_bytes!("../../server/web/fonts/instrument-sans.woff2").to_vec()),
        mk("/assets/fonts/instrument-sans-italic.woff2", "font/woff2", include_bytes!("../../server/web/fonts/instrument-sans-italic.woff2").to_vec()),
        mk("/assets/fonts/ibm-plex-mono-400.woff2", "font/woff2", include_bytes!("../../server/web/fonts/ibm-plex-mono-400.woff2").to_vec()),
        mk("/assets/fonts/hind-siliguri-400.woff2", "font/woff2", include_bytes!("../../server/web/fonts/hind-siliguri-400.woff2").to_vec()),
        mk("/assets/fonts/hind-siliguri-500.woff2", "font/woff2", include_bytes!("../../server/web/fonts/hind-siliguri-500.woff2").to_vec()),
        mk("/assets/fonts/licenses/OFL-fraunces.txt", "text/plain; charset=utf-8", text_asset(include_bytes!("../../server/web/fonts/licenses/OFL-fraunces.txt"))),
        mk("/assets/fonts/licenses/OFL-instrumentsans.txt", "text/plain; charset=utf-8", text_asset(include_bytes!("../../server/web/fonts/licenses/OFL-instrumentsans.txt"))),
        mk("/assets/fonts/licenses/OFL-ibmplexmono.txt", "text/plain; charset=utf-8", text_asset(include_bytes!("../../server/web/fonts/licenses/OFL-ibmplexmono.txt"))),
        mk("/assets/fonts/licenses/OFL-hindsiliguri.txt", "text/plain; charset=utf-8", text_asset(include_bytes!("../../server/web/fonts/licenses/OFL-hindsiliguri.txt"))),
    ]
}

pub fn find<'a>(assets: &'a [Asset], path: &str) -> Option<&'a Asset> {
    assets.iter().find(|a| a.path == path)
}
