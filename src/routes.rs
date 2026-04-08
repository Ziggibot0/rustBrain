// ── HTTP routes ──────────────────────────────────────────────────────

use axum::{
    extract::{Multipart, Path as AxumPath},
    http::{header, StatusCode},
    response::{Html, IntoResponse},
    routing::{get, post},
    Json, Router,
};
use crossbeam_channel::Sender;
use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc, Mutex,
    },
};

use crate::books::*;
use crate::config::*;
use crate::constants::*;
use crate::media;
use crate::types::*;

pub(crate) fn build_router(
    tx: Sender<SensoryInput>,
    sleep_flag: Arc<AtomicBool>,
    autoplay_enabled: Arc<AtomicBool>,
    active_cancels: Arc<Mutex<Vec<Arc<AtomicBool>>>>,
    shared: Arc<Mutex<Shared>>,
    sensory_preview: Arc<Mutex<SensoryPreview>>,
    speak_tx: Sender<tokio::sync::oneshot::Sender<SpeakOutput>>,
    shared_tick: Arc<AtomicU32>,
) -> Router {
    Router::new()
        .route("/", get(|| async { Html(INDEX_HTML) }))
        .route("/input", post({
            let tx = tx.clone();
            move |Json(p): Json<InputPayload>| {
                let tx = tx.clone();
                async move {
                    // One input = one episode. No special-casing.
                    // Books send one sentence at a time (pre-split by the
                    // cleaner). Chat sends the user's message as-is. The
                    // brain treats them identically — same channel, same
                    // dwell gate, same physics.
                    let _ = tx.try_send(SensoryInput::Text(p));
                    Json(serde_json::json!({"status": "ok", "sentences": 1}))
                }
            }
        }))
        .route("/context", get({
            let s = shared.clone();
            move || { let s = s.clone(); async move {
                let g = s.lock().unwrap_or_else(|e| e.into_inner());
                Json(ContextOutput {
                    context: g.context.clone(),
                    active_count: g.active_count,
                    node_count: g.node_count,
                })
            }}
        }))
        .route("/think", get({
            let s = shared.clone();
            move || { let s = s.clone(); async move {
                let g = s.lock().unwrap_or_else(|e| e.into_inner());
                g.context.iter()
                    .map(|e| e.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" / ")
            }}
        }))
        .route("/api/diag", get({
            let s = shared.clone();
            let st = shared_tick.clone();
            move || { let s = s.clone(); let st = st.clone(); async move {
                let mut d = s.lock().unwrap_or_else(|e| e.into_inner()).diag.clone();
                d.tick = st.load(Ordering::Relaxed) as u64;
                Json(d)
            }}
        }))
        .route("/api/graph", get({
            let s = shared.clone();
            move || { let s = s.clone(); async move {
                let g = s.lock().unwrap_or_else(|e| e.into_inner());
                Json(g.graph.clone())
            }}
        }))
        .route("/api/raster", get({
            let s = shared.clone();
            move || { let s = s.clone(); async move {
                let g = s.lock().unwrap_or_else(|e| e.into_inner());
                Json(g.raster.clone())
            }}
        }))
        .route("/sleep", post({
            let flag = sleep_flag.clone();
            move || { let flag = flag.clone(); async move {
                flag.store(true, Ordering::Relaxed);
                Json(serde_json::json!({"status": "sleeping"}))
            }}
        }))
        .route("/speak", post({
            let tx = speak_tx.clone();
            move || { let tx = tx.clone(); async move {
                let (resp_tx, resp_rx) = tokio::sync::oneshot::channel();
                if tx.try_send(resp_tx).is_err() {
                    return Json(serde_json::json!({"text": "", "error": "busy"}));
                }
                match tokio::time::timeout(
                    std::time::Duration::from_secs(10), resp_rx
                ).await {
                    Ok(Ok(output)) => Json(serde_json::to_value(&output).unwrap_or_default()),
                    _ => Json(serde_json::json!({"text": "", "error": "timeout"})),
                }
            }}
        }))
        .route("/api/books", get(|| async {
            Json(list_cleaned_books())
        }))
        .route("/api/book/:name", get(|AxumPath(name): AxumPath<String>| async move {
            let safe_name: String = name.chars()
                .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            let sentences = read_book_sentences(&safe_name);
            Json(sentences)
        }))
        .route("/api/upload", post(|mut multipart: Multipart| async move {
            while let Ok(Some(field)) = multipart.next_field().await {
                let file_name = match field.file_name() {
                    Some(n) => n.to_string(),
                    None => continue,
                };
                let data = match field.bytes().await {
                    Ok(d) => d,
                    Err(e) => {
                        return Json(serde_json::json!({"status":"error","message":e.to_string()}));
                    }
                };

                let raw_path = raw_dir().join(&file_name);
                if fs::write(&raw_path, &data).is_err() {
                    return Json(serde_json::json!({"status":"error","message":"failed to save file"}));
                }

                let output = std::process::Command::new("python")
                    .arg("clean_books.py")
                    .arg(raw_path.to_string_lossy().as_ref())
                    .arg(cleaned_dir().to_string_lossy().as_ref())
                    .output();

                match output {
                    Ok(out) => {
                        let stdout = String::from_utf8_lossy(&out.stdout);
                        for line in stdout.lines().rev() {
                            if line.starts_with('{') {
                                if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                                    return Json(v);
                                }
                            }
                        }
                        let stderr = String::from_utf8_lossy(&out.stderr);
                        return Json(serde_json::json!({
                            "status": "error",
                            "message": format!("cleaner produced no output. stderr: {stderr}")
                        }));
                    }
                    Err(e) => {
                        return Json(serde_json::json!({
                            "status": "error",
                            "message": format!("failed to run python: {e}")
                        }));
                    }
                }
            }
            Json(serde_json::json!({"status":"error","message":"no file in upload"}))
        }))
        .route("/api/feed_media", post({
            let tx = tx.clone();
            let pv = sensory_preview.clone();
            let cancels = active_cancels.clone();
            move |mut multipart: Multipart| {
                let tx = tx.clone();
                let pv = pv.clone();
                let cancels = cancels.clone();
                async move {
                    while let Ok(Some(field)) = multipart.next_field().await {
                        let file_name = field.file_name()
                            .unwrap_or("media.mp4").to_string();
                        let data = match field.bytes().await {
                            Ok(d) => d,
                            Err(e) => return Json(serde_json::json!({"status":"error","message":e.to_string()})),
                        };

                        let media_dir = PathBuf::from("media");
                        let _ = fs::create_dir_all(&media_dir);
                        let media_path = media_dir.join(&file_name);
                        if fs::write(&media_path, &data).is_err() {
                            return Json(serde_json::json!({"status":"error","message":"failed to save media file"}));
                        }

                        let path_str = media_path.to_string_lossy().to_string();

                        // Set media path for live preview
                        {
                            let mut p = pv.lock().unwrap_or_else(|e| e.into_inner());
                            p.media_path = std::fs::canonicalize(&media_path)
                                .unwrap_or(media_path.clone())
                                .to_string_lossy().to_string();
                            p.media_active = true;
                            p.media_generation += 1;
                            p.expected_source = media_path.file_stem()
                                .map(|s| s.to_string_lossy().into_owned())
                                .unwrap_or_default();
                        }

                        // Create a media-specific channel that bridges to the main brain channel
                        let (media_tx, media_rx) = crossbeam_channel::bounded::<media::SensoryFrame>(64);
                        let brain_tx = tx.clone();
                        std::thread::spawn(move || {
                            while let Ok(frame) = media_rx.recv() {
                                if brain_tx.send(SensoryInput::MediaFrame(frame)).is_err() {
                                    break;
                                }
                            }
                        });

                        let cancel = Arc::new(AtomicBool::new(false));
                        cancels.lock().unwrap_or_else(|e| e.into_inner()).push(cancel.clone());
                        let pv_done = pv.clone();
                        let cancels_done = cancels.clone();
                        std::thread::spawn(move || {
                            let pipeline = media::MediaPipeline::new();
                            match pipeline.run(&path_str, media_tx, cancel.clone()) {
                                Ok(n) => println!("[media] fed {n} frames from {path_str}"),
                                Err(e) => eprintln!("[media] pipeline error: {e}"),
                            }
                            {
                                let mut p = pv_done.lock().unwrap_or_else(|e| e.into_inner());
                                p.media_active = false;
                                p.mel.clear();
                            }
                            // Remove this cancel flag from active list
                            let mut c = cancels_done.lock().unwrap_or_else(|e| e.into_inner());
                            c.retain(|f| !Arc::ptr_eq(f, &cancel));
                        });

                        return Json(serde_json::json!({
                            "status": "ok",
                            "message": format!("media pipeline started for {file_name}")
                        }));
                    }
                    Json(serde_json::json!({"status":"error","message":"no file in upload"}))
                }
            }
        }))
        // ── YouTube URL list management ──────────────────────────────────
        .route("/api/youtube", get(|| async {
            Json(load_youtube_entries())
        }))
        .route("/api/youtube/add", post(|Json(body): Json<serde_json::Value>| async move {
            let url = match body.get("url").and_then(|v| v.as_str()) {
                Some(u) => u.trim().to_string(),
                None => return Json(serde_json::json!({"status":"error","message":"missing url"})),
            };
            if url.is_empty() {
                return Json(serde_json::json!({"status":"error","message":"empty url"}));
            }

            let exe = ytdlp_exe();

            // Detect multi-video URL: playlist, channel, or user page
            let is_multi = url.contains("list=") || url.contains("/playlist")
                || url.contains("/@") || url.contains("/channel/")
                || url.contains("/c/") || url.contains("/user/");

            if is_multi {
                // Background import: full metadata extraction to check for subtitles.
                // This can take minutes for large playlists/channels — runs in a thread.
                let url_bg = url.clone();
                std::thread::spawn(move || {
                    println!("[yt] importing from {url_bg} (filtering for subtitles, oldest first)...");
                    let output = std::process::Command::new(&exe)
                        .args([
                            "--skip-download",
                            "--ignore-errors",
                            "--no-warnings",
                            "--playlist-reverse",
                            "--playlist-end", "10",
                            "--print",
                            "%(webpage_url)s\t%(title)s\t%(subtitles.en.-1.ext>NO)s\t%(automatic_captions.en.-1.ext>NO)s",
                            &url_bg,
                        ])
                        .stderr(std::process::Stdio::null())
                        .output();

                    match output {
                        Ok(o) => {
                            let text = String::from_utf8_lossy(&o.stdout);
                            let mut entries = load_youtube_entries();
                            let mut added = 0u32;
                            let mut no_subs = 0u32;
                            let mut dupes = 0u32;

                            for line in text.lines() {
                                let line = line.trim();
                                if line.is_empty() { continue; }
                                let parts: Vec<&str> = line.splitn(4, '\t').collect();
                                if parts.len() < 4 { continue; }
                                let vid_url = parts[0].trim().to_string();
                                let vid_title = parts[1].trim().to_string();
                                let has_manual = parts[2].trim() != "NO";
                                let has_auto = parts[3].trim() != "NO";

                                if vid_url.is_empty() { continue; }

                                if !has_manual && !has_auto {
                                    no_subs += 1;
                                    continue;
                                }

                                if entries.iter().any(|e| e.url == vid_url) {
                                    dupes += 1;
                                    continue;
                                }

                                let title = if vid_title.is_empty() { "Untitled".into() } else { vid_title };
                                entries.push(YoutubeEntry { url: vid_url, title, channel_url: url_bg.clone() });
                                added += 1;
                            }

                            save_youtube_entries(&entries);
                            println!("[yt] import done: {added} added, {no_subs} skipped (no en subs), {dupes} duplicates");
                        }
                        Err(e) => eprintln!("[yt] import failed: {e}"),
                    }
                });

                Json(serde_json::json!({
                    "status": "ok",
                    "title": "Importing playlist/channel — filtering for subtitles (check console)"
                }))
            } else {
                // Single video: check subtitles before adding
                let output = tokio::process::Command::new(&exe)
                    .args([
                        "--no-playlist", "--skip-download", "--no-warnings",
                        "--print",
                        "%(title)s\t%(subtitles.en.-1.ext>NO)s\t%(automatic_captions.en.-1.ext>NO)s",
                        &url,
                    ])
                    .output().await;

                let (title, has_subs) = match output {
                    Ok(o) if o.status.success() => {
                        let raw = String::from_utf8_lossy(&o.stdout).trim().to_string();
                        let parts: Vec<&str> = raw.splitn(3, '\t').collect();
                        let t = parts.first().unwrap_or(&"").to_string();
                        let manual = parts.get(1).unwrap_or(&"NO") != &"NO";
                        let auto = parts.get(2).unwrap_or(&"NO") != &"NO";
                        (if t.is_empty() { url.clone() } else { t }, manual || auto)
                    }
                    _ => (url.clone(), true), // on error, assume subs exist and let pipeline sort it out
                };

                if !has_subs {
                    return Json(serde_json::json!({"status":"error","message":format!("No English subtitles: {title}")}));
                }

                let mut entries = load_youtube_entries();
                if entries.iter().any(|e| e.url == url) {
                    return Json(serde_json::json!({"status":"exists","title":title}));
                }
                entries.push(YoutubeEntry { url: url.clone(), title: title.clone(), channel_url: String::new() });
                save_youtube_entries(&entries);
                Json(serde_json::json!({"status":"ok","title":title}))
            }
        }))
        .route("/api/youtube/fetch_more", post(|Json(body): Json<serde_json::Value>| async move {
            let channel_url = match body.get("channel_url").and_then(|v| v.as_str()) {
                Some(u) => u.trim().to_string(),
                None => return Json(serde_json::json!({"status":"error","message":"missing channel_url"})),
            };
            if channel_url.is_empty() {
                return Json(serde_json::json!({"status":"error","message":"empty channel_url"}));
            }

            let exe = ytdlp_exe();
            let entries = load_youtube_entries();
            // Count all entries from this channel (saved ones — no-sub skips weren't stored).
            // The initial import always fetches 10 playlist positions, so the next batch
            // must start at position 11 at minimum. Use max(already_have, 10) so that
            // even if some of the first 10 were filtered out (no subs), we don't re-fetch
            // the same playlist window and produce duplicates that consume the 10-slot budget.
            let already_have: usize = entries.iter().filter(|e| e.channel_url == channel_url).count();
            let offset = already_have.max(10);
            let start = offset + 1;
            let end = offset + 10;
            let start_str = start.to_string();
            let end_str = end.to_string();

            let ch_url = channel_url.clone();
            std::thread::spawn(move || {
                println!("[yt] fetching more from {ch_url} (playlist positions {start}..{end}, oldest first, have {already_have} saved)...");
                let output = std::process::Command::new(&exe)
                    .args([
                        "--skip-download",
                        "--ignore-errors",
                        "--no-warnings",
                        "--playlist-reverse",
                        "--playlist-start", &start_str,
                        "--playlist-end", &end_str,
                        "--print",
                        "%(webpage_url)s\t%(title)s\t%(subtitles.en.-1.ext>NO)s\t%(automatic_captions.en.-1.ext>NO)s",
                        &ch_url,
                    ])
                    .stderr(std::process::Stdio::null())
                    .output();

                match output {
                    Ok(o) => {
                        let text = String::from_utf8_lossy(&o.stdout);
                        let mut entries = load_youtube_entries();
                        let mut added = 0u32;
                        let mut no_subs = 0u32;
                        let mut dupes = 0u32;

                        for line in text.lines() {
                            let line = line.trim();
                            if line.is_empty() { continue; }
                            let parts: Vec<&str> = line.splitn(4, '\t').collect();
                            if parts.len() < 4 { continue; }
                            let vid_url = parts[0].trim().to_string();
                            let vid_title = parts[1].trim().to_string();
                            let has_manual = parts[2].trim() != "NO";
                            let has_auto = parts[3].trim() != "NO";

                            if vid_url.is_empty() { continue; }
                            if !has_manual && !has_auto { no_subs += 1; continue; }
                            if entries.iter().any(|e| e.url == vid_url) { dupes += 1; continue; }

                            let title = if vid_title.is_empty() { "Untitled".into() } else { vid_title };
                            entries.push(YoutubeEntry { url: vid_url, title, channel_url: ch_url.clone() });
                            added += 1;
                        }

                        save_youtube_entries(&entries);
                        println!("[yt] fetch_more done: {added} added, {no_subs} skipped (no en subs), {dupes} duplicates");
                    }
                    Err(e) => eprintln!("[yt] fetch_more failed: {e}"),
                }
            });

            Json(serde_json::json!({
                "status": "ok",
                "message": format!("Fetching items {}–{} from channel (oldest first)", start, end)
            }))
        }))
        .route("/api/youtube/remove", post(|Json(body): Json<serde_json::Value>| async move {
            let url = match body.get("url").and_then(|v| v.as_str()) {
                Some(u) => u.to_string(),
                None => return Json(serde_json::json!({"status":"error","message":"missing url"})),
            };
            let mut entries = load_youtube_entries();
            let before = entries.len();
            entries.retain(|e| e.url != url);
            save_youtube_entries(&entries);
            Json(serde_json::json!({"status":"ok","removed": before - entries.len()}))
        }))
        .route("/api/youtube/feed", post({
            let tx = tx.clone();
            let autoplay = autoplay_enabled.clone();
            let pv = sensory_preview.clone();
            let cancels = active_cancels.clone();
            move |Json(body): Json<serde_json::Value>| {
                let tx = tx.clone();
                let autoplay = autoplay.clone();
                let pv = pv.clone();
                let cancels = cancels.clone();
                async move {
                    let url = match body.get("url").and_then(|v| v.as_str()) {
                        Some(u) => u.to_string(),
                        None => return Json(serde_json::json!({"status":"error","message":"missing url"})),
                    };

                    let brain_tx = tx.clone();
                    std::thread::spawn(move || {
                        let mut current_url = url;
                        let mut consecutive_failures = 0u32;
                        loop {
                            println!("[yt] autoplay: starting {current_url}");
                            let video_path = match download_youtube(&current_url) {
                                Ok(p) => { consecutive_failures = 0; p }
                                Err(e) => {
                                    eprintln!("[yt] download failed for {current_url}: {e}");
                                    consecutive_failures += 1;
                                    if consecutive_failures >= 3 {
                                        eprintln!("[yt] 3 consecutive failures, stopping autoplay");
                                        break;
                                    }
                                    // Skip to next URL instead of stopping
                                    if !autoplay.load(Ordering::Relaxed) { break; }
                                    let entries = load_youtube_entries();
                                    if entries.is_empty() { break; }
                                    let seed = std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .unwrap_or_default()
                                        .subsec_nanos() as usize;
                                    let idx = seed.wrapping_add(current_url.len()) % entries.len();
                                    current_url = entries[idx].url.clone();
                                    continue;
                                }
                            };
                            println!("[yt] download complete: {}", video_path.display());
                            let path_str = video_path.to_string_lossy().to_string();

                            // Set media path for live preview (clear old state first)
                            {
                                let mut p = pv.lock().unwrap_or_else(|e| e.into_inner());
                                p.media_path = std::fs::canonicalize(&video_path)
                                    .unwrap_or(video_path.clone())
                                    .to_string_lossy().to_string();
                                p.media_active = true;
                                p.frame_rgb.clear();
                                p.mel.clear();
                                p.timestamp_ms = 0;
                                p.media_generation += 1;
                                p.expected_source = video_path.file_stem()
                                    .map(|s| s.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                            }

                            let (media_tx, media_rx) = crossbeam_channel::bounded::<media::SensoryFrame>(64);
                            let btx = brain_tx.clone();
                            std::thread::spawn(move || {
                                while let Ok(frame) = media_rx.recv() {
                                    // Blocking send: applies back-pressure through the
                                    // media channel so ffmpeg pacing stays in sync.
                                    if btx.send(SensoryInput::MediaFrame(frame)).is_err() { break; }
                                }
                            });
                            let cancel = Arc::new(AtomicBool::new(false));
                            cancels.lock().unwrap_or_else(|e| e.into_inner()).push(cancel.clone());
                            let pipeline = media::MediaPipeline::new();
                            match pipeline.run(&path_str, media_tx, cancel.clone()) {
                                Ok(n) => println!("[yt] pipeline done: {n} frames from {path_str}"),
                                Err(e) => eprintln!("[yt] pipeline error: {e}"),
                            }
                            // Remove finished cancel flag (drop mutex immediately)
                            {
                                let mut c = cancels.lock().unwrap_or_else(|e| e.into_inner());
                                c.retain(|f| !Arc::ptr_eq(f, &cancel));
                            }
                            // Signal JS that this video is done so it resets videoLoaded
                            {
                                let mut p = pv.lock().unwrap_or_else(|e| e.into_inner());
                                p.media_active = false;
                                p.mel.clear();
                                p.frame_rgb.clear();
                                p.timestamp_ms = 0;
                                p.media_path.clear();
                                p.expected_source.clear(); // reject stale frames from physics thread
                            }
                            // Autoplay: pick a random next URL from the saved list
                            if !autoplay.load(Ordering::Relaxed) { break; }
                            let entries = load_youtube_entries();
                            let others: Vec<_> = entries.iter()
                                .filter(|e| e.url != current_url)
                                .collect();
                            if others.is_empty() {
                                println!("[yt] autoplay: no other URLs available, stopping");
                                break;
                            }
                            let seed = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .subsec_nanos() as usize;
                            let idx = seed.wrapping_add(current_url.len()) % others.len();
                            current_url = others[idx].url.clone();
                            println!("[yt] autoplay → {current_url}");
                        }
                        {
                            let mut p = pv.lock().unwrap_or_else(|e| e.into_inner());
                            p.media_active = false;
                            p.mel.clear();
                        }
                    });

                    Json(serde_json::json!({"status":"ok","message":"download started — check console for progress"}))
                }
            }
        }))
        // ── Stop all training ────────────────────────────────────────
        .route("/api/stop_training", post({
            let cancels = active_cancels.clone();
            let autoplay = autoplay_enabled.clone();
            move || {
                let cancels = cancels.clone();
                let autoplay = autoplay.clone();
                async move {
                    autoplay.store(false, Ordering::Relaxed);
                    let mut c = cancels.lock().unwrap_or_else(|e| e.into_inner());
                    let stopped = c.len();
                    for flag in c.iter() {
                        flag.store(true, Ordering::Relaxed);
                    }
                    c.clear();
                    println!("[stop] cancelled {stopped} active pipeline(s)");
                    Json(serde_json::json!({"status":"ok","stopped": stopped}))
                }
            }
        }))
        // ── Toggle routes ─────────────────────────────────────────────
        // (idle sleep toggle removed — sleep is now autonomously homeostatic)
        .route("/api/autoplay", post({
            let flag = autoplay_enabled.clone();
            move || {
                let flag = flag.clone();
                async move {
                    let new_val = !flag.load(Ordering::Relaxed);
                    flag.store(new_val, Ordering::Relaxed);
                    Json(serde_json::json!({"enabled": new_val}))
                }
            }
        }))
        .route("/api/autoplay", get({
            let flag = autoplay_enabled.clone();
            move || {
                let flag = flag.clone();
                async move { Json(serde_json::json!({"enabled": flag.load(Ordering::Relaxed)})) }
            }
        }))
        // ── Config tuning endpoints ──────────────────────────────────────
        .route("/api/config", get(|| async {
            Json(serde_json::to_value(cfg().all_params()).unwrap_or_default())
        }))
        .route("/api/config", post(|Json(body): Json<HashMap<String, serde_json::Value>>| async move {
            let changes = cfg().apply_map(&body);
            if !changes.is_empty() { let _ = cfg().save(); }
            Json(serde_json::json!({
                "status": "ok",
                "changed": changes.len(),
                "details": changes.iter().map(|(n, o, v)| serde_json::json!({"name": n, "old": o, "new": v})).collect::<Vec<_>>(),
            }))
        }))
        .route("/api/config/reset", post(|| async {
            cfg().reset_all();
            let _ = cfg().save();
            Json(serde_json::json!({"status": "ok", "message": "all parameters reset to defaults"}))
        }))
        .route("/api/config/save", post(|| async {
            match cfg().save() {
                Ok(()) => Json(serde_json::json!({"status": "ok", "message": "saved to config.json"})),
                Err(e) => Json(serde_json::json!({"status": "error", "message": e.to_string()})),
            }
        }))
        // ── Sensory preview routes ───────────────────────────────────────
        .route("/api/sensory", get({
            let pv = sensory_preview.clone();
            move || {
                let pv = pv.clone();
                async move {
                    let p = pv.lock().unwrap_or_else(|e| e.into_inner());
                    Json(serde_json::json!({
                        "mel": p.mel,
                        "text": p.text,
                        "timestamp_ms": p.timestamp_ms,
                        "media_active": p.media_active,
                        "has_frame": !p.frame_rgb.is_empty(),
                        "has_media_file": !p.media_path.is_empty(),
                        "media_generation": p.media_generation,
                    }))
                }
            }
        }))
        .route("/api/sensory/frame", get({
            let pv = sensory_preview.clone();
            move || {
                let pv = pv.clone();
                async move {
                    let p = pv.lock().unwrap_or_else(|e| e.into_inner());
                    if p.frame_rgb.is_empty() {
                        return StatusCode::NO_CONTENT.into_response();
                    }
                    (
                        StatusCode::OK,
                        [
                            (header::CONTENT_TYPE, "application/octet-stream"),
                            (header::CACHE_CONTROL, "no-cache"),
                        ],
                        p.frame_rgb.clone(),
                    ).into_response()
                }
            }
        }))
        .route("/api/media/stream", get({
            let pv = sensory_preview.clone();
            move || {
                let pv = pv.clone();
                async move {
                    let path = {
                        let p = pv.lock().unwrap_or_else(|e| e.into_inner());
                        p.media_path.clone()
                    };
                    if path.is_empty() {
                        return StatusCode::NOT_FOUND.into_response();
                    }
                    match tokio::fs::read(&path).await {
                        Ok(data) => {
                            let ct = if path.ends_with(".mp4") { "video/mp4" }
                                else if path.ends_with(".webm") { "video/webm" }
                                else if path.ends_with(".mkv") { "video/x-matroska" }
                                else { "video/mp4" };
                            (
                                StatusCode::OK,
                                [
                                    (header::CONTENT_TYPE, ct),
                                    (header::CACHE_CONTROL, "no-store, no-cache, must-revalidate"),
                                ],
                                data,
                            ).into_response()
                        }
                        Err(_) => StatusCode::NOT_FOUND.into_response(),
                    }
                }
            }
        }))
        // ── Recall endpoint: extract a short clip from source media ──────
        // When the brain recalls audio/video nodes during chat, the UI calls
        // this to play back the actual moment. ffmpeg seeks to the timestamp
        // and extracts a ~3s clip as mp4.
        .route("/api/recall", get({
            move |axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>| {
                async move {
                    let source = match params.get("source") {
                        Some(s) => s.clone(),
                        None => return StatusCode::BAD_REQUEST.into_response(),
                    };
                    let ts: f32 = params.get("t")
                        .and_then(|t| t.parse().ok())
                        .unwrap_or(0.0);

                    // Sanitize source — alphanumeric, dash, underscore only
                    let safe_source: String = source.chars()
                        .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
                        .collect();
                    if safe_source.is_empty() {
                        return StatusCode::BAD_REQUEST.into_response();
                    }

                    // Find the source file in youtube/ directory
                    let yt_dir = std::path::PathBuf::from("youtube");
                    let mut found: Option<std::path::PathBuf> = None;
                    for ext in &["mp4", "mkv", "webm"] {
                        let p = yt_dir.join(format!("{safe_source}.{ext}"));
                        if p.exists() { found = Some(p); break; }
                    }
                    let path = match found {
                        Some(p) => p,
                        None => return StatusCode::NOT_FOUND.into_response(),
                    };

                    let ffmpeg = media::ffmpeg_exe();

                    // Extract ~3s clip starting 0.5s before the recalled moment
                    let start = (ts - 0.5).max(0.0);
                    let result = tokio::task::spawn_blocking(move || {
                        std::process::Command::new(&ffmpeg)
                            .args([
                                "-ss", &format!("{:.1}", start),
                                "-i", &path.to_string_lossy(),
                                "-t", "3",
                                "-c:v", "libx264", "-preset", "ultrafast",
                                "-c:a", "aac", "-b:a", "64k",
                                "-movflags", "+faststart+frag_keyframe+empty_moov",
                                "-f", "mp4",
                                "pipe:1",
                            ])
                            .stderr(std::process::Stdio::null())
                            .stdout(std::process::Stdio::piped())
                            .output()
                    }).await;

                    match result {
                        Ok(Ok(out)) if !out.stdout.is_empty() => {
                            (
                                StatusCode::OK,
                                [
                                    (header::CONTENT_TYPE, "video/mp4"),
                                    (header::CACHE_CONTROL, "max-age=300"),
                                ],
                                out.stdout,
                            ).into_response()
                        }
                        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                    }
                }
            }
        }))

}
