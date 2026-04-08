// ── Core data types ───────────────────────────────────────────────────

use std::mem::size_of;
use serde::{Serialize, Deserialize};
use crate::constants::*;
use crate::config::*;
use crate::logging::DiagSnapshot;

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

#[derive(Default, Clone, Serialize)]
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

// ── Neuromodulators ──────────────────────────────────────────────────

#[derive(Clone, Copy)]
pub(crate) struct Neuromodulators {
    pub(crate) dopamine: f32,
    pub(crate) acetylcholine: f32,
    pub(crate) norepinephrine: f32,
    pub(crate) serotonin: f32,
    pub(crate) is_sleeping: bool,
    pub(crate) expected_prediction_rate: f32, // running average for RPE (TD-error baseline)
}

impl Neuromodulators {
    pub(crate) fn new() -> Self {
        Self { dopamine: 0.1, acetylcholine: 0.1, norepinephrine: 0.1, serotonin: 0.5, is_sleeping: false, expected_prediction_rate: 0.5 }
    }
    pub(crate) fn decay(&mut self) {
        // ── DA and NE: brainstem-dependent baselines ─────────────────
        // During waking, DA and NE decay toward tonic baselines (0.1)
        // set by resting VTA/LC firing. Prediction signals drive them
        // above baseline in Phase 2b.
        // During NREM, LC goes silent (NE base → 0) and VTA stays
        // tonically active at an elevated rate (DA base → 0.6).
        let (da_base, ne_base) = if self.is_sleeping {
            (0.6_f32, 0.0_f32)
        } else {
            (0.1_f32, 0.1_f32)
        };
        self.dopamine = da_base + (self.dopamine - da_base) * cfg().da_decay();
        self.norepinephrine = ne_base + (self.norepinephrine - ne_base) * cfg().ne_decay();

        // ── ACh: driven by mismatch between NE and DA ───────────────
        // Same formula in wake and sleep. During NREM, NE→0 drives
        // ach_target→0, so ACh drains naturally (basal forebrain goes
        // quiet when LC input disappears). No magic constant needed.
        let ach_target = (self.norepinephrine / (self.dopamine + 0.1 + self.norepinephrine)).min(1.0);
        self.acetylcholine += (ach_target - self.acetylcholine) * cfg().mismatch_ach_rate();
        self.acetylcholine = self.acetylcholine.clamp(0.0, 1.0);

        // ── 5-HT: dorsal raphe baseline ─────────────────────────────
        // During NREM, dorsal raphe maintains elevated tonic firing
        // (moderating excitability so replay doesn't cause seizure).
        // During waking, serotonin is currently not driven by any
        // computation — it sits at whatever value it was initialized to.
        // This is accurate for now: 5-HT's role is tonic gain control,
        // which energy conservation already handles implicitly.
        if self.is_sleeping {
            let sht_sleep_base = 0.7_f32;
            self.serotonin = sht_sleep_base + (self.serotonin - sht_sleep_base) * 0.98;
        }
    }
    pub(crate) fn from_header(h: &BrainHeader) -> Self {
        Self {
            dopamine: h.dopamine,
            acetylcholine: h.acetylcholine,
            norepinephrine: h.norepinephrine,
            serotonin: h.serotonin,
            is_sleeping: false,
            expected_prediction_rate: 0.5,
        }
    }
}

// ── Node classification helpers ──────────────────────────────────────

#[inline]
pub(crate) unsafe fn is_trigram(n: &Node) -> bool {
    if n.text_len == 0 || n.modality != MOD_TEXT { return false; }
    let text = node_text(n);
    !text.starts_with("w:") && !text.contains(' ')
}

/// is_word_node: text node whose label starts with "w:" prefix (stored during
/// ingestion).  Distinguishes word-level nodes from character trigrams regardless
/// of text length.
#[inline]
pub(crate) unsafe fn is_word_node(n: &Node) -> bool {
    if n.modality != MOD_TEXT { return false; }
    if n.text_len < 3 { return false; } // minimum "w:" + 1 char
    n.text[0] == b'w' && n.text[1] == b':'
}

/// Hierarchical soma leak: sensory features (trigrams, audio, video)
/// leak fast, words leak at medium rate, episodes leak slowly,
/// abstractions persist longest.
/// Mirrors the rostral-caudal gradient of membrane time constants in cortex.
#[inline]
pub(crate) fn soma_leak_for(n: &Node) -> f32 {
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

// ── HTTP types ────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub(crate) struct InputPayload {
    #[serde(alias = "text")]
    pub(crate) sentence: String,
}

// Internal channel message: can carry any modality
pub(crate) enum SensoryInput {
    Text(InputPayload),
    MediaFrame(crate::media::SensoryFrame),
}

#[derive(Serialize, Clone)]
pub(crate) struct ContextEntry { pub(crate) text: String, pub(crate) recency: u32 }

#[derive(Serialize)]
pub(crate) struct ContextOutput { pub(crate) context: Vec<ContextEntry>, pub(crate) active_count: usize, pub(crate) node_count: usize }

