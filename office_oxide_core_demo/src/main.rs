// SPDX-License-Identifier: MIT OR Apache-2.0
//! Static file server for the Office accessibility workspace.
//!
//! Nothing is processed here: documents never leave the browser. The server
//! serves the page from `static/`, the office_oxide WASM package from
//! `static/pkg/`, and the built BetterOffice packages under
//! `/npm/@betteroffice/<package>/`, the paths the page's import map names.

use std::path::{Path, PathBuf};

use axum::http::{HeaderValue, header};
use axum::routing::get;
use axum::{Json, Router};
use tower_http::services::ServeDir;
use tower_http::set_header::SetResponseHeaderLayer;

const PACKAGES: &[&str] = &["docx", "pptx", "xlsx", "fonts", "fonts-latin", "fonts-intl", "fonts-cjk"];

fn betteroffice_dir() -> PathBuf {
    std::env::var_os("BETTEROFFICE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../betteroffice"))
}

fn built(dir: &Path, package: &str) -> bool {
    dir.join("packages").join(package).join("dist").is_dir()
}

#[tokio::main]
async fn main() {
    let static_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("static");
    let bo = betteroffice_dir();
    let mut app = Router::new();
    for package in PACKAGES {
        for folder in ["dist", "assets"] {
            let dir = bo.join("packages").join(package).join(folder);
            app = app.nest_service(&format!("/npm/@betteroffice/{package}/{folder}"), ServeDir::new(dir));
        }
    }
    let samples = bo.join("apps/demo/public");
    let sample_names: Vec<&str> =
        ["betteroffice-demo.docx", "betteroffice-demo.pptx", "showcase.xlsx", "sample.xlsx"].into_iter().filter(|s| samples.join(s).is_file()).collect();
    let status = serde_json::json!({
        "betterofficeDir": bo.display().to_string(),
        "packages": PACKAGES.iter().map(|p| (p.to_string(), built(&bo, p))).collect::<std::collections::BTreeMap<_, _>>(),
        "engine": static_dir.join("pkg/office_oxide_a11y_bg.wasm").is_file(),
        "samples": sample_names,
    });
    for (package, ok) in status["packages"].as_object().into_iter().flatten() {
        if ok != true {
            eprintln!("warning: BetterOffice package '{package}' is not built under {}; see README.md", bo.display());
        }
    }
    if status["engine"] != true {
        eprintln!("warning: static/pkg is missing; build the office_oxide WASM package first, see README.md");
    }
    let app = app
        .nest_service("/samples", ServeDir::new(samples))
        .route("/api/status", get(move || { let s = status.clone(); async move { Json(s) } }))
        .fallback_service(ServeDir::new(static_dir))
        .layer(SetResponseHeaderLayer::overriding(header::CACHE_CONTROL, HeaderValue::from_static("no-cache")));

    let port = std::env::var("OFFICE_OXIDE_DEMO_PORT").ok().and_then(|v| v.parse::<u16>().ok()).unwrap_or(3100);
    let listener = match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("cannot listen on port {port}: {e}");
            std::process::exit(1);
        },
    };
    println!("office_oxide core demo running at http://localhost:{port}");
    if let Err(e) = axum::serve(listener, app).await {
        eprintln!("server error: {e}");
    }
}
