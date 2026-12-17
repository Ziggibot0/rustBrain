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

pub(crate) struct EdgeArena {
    pub(crate) mmap: MmapMut,
    pub(crate) used: usize,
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
        let mut ea = Self { mmap, used };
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
pub(crate) unsafe fn add_edge(
    node_ptr: *mut Node, node_count: usize,
    edges: &mut EdgeArena,
    from: usize, to: usize, w: f32, compartment: u8,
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
            if accumulate {
                e.weight = saturate_weight(e.weight + w, cfg().weight_cap());
            }
            return false; // compartment is permanent (axon pathfinding)
        }
    }

    // Room in current block?
    if ec < n.edge_cap as usize {
        *ep.add(off + ec) = Edge { target: encoded, weight: saturate_weight(w, WEIGHT_CAP) };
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
            *ep.add(off + weakest) = Edge { target: encoded, weight: saturate_weight(w, WEIGHT_CAP) };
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
    *ep.add(new_off as usize + old_ec) = Edge { target: encoded, weight: saturate_weight(w, WEIGHT_CAP) };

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
        add_edge(node_ptr, node_count, edges, idx, c, w, 1, false);
        add_edge(node_ptr, node_count, edges, c, idx, w, 1, false);
    }
}