/// Full multimodal readout — text response + cross-modal activations.
/// Returned by `/speak` so the UI can show the brain's internal recall:
/// which audio/video memories lit up through learned cross-modal edges.
#[derive(Serialize, Clone, Default)]
pub(crate) struct SpeakOutput {
    pub(crate) text: String,
    /// Top active audio nodes: (label, soma)
    pub(crate) audio_nodes: Vec<(String, f32)>,
    /// Top active video nodes: (label, soma)
    pub(crate) video_nodes: Vec<(String, f32)>,
    /// Mean audio activation (0..1)
    pub(crate) audio_energy: f32,
    /// Mean video activation (0..1)
    pub(crate) video_energy: f32,
    /// Structured recall moments: [{source, timestamp_s, modality, activation}]
    /// Parsed from labels like "~aud:12.4s@kaqFzbe0D3A"
    pub(crate) recalls: Vec<RecallMoment>,
    /// Node indices of spoken words (for corollary discharge / efference copy).
    /// Not serialized to HTTP — internal use only by the physics loop.
    #[serde(skip)]
    pub(crate) word_indices: Vec<usize>,
}

#[derive(Serialize, Clone)]
pub(crate) struct RecallMoment {
    pub(crate) source: String,       // file stem e.g. "kaqFzbe0D3A"
    pub(crate) timestamp_s: f32,     // seconds into the source
    pub(crate) modality: String,     // "audio" or "video"
    pub(crate) activation: f32,      // soma value
}

/// Graph visualization response — top-N active nodes with their mutual edges.
/// Returned by `/api/graph` for 3D cluster visualization.
#[derive(Serialize, Clone, Default)]
pub(crate) struct GraphResponse {
    pub(crate) nodes: Vec<GraphNode>,
    pub(crate) edges: Vec<GraphEdge>,
}

#[derive(Serialize, Clone)]
pub(crate) struct GraphNode {
    pub(crate) id: usize,
    pub(crate) label: String,
    pub(crate) soma: f32,
    pub(crate) region: u32,
    pub(crate) x: f32,  // first embedding dim
    pub(crate) y: f32,  // second embedding dim
    pub(crate) z: f32,  // third embedding dim
}

#[derive(Serialize, Clone)]
pub(crate) struct GraphEdge {
    pub(crate) source: usize,
    pub(crate) target: usize,
    pub(crate) weight: f32,
}

/// Spike raster data — recent spike events for time×neuron visualization.
/// Each entry: (tick, node_id, modality).
#[derive(Serialize, Clone, Default)]
pub(crate) struct RasterResponse {
    pub(crate) spikes: Vec<(u32, usize, u8)>,  // (tick, node_index, modality)
}

pub(crate) struct Shared {
    pub(crate) context: Vec<ContextEntry>,
    pub(crate) active_count: usize,
    pub(crate) node_count: usize,
    pub(crate) diag: DiagSnapshot,
    pub(crate) graph: GraphResponse,
    pub(crate) raster: RasterResponse,
}

// ── Speech telemetry ──────────────────────────────────
// REMOVED: SpeechTelemetry was used for overengineered Levelt pipeline.
// Speech events are now logged via write_event() in diagnostics.

#[derive(Serialize, Clone, Default)]
pub(crate) struct SpeechTelemetry {
    pub(crate) tick: u64,
    // Intent phase
    pub(crate) intent_seeds_raw: usize,
    pub(crate) intent_seeds_topk: usize,
    pub(crate) intent_mean_soma: f32,

    // Per-step generation stats
    pub(crate) steps_attempted: usize,
    pub(crate) steps_produced: usize,
    pub(crate) candidates_per_step: Vec<usize>,
    pub(crate) landscape_size_per_step: Vec<usize>,
    pub(crate) mean_activation_per_step: Vec<f32>,

    // Suppression / repetition
    pub(crate) suppressions_applied: usize,
    pub(crate) unique_words: usize,
    pub(crate) total_words: usize,
    pub(crate) repetition_ratio: f32,

    // Outcome
    pub(crate) was_silent: bool,
    pub(crate) silent_reason: String,   // "ok" | "no_intent" | "no_candidates" | "panic"
    pub(crate) words_produced: usize,

    // Wall-clock cost
    pub(crate) duration_us: u64,
}

// ── Health checks ─────────────────────────────────────────────────────

#[derive(Serialize, Clone)]
pub(crate) struct HealthCheck {
    pub(crate) name: &'static str,
    pub(crate) category: &'static str,
    pub(crate) status: &'static str,
    pub(crate) value: f64,
    pub(crate) target_lo: f64,
    pub(crate) target_hi: f64,
    pub(crate) description: String,
}

#[derive(Serialize, Clone)]
pub(crate) struct HealthReport {
    pub(crate) tick: u64,
    pub(crate) overall: String,
    pub(crate) checks: Vec<HealthCheck>,
}

/// Live sensory preview — what the brain is currently processing.
/// Updated from the physics thread on every consumed media frame / text input.
#[derive(Clone, Default, Serialize)]
pub(crate) struct SensoryPreview {
    /// Latest mel-spectrogram (64 bins), if audio was present.
    pub(crate) mel: Vec<f32>,
    /// Current subtitle or book sentence.
    pub(crate) text: String,
    /// Media timestamp in ms.
    pub(crate) timestamp_ms: u64,
    /// True while a media pipeline is running.
    pub(crate) media_active: bool,
    /// Path to the currently-playing media file (for streaming).
    #[serde(skip)]
    pub(crate) media_path: String,
    /// Latest raw RGB24 frame (VIDEO_W × VIDEO_H × 3). Not serialized.
    #[serde(skip)]
    pub(crate) frame_rgb: Vec<u8>,
    /// Incremented each time a new video starts (lets JS detect video changes).
    pub(crate) media_generation: u64,
    /// Source stem of the currently-playing video (for filtering stale frames).
    #[serde(skip)]
    pub(crate) expected_source: String,
}
