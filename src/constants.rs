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
pub(crate) const EDGE_MAGIC: u64 = 0xCADE_ED6E_0008_0000; // ED6E ≈ EDGE. v8: Edge gained `eligibility` (8B→12B), so the on-disk layout changed — new magic makes the old edges.bin read as empty (fresh start) instead of misparsing 8B records as 12B. April edges.bin stays on disk as a historical artifact.
pub(crate) const EDGE_INITIAL_CAP: u16 = 8;
pub(crate) const EDGE_ARENA_CAP: usize = 500_000_000; // 500M slots ≈ 6 GB virtual at 12B/edge (OS pages lazily)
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
// to maintain target_firing_rate while recurrent gain is damped when
// branching becomes supercritical. noise_amp and input_strength are
// derived from a biologic baseline floor plus a slow wake-gated recovery
// drive so silence can restore ignition current without letting elevated
// threshold braking inflate exploratory or replay drive.
pub(crate) const TARGET_FIRING_RATE: f32 = 0.07; // desired fraction of neurons firing (5-10% is cortical sparse coding)
pub(crate) const TARGET_BRANCHING_RATIO: f32 = 1.0; // critical regime: each spike should wake roughly one future spike on average
pub(crate) const TARGET_EDGE_GROWTH_PER_SPIKE: f32 = 0.05; // keep structural growth sparse so new wiring does not outrun stabilization
pub(crate) const NOISE_FRACTION: f32     = 0.08; // noise_amp = baseline-clamped recovery drive floor * this (stochastic exploration relative to excitability)
pub(crate) const MIN_NOISE_AMP: f32      = 0.015; // minimum noise floor — cortex ALWAYS has intrinsic channel noise, prevents brain death when idle
pub(crate) const INPUT_RATIO: f32        = 4.0;  // input_strength = baseline-clamped recovery drive floor * this (~4x threshold still supports reliable activation without oversaturating bursts)

// STDP: the LTP/LTD ratio is the real biological parameter (BCM theory).
// The absolute magnitude auto-calibrates to maintain weight stationarity
// (E[ΔW] ≈ 0 over a window). If weights drift up, magnitude shrinks; if
// down, it grows. This replaces hand-tuned ltp_rate and ltd_rate.
pub(crate) const LTP_LTD_RATIO: f32     = 5.0;  // LTP is 5x stronger than LTD per event (BCM-like)
pub(crate) const TARGET_MEAN_WEIGHT: f32 = 0.12; // homeostatic weight setpoint — network self-tunes around this

// ── Structural contraction (T1.1) ─────────────────────────────────────
// Per-tick recurrent drive budget. Total positive recurrent drive a single
// target can receive in one tick is capped at cap_frac × its adaptive
// threshold. cap_frac < 1 makes single-tick threshold crossing unreachable
// by construction: the per-tick recurrent operator is a contraction, so
// divergence (runaway m) is impossible regardless of controller state.
// This is a constraint, not a control — it bounds worst-case gain before
// any feedback loop runs. (April 2026 death: controller oscillation +
// depression-dominant STDP — see PROJECT_THREAD.md.)
pub(crate) const RECURRENCE_DRIVE_CAP_FRAC: f32 = 0.9;

// ── Input-current normalization (T1.3) ──────────────────────────────
// Divisive (normalizing) saturation of a target's accumulated positive
// recurrent drive: each marginal is divided by (N + received), N = frac ×
// the target's adaptive threshold. Fan-in then grows sublinearly (~sqrt)
// in the number of converging sources instead of linearly, so an avalanche
// cannot run away even across multi-tick accumulation; composes with the
// T1.1 hard per-tick budget (both bounds apply). First source passes at
// full capped drive (received = 0 → factor 1). Structural bound, not a
// controller: the network hovers inside the window, never seeks it.
pub(crate) const INPUT_NORM_FRAC: f32 = 0.5;

