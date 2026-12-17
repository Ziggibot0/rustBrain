/// brain_diag — Real-time diagnostics for CadenGraph v6 spiking brain
///
/// Reads brain.bin (read-only mmap) and displays live metrics:
///   - Criticality dashboard (edge of chaos)
///   - Hub/black hole detection (in-degree skew)
///   - Cluster & attractor analysis (reciprocity, clustering coefficient)
///   - Weight distribution health (entropy, saturation, bimodality)
///   - Topology health (orphans, dead nodes, sparsity)
///   - Membrane, threshold, embedding stats
///   - Top active nodes + history plots

use eframe::egui;
use egui_plot::{Line, Plot, PlotPoints, Bar, BarChart};
use memmap2::Mmap;
use std::{
    fs::OpenOptions,
    mem::size_of,
    sync::mpsc,
    time::Duration,
};

// ── Must match main.rs exactly ──────────────────────────────────────────
const DIM: usize = 256;
const TEXT_LEN: usize = 128;
const NODE_CAP: usize = 5_000_000;
const HEADER_SIZE: usize = 64;
const BRAIN_MAGIC: u64 = 0xCADE_0007_0000_0000;
const EDGE_MAGIC: u64 = 0xCADE_ED6E_0007_0000; // ED6E ≈ EDGE
const EDGE_HEADER_SIZE: usize = 32;
const WEIGHT_CAP: f32 = 1.0;
const THRESHOLD_FLOOR: f32 = 0.5;
const HOMEO_SCALE: f32 = 0.001;

#[repr(C)]
#[derive(Clone, Copy)]
struct Edge {
    target: u32,
    weight: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Node {
    soma: f32,
    dendrite: f32,
    threshold: f32,   // vestigial
    refractory: u8,
    sign: i8,
    _pad1: [u8; 2],
    fire_count: u32,
    last_spike: u32,
    region: u32,
    pos: [f32; DIM],
    edge_offset: u32,  // index into EdgeArena (edges.bin)
    edge_count: u16,   // live edges
    edge_cap: u16,     // allocated arena slots
    text: [u8; TEXT_LEN],
    text_len: u8,
    _pad2: [u8; 3],
}

#[repr(C)]
struct BrainHeader {
    magic: u64,
    node_count: u64,
    tick: u64,
    dopamine: f32,
    acetylcholine: f32,
    norepinephrine: f32,
    serotonin: f32,
    _reserved: [u64; 3],
}

#[repr(C)]
struct EdgeHeader {
    magic: u64,
    used: u64,
    _reserved: [u64; 2],
}

// ── Utility ─────────────────────────────────────────────────────────────

fn cosine(a: &[f32; DIM], b: &[f32; DIM]) -> f32 {
    let mut d = 0.0f32;
    for i in 0..DIM { d += a[i] * b[i]; }
    d
}

fn node_text(n: &Node) -> String {
    String::from_utf8_lossy(&n.text[..(n.text_len as usize).min(TEXT_LEN)]).into_owned()
}

/// Simple deterministic hash for sampling
fn sample_hash(seed: usize, i: usize) -> usize {
    let mut h = i.wrapping_mul(0x9E3779B97F4A7C15).wrapping_add(seed);
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58476D1CE4E5B9);
    h ^= h >> 27;
    h
}

// ── Snapshot ─────────────────────────────────────────────────────────────

const WEIGHT_BINS: usize = 20; // -1.0 to +1.0 in 0.1 steps

// Carries a broad snapshot schema so the diagnostics view can evolve without
// forcing every derived metric to be consumed in the same render path.
#[allow(dead_code)]
#[derive(Clone)]
struct Snapshot {
    valid: bool,
    node_count: usize,
    tick: u64,

    // Membrane stats
    mean_membrane: f32,
    std_membrane: f32,
    min_membrane: f32,
    max_membrane: f32,

    // Threshold stats
    mean_threshold: f32,
    max_threshold: f32,

    // Firing
    recently_fired: usize,
    refractory_count: usize,
    firing_rate: f32,

    // Edges (basic)
    total_edges: usize,
    mean_edge_count: f32,
    mean_weight: f32,
    std_weight: f32,
    positive_edges: usize,
    negative_edges: usize,
    zero_edges: usize,
    max_weight: f32,
    min_weight: f32,
    nodes_at_max_edges: usize,

    // Embedding
    mean_embed_norm: f32,
    std_embed_norm: f32,
    min_embed_norm: f32,
    max_embed_norm: f32,

    // Top active nodes
    top_active: Vec<(String, f32, u32, u8)>,

    // ── NEW: Hub / black hole detection ─────────────────────────────
    max_in_degree: usize,
    mean_in_degree: f32,
    in_degree_cv: f32,              // coefficient of variation (std/mean)
    in_degree_top_ratio: f32,       // max_in_degree / mean_in_degree
    top_hubs: Vec<(String, usize, u8)>, // (text, in_degree, out_edge_count)

    // ── NEW: Topology health ────────────────────────────────────────
    orphan_count: usize,            // 0 outgoing edges
    dead_count: usize,              // never fired (last_spike == 0), has text
    isolated_count: usize,          // 0 edges AND never fired AND no text

    // ── NEW: Edge of chaos ──────────────────────────────────────────
    branching_ratio: f32,           // estimated downstream activations per spike
    weight_entropy: f32,            // Shannon entropy of weight distribution
    criticality_score: f32,         // 0..1, 1.0 = edge of chaos

    // ── NEW: Weight distribution detail ─────────────────────────────
    weight_histogram: [usize; WEIGHT_BINS],
    saturated_pos: usize,           // weight > 0.95 * WEIGHT_CAP
    saturated_neg: usize,           // weight < -0.95 * WEIGHT_CAP

    // ── NEW: Clustering & attractor detection ───────────────────────
    mean_cluster_coeff: f32,        // sample-based local clustering coefficient
    reciprocity: f32,               // fraction of edges with reverse present
    reciprocal_edges: usize,

