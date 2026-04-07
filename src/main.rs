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

mod media;

use constants::*;
use util::*;
use books::*;
use types::*;
use config::*;
use logging::*;
use axum::{
    extract::{Multipart, Path as AxumPath},
    http::{header, StatusCode},
    response::{Html, IntoResponse},
    routing::{get, post},
    Json, Router,
};
use crossbeam_channel::{Receiver, Sender};
use memmap2::MmapMut;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::{self, OpenOptions},
    io,
    mem::size_of,
    net::SocketAddr,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};


// FILE_SIZE and EDGE_FILE_SIZE depend on struct sizes, must stay here.
const FILE_SIZE: usize = HEADER_SIZE + NODE_CAP * size_of::<Node>();
const EDGE_FILE_SIZE: usize = EDGE_HEADER_SIZE + EDGE_ARENA_CAP * size_of::<Edge>();

// ── Data structures ──────────────────────────────────────────────────
// One node type. One edge type. That's it.
// Edge.target bit 31 = compartment (0=soma, 1=dendrite), bits 0-30 = node index.
// ── Edge arena ────────────────────────────────────────────────────────

struct EdgeArena {
    mmap: MmapMut,
    used: usize,
}

impl EdgeArena {
    fn open(path: &str) -> io::Result<Self> {
        let f = OpenOptions::new().read(true).write(true).create(true).open(path)?;
        f.set_len(EDGE_FILE_SIZE as u64)?;
        let mmap = unsafe { MmapMut::map_mut(&f)? };
        let hdr = unsafe { &*(mmap.as_ptr() as *const EdgeHeader) };
        let used = if hdr.magic == EDGE_MAGIC {
            (hdr.used as usize).min(EDGE_ARENA_CAP)
        } else {
            0
        };
        let mut ea = Self { mmap, used };
        if used == 0 { ea.flush_header(); }
        println!("[brain] edge arena: {} slots used ({:.2} GB virtual)",
            used, EDGE_FILE_SIZE as f64 / 1e9);
        Ok(ea)
    }

    fn ptr(&self) -> *mut Edge {
        unsafe { (self.mmap.as_ptr() as *mut u8).add(EDGE_HEADER_SIZE) as *mut Edge }
    }

    fn flush_header(&mut self) {
        let h = unsafe { &mut *(self.mmap.as_mut_ptr() as *mut EdgeHeader) };
        h.magic = EDGE_MAGIC;
        h.used = self.used as u64;
    }

    /// Allocate `cap` consecutive slots; returns the starting offset.
    /// Returns u32::MAX if the arena is full (caller must handle).
    fn alloc(&mut self, cap: u16) -> u32 {
        let cap = cap as usize;
        if self.used + cap > EDGE_ARENA_CAP {
            return u32::MAX;
        }
        let offset = self.used as u32;
        self.used += cap;
        offset
    }

    /// Compact the arena: walk all nodes in edge_offset order, rewrite
    /// edges with no gaps, update node offsets. Called during sleep.
    unsafe fn compact(&mut self, node_ptr: *mut Node, count: usize) {
        println!("[edges] compacting arena ({} used slots)...", self.used);
        let ep = self.ptr();

        // Collect (edge_offset, node_index) pairs and sort by offset
        let mut order: Vec<(u32, usize)> = (0..count)
            .map(|i| ((*node_ptr.add(i)).edge_offset, i))
            .collect();
        order.sort_unstable_by_key(|&(off, _)| off);

        let mut cursor: usize = 0;
        for (_, ni) in order {
            let n = &mut *node_ptr.add(ni);
            let ec = n.edge_count as usize;
            let old_off = n.edge_offset as usize;

            if ec > 0 {
                // Move edges. Use memmove semantics (copy handles overlap).
                std::ptr::copy(ep.add(old_off), ep.add(cursor), ec);
            }

            n.edge_offset = cursor as u32;
            // Give a small headroom after compaction (up to 2× live edges, capped at u16::MAX)
            let new_cap = ((ec * 2).max(EDGE_INITIAL_CAP as usize)).min(u16::MAX as usize) as u16;
            n.edge_cap = new_cap;
            cursor += new_cap as usize;

            if cursor >= EDGE_ARENA_CAP { break; }
        }
        self.used = cursor.min(EDGE_ARENA_CAP);
        self.flush_header();
        println!("[edges] compacted: {} → {} slots used", cursor, self.used);
    }
}

// ── Neuromodulators ──────────────────────────────────────────────────

#[derive(Clone, Copy)]
struct Neuromodulators {
    dopamine: f32,
    acetylcholine: f32,
    norepinephrine: f32,
    serotonin: f32,
}

impl Neuromodulators {
    fn new() -> Self {
        Self { dopamine: 0.1, acetylcholine: 0.1, norepinephrine: 0.1, serotonin: 0.5 }
    }
    fn decay(&mut self) {
        // Continuous monoamine clearance (reuptake + MAO degradation).
        // DA_DECAY/NE_DECAY define the per-tick retention fraction.
        // Baseline ≈ 0.1 for both; decay toward it each tick.
        let da_base = 0.1f32;
        let ne_base = 0.1f32;
        self.dopamine = da_base + (self.dopamine - da_base) * cfg().da_decay();
        self.norepinephrine = ne_base + (self.norepinephrine - ne_base) * cfg().ne_decay();

        let ach_target = (self.norepinephrine / (self.dopamine + 0.1 + self.norepinephrine)).min(1.0);
        self.acetylcholine += (ach_target - self.acetylcholine) * cfg().mismatch_ach_rate();
        self.acetylcholine = self.acetylcholine.clamp(0.0, 1.0);
    }
    fn from_header(h: &BrainHeader) -> Self {
        Self {
            dopamine: h.dopamine,
            acetylcholine: h.acetylcholine,
            norepinephrine: h.norepinephrine,
            serotonin: h.serotonin,
        }
    }
}

// ── Arena ─────────────────────────────────────────────────────────────

struct Arena {
    mmap: MmapMut,
    edges: EdgeArena,
    count: usize,
    feature_index: HashMap<u64, usize>,
    region_index: Vec<Vec<usize>>,
}

impl Arena {
    fn open(node_path: &str, edge_path: &str) -> io::Result<Self> {
        let f = OpenOptions::new().read(true).write(true).create(true).open(node_path)?;
        f.set_len(FILE_SIZE as u64)?;
        let mmap = unsafe { MmapMut::map_mut(&f)? };
        let hdr = unsafe { &*(mmap.as_ptr() as *const BrainHeader) };
        let count = if hdr.magic == BRAIN_MAGIC {
            (hdr.node_count as usize).min(NODE_CAP)
        } else { 0 };
        let edges = EdgeArena::open(edge_path)?;
        let mut a = Self {
            mmap, edges, count,
            feature_index: HashMap::new(),
            region_index: vec![Vec::new(); REGION_COUNT],
        };
        if count == 0 {
            a.flush_count();
        } else {
            let ptr = a.node_ptr();
            for i in 0..count {
                let n = unsafe { &*ptr.add(i) };
                if n.text_len > 0 {
                    let text = String::from_utf8_lossy(
                        &n.text[..(n.text_len as usize).min(TEXT_LEN)]
                    );
                    let key = hash64(text.trim().to_lowercase().as_bytes());
                    a.feature_index.insert(key, i);
                }
                a.region_index[n.region as usize % REGION_COUNT].push(i);
            }
            println!("[brain] rebuilt word index: {} entries", a.feature_index.len());
        }
        println!("[brain] {} nodes restored", count);
        Ok(a)
    }

    fn node_ptr(&self) -> *mut Node {
        unsafe { (self.mmap.as_ptr() as *mut u8).add(HEADER_SIZE) as *mut Node }
    }

    fn flush_count(&mut self) {
        let h = unsafe { &mut *(self.mmap.as_mut_ptr() as *mut BrainHeader) };
        h.magic = BRAIN_MAGIC;
        h.node_count = self.count as u64;
    }

    fn flush(&mut self, tick: u64, neuro: &Neuromodulators) {
        let h = unsafe { &mut *(self.mmap.as_mut_ptr() as *mut BrainHeader) };
        h.magic = BRAIN_MAGIC;
        h.node_count = self.count as u64;
        h.tick = tick;
        h.dopamine = neuro.dopamine;
        h.acetylcholine = neuro.acetylcholine;
        h.norepinephrine = neuro.norepinephrine;
        h.serotonin = neuro.serotonin;
        self.edges.flush_header();
    }

    fn alloc(&mut self, pos: [f32; DIM], text: &str, key: u64, modality: u8) -> usize {
        if self.count >= NODE_CAP { return self.count - 1; }
        let idx = self.count;
        self.count += 1;
        let region = embedding_to_region(&pos);
        let sign: i8 = if rand_f32() < cfg().inhibitory_ratio() { -1 } else { 1 };

        // Allocate initial edge slots in the arena
        let edge_offset = self.edges.alloc(EDGE_INITIAL_CAP);

        let n = unsafe { &mut *self.node_ptr().add(idx) };
        *n = Node {
            soma: 0.0, dendrite: 0.0,
            pre_dendrite: 0.0,
            refractory: 0, sign, _pad1: [0; 2], fire_count: 0,
            last_spike: 0, region,
            pos,
            edge_offset,
            edge_count: 0,
            edge_cap: if edge_offset == u32::MAX { 0 } else { EDGE_INITIAL_CAP },
            text: [0; TEXT_LEN], text_len: 0, modality, _pad2: [0; 2],
        };
        let b = text.as_bytes();
        let len = b.len().min(TEXT_LEN);
        n.text[..len].copy_from_slice(&b[..len]);
        n.text_len = len as u8;
        self.feature_index.insert(key, idx);
        self.region_index[region as usize % REGION_COUNT].push(idx);
        if idx % 256 == 0 { self.flush_count(); }
        idx
    }
}

