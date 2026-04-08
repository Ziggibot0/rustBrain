// ── Dimensions ───────────────────────────────────────────────────────
pub(crate) const DIM: usize = 256;
pub(crate) const TEXT_LEN: usize = 128;
pub(crate) const NODE_CAP: usize = 5_000_000;
pub(crate) const HEADER_SIZE: usize = 64;
pub(crate) const BRAIN_MAGIC: u64 = 0xCADE_0007_0000_0000; // v7: dynamic edge arena

// (WAKE_CAP removed — energy conservation + epsilon-gated waking
// naturally limits how many targets get meaningful activation.)

// ── Edge arena ───────────────────────────────────────────────────────
// Edges live in a separate mmap (edges.bin). Each node stores an offset
// + count + capacity into this flat arena. Nodes start with 8 slots and
// double on overflow. No per-node ceiling. Compacted during sleep.
pub(crate) const EDGE_MAGIC: u64 = 0xCADE_ED6E_0007_0000; // ED6E ≈ EDGE
pub(crate) const EDGE_INITIAL_CAP: u16 = 8;
pub(crate) const EDGE_ARENA_CAP: usize = 500_000_000; // 500M slots ≈ 4 GB (virtual; OS pages lazily)
pub(crate) const EDGE_HEADER_SIZE: usize = 32;

// ── Physics (the tuning knobs — one per biological mechanism) ────────
// ── Equilibrium-seeking parameters ────────────────────────────────────
// These are the TRUE degrees of freedom. The old heuristic constants
// (threshold_floor, noise_amp, input_strength, ltp_rate, ltd_rate,
// soma_leak_*, reverb_boost, neurogenesis_cofire_frac, abstraction_*_w)
// are now DERIVED from physics at runtime. The system finds its own
// equilibrium — you set the target, physics finds the operating point.
//
// Firing rate: a PID controller adjusts threshold_floor every 100 ticks
// to maintain target_firing_rate. noise_amp and input_strength scale
// proportionally to threshold (they're ratios, not absolutes).
pub(crate) const TARGET_FIRING_RATE: f32 = 0.07; // desired fraction of neurons firing (5-10% is cortical sparse coding)
pub(crate) const NOISE_FRACTION: f32     = 0.08; // noise_amp = threshold_floor * this (stochastic exploration relative to threshold)
pub(crate) const MIN_NOISE_AMP: f32      = 0.015; // minimum noise floor — cortex ALWAYS has intrinsic channel noise, prevents brain death when idle
pub(crate) const INPUT_RATIO: f32        = 4.8;  // input_strength = threshold_floor * this (~4-5x threshold guarantees reliable activation)

// STDP: the LTP/LTD ratio is the real biological parameter (BCM theory).
// The absolute magnitude auto-calibrates to maintain weight stationarity
// (E[ΔW] ≈ 0 over a window). If weights drift up, magnitude shrinks; if
// down, it grows. This replaces hand-tuned ltp_rate and ltd_rate.
pub(crate) const LTP_LTD_RATIO: f32     = 5.0;  // LTP is 5x stronger than LTD per event (BCM-like)
pub(crate) const TARGET_MEAN_WEIGHT: f32 = 0.12; // homeostatic weight setpoint — network self-tunes around this

// Membrane hierarchy: one base timescale, level multipliers are fixed
// from neuroscience (cortical gradient: V1 ~20ms, IT ~100ms, PFC ~300ms).
// base_half_life sets the trigram timescale; higher levels are multiples.
pub(crate) const BASE_HALF_LIFE: f32   = 69.0;  // trigram half-life in ticks
pub(crate) const WORD_HL_MULT: f32     = 2.0;   // word = 2× trigram (~139 ticks)
pub(crate) const EPISODE_HL_MULT: f32  = 14.3;  // episode = 14.3× trigram (~990 ticks)
pub(crate) const ABSTRACT_HL_MULT: f32 = 33.5;  // abstraction = 33.5× trigram (~2310 ticks)

// Reverb: boost is proportional to mean network weight, not an absolute.
// reverb_factor * mean_weight = effective boost.
pub(crate) const REVERB_FRACTION: f32 = 0.06;   // reverb_boost = mean_weight * this

// Neurogenesis: co-firing threshold is statistical, not a fixed fraction.
// neurogenesis_sigma = how many standard deviations above chance co-firing
// must be to trigger abstraction. Computed from running firing statistics.
pub(crate) const NEUROGENESIS_SIGMA: f32 = 2.0;  // 2σ above chance = p < 0.05

