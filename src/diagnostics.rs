// ── Diagnostics ──────────────────────────────────────────────────────

use std::collections::{HashSet, VecDeque};

use crate::config::*;
use crate::constants::*;
use crate::logging::*;
use crate::types::*;
pub(crate) unsafe fn build_diag(
    node_ptr: *mut Node, node_count: usize,
    edge_ptr: *mut Edge,
    edge_slots_used: usize,
    active: &HashSet<usize>, tick_n: u32,
    sentences_ingested: u64, words_ingested: u64,
    unique_words: usize, queue_depth: usize, neuro: &Neuromodulators,
    sleeping: bool,
    region_index: &[Vec<usize>],
) -> DiagSnapshot {
    if node_count == 0 {
        return DiagSnapshot {
            tick: tick_n as u64, sentences_ingested, words_ingested,
            unique_words, queue_depth, active_count: active.len(),
            dopamine: neuro.dopamine, acetylcholine: neuro.acetylcholine,
            norepinephrine: neuro.norepinephrine, serotonin: neuro.serotonin,
            sleeping,
            region_stats: vec![(0, 0, 0); REGION_COUNT],
            ..DiagSnapshot::default()
        };
    }

    let tick32 = tick_n;
    let mut total_edges: usize = 0;
    let mut recently_fired: usize = 0;
    let mut refractory_count: usize = 0;
    let mut sum_m = 0.0f64;
    let mut sum_th = 0.0f64;
    let mut sum_w = 0.0f64;
    let mut pos_e: usize = 0;
    let mut neg_e: usize = 0;
    let mut orphan_count: usize = 0;
    let mut dead_count: usize = 0;
    let mut inhibitory_count: usize = 0;

    let sample_size = node_count.min(10_000);
    let step = if node_count <= sample_size { 1 } else { node_count / sample_size };

    let mut sampled = 0usize;
    let mut i = 0;
    while i < node_count {
        let n = &*node_ptr.add(i);
        sampled += 1;

        sum_m += n.soma as f64;
        let x_th = n.fire_count as f32 * cfg().homeo_scale();
        let live_th = cfg().threshold_floor() + x_th / (1.0 + x_th);
        sum_th += (live_th * if n.sign < 0 { 0.8 } else { 1.0 }) as f64;
        if n.sign < 0 { inhibitory_count += 1; }

        let ec = n.edge_count as usize;
        total_edges += ec;
        if ec == 0 { orphan_count += 1; }
        if n.last_spike == 0 && n.text_len > 0 { dead_count += 1; }
        if n.last_spike > 0 && tick32.saturating_sub(n.last_spike) < 100 {
            recently_fired += 1;
        }
        if n.refractory > 0 { refractory_count += 1; }

        let off = n.edge_offset as usize;
        for ei in 0..ec {
            let w = (*edge_ptr.add(off + ei)).weight;
            sum_w += w as f64;
            if w > 0.001 { pos_e += 1; }
            else if w < -0.001 { neg_e += 1; }
        }

        i += step;
    }

    let sn = sampled as f64;
    let scale = node_count as f64 / sn;

    let mut top: Vec<(String, f32)> = active.iter()
        .take(200)
        .map(|&idx| {
            let n = &*node_ptr.add(idx);
            let txt = String::from_utf8_lossy(&n.text[..(n.text_len as usize).min(TEXT_LEN)]);
            (txt.into_owned(), n.soma)
        })
        .filter(|(t, _)| !t.is_empty())
        .collect();
    top.sort_by(|a, b| b.1.total_cmp(&a.1));
    top.truncate(15);

    // ── Soma distribution of active neurons ─────────────────────────
    let mut soma_vals: Vec<f32> = active.iter()
        .filter(|&&idx| idx < node_count)
        .map(|&idx| (*node_ptr.add(idx)).soma)
        .collect();
    soma_vals.sort_by(|a, b| a.total_cmp(b));
    let soma_min = soma_vals.first().copied().unwrap_or(0.0);
    let soma_max = soma_vals.last().copied().unwrap_or(0.0);
    let soma_p90 = if soma_vals.is_empty() { 0.0 } else {
        soma_vals[(soma_vals.len() * 9 / 10).min(soma_vals.len() - 1)]
    };
    let soma_mean_active = if soma_vals.is_empty() { 0.0 } else {
        soma_vals.iter().sum::<f32>() / soma_vals.len() as f32
    };

    let total_edges_est = (total_edges as f64 * scale) as usize;
    let mean_ec = if sampled > 0 { total_edges as f32 / sampled as f32 } else { 0.0 };
    let mean_w = if total_edges > 0 { (sum_w / total_edges as f64) as f32 } else { 0.0 };

    // ── Per-region stats for heatmap visualization ───────────────────
    let mut region_stats: Vec<(u16, u16, u16)> = Vec::with_capacity(REGION_COUNT);
    for r in 0..REGION_COUNT {
        let column = &region_index[r];
        let node_count_in_col = column.len().min(u16::MAX as usize) as u16;
        let mut active_count = 0u16;
        let mut fired_count = 0u16;
        for &idx in column.iter() {
            if idx >= node_count { continue; }
            if active.contains(&idx) {
                active_count = active_count.saturating_add(1);
            }
            let n = &*node_ptr.add(idx);
            if n.last_spike > 0 && tick32.saturating_sub(n.last_spike) < 100 {
                fired_count = fired_count.saturating_add(1);
            }
        }
        region_stats.push((active_count, fired_count, node_count_in_col));
    }

    DiagSnapshot {
        tick: tick_n as u64,
        node_count,
        active_count: active.len(),
        total_edges: total_edges_est,
        mean_edge_count: mean_ec,
        edge_arena_used: edge_slots_used,
        recently_fired: (recently_fired as f64 * scale) as usize,
        firing_rate: recently_fired as f32 / sampled as f32,
        refractory_count: (refractory_count as f64 * scale) as usize,
        mean_membrane: (sum_m / sn) as f32,
        mean_threshold: (sum_th / sn) as f32,
        mean_weight: mean_w,
        positive_edges: (pos_e as f64 * scale) as usize,
        negative_edges: (neg_e as f64 * scale) as usize,
        orphan_count: (orphan_count as f64 * scale) as usize,
        dead_count: (dead_count as f64 * scale) as usize,
        inhibitory_count: (inhibitory_count as f64 * scale) as usize,
        sentences_ingested,
        words_ingested,
        unique_words,
        queue_depth,
        top_active: top,
        dopamine: neuro.dopamine,
        acetylcholine: neuro.acetylcholine,
        norepinephrine: neuro.norepinephrine,
        serotonin: neuro.serotonin,
        sleeping,
        sleep_pressure: 0.0, // set by caller (physics thread state, not derived from nodes)
        window: WindowStats::default(), // set by caller from accumulated stats
        threshold_floor: cfg().threshold_floor(),
        ltp_rate: cfg().ltp_rate(),
        ltd_rate: cfg().ltd_rate(),
        noise_amp: cfg().noise_amp(),
        input_strength: cfg().input_strength(),
        soma_min,
        soma_max,
        soma_p90,
        soma_mean_active,
        region_stats,
    }
}

