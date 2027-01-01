// ── HTTP routes ──────────────────────────────────────────────────────

use axum::{
    extract::Path as AxumPath,
    http::StatusCode,
    response::{Html, IntoResponse},
    routing::{get, post},
    Json, Router,
};
use crossbeam_channel::Sender;
use std::{
    sync::{
        atomic::AtomicU32,
        Arc, Mutex,
    },
};

use crate::books::{list_cleaned_books, read_book_sentences};
use crate::constants::INDEX_HTML;
use crate::types::{
    ContextOutput, InputPayload, SensoryInput, SensoryPreview, Shared,
};

pub(crate) fn build_router(
    tx: Sender<SensoryInput>,
    shared: Arc<Mutex<Shared>>,
    sensory_preview: Arc<Mutex<SensoryPreview>>,
    shared_tick: Arc<AtomicU32>,
) -> Router {
    Router::new()
        .route("/", get(|| async { Html(INDEX_HTML) }))
        .route("/input", post({
            let tx = tx.clone();
            move |Json(payload): Json<InputPayload>| {
                let tx = tx.clone();
                async move {
                    match tx.try_send(SensoryInput::Text(payload)) {
                        Ok(()) => Json(serde_json::json!({"status": "ok", "sentences": 1})),
                        Err(err) => Json(serde_json::json!({
                            "status": "error",
                            "message": err.to_string(),
                        })),
                    }
                }
            }
        }))
        .route("/api/probe", post({
            let tx = tx.clone();
            let shared_tick = shared_tick.clone();
            move |Json(payload): Json<InputPayload>| {
                let tx = tx.clone();
                let shared_tick = shared_tick.clone();
                async move {
                    // T1.5 held-out probe: the prefix goes through the normal input
                    // path — the only input path that exists (zero physics change).
                    // Caveat (documented in RECON/T1_5 design doc): re-sending a
                    // prefix LTP-strengthens edges among its OWN words; the target
                    // next word is never sent, so the prediction itself stays honest.
                    // Harness protocol: POST prefix -> poll /api/context (now with
                    // per-entry soma) for a fixed dwell -> score top-k vs chance.
                    match tx.try_send(SensoryInput::Text(payload)) {
                        Ok(()) => Json(serde_json::json!({
                            "status": "ok",
                            "tick": shared_tick.load(std::sync::atomic::Ordering::Relaxed),
                            "poll": "/api/context",
                        })),
                        Err(err) => Json(serde_json::json!({
                            "status": "error",
                            "message": err.to_string(),
                        })),
                    }
                }
            }
        }))
        .route("/api/books", get(|| async { Json(list_cleaned_books()) }))
        .route("/api/book/:name", get(|AxumPath(name): AxumPath<String>| async move {
            let sentences = read_book_sentences(&name);
            if sentences.is_empty() {
                return (
                    StatusCode::NOT_FOUND,
                    Json(serde_json::json!({
                        "status": "error",
                        "message": format!("book not found: {name}"),
                    })),
                )
                    .into_response();
            }
            (StatusCode::OK, Json(serde_json::json!(sentences))).into_response()
        }))
        .route("/api/context", get({
            let shared = shared.clone();
            let shared_tick = shared_tick.clone();
            move || {
                let shared = shared.clone();
                let shared_tick = shared_tick.clone();
                async move {
                    let state = shared.lock().unwrap_or_else(|err| err.into_inner());
                    Json(ContextOutput {
                        tick: shared_tick.load(std::sync::atomic::Ordering::Relaxed),
                        context: state.context.clone(),
                        active_count: state.active_count,
                        node_count: state.node_count,
                    })
                }
            }
        }))
        .route("/api/sensory", get({
            let sensory_preview = sensory_preview.clone();
            move || {
                let sensory_preview = sensory_preview.clone();
                async move {
                    let preview = sensory_preview.lock().unwrap_or_else(|err| err.into_inner());
                    Json(serde_json::json!({
                        "text": preview.text,
                    }))
                }
            }
        }))
        .route("/api/stop_training", post(|| async {
            Json(serde_json::json!({
                "status": "ok",
                "stopped": 0,
            }))
        }))
}