// Membrane hierarchy: one base timescale, level multipliers are fixed
// from neuroscience (cortical gradient: V1 ~20ms, IT ~100ms, PFC ~300ms).
// base_half_life sets the trigram timescale; higher levels are multiples.
pub(crate) const BASE_HALF_LIFE: f32   = 69.0;  // trigram half-life in ticks
pub(crate) const WORD_HL_MULT: f32     = 2.0;   // word = 2× trigram (~139 ticks)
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
pub(crate) const SOMA_LEAK_ABSTRACTION: f32 = 0.9997;
pub(crate) const DENDRITE_LEAK: f32 = 0.85;
pub(crate) const REFRACTORY_TICKS: u8 = 5;
pub(crate) const STDP_WINDOW: u32 = 40;
pub(crate) const LTP_RATE: f32 = 0.015;
pub(crate) const LTD_RATE: f32 = 0.003;
// ── T1.2: three-factor eligibility trace (design doc). The LTP no longer
// mutates the weight directly — it bumps the edge's eligibility trace (NE-gated,
// co-activation-gated). A modulator (DA) then converts the trace to weight change
// (Δw = DA · e), giving the "delayed reward" the two-factor rule can't express.
// TRACE_DECAY: per-tick trace decay. 0.97 ⇒ ~23-tick half-life (design doc: ~30; tunable).
// TRACE_CAP: ceiling on the trace (safety limit; rarely reached — trace grows ~ltp_rate/co-fire).
pub(crate) const TRACE_DECAY: f32 = 0.97;
pub(crate) const TRACE_CAP: f32 = 1.0;
// TRACE_PRUNE_EPS: a trace below this is functionally dead (Δw = M·e is
// negligible next to the ltp_rate scale that bumps it); the decay phase
// zeroes it and drops its active-trace bookkeeping entry.
pub(crate) const TRACE_PRUNE_EPS: f32 = 1e-4;
pub(crate) const NOISE_AMP: f32 = 0.02;
pub(crate) const WEIGHT_CAP: f32 = 1.0;
pub(crate) const INPUT_STRENGTH: f32 = 1.2;
pub(crate) const SIM_THRESHOLD: f32 = 0.3;
pub(crate) const EMBED_DRIFT: f32 = 0.001;
pub(crate) const ACTIVE_EPSILON: f32 = 0.006; // seed; equilibrium_update derives as 0.4 × noise_amp
pub(crate) const SPONTANEOUS_RATE: f32 = 0.02; // fraction of neurons receiving mEPSP kick per tick (2% baseline preserves spontaneous ignition while reducing late wake reheating)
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
pub(crate) const E_K: f32 = -0.25;             // K⁺ reversal potential (Nernst)
                                     // Scaled to model operating range: rest=0, threshold≈0.25,
                                     // so E_K ≈ 1× threshold below rest (biology: ~15mV below V_rest)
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
// T1.3 activity floor: minimum eviction-viable (soma >= active_epsilon)
// members per column that lateral inhibition may not suppress below in a
// single tick. WTA carries a per-column budget of (viable - k) knockouts,
// shared across the column's firing neurons per tick; k = 0 disables the
// floor (legacy unbounded suppression). Makes total silence structurally
// unreachable. A bound on the operator, not a target — nothing drives
// activity toward k.
pub(crate) const WTA_FLOOR_K: usize = 2;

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

