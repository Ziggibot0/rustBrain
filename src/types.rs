// ── Core data types ───────────────────────────────────────────────────
// Pure data structures with no cfg() or Arena dependencies.
// Only depends on constants (DIM, TEXT_LEN, HEADER_SIZE, etc.).

use std::mem::size_of;
use crate::constants::*;

// ── Edge ──────────────────────────────────────────────────────────────
// Edges live in EdgeArena (edges.bin). Node stores offset+count+cap into that arena.

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Edge {
    pub(crate) target: u32,
    pub(crate) weight: f32,
}

#[inline]
pub(crate) fn edge_idx(target: u32) -> usize { (target & 0x7FFF_FFFF) as usize }
#[inline]
pub(crate) fn edge_compartment(target: u32) -> u8 { (target >> 31) as u8 }
#[inline]
pub(crate) fn edge_encode(idx: usize, compartment: u8) -> u32 {
    (idx as u32) | ((compartment as u32) << 31)
}

// ── Node ──────────────────────────────────────────────────────────────

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Node {
    pub(crate) soma: f32,
    pub(crate) dendrite: f32,
    pub(crate) pre_dendrite: f32,
    pub(crate) refractory: u8,
    pub(crate) sign: i8,
    pub(crate) _pad1: [u8; 2],
    pub(crate) fire_count: u32,
    pub(crate) last_spike: u32,
    pub(crate) region: u32,
    pub(crate) pos: [f32; DIM],
    pub(crate) edge_offset: u32,
    pub(crate) edge_count: u16,
    pub(crate) edge_cap: u16,
    pub(crate) text: [u8; TEXT_LEN],
    pub(crate) text_len: u8,
    pub(crate) modality: u8,
    pub(crate) _pad2: [u8; 2],
}

// ── Headers ───────────────────────────────────────────────────────────

#[repr(C)]
pub(crate) struct BrainHeader {
    pub(crate) magic: u64,
    pub(crate) node_count: u64,
    pub(crate) tick: u64,
    pub(crate) dopamine: f32,
    pub(crate) acetylcholine: f32,
    pub(crate) norepinephrine: f32,
    pub(crate) serotonin: f32,
    pub(crate) _reserved: [u64; 3],
}

const _: () = assert!(size_of::<BrainHeader>() == HEADER_SIZE);

#[repr(C)]
pub(crate) struct EdgeHeader {
    pub(crate) magic: u64,
    pub(crate) used: u64,
    pub(crate) _reserved: [u64; 2],
}

const _: () = assert!(size_of::<EdgeHeader>() == EDGE_HEADER_SIZE);

// ── Equilibrium state ─────────────────────────────────────────────────

pub(crate) struct EquilibriumState {
    pub(crate) smoothed_firing_rate: f32,
    pub(crate) smoothed_mean_weight: f32,
    pub(crate) smoothed_signed_weight: f32,
}

impl EquilibriumState {
    pub(crate) fn new() -> Self {
        Self {
            smoothed_firing_rate: TARGET_FIRING_RATE,
            smoothed_mean_weight: TARGET_MEAN_WEIGHT,
            smoothed_signed_weight: TARGET_MEAN_WEIGHT,
        }
    }
}

// ── Tick statistics ───────────────────────────────────────────────────

#[derive(Default, Clone)]
pub(crate) struct TickStats {
    pub(crate) fired:              usize,
    pub(crate) propagation_events: usize,
    pub(crate) propagation_energy: f64,
    pub(crate) ltd_events:         usize,
    pub(crate) ltp_events:         usize,
    pub(crate) new_edges:          usize,
    pub(crate) wta_suppressions:   usize,
    pub(crate) evictions:          usize,
    pub(crate) wakeups:            usize,
}

#[derive(Default, Clone)]
pub(crate) struct WindowStats {
    pub(crate) ticks:              u32,
    pub(crate) fired:              u64,
    pub(crate) propagation_events: u64,
    pub(crate) propagation_energy: f64,
    pub(crate) ltd_events:         u64,
    pub(crate) ltp_events:         u64,
    pub(crate) new_edges:          u64,
    pub(crate) wta_suppressions:   u64,
    pub(crate) evictions:          u64,
    pub(crate) wakeups:            u64,
    pub(crate) max_active:         usize,
    pub(crate) min_active:         usize,
}

impl WindowStats {
    pub(crate) fn accumulate(&mut self, ts: &TickStats, active_count: usize) {
        self.ticks += 1;
        self.fired += ts.fired as u64;
        self.propagation_events += ts.propagation_events as u64;
        self.propagation_energy += ts.propagation_energy;
        self.ltd_events += ts.ltd_events as u64;
        self.ltp_events += ts.ltp_events as u64;
        self.new_edges += ts.new_edges as u64;
        self.wta_suppressions += ts.wta_suppressions as u64;
        self.evictions += ts.evictions as u64;
        self.wakeups += ts.wakeups as u64;
        if active_count > self.max_active { self.max_active = active_count; }
        if active_count < self.min_active || self.min_active == 0 { self.min_active = active_count; }
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

// ── Pure helpers on Node ──────────────────────────────────────────────

pub(crate) fn node_text(n: &Node) -> String {
    String::from_utf8_lossy(&n.text[..(n.text_len as usize).min(TEXT_LEN)]).into_owned()
}

pub(crate) fn embedding_to_region(pos: &[f32; DIM]) -> u32 {
    let mut r: u32 = 0;
    for i in 0..REGION_BITS as usize {
        if pos[i] > 0.0 { r |= 1 << i; }
    }
    r
}