// ── Edge operations ──────────────────────────────────────────────────
// add_edge: finds or creates an edge from→to. If the node's arena block
// is full, allocates a new 2× block and copies. No per-node ceiling.

/// Returns `true` if a new edge was created, `false` if an existing edge was updated.
unsafe fn add_edge(
    node_ptr: *mut Node, node_count: usize,
    edges: &mut EdgeArena,
    from: usize, to: usize, w: f32, compartment: u8,
) -> bool {
    if from == to || from >= node_count || to >= node_count { return false; }
    let n = &mut *node_ptr.add(from);
    let ep = edges.ptr();
    let off = n.edge_offset as usize;
    let ec = n.edge_count as usize;

    let encoded = edge_encode(to, compartment);

    // Check for existing edge (update weight in place)
    for i in 0..ec {
        let e = &mut *ep.add(off + i);
        if edge_idx(e.target) == to {
            e.weight = (e.weight + w).clamp(-cfg().weight_cap(), cfg().weight_cap());
            return false; // compartment is permanent (axon pathfinding)
        }
    }

    // Room in current block?
    if ec < n.edge_cap as usize {
        *ep.add(off + ec) = Edge { target: encoded, weight: w.clamp(-WEIGHT_CAP, WEIGHT_CAP) };
        n.edge_count += 1;
        return true;
    }

    // Need to grow: allocate 2× block at arena tail
    let new_cap = ((n.edge_cap as u32) * 2).min(65535) as u16;
    let new_off = edges.alloc(new_cap);
    if new_off == u32::MAX {
        // Arena full: fall back to weakest-edge replacement
        let mut weakest = 0usize;
        for i in 1..ec {
            if (*ep.add(off + i)).weight.abs() < (*ep.add(off + weakest)).weight.abs() {
                weakest = i;
            }
        }
        if w.abs() > (*ep.add(off + weakest)).weight.abs() {
            *ep.add(off + weakest) = Edge { target: encoded, weight: w.clamp(-WEIGHT_CAP, WEIGHT_CAP) };
        }
        return false; // replacement, not creation
    }

    // Re-fetch n after alloc (no aliasing, but keep borrow clear)
    let n = &mut *node_ptr.add(from);
    let old_off = n.edge_offset as usize;
    let old_ec = n.edge_count as usize;

    // Copy existing edges to new block
    std::ptr::copy_nonoverlapping(ep.add(old_off), ep.add(new_off as usize), old_ec);

    // Append new edge
    *ep.add(new_off as usize + old_ec) = Edge { target: encoded, weight: w.clamp(-WEIGHT_CAP, WEIGHT_CAP) };

    n.edge_offset = new_off;
    n.edge_cap = new_cap;
    n.edge_count += 1;
    true
}

// ── Region-local sampling ────────────────────────────────────────────
// When a novel node is created, sample from the same cortical column
// (same modality) and wire dendritic priming edges to similar nodes.
// This is the lateral connectivity within a cortical area — neurons
// with similar tuning curves inhibit/excite their neighbors.
// Cross-modal binding is left entirely to STDP temporal correlation.

unsafe fn region_sample(
    node_ptr: *mut Node, node_count: usize,
    edges: &mut EdgeArena,
    region_index: &[Vec<usize>],
    idx: usize, my_modality: u8,
    _active: &mut HashSet<usize>,
) {
    if node_count < 2 { return; }

    let region = (*node_ptr.add(idx)).region as usize % REGION_COUNT;
    let column = &region_index[region];
    let samples = cfg().global_samples().min(node_count);
    for _ in 0..samples {
        let c = if column.len() >= 8 {
            column[rand_usize(column.len())]
        } else {
            rand_usize(node_count)
        };
        if c == idx || c >= node_count { continue; }
        if (*node_ptr.add(c)).modality != my_modality { continue; }
        let sim = cosine(&(*node_ptr.add(idx)).pos, &(*node_ptr.add(c)).pos);
        if sim > SIM_THRESHOLD {
            add_edge(node_ptr, node_count, edges, idx, c, sim * 0.3, 1);
            add_edge(node_ptr, node_count, edges, c, idx, sim * 0.3, 1);
            // Don't activate distant nodes just from structural wiring —
            // they should be woken by actual energy propagation.
        }
    }
}

// ══════════════════════════════════════════════════════════════════════
// EQUILIBRIUM UPDATER — replaces hand-tuned heuristics with physics
// ══════════════════════════════════════════════════════════════════════
//
// Runs every ~100 ticks. Reads actual system state (firing rate, mean
// weight, etc.) and computes derived parameters. The system seeks its
// own operating point from a handful of true free parameters.
//
// This is the "invisible hand" that replaces 12 band-aid constants with
// physics-driven self-organization.

/// Compute derived parameters from current system state.
/// Writes directly into `cfg()` atomics so tick() picks them up immediately.
unsafe fn equilibrium_update(
    node_ptr: *mut Node, node_count: usize,
    edge_ptr: *mut Edge,
    tick_n: u32, eq: &mut EquilibriumState,
) {
    if node_count < 100 { return; } // too few nodes for meaningful statistics

    // ── Sample population firing rate + mean weight ──────────────────
    let sample_size = node_count.min(5_000);
    let step = if node_count <= sample_size { 1 } else { node_count / sample_size };
    let mut recently_fired: usize = 0;
    let mut sampled: usize = 0;
    let mut sum_w_abs: f64 = 0.0;
    let mut sum_w_signed: f64 = 0.0;
    let mut edge_count_total: usize = 0;

    let mut i = 0;
    while i < node_count {
        let n = &*node_ptr.add(i);
        sampled += 1;
        if n.last_spike > 0 && tick_n.saturating_sub(n.last_spike) < 100 {
            recently_fired += 1;
        }
        let ec = n.edge_count as usize;
        let off = n.edge_offset as usize;
        for ei in 0..ec {
            let w = (*edge_ptr.add(off + ei)).weight;
            sum_w_abs += w.abs() as f64;
            sum_w_signed += w as f64;
            edge_count_total += 1;
        }
        i += step;
    }

    let current_rate = if sampled > 0 { recently_fired as f32 / sampled as f32 } else { 0.0 };
    let current_mean_w = if edge_count_total > 0 { (sum_w_abs / edge_count_total as f64) as f32 } else { 0.1 };
    let current_signed_w = if edge_count_total > 0 { (sum_w_signed / edge_count_total as f64) as f32 } else { 0.1 };

    // Exponential moving average — asymmetric α for firing rate.
    // Upward spikes use α = 0.02 (~50-update window) so a single burst
    // can't dominate the estimate. Downward drift uses α = 0.1 so
    // silence is detected promptly and recovery kicks in.
    let fr_alpha = if current_rate > eq.smoothed_firing_rate { 0.02 } else { 0.1 };
    eq.smoothed_firing_rate += (current_rate - eq.smoothed_firing_rate) * fr_alpha;
    eq.smoothed_mean_weight += (current_mean_w - eq.smoothed_mean_weight) * 0.1;
    eq.smoothed_signed_weight += (current_signed_w - eq.smoothed_signed_weight) * 0.1;

    let c = cfg();

    // ── 1. Firing rate → threshold_floor (proportional controller) ───
    // If rate too high → raise threshold. If too low → lower it.
    // Asymmetric gain: upward adjustments use a smaller gain (0.05) to
    // prevent transient bursts (e.g. chat input) from slamming the
    // threshold so high the network can't recover. Downward adjustments
    // use a moderate gain (0.3) so a silent network recovers within
    // seconds. This mirrors biological homeostatic plasticity where
    // intrinsic excitability scales down slowly but recovers faster
    // (Turrigiano 2008 — synaptic scaling asymmetry).
    let rate_error = eq.smoothed_firing_rate - c.target_firing_rate();
    let old_floor = c.threshold_floor();
    let gain = if rate_error > 0.0 { 0.05 } else { 0.3 };
    // Minimum floor scales with network density: denser networks need
    // higher thresholds or noise alone can seed cascades. The per-neuron
    // sqrt(edge_count) scaling in tick() handles individual variation;
    // this prevents the equilibrium updater from undermining it.
    let mean_ec = if sampled > 0 { edge_count_total as f32 / sampled as f32 } else { 1.0 };
    let density_floor = 0.05 * (mean_ec / 16.0).sqrt();
    let new_floor = (old_floor + rate_error * gain).clamp(density_floor.max(0.05), 1.0);
    af32_store(&c.threshold_floor, new_floor);

    // ── 2. Noise & input scale with threshold (ratios, not absolutes) ─
    af32_store(&c.noise_amp, new_floor * c.noise_fraction());
    af32_store(&c.input_strength, new_floor * c.input_ratio());

    // ── 3. STDP rate calibration for weight stationarity ─────────────
    // Uses SIGNED mean weight — the actual E/I balance the network feels.
    // If signed weight drifts below target → strengthen LTP (boost ratio).
    // If above target → ease off. This is the true negative feedback loop.
    let signed_error = eq.smoothed_signed_weight - c.target_mean_weight();

    // Dynamic ltp_ltd_ratio: self-correcting via relative error.
    // Gain is implicit: error / target gives a dimensionless fraction.
    // At half the target weight → relative error = -0.5 → ratio_adj = 1.5
    // At double the target     → relative error = +1.0 → ratio_adj clamped to 0.5
    // No manual gain knob — the target itself is the reference scale.
    let base_ratio = c.ltp_ltd_ratio();
    let target_w = c.target_mean_weight().max(0.01); // avoid div-by-zero
    let relative_error = signed_error / target_w;
    let ratio_adj = (1.0 - relative_error).clamp(0.5, 2.5);
    let effective_ratio = (base_ratio * ratio_adj).clamp(2.0, 30.0);

    // LTP rate adjusts from magnitude error — relative, like the ratio.
    // Weights at half the target → relative mag error = -0.5 → ltp_adj = 1.5× base
    // Weights at double target   → relative mag error = +1.0 → ltp_adj clamped to 0.2× base
    let mag_error = eq.smoothed_mean_weight - c.target_mean_weight();
    let relative_mag_error = mag_error / target_w;
    let base_ltp = 0.015_f32;
    let ltp_adj = base_ltp * (1.0 - relative_mag_error).clamp(0.2, 3.0);
    let new_ltp = ltp_adj.clamp(0.001, 0.1);
    let new_ltd = (new_ltp / effective_ratio).clamp(0.0005, 0.05);
    af32_store(&c.ltp_rate, new_ltp);
    af32_store(&c.ltd_rate, new_ltd);

    // ── 4. Soma leak hierarchy from base_half_life ───────────────────
    // leak = exp(-ln2 / half_life)
    let bhl = c.base_half_life();
    let leak_from_hl = |hl: f32| -> f32 { (-0.693147 / hl).exp() };
    af32_store(&c.soma_leak_trigram,     leak_from_hl(bhl));
    af32_store(&c.soma_leak_word,        leak_from_hl(bhl * WORD_HL_MULT));
    af32_store(&c.soma_leak_episode,     leak_from_hl(bhl * EPISODE_HL_MULT));
    af32_store(&c.soma_leak_abstraction, leak_from_hl(bhl * ABSTRACT_HL_MULT));

    // ── 5. Reverb boost tracks mean weight ───────────────────────────
    let new_reverb = (eq.smoothed_mean_weight * c.reverb_fraction()).clamp(0.0, 0.05);
    af32_store(&c.reverb_boost, new_reverb);

    // ── 6. Neurogenesis cofire_frac from firing statistics ────────────
    // Expected co-firing by chance = firing_rate (binomial mean).
    // Threshold = mean + N×σ so only statistically significant clusters
    // trigger neurogenesis.
    let p = eq.smoothed_firing_rate.max(0.01);
    let avg_col = (node_count / REGION_COUNT).max(10) as f32;
    let sigma = (p * (1.0 - p) / avg_col).sqrt();
    let stat_threshold = (p + c.neurogenesis_sigma() * sigma).clamp(0.05, 0.50);
    af32_store(&c.neurogenesis_cofire_frac, stat_threshold);

    // ── 7. Abstraction wiring weights track network norms ────────────
    let mw = eq.smoothed_mean_weight.max(0.01);
    af32_store(&c.abstraction_soma_w, (mw * c.abstraction_w_ratio()).clamp(0.01, 0.5));
    af32_store(&c.abstraction_dend_w, (mw * c.abstraction_d_ratio()).clamp(0.01, 0.5));

    // ── 8. Sleep parameters as derived relationships ─────────────────
    // Store for GUI display — actual values computed at sleep onset from live edge data.
    let shy_preview = (c.target_mean_weight() / eq.smoothed_mean_weight.abs().max(0.001)).min(1.0);
    af32_store(&c.sleep_shy_scale, shy_preview);
    af32_store(&c.sleep_prune_threshold, c.target_mean_weight() * 0.04);
}