// ── T1.4: two-timescale controller (RECON/T1_4_two_timescale_design.md) ──
// Design constants, not config.json knobs (§7: constants only, T1.1/T1.3
// ParamMeta precedent). The fast layer (per-tick) is structurally bounded
// by T1.1/T1.2/T1.3; these shape the slow event-driven layer: two
// integrators (rate loop → threshold_floor, weight loop → plasticity
// scale), actuator separation — branching, growth, and mean edge count
// are measured, never actuated.
/// Symmetric measurement-window EMA (α = 0.2 → τ ≈ 5 updates ≈ 500 ticks).
/// Replaces April's asymmetric EMAs: speed moved from the integrator to
/// the measurement (less phase lag — the two-timescale fix).
pub(crate) const CTRL_MEASUREMENT_ALPHA: f32 = 0.2;
/// Integral time constant Ti = 2,400 ticks = 4 × L (L ≈ 600 ticks total
/// measurement delay: 100-tick sampling grid + 500-tick window EMA).
/// Åström/Ziegler–Nichols: Ti ≥ 4L for delay-dominated loops.
pub(crate) const CTRL_LOOP_TI: f32 = 2400.0;
/// Per-event dt clamp (anti-chatter guard on the integral accumulation).
pub(crate) const CTRL_DT_MAX: f32 = 1200.0;
/// Minimum inter-event interval T_min = 300 ticks (anti-chatter / Zeno
/// guard; event spacing never goes below this).
pub(crate) const CTRL_MIN_EVENT_INTERVAL: u32 = 300;
/// Rate-loop proportional gains — April's asymmetry KEPT (fast relief,
/// slow push), now step-capped so the asymmetry only shapes transient
/// approach speed (design §3.3).
pub(crate) const CTRL_KP_UP: f32 = 0.02;
pub(crate) const CTRL_KP_DOWN: f32 = 0.25;
/// Per-event step cap δ_max on the threshold floor.
pub(crate) const CTRL_STEP_MAX: f32 = 0.03;
/// Rate-loop actuation band: |rate_est − target| ≤ 0.02 → floor freezes
/// (the deadzone IS the hover window — astability framing).
pub(crate) const CTRL_RATE_BAND: f32 = 0.02;
/// Weight-loop actuation band (relative): |weight_est − target_w|/target_w ≤ 0.2.
pub(crate) const CTRL_WEIGHT_BAND_REL: f32 = 0.2;
/// Weight-loop proportional gain (KP_W) — symmetric.
pub(crate) const CTRL_WEIGHT_KP: f32 = 0.5;
/// Plasticity-scale actuator bounds (April's ltp_adj clamp, kept).
pub(crate) const CTRL_PLASTICITY_MIN: f32 = 0.2;
pub(crate) const CTRL_PLASTICITY_MAX: f32 = 3.0;
/// Recovery accumulator: one-way underfire memory, NOT a control loop
/// (no setpoint, no actuator feedback — a derived tracking value like
/// the window EMAs). T1.4 tests caught a design conflict: the original
/// plan derived the recovery lift from the rate integrator, but the
/// low-bound anti-windup (correct for the control integral) bleeds that
/// integral toward zero, erasing the lift exactly when the floor is
/// pinned and the network is starved. Fix: the lift gets its own
/// accumulator with its own time constant, immune to actuator clamps.
/// lift = EMA(deficit), deficit = clamp((target − rate)/target, 0, 1):
/// one-sided severity of underfiring. α = 0.05 per 100-tick sample
/// (τ ≈ 2,000 ticks, same order as Ti). Astability kept: lift → 1 only
/// asymptotically, so recovery approaches the seed gap but never fully
/// reaches it. Sleep bleeds it toward zero (April's validated rule).
pub(crate) const CTRL_RECOVERY_ALPHA: f32 = 0.05;
/// Sleep recovery bleed (April: recovery_drive → 0 during NREM, α = 0.35).
pub(crate) const CTRL_SLEEP_RECOVERY_BLEED: f32 = 0.35;
/// April's validated sleep behavior, kept: NREM bleeds the rate integral
/// toward zero and relaxes the floor toward the biological seed.
pub(crate) const CTRL_SLEEP_INTEGRAL_BLEED: f32 = 0.8;
pub(crate) const CTRL_SLEEP_FLOOR_DRIFT: f32 = 0.12;
/// Integrator safety clamps (April's ±0.5 rate clamp kept; weight-loop
/// clamp gives the scale saturation headroom: 1 − 0.5·(±1) − I ∈ [0.2, 3.0]).
pub(crate) const CTRL_RATE_INTEGRATOR_CLAMP: f32 = 0.5;
pub(crate) const CTRL_WEIGHT_INTEGRATOR_CLAMP: f32 = 2.0;

// (Thalamic gating constants removed — energy conservation naturally
// limits activation spread regardless of how many nodes are active.
// Input always enters at full strength; physics decides what survives.)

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
pub(crate) const SLEEP_REPLAY_INPUT_RATIO: f32 = 0.25; // NREM replay should weakly bias a sequence, not re-drive the full waking avalanche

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
pub(crate) const SLEEP_PRESSURE_THRESHOLD: f32 = 50.0;
pub(crate) const SLEEP_PRESSURE_PER_LTP: f32   = 0.002;  // per edge-weight increase event
pub(crate) const SLEEP_ARENA_FRAC: f32         = 0.70;   // 70% arena utilization → need compaction
// Up/down phase duration is now state-derived inside sleep_cycle().
// Only the total sleep budget remains explicit.

// ── Modality constants ───────────────────────────────────────────────
// The reduced emergence core is text-only, but the node keeps a raw
// modality byte for repr(C) compatibility and future extension.
pub(crate) const MOD_TEXT: u8  = 0;

/// Hierarchical soma leak: word-level constant
/// Mirrors the rostral-caudal gradient of membrane time constants in cortex.
pub(crate) const SOMA_LEAK_WORD: f32 = 0.995; // ~139-tick half-life — lexical level

// ── Diagnostic logging ───────────────────────────────────────────────
pub(crate) const LOG_INTERVAL: u32 = 100; // ticks between log entries (~100ms)
pub(crate) const LOG_DIR: &str = "logs";

// ── Web UI ───────────────────────────────────────────────────────────
pub(crate) const INDEX_HTML: &str = include_str!("index.html");
