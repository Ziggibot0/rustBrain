// ── Arena — memory-mapped brain + edge storage ───────────────────────

use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io;
use std::mem::size_of;
use memmap2::MmapMut;

use crate::config::*;
use crate::constants::*;
use crate::types::*;
use crate::util::*;

// FILE_SIZE and EDGE_FILE_SIZE depend on struct sizes.
pub(crate) const FILE_SIZE: usize = HEADER_SIZE + NODE_CAP * size_of::<Node>();
pub(crate) const EDGE_FILE_SIZE: usize = EDGE_HEADER_SIZE + EDGE_ARENA_CAP * size_of::<Edge>();

// ── Data structures ──────────────────────────────────────────────────
// One node type. One edge type. That's it.
// Edge.target bit 31 = compartment (0=soma, 1=dendrite), bits 0-30 = node index.
// ── Edge arena ────────────────────────────────────────────────────────

// ── T1.2: active eligibility-trace bookkeeping (design doc §3.2) ─────
//
// Trace decay and DA-reinforcement must be O(active traces), never an
// O(500M-slot) arena sweep per tick (tick budget ~1ms). Traces are only
// ever SET by the LTP phase (add_edge with non-zero trace_delta), so the
// set of edges with a live trace is exactly the set bumped within the
// decay tail: bounded by (LTP bumps/tick ≤ ltp_fired_cap × ltp_sample_cap)
// × (decay-tail ticks) — and in practice by active-set/column dynamics,
// orders of magnitude below the arena.
//
// Keys are (owner node index, slot within the node's edge block). Slot
// indices are stable across every arena move that happens between
// rebuilds:
//   - add_edge block growth copies a node's edges wholesale in order →
//     slot i stays slot i (the appended edge lands at the next slot).
//   - EdgeArena::compact() (sleep) likewise copies each node's block
//     wholesale in order → slots preserved.
// The only slot-shuffling path is SHY pruning in sleep_cycle (in-block
// compaction via a write pointer), which rebuilds the set right after
// pruning (O(edges), once per sleep — sleep already walks every edge).
#[derive(Default)]
pub(crate) struct TraceSet {
    /// Active trace locations, compact vec for cache-friendly per-tick
    /// iteration by the decay/reinforcement phase.
    pub(crate) keys: Vec<(u32, u32)>,
    /// Membership index for O(1) dedup on bump — must mirror `keys`.
    pub(crate) seen: HashSet<(u32, u32)>,
}

impl TraceSet {
    pub(crate) fn new() -> Self { Self::default() }

    /// Record a bumped edge (called by add_edge whenever trace_delta ≠ 0).
    #[inline]
    pub(crate) fn insert(&mut self, owner: u32, slot: u32) {
        if self.seen.insert((owner, slot)) {
            self.keys.push((owner, slot));
        }
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool { self.keys.is_empty() }

    pub(crate) fn clear(&mut self) {
        self.keys.clear();
        self.seen.clear();
    }

    /// Drop all entries past the first `keep` (the decay loop compacts
    /// dead keys in place) and re-sync the dedup index.
    pub(crate) fn truncate(&mut self, keep: usize) {
        self.keys.truncate(keep);
        self.seen.clear();
        self.seen.extend(self.keys.iter().copied());
    }

    /// Rebuild from the arena after any slot-shuffling operation (SHY
    /// pruning). O(total edges) — acceptable once per sleep cycle.
    pub(crate) unsafe fn rebuild(&mut self, node_ptr: *mut Node, count: usize, edge_ptr: *mut Edge) {
        self.clear();
        for ni in 0..count {
            let n = &*node_ptr.add(ni);
            let ec = n.edge_count as usize;
            let off = n.edge_offset as usize;
            for ei in 0..ec {
                if (*edge_ptr.add(off + ei)).eligibility != 0.0 {
                    self.insert(ni as u32, ei as u32);
                }
            }
        }
    }
}

pub(crate) struct EdgeArena {
    pub(crate) mmap: MmapMut,
    pub(crate) used: usize,
    /// T1.2: edges with a live (nonzero) eligibility trace. Decay and
    /// reinforcement iterate THIS set, never the arena. See TraceSet.
    pub(crate) traces: TraceSet,
}

impl EdgeArena {
    pub(crate) fn open(path: &str) -> io::Result<Self> {
        let f = OpenOptions::new().read(true).write(true).create(true).open(path)?;
        f.set_len(EDGE_FILE_SIZE as u64)?;
        let mmap = unsafe { MmapMut::map_mut(&f)? };
        let hdr = unsafe { &*(mmap.as_ptr() as *const EdgeHeader) };
        let used = if hdr.magic == EDGE_MAGIC {
            (hdr.used as usize).min(EDGE_ARENA_CAP)
        } else {
            0
        };
        let mut ea = Self { mmap, used, traces: TraceSet::new() };
        if used == 0 { ea.flush_header(); }
        println!("[brain] edge arena: {} slots used ({:.2} GB virtual)",
            used, EDGE_FILE_SIZE as f64 / 1e9);
        Ok(ea)
    }