// ── Abstraction neurogenesis ─────────────────────────────────────────

unsafe fn maybe_neurogenesis(
    arena: &mut Arena, active: &mut HashSet<usize>, tick_n: u32,
) {
    let node_ptr = arena.node_ptr();
    let count = arena.count;

    let mut cofiring: Vec<usize> = Vec::new();
    for region in 0..REGION_COUNT {
        let column = &arena.region_index[region];
        if column.len() < cfg().neurogenesis_min_cofire() { continue; }

        cofiring.clear();
        for &ni in column {
            if ni >= count { continue; }
            let n = &*node_ptr.add(ni);
            if n.last_spike > 0
                && tick_n.saturating_sub(n.last_spike) < cfg().stdp_window()
                && active.contains(&ni)
                && (n.text_len > 0 || n.modality == MOD_TEXT)
                // ↑ allow text abstractions (text_len==0, MOD_TEXT) to
                //   participate in co-firing → recursive abstraction
            {
                cofiring.push(ni);
            }
        }

        let threshold = (column.len() as f32 * cfg().neurogenesis_cofire_frac()) as usize;
        if cofiring.len() < cfg().neurogenesis_min_cofire().max(threshold) { continue; }

        let mut centroid = [0.0f32; DIM];
        for &ci in &cofiring {
            let n = &*node_ptr.add(ci);
            for d in 0..DIM { centroid[d] += n.pos[d]; }
        }
        let n_co = cofiring.len() as f32;
        for d in 0..DIM { centroid[d] /= n_co; }
        let norm: f32 = centroid.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm > 1e-9 { for x in centroid.iter_mut() { *x /= norm; } }

        let mut already_exists = false;
        for &ni in column {
            if ni >= count { continue; }
            let n = &*node_ptr.add(ni);
            if n.text_len == 0 && cosine(&n.pos, &centroid) > 0.85 {
                already_exists = true;
                break;
            }
        }
        if already_exists { continue; }

        if arena.count >= NODE_CAP { return; }
        let abs_key = hash64(&centroid[..8].iter()
            .flat_map(|f| f.to_le_bytes())
            .collect::<Vec<u8>>()) ^ (tick_n as u64);
        let abs_idx = arena.alloc(centroid, "", abs_key, MOD_TEXT);

        (*arena.node_ptr().add(abs_idx)).sign = 1;

        let node_ptr2 = arena.node_ptr();
        let count2 = arena.count;
        for &ci in &cofiring {
            add_edge(node_ptr2, count2, &mut arena.edges, abs_idx, ci, cfg().abstraction_soma_w(), 0);
            add_edge(node_ptr2, count2, &mut arena.edges, ci, abs_idx, cfg().abstraction_dend_w(), 1);
        }

        (*arena.node_ptr().add(abs_idx)).soma = cfg().input_strength() * 0.2;
        active.insert(abs_idx);
    }
}

// ══════════════════════════════════════════════════════════════════════
// THE TICK — this is the entire physics engine.
// ══════════════════════════════════════════════════════════════════════

