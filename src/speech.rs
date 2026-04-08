// ── Speech generation ────────────────────────────────────────────────

use std::collections::HashSet;

use crate::arena::*;
use crate::config::*;
use crate::constants::*;
use crate::types::*;
use crate::util::*;

// ╔══════════════════════════════════════════════════════════════════════╗
// ║                     ⚠️  TEMPORARY STUB ⚠️                            ║
// ║                                                                      ║
// ║  This is NOT how a brain produces speech. It's a diagnostic readout ║
// ║  placeholder while restoring self-sustaining physics.               ║
// ║                                                                      ║
// ║  Real Broca's area: recurrent motor planning dynamics, sequential   ║
// ║  attractor states, learned lexical connections via STDP, inner      ║
// ║  speech loop with re-entrant sensory feedback.                      ║
// ║                                                                      ║
// ║  Current stub: "read highest-soma words" — no dynamics, no motor    ║
// ║  planning, no sequential structure. Will produce incoherent output  ║
// ║  until proper speech center is built once physics is healthy.       ║
// ╚══════════════════════════════════════════════════════════════════════╝

/// Bind a sequence of word-node indices into a hippocampal episode node.
/// Shared by text ingest and corollary discharge (efference copy).
/// Returns (episode_index, episode_text) if binding succeeded.
pub(crate) unsafe fn bind_episode(
    arena: &mut Arena,
    active: &mut HashSet<usize>,
    word_indices: &[usize],
    ep_label: &str,
    tick_n: u32,
    prev_episode: Option<usize>,
    soma_fraction: f32,
) -> Option<usize> {
    if word_indices.is_empty() { return None; }

    let node_ptr = arena.node_ptr();
    let nw = word_indices.len() as f32;
    let mut centroid = [0.0f32; DIM];
    for (pos_in_seq, &wi) in word_indices.iter().enumerate() {
        let n = &*node_ptr.add(wi);
        let pos_f = pos_in_seq as f32;
        for d in 0..DIM {
            // Sinusoidal positional encoding (Vaswani et al. style)
            // Scaled down by 0.1 so position is a gentle bias, not dominant
            let freq = 1.0 / (10000.0_f32).powf(d as f32 / DIM as f32);
            let pe = if d % 2 == 0 {
                (pos_f * freq).sin()
            } else {
                (pos_f * freq).cos()
            };
            centroid[d] += n.pos[d] + 0.1 * pe / nw;
        }
    }
    for d in 0..DIM { centroid[d] /= nw; }
    let norm: f32 = centroid.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-9 { for x in centroid.iter_mut() { *x /= norm; } }

    let ep_key = hash64(ep_label.as_bytes()) ^ (tick_n as u64);
    let ep_idx = arena.alloc(centroid, ep_label, ep_key, MOD_EPISODE);

    let node_ptr = arena.node_ptr();
    let node_count = arena.count;

    // Episode ↔ word nodes (not trigrams — words are the
    // right binding granularity for episodic memory)
    for &wi in word_indices {
        add_edge(node_ptr, node_count, &mut arena.edges, ep_idx, wi, 0.2, 0);
        add_edge(node_ptr, node_count, &mut arena.edges, wi, ep_idx, 0.08, 0);
    }

    // Temporal chain: episode → previous episode
    if let Some(prev_ep) = prev_episode {
        add_edge(node_ptr, node_count, &mut arena.edges, prev_ep, ep_idx, 0.15, 0);
        add_edge(node_ptr, node_count, &mut arena.edges, ep_idx, prev_ep, 0.2, 1);
    }

    (*node_ptr.add(ep_idx)).soma = cfg().input_strength() * soma_fraction;
    active.insert(ep_idx);
    Some(ep_idx)
}

/// Speech readout result: text output + node indices of chosen words.
pub(crate) struct SpeakReadout {
    pub(crate) text: String,
    pub(crate) word_indices: Vec<usize>,
}