    // ── NEW: Embedding similarity ───────────────────────────────────
    embed_mean_cosine: f32,         // mean pairwise similarity (sampled)
    embed_cosine_std: f32,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            valid: false, node_count: 0, tick: 0,
            mean_membrane: 0.0, std_membrane: 0.0, min_membrane: 0.0, max_membrane: 0.0,
            mean_threshold: 0.0, max_threshold: 0.0,
            recently_fired: 0, refractory_count: 0, firing_rate: 0.0,
            total_edges: 0, mean_edge_count: 0.0, mean_weight: 0.0, std_weight: 0.0,
            positive_edges: 0, negative_edges: 0, zero_edges: 0,
            max_weight: 0.0, min_weight: 0.0, nodes_at_max_edges: 0,
            mean_embed_norm: 0.0, std_embed_norm: 0.0, min_embed_norm: 0.0, max_embed_norm: 0.0,
            top_active: vec![],
            max_in_degree: 0, mean_in_degree: 0.0, in_degree_cv: 0.0,
            in_degree_top_ratio: 0.0, top_hubs: vec![],
            orphan_count: 0, dead_count: 0, isolated_count: 0,
            branching_ratio: 0.0, weight_entropy: 0.0, criticality_score: 0.0,
            weight_histogram: [0; WEIGHT_BINS], saturated_pos: 0, saturated_neg: 0,
            mean_cluster_coeff: 0.0, reciprocity: 0.0, reciprocal_edges: 0,
            embed_mean_cosine: 0.0, embed_cosine_std: 0.0,
        }
    }
}