unsafe fn tick(
    node_ptr: *mut Node, node_count: usize,
    edge_ptr: *mut Edge,
    edges: &mut EdgeArena,
    active: &mut HashSet<usize>,
    tick_n: u32, neuro: &mut Neuromodulators,
    region_index: &[Vec<usize>],
    buf_remove: &mut Vec<usize>, buf_fired: &mut Vec<usize>,
    buf_wake: &mut Vec<usize>,
    stats: &mut TickStats,
) {
    *stats = TickStats::default();
    // ── Phase 1: Leak, noise, homeostatic threshold relaxation ───────
    buf_remove.clear();
    let ahp_tau = cfg().ahp_tau();
    let evict_eps = cfg().active_epsilon();
    for &i in active.iter() {
        if i >= node_count { buf_remove.push(i); continue; }
        let n = &mut *node_ptr.add(i);
        let leak = soma_leak_for(n);

        // ── Passive leak (always — K⁺ leak channels are voltage-independent)
        n.soma *= leak;
        n.dendrite *= cfg().dendrite_leak();

        // ── After-hyperpolarization (AHP) ────────────────────────────
        // Conductance-based Ca²⁺-dependent K⁺ current:
        //   I_AHP = g_AHP × (V_m − E_K)
        //   g_AHP = x/(1+x) where x = [Ca²⁺] × τ  (fire_count × ahp_tau)
        //
        // This is the correct Hodgkin-Huxley formulation:
        //   - Current is proportional to the driving force (V_m − E_K)
        //   - When depolarized: strong outward K⁺ current (hyperpolarizing)
        //   - Near E_K: driving force → 0, current → 0 (natural floor)
        //   - Neuron CANNOT hyperpolarize below E_K (− 1.0)
        //   - Conductance ↑ with intracellular Ca²⁺ (fire_count)
        //
        // Combined effect: recently-fired neurons are driven toward E_K;
        // as [Ca²⁺] clears (fire_count decays 1/tick), conductance fades
        // and the neuron returns to resting potential (~0).
        let x_ahp = n.fire_count as f32 * ahp_tau;
        let g_ahp = x_ahp / (1.0 + x_ahp);
        n.soma -= g_ahp * (n.soma - E_K).max(0.0);

        // ── Ca²⁺ clearance (always — SERCA/PMCA pumps are constitutive)
        n.fire_count = n.fire_count.saturating_sub(1);

        if n.refractory > 0 {
            n.refractory -= 1;
            // Na⁺ channels inactivated: no noise, no firing.
            // K⁺ leak, AHP, and Ca²⁺ clearance continue (applied above).
        } else {
            n.soma += (rand_f32() - 0.5) * cfg().noise_amp() * (1.0 + neuro.acetylcholine);
        }

        // ── Eviction: neuron at resting potential ─────────────────────
        // One-sided: only soma matters (dendrite can't cause firing).
        // Neurons below epsilon are at or below rest — they can't fire
        // and are just passively recovering. Release them.
        // Spike propagation re-inserts via buf_wake if input arrives.
        // Full state reset: soma/dendrite to resting, fire_count cleared
        // (Ca²⁺ would have been pumped out during inactivity).
        if n.soma < evict_eps {
            n.soma = 0.0;
            n.dendrite = 0.0;
            n.fire_count = 0;
            buf_remove.push(i);
            stats.evictions += 1;
        }
    }
    for i in &*buf_remove { active.remove(i); }

    // ── Phase 2: Fire → propagate (with E/I sign + compartments) → LTD
    buf_fired.clear();
    buf_wake.clear();

    for &i in active.iter() {
        if i >= node_count { continue; }
        let n = &*node_ptr.add(i);
        if n.refractory > 0 { continue; }

        let x = n.fire_count as f32 * cfg().homeo_scale();
        // Intrinsic plasticity: neurons with more synapses need higher
        // thresholds because they receive more background bombardment.
        // sqrt(edge_count) scales with the standard deviation of summed
        // synaptic noise (central limit theorem). Normalize to a
        // "typical" neuron with 16 edges so sparse nodes aren't penalized.
        let connectivity_scale = ((n.edge_count as f32).max(1.0) / 16.0).sqrt();
        let adapted = cfg().threshold_floor() * connectivity_scale + x / (1.0 + x);
        let effective_threshold = adapted * (if n.sign < 0 { 0.8 } else { 1.0 });
        let primed = n.dendrite.max(0.0) * cfg().predict_bonus();
        if n.soma < effective_threshold - primed { continue; }

        // ── FIRE ─────────────────────────────────────────────────────
        buf_fired.push(i);
        stats.fired += 1;
        let n = &mut *node_ptr.add(i);

        n.last_spike = tick_n;
        // Save pre-fire dendrite for prediction check in Phase 2b.
        // "Was this spike predicted by dendritic priming?" requires the
        // pre-fire state, not the post-reset zero.
        n.pre_dendrite = n.dendrite;

        // ── Conservation of energy ───────────────────────────────────
        // The spike is an all-or-nothing event (like a real action potential).
        // Pre-fire soma decides WHETHER to fire, not how much energy the
        // spike carries. ATP powers a fixed-amplitude spike; the budget is
        // distributed proportionally across outgoing edges weighted by
        // synaptic strength. Budget is high enough that ~3-5 convergent
        // inputs can push a target past threshold (biological: ~20-50
        // EPSPs needed, but we have fewer edges per node than biology).
        // ── STP: Tsodyks-Markram vesicle depletion ─────────────
        // fire_count is our Ca²⁺ proxy. High Ca²⁺ ⇒ depleted vesicles
        // ⇒ weaker release. release = 1/(1 + fire_count × scale).
        let stp_x = n.fire_count as f32 * cfg().stp_depression_scale();
        let spike_energy: f32 = 3.0 / (1.0 + stp_x);
        n.soma = -0.5;
        n.dendrite = 0.0;
        n.refractory = cfg().refractory_ticks() as u8;
        n.fire_count = n.fire_count.saturating_add(cfg().fire_bump());

        let sign = n.sign as f32;
        let ec = n.edge_count as usize;
        let off = n.edge_offset as usize;

        // First pass: sum outgoing weight magnitudes for normalization
        let mut total_w: f32 = 0.0;
        for ei in 0..ec {
            let e = &*edge_ptr.add(off + ei);
            let ti = edge_idx(e.target);
            if ti >= node_count { continue; }
            total_w += e.weight.abs();
        }
        // Scale factor: total outgoing energy = spike_energy.
        // Each target receives its share proportional to edge weight.
        let scale = if total_w > 1e-9 {
            spike_energy / total_w
        } else { 0.0 };

        // Second pass: propagate with energy-conserving scale
        for ei in 0..ec {
            let e = &*edge_ptr.add(off + ei);
            let ti = edge_idx(e.target);
            let comp = edge_compartment(e.target);
            let w = e.weight * sign * scale;
            if ti >= node_count { continue; }

            stats.propagation_events += 1;
            stats.propagation_energy += w.abs() as f64;

            let target = &mut *node_ptr.add(ti);
            if comp == 0 {
                target.soma += w;
            } else {
                target.dendrite += w;
            }

            // Only wake depolarized targets (soma above resting potential).
            // Inhibitory input pushing soma negative doesn't need tracking
            // — the node can't fire and the charge is remembered in the
            // Node struct for whenever an excitatory spike arrives.
            if comp == 0 && target.soma >= cfg().active_epsilon() {
                buf_wake.push(ti);
                stats.wakeups += 1;
            }

            // LTD: anticausal (post before pre) → weaken.
            // Scale per-event LTD by 1/edge_count — each synapse gets a
            // proportional share of the depression budget. Without this,
            // high-connectivity nodes apply LTD across all ~90 edges per
            // spike while LTP only samples 32 peers, causing systematic
            // weight drift toward negative.
            let ltd_scale = 1.0 / (ec as f32).max(1.0);
            let target_spike = (*node_ptr.add(ti)).last_spike;
            if target_spike > 0 {
                let dt = tick_n.saturating_sub(target_spike);
                if dt > 0 && dt < cfg().stdp_window() {
                    (*edge_ptr.add(off + ei)).weight =
                        ((*edge_ptr.add(off + ei)).weight
                         - cfg().ltd_rate() * ltd_scale * (1.0 + neuro.norepinephrine))
                        .clamp(-cfg().weight_cap(), cfg().weight_cap());
                    stats.ltd_events += 1;
                }
            }

        }
    }

    // ── WTA: Columnar lateral inhibition (basket cell model) ──────────
    // Each fired neuron inhibits competitors in its column, creating
    // winner-take-all competition between representations. Only
    // excitatory neurons participate (inhibitory interneurons are the
    // mechanism, not the targets of WTA).
    let wta_str = cfg().wta_inhibition();
    let wta_max = cfg().wta_max_targets();
    if wta_str > 0.0 && wta_max > 0 {
        for &fi in buf_fired.iter() {
            if fi >= node_count { continue; }
            let fnode = &*node_ptr.add(fi);
            if fnode.sign < 0 { continue; }              // only excitatory fires inhibit
            let col = fnode.region as usize % REGION_COUNT;
            let column = &region_index[col];
            let mut suppressed = 0usize;
            for &ci in column.iter() {
                if ci == fi || ci >= node_count { continue; }
                let cn = &mut *node_ptr.add(ci);
                if cn.sign < 0 { continue; }              // don't suppress interneurons
                if cn.soma <= 0.0 { continue; }           // only active competitors
                cn.soma = (cn.soma - wta_str).max(-0.5);
                suppressed += 1;
                stats.wta_suppressions += 1;
                if suppressed >= wta_max { break; }
            }
        }
    }

    for &i in &*buf_wake { active.insert(i); }

    // ── Phase 2b: Population-level neuromodulation ────────────────────
    {
        let mut predicted: u32 = 0;
        let mut surprised: u32 = 0;
        for &fi in buf_fired.iter() {
            if fi >= node_count { continue; }
            let n = &*node_ptr.add(fi);
            // Use pre-fire dendrite: was this neuron primed before it fired?
            if n.pre_dendrite > cfg().predict_threshold() {
                predicted += 1;
            } else {
                surprised += 1;
            }
        }
        let total = predicted + surprised;
        if total > 0 {
            let da_target = predicted as f32 / total as f32;
            let ne_target = surprised as f32 / total as f32;
            neuro.dopamine += (da_target - neuro.dopamine) * (1.0 - DA_DECAY);
            neuro.norepinephrine += (ne_target - neuro.norepinephrine) * (1.0 - NE_DECAY);
        }
    }

    // ── Phase 3: STDP LTP — region-local co-firing strengthens edges ─
    buf_wake.clear();
    buf_wake.extend(active.iter().copied());

    for &si in buf_fired.iter().take(cfg().ltp_fired_cap()) {
        if si >= node_count { continue; }
        let si_node = &*node_ptr.add(si);
        let si_pos = si_node.pos;
        let si_region = si_node.region as usize % REGION_COUNT;
        let si_mod = si_node.modality;

        let column = &region_index[si_region];
        let sample_from: &[usize] = if column.len() >= 8 { column } else { &buf_wake };

        let (offset, len) = if sample_from.len() > cfg().ltp_sample_cap() {
            (rand_usize(sample_from.len() - cfg().ltp_sample_cap()), cfg().ltp_sample_cap())
        } else {
            (0, sample_from.len())
        };

        for &other in &sample_from[offset..offset + len] {
            if other == si || other >= node_count { continue; }
            let on = &*node_ptr.add(other);
            if on.last_spike == 0 { continue; }
            let dt = tick_n.saturating_sub(on.last_spike);
            if dt == 0 || dt >= cfg().stdp_window() { continue; }

            let other_mod = on.modality;
            let cross_modal = (cfg().enable_audio() || cfg().enable_video())
                && si_mod != other_mod
                && si_mod != MOD_EPISODE && other_mod != MOD_EPISODE;

            // Cross-modal co-firing: temporal Hebbian binding across senses.
            // Only active when multimedia modalities are enabled.
            if cross_modal {
                let dw = cfg().ltp_rate() * 0.5 * (1.0 + neuro.norepinephrine) * (0.5 + neuro.dopamine);
                stats.ltp_events += 1;
                if add_edge(node_ptr, node_count, edges, other, si, dw, 0) { stats.new_edges += 1; }
            } else {
                // Same-modality: use cosine similarity as before
                let sim = cosine(&(*node_ptr.add(other)).pos, &si_pos);
                if sim > cfg().sim_threshold() {
                    let dw = cfg().ltp_rate() * sim * (1.0 + neuro.norepinephrine) * (0.5 + neuro.dopamine);
                    stats.ltp_events += 1;
                    if add_edge(node_ptr, node_count, edges, other, si, dw, 0) { stats.new_edges += 1; }

                    // Embedding drift: co-firing pulls positions together
                    for d in 0..DIM {
                        let diff = (*node_ptr.add(other)).pos[d] - (*node_ptr.add(si)).pos[d];
                        (*node_ptr.add(si)).pos[d] += diff * cfg().embed_drift();
                        (*node_ptr.add(other)).pos[d] -= diff * cfg().embed_drift() * 0.5;
                    }
                }
            }
        }
    }

    // ── Phase 3a-ii: Embedding repulsion (competitive Hebbian) ────
    // Attraction alone collapses all embeddings to a single point.
    // Biological lateral inhibition separates representations:
    // if neuron A fires and nearby neuron B in the same column did NOT
    // fire recently, push them apart. Repulsion = 0.5× attraction rate
    // so clusters form (attraction wins within co-firing groups) but
    // non-co-firing neighbors separate (repulsion prevents collapse).
    {
        let repulse_rate = cfg().embed_drift() * 0.5;
        let window = cfg().stdp_window();
        for &si in buf_fired.iter().take(64) {  // cap for perf
            if si >= node_count { continue; }
            let si_node = &*node_ptr.add(si);
            let col = si_node.region as usize % REGION_COUNT;
            let column = &region_index[col];
            let mut pushed = 0usize;
            for &ci in column.iter() {
                if ci == si || ci >= node_count { continue; }
                let cn = &*node_ptr.add(ci);
                // Only repel if this neighbor did NOT fire recently
                if cn.last_spike > 0 && tick_n.saturating_sub(cn.last_spike) < window {
                    continue; // co-firing → no repulsion (attraction already handled above)
                }
                // Push apart along embedding dimensions
                // Compute full Euclidean distance first, then push by unit vector
                let si_pos = &(*node_ptr.add(si)).pos;
                let ci_pos = &(*node_ptr.add(ci)).pos;
                let mut dist_sq = 0.0_f32;
                for d in 0..DIM {
                    let diff = ci_pos[d] - si_pos[d];
                    dist_sq += diff * diff;
                }
                let dist = (dist_sq + 1e-6).sqrt(); // avoid div-by-zero
                // Repulsion force: constant small push, not inverse-distance
                // (inverse-distance explodes when neurons overlap)
                let push = repulse_rate / dist.max(0.01);
                let push = push.min(0.001); // hard cap to prevent explosion
                for d in 0..DIM {
                    let diff = (*node_ptr.add(ci)).pos[d] - (*node_ptr.add(si)).pos[d];
                    let unit = diff / dist.max(1e-4);
                    (*node_ptr.add(si)).pos[d] -= unit * push;
                    (*node_ptr.add(ci)).pos[d] += unit * push;
                }
                pushed += 1;
                if pushed >= 8 { break; } // cap repulsion targets per neuron
            }
        }
    }

    // Phase 3b (reverberatory weight boosting) removed.
    // It was redundant with STDP (which already strengthens co-firing edges)
    // and re-entrant feedback (which already sustains salient activation).
    // The per-tick reciprocal weight strengthening created runaway positive
    // feedback: reciprocal pairs grew to target_mean_weight and locked into
    // self-sustaining attractors that prevented sleep and drove membrane
    // potentials deeply negative. Working memory is now sustained by the
    // physics that already exists: hierarchical soma leak timescales
    // (episodes ~990 ticks, abstractions ~2310 ticks), STDP on temporal
    // correlations, and re-entrant top-K feedback.

    // ── Phase 4: Neuromodulator dynamics ─────────────────────────────
    neuro.decay();
}

