// SPDX-License-Identifier: MIT OR Apache-2.0
//! Layout detection and OCR for the office_oxide demo.
//!
//! The demo page renders a page, slide or sheet in the browser and sends the
//! picture here; this service runs rs_pdf_core's document layout detector or
//! its OCR pipeline on it and answers with boxes in the pixels of that
//! picture. Nothing is stored: a picture lives for the length of a request.
//!
//!   GET  /health                       which models are loaded, and why not
//!   POST /layout-detect?threshold=0.4  body: PNG or JPEG → `LayoutResult`
//!   POST /ocr-detect?level=line&language=en&recognize=true
//!                                      body: PNG or JPEG → `OcrResult`
//!
//! Models are read from rs-pdf-core's `runtime/` directory
//! (`RS_PDF_CORE_RUNTIME_DIR` overrides it) and the ONNX Runtime library from
//! `runtime/onnxruntime/` (`ORT_DYLIB_PATH` overrides it).

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rs_pdf_core::layout_detection::LayoutDetector;
use rs_pdf_core::ocr_detection::{
    DetectionLevel, Language, OcrDetector, PipelineOptions, RuntimeLayout, TextRecognizer,
};
use serde::Deserialize;
use serde_json::json;

/// The largest picture accepted, in bytes.
const MAX_IMAGE_BYTES: usize = 40 * 1024 * 1024;

fn runtime_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("RS_PDF_CORE_RUNTIME_DIR").map(PathBuf::from) {
        return Ok(dir);
    }
    let beside = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../rs-pdf-core/runtime");
    if beside.is_dir() {
        return Ok(beside);
    }
    Err("rs-pdf-core's runtime directory was not found; set RS_PDF_CORE_RUNTIME_DIR".to_string())
}

/// Point the ONNX Runtime loader at the library rs-pdf-core vendors, unless
/// the caller named one.
fn ensure_ort() -> Option<PathBuf> {
    if let Some(set) = std::env::var_os("ORT_DYLIB_PATH") {
        return Some(PathBuf::from(set));
    }
    let dir = runtime_dir().ok()?.join("onnxruntime");
    let found = [
        "libonnxruntime.dylib",
        "libonnxruntime.so",
        "onnxruntime.dll",
    ]
    .iter()
    .map(|name| dir.join(name))
    .find(|p| p.exists())?;
    // Set before any thread is started and before the first model is loaded.
    std::env::set_var("ORT_DYLIB_PATH", &found);
    Some(found)
}

// Each model is loaded on first use and kept. A model that failed to load
// keeps its reason, so every later request says the same thing quickly.
// Inference is serialised per model: a session is not shared between threads.

type Slot<T> = OnceLock<Result<Arc<Mutex<T>>, String>>;

fn layout() -> Result<Arc<Mutex<LayoutDetector>>, String> {
    static SLOT: Slot<LayoutDetector> = OnceLock::new();
    SLOT.get_or_init(|| {
        let dir = runtime_dir()?;
        LayoutDetector::from_runtime_dir(&dir)
            .map(|d| Arc::new(Mutex::new(d)))
            .map_err(|e| format!("the layout model could not be loaded: {e}"))
    })
    .clone()
}

fn ocr() -> Result<Arc<Mutex<OcrDetector>>, String> {
    static SLOT: Slot<OcrDetector> = OnceLock::new();
    SLOT.get_or_init(|| {
        let dir = runtime_dir()?;
        OcrDetector::from_runtime_dir(&dir)
            .map(|d| Arc::new(Mutex::new(d)))
            .map_err(|e| format!("the text detection model could not be loaded: {e}"))
    })
    .clone()
}