fn take_snapshot(path: &str) -> Snapshot {
    let f = match OpenOptions::new().read(true).open(path) {
        Ok(f) => f,
        Err(_) => return Snapshot::default(),
    };
    let meta = f.metadata().unwrap();
    if meta.len() < HEADER_SIZE as u64 {
        return Snapshot::default();
    }

    let mmap = unsafe { Mmap::map(&f).unwrap() };
    let hdr = unsafe { &*(mmap.as_ptr() as *const BrainHeader) };

    if hdr.magic != BRAIN_MAGIC {
        return Snapshot::default();
    }

    let count = (hdr.node_count as usize).min(NODE_CAP);
    let tick = hdr.tick;

    if count == 0 {
        return Snapshot { valid: true, tick, ..Snapshot::default() };
    }

    let expected = HEADER_SIZE + count * size_of::<Node>();
    if mmap.len() < expected {
        return Snapshot::default();
    }

    let nodes_ptr = unsafe { mmap.as_ptr().add(HEADER_SIZE) as *const Node };

    // Open edge arena (edges.bin) — same directory as brain.bin
    let edge_path = std::path::Path::new(path)
        .parent().unwrap_or(std::path::Path::new("."))
        .join("edges.bin");
    let edge_mmap_opt: Option<Mmap> = OpenOptions::new().read(true).open(&edge_path).ok()
        .and_then(|ef| {
            let em = unsafe { Mmap::map(&ef).ok()? };
            let eh = unsafe { &*(em.as_ptr() as *const EdgeHeader) };
            if eh.magic == EDGE_MAGIC { Some(em) } else { None }
        });
    let edge_ptr: *const Edge = edge_mmap_opt.as_ref().map(|em|
        unsafe { em.as_ptr().add(EDGE_HEADER_SIZE) as *const Edge }
    ).unwrap_or(std::ptr::null());
    let tick32 = tick as u32;

    // ── Phase 1: Main O(N) scan ─────────────────────────────────────────
    let mut sum_m = 0.0f64;
    let mut sum_m2 = 0.0f64;
    let mut min_m = f32::MAX;
    let mut max_m = f32::MIN;
    let mut sum_th = 0.0f64;
    let mut max_th: f32 = 0.0;
    let mut recently_fired: usize = 0;
    let mut refractory_count: usize = 0;
    let mut total_edges: usize = 0;
    let mut sum_w = 0.0f64;
    let mut sum_w2 = 0.0f64;
    let mut pos_e: usize = 0;
    let mut neg_e: usize = 0;
    let mut zero_e: usize = 0;
    let mut max_w: f32 = f32::MIN;
    let mut min_w: f32 = f32::MAX;
    let mut sum_norm = 0.0f64;
    let mut sum_norm2 = 0.0f64;
    let mut min_norm = f32::MAX;
    let mut max_norm: f32 = 0.0;
    let mut orphan_count: usize = 0;
    let mut dead_count: usize = 0;
    let mut isolated_count: usize = 0;
    let mut weight_histogram = [0usize; WEIGHT_BINS];
    let mut saturated_pos: usize = 0;
    let mut saturated_neg: usize = 0;
    let mut active_candidates: Vec<(usize, u32)> = Vec::new();

    // In-degree counter: how many edges point TO each node
    let mut in_degree: Vec<u32> = vec![0u32; count];

    // Branching ratio accumulators: for recently-fired nodes, sum their
    // positive outgoing weight (proxy for "how many nodes will this spike activate")
    let mut branch_sum = 0.0f64;
    let mut branch_count: usize = 0;

    for i in 0..count {
        let n = unsafe { &*nodes_ptr.add(i) };

        // Membrane
        let m = n.soma;
        sum_m += m as f64;
        sum_m2 += (m as f64) * (m as f64);
        if m < min_m { min_m = m; }
        if m > max_m { max_m = m; }

        // Threshold — compute live (stored field is vestigial zero)
        let x_th = n.fire_count as f32 * HOMEO_SCALE;
        let live_th = (THRESHOLD_FLOOR + x_th / (1.0 + x_th))
            * if n.sign < 0 { 0.8 } else { 1.0 };
        sum_th += live_th as f64;
        if live_th > max_th { max_th = live_th; }

        // Firing
        let is_recent = n.last_spike > 0 && tick32.saturating_sub(n.last_spike) < 100;
        if is_recent {
            recently_fired += 1;
            if n.text_len > 0 {
                active_candidates.push((i, n.last_spike));
            }
        }
        if n.refractory > 0 { refractory_count += 1; }

        // Topology
        let ec = n.edge_count as usize;
        if ec == 0 {
            orphan_count += 1;
            if n.last_spike == 0 && n.text_len == 0 {
                isolated_count += 1;
            }
        }
        if n.last_spike == 0 && n.text_len > 0 {
            dead_count += 1;
        }

        // Edges
        total_edges += ec;

        let mut node_pos_weight_sum = 0.0f64;
        for ei in 0..ec {
            if edge_ptr.is_null() { break; }
            let e = unsafe { *edge_ptr.add(n.edge_offset as usize + ei) };
            let w = e.weight;
            let ti = (e.target & 0x7FFF_FFFF) as usize;

            // In-degree
            if ti < count {
                in_degree[ti] += 1;
            }

            // Weight stats
            sum_w += w as f64;
            sum_w2 += (w as f64) * (w as f64);
            if w > 0.001 { pos_e += 1; }
            else if w < -0.001 { neg_e += 1; }
            else { zero_e += 1; }
            if w > max_w { max_w = w; }
            if w < min_w { min_w = w; }

            // Weight histogram: map [-1, +1] → [0, WEIGHT_BINS)
            let bin = (((w + WEIGHT_CAP) / (2.0 * WEIGHT_CAP)) * WEIGHT_BINS as f32)
                .floor() as usize;
            let bin = bin.min(WEIGHT_BINS - 1);
            weight_histogram[bin] += 1;

            // Saturation
            if w > 0.95 * WEIGHT_CAP { saturated_pos += 1; }
            if w < -0.95 * WEIGHT_CAP { saturated_neg += 1; }

            // Branching: sum positive outgoing weights for recently-fired nodes
            if is_recent && w > 0.0 {
                node_pos_weight_sum += w as f64;
            }
        }

        if is_recent && ec > 0 {
            branch_sum += node_pos_weight_sum;
            branch_count += 1;
        }

        // Embedding norm
        let norm: f32 = n.pos.iter().map(|x| x * x).sum::<f32>().sqrt();
        sum_norm += norm as f64;
        sum_norm2 += (norm as f64) * (norm as f64);
        if norm < min_norm { min_norm = norm; }
        if norm > max_norm { max_norm = norm; }
    }

    // ── Phase 2: Compute derived stats ──────────────────────────────────

    let cn = count as f64;
    let mean_m = (sum_m / cn) as f32;
    let std_m = ((sum_m2 / cn - (sum_m / cn).powi(2)).max(0.0).sqrt()) as f32;
    let mean_th = (sum_th / cn) as f32;

    let (mean_w, std_w) = if total_edges > 0 {
        let en = total_edges as f64;
        ((sum_w / en) as f32, ((sum_w2 / en - (sum_w / en).powi(2)).max(0.0).sqrt()) as f32)
    } else { (0.0, 0.0) };

    let mean_en = (sum_norm / cn) as f32;
    let std_en = ((sum_norm2 / cn - (sum_norm / cn).powi(2)).max(0.0).sqrt()) as f32;
    let firing_rate = recently_fired as f32 / count as f32;

    // ── In-degree stats ─────────────────────────────────────────────────
    let mut max_in: u32 = 0;
    let mut sum_in = 0u64;
    let mut sum_in2 = 0.0f64;
    for &d in &in_degree {
        sum_in += d as u64;
        sum_in2 += (d as f64) * (d as f64);
        if d > max_in { max_in = d; }
    }
    let mean_in = sum_in as f64 / cn;
    let std_in = ((sum_in2 / cn - mean_in.powi(2)).max(0.0)).sqrt();
    let in_cv = if mean_in > 0.0 { (std_in / mean_in) as f32 } else { 0.0 };
    let in_top_ratio = if mean_in > 0.0 { max_in as f32 / mean_in as f32 } else { 0.0 };

    // Top hubs: find top 10 by in-degree
    let mut hub_indices: Vec<(usize, u32)> = Vec::with_capacity(11);
    for (i, &d) in in_degree.iter().enumerate() {
        if hub_indices.len() < 10 || d > hub_indices.last().unwrap().1 {
            hub_indices.push((i, d));
            hub_indices.sort_by(|a, b| b.1.cmp(&a.1));
            hub_indices.truncate(10);
        }
    }
    let top_hubs: Vec<(String, usize, u8)> = hub_indices.iter().map(|&(i, d)| {
        let n = unsafe { &*nodes_ptr.add(i) };
        (node_text(n), d as usize, n.edge_count as u8)
    }).collect();

    // ── Weight entropy ──────────────────────────────────────────────────
    let weight_entropy = if total_edges > 0 {
        let te = total_edges as f64;
        let mut ent = 0.0f64;
        for &b in &weight_histogram {
            if b > 0 {
                let p = b as f64 / te;
                ent -= p * p.ln();
            }
        }
        // Normalize to [0, 1] where 1 = max entropy (uniform across bins)
        let max_ent = (WEIGHT_BINS as f64).ln();
        if max_ent > 0.0 { (ent / max_ent) as f32 } else { 0.0 }
    } else { 0.0 };

    // ── Branching ratio ─────────────────────────────────────────────────
    // Estimated: mean positive outgoing weight sum / threshold
    // For each recently-fired node, how much total positive weight does it push out?
    // Divide by mean threshold to get expected downstream activations.
    let branching_ratio = if branch_count > 0 && mean_th > 0.0 {
        ((branch_sum / branch_count as f64) / mean_th as f64) as f32
    } else { 0.0 };

    // ── Phase 3: Sample-based metrics ───────────────────────────────────
    // These are O(sample_size), not O(N)

    // Reciprocity: sample ~5000 edges, check if reverse exists
    let recip_sample = 5000usize.min(total_edges);
    let mut recip_found: usize = 0;
    let mut recip_checked: usize = 0;
    if count > 0 && total_edges > 0 && !edge_ptr.is_null() {
        for s in 0..recip_sample {
            let ni = sample_hash(0xABCD, s) % count;
            let n = unsafe { &*nodes_ptr.add(ni) };
            let ec = n.edge_count as usize;
            if ec == 0 { continue; }
            let ei = sample_hash(0x1234, s) % ec;
            let e = unsafe { *edge_ptr.add(n.edge_offset as usize + ei) };
            let target = (e.target & 0x7FFF_FFFF) as usize;
            if target >= count { continue; }
            recip_checked += 1;

            let tn = unsafe { &*nodes_ptr.add(target) };
            let tec = tn.edge_count as usize;
            for tei in 0..tec {
                let te = unsafe { *edge_ptr.add(tn.edge_offset as usize + tei) };
                if (te.target & 0x7FFF_FFFF) as usize == ni {
                    recip_found += 1;
                    break;
                }
            }
        }
    }
    let reciprocity = if recip_checked > 0 {
        recip_found as f32 / recip_checked as f32
    } else { 0.0 };

    // Clustering coefficient: sample ~200 nodes, for each compute local CC
    let cluster_sample = 200usize.min(count);
    let mut cc_sum = 0.0f64;
    let mut cc_count: usize = 0;
    if !edge_ptr.is_null() {
    for s in 0..cluster_sample {
        let ni = sample_hash(0x5678, s) % count;
        let n = unsafe { &*nodes_ptr.add(ni) };
        let ec = n.edge_count as usize;
        if ec < 2 { continue; }

        let mut neighbors: Vec<usize> = Vec::with_capacity(ec);
        for ei in 0..ec {
            let e = unsafe { *edge_ptr.add(n.edge_offset as usize + ei) };
            let t = (e.target & 0x7FFF_FFFF) as usize;
            if t < count { neighbors.push(t); }
        }
        if neighbors.len() < 2 { continue; }

        let mut links: usize = 0;
        let total_pairs = neighbors.len() * (neighbors.len() - 1) / 2;
        for a in 0..neighbors.len() {
            let na = unsafe { &*nodes_ptr.add(neighbors[a]) };
            let nec = na.edge_count as usize;
            for b in (a + 1)..neighbors.len() {
                let target_b = (neighbors[b] as u32) & 0x7FFF_FFFF;
                for ei in 0..nec {
                    let te = unsafe { *edge_ptr.add(na.edge_offset as usize + ei) };
                    if (te.target & 0x7FFF_FFFF) == target_b {
                        links += 1;
                        break;
                    }
                }
            }
        }

        if total_pairs > 0 {
            cc_sum += links as f64 / total_pairs as f64;
            cc_count += 1;
        }
    }
    } // end edge_ptr check
    let mean_cc = if cc_count > 0 { (cc_sum / cc_count as f64) as f32 } else { 0.0 };

    // Embedding pairwise similarity: sample ~500 random pairs
    let embed_sample = 500usize;
    let mut sim_sum = 0.0f64;
    let mut sim_sum2 = 0.0f64;
    let mut sim_count: usize = 0;
    if count > 1 {
        for s in 0..embed_sample {
            let a = sample_hash(0x9ABC, s * 2) % count;
            let b = sample_hash(0xDEF0, s * 2 + 1) % count;
            if a == b { continue; }
            let na = unsafe { &*nodes_ptr.add(a) };
            let nb = unsafe { &*nodes_ptr.add(b) };
            let sim = cosine(&na.pos, &nb.pos) as f64;
            sim_sum += sim;
            sim_sum2 += sim * sim;
            sim_count += 1;
        }
    }
    let embed_mean_cos = if sim_count > 0 { (sim_sum / sim_count as f64) as f32 } else { 0.0 };
    let embed_cos_std = if sim_count > 1 {
        let sc = sim_count as f64;
        ((sim_sum2 / sc - (sim_sum / sc).powi(2)).max(0.0).sqrt()) as f32
    } else { 0.0 };

    // ── Criticality score ───────────────────────────────────────────────
    // Composite: how close to "edge of chaos"?
    // Components (each 0..1, higher = more critical):
    //   1. Branching ratio near 1.0
    //   2. Firing rate in sweet spot (0.01 - 0.2)
    //   3. Weight entropy (diversity of learned weights)
    //   4. Hub distribution not too skewed
    //   5. Reciprocity in moderate range (0.1 - 0.5)
    let c_branch = 1.0 - (branching_ratio - 1.0).abs().min(1.0);
    let c_firing = if firing_rate < 0.001 { firing_rate * 100.0 }
        else if firing_rate < 0.01 { 0.5 + (firing_rate - 0.001) * 55.6 }
        else if firing_rate <= 0.2 { 1.0 }
        else if firing_rate <= 0.5 { 1.0 - (firing_rate - 0.2) * 3.33 }
        else { 0.0 };
    let c_entropy = weight_entropy;
    let c_hubs = if in_top_ratio < 3.0 { 1.0 }
        else if in_top_ratio < 20.0 { 1.0 - (in_top_ratio - 3.0) / 17.0 }
        else { 0.0 };
    let c_recip = if reciprocity < 0.05 { reciprocity * 20.0 }
        else if reciprocity <= 0.5 { 1.0 }
        else if reciprocity <= 0.8 { 1.0 - (reciprocity - 0.5) * 3.33 }
        else { 0.0 };

    let criticality_score = (c_branch * 0.30
        + c_firing * 0.25
        + c_entropy * 0.20
        + c_hubs * 0.15
        + c_recip * 0.10) as f32;

    // ── Top active ──────────────────────────────────────────────────────
    active_candidates.sort_by(|a, b| b.1.cmp(&a.1));
    active_candidates.truncate(20);
    let top_active: Vec<(String, f32, u32, u8)> = active_candidates.iter().map(|&(i, _)| {
        let n = unsafe { &*nodes_ptr.add(i) };
        (node_text(n), n.soma, n.last_spike, n.edge_count as u8)
    }).collect();

    Snapshot {
        valid: true, node_count: count, tick,
        mean_membrane: mean_m, std_membrane: std_m, min_membrane: min_m, max_membrane: max_m,
        mean_threshold: mean_th, max_threshold: max_th,
        recently_fired, refractory_count, firing_rate,
        total_edges, mean_edge_count: total_edges as f32 / count as f32,
        mean_weight: mean_w, std_weight: std_w,
        positive_edges: pos_e, negative_edges: neg_e, zero_edges: zero_e,
        max_weight: if total_edges > 0 { max_w } else { 0.0 },
        min_weight: if total_edges > 0 { min_w } else { 0.0 },
        nodes_at_max_edges: 0, // dynamic edges — no ceiling
        mean_embed_norm: mean_en, std_embed_norm: std_en,
        min_embed_norm: min_norm, max_embed_norm: max_norm,
        top_active,
        max_in_degree: max_in as usize, mean_in_degree: mean_in as f32,
        in_degree_cv: in_cv, in_degree_top_ratio: in_top_ratio, top_hubs,
        orphan_count, dead_count, isolated_count,
        branching_ratio, weight_entropy, criticality_score,
        weight_histogram, saturated_pos, saturated_neg,
        mean_cluster_coeff: mean_cc, reciprocity, reciprocal_edges: recip_found,
        embed_mean_cosine: embed_mean_cos, embed_cosine_std: embed_cos_std,
    }
}