// ── Sleep consolidation ──────────────────────────────────────────────

unsafe fn sleep_cycle(
    arena: &mut Arena,
    active: &mut HashSet<usize>,
    tick_n: &mut u32, neuro: &mut Neuromodulators,
    replay: &VecDeque<Vec<usize>>,
    buf_remove: &mut Vec<usize>, buf_fired: &mut Vec<usize>,
    buf_wake: &mut Vec<usize>,
) {
    let mut sleep_stats = TickStats::default(); // throwaway — sleep has its own log events
    println!("[sleep] entering consolidation — {} sequences to replay", replay.len());
    active.clear();

    // ── NREM neurochemistry: ACh collapses, DA and 5-HT rise ─────────
    // Low ACh removes the gating that suppresses hippocampal→cortical
    // transfer during wakefulness, enabling replay-driven consolidation.
    // High 5-HT moderates excitability so replay doesn't cause seizure.
    neuro.dopamine        = 0.8;
    neuro.acetylcholine   = 0.0;  // near-zero ACh is the defining feature of NREM
    neuro.norepinephrine  = 0.0;  // NE also collapses in NREM (LC neurons silent)
    neuro.serotonin       = 0.8;

    let node_ptr = arena.node_ptr();
    let count    = arena.count;
    let edge_ptr = arena.edges.ptr();

    // ── Phase 1: Synaptic Homeostasis (SHY) ──────────────────────────
    // Before replay, globally downscale all weights. This implements the
    // Synaptic Homeostasis Hypothesis (Tononi & Cirelli): net synaptic
    // strength built up during wakefulness is renormalized during sleep,
    // allowing signal-to-noise ratio to be restored. Weak, noisy edges
    // (below prune threshold after scaling) are eliminated (synaptic pruning).
    //
    // SHY scale is a relationship, not a knob: scale = target / current (capped at 1.0).
    // If weights drifted above target during wake, SHY pulls them back exactly to target.
    // If weights are at or below target, SHY does nothing (scale = 1.0).
    // Prune threshold is also relative: a fixed fraction of target_mean_weight.
    // Compute current mean weight directly from edges for accuracy at sleep onset.
    let mut sum_w = 0.0_f64;
    let mut edge_n = 0_u64;
    for ni in 0..count {
        let n = &*node_ptr.add(ni);
        let ec = n.edge_count as usize;
        let off = n.edge_offset as usize;
        for ei in 0..ec {
            sum_w += (*edge_ptr.add(off + ei)).weight as f64;
            edge_n += 1;
        }
    }
    let current_mean_w = if edge_n > 0 { (sum_w / edge_n as f64) as f32 } else { 0.01 };
    let shy_scale = (cfg().target_mean_weight() / current_mean_w.abs().max(0.001)).min(1.0);
    let prune_thresh = cfg().target_mean_weight() * 0.04; // 4% of target = noise floor
    let mut pruned: usize = 0;
    for ni in 0..count {
        let n = &mut *node_ptr.add(ni);
        let ec  = n.edge_count as usize;
        let off = n.edge_offset as usize;
        let mut write = 0usize;
        for ei in 0..ec {
            let e = &mut *edge_ptr.add(off + ei);
            e.weight *= shy_scale;
            if e.weight.abs() >= prune_thresh {
                if write < ei {
                    *edge_ptr.add(off + write) = *edge_ptr.add(off + ei);
                }
                write += 1;
            } else {
                pruned += 1;
            }
        }
        n.edge_count = write as u16;
        // Also bleed soma toward zero — neurons don't carry waking
        // activation into the sleep replay (down-state baseline)
        n.soma     = 0.0;
        n.dendrite = 0.0;
        n.refractory = 0;
    }
    println!("[sleep] SHY downscale complete — {} weak edges pruned", pruned);

    // ── Phase 2: Replay with NREM slow-oscillation structure ─────────
    // Real NREM slow oscillations (~0.5–1 Hz) have alternating up states
    // (brief population firing, ~300ms) and down states (silence, ~200ms).
    // Each replay sequence = one up state. Between sequences = down state.
    // STDP drives consolidation naturally from spike timing — no forced
    // weight changes. Low ACh shifts the balance toward LTP during replay.
    //
    // Recency-biased shuffled replay: recently acquired sequences are
    // replayed with higher probability (memory consolidation gradient).
    // We build a weighted index: sequences in the back of the deque
    // (most recent) get higher weight.
    let n_seq = replay.len();
    let mut sleep_ticks: u32 = 0;

    // Build a replay order: sample with recency bias.
    // Weight = position_from_end + 1 (recent = high weight).
    let mut order: Vec<usize> = Vec::with_capacity(n_seq);
    if n_seq > 0 {
        // Simple reservoir: walk from most recent, accept with probability
        // proportional to recency. Deterministic fallback: just reverse order
        // so newest are replayed first.
        order.extend((0..n_seq).rev()); // newest first
        // Shuffle with a simple LCG seeded from tick_n for variability
        let mut rng = (*tick_n).wrapping_add(0xDEAD_BEEF);
        for i in (1..order.len()).rev() {
            rng = rng.wrapping_mul(0x6C62_272E).wrapping_add(0x07BB_0142);
            let j = (rng as usize) % (i + 1);
            order.swap(i, j);
        }
        // Re-bias: move recent sequences (low original index in reversed order,
        // i.e. high deque index) toward the front by partial sort isn't needed —
        // the shuffle above gives uniform order; recency bias is applied by
        // weighting via duplicate entries for recent sequences instead.
        // For simplicity: replay the newest quarter twice.
        let recent_start = n_seq.saturating_sub(n_seq / 4 + 1);
        let extras: Vec<usize> = (recent_start..n_seq).collect();
        order.extend(extras);
    }

    for &seq_idx in &order {
        if seq_idx >= n_seq { continue; }
        if sleep_ticks >= cfg().sleep_ticks() { break; }
        if !active.is_empty() { active.clear(); }

        let indices = &replay[seq_idx];

        // ── Up state: seed the sequence and let STDP do the work ─────
        // Replay strength is 50% of waking input — real hippocampal
        // sharp-wave ripple reactivation is subthreshold for many neurons,
        // only the most strongly associated ones fire.
        //
        // Re-inject NREM neurochemistry each up-state: DA stays tonically
        // elevated (VTA active), NE stays collapsed (LC silent).
        // Without this, passive monoamine clearance in decay() would drain
        // DA to baseline by mid-sleep, starving late replay of consolidation.
        neuro.dopamine       = 0.8;
        neuro.norepinephrine = 0.0;

        for &idx in indices {
            if idx >= count { continue; }
            (*node_ptr.add(idx)).soma = cfg().input_strength() * 0.5;
            active.insert(idx);
        }

        for _ in 0..cfg().sleep_up_state_ticks() {
            *tick_n = tick_n.wrapping_add(1);
            sleep_ticks += 1;
            tick(node_ptr, count, arena.edges.ptr(), &mut arena.edges,
                 active, *tick_n, neuro, &arena.region_index,
                 buf_remove, buf_fired, buf_wake, &mut sleep_stats);
            if sleep_ticks >= cfg().sleep_ticks() { break; }
        }

        // ── Down state: global silence ────────────────────────────────
        // Membrane potentials driven to zero — simulates the cortical
        // hyperpolarization phase. Clears working memory before next
        // replay event, preventing cross-sequence association bleed.
        active.clear();
        for ni in 0..count {
            let n = &mut *node_ptr.add(ni);
            n.soma     = 0.0;
            n.dendrite = 0.0;
            n.refractory = 0;
        }
        for _ in 0..cfg().sleep_down_state_ticks() {
            *tick_n = tick_n.wrapping_add(1);
            sleep_ticks += 1;
            // tick with empty active set — only decay/leak, no firing
            tick(node_ptr, count, arena.edges.ptr(), &mut arena.edges,
                 active, *tick_n, neuro, &arena.region_index,
                 buf_remove, buf_fired, buf_wake, &mut sleep_stats);
            if sleep_ticks >= cfg().sleep_ticks() { break; }
        }
    }

    active.clear();

    // Compact the edge arena — reclaim dead space from pruning + growth
    arena.edges.compact(node_ptr, count);

    *neuro = Neuromodulators::new();
    println!("[sleep] consolidation complete — {} ticks, {} sequences replayed",
             sleep_ticks, order.len().min((sleep_ticks / (cfg().sleep_up_state_ticks() + cfg().sleep_down_state_ticks())) as usize + 1));
}