fn recognizer(language: &Language) -> Result<Arc<Mutex<TextRecognizer>>, String> {
    type Loaded = Result<Arc<Mutex<TextRecognizer>>, String>;
    static SLOTS: OnceLock<Mutex<std::collections::HashMap<String, Loaded>>> = OnceLock::new();
    let slots = SLOTS.get_or_init(Default::default);
    let mut slots = slots
        .lock()
        .map_err(|_| "recognizer cache poisoned".to_string())?;
    slots
        .entry(language.code())
        .or_insert_with(|| {
            let dir = runtime_dir()?;
            let layout = RuntimeLayout::scan(&dir).map_err(|e| e.to_string())?;
            let (onnx, dict) = layout.recognizer_paths(language).ok_or_else(|| {
                format!("no text recognition model is installed for '{}'", language.code())
            })?;
            TextRecognizer::load(onnx, dict, language.clone())
                .map(|r| Arc::new(Mutex::new(r)))
                .map_err(|e| format!("the text recognition model could not be loaded: {e}"))
        })
        .clone()
}

/// The widest piece of a line handed to the recogniser, as a multiple of
/// its height. The recogniser scales every crop to a fixed height and at
/// most a fixed width, so a whole line of body text would be squeezed until
/// its letters run together; pieces this wide are not.
const MAX_PIECE_RATIO: u32 = 6;

/// Cut a line of text into pieces no wider than `MAX_PIECE_RATIO` times its
/// height, between words: `(x, width)` of each piece.
///
/// Each cut is made in the middle of the widest run of columns holding no
/// ink in the second half of the piece's reach. The space between two words
/// is the widest gap a line has, so the cut falls between words whenever
/// that stretch holds one; the width of a space is never guessed. Ink is any
/// pixel that differs from `background`, the brightness of the paper. A
/// stretch with no blank column at all is cut where the limit falls.
///
/// `rows` are the rows of the crop the detector's own box covers. The
/// margin added round it can hold the edges of the lines above and below,
/// which would fill every gap, so only those rows are looked at for ink.
fn pieces(line: &image::GrayImage, rows: std::ops::Range<u32>, background: i32) -> Vec<(u32, u32)> {
    let (w, h) = line.dimensions();
    let limit = (h * MAX_PIECE_RATIO).max(2);
    if w <= limit {
        return vec![(0, w)];
    }
    let blank: Vec<bool> = (0..w)
        .map(|x| {
            rows.clone()
                .all(|y| (line.get_pixel(x, y).0[0] as i32 - background).abs() < 24)
        })
        .collect();
    let mut out = Vec::new();
    let mut from = 0;
    while w - from > limit {
        let reach = from + limit;
        let mut best: Option<(u32, u32)> = None;
        let mut x = from + limit / 2;
        while x < reach {
            if !blank[x as usize] {
                x += 1;
                continue;
            }
            let start = x;
            while x < reach && blank[x as usize] {
                x += 1;
            }
            if best.is_none_or(|(_, len)| x - start > len) {
                best = Some(((start + x) / 2, x - start));
            }
        }
        let cut = best.map_or(reach, |(at, _)| at);
        out.push((from, cut - from));
        from = cut;
    }
    out.push((from, w - from));
    out
}

/// The rows a line of text really covers.
///
/// The detector answers with the core of a line, which on large type is
/// much shorter than the letters. Starting from that core, the rows are
/// taken upwards and downwards for as long as they hold ink between the
/// box's left and right edges, and for at most the core's own height each
/// way, so that a line never takes in the one above or below it when the
/// two touch. `background` is the brightness of the paper. Returns
/// `(top, bottom)`, bottom exclusive.
fn text_rows(
    luma: &image::GrayImage,
    left: u32,
    width: u32,
    top: u32,
    height: u32,
    background: i32,
) -> (u32, u32) {
    let right = (left + width).min(luma.width());
    let bottom = (top + height).min(luma.height());
    if left >= right || top >= bottom {
        return (top, bottom);
    }
    let inked =
        |y: u32| (left..right).any(|x| (luma.get_pixel(x, y).0[0] as i32 - background).abs() >= 48);
    let reach = height.max(4);
    let mut up = top;
    while up > 0 && top - up < reach && inked(up - 1) {
        up -= 1;
    }
    let mut down = bottom;
    while down < luma.height() && down - bottom < reach && inked(down) {
        down += 1;
    }
    (up, down)
}