// ── History ring buffer ─────────────────────────────────────────────────

const HISTORY_LEN: usize = 600;

struct History {
    node_count: Vec<f64>,
    firing_rate: Vec<f64>,
    mean_membrane: Vec<f64>,
    mean_weight: Vec<f64>,
    mean_threshold: Vec<f64>,
    total_edges: Vec<f64>,
    recently_fired: Vec<f64>,
    tick: Vec<f64>,
    // New
    branching_ratio: Vec<f64>,
    criticality: Vec<f64>,
    weight_entropy: Vec<f64>,
    reciprocity: Vec<f64>,
    clustering: Vec<f64>,
    in_degree_top_ratio: Vec<f64>,
    embed_mean_cosine: Vec<f64>,
}

impl History {
    fn new() -> Self {
        Self {
            node_count: Vec::with_capacity(HISTORY_LEN),
            firing_rate: Vec::with_capacity(HISTORY_LEN),
            mean_membrane: Vec::with_capacity(HISTORY_LEN),
            mean_weight: Vec::with_capacity(HISTORY_LEN),
            mean_threshold: Vec::with_capacity(HISTORY_LEN),
            total_edges: Vec::with_capacity(HISTORY_LEN),
            recently_fired: Vec::with_capacity(HISTORY_LEN),
            tick: Vec::with_capacity(HISTORY_LEN),
            branching_ratio: Vec::with_capacity(HISTORY_LEN),
            criticality: Vec::with_capacity(HISTORY_LEN),
            weight_entropy: Vec::with_capacity(HISTORY_LEN),
            reciprocity: Vec::with_capacity(HISTORY_LEN),
            clustering: Vec::with_capacity(HISTORY_LEN),
            in_degree_top_ratio: Vec::with_capacity(HISTORY_LEN),
            embed_mean_cosine: Vec::with_capacity(HISTORY_LEN),
        }
    }