// Abstraction wiring: initial edge weights track the network's current
// weight norms, not fixed magic numbers.
pub(crate) const ABSTRACTION_W_RATIO: f32 = 1.2; // abstraction→constituent weight = mean_weight * this
pub(crate) const ABSTRACTION_D_RATIO: f32 = 1.0; // constituent→abstraction weight = mean_weight * this

// ── Fixed initial values (seeds for equilibrium seekers) ─────────────
// These are starting points; the equilibrium updater overwrites them.
pub(crate) const SOMA_LEAK_TRIGRAM: f32     = 0.99;
pub(crate) const SOMA_LEAK_EPISODE: f32    = 0.9993;
pub(crate) const SOMA_LEAK_ABSTRACTION: f32 = 0.9997;
pub(crate) const DENDRITE_LEAK: f32 = 0.85;
pub(crate) const REFRACTORY_TICKS: u8 = 5;
pub(crate) const STDP_WINDOW: u32 = 40;
pub(crate) const LTP_RATE: f32 = 0.015;
pub(crate) const LTD_RATE: f32 = 0.003;
pub(crate) const NOISE_AMP: f32 = 0.02;
pub(crate) const WEIGHT_CAP: f32 = 1.0;
pub(crate) const INPUT_STRENGTH: f32 = 1.2;
pub(crate) const SIM_THRESHOLD: f32 = 0.3;
pub(crate) const EMBED_DRIFT: f32 = 0.001;
pub(crate) const ACTIVE_EPSILON: f32 = 0.02;
pub(crate) const SPONTANEOUS_RATE: f32 = 0.001; // fraction of neurons receiving mEPSP kick per tick
pub(crate) const GLOBAL_SAMPLES: usize = 50;
pub(crate) const ACTIVE_CAP: usize = 8192;
pub(crate) const LTP_SAMPLE_CAP: usize = 32;

// ── Inhibition ───────────────────────────────────────────────────────
pub(crate) const INHIBITORY_RATIO: f32 = 0.20; // Dale's Law: ~20% of neurons are inhibitory

// ── Dendritic prediction ─────────────────────────────────────────────
pub(crate) const PREDICT_BONUS: f32 = 0.3;     // how much dendrite priming lowers threshold
pub(crate) const PREDICT_THRESHOLD: f32 = 0.2; // min dendrite for dopamine prediction signal

// ── Homeostatic plasticity ───────────────────────────────────────────
// fire_count rises by FIRE_BUMP per spike, decays by 1 per tick.
// Threshold = THRESHOLD_FLOOR + x/(1+x) where x = fire_count * HOMEO_SCALE.
// At FIRE_BUMP=10: one spike → 10-tick recovery to baseline.
// A neuron firing every 10 ticks sits at fire_count ≈ 10, threshold ≈ 0.26.
// A neuron firing every tick sits at fire_count ≈ ~1000, threshold ≈ 0.75.
pub(crate) const FIRE_BUMP: u32 = 10;          // fire_count increment on spike
pub(crate) const HOMEO_SCALE: f32 = 0.003;     // activity compression rate
pub(crate) const AHP_TAU: f32 = 0.003;         // after-hyperpolarization conductance
pub(crate) const INHIBITORY_THRESHOLD_RATIO: f32 = 0.8; // PV+/SST+ interneurons fire at ~80% of pyramidal threshold (Nav1.1 + higher input resistance)

// ── Edge initialization ──────────────────────────────────────────────
// Phase 3a: Single initial weight for all edges — STDP will differentiate
// excitatory/inhibitory and hierarchical/sequential based on co-firing.
pub(crate) const INITIAL_WEIGHT: f32 = 0.12;   // starting weight for all new edges
                                     // (Ca²⁺-dependent K⁺ channels)
pub(crate) const E_K: f32 = -1.0;              // K⁺ reversal potential (Nernst)
                                     // AHP current → 0 as soma → E_K

// ── Short-term synaptic plasticity (Tsodyks-Markram, per-neuron) ──────
// Presynaptic [Ca²⁺] (fire_count) depletes vesicle pool globally across
// a neuron's axon terminals. release = 1 - x/(1+x), x = fc × stp_scale.
// Low fire_count: near-full release. High fire_count: depression.
// As fire_count decays (Ca²⁺ clearance), vesicles recover.
// This IS the temporal pattern detector — burst-sensitive synapses.
pub(crate) const STP_DEPRESSION_SCALE: f32 = 0.002; // vesicle depletion rate

// ── Columnar winner-take-all (lateral inhibition) ───────────────────
// When an excitatory neuron fires, it inhibits other active neurons
// in the same column. Basket cell interneuron model: fast, perisomatic.
// Strength is per-neuron (not per-edge) — lateral inhibition from a
// shared inhibitory pool, not specific wiring.
pub(crate) const WTA_INHIBITION: f32 = 0.25;   // soma reduction per competitor
pub(crate) const WTA_MAX_TARGETS: usize = 8;   // max neurons suppressed per spike