/// Read each detected line piece by piece and write the text into the
/// result. The boxes are widened to the rows their text covers (see
/// `text_rows`), so what is reported is the line and not its core.
fn read_lines(
    picture: &[u8],
    result: &mut rs_pdf_core::ocr_detection::OcrResult,
    recognizer: &dyn rs_pdf_core::ocr_detection::Recognizer,
) -> Result<(), String> {
    let img = image::load_from_memory(picture)
        .map_err(|e| format!("the picture could not be decoded: {e}"))?;
    let luma = img.to_luma8();
    let (width, height) = (img.width(), img.height());
    // The paper is the commonest brightness of the whole picture. Inside
    // one line of heavy type, ink can outnumber paper, so it is not judged
    // line by line.
    let mut histogram = [0u32; 256];
    for p in luma.pixels() {
        histogram[p.0[0] as usize] += 1;
    }
    let background = histogram
        .iter()
        .enumerate()
        .max_by_key(|(_, n)| **n)
        .map_or(255, |(v, _)| v as i32);
    for line in &mut result.boxes {
        let (top, bottom) =
            text_rows(&luma, line.left, line.width, line.top, line.height, background);
        line.top = top;
        line.height = bottom - top;
        // A little margin keeps the recogniser off the very edge of the ink.
        let pad = (line.height / 8).max(2);
        let x = line.left.saturating_sub(pad);
        let y = line.top.saturating_sub(pad);
        let w = (line.width + 2 * pad).min(width.saturating_sub(x));
        let h = (line.top + line.height + pad).min(height).saturating_sub(y);
        if w == 0 || h == 0 {
            continue;
        }
        let crop = img.crop_imm(x, y, w, h);
        let inner = (line.top - y)..(line.top - y + line.height).min(h);
        let crops: Vec<image::DynamicImage> = pieces(&crop.to_luma8(), inner, background)
            .into_iter()
            .filter(|(_, pw)| *pw > 0)
            .map(|(px, pw)| crop.crop_imm(px, 0, pw, h))
            .collect();
        if let Some(dir) = std::env::var_os("OFFICE_OXIDE_OCR_DEBUG_DIR") {
            for (i, c) in crops.iter().enumerate() {
                let _ = c.save(
                    std::path::Path::new(&dir)
                        .join(format!("line{}-{}-piece{i}.png", line.top, line.left)),
                );
            }
        }
        let read = recognizer.recognize(&crops).map_err(|e| e.to_string())?;
        let text: Vec<String> = read
            .iter()
            .map(|r| r.text.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        line.ocr_text = text.join(" ");
    }
    result.recognition_model = Some(recognizer.model_tag().to_string());
    Ok(())
}

fn fail(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

// The refusal is built once per bad request; its size is of no account.
#[allow(clippy::result_large_err)]
fn picture(body: &Bytes) -> Result<(), Response> {
    let png = body.starts_with(&[0x89, b'P', b'N', b'G']);
    let jpeg = body.starts_with(&[0xff, 0xd8]);
    if !png && !jpeg {
        return Err(fail(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "the body must be a PNG or JPEG picture",
        ));
    }
    Ok(())
}

async fn health() -> Json<serde_json::Value> {
    let (layout, ocr, rec) = tokio::task::spawn_blocking(|| {
        let reason = |r: Result<(), String>| r.err();
        (
            reason(layout().map(|_| ())),
            reason(ocr().map(|_| ())),
            reason(recognizer(&Language::En).map(|_| ())),
        )
    })
    .await
    .unwrap_or_else(|e| (Some(e.to_string()), Some(e.to_string()), Some(e.to_string())));
    Json(json!({
        "layout": layout.is_none(), "layoutError": layout,
        "ocr": ocr.is_none(), "ocrError": ocr,
        "recognizer": rec.is_none(), "recognizerError": rec,
        "runtimeDir": runtime_dir().ok().map(|d| d.display().to_string()),
        "onnxRuntime": std::env::var("ORT_DYLIB_PATH").ok(),
    }))
}

#[derive(Deserialize)]
struct LayoutQuery {
    threshold: Option<f32>,
}

async fn layout_detect(Query(q): Query<LayoutQuery>, body: Bytes) -> Response {
    if let Err(r) = picture(&body) {
        return r;
    }
    let threshold = q.threshold.filter(|t| (0.05..=0.99).contains(t));
    let done = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let detector = layout()?;
        let mut detector = detector
            .lock()
            .map_err(|_| "layout model lock poisoned".to_string())?;
        if let Some(t) = threshold {
            detector.set_score_threshold(t);
        }
        let result = detector
            .detect_image_bytes(&body)
            .map_err(|e| e.to_string())?;
        serde_json::to_value(&result).map_err(|e| e.to_string())
    })
    .await;
    match done {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(e)) => fail(StatusCode::SERVICE_UNAVAILABLE, e),
        Err(e) => fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct OcrQuery {
    level: Option<String>,
    language: Option<String>,
    recognize: Option<bool>,
}

async fn ocr_detect(Query(q): Query<OcrQuery>, body: Bytes) -> Response {
    if let Err(r) = picture(&body) {
        return r;
    }
    let level = match q.level.as_deref().unwrap_or("line") {
        "word" => DetectionLevel::Word,
        "line" => DetectionLevel::Line,
        "block" => DetectionLevel::Block,
        other => {
            return fail(
                StatusCode::BAD_REQUEST,
                format!("level '{other}' is not word, line or block"),
            )
        },
    };
    let language = match Language::from_code(q.language.as_deref().unwrap_or("en")) {
        Some(l) => l,
        None => return fail(StatusCode::BAD_REQUEST, "unknown language code"),
    };
    let recognize = q.recognize.unwrap_or(true);
    let done = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let detector = ocr()?;
        let detector = detector
            .lock()
            .map_err(|_| "text detection lock poisoned".to_string())?;
        // Detection still answers when no recognition model is installed;
        // the response then says why the boxes carry no text.
        let (rec, rec_note) = if recognize {
            match recognizer(&language) {
                Ok(r) => (Some(r), None),
                Err(e) => (None, Some(e)),
            }
        } else {
            (None, None)
        };
        let guard = match &rec {
            Some(r) => Some(
                r.lock()
                    .map_err(|_| "text recognition lock poisoned".to_string())?,
            ),
            None => None,
        };
        // Lines are read here, piece by piece (see `pieces`). Words and
        // blocks go through the library's own pipeline, which projects them
        // from lines it has read whole.
        let own_reading = level == DetectionLevel::Line;
        let options = PipelineOptions {
            level,
            recognizer: if own_reading {
                None
            } else {
                guard
                    .as_deref()
                    .map(|r| r as &dyn rs_pdf_core::ocr_detection::Recognizer)
            },
            ..PipelineOptions::default()
        };
        let mut result = detector
            .detect_image_bytes_pipeline(&body, options)
            .map_err(|e| e.to_string())?;
        if let (true, Some(recognizer)) = (own_reading, guard.as_deref()) {
            read_lines(&body, &mut result, recognizer)?;
        }
        let mut value = serde_json::to_value(&result).map_err(|e| e.to_string())?;
        if let (Some(note), Some(object)) = (rec_note, value.as_object_mut()) {
            object.insert("recognition_note".to_string(), note.into());
        }
        Ok(value)
    })
    .await;
    match done {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(e)) => fail(StatusCode::SERVICE_UNAVAILABLE, e),
        Err(e) => fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

