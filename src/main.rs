/// CadenGraph v6 — Spiking cognitive substrate
///
/// Eight mechanisms. No heuristics. Everything emerges from physics.
///   1. Leaky integrate-and-fire (soma + dendritic compartments)
///   2. Spike-timing-dependent plasticity (STDP)
///   3. Neuromodulation (DA/NE/ACh emergent from compartment mismatch)
///   4. Inhibitory interneurons (E/I balance via Dale's Law)
///   5. Homeostatic plasticity (intrinsic excitability regulation)
///   6. Sleep consolidation (offline STDP replay)
///   7. Abstraction neurogenesis (dense co-firing → new concept node)
///   8. Conservation of energy (firing budget = pre-fire soma; no amplification)
///
/// Reverberatory working memory (mutual edge boosts) and re-entrant
/// feedback emerge from the edge structure + normal fire→propagate.
///
/// No LLM. No transformers. No pretrained embeddings. No heuristics.
/// CPU + RAM only. Text → sub-word trigram features (SDR, not grandmother cells).
/// Input sets soma. Physics does the rest.
///
/// Edge storage: dynamic arena (edges.bin) — nodes store offset+count+cap.
/// No per-node edge ceiling. Grows as needed. Compacted during sleep.
///
///   POST /input  { "text": "..." }
///   GET  /context → what survived the physics (episodes + active features)
///   POST /sleep   → offline consolidation + edge arena compaction

mod constants;
mod util;
mod books;
mod types;
mod config;
mod logging;
mod arena;
mod physics;
mod speech;
mod diagnostics;
mod routes;

mod media;

use constants::*;
use util::*;
use books::*;
use types::*;
use config::*;
use logging::*;
use arena::*;
use physics::*;
use speech::*;
use diagnostics::*;
use routes::*;
use crossbeam_channel::{Receiver, Sender};
use std::{
    collections::{HashSet, VecDeque},
    fs::{self, OpenOptions},
    io,
    net::SocketAddr,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};


// ══════════════════════════════════════════════════════════════════════
// MAIN
// ══════════════════════════════════════════════════════════════════════

