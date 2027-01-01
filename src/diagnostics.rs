// ── Diagnostics ──────────────────────────────────────────────────────

use std::collections::HashSet;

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
    let active_indices: Vec<usize> = active.iter().copied()
        .filter(|&idx| idx < node_count)
        .collect();
    let active_set_hash = fingerprint_indices(&active_indices);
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

        let soma = if n.soma.is_finite() { n.soma } else { 0.0 };
        sum_m += soma as f64;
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
            if w.is_finite() {
                sum_w += w as f64;
            }
            if w > 0.001 { pos_e += 1; }
            else if w < -0.001 { neg_e += 1; }
        }

        i += step;
    }

    let sn = sampled as f64;
    let scale = node_count as f64 / sn;

    let mut top: Vec<(String, f32)> = active_indices.iter()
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
    let mut soma_vals: Vec<f32> = active_indices.iter()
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
        active_set_hash,
        active_set_recurrence: 0,
        embedding_drift_mean: 0.0,
        replay_candidates: 0,
        replay_replayed: 0,
        replay_overlap: 0.0,
        replay_novelty: 0.0,
        replay_diversity: 0.0,
        replay_plasticity_delta: 0.0,
        window: WindowStats::default(), // set by caller from accumulated stats
        threshold_floor: cfg().threshold_floor(),
        ltp_rate: cfg().ltp_rate(),
        ltd_rate: cfg().ltd_rate(),
        noise_amp: cfg().noise_amp(),
        input_strength: cfg().input_strength(),
        // T1.5 measurement layer: zero here; copied from EquilibriumState by
        // apply_sample_telemetry (main.rs) at every sample event. MEASURED only.
        smoothed_branching_ratio: 0.0,
        smoothed_edge_growth: 0.0,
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
    let mut active_words: Vec<(usize, u32, f32)> = Vec::new();

    for &i in active {
        if i >= node_count { continue; }
        let n = &*node_ptr.add(i);
        if !is_word_node(n) { continue; }
        if n.last_spike == 0 { continue; }
        let recency = tick_n.saturating_sub(n.last_spike);
        active_words.push((i, recency, n.soma));
    }

    active_words.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.1.cmp(&b.1)));

    active_words.iter().take(12).map(|&(idx, recency, soma)| {
        let n = &*node_ptr.add(idx);
        let text = node_text(n);
        ContextEntry {
            text: text.trim_start_matches("w:").trim().to_string(),
            recency,
            soma,
        }
    }).collect()
}