fn main() {
    // Before the runtime starts its threads: the loader reads the variable.
    let ort = ensure_ort();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    runtime.block_on(async move {
        let app = Router::new()
            .route("/health", get(health))
            .route("/layout-detect", post(layout_detect))
            .route("/ocr-detect", post(ocr_detect))
            .layer(DefaultBodyLimit::max(MAX_IMAGE_BYTES));
        let port = std::env::var("OFFICE_OXIDE_ML_PORT")
            .ok()
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(3101);
        let listener = match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
            Ok(listener) => listener,
            Err(e) => {
                eprintln!("cannot listen on port {port}: {e}");
                std::process::exit(1);
            },
        };
        match &ort {
            Some(path) => println!("ONNX Runtime: {}", path.display()),
            None => eprintln!("warning: no ONNX Runtime library found; set ORT_DYLIB_PATH"),
        }
        println!("office_oxide demo ML service running at http://127.0.0.1:{port}");
        if let Err(e) = axum::serve(listener, app).await {
            eprintln!("server error: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GrayImage, Luma};

    /// White paper with black rectangles: `(x, y, width, height)`.
    fn paper(width: u32, height: u32, ink: &[(u32, u32, u32, u32)]) -> GrayImage {
        let mut img = GrayImage::from_pixel(width, height, Luma([255]));
        for &(x, y, w, h) in ink {
            for yy in y..y + h {
                for xx in x..x + w {
                    img.put_pixel(xx, yy, Luma([0]));
                }
            }
        }
        img
    }

    #[test]
    fn a_short_line_is_one_piece() {
        let line = paper(100, 20, &[(5, 4, 90, 12)]);
        assert_eq!(pieces(&line, 0..20, 255), vec![(0, 100)]);
    }

    #[test]
    fn a_long_line_is_cut_in_the_widest_gap_and_nothing_is_lost() {
        // Height 20, so a piece is at most 120 wide. "Words" 30 wide with
        // gaps of 4, and one gap of 14 at x = 98..112.
        let mut ink = Vec::new();
        let mut x = 0;
        for i in 0..8 {
            ink.push((x, 4, 30, 12));
            x += 30 + if i == 2 { 14 } else { 4 };
        }
        let line = paper(x, 20, &ink);
        let cut = pieces(&line, 0..20, 255);
        assert!(cut.len() >= 3);
        assert_eq!(cut[0], (0, 105), "the first cut is the middle of the wide gap");
        assert_eq!(cut.iter().map(|p| p.1).sum::<u32>(), x, "the pieces cover the line");
        assert!(cut.iter().all(|p| p.1 <= 120));
        // Each later cut also falls in a gap, never inside a word.
        for &(from, _) in &cut[1..] {
            assert!(
                ink.iter()
                    .all(|&(wx, _, ww, _)| from <= wx || from >= wx + ww),
                "cut at {from} is inside a word"
            );
        }
    }

    #[test]
    fn ink_in_the_margin_rows_does_not_hide_the_gaps() {
        // The line above leaves a solid bar in the top margin rows.
        let line = paper(300, 30, &[(0, 0, 300, 3), (0, 8, 130, 14), (150, 8, 150, 14)]);
        assert_eq!(pieces(&line, 5..25, 255)[0], (0, 140));
    }

    #[test]
    fn a_box_grows_to_the_rows_its_text_covers_and_stops_at_blank_paper() {
        // Text from row 20 to 49; the detector gave rows 30..40. Another line starts at 60.
        let page = paper(200, 100, &[(10, 20, 180, 30), (10, 60, 180, 20)]);
        assert_eq!(text_rows(&page, 10, 180, 30, 10, 255), (20, 50));
        // A box that is already right is left alone.
        assert_eq!(text_rows(&page, 10, 180, 20, 30, 255), (20, 50));
        // Lines that touch: growth stops after the core's own height.
        let touching = paper(200, 100, &[(10, 0, 180, 100)]);
        assert_eq!(text_rows(&touching, 10, 180, 40, 10, 255), (30, 60));
    }
}