/// TEMPORARY STUB: Read highest-soma word nodes from active set.
/// NO spreading activation, NO sequential dynamics, NO motor planning.
/// Returns words sorted by last_spike time (most recent first).
/// This will be replaced with proper Broca's area once physics is healthy.
pub(crate) unsafe fn speak_readout(
    node_ptr: *mut Node,
    node_count: usize,
    _edge_ptr: *mut Edge,
    active: &HashSet<usize>,
    _tick_n: u32,
    _spike_journal: &[(usize, u32)],
) -> SpeakReadout {
    let mut candidates: Vec<(usize, f32, u32)> = Vec::new();

    // Scan active set for word nodes
    for &idx in active {
        if idx >= node_count { continue; }
        let n = &*node_ptr.add(idx);
        if !is_word_node(n) { continue; }
        if n.soma <= 0.0 { continue; }
        candidates.push((idx, n.soma, n.last_spike));
    }

    if candidates.is_empty() {
        return SpeakReadout {
            text: String::from("[silent]"),
            word_indices: Vec::new(),
        };
    }

    // Sort by last_spike (most recent first), then by soma
    candidates.sort_unstable_by(|a, b| {
        b.2.cmp(&a.2).then_with(|| b.1.total_cmp(&a.1))
    });

    // Take top words up to max_gen_steps
    let max_words = cfg().max_gen_steps() as usize;
    candidates.truncate(max_words);

    let mut output: Vec<String> = Vec::new();
    let mut word_indices: Vec<usize> = Vec::new();

    for (idx, _, _) in candidates {
        let n = &*node_ptr.add(idx);
        let t = node_text(n);
        let w = if t.starts_with("w:") { &t[2..] } else { &t };
        if !w.is_empty() {
            output.push(w.to_string());
            word_indices.push(idx);
        }
    }

    SpeakReadout {
        text: output.join(" "),
        word_indices,
    }
}

/// Speak: generate text + optionally collect cross-modal activations.
/// When ENABLE_AUDIO/ENABLE_VIDEO are off, audio/video fields are empty.
pub(crate) unsafe fn speak_full(
    node_ptr: *mut Node, node_count: usize,
    edge_ptr: *mut Edge,
    active: &HashSet<usize>, tick_n: u32,
    spike_journal: &[(usize, u32)],
) -> SpeakOutput {
    let readout = speak_readout(node_ptr, node_count, edge_ptr, active, tick_n, spike_journal);
    let text = readout.text;
    let word_indices = readout.word_indices;

    let mut audio_nodes: Vec<(String, f32)> = Vec::new();
    let mut video_nodes: Vec<(String, f32)> = Vec::new();
    let mut recalls: Vec<RecallMoment> = Vec::new();

    if cfg().enable_audio() || cfg().enable_video() {
        for &i in active {
            if i >= node_count { continue; }
            let n = &*node_ptr.add(i);
            if n.last_spike == 0 { continue; }
            if tick_n.saturating_sub(n.last_spike) > 200 { continue; }
            let soma = n.soma.max(0.0);
            if soma < cfg().active_epsilon() { continue; }
            let label = node_text(n);
            match n.modality {
                MOD_AUDIO if cfg().enable_audio() => audio_nodes.push((label, soma)),
                MOD_VIDEO if cfg().enable_video() => video_nodes.push((label, soma)),
                _ => {}
            }
        }

        audio_nodes.sort_by(|a, b| b.1.total_cmp(&a.1));
        video_nodes.sort_by(|a, b| b.1.total_cmp(&a.1));
        audio_nodes.truncate(20);
        video_nodes.truncate(20);

        for (label, soma) in audio_nodes.iter().chain(video_nodes.iter()) {
            if let Some((ts, source)) = parse_media_label(label) {
                let modality = if label.starts_with("~aud") { "audio" } else { "video" };
                recalls.push(RecallMoment {
                    source: source.to_string(),
                    timestamp_s: ts,
                    modality: modality.to_string(),
                    activation: *soma,
                });
            }
        }
        recalls.sort_by(|a, b| b.activation.total_cmp(&a.activation));
        recalls.truncate(10);
    }

    let audio_energy = if audio_nodes.is_empty() { 0.0 }
        else { audio_nodes.iter().map(|a| a.1).sum::<f32>() / audio_nodes.len() as f32 };
    let video_energy = if video_nodes.is_empty() { 0.0 }
        else { video_nodes.iter().map(|v| v.1).sum::<f32>() / video_nodes.len() as f32 };

    SpeakOutput {
        text,
        audio_nodes,
        video_nodes,
        audio_energy: audio_energy.clamp(0.0, 1.0),
        video_energy: video_energy.clamp(0.0, 1.0),
        recalls,
        word_indices,
    }
}