// ── Neuromodulation (emergent from compartment mismatch) ────────────
pub(crate) const NE_DECAY: f32 = 0.95;
pub(crate) const DA_DECAY: f32 = 0.98;
// (Serotonin constants removed — energy conservation replaces
// population-level gain control. Field retained for header compat.)
pub(crate) const MISMATCH_ACH_RATE: f32 = 0.01;

// ── Reverberatory working memory ─────────────────────────────────────
pub(crate) const REVERB_BOOST: f32 = 0.008;     // seed — overwritten by equilibrium updater
pub(crate) const REVERB_WINDOW: u32 = 40;       // widened: words within a sentence can reverberate
pub(crate) const REVERB_SEARCH_CAP: usize = 32; // max edges scanned per target for reciprocal
pub(crate) const LTP_FIRED_CAP: usize = 64;    // max neurons processed for LTP per tick
// (Vesicle depletion removed — leak, refractory, inhibition, and energy
// conservation already prevent runaway. Edges evolve via STDP + sleep SHY.)

// ── Re-entrant feedback (layer 6 → layer 4) ─────────────────────────
pub(crate) const REENTRANT_INTERVAL: u32 = 5;   // wider interval: let activation settle between re-entries
pub(crate) const REENTRANT_STRENGTH: f32 = 0.1;
pub(crate) const REENTRANT_TOP_K: usize = 5;    // deeper thinking: more concepts feed back per cycle

// ── Dynamic threshold ────────────────────────────────────────────────
// ── Dynamic threshold ────────────────────────────────────────────────
// Threshold_floor is now adaptive — the equilibrium updater adjusts it
// to maintain target_firing_rate. This constant is just the seed value.
pub(crate) const THRESHOLD_FLOOR: f32 = 0.25;

// Mean edge count — also adaptive. The equilibrium updater computes the
// actual network connectivity and stores it here. Used to normalize
// per-neuron threshold scaling (replacing the hardcoded "16 edges" assumption).
pub(crate) const MEAN_EC: f32 = 16.0;

// (Thalamic gating constants removed — energy conservation naturally
// limits activation spread regardless of how many nodes are active.
// Input always enters at full strength; physics decides what survives.)

// ── Modality feature flags ──────────────────────────────────────────
// Toggle these to enable/disable audio and video processing.
// When false, media frames are still received but audio/video nodes
// are not created, no cross-modal edges are wired, and speak output
// is text-only. The media pipeline code (media.rs) stays compiled
// but dormant. Flip to true when you're ready to explore multimedia.
pub(crate) const ENABLE_AUDIO: bool = false;
pub(crate) const ENABLE_VIDEO: bool = false;

// ── Cortical columns (region paging) ─────────────────────────────────
pub(crate) const REGION_BITS: u32 = 12;
pub(crate) const REGION_COUNT: usize = 1 << REGION_BITS; // 4096 columns

// ── Abstraction neurogenesis ─────────────────────────────────────────
pub(crate) const NEUROGENESIS_INTERVAL: u32 = 500;
pub(crate) const NEUROGENESIS_MIN_COFIRE: usize = 3;   // lower bar enables sparse second-order abstractions
pub(crate) const NEUROGENESIS_COFIRE_FRAC: f32 = 0.15; // seed — overwritten by statistical threshold from neurogenesis_sigma
pub(crate) const ABSTRACTION_SOMA_W: f32 = 0.15;       // seed — overwritten by mean_weight * abstraction_w_ratio
pub(crate) const ABSTRACTION_DEND_W: f32 = 0.12;       // seed — overwritten by mean_weight * abstraction_d_ratio

// ── Sleep consolidation ──────────────────────────────────────────────
pub(crate) const SLEEP_TICKS: u32 = 2_500;
pub(crate) const REPLAY_CAP: usize = 10_000;