    fn push(&mut self, s: &Snapshot) {
        macro_rules! ring_push {
            ($field:ident, $val:expr) => {
                if self.$field.len() >= HISTORY_LEN { self.$field.remove(0); }
                self.$field.push($val);
            }
        }
        ring_push!(node_count, s.node_count as f64);
        ring_push!(firing_rate, s.firing_rate as f64);
        ring_push!(mean_membrane, s.mean_membrane as f64);
        ring_push!(mean_weight, s.mean_weight as f64);
        ring_push!(mean_threshold, s.mean_threshold as f64);
        ring_push!(total_edges, s.total_edges as f64);
        ring_push!(recently_fired, s.recently_fired as f64);
        ring_push!(tick, s.tick as f64);
        ring_push!(branching_ratio, s.branching_ratio as f64);
        ring_push!(criticality, s.criticality_score as f64);
        ring_push!(weight_entropy, s.weight_entropy as f64);
        ring_push!(reciprocity, s.reciprocity as f64);
        ring_push!(clustering, s.mean_cluster_coeff as f64);
        ring_push!(in_degree_top_ratio, s.in_degree_top_ratio as f64);
        ring_push!(embed_mean_cosine, s.embed_mean_cosine as f64);
    }

    fn line(&self, data: &[f64]) -> Line<'_> {
        let pts: PlotPoints = data.iter().enumerate()
            .map(|(i, &v)| [i as f64, v]).collect();
        Line::new(pts)
    }

    fn ticks_per_sec(&self) -> f64 {
        if self.tick.len() < 2 { return 0.0; }
        let n = self.tick.len();
        self.tick[n - 1] - self.tick[n - 2] // 1 sample/sec
    }
}

// ── Warning system ──────────────────────────────────────────────────────

