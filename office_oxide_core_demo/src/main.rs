// SPDX-License-Identifier: MIT OR Apache-2.0
//! Static file server for the Office accessibility workspace.
//!
//! Documents are opened and changed in the browser and are never sent here.
//! The server serves the page from `static/`, the office_oxide WASM package
//! from `static/pkg/`, and the built BetterOffice packages under
//! `/npm/@betteroffice/<package>/`, the paths the page's import map names.
//!
//! One thing does leave the browser, and only when asked for: the Layout
//! Detection and OCR Detection tabs send a picture of the rendered view (or
//! one picture of the document) to `/api/ml/…`, which this server passes on
//! to the layout and OCR service on this machine (`ml/`).

use std::path::{Path, PathBuf};

use axum::http::{HeaderValue, header};
use axum::routing::get;
use axum::{Json, Router};
use tower_http::services::ServeDir;
use tower_http::set_header::SetResponseHeaderLayer;

const PACKAGES: &[&str] = &[
    "docx",
    "pptx",
    "xlsx",
    "fonts",
    "fonts-latin",
    "fonts-intl",
    "fonts-cjk",
];

fn betteroffice_dir() -> PathBuf {
    std::env::var_os("BETTEROFFICE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../betteroffice"))
}

/// The import map of the editor page: every export of the built BetterOffice
/// engine packages, by the name the bundled editors import it under. Read
/// from each package's own `package.json`, so it follows BetterOffice.
fn editor_import_map(bo: &Path) -> serde_json::Value {
    let mut imports = serde_json::Map::new();
    let mut scopes = serde_json::Map::new();
    for package in PACKAGES {
        let dir = bo.join("packages").join(package);
        let Some(manifest) = std::fs::read(dir.join("package.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        else {
            continue;
        };
        let base = format!("/npm/@betteroffice/{package}/");
        let file = |target: &serde_json::Value| -> Option<String> {
            let path = match target {
                serde_json::Value::String(path) => path.as_str(),
                other => ["browser", "import", "default"]
                    .iter()
                    .find_map(|k| other.get(k)?.as_str())?,
            };
            let path = path.strip_prefix("./")?;
            // Only what the server hands out: the built files and assets.
            (path.starts_with("dist/") || path.starts_with("assets/"))
                .then(|| format!("{base}{path}"))
        };
        if let Some(exports) = manifest.get("exports").and_then(|e| e.as_object()) {
            for (key, target) in exports {
                let Some(url) = file(target) else { continue };
                let name = match key.as_str() {
                    "." => format!("@betteroffice/{package}"),
                    sub => format!("@betteroffice/{package}/{}", sub.trim_start_matches("./")),
                };
                imports.insert(name, url.into());
            }
        }
        // The package's private imports (`#session-worker`), as a browser
        // resolves them: scoped to the package's own files.
        let mut scope = serde_json::Map::new();
        if let Some(private) = manifest.get("imports").and_then(|e| e.as_object()) {
            for (name, target) in private {
                if let Some(url) = file(target) {
                    scope.insert(name.clone(), url.into());
                }
            }
        }
        if !scope.is_empty() {
            scopes.insert(base, scope.into());
        }
    }
    serde_json::json!({ "imports": imports, "scopes": scopes })
}

/// Where the layout and OCR service listens (`ml/`, started separately).
fn ml_url() -> String {
    std::env::var("OFFICE_OXIDE_ML_URL").unwrap_or_else(|_| "http://127.0.0.1:3101".to_string())
}

/// The largest picture passed on to the service, in bytes.
const MAX_ML_BODY: usize = 40 * 1024 * 1024;

/// Pass a request for `/api/ml/<path>` on to the service and its answer
/// back. Only the three paths the service has are passed on. When it is not
/// running, the answer says so and how to start it.
async fn ml_proxy(
    axum::extract::Path(path): axum::extract::Path<String>,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
    method: axum::http::Method,
    body: axum::body::Bytes,
) -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    if !matches!(path.as_str(), "health" | "layout-detect" | "ocr-detect") {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "no such service path"})),
        )
            .into_response();
    }
    let mut url = format!("{}/{path}", ml_url());
    if let Some(q) = query {
        url.push('?');
        url.push_str(&q);
    }
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    let client = CLIENT.get_or_init(reqwest::Client::new);
    let request = if method == axum::http::Method::POST {
        client.post(&url).body(body)
    } else {
        client.get(&url)
    };
    match request
        .timeout(std::time::Duration::from_secs(300))
        .send()
        .await
    {
        Ok(answer) => {
            let status =
                StatusCode::from_u16(answer.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            match answer.bytes().await {
                Ok(bytes) => (status, [(header::CONTENT_TYPE, "application/json")], bytes).into_response(),
                Err(e) => (StatusCode::BAD_GATEWAY, Json(serde_json::json!({"error": format!("the service answer could not be read: {e}")}))).into_response(),
            }
        },
        Err(e) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({
                "error": "the layout and OCR service is not running",
                "detail": e.to_string(),
                "start": "cd office_oxide_core_demo/ml && cargo run --release",
                "url": ml_url(),
            })),
        )
            .into_response(),
    }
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
            app = app.nest_service(
                &format!("/npm/@betteroffice/{package}/{folder}"),
                ServeDir::new(dir),
            );
        }
    }
    let samples = bo.join("apps/demo/public");
    let sample_names: Vec<&str> = [
        "betteroffice-demo.docx",
        "betteroffice-demo.pptx",
        "showcase.xlsx",
        "sample.xlsx",
    ]
    .into_iter()
    .filter(|s| samples.join(s).is_file())
    .collect();
    let status = serde_json::json!({
        "betterofficeDir": bo.display().to_string(),
        "packages": PACKAGES.iter().map(|p| (p.to_string(), built(&bo, p))).collect::<std::collections::BTreeMap<_, _>>(),
        "engine": static_dir.join("pkg/office_oxide_a11y_bg.wasm").is_file(),
        "editor": static_dir.join("editor/island.js").is_file()
            && ["docx-react", "xlsx-react", "pptx-react"].iter().all(|p| built(&bo, p)),
        "samples": sample_names,
    });
    for (package, ok) in status["packages"].as_object().into_iter().flatten() {
        if ok != true {
            eprintln!(
                "warning: BetterOffice package '{package}' is not built under {}; see README.md",
                bo.display()
            );
        }
    }
    if status["engine"] != true {
        eprintln!(
            "warning: static/pkg is missing; build the office_oxide WASM package first, see README.md"
        );
    }
    let editor_page = std::fs::read_to_string(static_dir.join("editor.html"))
        .unwrap_or_default()
        .replace("__IMPORT_MAP__", &editor_import_map(&bo).to_string());
    let app = app
        .route(
            "/editor.html",
            get(move || {
                let page = editor_page.clone();
                async move { axum::response::Html(page) }
            }),
        )
        .route(
            "/api/ml/{path}",
            get(ml_proxy)
                .post(ml_proxy)
                .layer(axum::extract::DefaultBodyLimit::max(MAX_ML_BODY)),
        )
        .nest_service("/samples", ServeDir::new(samples))
        .route(
            "/api/status",
            get(move || {
                let s = status.clone();
                async move { Json(s) }
            }),
        )
        .fallback_service(ServeDir::new(static_dir))
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-cache"),
        ));

    let port = std::env::var("OFFICE_OXIDE_DEMO_PORT")
        .ok()
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(3100);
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