#[tokio::main]
async fn main() -> io::Result<()> {
    // Initialize runtime-tunable config (loads config.json if present)
    let _ = CFG.set(BrainConfig::load_or_default());

    println!("[brain] CadenGraph v6 — spiking cognitive substrate");
    println!("[brain] DIM={DIM} NODE_CAP={}M FILE={:.1}GB",
        NODE_CAP / 1_000_000, FILE_SIZE as f64 / 1e9);
    println!("[brain] Edge arena: {} slots cap ({:.1} GB virtual)",
        EDGE_ARENA_CAP, EDGE_FILE_SIZE as f64 / 1e9);
    println!("[brain] E/I balance: {:.0}% inhibitory | dynamic edges | 4 neuromodulators",
        cfg().inhibitory_ratio() * 100.0);

    let mut arena = Arena::open("brain.bin", "edges.bin")?;

    let (tx, rx): (Sender<SensoryInput>, Receiver<SensoryInput>) =
        crossbeam_channel::bounded(4096);

    let sleep_flag = Arc::new(AtomicBool::new(false));
    // (idle_sleep_enabled removed — sleep is now autonomously driven
    // by homeostatic pressure; no manual toggle needed.)
    let autoplay_enabled   = Arc::new(AtomicBool::new(false));
    let active_cancels: Arc<Mutex<Vec<Arc<AtomicBool>>>> = Arc::new(Mutex::new(Vec::new()));
    let shared_tick = Arc::new(AtomicU32::new(0));

    let (speak_tx, speak_rx): (
        Sender<tokio::sync::oneshot::Sender<SpeakOutput>>,
        Receiver<tokio::sync::oneshot::Sender<SpeakOutput>>,
    ) = crossbeam_channel::bounded(1);

    let initial_neuro = Neuromodulators::new();
    let initial_diag = unsafe {
        build_diag(arena.node_ptr(), arena.count, arena.edges.ptr(), arena.edges.used,
                   &HashSet::new(), 0, 0, 0, arena.feature_index.len(), 0, &initial_neuro, false,
                   &arena.region_index)
    };
    let shared = Arc::new(Mutex::new(Shared {
        context: vec![], active_count: 0, node_count: arena.count,
        diag: initial_diag,
        graph: GraphResponse::default(),
        raster: RasterResponse::default(),
    }));
    let sensory_preview = Arc::new(Mutex::new(SensoryPreview::default()));

    let _ = fs::create_dir_all(cleaned_dir());
    let _ = fs::create_dir_all(raw_dir());

    // ── HTTP server ──────────────────────────────────────────────────
    let app = build_router(
        tx.clone(), sleep_flag.clone(), autoplay_enabled.clone(),
        active_cancels.clone(), shared.clone(), sensory_preview.clone(),
        speak_tx.clone(), shared_tick.clone(),
    );

    let addr: SocketAddr = "0.0.0.0:7070".parse().unwrap();
    println!("[brain] http://{addr}");
    let (death_tx, mut death_rx) = tokio::sync::oneshot::channel::<&'static str>();
    let death_tx_http = Arc::new(Mutex::new(Some(death_tx)));
    tokio::spawn({
        let death_tx = death_tx_http.clone();
        async move {
            let listener = match tokio::net::TcpListener::bind(addr).await {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("[brain] FATAL: cannot bind {addr}: {e}");
                    if let Some(tx) = death_tx.lock().unwrap_or_else(|e| e.into_inner()).take() {
                        let _ = tx.send("http bind failed");
                    }
                    return;
                }
            };
            if let Err(e) = axum::serve(listener, app).await {
                eprintln!("[brain] FATAL: http server died: {e}");
                if let Some(tx) = death_tx.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    let _ = tx.send("http server died");
                }
            }
        }
    });
    drop(death_tx_http);

    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", &format!("http://localhost:{}", addr.port())])
        .spawn();

    // ── Physics thread ───────────────────────────────────────────────
    let shared_phys = shared.clone();
    let preview_phys = sensory_preview.clone();
    let sleep_flag_phys = sleep_flag.clone();
    let shared_tick_phys = shared_tick.clone();
    let death_tx_phys = {
        let (tx, rx) = tokio::sync::oneshot::channel::<&'static str>();
        let death_rx_phys = rx;
        tokio::spawn(async move {
            if let Ok(reason) = death_rx_phys.await {
                eprintln!("[brain] FATAL: physics thread died: {reason}");
                std::process::exit(1);
            }
        });
        tx
    };
    std::thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut active: HashSet<usize> = HashSet::new();
        let mut tick_n: u32 = {
            let h = unsafe { &*(arena.mmap.as_ptr() as *const BrainHeader) };
            if h.magic == BRAIN_MAGIC { h.tick as u32 } else { 0 }
        };
        let mut neuro: Neuromodulators = {
            let h = unsafe { &*(arena.mmap.as_ptr() as *const BrainHeader) };
            if h.magic == BRAIN_MAGIC { Neuromodulators::from_header(h) }
            else { Neuromodulators::new() }
        };
        let mut last_ctx: u32 = 0;
        let mut last_flush: u32 = 0;
        let mut last_input_tick: u32 = tick_n;
        let mut sentences_ingested: u64 = 0;
        let mut words_ingested: u64 = 0;

        let mut replay_buffer: VecDeque<Vec<usize>> = VecDeque::new();
        let mut prev_episode: Option<usize> = None;

        // Homeostatic sleep pressure (Process S)
        let mut sleep_pressure: f32 = 0.0;
        let mut last_sleep_tick: u32 = 0;
        let mut replay_since_sleep: usize = 0;

        let mut buf_remove: Vec<usize> = Vec::with_capacity(256);
        let mut buf_fired: Vec<usize> = Vec::with_capacity(256);
        let mut buf_wake: Vec<usize> = Vec::with_capacity(1024);
        // buf_evict removed — Step 1e: no longer artificially limiting active set
        let mut tick_stats = TickStats::default();
        let mut window_stats = WindowStats::default();
        let mut buf_reentrant: Vec<(usize, f32)> = Vec::with_capacity(cfg().reentrant_top_k() * 4);
        // Spike journal: (node_index, tick) for recently fired word/episode nodes.
        // speak_readout reads from this instead of doing BFS graph walks.
        let mut spike_journal: Vec<(usize, u32)> = Vec::with_capacity(512);
        // Spike raster buffer: (tick, node_index, modality) for ALL fired neurons.
        // Used for time×neuron raster plot visualization via /api/raster.
        let mut raster_buffer: Vec<(u32, usize, u8)> = Vec::with_capacity(5000);
        let mut eq_state = EquilibriumState::new();
        let mut last_eq_tick: u32 = 0;

        // ── Diagnostic logger ───────────────────────────────────────
        let fresh_brain = arena.count == 0;
        let mut diag_logger = DiagLogger::open(fresh_brain)
            .unwrap_or_else(|e| {
                eprintln!("[log] warning: could not open log: {e}");
                // Create a fallback that writes to /dev/null equivalent
                let f = OpenOptions::new().create(true).append(true)
                    .open(if cfg!(windows) { "NUL" } else { "/dev/null" }).unwrap();
                DiagLogger {
                    writer: std::io::BufWriter::new(f),
                    path: String::from("(none)"),
                }
            });
        let mut last_log_tick: u32 = 0;

        // Log boot event
        {
            let boot_diag = unsafe { build_diag(
                arena.node_ptr(), arena.count, arena.edges.ptr(), arena.edges.used,
                &active, tick_n,
                sentences_ingested, words_ingested,
                arena.feature_index.len(), rx.len(), &neuro, false,
                &arena.region_index,
            ) };
            let mut entry = DiagLogger::entry_from_diag(&boot_diag, "boot",
                Some(format!("fresh={fresh_brain}, nodes={}", arena.count)));
            entry.sleep_pressure = sleep_pressure;
            diag_logger.write(&entry);
        }

        loop {
            // Step 1e: dyn_cap removed. WTA, AHP, and soma decay naturally
            // limit population density. If they can't, that's a sign the
            // E/I balance or inhibition strength needs tuning — not that
            // we need an artificial cap.

            // ── Sleep check ──────────────────────────────────────────
            if sleep_flag_phys.load(Ordering::Relaxed) {
                sleep_flag_phys.store(false, Ordering::Relaxed);
                let mut diag = unsafe { build_diag(
                    arena.node_ptr(), arena.count, arena.edges.ptr(), arena.edges.used,
                    &active, tick_n,
                    sentences_ingested, words_ingested,
                    arena.feature_index.len(), rx.len(), &neuro, true,
                    &arena.region_index,
                ) };
                diag.sleep_pressure = sleep_pressure;
                shared_phys.lock().unwrap_or_else(|e| e.into_inner()).diag = diag.clone();

                // Log sleep start
                {
                    let entry = DiagLogger::entry_from_diag(&diag, "sleep_start",
                        Some(format!("pressure={sleep_pressure:.1}, replay_seqs={}", replay_buffer.len())));
                    diag_logger.write(&entry);
                }

                let pre_sleep_edges = arena.edges.used;
                unsafe {
                    sleep_cycle(
                        &mut arena, &mut active,
                        &mut tick_n, &mut neuro, &replay_buffer,
                        &mut buf_remove, &mut buf_fired, &mut buf_wake,
                    );
                }
                arena.flush(tick_n as u64, &neuro);

                // Log sleep end
                {
                    let post_diag = unsafe { build_diag(
                        arena.node_ptr(), arena.count, arena.edges.ptr(), arena.edges.used,
                        &active, tick_n,
                        sentences_ingested, words_ingested,
                        arena.feature_index.len(), rx.len(), &neuro, false,
                        &arena.region_index,
                    ) };
                    let edges_pruned = pre_sleep_edges.saturating_sub(arena.edges.used);
                    let entry = DiagLogger::entry_from_diag(&post_diag, "sleep_end",
                        Some(format!("edges_pruned={edges_pruned}, edges_after={}", arena.edges.used)));
                    diag_logger.write(&entry);
                }

                // Reset homeostatic accumulators — sleep relieved the pressure
                sleep_pressure = 0.0;
                replay_since_sleep = 0;
                last_sleep_tick = tick_n;
            }

            // ── Ingest ──────────────────────────────────────────────
            // ── Input processing ─────────────────────────────────────
            // Step 1c: Dwell gate removed. The brain's recurrent dynamics
            // and STDP naturally regulate input absorption — no need for
            // explicit throttling. If the network can't handle rapid input,
            // that's a sign the physics (WTA, inhibition, AHP) needs tuning,
            // not that we need an artificial gate.
            if let Ok(sensory) = rx.try_recv() {
                last_input_tick = tick_n;

                // ── Dispatch on modality ─────────────────────────────
                // MediaFrames are expanded into individual ingest calls
                // plus cross-modal temporal binding.
                let (text_input, media_frame) = match sensory {
                    SensoryInput::Text(p) => (Some(p), None),
                    SensoryInput::MediaFrame(f) => (
                        f.text.as_ref().map(|s| InputPayload { sentence: s.clone() }),
                        Some(f),
                    ),
                };

                // ── Update live sensory preview ──────────────────────
                {
                    let mut pv = preview_phys.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(ref mf) = media_frame {
                        // Only update preview if this frame belongs to the current video.
                        // Stale frames from a finished video (still in the channel) are
                        // ingested for training but must not flip media_active back to true.
                        let is_current = pv.expected_source.is_empty()
                            || mf.source == pv.expected_source;
                        if is_current {
                            pv.timestamp_ms = mf.timestamp_ms;
                            if !pv.media_path.is_empty() {
                                pv.media_active = true;
                            }
                            if let Some(ref audio) = mf.audio {
                                pv.mel = audio.mel.to_vec();
                            }
                            if let Some(ref frame) = mf.frame_rgb {
                                pv.frame_rgb = frame.clone();
                            }
                            if let Some(ref text) = mf.text {
                                pv.text = text.clone();
                            }
                        }
                    } else if let Some(ref p) = text_input {
                        // Pure text input (book feed)
                        pv.text = p.sentence.clone();
                        pv.media_active = false;
                    }
                }

                // Collect all node indices from this timeslice for cross-modal binding
                let mut frame_indices: Vec<usize> = Vec::new();

                // ── Audio ingest (gated) ─────────────────────────
                if cfg().enable_audio() {
                    if let Some(ref mf) = media_frame {
                        if let Some(ref audio) = mf.audio {
                            let key = media::audio_key(&audio.mel);
                            let (idx, is_novel) = if let Some(&existing) = arena.feature_index.get(&key) {
                                (existing, false)
                            } else {
                                let pos = media::audio_to_pos(&audio.mel);
                                let label = media::audio_label(audio.timestamp_ms, &mf.source);
                                (arena.alloc(pos, &label, key, MOD_AUDIO), true)
                            };

                            unsafe {
                                (*arena.node_ptr().add(idx)).soma = cfg().input_strength();
                            }
                            active.insert(idx);
                            frame_indices.push(idx);

                            if is_novel {
                                unsafe {
                                    region_sample(
                                        arena.node_ptr(), arena.count, &mut arena.edges,
                                        &arena.region_index, idx, MOD_AUDIO, &mut active,
                                    );
                                }
                            }
                        }
                    }
                }

                // ── Video ingest (gated) ─────────────────────────
                if cfg().enable_video() {
                    if let Some(ref mf) = media_frame {
                        if let Some(ref video) = mf.video {
                            let key = media::video_key(video);
                            let (idx, is_novel) = if let Some(&existing) = arena.feature_index.get(&key) {
                                (existing, false)
                            } else {
                                let pos = media::video_to_pos(video);
                                let label = media::video_label(video.timestamp_ms, &mf.source);
                                (arena.alloc(pos, &label, key, MOD_VIDEO), true)
                            };

                            unsafe {
                                (*arena.node_ptr().add(idx)).soma = cfg().input_strength();
                            }
                            active.insert(idx);
                            frame_indices.push(idx);

                            if is_novel {
                                unsafe {
                                    region_sample(
                                        arena.node_ptr(), arena.count, &mut arena.edges,
                                        &arena.region_index, idx, MOD_VIDEO, &mut active,
                                    );
                                }
                            }
                        }
                    }
                }

                // ── Text ingest ─────────────────────────────────────
                // Three-level hierarchy: trigrams → words → episodes
                // Trigrams are sub-lexical features (phoneme-like).
                // Words are the binding unit — they aggregate their trigrams
                // and provide a mid-level representation for neurogenesis
                // to form abstractions from. Episodes bind words into
                // sequential context (hippocampal episodic memory).
                if let Some(input) = text_input {

                let words: Vec<String> = input.sentence.split_whitespace()
                    .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
                              .to_string())
                    .filter(|w| !w.is_empty())
                    .collect();
                if !words.is_empty() {
                sentences_ingested += 1;
                words_ingested += words.len() as u64;
                diag_logger.write_event(tick_n, "input",
                    &format!("words={} text={}", words.len(), &input.sentence[..input.sentence.len().min(120)]));

                let mut prev_word_idx: Option<usize> = None;
                let mut sentence_indices: Vec<usize> = Vec::new();
                let mut word_indices: Vec<usize> = Vec::new();

                for word in &words {
                    let trigrams = extract_trigrams(word);

                    // ── Trigram layer ────────────────────────────────
                    let mut prev_tri: Option<usize> = None;
                    let mut word_tri_indices: Vec<usize> = Vec::new();

                    for trigram in &trigrams {
                        let key = hash64(trigram.as_bytes());
                        let (idx, is_novel) = if let Some(&existing) = arena.feature_index.get(&key) {
                            (existing, false)
                        } else {
                            let pos = text_to_pos(trigram);
                            (arena.alloc(pos, trigram, key, MOD_TEXT), true)
                        };

                        word_tri_indices.push(idx);
                        sentence_indices.push(idx);

                        let node_ptr = arena.node_ptr();
                        let node_count = arena.count;

                        unsafe {
                            (*node_ptr.add(idx)).soma = cfg().input_strength();

                            // Sequential trigram edges (within word)
                            // Phase 3a: All edges start with initial_weight — STDP differentiates them
                            if let Some(pi) = prev_tri {
                                add_edge(node_ptr, node_count, &mut arena.edges, pi, idx, cfg().initial_weight(), 0);
                                add_edge(node_ptr, node_count, &mut arena.edges, idx, pi, cfg().initial_weight(), 1);
                                active.insert(pi);
                            }

                            if is_novel {
                                region_sample(
                                    node_ptr, node_count, &mut arena.edges,
                                    &arena.region_index, idx, MOD_TEXT, &mut active,
                                );
                            }
                        }

                        active.insert(idx);
                        prev_tri = Some(idx);
                    }

                    // ── Word-level node ──────────────────────────────
                    // Centroid of constituent trigrams. Embedding is the
                    // average of its parts — a compositional representation
                    // that emerges from the trigram space. The word node
                    // acts as a binding site: trigrams→word (soma) lets
                    // trigram activation reconstitute the word; word→trigrams
                    // (dendrite) lets the word prime its parts for prediction.
                    if !word_tri_indices.is_empty() {
                        let word_key = hash64(format!("w:{}", word.to_lowercase()).as_bytes());
                        let (w_idx, is_novel_word) = if let Some(&existing) = arena.feature_index.get(&word_key) {
                            (existing, false)
                        } else {
                            // Centroid of trigram embeddings
                            let mut wpos = [0.0f32; DIM];
                            for &ti in &word_tri_indices {
                                let n = unsafe { &*arena.node_ptr().add(ti) };
                                for d in 0..DIM { wpos[d] += n.pos[d]; }
                            }
                            let nt = word_tri_indices.len() as f32;
                            for d in 0..DIM { wpos[d] /= nt; }
                            let norm: f32 = wpos.iter().map(|x| x * x).sum::<f32>().sqrt();
                            if norm > 1e-9 { for x in wpos.iter_mut() { *x /= norm; } }

                            let word_label = format!("w:{}", word.to_lowercase());
                            (arena.alloc(wpos, &word_label, word_key, MOD_TEXT), true)
                        };

                        let node_ptr = arena.node_ptr();
                        let node_count = arena.count;

                        unsafe {
                            // Trigram → word (soma): trigram activation drives the word
                            // Phase 3a: Unified initial_weight for all edges
                            for &ti in &word_tri_indices {
                                add_edge(node_ptr, node_count, &mut arena.edges, ti, w_idx, cfg().initial_weight(), 0);
                                // Word → trigram (dendrite): word primes its trigrams
                                add_edge(node_ptr, node_count, &mut arena.edges, w_idx, ti, cfg().initial_weight(), 1);
                            }

                            // Sequential word edges (between consecutive words)
                            if let Some(pw) = prev_word_idx {
                                add_edge(node_ptr, node_count, &mut arena.edges, pw, w_idx, cfg().initial_weight(), 0);
                                add_edge(node_ptr, node_count, &mut arena.edges, w_idx, pw, cfg().initial_weight(), 1);
                            }

                            // Word node gets moderate activation — not as strong as
                            // direct input (it should be driven by its trigrams converging)
                            // but enough to participate in the active set immediately
                            (*node_ptr.add(w_idx)).soma += cfg().input_strength() * 0.5;

                            if is_novel_word {
                                region_sample(
                                    node_ptr, node_count, &mut arena.edges,
                                    &arena.region_index, w_idx, MOD_TEXT, &mut active,
                                );
                            }
                        }

                        active.insert(w_idx);
                        word_indices.push(w_idx);
                        sentence_indices.push(w_idx);
                        prev_word_idx = Some(w_idx);
                    }
                }

                // ── Hippocampal episode binding ──────────────────
                // Episode centroid is computed from word-level nodes
                // (not trigrams) — this gives episodes a semantic
                // representation at the right granularity.
                {
                    let ep_text: String = words.join(" ");
                    if let Some(ep_idx) = unsafe { bind_episode(
                        &mut arena, &mut active, &word_indices,
                        &ep_text, tick_n, prev_episode, 0.3,
                    ) } {
                        sentence_indices.push(ep_idx);
                        prev_episode = Some(ep_idx);
                    }
                }

                frame_indices.extend(sentence_indices.iter().copied());

                } // end if !words.is_empty()
                } // end if let Some(input) = text_input

                // ── Sleep replay buffer ─────────────────────────────
                if !frame_indices.is_empty() {
                    replay_buffer.push_back(frame_indices.clone());
                    replay_since_sleep += 1;
                    if replay_buffer.len() > REPLAY_CAP { replay_buffer.pop_front(); }

                    // Sleep pressure from structural wiring: each ingested
                    // frame creates ~20–30 novel edges (trigram, word, episode).
                    sleep_pressure += frame_indices.len() as f32 * cfg().sleep_pressure_per_edge();
                }
            } // end if let Ok(sensory)

            // ── Advance tick ─────────────────────────────────────────
            // The biological clock never stops, even during idle. Every
            // tick runs the full physics: spontaneous activity, decay,
            // AHP recovery, noise, potential firing. This is Step 1b of
            // the biomimetic restoration — removing the active.is_empty()
            // gate that was causing brain death between inputs.
            tick_n = tick_n.wrapping_add(1);
            shared_tick_phys.store(tick_n, Ordering::Relaxed);

            // Heartbeat — confirm physics thread is alive
            if tick_n % 5000 == 0 {
                eprintln!("[phys] heartbeat tick={tick_n} active={} nodes={} edges_used={}",
                    active.len(), arena.count, arena.edges.used);
            }

            // ── Physics ──────────────────────────────────────────────
            unsafe {
                tick(arena.node_ptr(), arena.count, arena.edges.ptr(), &mut arena.edges,
                     &mut active, tick_n, &mut neuro,
                     &arena.region_index, &mut buf_remove, &mut buf_fired, &mut buf_wake,
                     &mut tick_stats);
            }
            window_stats.accumulate(&tick_stats, active.len());
            diag_logger.write_tick(tick_n, &tick_stats, active.len());

            // ── Spike journal: record word/episode spikes for speak ──
            unsafe {
                let node_ptr = arena.node_ptr();
                for &fi in &buf_fired {
                    if fi >= arena.count { continue; }
                    let n = &*node_ptr.add(fi);
                    if is_word_node(n) || (n.text_len > 0 && node_text(n).contains(' ')) {
                        spike_journal.push((fi, tick_n));
                    }
                    // Record spikes for raster visualization (downsample to keep buffer useful)
                    // At 7% firing with 68K nodes, ~5K spikes/tick. Sample ~1-in-8 to get ~600/tick.
                    if (fi.wrapping_mul(2654435761) & 7) == 0 {
                        raster_buffer.push((tick_n, fi, n.modality));
                    }
                }
                // Prune entries older than 500 ticks
                spike_journal.retain(|&(_, t)| tick_n.wrapping_sub(t) < 500);
                // Cap raster buffer at 50000 entries (~80 ticks at ~600 spikes/tick)
                if raster_buffer.len() > 50000 {
                    raster_buffer.drain(0..(raster_buffer.len() - 50000));
                }
            }

            // ── Equilibrium updater (every 100 ticks) ────────────────
            // Derived parameters (threshold, learning rates, leak hierarchy,
            // reverb, neurogenesis threshold, abstraction weights) self-tune
            // from actual system state. No heuristics — just physics seeking
            // equilibrium.
            if tick_n.wrapping_sub(last_eq_tick) >= 100 {
                unsafe {
                    equilibrium_update(
                        arena.node_ptr(), arena.count, arena.edges.ptr(),
                        tick_n, &mut eq_state,
                    );
                }
                last_eq_tick = tick_n;
            }

            // ── Sleep pressure accumulation (Process S) ─────────────
            // Each fired neuron drives ~LTP_SAMPLE_CAP STDP checks.
            // Pressure accumulates proportionally to synaptic potentiation.
            sleep_pressure += buf_fired.len() as f32 * cfg().sleep_pressure_per_ltp();

            // ── Neurogenesis ─────────────────────────────────────────
            if tick_n % cfg().neurogenesis_interval() == 0 {
                let pre_count = arena.count;
                unsafe { maybe_neurogenesis(&mut arena, &mut active, tick_n); }
                let born = arena.count - pre_count;
                if born > 0 {
                    let ng_diag = unsafe { build_diag(
                        arena.node_ptr(), arena.count, arena.edges.ptr(), arena.edges.used,
                        &active, tick_n,
                        sentences_ingested, words_ingested,
                        arena.feature_index.len(), rx.len(), &neuro, false,
                        &arena.region_index,
                    ) };
                    let entry = DiagLogger::entry_from_diag(&ng_diag, "neurogenesis",
                        Some(format!("new_nodes={born}")));
                    diag_logger.write(&entry);
                }
            }

            // ── Re-entrant feedback (the system hears itself think) ──
            // Step 1d: Re-entrant strength now tracks norepinephrine, not
            // a deterministic timer. NE is released during prediction errors
            // and sensory events, decays naturally (ne_decay), and directly
            // gates thalamocortical feedback. This is biomimetic: real
            // arousal state emerges from neuromodulator dynamics, not from
            // "time since last input." The brain thinks as long as NE is high,
            // regardless of external stimulation schedule.
            if tick_n % cfg().reentrant_interval() == 0 {
                let gated_strength = cfg().reentrant_strength() * (1.0 + neuro.norepinephrine);

                if gated_strength > 1e-6 {
                unsafe {
                    let node_ptr = arena.node_ptr();
                    let node_count = arena.count;
                    let edge_ptr = arena.edges.ptr();

                    buf_reentrant.clear();
                    for &i in active.iter() {
                        if i >= node_count { continue; }
                        let n = &*node_ptr.add(i);
                        if n.last_spike == 0 { continue; }
                        if n.edge_count == 0 { continue; }
                        let recency = 1.0 / (1.0 + tick_n.saturating_sub(n.last_spike) as f32 * 0.05);
                        buf_reentrant.push((i, n.soma.abs() + recency));
                    }
                    buf_reentrant.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
                    buf_reentrant.truncate(cfg().reentrant_top_k());

                    for &(ep_idx, _) in &buf_reentrant {
                        let ep = &*node_ptr.add(ep_idx);
                        let ec = ep.edge_count as usize;
                        let off = ep.edge_offset as usize;
                        let fan_out = ec.max(1) as f32;
                        for ei in 0..ec {
                            let e = &*edge_ptr.add(off + ei);
                            let ti = edge_idx(e.target);
                            if ti >= node_count { continue; }
                            if edge_compartment(e.target) != 0 { continue; }
                            let w = e.weight;
                            if w <= 0.0 { continue; }
                            let target = &mut *node_ptr.add(ti);
                            target.soma += gated_strength * w / fan_out;
                            if target.soma >= cfg().active_epsilon() {
                                active.insert(ti);
                            }
                        }
                    }
                }
                }
            }

            // ── Speak (post-physics, spike-driven) ────────────────────
            // TEMPORARY STUB: reads highest-soma word nodes from active set.
            // NO efference copy — spoken words already fire via physics,
            // and their spikes propagate through existing edges naturally.
            // Episode binding happens in HTTP handler if needed.
            if let Ok(resp_tx) = speak_rx.try_recv() {
                eprintln!("[phys] speak start (active) tick={tick_n} active={}", active.len());
                let node_ptr = arena.node_ptr();
                let node_count = arena.count;
                let edge_ptr = arena.edges.ptr();
                let active_ref = &active;
                let journal_ref = &spike_journal;
                let output = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    unsafe { speak_full(node_ptr, node_count, edge_ptr, active_ref, tick_n, journal_ref) }
                })).unwrap_or_else(|e| {
                    eprintln!("[phys] speak PANICKED (active): {:?}", e.downcast_ref::<&str>().copied()
                        .or_else(|| e.downcast_ref::<String>().map(|s| s.as_str())));
                    SpeakOutput::default()
                });

                let is_silent = output.text == "[silent]";
                let word_count = output.word_indices.len();
                diag_logger.write_event(tick_n, "speak",
                    &format!("words={} silent={} text={}",
                        word_count, is_silent,
                        &output.text[..output.text.len().min(120)]));

                eprintln!("[phys] speak done: {} words", word_count);
                let _ = resp_tx.send(output);
            }

            // Step 1e: Active-set eviction removed. The active set size
            // is now regulated purely by physics: neurons with soma below
            // active_epsilon are evicted in tick() Phase 1, WTA suppresses
            // competitors, AHP drives recently-fired neurons toward rest,
            // and leak drains inactive charge. If runaway excitation occurs,
            // tune wta_inhibition or inhibitory_ratio — don't band-aid it
            // with an artificial cap.

            // ── Context update (~20 ticks) ───────────────────────────
            if tick_n.wrapping_sub(last_ctx) >= 20 {
                let ctx = unsafe {
                    build_context(arena.node_ptr(), arena.count, &active, tick_n)
                };
                // Always run full build_diag — at ~10K sampled nodes it's cheap enough
                // to run every 20 ticks and avoids stale mixed-age data in the display.
                let mut diag = unsafe { build_diag(
                    arena.node_ptr(), arena.count, arena.edges.ptr(), arena.edges.used,
                    &active, tick_n,
                    sentences_ingested, words_ingested,
                    arena.feature_index.len(), rx.len(), &neuro, false,
                    &arena.region_index,
                ) };
                diag.sleep_pressure = sleep_pressure;
                // Always attach current window stats so /api/health sees live data
                diag.window = window_stats.clone();

                // ── Periodic diagnostic log ──────────────────────────
                // Sample every LOG_INTERVAL ticks — the brain's "EEG trace"
                if tick_n.wrapping_sub(last_log_tick) >= cfg().log_interval() {
                    let entry = DiagLogger::entry_from_diag(&diag, "sample", None);
                    diag_logger.write(&entry);
                    window_stats.reset();
                    last_log_tick = tick_n;
                }

                {
                    let mut g = shared_phys.lock().unwrap_or_else(|e| e.into_inner());
                    *g = Shared {
                        context: ctx,
                        active_count: active.len(),
                        node_count: arena.count,
                        diag,
                        graph: unsafe { build_graph(
                            arena.node_ptr(), arena.count, arena.edges.ptr(), &active, 50
                        ) },
                        raster: RasterResponse { spikes: raster_buffer.clone() },
                    };
                }
                last_ctx = tick_n;
            }

            // ── Flush (~1000 ticks) ──────────────────────────────────
            if tick_n.wrapping_sub(last_flush) >= 1000 {
                arena.flush(tick_n as u64, &neuro);
                last_flush = tick_n;
            }

            // ── Homeostatic sleep (Process S) ────────────────────────
            // The brain sleeps when it *needs* to, not on an idle timer.
            // Three independent physiological drives, any one sufficient:
            //   1. Synaptic load — cumulative LTP demands SHY downscaling
            //   2. Arena fragmentation — edge growth demands compaction
            //   3. Replay debt — unconsolidated sequences demand replay
            //
            // Guards (all must be true before any drive triggers sleep):
            //   - Input queue is drained (not mid-feed)
            //   - Active set has settled (not mid-thought)
            //   - Quiet period elapsed since last input (drowsy transition)
            //   - Cooldown since last sleep (prevent rapid cycling)
            //   - Not already sleeping
            // Sleep gating: adenosine (sleep_pressure) accumulates from
            // synaptic activity and eventually overpowers the ascending
            // arousal system regardless of cortical activity level.
            // The only hard gates: not mid-feed (rx empty), not mid-input
            // (quiet period elapsed), and cooldown since last sleep.
            // Activity level is NOT a gate — in biology, sleep pressure
            // overwhelms even high arousal states. A dense recurrent
            // network can sustain firing cascades indefinitely; sleep is
            // the mechanism that breaks them via SHY downscaling.
            if !sleep_flag_phys.load(Ordering::Relaxed) {
                let ready = rx.is_empty()
                    && tick_n.saturating_sub(last_input_tick) > cfg().sleep_quiet_ticks()
                    && tick_n.saturating_sub(last_sleep_tick) > cfg().sleep_cooldown_ticks();

                let synaptic_need  = sleep_pressure >= cfg().sleep_pressure_threshold();
                let arena_need     = arena.edges.used as f32
                    > EDGE_ARENA_CAP as f32 * cfg().sleep_arena_frac();
                let replay_need    = replay_since_sleep >= cfg().sleep_replay_debt();

                if ready && (synaptic_need || arena_need || replay_need) {
                    let reason = if synaptic_need { "synaptic load" }
                        else if arena_need { "arena fragmentation" }
                        else { "replay debt" };
                    println!("[sleep] homeostatic trigger: {} (pressure={:.1}, arena={:.1}%, replay_debt={}, active={})",
                        reason, sleep_pressure,
                        arena.edges.used as f64 / EDGE_ARENA_CAP as f64 * 100.0,
                        replay_since_sleep, active.len());
                    sleep_flag_phys.store(true, Ordering::Relaxed);
                }
            }

            if !rx.is_empty() || active.len() > 100 {
                std::thread::yield_now();
            } else {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        })); // end catch_unwind
        if result.is_err() {
            let _ = death_tx_phys.send("physics thread panicked");
        }
    });

    tokio::select! {
        _ = tokio::signal::ctrl_c() => {
            println!("[brain] shutdown (ctrl-c)");
        }
        Ok(reason) = &mut death_rx => {
            eprintln!("[brain] shutdown ({reason})");
        }
    }
    Ok(())
}