    pub(crate) fn ptr(&self) -> *mut Edge {
        unsafe { (self.mmap.as_ptr() as *mut u8).add(EDGE_HEADER_SIZE) as *mut Edge }
    }

    pub(crate) fn flush_header(&mut self) {
        let h = unsafe { &mut *(self.mmap.as_mut_ptr() as *mut EdgeHeader) };
        h.magic = EDGE_MAGIC;
        h.used = self.used as u64;
    }

    /// Allocate `cap` consecutive slots; returns the starting offset.
    /// Returns u32::MAX if the arena is full (caller must handle).
    pub(crate) fn alloc(&mut self, cap: u16) -> u32 {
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
    pub(crate) unsafe fn compact(&mut self, node_ptr: *mut Node, count: usize) {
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

// ── Arena ─────────────────────────────────────────────────────────────

pub(crate) struct Arena {
    pub(crate) mmap: MmapMut,
    pub(crate) edges: EdgeArena,
    pub(crate) count: usize,
    pub(crate) feature_index: HashMap<u64, usize>,
    pub(crate) region_index: Vec<Vec<usize>>,
}

impl Arena {
    pub(crate) fn open(node_path: &str, edge_path: &str) -> io::Result<Self> {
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

    pub(crate) fn node_ptr(&self) -> *mut Node {
        unsafe { (self.mmap.as_ptr() as *mut u8).add(HEADER_SIZE) as *mut Node }
    }

    pub(crate) fn flush_count(&mut self) {
        let h = unsafe { &mut *(self.mmap.as_mut_ptr() as *mut BrainHeader) };
        h.magic = BRAIN_MAGIC;
        h.node_count = self.count as u64;
    }

    pub(crate) fn flush(&mut self, tick: u64, neuro: &Neuromodulators) {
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

    pub(crate) fn alloc(&mut self, pos: [f32; DIM], text: &str, key: u64, modality: u8) -> usize {
        if self.count >= NODE_CAP { return self.count - 1; }
        let idx = self.count;
        self.count += 1;
        let mut pos = pos;
        normalize_embedding(&mut pos);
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

/// Returns `true` if a new edge was created, `false` if an existing edge was found/updated.
/// When `accumulate` is false and the edge already exists, the weight is left unchanged
/// (structural wiring: ensure connectivity without inflating weights).
/// When `accumulate` is true, the weight delta `w` is added to the existing weight
/// (plasticity: STDP learning should modify synaptic strength).
///
/// `trace_delta` implements the three-factor rule (T1.2): when non-zero, the edge's
/// eligibility trace is bumped by `trace_delta` (capped at `trace_cap`). The LTP uses
/// this to mark co-fired synapses WITHOUT touching the weight — the weight change is
/// deferred to the DA-reinforcement phase (Δw = M(t) · e). Structural wiring passes 0.0.
pub(crate) unsafe fn add_edge(
    node_ptr: *mut Node, node_count: usize,
    edges: &mut EdgeArena,
    from: usize, to: usize, w: f32, trace_delta: f32, compartment: u8,
    accumulate: bool,
) -> bool {
    if from == to || from >= node_count || to >= node_count { return false; }
    let n = &mut *node_ptr.add(from);
    let ep = edges.ptr();
    let off = n.edge_offset as usize;
    let ec = n.edge_count as usize;

    let encoded = edge_encode(to, compartment);

    // Check for existing edge
    for i in 0..ec {
        let e = &mut *ep.add(off + i);
        if edge_idx(e.target) == to {
            // Apply the weight delta only when there is one: the T1.2 LTP
            // path passes w = 0.0 (tag-only — the weight change is deferred
            // to the DA-reinforcement phase, design doc §3.2). Re-saturating
            // an unchanged weight would compress it (tanh(tanh(w)) < tanh(w)
            // for w > 0), drifting weights toward zero on every tag.
            if accumulate && w != 0.0 {
                e.weight = saturate_weight(e.weight + w, cfg().weight_cap());
            }
            // Three-factor rule: bump the eligibility trace (NE-gated upstream).
            if trace_delta != 0.0 {
                e.eligibility = (e.eligibility + trace_delta).min(cfg().trace_cap());
                // T1.2: record the bumped edge in the active-trace set so the
                // per-tick decay/reinforcement phase finds it in O(1) — decay
                // must never sweep the arena (design doc §3.2).
                edges.traces.insert(from as u32, i as u32);
            }
            return false; // compartment is permanent (axon pathfinding)
        }
    }

    // Room in current block?
    if ec < n.edge_cap as usize {
        *ep.add(off + ec) = Edge { target: encoded, weight: saturate_weight(w, WEIGHT_CAP), eligibility: trace_delta };
        if trace_delta != 0.0 {
            edges.traces.insert(from as u32, ec as u32);
        }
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
            *ep.add(off + weakest) = Edge { target: encoded, weight: saturate_weight(w, WEIGHT_CAP), eligibility: trace_delta };
            if trace_delta != 0.0 {
                edges.traces.insert(from as u32, weakest as u32);
            }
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
    *ep.add(new_off as usize + old_ec) = Edge { target: encoded, weight: saturate_weight(w, WEIGHT_CAP), eligibility: trace_delta };
    if trace_delta != 0.0 {
        // Slot indices survive the block move (wholesale in-order copy) —
        // the TraceSet keys recorded earlier for this node stay valid.
        edges.traces.insert(from as u32, old_ec as u32);
    }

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

pub(crate) unsafe fn region_sample(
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
    let base_weight = cfg().initial_weight();
    for _ in 0..samples {
        let c = if column.len() >= 8 {
            column[rand_usize(column.len())]
        } else {
            rand_usize(node_count)
        };
        if c == idx || c >= node_count { continue; }
        if (*node_ptr.add(c)).modality != my_modality { continue; }
        let sim = cosine(&(*node_ptr.add(idx)).pos, &(*node_ptr.add(c)).pos);
        if sim <= 0.0 { continue; }

        let w = base_weight * sim;
        add_edge(node_ptr, node_count, edges, idx, c, w, 0.0, 1, false);
        add_edge(node_ptr, node_count, edges, c, idx, w, 0.0, 1, false);
    }
}

// ── T1.5 measurement: edge readout ────────────────────────────────────
// Read-only introspection of one word node's outgoing edges, backing the
// /api/edges harness route. Pure read: no node or edge is created or
// modified, no physics state touched. Ranks the (optional) target word
// among the owner's outgoing edges by weight (descending) so a probe can
// ask "does the weight structure know what followed this word?" without
// driving any dynamics.

/// Trim a query word exactly like the ingest path trims ingested words
/// (main.rs input handling): keep alphanumerics and apostrophes.
fn trim_query_word(w: &str) -> &str {
    w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
}

pub(crate) unsafe fn edge_readout(
    node_ptr: *mut Node,
    count: usize,
    edge_ptr: *mut Edge,
    feature_index: &HashMap<u64, usize>,
    word: &str,
    target: Option<&str>,
    top_k: usize,
) -> serde_json::Value {
    let word = trim_query_word(word);
    let key = hash64(format!("w:{}", word.to_lowercase()).as_bytes());
    // Same dual lookup as the target: prefer "w:" word node, fall back to
    // bare-text nodes (legacy arena contents).
    let idx = match feature_index.get(&key) {
        Some(&i) if i < count => i,
        _ => match feature_index.get(&hash64(word.to_lowercase().as_bytes())) {
            Some(&i) if i < count => i,
            _ => {
                return serde_json::json!({
                    "status": "ok", "word": word, "found": false, "node_idx": null,
                    "n_edges": 0, "top": [],
                    "stats": {"max": 0.0, "mean": 0.0, "min": 0.0, "n_positive": 0},
                    "target": null,
                });
            }
        }
    };
    let n = &*node_ptr.add(idx);
    let off = n.edge_offset as usize;
    let ec = n.edge_count as usize;

    // (weight, target_idx, compartment, eligibility) per outgoing edge
    let mut entries: Vec<(f32, usize, u8, f32)> = Vec::with_capacity(ec);
    for i in 0..ec {
        let e = &*edge_ptr.add(off + i);
        entries.push((e.weight, edge_idx(e.target), edge_compartment(e.target), e.eligibility));
    }
    entries.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    let (max_w, min_w, mean_w, n_pos) = if ec > 0 {
        let mut mx = f32::NEG_INFINITY;
        let mut mn = f32::INFINITY;
        let mut sum = 0.0f64;
        let mut pos = 0usize;
        for &(w, _, _, _) in &entries {
            if w.is_finite() {
                mx = mx.max(w);
                mn = mn.min(w);
                sum += w as f64;
                if w > 0.0 { pos += 1; }
            }
        }
        (mx, mn, (sum / ec as f64) as f32, pos)
    } else {
        (0.0, 0.0, 0.0, 0)
    };

    let node_text = |i: usize| -> String {
        if i >= count { return String::new(); }
        let t = &*node_ptr.add(i);
        String::from_utf8_lossy(&t.text[..(t.text_len as usize).min(TEXT_LEN)]).into_owned()
    };

    let top: Vec<serde_json::Value> = entries.iter().take(top_k).map(|&(w, ti, comp, el)| {
        serde_json::json!({
            "target": node_text(ti), "target_idx": ti,
            "weight": w, "compartment": comp, "eligibility": el,
        })
    }).collect();

    let target_out = target.and_then(|t| {
        let t = trim_query_word(t);
        let tkey = hash64(format!("w:{}", t.to_lowercase()).as_bytes());
        // Prefer the "w:" word node; fall back to a bare-text node (the arena
        // also contains legacy/older nodes whose text is the bare word).
        let tidx = match feature_index.get(&tkey) {
            Some(&i) => i,
            None => *feature_index.get(&hash64(t.to_lowercase().as_bytes()))?,
        };
        // Rank among ALL outgoing edges (both compartments), weight desc.
        // Not-in-list -> found=false, rank = n_edges + 1.
        let (rank, weight, el, comp, found) =
            match entries.iter().position(|&(_, ti, _, _)| ti == tidx) {
                Some(p) => (p + 1, entries[p].0, entries[p].3, entries[p].2, true),
                None => (ec + 1, 0.0, 0.0, 255, false),
            };
        Some(serde_json::json!({
            "word": t, "found": found, "rank": rank, "n_edges": ec,
            "weight": weight, "eligibility": el, "compartment": comp,
        }))
    });

    serde_json::json!({
        "status": "ok", "word": word, "found": true, "node_idx": idx,
        "n_edges": ec, "top": top,
        "stats": {"max": max_w, "mean": mean_w, "min": min_w, "n_positive": n_pos},
        "target": target_out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{BrainConfig, CFG};

    /// T1.5 edge readout: ranks the target among the owner's outgoing edges
    /// by weight, reports stats, and handles missing words/edges honestly.
    /// Pure read — the arena contents are unchanged by the call.
    #[test]
    fn edge_readout_ranks_target_and_is_read_only() {
        let _ = CFG.get_or_init(BrainConfig::new);
        let dir = std::env::temp_dir()
            .join(format!("rustbrain_edge_readout_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut arena = Arena::open(
            dir.join("brain.bin").to_str().unwrap(),
            dir.join("edges.bin").to_str().unwrap(),
        ).unwrap();

        let (alpha, beta, gamma, delta) = unsafe {
            let a = arena.alloc(text_to_pos("alpha"), "w:alpha", hash64(b"w:alpha"), MOD_TEXT);
            let b = arena.alloc(text_to_pos("beta"), "w:beta", hash64(b"w:beta"), MOD_TEXT);
            let g = arena.alloc(text_to_pos("gamma"), "w:gamma", hash64(b"w:gamma"), MOD_TEXT);
            let d = arena.alloc(text_to_pos("delta"), "w:delta", hash64(b"w:delta"), MOD_TEXT);
            // alpha -> beta strong successor; alpha -> gamma weak; delta unwired
            add_edge(arena.node_ptr(), arena.count, &mut arena.edges, a, b, 0.5, 0.0, 0, false);
            add_edge(arena.node_ptr(), arena.count, &mut arena.edges, a, g, 0.01, 0.0, 0, false);
            (a, b, g, d)
        };

        // Strong successor ranks 1
        let v = unsafe {
            edge_readout(arena.node_ptr(), arena.count, arena.edges.ptr(),
                         &arena.feature_index, "alpha", Some("beta"), 10)
        };
        assert_eq!(v["found"], true);
        assert_eq!(v["n_edges"], 2);
        assert_eq!(v["target"]["found"], true);
        assert_eq!(v["target"]["rank"], 1);
        // Stored weight goes through saturate_weight: tanh(0.5, cap=1.0)
        let expected_w = (0.5f32).tanh();
        assert!((v["target"]["weight"].as_f64().unwrap() as f32 - expected_w).abs() < 1e-6);
        assert_eq!(v["top"][0]["target"], "w:beta");
        assert_eq!(v["stats"]["n_positive"], 2);
        assert!((v["stats"]["max"].as_f64().unwrap() as f32 - expected_w).abs() < 1e-6);

        // Weak successor ranks 2
        let v2 = unsafe {
            edge_readout(arena.node_ptr(), arena.count, arena.edges.ptr(),
                         &arena.feature_index, "alpha", Some("gamma"), 10)
        };
        assert_eq!(v2["target"]["found"], true);
        assert_eq!(v2["target"]["rank"], 2);

        // Known word, no edge from alpha -> found=false, rank = n+1
        let v3 = unsafe {
            edge_readout(arena.node_ptr(), arena.count, arena.edges.ptr(),
                         &arena.feature_index, "alpha", Some("delta"), 10)
        };
        assert_eq!(v3["target"]["found"], false);
        assert_eq!(v3["target"]["rank"], 3);

        // Unknown word -> found=false
        let v4 = unsafe {
            edge_readout(arena.node_ptr(), arena.count, arena.edges.ptr(),
                         &arena.feature_index, "zeta", None, 10)
        };
        assert_eq!(v4["found"], false);

        // No target requested -> target=null, stats still reported
        let v5 = unsafe {
            edge_readout(arena.node_ptr(), arena.count, arena.edges.ptr(),
                         &arena.feature_index, "alpha", None, 10)
        };
        assert!(v5["target"].is_null());
        assert_eq!(v5["n_edges"], 2);

        // Read-only: edge counts unchanged after all readouts
        assert_eq!(unsafe { (*arena.node_ptr().add(alpha)).edge_count }, 2);
        assert_eq!(unsafe { (*arena.node_ptr().add(beta)).edge_count }, 0);

        // Bare-text node (legacy convention): owner lookup falls back to the
        // bare-word key when no "w:" node exists.
        let lone = unsafe {
            arena.alloc(text_to_pos("lone"), "lone", hash64(b"lone"), MOD_TEXT)
        };
        let v6 = unsafe {
            edge_readout(arena.node_ptr(), arena.count, arena.edges.ptr(),
                         &arena.feature_index, "lone", None, 10)
        };
        assert_eq!(v6["found"], true);
        assert_eq!(v6["node_idx"].as_u64().unwrap() as usize, lone);
        let _ = gamma;
        let _ = delta;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