// ── Diagnostics ──────────────────────────────────────────────────────

unsafe fn build_diag(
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
        soma_min,
        soma_max,
        soma_p90,
        soma_mean_active,
        region_stats,
    }
}

// ── Context (what the brain is "thinking about") ──────────────────────

unsafe fn build_context(node_ptr: *mut Node, node_count: usize,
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
unsafe fn build_graph(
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

// ── Speech generation — spreading activation + stochastic sampling ────
//
// Biological basis (Dell 1986 / Levelt 1999):
//   1. Spreading activation: active nodes propagate excitation outward
//      through positive-weight soma edges, attenuating with each hop.
//      After N hops a graded activation landscape covers reachable nodes.
//   2. Stochastic selection: draw the next trigram by sampling from the
//      activation-weighted probability distribution (not argmax).
//      Higher activation = higher probability; lower-activation candidates
//      are still occasionally sampled — this produces natural speech errors
//      and novel combinations, not robotic repetition.
//   3. Context feedback: the selected node's activation is added back into
//      the landscape (recurrent connections in Broca/Wernicke), shifting
//      probabilities for the next selection toward locally coherent continuations.
//
// Temperature (SPEAK_TEMP): low → more deterministic; high → more exploratory.
// Spread hops (SPEAK_HOPS): how far activation diffuses before sampling.
// Spread decay (SPEAK_DECAY): attenuation per hop (synaptic drive drops with distance).


/// is_trigram: text node that is NOT a word node (no "w:" prefix), has text,
/// no spaces, and is a MOD_TEXT node.  Character trigrams like "_th", "the", "he_".
#[inline]
unsafe fn is_trigram(n: &Node) -> bool {
    if n.text_len == 0 || n.modality != MOD_TEXT { return false; }
    let text = node_text(n);
    !text.starts_with("w:") && !text.contains(' ')
}

/// is_word_node: text node whose label starts with "w:" prefix (stored during
/// ingestion).  Distinguishes word-level nodes from character trigrams regardless
/// of text length.
#[inline]
unsafe fn is_word_node(n: &Node) -> bool {
    if n.modality != MOD_TEXT { return false; }
    if n.text_len < 3 { return false; } // minimum "w:" + 1 char
    n.text[0] == b'w' && n.text[1] == b':'
}

/// Hierarchical soma leak: sensory features (trigrams, audio, video)
/// leak fast, words leak at medium rate, episodes leak slowly,
/// abstractions persist longest.
/// Mirrors the rostral-caudal gradient of membrane time constants in cortex.
#[inline]
fn soma_leak_for(n: &Node) -> f32 {
    match n.modality {
        MOD_AUDIO | MOD_VIDEO => cfg().soma_leak_trigram(),   // fast sensory features
        MOD_EPISODE => cfg().soma_leak_episode(),             // episodic binding
        _ => {
            // Text: trigrams → words → episodes → abstractions
            if n.text_len == 0 { cfg().soma_leak_abstraction() }        // abstraction (no text)
            else if n.text_len >= 3 && n.text[0] == b'w' && n.text[1] == b':' {
                cfg().soma_leak_word()                                  // word node ("w:..." prefix)
            }
            else {
                let has_space = n.text[..(n.text_len as usize).min(TEXT_LEN)]
                    .iter().any(|&b| b == b' ');
                if has_space { cfg().soma_leak_episode() } else { cfg().soma_leak_trigram() }
            }
        }
    }
}

/// Spread activation from `seeds` outward through positive soma edges for
/// `hops` steps, attenuating by `decay` each hop. Returns a map
/// node_index → accumulated_activation covering the reachable frontier.
/// Spreads through both word nodes and trigrams — the hierarchy provides
/// natural semantic guidance: episodes→words→trigrams.
unsafe fn spread_activation(
    node_ptr: *mut Node, node_count: usize,
    edge_ptr: *mut Edge,
    seeds: &[(usize, f32)],
    hops: usize,
    decay: f32,
) -> HashMap<usize, f32> {
    let mut frontier: Vec<(usize, f32)> = seeds.to_vec();
    let mut landscape: HashMap<usize, f32> = HashMap::new();

    for &(i, a) in seeds {
        *landscape.entry(i).or_insert(0.0) += a;
    }

    // Cap frontier to prevent exponential blowup: with avg 82 edges/node
    // and 4 hops, uncapped frontier grows as O(82^hops) ≈ 45M entries,
    // causing multi-GB Vec allocations. Real neural activation doesn't
    // spread without attenuation — lateral inhibition limits the wavefront.
    // Keep only the top-K strongest activations each hop (competitive selection).
    const FRONTIER_CAP: usize = 2048;

    for _ in 0..hops {
        let mut next_frontier: Vec<(usize, f32)> = Vec::new();
        for (src, src_act) in &frontier {
            if *src >= node_count { continue; }
            let n = &*node_ptr.add(*src);
            let ec = n.edge_count as usize;
            let off = n.edge_offset as usize;

            let mut total_w: f32 = 0.0;
            for ei in 0..ec {
                let e = &*edge_ptr.add(off + ei);
                if edge_compartment(e.target) != 0 { continue; }
                if e.weight <= 0.0 { continue; }
                total_w += e.weight;
            }
            if total_w < 1e-9 { continue; }

            for ei in 0..ec {
                let e = &*edge_ptr.add(off + ei);
                if edge_compartment(e.target) != 0 { continue; }
                if e.weight <= 0.0 { continue; }
                let ti = edge_idx(e.target);
                if ti >= node_count { continue; }
                let tn = &*node_ptr.add(ti);
                if tn.modality != MOD_TEXT { continue; }
                if tn.text_len == 0 { continue; }
                let carried = src_act * (e.weight / total_w) * decay;
                let entry = landscape.entry(ti).or_insert(0.0);
                *entry += carried;
                next_frontier.push((ti, carried));
            }
        }
        // Competitive selection: keep strongest activations, discard the tail.
        if next_frontier.len() > FRONTIER_CAP {
            next_frontier.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
            next_frontier.truncate(FRONTIER_CAP);
        }
        frontier = next_frontier;
    }
    landscape
}

/// Bind a sequence of word-node indices into a hippocampal episode node.
/// Shared by text ingest and corollary discharge (efference copy).
/// Returns (episode_index, episode_text) if binding succeeded.
unsafe fn bind_episode(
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

/// Speech readout result: text output + node indices of chosen words
/// for corollary discharge (efference copy) back into the spiking simulation.
struct SpeakReadout {
    text: String,
    word_indices: Vec<usize>,
}

unsafe fn speak_readout(
    node_ptr: *mut Node, node_count: usize,
    edge_ptr: *mut Edge,
    active: &HashSet<usize>, tick_n: u32,
    _spike_journal: &[(usize, u32)],
) -> SpeakReadout {
    // Levelt (1999) speech production model:
    //   1. Conceptual preparation — highest-activation nodes form the intent
    //   2. Lexical selection — spreading activation finds word candidates
    //   3. Sequential unfolding — each chosen word biases the next via
    //      recurrent feedback through the same edge structure
    //
    // The brain already decided what's salient (soma values, spike journal).
    // We read out that intent by walking the graph the same way firing does.

    let empty = SpeakReadout { text: String::from("[silent]"), word_indices: Vec::new() };

    // ── Step 1: Gather intent seeds ─────────────────────────────────
    // Collect recently active nodes with high soma — episodes, abstractions,
    // and words. These are what the brain is "thinking about."
    let mut intent: Vec<(usize, f32)> = Vec::new();

    // Intent = whatever is currently depolarized. The active set IS the
    // brain's current state — trigrams, words, episodes, abstractions.
    // Spreading activation finds words from whatever is hot. If nothing
    // has positive soma, the brain has nothing to say → [silent].
    for &i in active.iter() {
        if i >= node_count { continue; }
        let n = &*node_ptr.add(i);
        if n.soma <= 0.0 { continue; }
        intent.push((i, n.soma));
    }

    if intent.is_empty() { return empty; }

    // Keep only the strongest intent seeds (top-K competitive selection,
    // like thalamic gating of prefrontal output)
    intent.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
    intent.truncate(16);

    // ── Step 2-3: Sequential word selection via spreading activation ─
    // Each step: spread from current seeds → sample one word → feed it
    // back as a new seed (recurrent loop). This is how Broca's area
    // sequences lexical items: each selection shifts the activation
    // landscape for the next.
    let max_words = cfg().max_gen_steps() as usize;
    let hops = cfg().speak_hops();
    let decay = cfg().speak_decay();
    let temp = cfg().speak_temp();
    let suppress_init = cfg().speech_suppress_init();
    let suppress_decay = cfg().speech_suppress_decay();
    let mut output: Vec<String> = Vec::new();
    let mut word_indices: Vec<usize> = Vec::new();
    // Biophysical suppression: replaces the old `used: HashSet` with
    // exponential-decay penalty mirroring AHP (after-hyperpolarization).
    // Just-spoken words are strongly suppressed but can recover if
    // activation is high enough — enabling natural repetition like
    // "very very important" while preventing pathological loops.
    let mut spoken_penalty: HashMap<usize, f32> = HashMap::new();
    let mut seeds = intent.clone();
    let mut rng_state = tick_n;

    for step in 0..max_words {
        // Decay all suppression penalties (Ca²⁺ clearance analog)
        spoken_penalty.values_mut().for_each(|p| *p *= suppress_decay);
        spoken_penalty.retain(|_, p| *p > 0.01);

        // Spread activation from current seeds
        let landscape = spread_activation(
            node_ptr, node_count, edge_ptr,
            &seeds, hops, decay,
        );

        // Filter to word-node candidates, applying AHP-like suppression
        let mut candidates: Vec<(usize, f32)> = Vec::new();
        for (&idx, &act) in landscape.iter() {
            if act <= 0.0 || idx >= node_count { continue; }
            let n = &*node_ptr.add(idx);
            if !is_word_node(n) { continue; }
            // Apply refractory-like penalty instead of hard exclusion
            let penalty = spoken_penalty.get(&idx).copied().unwrap_or(0.0);
            let effective_act = act * (1.0 - penalty);
            if effective_act <= 0.0 { continue; }
            candidates.push((idx, effective_act));
        }

        if candidates.is_empty() { break; }

        // Stochastic selection (Gumbel-max ≈ softmax sampling)
        rng_state = rng_state.wrapping_add(step as u32 + 1);
        let chosen_idx = match gumbel_sample(&candidates, temp, rng_state) {
            Some(idx) => idx,
            None => break,
        };

        // AHP-like suppression on the just-spoken word
        spoken_penalty.insert(chosen_idx, suppress_init);
        let n = &*node_ptr.add(chosen_idx);
        let t = node_text(n);
        let w = if t.starts_with("w:") { &t[2..] } else { &t };
        if w.is_empty() { continue; }
        output.push(w.to_string());
        word_indices.push(chosen_idx);

        // Recurrent feedback: the chosen word becomes a seed for the
        // next step, blended with decaying prior intent. This is the
        // Broca→Wernicke→Broca loop — you hear what you're about to
        // say, and it shapes what comes next.
        let chosen_act = landscape.get(&chosen_idx).copied().unwrap_or(1.0);
        seeds.iter_mut().for_each(|(_, a)| *a *= 0.7); // prior intent decays
        seeds.push((chosen_idx, chosen_act));
        // Prune weak seeds to keep the recurrent loop focused
        seeds.retain(|&(_, a)| a > 0.01);
    }

    if output.is_empty() { return empty; }

    SpeakReadout {
        text: output.join(" "),
        word_indices,
    }
}

/// Speak: generate text + optionally collect cross-modal activations.
/// When ENABLE_AUDIO/ENABLE_VIDEO are off, audio/video fields are empty.
unsafe fn speak_full(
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


// ── HTTP types ────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct InputPayload {
    #[serde(alias = "text")]
    sentence: String,
}

// Internal channel message: can carry any modality
enum SensoryInput {
    Text(InputPayload),
    MediaFrame(media::SensoryFrame),
}

#[derive(Serialize, Clone)]
struct ContextEntry { text: String, recency: u32 }

#[derive(Serialize)]
struct ContextOutput { context: Vec<ContextEntry>, active_count: usize, node_count: usize }

/// Full multimodal readout — text response + cross-modal activations.
/// Returned by `/speak` so the UI can show the brain's internal recall:
/// which audio/video memories lit up through learned cross-modal edges.
#[derive(Serialize, Clone, Default)]
struct SpeakOutput {
    text: String,
    /// Top active audio nodes: (label, soma)
    audio_nodes: Vec<(String, f32)>,
    /// Top active video nodes: (label, soma)
    video_nodes: Vec<(String, f32)>,
    /// Mean audio activation (0..1)
    audio_energy: f32,
    /// Mean video activation (0..1)
    video_energy: f32,
    /// Structured recall moments: [{source, timestamp_s, modality, activation}]
    /// Parsed from labels like "~aud:12.4s@kaqFzbe0D3A"
    recalls: Vec<RecallMoment>,
    /// Node indices of spoken words (for corollary discharge / efference copy).
    /// Not serialized to HTTP — internal use only by the physics loop.
    #[serde(skip)]
    word_indices: Vec<usize>,
}

#[derive(Serialize, Clone)]
struct RecallMoment {
    source: String,       // file stem e.g. "kaqFzbe0D3A"
    timestamp_s: f32,     // seconds into the source
    modality: String,     // "audio" or "video"
    activation: f32,      // soma value
}

/// Graph visualization response — top-N active nodes with their mutual edges.
/// Returned by `/api/graph` for 3D cluster visualization.
#[derive(Serialize, Clone, Default)]
struct GraphResponse {
    nodes: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
}

#[derive(Serialize, Clone)]
struct GraphNode {
    id: usize,
    label: String,
    soma: f32,
    region: u32,
    x: f32,  // first embedding dim
    y: f32,  // second embedding dim
    z: f32,  // third embedding dim
}

#[derive(Serialize, Clone)]
struct GraphEdge {
    source: usize,
    target: usize,
    weight: f32,
}

/// Spike raster data — recent spike events for time×neuron visualization.
/// Each entry: (tick, node_id, modality).
#[derive(Serialize, Clone, Default)]
struct RasterResponse {
    spikes: Vec<(u32, usize, u8)>,  // (tick, node_index, modality)
}


struct Shared {
    context: Vec<ContextEntry>,
    active_count: usize,
    node_count: usize,
    diag: DiagSnapshot,
    graph: GraphResponse,
    raster: RasterResponse,
}

/// Live sensory preview — what the brain is currently processing.
/// Updated from the physics thread on every consumed media frame / text input.
#[derive(Clone, Default, Serialize)]
struct SensoryPreview {
    /// Latest mel-spectrogram (64 bins), if audio was present.
    mel: Vec<f32>,
    /// Current subtitle or book sentence.
    text: String,
    /// Media timestamp in ms.
    timestamp_ms: u64,
    /// True while a media pipeline is running.
    media_active: bool,
    /// Path to the currently-playing media file (for streaming).
    #[serde(skip)]
    media_path: String,
    /// Latest raw RGB24 frame (VIDEO_W × VIDEO_H × 3). Not serialized.
    #[serde(skip)]
    frame_rgb: Vec<u8>,
    /// Incremented each time a new video starts (lets JS detect video changes).
    media_generation: u64,
    /// Source stem of the currently-playing video (for filtering stale frames).
    #[serde(skip)]
    expected_source: String,
}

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
    let app = Router::new()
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
        }));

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
        let mut last_diag: u32 = 0;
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
        let mut buf_evict: Vec<(usize, f32)> = Vec::with_capacity(cfg().active_cap());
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
            // Dynamic active cap: ~2% of live nodes, min 8192, max 200_000
            let dyn_cap = (arena.count / 50).clamp(cfg().active_cap(), 200_000);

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
            // Dwell gate: wait at least 20 ticks between sentence
            // ingestions so the brain has time to process each one
            // (STDP, WTA competition, recurrent settling). Without
            // this, sentences pile up 1-per-tick with no time to form
            // associations — like reading a page in one glance.
            //
            // Bypass when idle: if no neurons are active, there are no
            // ongoing dynamics to protect — consume immediately. This
            // prevents the brain from starving its own input channel
            // when activity collapses (e.g. after a chat burst that
            // overwhelms the recurrent base and leaves active empty).
            let dwell_ok = active.is_empty()
                || tick_n.wrapping_sub(last_input_tick) >= 20;
            if dwell_ok {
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
                            if let Some(pi) = prev_tri {
                                add_edge(node_ptr, node_count, &mut arena.edges, pi, idx, 0.10, 0);
                                add_edge(node_ptr, node_count, &mut arena.edges, idx, pi, 0.033, 1);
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
                            for &ti in &word_tri_indices {
                                add_edge(node_ptr, node_count, &mut arena.edges, ti, w_idx, 0.12, 0);
                                // Word → trigram (dendrite): word primes its trigrams
                                add_edge(node_ptr, node_count, &mut arena.edges, w_idx, ti, 0.08, 1);
                            }

                            // Sequential word edges (between consecutive words)
                            if let Some(pw) = prev_word_idx {
                                add_edge(node_ptr, node_count, &mut arena.edges, pw, w_idx, 0.12, 0);
                                add_edge(node_ptr, node_count, &mut arena.edges, w_idx, pw, 0.048, 1);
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
            } // end dwell gate

            // ── Idle (no active neurons) ─────────────────────────────
            if active.is_empty() {
                // Advance tick even during idle — the biological clock
                // never stops. Without this, the dwell gate (which
                // compares tick_n vs last_input_tick) can jam shut: if
                // all neurons decay within 20 ticks of input, tick_n
                // freezes and the gate never opens again. This is why
                // chat killed the brain — short input → fast decay →
                // tick frozen → dwell gate locked → channel starved.
                tick_n = tick_n.wrapping_add(1);
                shared_tick_phys.store(tick_n, Ordering::Relaxed);

                // Spontaneous mEPSPs: kick random neurons even during idle.
                // This must live HERE (not inside tick()) because tick()
                // is only called when active is non-empty. Without this,
                // the brain goes completely silent between inputs — which
                // real cortex never does.
                unsafe {
                    let node_ptr = arena.node_ptr();
                    let spont_n = ((arena.count as f32) * cfg().spontaneous_rate()) as usize;
                    let eps = cfg().active_epsilon();
                    let base_kick = cfg().noise_amp() * (1.0 + neuro.acetylcholine);
                    for _ in 0..spont_n {
                        let i = rand_usize(arena.count);
                        let n = &mut *node_ptr.add(i);
                        if n.refractory > 0 { continue; }
                        n.soma += rand_f32() * base_kick;
                        if n.soma > eps {
                            active.insert(i);
                        }
                    }
                }

                // Handle speak requests during idle — graph walk doesn't
                // need physics, just current edge structure.
                if let Ok(resp_tx) = speak_rx.try_recv() {
                    eprintln!("[phys] speak start (idle) tick={tick_n} active={}", active.len());
                    let node_ptr = arena.node_ptr();
                    let node_count = arena.count;
                    let edge_ptr = arena.edges.ptr();
                    let active_ref = &active;
                    let journal_ref = &spike_journal;
                    let output = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        unsafe { speak_full(node_ptr, node_count, edge_ptr, active_ref, tick_n, journal_ref) }
                    })).unwrap_or_else(|e| {
                        eprintln!("[phys] speak PANICKED (idle): {:?}", e.downcast_ref::<&str>().copied()
                            .or_else(|| e.downcast_ref::<String>().map(|s| s.as_str())));
                        SpeakOutput::default()
                    });

                    // ── Corollary discharge (efference copy) ────────────
                    // Re-inject spoken words into the spiking simulation as
                    // if the brain heard itself speak. Attenuated to ~40% of
                    // external input (matching ~6dB suppression measured in
                    // human auditory cortex during self-produced speech).
                    if !output.word_indices.is_empty() {
                        let eff_soma = cfg().input_strength() * cfg().efference_atten();
                        let eff_dend = cfg().efference_dend();
                        let node_ptr = arena.node_ptr();
                        let node_count = arena.count;
                        let mut prev_spoken: Option<usize> = None;

                        for &wi in &output.word_indices {
                            if wi >= node_count { continue; }
                            unsafe {
                                let n = &mut *node_ptr.add(wi);
                                n.soma += eff_soma;
                                n.dendrite += eff_dend;
                                active.insert(wi);

                                // Activate constituent trigrams (sub-lexical
                                // efference copy — motor→sensory reafference)
                                let ec = n.edge_count as usize;
                                let off = n.edge_offset as usize;
                                let edge_ptr = arena.edges.ptr();
                                for ei in 0..ec {
                                    let e = &*edge_ptr.add(off + ei);
                                    if edge_compartment(e.target) != 1 { continue; } // dendrite edges = word→trigram
                                    let ti = edge_idx(e.target);
                                    if ti >= node_count { continue; }
                                    let tn = &mut *node_ptr.add(ti);
                                    if tn.modality != MOD_TEXT { continue; }
                                    tn.soma += eff_soma * 0.5; // trigrams get weaker copy
                                    active.insert(ti);
                                }

                                // Sequential word→word edges (teaches the brain
                                // its own word-ordering patterns via STDP)
                                if let Some(pw) = prev_spoken {
                                    add_edge(node_ptr, node_count, &mut arena.edges, pw, wi, 0.12, 0);
                                    add_edge(node_ptr, node_count, &mut arena.edges, wi, pw, 0.048, 1);
                                }
                            }
                            prev_spoken = Some(wi);
                        }

                        // Episode binding for own speech (episodic memory of
                        // what the brain said, not just what it heard)
                        let ep_label = output.text.clone();
                        if let Some(ep_idx) = unsafe { bind_episode(
                            &mut arena, &mut active, &output.word_indices,
                            &ep_label, tick_n, prev_episode, 0.2,
                        ) } {
                            prev_episode = Some(ep_idx);
                        }

                        eprintln!("[phys] efference copy: {} words re-injected", output.word_indices.len());
                    }

                    eprintln!("[phys] speak done (idle)");
                    let _ = resp_tx.send(output);
                }
                if tick_n.wrapping_sub(last_diag) >= 50 {
                    last_diag = tick_n;
                    let mut diag = unsafe { build_diag(
                        arena.node_ptr(), arena.count, arena.edges.ptr(), arena.edges.used,
                        &active, tick_n,
                        sentences_ingested, words_ingested,
                        arena.feature_index.len(), rx.len(), &neuro, false,
                        &arena.region_index,
                    ) };
                    diag.sleep_pressure = sleep_pressure;
                    let mut g = shared_phys.lock().unwrap_or_else(|e| e.into_inner());
                    g.diag = diag;
                    g.node_count = arena.count;
                    g.active_count = 0;
                }

                // If spontaneous kicks woke neurons, skip sleep and start ticking.
                if !active.is_empty() { continue; }

                std::thread::sleep(Duration::from_millis(1));
                continue;
            }

            // ── Advance tick ─────────────────────────────────────────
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
            // Gated by thalamocortical arousal: re-entrant strength decays
            // exponentially with time since last sensory input. Without
            // sensory drive the thalamus reduces cortical re-entrant gain,
            // letting activity die down naturally. This prevents the
            // re-entrant loop from acting as a perpetual energy pump that
            // sustains pathological attractor states indefinitely.
            //
            // Half-life matched to episode soma leak (~990 ticks): the
            // brain can "think" for roughly as long as an episode persists,
            // then re-entrant energy fades and the active set can settle.
            if tick_n % cfg().reentrant_interval() == 0 {
                let ticks_since_input = tick_n.saturating_sub(last_input_tick) as f32;
                let arousal = (-ticks_since_input * 0.0007).exp(); // half-life ≈ 990 ticks
                let gated_strength = cfg().reentrant_strength() * arousal;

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
            // Output is built from the spike journal — word nodes that
            // actually fired via the physics. Falls back to graph walk
            // only when the journal is too sparse.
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

                // ── Corollary discharge (efference copy) ────────────
                if !output.word_indices.is_empty() {
                    let eff_soma = cfg().input_strength() * cfg().efference_atten();
                    let eff_dend = cfg().efference_dend();
                    let node_ptr = arena.node_ptr();
                    let node_count = arena.count;
                    let mut prev_spoken: Option<usize> = None;

                    for &wi in &output.word_indices {
                        if wi >= node_count { continue; }
                        unsafe {
                            let n = &mut *node_ptr.add(wi);
                            n.soma += eff_soma;
                            n.dendrite += eff_dend;
                            active.insert(wi);

                            // Sub-lexical efference copy (trigram reafference)
                            let ec = n.edge_count as usize;
                            let off = n.edge_offset as usize;
                            let edge_ptr = arena.edges.ptr();
                            for ei in 0..ec {
                                let e = &*edge_ptr.add(off + ei);
                                if edge_compartment(e.target) != 1 { continue; }
                                let ti = edge_idx(e.target);
                                if ti >= node_count { continue; }
                                let tn = &mut *node_ptr.add(ti);
                                if tn.modality != MOD_TEXT { continue; }
                                tn.soma += eff_soma * 0.5;
                                active.insert(ti);
                            }

                            // Sequential word→word edges
                            if let Some(pw) = prev_spoken {
                                add_edge(node_ptr, node_count, &mut arena.edges, pw, wi, 0.12, 0);
                                add_edge(node_ptr, node_count, &mut arena.edges, wi, pw, 0.048, 1);
                            }
                        }
                        prev_spoken = Some(wi);
                    }

                    // Episode binding for own speech
                    let ep_label = output.text.clone();
                    if let Some(ep_idx) = unsafe { bind_episode(
                        &mut arena, &mut active, &output.word_indices,
                        &ep_label, tick_n, prev_episode, 0.2,
                    ) } {
                        prev_episode = Some(ep_idx);
                    }

                    eprintln!("[phys] efference copy: {} words re-injected", output.word_indices.len());
                }

                eprintln!("[phys] speak done (active)");
                let _ = resp_tx.send(output);
            }

            // ── Evict if active set too large ────────────────────────
            if active.len() > dyn_cap {
                let node_ptr = arena.node_ptr();
                buf_evict.clear();
                buf_evict.extend(active.iter().map(|&i| {
                    let n = unsafe { &*node_ptr.add(i) };
                    (i, n.soma.abs() + n.dendrite.abs())
                }));
                buf_evict.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
                // Reset evicted nodes fully — no ghost charge or phantom refractory
                for &(i, _) in &buf_evict[dyn_cap..] {
                    let n = unsafe { &mut *node_ptr.add(i) };
                    n.soma = 0.0;
                    n.dendrite = 0.0;
                    n.refractory = 0;
                }
                buf_evict.truncate(dyn_cap);
                active = buf_evict.iter().map(|&(i, _)| i).collect();
            }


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

                // ── Periodic diagnostic log ──────────────────────────
                // Sample every LOG_INTERVAL ticks — the brain's "EEG trace"
                if tick_n.wrapping_sub(last_log_tick) >= cfg().log_interval() {
                    diag.window = window_stats.clone();
                    let entry = DiagLogger::entry_from_diag(&diag, "sample", None);
                    diag_logger.write(&entry);
                    window_stats.reset();
                    last_log_tick = tick_n;
                }

                *shared_phys.lock().unwrap_or_else(|e| e.into_inner()) = Shared {
                    context: ctx,
                    active_count: active.len(),
                    node_count: arena.count,
                    diag,
                    graph: unsafe { build_graph(
                        arena.node_ptr(), arena.count, arena.edges.ptr(), &active, 50
                    ) },
                    raster: RasterResponse { spikes: raster_buffer.clone() },
                };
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