// ── Context (what the brain is "thinking about") ──────────────────────

pub(crate) unsafe fn build_context(node_ptr: *mut Node, node_count: usize,
                        active: &HashSet<usize>, tick_n: u32) -> Vec<ContextEntry> {
    let mut episodes: Vec<(usize, u32, f32)> = Vec::new();

    for &i in active {
        if i >= node_count { continue; }
        let n = &*node_ptr.add(i);
        if n.text_len == 0 { continue; }
        let text = node_text(n);
        if !text.contains(' ') { continue; }
        if n.last_spike == 0 { continue; } // only show episodes that actually fired
        let recency = tick_n.saturating_sub(n.last_spike);
        episodes.push((i, recency, n.soma));
    }

    episodes.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.1.cmp(&b.1)));

    episodes.iter().take(12).map(|&(idx, recency, _)| {
        let n = &*node_ptr.add(idx);
        ContextEntry {
            text: node_text(n).trim().to_string(),
            recency,
        }
    }).collect()
}

/// Build graph visualization data — top-N active nodes with their mutual edges.
/// Used by `/api/graph` endpoint for 3D cluster rendering.
pub(crate) unsafe fn build_graph(
    node_ptr: *mut Node, node_count: usize,
    edge_ptr: *mut Edge,
    active: &HashSet<usize>,
    top_n: usize,
) -> GraphResponse {
    // Get top-N active nodes sorted by soma
    let mut candidates: Vec<(usize, f32)> = active.iter()
        .filter_map(|&i| {
            if i >= node_count { return None; }
            let n = &*node_ptr.add(i);
            if n.text_len == 0 { return None; }  // skip nodes without labels
            Some((i, n.soma))
        })
        .collect();
    candidates.sort_by(|a, b| b.1.total_cmp(&a.1));
    candidates.truncate(top_n);

    let node_set: HashSet<usize> = candidates.iter().map(|(i, _)| *i).collect();

    // Build nodes
    let mut nodes: Vec<GraphNode> = Vec::with_capacity(candidates.len());
    for &(idx, soma) in &candidates {
        let n = &*node_ptr.add(idx);
        let label = node_text(n);
        nodes.push(GraphNode {
            id: idx,
            label,
            soma,
            region: n.region,
            x: n.pos[0],
            y: n.pos[1],
            z: if DIM >= 3 { n.pos[2] } else { 0.0 },
        });
    }

    // Build edges between nodes in the graph (mutual connections)
    let mut edges: Vec<GraphEdge> = Vec::new();
    for &(src_idx, _) in &candidates {
        let n = &*node_ptr.add(src_idx);
        let ec = n.edge_count as usize;
        let off = n.edge_offset as usize;
        for ei in 0..ec {
            let e = &*edge_ptr.add(off + ei);
            let target_idx = edge_idx(e.target);
            if node_set.contains(&target_idx) {
                let weight = e.weight;
                // Only show edges above a weight threshold to avoid hairball
                if weight.abs() > 0.1 {
                    edges.push(GraphEdge {
                        source: src_idx,
                        target: target_idx,
                        weight,
                    });
                }
            }
        }
    }

    GraphResponse { nodes, edges }
}