#[derive(Clone)]
struct Warning {
    severity: Severity,
    message: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Severity { Critical, High, Medium, Info }

fn compute_warnings(s: &Snapshot) -> Vec<Warning> {
    let mut w: Vec<Warning> = Vec::new();
    let ratio = if s.positive_edges + s.negative_edges > 0 {
        s.positive_edges as f32 / (s.positive_edges + s.negative_edges) as f32
    } else { 0.5 };

    // ── Seizure / runaway ───────────────────────────────────────────
    if s.firing_rate > 0.5 {
        w.push(Warning { severity: Severity::Critical,
            message: format!("SEIZURE: firing rate {:.1}% — runaway excitation", s.firing_rate * 100.0) });
    }
    if s.max_membrane > 10.0 {
        w.push(Warning { severity: Severity::Critical,
            message: format!("EXTREME MEMBRANE {:.1} — seizure risk", s.max_membrane) });
    }
    if s.branching_ratio > 2.0 {
        w.push(Warning { severity: Severity::Critical,
            message: format!("SUPERCRITICAL: branching ratio {:.2} — avalanche risk", s.branching_ratio) });
    }
    if ratio > 0.98 {
        w.push(Warning { severity: Severity::High,
            message: format!("EXCITATORY DOMINANCE: {:.1}% positive — no inhibition", ratio * 100.0) });
    }

    // ── Silence / death ─────────────────────────────────────────────
    if s.firing_rate < 0.0001 && s.node_count > 100 {
        w.push(Warning { severity: Severity::Critical,
            message: "BRAIN SILENT: near-zero firing rate".into() });
    }
    if s.branching_ratio > 0.0 && s.branching_ratio < 0.3 && s.node_count > 100 {
        w.push(Warning { severity: Severity::High,
            message: format!("SUBCRITICAL: branching ratio {:.2} — activity dying out", s.branching_ratio) });
    }
    if ratio < 0.2 {
        w.push(Warning { severity: Severity::High,
            message: format!("INHIBITORY DOMINANCE: only {:.1}% excitatory — network silencing", ratio * 100.0) });
    }
    if s.mean_threshold > 3.0 {
        w.push(Warning { severity: Severity::High,
            message: format!("THRESHOLD LOCKOUT: mean {:.2} — neurons nearly impossible to activate", s.mean_threshold) });
    }

    // ── Black holes / hub dominance ─────────────────────────────────
    if s.in_degree_top_ratio > 20.0 {
        w.push(Warning { severity: Severity::Critical,
            message: format!("BLACK HOLE: top hub has {}x mean in-degree — dominating the graph",
                s.in_degree_top_ratio as usize) });
    } else if s.in_degree_top_ratio > 10.0 {
        w.push(Warning { severity: Severity::High,
            message: format!("HUB DOMINANCE: top hub has {:.0}x mean in-degree", s.in_degree_top_ratio) });
    }
    if s.in_degree_cv > 3.0 {
        w.push(Warning { severity: Severity::Medium,
            message: format!("SKEWED IN-DEGREE: CV={:.2} — rich-get-richer dynamics", s.in_degree_cv) });
    }

    // ── Sparsity / connectivity ─────────────────────────────────────
    if s.mean_edge_count < 1.0 && s.node_count > 50 {
        w.push(Warning { severity: Severity::High,
            message: format!("TOO SPARSE: mean {:.1} edges/node — not enough connectivity", s.mean_edge_count) });
    }
    if s.orphan_count as f32 / s.node_count.max(1) as f32 > 0.3 {
        w.push(Warning { severity: Severity::Medium,
            message: format!("MANY ORPHANS: {} nodes ({:.0}%) with zero edges",
                s.orphan_count, s.orphan_count as f32 / s.node_count as f32 * 100.0) });
    }
    // (edge saturation warning removed — dynamic arena has no per-node ceiling)

    // ── Weight health ───────────────────────────────────────────────
    if s.weight_entropy < 0.2 && s.total_edges > 100 {
        w.push(Warning { severity: Severity::High,
            message: format!("WEIGHT COLLAPSE: entropy {:.2} — all weights same, no learning", s.weight_entropy) });
    }
    let sat_total = s.saturated_pos + s.saturated_neg;
    if s.total_edges > 0 && sat_total as f32 / s.total_edges as f32 > 0.3 {
        w.push(Warning { severity: Severity::High,
            message: format!("WEIGHT SATURATION: {:.0}% edges pinned at cap — plasticity lost",
                sat_total as f32 / s.total_edges as f32 * 100.0) });
    }

    // ── Clustering / attractors ─────────────────────────────────────
    if s.mean_cluster_coeff > 0.8 && s.node_count > 100 {
        w.push(Warning { severity: Severity::Medium,
            message: format!("OVER-CLUSTERED: CC={:.2} — too cliquish, poor integration", s.mean_cluster_coeff) });
    }
    if s.mean_cluster_coeff < 0.01 && s.node_count > 100 && s.total_edges > s.node_count {
        w.push(Warning { severity: Severity::Medium,
            message: format!("NO CLUSTERING: CC={:.3} — random topology, no local structure", s.mean_cluster_coeff) });
    }
    if s.reciprocity < 0.02 && s.total_edges > 100 {
        w.push(Warning { severity: Severity::Medium,
            message: format!("NO RECIPROCITY: {:.1}% — no recurrence, no attractor formation", s.reciprocity * 100.0) });
    }
    if s.reciprocity > 0.85 {
        w.push(Warning { severity: Severity::Medium,
            message: format!("ECHO CHAMBER: {:.0}% reciprocal — all edges bidirectional, no directionality",
                s.reciprocity * 100.0) });
    }

    // ── Embedding health ────────────────────────────────────────────
    if s.embed_mean_cosine > 0.7 && s.node_count > 50 {
        w.push(Warning { severity: Severity::High,
            message: format!("EMBEDDING COLLAPSE: mean cosine {:.2} — all vectors converging to same point",
                s.embed_mean_cosine) });
    }
    if s.mean_embed_norm < 0.1 {
        w.push(Warning { severity: Severity::Critical,
            message: "ZERO EMBEDDINGS: norms near zero — representations destroyed".into() });
    }
    if s.std_embed_norm > 0.5 {
        w.push(Warning { severity: Severity::Medium,
            message: format!("NORM DRIFT: std={:.2} — embeddings diverging from unit sphere", s.std_embed_norm) });
    }

    // ── Membrane ────────────────────────────────────────────────────
    if s.mean_membrane.abs() > 0.5 {
        w.push(Warning { severity: Severity::Medium,
            message: format!("MEMBRANE BIAS: mean={:.3} — resting state shifted", s.mean_membrane) });
    }

    // ── Dead neurons ────────────────────────────────────────────────
    if s.node_count > 100 && s.dead_count as f32 / s.node_count as f32 > 0.5 {
        w.push(Warning { severity: Severity::Medium,
            message: format!("MANY DEAD NEURONS: {} ({:.0}%) never fired",
                s.dead_count, s.dead_count as f32 / s.node_count as f32 * 100.0) });
    }

    // ── Criticality ─────────────────────────────────────────────────
    if s.criticality_score < 0.3 && s.node_count > 100 {
        w.push(Warning { severity: Severity::Info,
            message: format!("FAR FROM EDGE OF CHAOS: criticality {:.2} — brain not in optimal regime",
                s.criticality_score) });
    }

    // Sort by severity
    w.sort_by_key(|x| match x.severity {
        Severity::Critical => 0,
        Severity::High => 1,
        Severity::Medium => 2,
        Severity::Info => 3,
    });
    w
}

// ── Snapshot report (for copy button) ───────────────────────────────────

fn snapshot_report(s: &Snapshot, h: &History) -> String {
    let mut r = String::with_capacity(8192);
    r.push_str("=== CADENGRAPH v6 BRAIN SNAPSHOT ===\n\n");
    r.push_str(&format!("Nodes: {}  |  Tick: {}  |  Ticks/sec: {:.0}\n",
        s.node_count, s.tick, h.ticks_per_sec()));
    r.push_str(&format!("Criticality: {:.2}  |  Branching ratio: {:.3}\n\n",
        s.criticality_score, s.branching_ratio));

    r.push_str("--- Firing ---\n");
    r.push_str(&format!("Rate: {:.4}  |  Recently fired: {}  |  Refractory: {}\n\n",
        s.firing_rate, s.recently_fired, s.refractory_count));

    r.push_str("--- Connectivity ---\n");
    r.push_str(&format!("Edges: {}  |  Mean/node: {:.2}  |  Orphans: {}\n",
        s.total_edges, s.mean_edge_count, s.orphan_count));
    r.push_str(&format!("Reciprocity: {:.1}%  |  Clustering: {:.3}\n\n",
        s.reciprocity * 100.0, s.mean_cluster_coeff));

    r.push_str("--- Hubs ---\n");
    r.push_str(&format!("Max in-degree: {}  |  Mean: {:.1}  |  Top/mean ratio: {:.1}x  |  CV: {:.2}\n",
        s.max_in_degree, s.mean_in_degree, s.in_degree_top_ratio, s.in_degree_cv));
    for (text, ind, out) in &s.top_hubs {
        r.push_str(&format!("  [in={} out={}] {}\n", ind, out, text));
    }
    r.push('\n');

    r.push_str("--- Weights ---\n");
    r.push_str(&format!("Mean: {:.6}  |  Std: {:.6}  |  Entropy: {:.3}\n",
        s.mean_weight, s.std_weight, s.weight_entropy));
    r.push_str(&format!("Saturated: +{}  -{}  |  Pos: {}  Neg: {}  Zero: {}\n\n",
        s.saturated_pos, s.saturated_neg, s.positive_edges, s.negative_edges, s.zero_edges));

    r.push_str("--- Embeddings ---\n");
    r.push_str(&format!("Norm: {:.4} +/- {:.4}  |  Pairwise cosine: {:.3} +/- {:.3}\n\n",
        s.mean_embed_norm, s.std_embed_norm, s.embed_mean_cosine, s.embed_cosine_std));

    let warnings = compute_warnings(s);
    if !warnings.is_empty() {
        r.push_str("--- WARNINGS ---\n");
        for w in &warnings {
            let tag = match w.severity {
                Severity::Critical => "CRIT",
                Severity::High => "HIGH",
                Severity::Medium => "MED ",
                Severity::Info => "INFO",
            };
            r.push_str(&format!("[{}] {}\n", tag, w.message));
        }
        r.push('\n');
    }

    r.push_str("--- Top Active Nodes ---\n");
    for (text, membrane, spike, edges) in &s.top_active {
        r.push_str(&format!("  [m={:.4} spike={} edges={}] {}\n", membrane, spike, edges, text));
    }

    r
}

// ── App ─────────────────────────────────────────────────────────────────

struct DiagApp {
    rx: mpsc::Receiver<Snapshot>,
    snap: Snapshot,
    history: History,
    copied_flash: f32,
    dark_applied: bool,
}

impl DiagApp {
    fn new(rx: mpsc::Receiver<Snapshot>) -> Self {
        Self { rx, snap: Snapshot::default(), history: History::new(), copied_flash: 0.0, dark_applied: false }
    }
}

fn severity_color(sev: Severity) -> egui::Color32 {
    match sev {
        Severity::Critical => egui::Color32::from_rgb(255, 60, 60),
        Severity::High => egui::Color32::from_rgb(255, 160, 40),
        Severity::Medium => egui::Color32::YELLOW,
        Severity::Info => egui::Color32::from_rgb(120, 180, 255),
    }
}

impl eframe::App for DiagApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.dark_applied {
            ctx.set_visuals(egui::Visuals::dark());
            self.dark_applied = true;
        }
        while let Ok(s) = self.rx.try_recv() {
            if s.valid { self.history.push(&s); }
            self.snap = s;
        }
        ctx.request_repaint_after(Duration::from_millis(250));

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let s = &self.snap;