// ── Homeostatic sleep pressure (Process S) ──────────────────────────
// Biological basis: adenosine accumulates during waking proportional to
// synaptic potentiation (Tononi & Cirelli). Only sleep clears it.
//
// sleep_pressure rises with every LTP event and every new edge created.
// It can only be relieved by completing a sleep cycle.
// Three thresholds trigger sleep under different conditions:
//
//   SLEEP_PRESSURE_THRESHOLD — primary: accumulated synaptic load.
//     Every LTP weight increase adds to pressure. Threshold corresponds
//     to roughly 500–1000 sentences of learning before sleep is needed.
//
//   SLEEP_ARENA_FRAC — arena fragmentation: when used slots exceed this
//     fraction of capacity, compaction is needed (only happens in sleep).
//
//   SLEEP_REPLAY_DEBT — consolidation debt: when this many un-replayed
//     sequences have accumulated since last sleep, replay is needed.
//
//   SLEEP_QUIET_TICKS — the brain won't sleep mid-thought. It waits for
//     activity to settle: queue empty AND active set small AND this many
//     ticks since last input. This is the "drowsy" transition period.
//
//   SLEEP_COOLDOWN_TICKS — minimum ticks between sleep cycles. Prevents
//     the brain from sleeping again immediately after waking.
pub(crate) const SLEEP_PRESSURE_THRESHOLD: f32 = 50.0;
pub(crate) const SLEEP_PRESSURE_PER_LTP: f32   = 0.002;  // per edge-weight increase event
pub(crate) const SLEEP_PRESSURE_PER_EDGE: f32  = 0.01;   // per novel edge creation
pub(crate) const SLEEP_ARENA_FRAC: f32         = 0.70;   // 70% arena utilization → need compaction
pub(crate) const SLEEP_REPLAY_DEBT: usize      = 2_000;  // sequences since last sleep
pub(crate) const SLEEP_QUIET_TICKS: u32        = 2_000;  // ~2s of quiet before sleeping
pub(crate) const SLEEP_COOLDOWN_TICKS: u32     = 10_000; // minimum wake period between naps
// Synaptic Homeostasis (SHY): all weights scaled down each sleep cycle.
// Strong memories survive; weak/noisy associations are suppressed.
// Biological basis: Tononi & Cirelli SHY hypothesis; 18–20% reduction per
// *full night* (~4–6 NREM cycles). Each cycle here is a short nap, so
// scale is proportionally smaller: ~2% per cycle.
pub(crate) const SLEEP_SHY_SCALE: f32 = 0.98;
// Edges below this absolute weight after downscaling are pruned.
// Must be well below the typical avg weight (~0.04–0.07) to avoid
// mass deletion. Only true noise-floor edges should be pruned.
pub(crate) const SLEEP_PRUNE_THRESHOLD: f32 = 0.005;
// Down-state duration (global silence between replay events).
// Real NREM slow oscillations: ~200ms silent phase; at ~1ms/tick → 12 ticks.
pub(crate) const SLEEP_DOWN_STATE_TICKS: u32 = 12;
// Up-state replay ticks per sequence (compressed hippocampal replay: ~100ms).
pub(crate) const SLEEP_UP_STATE_TICKS: u32 = 8;

// ── Modality constants ───────────────────────────────────────────────
// (not an enum — stays as raw u8 for repr(C) compat)
pub(crate) const MOD_TEXT: u8  = 0;
pub(crate) const MOD_AUDIO: u8 = 1;
pub(crate) const MOD_VIDEO: u8 = 2;
pub(crate) const MOD_EPISODE: u8 = 3;

// ── Speech generation ────────────────────────────────────────────────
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
pub(crate) const MAX_GEN_STEPS: usize = 60;  // max trigram selections (~12–15 words)
pub(crate) const SPEAK_HOPS: usize    = 4;   // 4 hops × 0.7 decay = 24% at deepest (above noise floor)
pub(crate) const SPEAK_DECAY: f32     = 0.7; // stronger signal per hop (was 0.5 — hop-5 was 3%, below noise)
pub(crate) const SPEAK_TEMP: f32      = 1.5; // sampling temperature (higher = more stochastic)
pub(crate) const EFFERENCE_ATTEN: f32 = 0.4; // ~6dB attenuation: self-speech soma = input_strength × this
pub(crate) const EFFERENCE_DEND: f32  = 0.15; // predictive priming from efference copy
pub(crate) const SPEECH_SUPPRESS_INIT: f32  = 0.9; // 90% AHP-like suppression on just-spoken word
pub(crate) const SPEECH_SUPPRESS_DECAY: f32 = 0.7; // exponential recovery per generation step

/// Hierarchical soma leak: word-level constant
/// Mirrors the rostral-caudal gradient of membrane time constants in cortex.
pub(crate) const SOMA_LEAK_WORD: f32 = 0.995; // ~139-tick half-life — lexical level

// ── Diagnostic logging ───────────────────────────────────────────────
pub(crate) const LOG_INTERVAL: u32 = 100; // ticks between log entries (~100ms)
pub(crate) const LOG_DIR: &str = "logs";

// ── Web UI ───────────────────────────────────────────────────────────
pub(crate) const INDEX_HTML: &str = include_str!("index.html");
