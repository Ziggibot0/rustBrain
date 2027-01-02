// ── Core data types ───────────────────────────────────────────────────

use std::mem::size_of;
use serde::{Deserialize, Serialize};
use crate::constants::*;
use crate::config::*;
use crate::util::soft_clamp;

// ── Edge ──────────────────────────────────────────────────────────────
// Edges live in EdgeArena (edges.bin). Node stores offset+count+cap into that arena.

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Edge {
    pub(crate) target: u32,
    pub(crate) weight: f32,
    // T1.2 three-factor rule: the eligibility trace. The LTP bumps this (NE-gated,
    // co-activation-gated); it decays each tick (TRACE_DECAY) and is converted to
    // weight change by the DA modulator (Δw = DA · e). 12B/edge — on-disk format
    // changed, so EDGE_MAGIC was bumped (old edges.bin reads as empty / fresh start).
    pub(crate) eligibility: f32,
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

// ── Equilibrium state (T1.4: two-timescale controller) ───────────────
//
// The fast layer (per tick) is structurally bounded: T1.1 drive cap, T1.2
// three-factor plasticity, T1.3 WTA floor + input normalization +
// multiplicative LTD. This is the slow layer: two event-driven
// integrators, one per controlled variable, plus symmetric window
// estimates. Measured quantities (branching ratio, edge growth, mean
// edge count) never drive actuators — T1.5 may target them.

/// T1.4 rate loop — the only homeostatic integrator.
/// Controlled variable: firing rate. Actuator: threshold_floor.
/// The integral is PURELY the control integral (anti-windup clamped at
/// both bounds). The recovery lift is NOT derived from it: T1.4 tests
/// caught that the low-bound anti-windup bleeds the integral toward
/// zero, erasing the lift exactly when the floor is pinned and the
/// network is starved. The lift lives in `recovery` below — a one-way
/// underfire accumulator (EMA of deficit), not a control loop.
pub(crate) struct RateLoop {
    /// Leaky integral of the soft rate error (units: firing-rate error).
    /// Event-spacing invariant: I → e for any event spacing ≪ Ti.
    pub(crate) integral: f32,
    /// One-way recovery accumulator: EMA of the underfire deficit
    /// clamp((target − rate)/target, 0, 1). Drives the recovery lift
    /// (drive floor → seed gap). Immune to actuator clamps; bleeds
    /// toward zero during sleep (April's validated rule).
    pub(crate) recovery: f32,
    /// Tick of the last actuation event (dt anchor + T_min dwell guard).
    pub(crate) last_update_tick: u32,
}

/// T1.4 weight loop — the only plasticity integrator.
/// Controlled variable: signed mean weight. Actuator: plasticity scale
/// (→ ltp_rate; ltd_rate = ltp / LTP_LTD_RATIO, fixed BCM-style ratio).
pub(crate) struct WeightLoop {
    pub(crate) integral: f32,
    pub(crate) last_update_tick: u32,
}

pub(crate) struct EquilibriumState {
    pub(crate) smoothed_firing_rate: f32,
    pub(crate) smoothed_branching_ratio: f32,
    pub(crate) smoothed_edge_growth: f32,
    pub(crate) smoothed_mean_weight: f32,
    pub(crate) smoothed_signed_weight: f32,
    pub(crate) rate_loop: RateLoop,
    pub(crate) weight_loop: WeightLoop,
}

impl EquilibriumState {
    pub(crate) fn new() -> Self {
        Self {
            smoothed_firing_rate: TARGET_FIRING_RATE,
            smoothed_branching_ratio: TARGET_BRANCHING_RATIO,
            smoothed_edge_growth: TARGET_EDGE_GROWTH_PER_SPIKE,
            smoothed_mean_weight: TARGET_MEAN_WEIGHT,
            smoothed_signed_weight: TARGET_MEAN_WEIGHT,
            rate_loop: RateLoop { integral: 0.0, recovery: 0.0, last_update_tick: 0 },
            weight_loop: WeightLoop { integral: 0.0, last_update_tick: 0 },
        }
    }
}

// ── Tick statistics ───────────────────────────────────────────────────

#[derive(Default, Clone)]
pub(crate) struct TickStats {
    pub(crate) fired:              usize,
    pub(crate) propagation_events: usize,
    pub(crate) propagation_energy: f64,
    pub(crate) embedding_drift_total: f64,
    pub(crate) embedding_drift_events: usize,
    pub(crate) ltd_events:         usize,
    pub(crate) ltp_events:         usize,
    pub(crate) new_edges:          usize,
    pub(crate) wta_suppressions:   usize,
    pub(crate) evictions:          usize,
    pub(crate) wakeups:            usize,
    /// T1.1: times the per-tick recurrent drive budget clamped positive
    /// drive (structural contraction engaged).
    pub(crate) drive_capped_events: usize,
    /// T1.3: times divisive input-current normalization attenuated a
    /// positive marginal (fan-in saturation engaged).
    pub(crate) input_norm_events: usize,
}

#[derive(Default, Clone, Serialize)]
pub(crate) struct WindowStats {
    pub(crate) ticks:              u32,
    pub(crate) fired:              u64,
    pub(crate) propagation_events: u64,
    pub(crate) propagation_energy: f64,
    pub(crate) embedding_drift_total: f64,
    pub(crate) embedding_drift_events: u64,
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
        self.embedding_drift_total += ts.embedding_drift_total;
        self.embedding_drift_events += ts.embedding_drift_events as u64;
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

pub(crate) fn fingerprint_indices(indices: &[usize]) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;

    if indices.is_empty() {
        return 0;
    }

    let mut sorted = indices.to_vec();
    sorted.sort_unstable();
    sorted.dedup();

    let mut hash = FNV_OFFSET;
    hash ^= sorted.len() as u64;
    hash = hash.wrapping_mul(FNV_PRIME);
    for idx in sorted {
        hash ^= idx as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

// ── Neuromodulators ──────────────────────────────────────────────────

#[derive(Clone, Copy)]
pub(crate) struct Neuromodulators {
    pub(crate) dopamine: f32,
    pub(crate) acetylcholine: f32,
    pub(crate) norepinephrine: f32,
    pub(crate) serotonin: f32,
    pub(crate) is_sleeping: bool,
    pub(crate) expected_prediction_rate: f32, // running average for RPE (TD-error baseline)

    // ── Brainstem nuclei tonic firing rates ──────────────────────────
    // These are the CAUSE; DA/NE/5-HT concentrations are the EFFECT.
    // Each nucleus rate represents normalized tonic firing (0–1).
    // Sleep/wake transitions drive these rates toward their state-
    // dependent targets; the neuromodulator concentrations follow.
    pub(crate) lc_rate:  f32, // Locus coeruleus → NE
    pub(crate) vta_rate: f32, // Ventral tegmental area → DA
    pub(crate) drn_rate: f32, // Dorsal raphe nucleus → 5-HT
}

/// Brainstem nucleus transition rate — how quickly LC/VTA/DRN firing
/// rates shift toward their sleep/wake targets. ~0.99 gives a gradual
/// transition over ~100 ticks, matching the biological timescale of
/// brainstem state transitions (~100–500 ms).
const NUCLEUS_DECAY: f32 = 0.99;

impl Neuromodulators {
    pub(crate) fn new() -> Self {
        Self {
            dopamine: 0.1, acetylcholine: 0.1, norepinephrine: 0.1, serotonin: 0.5,
            is_sleeping: false, expected_prediction_rate: 0.5,
            // Waking tonic rates
            lc_rate: 0.1, vta_rate: 0.1, drn_rate: 0.4,
        }
    }
    pub(crate) fn decay(&mut self) {
        // ── Brainstem nuclei: continuous tonic rate dynamics ─────────
        // Each nucleus decays toward its state-dependent target. The
        // transition is smooth — no discrete switching. Sleep/wake is
        // a gradual shift in brainstem firing patterns, not a boolean.
        //
        // NREM targets (from electrophysiology):
        //   LC:  ~0 Hz (goes nearly silent — Aston-Jones & Bloom 1981)
        //   VTA: elevated tonic (~0.6 — Dahan et al. 2007)
        //   DRN: reduced but active (~0.7 — McGinty & Harper 1976)
        //
        // Wake targets:
        //   LC:  tonic ~1-3 Hz (normalized 0.1)
        //   VTA: tonic ~3-5 Hz (normalized 0.1)
        //   DRN: tonic, modulated by LC reciprocal inhibition
        let (lc_target, vta_target, drn_target) = if self.is_sleeping {
            (0.0_f32, 0.6_f32, 0.7_f32)
        } else {
            // DRN-LC reciprocal inhibition: high NE (arousal/surprise)
            // suppresses raphe firing, shifting balance toward plasticity.
            let drn_wake = soft_clamp(0.4 - self.norepinephrine * 0.15, 0.2, 0.5, 10.0);
            (0.1_f32, 0.1_f32, drn_wake)
        };

        self.lc_rate  += (lc_target  - self.lc_rate)  * (1.0 - NUCLEUS_DECAY);
        self.vta_rate += (vta_target - self.vta_rate) * (1.0 - NUCLEUS_DECAY);
        self.drn_rate += (drn_target - self.drn_rate) * (1.0 - NUCLEUS_DECAY);

        // ── DA: released by VTA tonic firing ────────────────────────
        // Concentration decays toward VTA rate. Phasic bursts from
        // RPE (Phase 2b) drive DA above this baseline transiently.
        self.dopamine = self.vta_rate + (self.dopamine - self.vta_rate) * cfg().da_decay();

        // ── NE: released by LC tonic firing ─────────────────────────
        // Concentration decays toward LC rate. Phasic bursts from
        // surprise/novelty (Phase 2b) drive NE above baseline.
        self.norepinephrine = self.lc_rate + (self.norepinephrine - self.lc_rate) * cfg().ne_decay();

        // ── ACh: driven by mismatch between NE and DA ───────────────
        // Basal forebrain cholinergic neurons receive excitatory input
        // from LC (NE) and inhibitory from VTA (DA). ACh tracks the
        // ratio. During NREM, LC→0 drives ACh→0 naturally.
        let ach_target = self.norepinephrine / (self.dopamine + 0.1 + self.norepinephrine);
        self.acetylcholine += (ach_target - self.acetylcholine) * cfg().mismatch_ach_rate();
        self.acetylcholine = soft_clamp(self.acetylcholine, 0.0, 1.0, 10.0);

        // ── 5-HT: released by DRN tonic firing ─────────────────────
        // Concentration decays toward DRN rate. Same decay dynamics
        // as DA/NE — no special-cased sleep/wake constants.
        self.serotonin = self.drn_rate + (self.serotonin - self.drn_rate) * cfg().da_decay();
    }
    pub(crate) fn from_header(h: &BrainHeader) -> Self {
        Self {
            dopamine: h.dopamine,
            acetylcholine: h.acetylcholine,
            norepinephrine: h.norepinephrine,
            serotonin: h.serotonin,
            is_sleeping: false,
            expected_prediction_rate: 0.5,
            // Infer nucleus rates from stored concentrations
            lc_rate: h.norepinephrine,
            vta_rate: h.dopamine,
            drn_rate: h.serotonin,
        }
    }
}

// ── Node classification helpers ──────────────────────────────────────

/// is_word_node: text node whose label starts with "w:" prefix (stored during
/// ingestion).  Distinguishes word-level nodes from character trigrams regardless
/// of text length.
#[inline]
pub(crate) unsafe fn is_word_node(n: &Node) -> bool {
    if n.modality != MOD_TEXT { return false; }
    if n.text_len < 3 { return false; } // minimum "w:" + 1 char
    n.text[0] == b'w' && n.text[1] == b':'
}

/// Hierarchical soma leak: sensory features leak fast, lexical nodes hold
/// activity longer, and unlabeled abstractions persist longest.
/// Mirrors the rostral-caudal gradient of membrane time constants in cortex.
#[inline]
pub(crate) fn soma_leak_for(n: &Node) -> f32 {
    if n.text_len == 0 {
        cfg().soma_leak_abstraction()
    } else if n.text_len >= 3 && n.text[0] == b'w' && n.text[1] == b':' {
        cfg().soma_leak_word()
    } else {
        cfg().soma_leak_trigram()
    }
}

#[derive(Default, Clone)]
pub(crate) struct SleepReplaySummary {
    pub(crate) replay_candidates: usize,
    pub(crate) replayed_sequences: usize,
    pub(crate) replay_diversity: f32,
    pub(crate) replay_overlap: f32,
    pub(crate) replay_hashes: Vec<u64>,
}

// ── HTTP types ────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub(crate) struct InputPayload {
    #[serde(alias = "text")]
    pub(crate) sentence: String,
}

/// T1.5 measurement payload for /api/edges — read-only edge introspection.
/// `target` is optional: when present the server ranks it among the owner
/// word's outgoing edges (by weight, descending).
#[derive(Deserialize)]
pub(crate) struct EdgeReadoutPayload {
    pub(crate) word: String,
    #[serde(default)]
    pub(crate) target: Option<String>,
}

#[cfg(test)]
mod t15_tests {
    use super::*;

    /// The /api/probe harness sends {"text": ...} — the serde alias on InputPayload
    /// must accept it (probe reuses the input path; see routes.rs).
    #[test]
    fn input_payload_accepts_text_alias() {
        let p: InputPayload = serde_json::from_str(r#"{"text":"hello world"}"#).unwrap();
        assert_eq!(p.sentence, "hello world");
    }

    /// /api/edges harness sends {"word": ..., "target": ...}; target is optional.
    #[test]
    fn edge_readout_payload_target_is_optional() {
        let p: EdgeReadoutPayload = serde_json::from_str(r#"{"word":"alice"}"#).unwrap();
        assert_eq!(p.word, "alice");
        assert!(p.target.is_none());
        let p2: EdgeReadoutPayload =
            serde_json::from_str(r#"{"word":"alice","target":"said"}"#).unwrap();
        assert_eq!(p2.target.as_deref(), Some("said"));
    }
}

// Internal channel message: text-only in the reduced emergence core.
pub(crate) enum SensoryInput {
    Text(InputPayload),
}

#[derive(Serialize, Clone)]
pub(crate) struct ContextEntry { pub(crate) text: String, pub(crate) recency: u32, pub(crate) soma: f32 }

#[derive(Serialize)]
pub(crate) struct ContextOutput {
    pub(crate) tick: u32,
    pub(crate) context: Vec<ContextEntry>,
    pub(crate) active_count: usize,
    pub(crate) node_count: usize,
}

pub(crate) struct Shared {
    pub(crate) context: Vec<ContextEntry>,
    pub(crate) active_count: usize,
    pub(crate) node_count: usize,
    /// T1.5 measurement: pending edge-readout request (req_id, word, target).
    /// Set by the /api/edges handler, taken and answered by the physics thread.
    pub(crate) edge_req: Option<(u64, String, Option<String>)>,
    /// T1.5 measurement: latest edge-readout answer, keyed by req_id.
    /// The handler polls for its own id; stale answers are overwritten.
    pub(crate) edge_resp: Option<(u64, serde_json::Value)>,
}

/// Live sensory preview — current text being processed.
#[derive(Clone, Default, Serialize)]
pub(crate) struct SensoryPreview {
    /// Current chat/book sentence.
    pub(crate) text: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn fingerprint_indices_ignores_order_and_duplicates() {
        let a = fingerprint_indices(&[7, 2, 7, 9]);
        let b = fingerprint_indices(&[9, 7, 2]);
        assert_eq!(a, b);
    }

    #[test]
    fn fingerprint_indices_changes_with_membership() {
        let a = fingerprint_indices(&[1, 2, 3]);
        let b = fingerprint_indices(&[1, 2, 4]);
        assert_ne!(a, b);
    }

    #[test]
    fn sleep_replay_summary_defaults_empty() {
        let summary = SleepReplaySummary::default();
        assert_eq!(summary.replay_candidates, 0);
        assert!(summary.replay_hashes.is_empty());
    }

    #[test]
    fn hashset_import_is_used_for_replay_hashes() {
        let hashes: HashSet<u64> = [1_u64, 1, 2].into_iter().collect();
        assert_eq!(hashes.len(), 2);
    }
}