// ═══════════════════════════════════════════════════════════════════════
//  Real-time health checks — deterministic failure-mode detection
// ═══════════════════════════════════════════════════════════════════════

fn check(
    name: &'static str, category: &'static str,
    value: f64, lo: f64, hi: f64,
    warn_lo: f64, warn_hi: f64,
    desc: String,
) -> HealthCheck {
    let status = if value >= lo && value <= hi { "ok" }
        else if value >= warn_lo && value <= warn_hi { "warn" }
        else { "critical" };
    HealthCheck { name, category, status, value, target_lo: lo, target_hi: hi, description: desc }
}

pub(crate) fn run_health_checks(
    diag: &DiagSnapshot,
    window: &WindowStats,
    speech_ring: &VecDeque<SpeechTelemetry>,
) -> HealthReport {
    let mut checks: Vec<HealthCheck> = Vec::with_capacity(24);

    // ── Physics checks ──────────────────────────────────────────────

    checks.push(check(
        "firing_rate", "physics",
        diag.firing_rate as f64, 0.05, 0.10, 0.01, 0.25,
        format!("Sampled firing rate = {:.4}. Target: 5-10% (sparse cortical coding).", diag.firing_rate),
    ));

    let active_frac = if diag.node_count > 0 { diag.active_count as f64 / diag.node_count as f64 } else { 0.0 };
    checks.push(check(
        "runaway_excitation", "physics",
        active_frac, 0.0, 0.15, 0.0, 0.30,
        format!("Active/total = {:.4} ({}/{}). >15% suggests runaway excitation.", active_frac, diag.active_count, diag.node_count),
    ));

    let ei_ratio = if diag.inhibitory_count > 0 {
        (diag.node_count.saturating_sub(diag.inhibitory_count)) as f64 / diag.inhibitory_count as f64
    } else { 0.0 };
    checks.push(check(
        "ei_ratio", "physics",
        ei_ratio, 3.0, 5.0, 1.5, 10.0,
        format!("E/I neuron ratio = {:.2}. Biological target: ~4:1.", ei_ratio),
    ));

    checks.push(check(
        "mean_weight", "physics",
        diag.mean_weight as f64, 0.01, 0.50, 0.001, 2.0,
        format!("Mean edge weight = {:.4}. <0.001 = synaptic collapse, >2.0 = weight explosion.", diag.mean_weight),
    ));

    checks.push(check(
        "mean_threshold", "physics",
        diag.mean_threshold as f64, 0.3, 1.5, 0.1, 3.0,
        format!("Mean threshold = {:.3}. Too high = nothing fires, too low = everything fires.", diag.mean_threshold),
    ));

    checks.push(check(
        "soma_saturation", "physics",
        diag.soma_p90 as f64, 0.1, 5.0, 0.01, 50.0,
        format!("P90 soma (active) = {:.3}. >50 = membrane voltages blowing up.", diag.soma_p90),
    ));

    let orphan_frac = if diag.node_count > 0 { diag.orphan_count as f64 / diag.node_count as f64 } else { 0.0 };
    checks.push(check(
        "orphan_fraction", "physics",
        orphan_frac, 0.0, 0.10, 0.0, 0.30,
        format!("Orphan rate = {:.3} ({} nodes with 0 edges).", orphan_frac, diag.orphan_count),
    ));

    let death_rate = if diag.node_count > 0 { diag.dead_count as f64 / diag.node_count as f64 } else { 0.0 };
    checks.push(check(
        "death_rate", "physics",
        death_rate, 0.0, 0.15, 0.0, 0.40,
        format!("Death rate = {:.3} ({} dead nodes). >40% = brain is dying.", death_rate, diag.dead_count),
    ));

    // ── Window-derived checks (per-LOG_INTERVAL dynamics) ───────────

    let fired_w = window.fired.max(1);

    let prop_ratio = if fired_w > 0 { window.propagation_events as f64 / fired_w as f64 } else { 0.0 };
    checks.push(check(
        "propagation_ratio", "physics",
        prop_ratio, 0.5, 5.0, 0.01, 20.0,
        format!("Propagation/fired = {:.2}. <0.01 = spikes don't spread, >20 = explosive cascade.", prop_ratio),
    ));

    let wta_ratio = if fired_w > 0 { window.wta_suppressions as f64 / fired_w as f64 } else { 0.0 };
    checks.push(check(
        "wta_kill_ratio", "physics",
        wta_ratio, 0.2, 2.0, 0.0, 10.0,
        format!("WTA suppressions/fired = {:.2}. >10 = lateral inhibition quenching everything.", wta_ratio),
    ));

    let ltp_total = window.ltp_events + window.ltd_events;
    let ltp_frac = if ltp_total > 0 { window.ltp_events as f64 / ltp_total as f64 } else { 0.5 };
    checks.push(check(
        "ltp_ltd_balance", "physics",
        ltp_frac, 0.3, 0.7, 0.05, 0.95,
        format!("LTP fraction = {:.2} (LTP={}, LTD={}). <0.05 = no potentiation, >0.95 = no depression.", ltp_frac, window.ltp_events, window.ltd_events),
    ));

    let branching = if fired_w > 0 { window.wakeups as f64 / fired_w as f64 } else { 0.0 };
    checks.push(check(
        "branching_ratio", "physics",
        branching, 0.8, 1.2, 0.3, 3.0,
        format!("Branching (wakeups/fired) = {:.2}. ~1.0 = critical regime (optimal).", branching),
    ));

    let spontaneous_only = window.wakeups == 0 && fired_w > 1;
    checks.push(check(
        "spontaneous_only", "physics",
        if spontaneous_only { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0, 0.5,
        format!("Spontaneous-only = {}. True = nothing propagates through edges.", spontaneous_only),
    ));

    checks.push(check(
        "sleep_pressure", "physics",
        diag.sleep_pressure as f64, 0.0, cfg().sleep_pressure_threshold() as f64, 0.0, cfg().sleep_pressure_threshold() as f64 * 2.0,
        format!("Sleep pressure = {:.1} (threshold={}).", diag.sleep_pressure, cfg().sleep_pressure_threshold()),
    ));

    // ── Speech checks (from telemetry ring buffer) ──────────────────

    if !speech_ring.is_empty() {
        let silent_count = speech_ring.iter().filter(|t| t.was_silent).count();
        let silent_rate = silent_count as f64 / speech_ring.len() as f64;
        checks.push(check(
            "speech_silent_rate", "speech",
            silent_rate, 0.0, 0.30, 0.0, 0.80,
            format!("{}/{} speak calls returned [silent].", silent_count, speech_ring.len()),
        ));

        // Most common silent reason
        let no_intent = speech_ring.iter().filter(|t| t.silent_reason == "no_intent").count();
        let no_candidates = speech_ring.iter().filter(|t| t.silent_reason == "no_candidates").count();
        let dominant_reason = if no_intent >= no_candidates { "no_intent" } else { "no_candidates" };
        if silent_count > 0 {
            checks.push(HealthCheck {
                name: "speech_silent_reason",
                category: "speech",
                status: if silent_rate > 0.50 { "warn" } else { "ok" },
                value: no_intent as f64,
                target_lo: 0.0,
                target_hi: 0.0,
                description: format!(
                    "Dominant silence cause: {} (no_intent={}, no_candidates={}). no_intent = physics dead, no_candidates = connectivity broken.",
                    dominant_reason, no_intent, no_candidates),
            });
        }

        let ok_speaks: Vec<&SpeechTelemetry> = speech_ring.iter().filter(|t| !t.was_silent).collect();
        if !ok_speaks.is_empty() {
            let ok_n = ok_speaks.len() as f32;

            let mean_rep = ok_speaks.iter().map(|t| t.repetition_ratio).sum::<f32>() / ok_n;
            checks.push(check(
                "speech_repetition", "speech",
                mean_rep as f64, 0.0, 0.20, 0.0, 0.60,
                format!("Mean repetition ratio = {:.2}. >0.60 = pathological looping.", mean_rep),
            ));

            let mean_len = ok_speaks.iter().map(|t| t.words_produced as f32).sum::<f32>() / ok_n;
            checks.push(check(
                "speech_length", "speech",
                mean_len as f64, 3.0, 30.0, 1.0, 50.0,
                format!("Mean speech length = {:.1} words.", mean_len),
            ));

            let mean_intent = ok_speaks.iter().map(|t| t.intent_mean_soma).sum::<f32>() / ok_n;
            checks.push(check(
                "speech_intent_strength", "speech",
                mean_intent as f64, 0.1, 10.0, 0.01, 50.0,
                format!("Mean intent soma = {:.3}. <0.01 = barely any activation.", mean_intent),
            ));

            // Min candidates across all steps of all ok speaks
            let min_candidates: usize = ok_speaks.iter()
                .filter_map(|t| t.candidates_per_step.iter().min().copied())
                .min().unwrap_or(0);
            let mean_min_candidates: f64 = ok_speaks.iter()
                .filter_map(|t| t.candidates_per_step.iter().min().copied())
                .map(|v| v as f64)
                .sum::<f64>() / ok_n as f64;
            checks.push(check(
                "speech_candidates", "speech",
                mean_min_candidates, 10.0, 500.0, 3.0, 2000.0,
                format!("Mean min-candidates-per-step = {:.0}. Worst single step: {}.", mean_min_candidates, min_candidates),
            ));

            // Landscape reach (first step)
            let mean_reach: f64 = ok_speaks.iter()
                .filter_map(|t| t.landscape_size_per_step.first().copied())
                .map(|v| v as f64)
                .sum::<f64>() / ok_n as f64;
            checks.push(check(
                "speech_spread_reach", "speech",
                mean_reach, 50.0, 5000.0, 10.0, 50000.0,
                format!("Mean 1st-hop landscape size = {:.0}. <10 = spreading activation can't find anything.", mean_reach),
            ));

            let mean_duration = ok_speaks.iter().map(|t| t.duration_us as f64).sum::<f64>() / ok_n as f64;
            checks.push(check(
                "speech_latency_us", "speech",
                mean_duration, 0.0, 50000.0, 0.0, 200000.0,
                format!("Mean speak latency = {:.0}us. >200ms may cause UI timeouts.", mean_duration),
            ));
        }
    } else {
        checks.push(HealthCheck {
            name: "speech_no_data",
            category: "speech",
            status: "warn",
            value: 0.0,
            target_lo: 0.0,
            target_hi: 0.0,
            description: "No speech telemetry yet. Call /speak at least once.".into(),
        });
    }

    // ── Compute overall status ──────────────────────────────────────
    let overall = if checks.iter().any(|c| c.status == "critical") { "critical" }
        else if checks.iter().any(|c| c.status == "warn") { "warn" }
        else { "ok" };

    HealthReport {
        tick: diag.tick,
        overall: overall.to_string(),
        checks,
    }
}