                if !s.valid {
                    ui.heading("brain_diag v6 — waiting for brain.bin ...");
                    return;
                }

                // ── Header ──────────────────────────────────────────
                ui.horizontal(|ui| {
                    ui.heading(format!(
                        "CadenGraph v6 | {} nodes | tick {} | {:.0} ticks/s",
                        s.node_count, s.tick, self.history.ticks_per_sec()
                    ));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.copied_flash > 0.0 {
                            ui.colored_label(egui::Color32::GREEN, "Copied!");
                            self.copied_flash -= 0.25;
                        } else if ui.button("Copy Snapshot").clicked() {
                            let report = snapshot_report(s, &self.history);
                            ui.ctx().copy_text(report);
                            self.copied_flash = 2.0;
                        }
                    });
                });
                ui.separator();

                // ── Criticality Dashboard ───────────────────────────
                ui.horizontal(|ui| {
                    let crit_color = if s.criticality_score > 0.7 { egui::Color32::GREEN }
                        else if s.criticality_score > 0.4 { egui::Color32::YELLOW }
                        else { egui::Color32::from_rgb(255, 60, 60) };
                    ui.colored_label(crit_color,
                        format!("CRITICALITY: {:.2}", s.criticality_score));
                    ui.separator();

                    let br_color = if (0.5..=1.5).contains(&s.branching_ratio) { egui::Color32::GREEN }
                        else if (0.3..=2.0).contains(&s.branching_ratio) { egui::Color32::YELLOW }
                        else { egui::Color32::from_rgb(255, 60, 60) };
                    ui.colored_label(br_color,
                        format!("BRANCHING: {:.3}", s.branching_ratio));
                    ui.separator();

                    ui.label(format!("Firing: {:.4}", s.firing_rate));
                    ui.separator();
                    ui.label(format!("Entropy: {:.2}", s.weight_entropy));
                });
                ui.separator();

                // ── Overview ────────────────────────────────────────
                ui.columns(4, |cols| {
                    cols[0].label(format!("Nodes: {}", s.node_count));
                    cols[0].label(format!("Orphans: {}", s.orphan_count));

                    cols[1].label(format!("Fired: {}", s.recently_fired));
                    cols[1].label(format!("Refractory: {}", s.refractory_count));

                    cols[2].label(format!("Edges: {}", s.total_edges));
                    cols[2].label(format!("Mean/node: {:.2}", s.mean_edge_count));

                    cols[3].label(format!("Dead: {}", s.dead_count));
                    cols[3].label(format!("Dead: {}", s.dead_count));
                });
                ui.separator();

                // ── Warnings ────────────────────────────────────────
                let warnings = compute_warnings(s);
                if !warnings.is_empty() {
                    ui.collapsing(format!("Warnings ({})", warnings.len()), |ui| {
                        for w in &warnings {
                            let tag = match w.severity {
                                Severity::Critical => "CRIT",
                                Severity::High => "HIGH",
                                Severity::Medium => "MED ",
                                Severity::Info => "INFO",
                            };
                            ui.colored_label(severity_color(w.severity),
                                format!("[{}] {}", tag, w.message));
                        }
                    });
                    ui.separator();
                }

                // ── Hub Analysis (black holes) ──────────────────────
                ui.collapsing("Hub Analysis (Black Holes)", |ui| {
                    ui.columns(2, |cols| {
                        cols[0].label(format!("Max in-degree: {}", s.max_in_degree));
                        cols[0].label(format!("Mean in-degree: {:.1}", s.mean_in_degree));
                        cols[1].label(format!("Top/mean ratio: {:.1}x", s.in_degree_top_ratio));
                        cols[1].label(format!("CV (skew): {:.2}", s.in_degree_cv));
                    });
                    if !s.top_hubs.is_empty() {
                        ui.label("Top hubs by incoming connections:");
                        egui::Grid::new("hub_grid").striped(true).show(ui, |ui| {
                            ui.label("Word"); ui.label("In-degree"); ui.label("Out-edges");
                            ui.end_row();
                            for (text, ind, out) in &s.top_hubs {
                                let t = if text.len() > 30 { format!("{}...", &text[..30]) }
                                    else { text.clone() };
                                ui.label(&t);
                                ui.label(format!("{}", ind));
                                ui.label(format!("{}", out));
                                ui.end_row();
                            }
                        });
                    }
                });

                // ── Clustering & Attractors ─────────────────────────
                ui.collapsing("Clustering & Attractors", |ui| {
                    ui.columns(2, |cols| {
                        cols[0].label(format!("Clustering coeff: {:.4}", s.mean_cluster_coeff));
                        cols[0].label(format!("(0=random, 1=clique)"));
                        cols[1].label(format!("Reciprocity: {:.1}%", s.reciprocity * 100.0));
                        cols[1].label(format!("(recurrent edge pairs)"));
                    });
                    if s.mean_cluster_coeff > 0.1 {
                        ui.colored_label(egui::Color32::GREEN,
                            "Attractor formation: local clusters detected");
                    }
                    if s.reciprocity > 0.1 && s.reciprocity < 0.6 {
                        ui.colored_label(egui::Color32::GREEN,
                            "Healthy recurrence: attractors can sustain activation");
                    }
                });

                // ── Weight Distribution ─────────────────────────────
                ui.collapsing("Weight Distribution", |ui| {
                    ui.columns(2, |cols| {
                        cols[0].label(format!("Mean: {:.6}", s.mean_weight));
                        cols[0].label(format!("Std:  {:.6}", s.std_weight));
                        cols[0].label(format!("Entropy: {:.3} (0=uniform, 1=diverse)", s.weight_entropy));
                        cols[1].label(format!("Positive: {}", s.positive_edges));
                        cols[1].label(format!("Negative: {}", s.negative_edges));
                        cols[1].label(format!("Saturated: +{} / -{}", s.saturated_pos, s.saturated_neg));
                    });

                    // Weight histogram as bar chart
                    let bars: Vec<Bar> = s.weight_histogram.iter().enumerate().map(|(i, &count)| {
                        let center = -1.0 + (i as f64 + 0.5) * (2.0 / WEIGHT_BINS as f64);
                        Bar::new(center, count as f64).width(2.0 / WEIGHT_BINS as f64 * 0.9)
                    }).collect();
                    Plot::new("weight_hist").height(100.0)
                        .show(ui, |plot_ui| {
                            plot_ui.bar_chart(BarChart::new(bars));
                        });
                });

                // ── Membrane ────────────────────────────────────────
                ui.collapsing("Membrane Potential", |ui| {
                    ui.columns(2, |cols| {
                        cols[0].label(format!("Mean: {:.6}", s.mean_membrane));
                        cols[0].label(format!("Std:  {:.6}", s.std_membrane));
                        cols[1].label(format!("Min:  {:.6}", s.min_membrane));
                        cols[1].label(format!("Max:  {:.6}", s.max_membrane));
                    });
                });

                // ── Threshold ───────────────────────────────────────
                ui.collapsing("Threshold Adaptation", |ui| {
                    ui.label(format!("Mean: {:.4} (rest=1.0)  Max: {:.4}",
                        s.mean_threshold, s.max_threshold));
                });

                // ── Embedding Health ────────────────────────────────
                ui.collapsing("Embedding Health", |ui| {
                    ui.columns(2, |cols| {
                        cols[0].label(format!("Mean norm: {:.4}", s.mean_embed_norm));
                        cols[0].label(format!("Std norm:  {:.4}", s.std_embed_norm));
                        cols[1].label(format!("Pairwise cosine: {:.3} +/- {:.3}",
                            s.embed_mean_cosine, s.embed_cosine_std));
                        cols[1].label(format!("(>0.7 = collapse, ~0 = healthy)"));
                    });
                });

                ui.separator();

                // ── Top Active Nodes ────────────────────────────────
                ui.collapsing("Top Active Nodes", |ui| {
                    egui::Grid::new("active_grid").striped(true).show(ui, |ui| {
                        ui.label("Text"); ui.label("Membrane");
                        ui.label("Last Spike"); ui.label("Edges");
                        ui.end_row();
                        for (text, membrane, spike, edges) in &s.top_active {
                            let display = if text.len() > 50 {
                                format!("{}...", &text[..50])
                            } else { text.clone() };
                            ui.label(&display);
                            ui.label(format!("{:.4}", membrane));
                            ui.label(format!("{}", spike));
                            ui.label(format!("{}", edges));
                            ui.end_row();
                        }
                    });
                });

                ui.separator();

                // ── History Plots ───────────────────────────────────
                let h = &self.history;
                let ph = 100.0;

                // Row 1: Criticality + Branching ratio
                ui.columns(2, |cols| {
                    cols[0].label("Criticality Score");
                    Plot::new("crit_plot").height(ph).show(&mut cols[0], |p| {
                        p.line(h.line(&h.criticality));
                    });
                    cols[1].label("Branching Ratio (1.0 = critical)");
                    Plot::new("branch_plot").height(ph).show(&mut cols[1], |p| {
                        p.line(h.line(&h.branching_ratio));
                    });
                });

                // Row 2: Firing rate + Node count
                ui.columns(2, |cols| {
                    cols[0].label("Firing Rate");
                    Plot::new("firing_plot").height(ph).show(&mut cols[0], |p| {
                        p.line(h.line(&h.firing_rate));
                    });
                    cols[1].label("Node Count");
                    Plot::new("nodes_plot").height(ph).show(&mut cols[1], |p| {
                        p.line(h.line(&h.node_count));
                    });
                });

                // Row 3: Weight entropy + Mean weight
                ui.columns(2, |cols| {
                    cols[0].label("Weight Entropy");
                    Plot::new("entropy_plot").height(ph).show(&mut cols[0], |p| {
                        p.line(h.line(&h.weight_entropy));
                    });
                    cols[1].label("Mean Weight");
                    Plot::new("weight_plot").height(ph).show(&mut cols[1], |p| {
                        p.line(h.line(&h.mean_weight));
                    });
                });

                // Row 4: Reciprocity + Clustering
                ui.columns(2, |cols| {
                    cols[0].label("Reciprocity");
                    Plot::new("recip_plot").height(ph).show(&mut cols[0], |p| {
                        p.line(h.line(&h.reciprocity));
                    });
                    cols[1].label("Clustering Coefficient");
                    Plot::new("cluster_plot").height(ph).show(&mut cols[1], |p| {
                        p.line(h.line(&h.clustering));
                    });
                });

                // Row 5: Hub skew + Embedding similarity
                ui.columns(2, |cols| {
                    cols[0].label("Hub Skew (top/mean in-degree)");
                    Plot::new("hub_plot").height(ph).show(&mut cols[0], |p| {
                        p.line(h.line(&h.in_degree_top_ratio));
                    });
                    cols[1].label("Embedding Mean Cosine");
                    Plot::new("emcos_plot").height(ph).show(&mut cols[1], |p| {
                        p.line(h.line(&h.embed_mean_cosine));
                    });
                });

                // Row 6: Membrane + Threshold + Edges
                ui.columns(3, |cols| {
                    cols[0].label("Mean Membrane");
                    Plot::new("membrane_plot").height(ph).show(&mut cols[0], |p| {
                        p.line(h.line(&h.mean_membrane));
                    });
                    cols[1].label("Mean Threshold");
                    Plot::new("threshold_plot").height(ph).show(&mut cols[1], |p| {
                        p.line(h.line(&h.mean_threshold));
                    });
                    cols[2].label("Total Edges");
                    Plot::new("edges_plot").height(ph).show(&mut cols[2], |p| {
                        p.line(h.line(&h.total_edges));
                    });
                });
            });
        });
    }
}

// ── Main ─────────────────────────────────────────────────────────────────

fn main() {
    let (tx, rx) = mpsc::channel::<Snapshot>();

    std::thread::spawn(move || {
        loop {
            let snap = take_snapshot("brain.bin");
            if tx.send(snap).is_err() { break; }
            std::thread::sleep(Duration::from_secs(1));
        }
    });

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 900.0])
            .with_title("CadenGraph v6 — Brain Diagnostics"),
        ..Default::default()
    };

    eframe::run_native(
        "brain_diag",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(DiagApp::new(rx)))
        }),
    ).unwrap();
}
