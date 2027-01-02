/// rustBrain — Text emergence engine
///
/// Text goes in. Dynamics, replay, and STDP do the rest.
/// No explicit language model. No pretrained embeddings. No hard-coded
/// workflow modules. Words, abstractions, and sequence traces emerge from
/// deterministic text features, local wiring, replay, and homeostasis.
///
/// Edge storage: dynamic arena (edges.bin) — nodes store offset+count+cap.
/// No per-node edge ceiling. Grows as needed. Compacted during sleep.
///
///   POST /input  { "text": "..." }
///   GET  /api/context → salient traces surviving the current dynamics
///
/// PROJECT THREAD: `PROJECT_THREAD.md` in this folder — status, next actions, decision log.
/// Trajectories + dependencies: `TRAJECTORIES.md`, `DEPENDENCIES.md`. Findings: `RECON/`.
/// Maintained by Juniper (Hermes agent). Last updated 2026-12-17.
/// Short version: text-emergence engine, no backprop, no transformer. Died April 2026 from
/// controller oscillation + depression-dominant STDP (diagnosis in PROJECT_THREAD.md).
/// Revival path: T1 patches in TRAJECTORIES.md — spectral cap, three-factor rules, k-WTA floor,
/// two-timescale controller. The brain.bin/edges.bin on disk are the April-10 trained state.

mod constants;
mod util;
mod books;
mod types;
mod config;
mod logging;
mod arena;
mod physics;
mod diagnostics;
mod routes;

use constants::*;
use util::*;
use books::*;
use types::*;
use config::*;
use logging::*;
use arena::*;
use physics::*;
use diagnostics::*;
use routes::*;
use crossbeam_channel::{Receiver, Sender};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::{self, OpenOptions},
    io,
    net::SocketAddr,
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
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

    println!("[brain] rustBrain — text emergence engine");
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
    let shared_tick = Arc::new(AtomicU32::new(0));
    let edge_req_id = Arc::new(AtomicU64::new(0));
    let shared = Arc::new(Mutex::new(Shared {
        context: vec![], active_count: 0, node_count: arena.count,
        edge_req: None, edge_resp: None,
    }));
    let sensory_preview = Arc::new(Mutex::new(SensoryPreview::default()));

    let _ = fs::create_dir_all(cleaned_dir());
    let _ = fs::create_dir_all(raw_dir());

    // ── HTTP server ──────────────────────────────────────────────────
    let app = build_router(
        tx.clone(), shared.clone(), sensory_preview.clone(), shared_tick.clone(),
        edge_req_id.clone(),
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
        let mut sentences_ingested: u64 = 0;
        let mut words_ingested: u64 = 0;

        let mut replay_buffer: VecDeque<Vec<usize>> = VecDeque::new();
        let mut active_hash_window: VecDeque<u64> = VecDeque::new();
        let mut active_hash_counts: HashMap<u64, u32> = HashMap::new();
        let mut last_sleep_replay_hashes: HashSet<u64> = HashSet::new();

        // Homeostatic sleep pressure (Process S)
        let mut sleep_pressure: f32 = 0.0;

        let mut buf_remove: Vec<usize> = Vec::with_capacity(256);
        let mut buf_fired: Vec<usize> = Vec::with_capacity(256);
        let mut buf_wake: Vec<usize> = Vec::with_capacity(1024);
        // buf_evict removed — Step 1e: no longer artificially limiting active set
        let mut tick_stats = TickStats::default();
        let mut window_stats = WindowStats::default();
        let mut buf_reentrant: Vec<(usize, f32)> = Vec::new();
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
                }
            });
        let mut last_log_tick: u32 = 0;

        let apply_sample_telemetry = |diag: &mut DiagSnapshot, window: &WindowStats, active_hash_counts: &HashMap<u64, u32>, eq_state: &EquilibriumState| {
            diag.window = window.clone();
            let drift_mean = if diag.window.embedding_drift_events > 0 {
                (diag.window.embedding_drift_total / diag.window.embedding_drift_events as f64) as f32
            } else {
                0.0
            };
            diag.embedding_drift_mean = if drift_mean.is_finite() { drift_mean.max(0.0) } else { 0.0 };
            diag.active_set_recurrence = if diag.active_count > 0 && diag.active_set_hash != 0 {
                active_hash_counts.get(&diag.active_set_hash).copied().unwrap_or(0)
            } else {
                0
            };
            // T1.5 measurement layer: copy the equilibrium observables. Read-only —
            // nothing here (or anywhere in T1.5 Part A) actuates these signals.
            diag.smoothed_branching_ratio = eq_state.smoothed_branching_ratio;
            diag.smoothed_edge_growth = eq_state.smoothed_edge_growth;
        };

        let remember_active_hash = |hash: u64, active_hash_window: &mut VecDeque<u64>, active_hash_counts: &mut HashMap<u64, u32>| {
            if hash == 0 {
                return;
            }
            *active_hash_counts.entry(hash).or_insert(0) += 1;
            active_hash_window.push_back(hash);
            while active_hash_window.len() > 256 {
                if let Some(old) = active_hash_window.pop_front() {
                    if let Some(count) = active_hash_counts.get_mut(&old) {
                        *count = count.saturating_sub(1);
                        if *count == 0 {
                            active_hash_counts.remove(&old);
                        }
                    }
                }
            }
        };

        let replay_buffer_metrics = |replay: &VecDeque<Vec<usize>>, previous_sleep: &HashSet<u64>| {
            let mut unique_hashes: HashSet<u64> = HashSet::new();
            let mut unique_nodes: HashSet<usize> = HashSet::new();
            let mut total_nodes = 0usize;
            let mut novel_hashes = 0usize;

            for seq in replay {
                let hash = fingerprint_indices(seq);
                if unique_hashes.insert(hash) && !previous_sleep.contains(&hash) {
                    novel_hashes += 1;
                }
                total_nodes += seq.len();
                for &idx in seq {
                    unique_nodes.insert(idx);
                }
            }

            let replay_candidates = replay.len() as u32;
            let replay_diversity = if replay_candidates > 0 {
                unique_hashes.len() as f32 / replay_candidates as f32
            } else {
                0.0
            };
            let replay_overlap = if total_nodes > 0 {
                1.0 - unique_nodes.len() as f32 / total_nodes as f32
            } else {
                0.0
            };
            let replay_novelty = if unique_hashes.is_empty() {
                0.0
            } else {
                novel_hashes as f32 / unique_hashes.len() as f32
            };

            (replay_candidates, replay_diversity, replay_overlap, replay_novelty)
        };

        // Log boot event
        {
            let mut boot_diag = unsafe { build_diag(
                arena.node_ptr(), arena.count, arena.edges.ptr(), arena.edges.used,
                &active, tick_n,
                sentences_ingested, words_ingested,
                arena.feature_index.len(), rx.len(), &neuro, false,
                &arena.region_index,
            ) };
            apply_sample_telemetry(&mut boot_diag, &WindowStats::default(), &active_hash_counts, &eq_state);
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
                apply_sample_telemetry(&mut diag, &window_stats, &active_hash_counts, &eq_state);
                let (replay_candidates, replay_diversity, replay_overlap, replay_novelty) =
                    replay_buffer_metrics(&replay_buffer, &last_sleep_replay_hashes);
                diag.replay_candidates = replay_candidates;
                diag.replay_diversity = replay_diversity;
                diag.replay_overlap = replay_overlap;
                diag.replay_novelty = replay_novelty;

                // Log sleep start
                {
                    let entry = DiagLogger::entry_from_diag(&diag, "sleep_start",
                        Some(format!("pressure={sleep_pressure:.1}, replay_seqs={}", replay_buffer.len())));
                    diag_logger.write(&entry);
                }

                let pre_sleep_edges = arena.edges.used;
                let pre_sleep_mean_weight = diag.mean_weight;
                let replay_summary = unsafe {
                    sleep_cycle(
                        &mut arena, &mut active,
                        &mut tick_n, &mut neuro, &replay_buffer,
                        &mut buf_remove, &mut buf_fired, &mut buf_wake,
                    )
                };
                arena.flush(tick_n as u64, &neuro);

                // Log sleep end
                {
                    let mut post_diag = unsafe { build_diag(
                        arena.node_ptr(), arena.count, arena.edges.ptr(), arena.edges.used,
                        &active, tick_n,
                        sentences_ingested, words_ingested,
                        arena.feature_index.len(), rx.len(), &neuro, false,
                        &arena.region_index,
                    ) };
                    apply_sample_telemetry(&mut post_diag, &window_stats, &active_hash_counts, &eq_state);
                    let replay_hash_set: HashSet<u64> = replay_summary.replay_hashes.iter().copied().collect();
                    let replay_novelty = if replay_hash_set.is_empty() {
                        0.0
                    } else {
                        replay_hash_set.iter()
                            .filter(|hash| !last_sleep_replay_hashes.contains(hash))
                            .count() as f32 / replay_hash_set.len() as f32
                    };
                    last_sleep_replay_hashes = replay_hash_set;
                    post_diag.replay_candidates = replay_summary.replay_candidates as u32;
                    post_diag.replay_replayed = replay_summary.replayed_sequences as u32;
                    post_diag.replay_diversity = replay_summary.replay_diversity;
                    post_diag.replay_overlap = replay_summary.replay_overlap;
                    post_diag.replay_novelty = replay_novelty;
                    post_diag.replay_plasticity_delta = post_diag.mean_weight - pre_sleep_mean_weight;
                    let edges_pruned = pre_sleep_edges.saturating_sub(arena.edges.used);
                    let entry = DiagLogger::entry_from_diag(&post_diag, "sleep_end",
                        Some(format!("edges_pruned={edges_pruned}, edges_after={}", arena.edges.used)));
                    diag_logger.write(&entry);
                }

                // Reset homeostatic accumulators — sleep relieved the pressure
                sleep_pressure = 0.0;
            }

            // ── Ingest ──────────────────────────────────────────────
            // ── Input processing ─────────────────────────────────────
            // Step 1c: Dwell gate removed. The brain's recurrent dynamics
            // and STDP naturally regulate input absorption — no need for
            // explicit throttling. If the network can't handle rapid input,
            // that's a sign the physics (WTA, inhibition, AHP) needs tuning,
            // not that we need an artificial gate.
            if let Ok(sensory) = rx.try_recv() {

                let text_input = match sensory {
                    SensoryInput::Text(p) => p,
                };

                // ── Update live sensory preview ──────────────────────
                preview_phys.lock().unwrap_or_else(|e| e.into_inner()).text = text_input.sentence.clone();

                // Collect all node indices from this timeslice for replay.
                let mut frame_indices: Vec<usize> = Vec::new();

                // ── Text ingest ─────────────────────────────────────
                // Two explicit text levels are built here: trigrams → words.
                // Trigrams are sub-lexical features (phoneme-like).
                // Words are the binding unit — they aggregate their trigrams
                // and provide a mid-level representation for neurogenesis
                // to form abstractions from. Sequential context is left in
                // recurrent word-word wiring and replay rather than being
                // hard-coded into a dedicated episode node per sentence.
                {
                let words: Vec<String> = text_input.sentence.split_whitespace()
                    .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
                              .to_string())
                    .filter(|w| !w.is_empty())
                    .collect();
                if !words.is_empty() {
                sentences_ingested += 1;
                words_ingested += words.len() as u64;
                diag_logger.write_event(tick_n, "input",
                    &format!("words={} text={}", words.len(), text_input.sentence.chars().take(120).collect::<String>()));

                // ── Create nodes and wire edges ──────────────────────────
                // Developmental prior: nodes start from a deterministic
                // trigram-hash scaffold, then local wiring + drift carve out
                // semantics from experience. No imported lexical geometry.
                let mut prev_word_idx: Option<usize> = None;
                let mut sentence_indices: Vec<usize> = Vec::new();

                for word in &words {
                    let trigrams = extract_trigrams(word);
                    let trigram_drive = if trigrams.is_empty() {
                        0.0
                    } else {
                        // A lexical percept carries a bounded afferent budget.
                        // Longer words distribute that drive across more
                        // sub-lexical features instead of injecting more total
                        // energy into cortex.
                        cfg().input_strength() / trigrams.len() as f32
                    };
                    let word_drive = cfg().input_strength() * 0.5;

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
                            (*node_ptr.add(idx)).soma += trigram_drive;

                            // Sequential trigram edges (within word)
                            if let Some(pi) = prev_tri {
                                add_edge(node_ptr, node_count, &mut arena.edges, pi, idx, cfg().initial_weight(), 0.0, 0, false);
                                add_edge(node_ptr, node_count, &mut arena.edges, idx, pi, cfg().initial_weight(), 0.0, 1, false);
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
                    // Word coordinates are the normalized centroid of their
                    // sub-lexical features. Similar forms begin nearby, but
                    // meaning still has to be learned through co-firing.
                    if !word_tri_indices.is_empty() {
                        let word_key = hash64(format!("w:{}", word.to_lowercase()).as_bytes());
                        let (w_idx, is_novel_word) = if let Some(&existing) = arena.feature_index.get(&word_key) {
                            (existing, false)
                        } else {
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
                            for &ti in &word_tri_indices {
                                add_edge(node_ptr, node_count, &mut arena.edges, ti, w_idx, cfg().initial_weight(), 0.0, 0, false);
                                add_edge(node_ptr, node_count, &mut arena.edges, w_idx, ti, cfg().initial_weight(), 0.0, 1, false);
                            }

                            // Sequential word edges (between consecutive words)
                            if let Some(pw) = prev_word_idx {
                                add_edge(node_ptr, node_count, &mut arena.edges, pw, w_idx, cfg().initial_weight(), 0.0, 0, false);
                                add_edge(node_ptr, node_count, &mut arena.edges, w_idx, pw, cfg().initial_weight(), 0.0, 1, false);
                            }

                            (*node_ptr.add(w_idx)).soma += word_drive;

                            if is_novel_word {
                                region_sample(
                                    node_ptr, node_count, &mut arena.edges,
                                    &arena.region_index, w_idx, MOD_TEXT, &mut active,
                                );
                            }
                        }

                        active.insert(w_idx);
                        sentence_indices.push(w_idx);
                        prev_word_idx = Some(w_idx);
                    }
                }

                frame_indices.extend(sentence_indices.iter().copied());

                } // end if !words.is_empty()
                }

                // ── Sleep replay buffer ─────────────────────────────
                if !frame_indices.is_empty() {
                    replay_buffer.push_back(frame_indices.clone());
                    if replay_buffer.len() > REPLAY_CAP { replay_buffer.pop_front(); }
                }
            } // end if let Ok(sensory)

            // ── T1.5 edge readout (measurement only) ─────────────────
            // Answer any pending /api/edges request from the HTTP side. Pure
            // read of the arena — no node/edge created or modified. Runs
            // every tick so readout latency is one tick.
            if let Some((req_id, word, target)) = {
                let mut g = shared_phys.lock().unwrap_or_else(|e| e.into_inner());
                g.edge_req.take()
            } {
                let v = unsafe {
                    edge_readout(arena.node_ptr(), arena.count, arena.edges.ptr(),
                                 &arena.feature_index, &word, target.as_deref(), 10)
                };
                let mut g = shared_phys.lock().unwrap_or_else(|e| e.into_inner());
                g.edge_resp = Some((req_id, v));
            }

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

            // ── Equilibrium updater (every 100 ticks) ────────────────
            // Derived parameters (threshold, learning rates, leak hierarchy,
            // reverb, neurogenesis threshold, abstraction weights) self-tune
            // from actual system state. No heuristics — just physics seeking
            // equilibrium.
            if tick_n.wrapping_sub(last_eq_tick) >= 100 {
                unsafe {
                    equilibrium_update(
                        arena.node_ptr(), arena.count, arena.edges.ptr(),
                            tick_n, &window_stats, neuro.is_sleeping, &mut eq_state,
                    );
                }
                last_eq_tick = tick_n;
            }

            // ── Sleep pressure accumulation (Process S) ─────────────
            // Tie pressure to actual potentiation events already produced by
            // the substrate rather than to ingest bookkeeping.
            sleep_pressure += tick_stats.ltp_events as f32 * cfg().sleep_pressure_per_ltp();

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
                    let mut total_reentrant_drive = 0.0f32;
                    for &i in active.iter() {
                        if i >= node_count { continue; }
                        let n = &*node_ptr.add(i);
                        if n.last_spike == 0 { continue; }
                        if n.edge_count == 0 { continue; }
                        let drive = n.soma.abs() + n.dendrite.max(0.0);
                        if drive <= cfg().active_epsilon() { continue; }
                        total_reentrant_drive += drive;
                        buf_reentrant.push((i, drive));
                    }

                    let total_budget = gated_strength * total_reentrant_drive;
                    for &(ep_idx, drive) in &buf_reentrant {
                        let ep = &*node_ptr.add(ep_idx);
                        let ec = ep.edge_count as usize;
                        let off = ep.edge_offset as usize;
                        let mut total_w = 0.0f32;
                        for ei in 0..ec {
                            let e = &*edge_ptr.add(off + ei);
                            if edge_compartment(e.target) != 0 { continue; }
                            total_w += e.weight.max(0.0);
                        }
                        if total_w <= 0.0 || total_budget <= 0.0 { continue; }
                        let source_budget = total_budget * drive / total_reentrant_drive;
                        for ei in 0..ec {
                            let e = &*edge_ptr.add(off + ei);
                            let ti = edge_idx(e.target);
                            if ti >= node_count { continue; }
                            if edge_compartment(e.target) != 0 { continue; }
                            let w = e.weight;
                            if w <= 0.0 { continue; }
                            let target = &mut *node_ptr.add(ti);
                            target.soma += source_budget * w / total_w;
                            if target.soma >= cfg().active_epsilon() {
                                active.insert(ti);
                            }
                        }
                    }
                }
                }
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
                if tick_n.wrapping_sub(last_log_tick) >= cfg().log_interval() {
                    let mut diag = unsafe { build_diag(
                        arena.node_ptr(), arena.count, arena.edges.ptr(), arena.edges.used,
                        &active, tick_n,
                        sentences_ingested, words_ingested,
                        arena.feature_index.len(), rx.len(), &neuro, false,
                        &arena.region_index,
                    ) };
                    diag.sleep_pressure = sleep_pressure;
                    apply_sample_telemetry(&mut diag, &window_stats, &active_hash_counts, &eq_state);
                    let entry = DiagLogger::entry_from_diag(&diag, "sample", None);
                    diag_logger.write(&entry);
                    remember_active_hash(diag.active_set_hash, &mut active_hash_window, &mut active_hash_counts);
                    window_stats.reset();
                    last_log_tick = tick_n;
                }

                {
                    // Field assignment (not whole-struct replace) so pending
                    // edge-readout request/answer survive the context update.
                    let mut g = shared_phys.lock().unwrap_or_else(|e| e.into_inner());
                    g.context = ctx;
                    g.active_count = active.len();
                    g.node_count = arena.count;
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
            // Two physiological drives are allowed to trigger it directly:
            //   1. Synaptic load — cumulative LTP demands SHY downscaling
            //   2. Arena fragmentation — edge growth demands compaction
            // Replay history is observed, but not allowed to force sleep via
            // a separate counter heuristic; consolidation demand should show
            // up through the physical load variables above.
            //
            // Guards (all must be true before any drive triggers sleep):
            //   - Input queue is drained (not mid-feed)
            //   - Not already sleeping
            // Sleep gating: adenosine (sleep_pressure) accumulates from
            // synaptic activity and eventually overpowers the ascending
            // arousal system regardless of cortical activity level.
            // The only hard gate here is not being mid-feed (rx empty).
            // Activity level is NOT a gate — in biology, sleep pressure
            // overwhelms even high arousal states. A dense recurrent
            // network can sustain firing cascades indefinitely; sleep is
            // the mechanism that breaks them via SHY downscaling.
            if !sleep_flag_phys.load(Ordering::Relaxed) {
                let ready = rx.is_empty();

                let synaptic_need  = sleep_pressure >= cfg().sleep_pressure_threshold();
                let arena_need     = arena.edges.used as f32
                    > EDGE_ARENA_CAP as f32 * cfg().sleep_arena_frac();

                if ready && (synaptic_need || arena_need) {
                    let reason = if synaptic_need { "synaptic load" }
                        else { "arena fragmentation" };
                    println!("[sleep] homeostatic trigger: {} (pressure={:.1}, arena={:.1}%, replay_buffer={}, active={})",
                        reason, sleep_pressure,
                        arena.edges.used as f64 / EDGE_ARENA_CAP as f64 * 100.0,
                        replay_buffer.len(), active.len());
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
