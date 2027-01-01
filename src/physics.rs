// ── Physics engine ───────────────────────────────────────────────────

use std::collections::{HashMap, HashSet, VecDeque};

use crate::arena::*;
use crate::config::*;
use crate::constants::*;
use crate::types::*;
use crate::util::*;

// ══════════════════════════════════════════════════════════════════════
// T1.4 TWO-TIMESCALE CONTROLLER (RECON/T1_4_two_timescale_design.md)
// ══════════════════════════════════════════════════════════════════════
//
// The fast layer (per tick) is structurally bounded: T1.1 drive cap, T1.2
// three-factor plasticity, T1.3 WTA floor + input normalization +
// multiplicative LTD. This slow layer carries the homeostatic loops: two
// event-driven integrators, one per controlled variable, with actuator
// separation — branching, growth, and mean edge count are measured but
// never drive actuators (T1.5 may target them).
//
// Both integrators are event-driven with dwell (actuate only when the
// error leaves the band, never more often than T_min), carry a soft
// (saturating) setpoint error, and clamp against windup. The recovery
// lift is a one-way underfire accumulator (EMA of deficit) — NOT
// derived from the rate integrator: T1.4 tests caught that the
// low-bound anti-windup bleeds the control integral toward zero,
// erasing the lift exactly when the floor is pinned and the network is
// starved. The accumulator has its own time constant and is immune to
// actuator clamps. April's rule preserved: braking never inflates
// noise or input above the seed.

/// Soft setpoint error (saturating, findings_stabilization Q5): bounded
/// step for the P term, so a burst error can never slam the floor.
#[inline]
pub(crate) fn soft_rate_error(rate_est: f32, target: f32) -> f32 {
    0.1 * ((rate_est - target) / 0.1).tanh()
}

/// T1.4 rate loop step — pure function so tests drive the real code path.
/// Handles: leaky integral (event-spacing invariant), asymmetric P
/// (slow push / fast relief), per-event step cap, anti-windup clamp,
/// sleep bleed + seed relaxation. Returns the threshold_floor delta to
/// apply; the caller stores floor + delta and updates last_update_tick.
#[inline]
pub(crate) fn rate_loop_step(
    lp: &mut RateLoop,
    rate_est: f32,
    target: f32,
    dt_ticks: u32,
    old_floor: f32,
    is_sleeping: bool,
    kp_up: f32,
    kp_down: f32,
) -> f32 {
    if is_sleeping {
        // NREM: homeostasis suppressed — bleed the integral toward zero
        // and relax the floor toward the biological seed (April's
        // validated sleep behavior, kept).
        lp.integral *= CTRL_SLEEP_INTEGRAL_BLEED;
        return (THRESHOLD_FLOOR - old_floor) * CTRL_SLEEP_FLOOR_DRIFT;
    }
    let dt = (dt_ticks as f32).min(CTRL_DT_MAX);
    let e = soft_rate_error(rate_est, target);
    // April's asymmetry kept: slow push up, fast relief down. Both
    // directions share Ti, the step cap, and the trigger band — the
    // asymmetry only shapes transient approach speed (design §3.3).
    let kp = if e < 0.0 { kp_down } else { kp_up };
    // Leaky integrator: I ← e^{−dt/Ti}·I + e·dt/Ti. Event-spacing
    // invariant: I → e for any event spacing ≪ Ti (April's ×10·e
    // accumulating integral is gone).
    let i_decayed = lp.integral * (-dt / CTRL_LOOP_TI).exp();
    let i_new = i_decayed + e * dt / CTRL_LOOP_TI;
    // Per-event step cap (δ_max): even a saturated error moves the
    // actuator at most CTRL_STEP_MAX per event.
    let step = (kp * e + i_new).clamp(-CTRL_STEP_MAX, CTRL_STEP_MAX);
    // Anti-windup (Åström integrator clamping): when the floor is pinned
    // against the step direction, that event decays the integral instead
    // of accumulating it — release is immediate, no unwinding delay.
    let pinned = (old_floor <= 0.011 && step < 0.0) || (old_floor >= 0.999 && step > 0.0);
    lp.integral = if pinned { i_decayed } else { i_new };
    lp.integral = lp.integral.clamp(-CTRL_RATE_INTEGRATOR_CLAMP, CTRL_RATE_INTEGRATOR_CLAMP);
    step
}

/// T1.4 weight loop step — pure function. April's ratio+magnitude pair
/// (two error terms on one variable) collapsed into one scalar actuator:
/// the plasticity scale. Returns the scale (clamped to the actuator
/// bounds); the caller derives ltp = LTP_RATE·scale and
/// ltd = ltp / ltp_ltd_ratio (fixed BCM-style ratio, not a control
/// output). Symmetric gains, same integrator clamp on scale saturation.
#[inline]
pub(crate) fn weight_loop_step(
    lp: &mut WeightLoop,
    weight_est: f32,
    target_w: f32,
    dt_ticks: u32,
) -> f32 {
    let dt = (dt_ticks as f32).min(CTRL_DT_MAX);
    // Relative weight error, bounded to ±1 (soft by construction).
    let e_w = ((weight_est - target_w) / target_w).clamp(-1.0, 1.0);
    let i_decayed = lp.integral * (-dt / CTRL_LOOP_TI).exp();
    let i_new = i_decayed + e_w * dt / CTRL_LOOP_TI;
    let raw = 1.0 - CTRL_WEIGHT_KP * e_w - i_new;
    // Anti-windup on scale saturation: when the scale is pinned against
    // its bound, that event decays the integral instead of winding up.
    let pinned = (raw >= CTRL_PLASTICITY_MAX && i_new < i_decayed)
        || (raw <= CTRL_PLASTICITY_MIN && i_new > i_decayed);
    lp.integral = if pinned { i_decayed } else { i_new };
    lp.integral = lp.integral.clamp(-CTRL_WEIGHT_INTEGRATOR_CLAMP, CTRL_WEIGHT_INTEGRATOR_CLAMP);
    (1.0 - CTRL_WEIGHT_KP * e_w - lp.integral).clamp(CTRL_PLASTICITY_MIN, CTRL_PLASTICITY_MAX)
}

/// Event trigger (Tabuada 2007): actuate only when the error leaves the
/// band AND the dwell (T_min) since the last event has elapsed —
/// anti-chatter / Zeno guard. Inside the band the actuator freezes: the
/// system hovers in a window, it does not converge to a fixed point
/// (astability framing — the deadzone IS the hover window).
#[inline]
pub(crate) fn ctrl_trigger_fires(error: f32, band: f32, tick: u32, last_update: u32) -> bool {
    error.abs() > band && tick.saturating_sub(last_update) >= CTRL_MIN_EVENT_INTERVAL
}

/// Recovery lift: the rate loop's one-way underfire accumulator
/// (RateLoop.recovery), an EMA of the deficit clamp((target − rate)/
/// target, 0, 1). Sustained underfiring → deficit → 1 → lift → 1 only
/// asymptotically (astability: recovery approaches, never fully
/// reaches, the seed gap — the network keeps searching). NOT a control
/// loop: no setpoint, no actuator feedback — a derived tracking value
/// like the window EMAs, updated every sample in equilibrium_update.
#[inline]
pub(crate) fn recovery_lift(recovery: f32) -> f32 {
    recovery.clamp(0.0, 1.0)
}
// ══════════════════════════════════════════════════════════════════════
// EQUILIBRIUM UPDATER — T1.4 two-timescale controller
// ══════════════════════════════════════════════════════════════════════
//
// Runs every ~100 ticks (fixed sampling grid — keeps measurement delay
// analyzable and sampling cost bounded). The fast layer (per tick) is
// structurally bounded: T1.1 drive cap, T1.2 three-factor plasticity,
// T1.3 WTA floor + input normalization + multiplicative LTD. The slow
// layer is two event-driven loops with actuator separation:
//
//   RATE LOOP    firing rate → threshold_floor        (only homeostatic loop)
//   WEIGHT LOOP  signed mean weight → plasticity scale (only plasticity loop)
//
// Branching ratio, edge growth, and mean edge count are MEASURED but
// never actuate (T1.5 targets them). The stability_profile gain
// scheduler is deleted: with the fast layer bounded, the slow loops are
// structurally stable (oscillation test, design §5.5).

/// Compute derived parameters from current system state.
/// Writes directly into `cfg()` atomics so tick() picks them up immediately.
pub(crate) unsafe fn equilibrium_update(
    node_ptr: *mut Node, node_count: usize,
    edge_ptr: *mut Edge,
    tick_n: u32, recent_window: &WindowStats, is_sleeping: bool, eq: &mut EquilibriumState,
) {
    if node_count == 0 { return; }

    // ── Sample population firing rate + mean weight ──────────────────
    let sample_size = node_count.min(5_000);
    let step = if node_count <= sample_size { 1 } else { node_count / sample_size };
    let start = if step > 1 { rand_usize(step) } else { 0 };
    let mut recently_fired: usize = 0;
    let mut sampled: usize = 0;
    let mut sum_w_abs: f64 = 0.0;
    let mut sum_w_signed: f64 = 0.0;
    let mut edge_count_total: usize = 0;

    let mut i = start;
    while i < node_count {
        let n = &*node_ptr.add(i);
        sampled += 1;
        if n.last_spike > 0 && tick_n.saturating_sub(n.last_spike) < 100 {
            recently_fired += 1;
        }
        let ec = n.edge_count as usize;
        let off = n.edge_offset as usize;
        for ei in 0..ec {
            let e = &mut *edge_ptr.add(off + ei);
            if !e.weight.is_finite() {
                e.weight = 0.0;
                continue;
            }
            let w = e.weight;
            sum_w_abs += w.abs() as f64;
            sum_w_signed += w as f64;
            edge_count_total += 1;
        }
        i += step;
    }

    let current_rate = if sampled > 0 { recently_fired as f32 / sampled as f32 } else { 0.0 };
    let current_mean_w = if edge_count_total > 0 { (sum_w_abs / edge_count_total as f64) as f32 } else { 0.1 };
    let current_signed_w = if edge_count_total > 0 { (sum_w_signed / edge_count_total as f64) as f32 } else { 0.1 };
    let current_branching = if recent_window.fired > 0 {
        recent_window.wakeups as f32 / recent_window.fired as f32
    } else {
        TARGET_BRANCHING_RATIO
    };
    let current_edge_growth = if recent_window.fired > 0 {
        recent_window.new_edges as f32 / recent_window.fired as f32
    } else {
        0.0
    };

    // ── Symmetric window estimates (α = 0.2 → τ ≈ 500 ticks) ─────────
    // T1.4: April's asymmetric EMAs (fr 0.05/0.1, br 0.2/0.05 — τ ≈ 2,000
    // ticks of measurement lag) replaced by symmetric windows. Speed
    // moved from the integrator to the measurement: less phase lag, which
    // is exactly the two-timescale fix (design §3.2).
    let alpha = CTRL_MEASUREMENT_ALPHA;
    eq.smoothed_firing_rate += (current_rate - eq.smoothed_firing_rate) * alpha;
    eq.smoothed_branching_ratio += (current_branching - eq.smoothed_branching_ratio) * alpha;
    eq.smoothed_edge_growth += (current_edge_growth - eq.smoothed_edge_growth) * alpha;
    eq.smoothed_mean_weight += (current_mean_w - eq.smoothed_mean_weight) * alpha;
    eq.smoothed_signed_weight += (current_signed_w - eq.smoothed_signed_weight) * alpha;

    let c = cfg();

    // ── Mean edge count: measured, never actuates ─────────────────────
    // tick() reads mean_ec for per-neuron connectivity scaling; T1.5 may
    // target it as a controlled variable. April's structural_pressure
    // (a control input) is deleted.
    let mean_ec = if sampled > 0 { edge_count_total as f32 / sampled as f32 } else { 1.0 };
    af32_store(&c.mean_ec, mean_ec);

    // ── Rate loop: firing rate → threshold_floor (only homeostatic loop) ──
    // Event-driven (Tabuada 2007): actuate only when the error leaves the
    // band, with a T_min dwell (anti-chatter / Zeno guard). April's
    // fixed 100-tick actuation grid was a periodic sampler — a classic
    // limit-cycle source in delay loops; event-driven actuation removes
    // the periodic excitation. Inside the band the floor freezes: the
    // system hovers in a window, it does not converge to a fixed point.
    let target_rate = c.target_firing_rate();
    let rate_error = eq.smoothed_firing_rate - target_rate;
    let old_floor = c.threshold_floor();
    let rate_dt = tick_n.saturating_sub(eq.rate_loop.last_update_tick);
    // Sleep always actuates (integral bleed + seed relaxation); wake
    // actuates on the band trigger.
    if is_sleeping || ctrl_trigger_fires(rate_error, CTRL_RATE_BAND, tick_n, eq.rate_loop.last_update_tick) {
        let delta = rate_loop_step(
            &mut eq.rate_loop,
            eq.smoothed_firing_rate,
            target_rate,
            rate_dt,
            old_floor,
            is_sleeping,
            CTRL_KP_UP,
            CTRL_KP_DOWN,
        );
        // Hard clamp, NOT soft_clamp (April's finding kept: the sigmoid
        // soft_clamp's exponential tails create a bistable trap at the
        // bounds; a simple clamp preserves linear dynamics throughout).
        af32_store(&c.threshold_floor, (old_floor + delta).clamp(0.01, 1.0));
        eq.rate_loop.last_update_tick = tick_n;
    }

    // ── Recovery accumulator (one-way underfire memory, not a loop) ──
    // Updated EVERY sample (like the window EMAs — a derived tracking
    // value, not an event-driven integrator). Deficit is the one-sided
    // severity of underfiring: 0 at/above target, → 1 in total silence.
    // Sleep bleeds it toward zero (April's validated rule). Immune to
    // actuator clamps — that is the whole point: the low-bound
    // anti-windup on the control integral must not erase the recovery
    // signal when the floor is pinned and the network is starved.
    let deficit = ((target_rate - eq.smoothed_firing_rate) / target_rate)
        .clamp(0.0, 1.0);
    if is_sleeping {
        eq.rate_loop.recovery *= 1.0 - CTRL_SLEEP_RECOVERY_BLEED;
    } else {
        eq.rate_loop.recovery += (deficit - eq.rate_loop.recovery) * CTRL_RECOVERY_ALPHA;
    }

    // ── Weight loop: signed mean weight → plasticity scale (only
    //    plasticity loop) ── April drove ratio AND magnitude from two
    //    independent error terms on one variable (redundant coupling);
    //    collapsed to one integrator → one scalar actuator. The LTP:LTD
    //    ratio is a fixed biological parameter (BCM-style), not a control
    //    output. T1.3's live run showed sign-preserving LTD heals E/I
    //    imbalance under feeding; the magnitude actuator preserves that.
    let target_w = c.target_mean_weight().max(0.01); // avoid div-by-zero
    let weight_error = (eq.smoothed_signed_weight - target_w) / target_w;
    let weight_dt = tick_n.saturating_sub(eq.weight_loop.last_update_tick);
    if ctrl_trigger_fires(weight_error, CTRL_WEIGHT_BAND_REL, tick_n, eq.weight_loop.last_update_tick) {
        let scale = weight_loop_step(&mut eq.weight_loop, eq.smoothed_signed_weight, target_w, weight_dt);
        let ltp = (LTP_RATE * scale).clamp(0.001, 0.1);
        let ltd = (ltp / c.ltp_ltd_ratio()).clamp(0.0005, 0.05);
        af32_store(&c.ltp_rate, ltp);
        af32_store(&c.ltd_rate, ltd);
        eq.weight_loop.last_update_tick = tick_n;
    }
    // Sampling cap is fixed now (April scheduled it by load; T1.4 does not).
    c.ltp_sample_cap.store(LTP_SAMPLE_CAP, std::sync::atomic::Ordering::Relaxed);

    // ── Derived feedforward tracking values (no feedback loop) ────────
    // April's scheduled gains (exploratory_scale, recurrent_scale) are
    // deleted — noise/input/reverb are derived tracking values: fixed
    // ratios of the slow state. Recovery lift comes from the one-way
    // underfire accumulator (EMA of deficit, own time constant) — NOT
    // the control integral: the low-bound anti-windup bleeds the
    // integral toward zero, which would erase the lift exactly when the
    // floor is pinned and the network is starved (caught by the T1.4
    // burst/collapse test). April's rule preserved: braking must NEVER
    // inflate noise or input above seed.
    let new_floor = c.threshold_floor();
    let drive_seed = new_floor.min(THRESHOLD_FLOOR);
    let lift = recovery_lift(eq.rate_loop.recovery);
    let drive_floor = drive_seed + (THRESHOLD_FLOOR - drive_seed) * lift;
    let new_noise = (drive_floor * c.noise_fraction()).max(crate::constants::MIN_NOISE_AMP);
    af32_store(&c.noise_amp, new_noise);
    af32_store(&c.input_strength, drive_floor * c.input_ratio());

    // ── Active-set entry threshold tracks noise amplitude ─────────────
    // The "meaningful depolarization" threshold must scale with intrinsic
    // channel noise — a neuron in a noisy environment needs more charge to
    // be distinguished from baseline fluctuations. The same Nav/Kv kinetics
    // produce both the noise and the detection threshold.
    // At 0.4×noise_amp, ~60% of spontaneous kicks (rand > 0.4) exceed the
    // gate. This is the computational tracking threshold, not a physical
    // barrier — most membrane fluctuations are worth tracking.
    af32_store(&c.active_epsilon, (new_noise * 0.4).clamp(0.003, 0.05));

    // ── 1. Soma leak hierarchy from base_half_life ───────────────────
    // leak = exp(-ln2 / half_life)
    let bhl = c.base_half_life();
    let leak_from_hl = |hl: f32| -> f32 { (-0.693147 / hl).exp() };
    af32_store(&c.soma_leak_trigram,     leak_from_hl(bhl));
    af32_store(&c.soma_leak_word,        leak_from_hl(bhl * WORD_HL_MULT));
    af32_store(&c.soma_leak_abstraction, leak_from_hl(bhl * ABSTRACT_HL_MULT));

    // ── 2. Reverb boost tracks mean weight ───────────────────────────
    // Derived tracking value (April scheduled it by load; T1.4 does not).
    let new_reverb = (eq.smoothed_mean_weight * c.reverb_fraction())
        .clamp(0.0, 0.05);
    af32_store(&c.reverb_boost, new_reverb);

    // ── 3. Neurogenesis cofire_frac from firing statistics ────────────
    // Expected co-firing by chance = firing_rate (binomial mean).
    // Threshold = mean + N×σ so only statistically significant clusters
    // trigger neurogenesis.
    let p = eq.smoothed_firing_rate.max(0.01);
    let avg_col = (node_count / REGION_COUNT).max(10) as f32;
    let sigma = (p * (1.0 - p) / avg_col).sqrt();
    let stat_threshold = (p + c.neurogenesis_sigma() * sigma).clamp(0.05, 0.50);
    af32_store(&c.neurogenesis_cofire_frac, stat_threshold);

    // ── 4. Abstraction wiring weights track network norms ────────────
    let mw = eq.smoothed_mean_weight.max(0.01);
    af32_store(&c.abstraction_soma_w, (mw * c.abstraction_w_ratio()).clamp(0.01, 0.5));
    af32_store(&c.abstraction_dend_w, (mw * c.abstraction_d_ratio()).clamp(0.01, 0.5));

}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, MutexGuard};

    use super::*;
    use crate::config::{BrainConfig, CFG};

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn test_guard() -> MutexGuard<'static, ()> {
        TEST_LOCK.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn build_nodes(tick_n: u32, recently_fired: usize, total: usize) -> Vec<Node> {
        let mut nodes = vec![Node {
            soma: 0.0,
            dendrite: 0.0,
            pre_dendrite: 0.0,
            refractory: 0,
            sign: 1,
            _pad1: [0; 2],
            fire_count: 0,
            last_spike: 0,
            region: 0,
            pos: [0.0; DIM],
            edge_offset: 0,
            edge_count: 0,
            edge_cap: 0,
            text: [0; TEXT_LEN],
            text_len: 0,
            modality: MOD_TEXT,
            _pad2: [0; 2],
        }; total];

        for node in nodes.iter_mut().take(recently_fired.min(total)) {
            node.last_spike = tick_n - 1;
        }

        nodes
    }

    fn build_nodes_with_edges(
        tick_n: u32,
        recently_fired: usize,
        total: usize,
        edge_count: usize,
        weight: f32,
    ) -> (Vec<Node>, Vec<Edge>) {
        let mut nodes = build_nodes(tick_n, recently_fired, total);
        let edge_count = edge_count.min(total.saturating_sub(1));
        if edge_count == 0 {
            return (nodes, vec![Edge { target: 0, weight: 0.0, eligibility: 0.0 }]);
        }

        let mut edges = Vec::with_capacity(total * edge_count);
        for (idx, node) in nodes.iter_mut().enumerate() {
            node.edge_offset = edges.len() as u32;
            node.edge_count = edge_count as u16;
            node.edge_cap = edge_count as u16;
            for edge_idx in 0..edge_count {
                let target = (idx + edge_idx + 1) % total;
                edges.push(Edge {
                    target: edge_encode(target, 0),
                    weight,
                    eligibility: 0.0,
                });
            }
        }

        (nodes, edges)
    }

    fn run_case(
        window: WindowStats,
        recently_fired: usize,
        is_sleeping: bool,
        iterations: usize,
        edge_count: usize,
        weight: f32,
    ) -> (f32, f32, f32, f32, f32, EquilibriumState) {
        let cfg = CFG.get_or_init(BrainConfig::new);
        cfg.reset_all();

        let mut tick_n = 1_000;
        let mut eq = EquilibriumState::new();

        for _ in 0..iterations.max(1) {
            let (mut nodes, mut edges) = if edge_count > 0 {
                build_nodes_with_edges(tick_n, recently_fired, 100, edge_count, weight)
            } else {
                (
                    build_nodes(tick_n, recently_fired, 100),
                    vec![Edge { target: 0, weight: 0.0, eligibility: 0.0 }],
                )
            };
            unsafe {
                equilibrium_update(
                    nodes.as_mut_ptr(),
                    nodes.len(),
                    edges.as_mut_ptr(),
                    tick_n,
                    &window,
                    is_sleeping,
                    &mut eq,
                );
            }
            tick_n += 100;
        }

        (
            cfg.threshold_floor(),
            cfg.input_strength(),
            cfg.noise_amp(),
            cfg.ltp_rate(),
            cfg.ltd_rate(),
            eq,
        )
    }

    // ══════════════════════════════════════════════════════════════════
    // T1.4 acceptance tests (design §5; RECON/T1_4_two_timescale_design.md)
    // ══════════════════════════════════════════════════════════════════

    /// Actuator separation: branching and growth measurements must not move
    /// ANY actuator (floor, LTP, LTD) when rate/weight conditions match.
    #[test]
    fn controller_does_not_schedule_on_branching_or_growth() {
        let _guard = test_guard();

        // Identical rate/weight conditions, differing only in the
        // branching/growth measurements. T1.4: these quantities are
        // measured but never drive actuators.
        let calm = WindowStats { fired: 100, wakeups: 100, new_edges: 5, ..Default::default() };
        let hot = WindowStats { fired: 100, wakeups: 300, new_edges: 25, ..Default::default() };

        // Rate 0 and weight 0 are both far out of band, so both loops
        // actually actuate — the equality assertions below are about real
        // movement, not frozen defaults.
        let (a_floor, _a_in, _a_n, a_ltp, a_ltd, a_eq) = run_case(calm, 0, false, 6, 96, 0.0);
        let (b_floor, _b_in, _b_n, b_ltp, b_ltd, b_eq) = run_case(hot, 0, false, 6, 96, 0.0);

        // Measurements differ (the windows really did differ)...
        assert!(b_eq.smoothed_branching_ratio > a_eq.smoothed_branching_ratio);
        assert!(b_eq.smoothed_edge_growth > a_eq.smoothed_edge_growth);
        // ...but no actuator moved differently.
        assert_eq!(a_floor, b_floor);
        assert_eq!(a_ltp, b_ltp);
        assert_eq!(a_ltd, b_ltd);
        // Non-triviality: both loops actually actuated.
        assert!(a_floor < THRESHOLD_FLOOR, "rate loop must relieve the floor under silence");
        assert!(a_ltp > LTP_RATE, "weight loop must boost LTP under weight deficit");
    }

    /// Wake silence winds the recovery accumulator up → lift rises →
    /// floor relieved below seed. Sleep bleeds the accumulator and
    /// relaxes the floor toward seed — no relief above seed (April's rule).
    #[test]
    fn sleep_relaxes_floor_and_bleeds_integral_vs_wake() {
        let _guard = test_guard();

        let window = WindowStats { fired: 100, wakeups: 80, new_edges: 4, ..Default::default() };

        // Wake silence: 12 samples ≈ 1,200 ticks, several events.
        let (wake_floor, wake_input, wake_noise, _wl, _wd, wake_eq) =
            run_case(window.clone(), 0, false, 12, 0, 0.0);
        assert!(wake_eq.rate_loop.integral < 0.0,
            "wake silence must wind the integrator negative");
        assert!(wake_eq.rate_loop.recovery > 0.2,
            "recovery lift must rise during sustained wake silence");
        assert!(wake_floor < THRESHOLD_FLOOR,
            "wake relief must push the floor below seed");
        assert!(wake_noise >= MIN_NOISE_AMP);
        assert!(wake_input > 0.0);

        // Sleep: integral bleeds toward zero, floor relaxes toward seed.
        let cfg = CFG.get_or_init(BrainConfig::new);
        cfg.reset_all();
        af32_store(&cfg.threshold_floor, 0.10);
        let mut eq = EquilibriumState::new();
        eq.rate_loop.integral = -0.3;
        let mut tick_n = 1_000;
        let mut edges = vec![Edge { target: 0, weight: 0.0, eligibility: 0.0 }];
        for _ in 0..4 {
            let mut nodes = build_nodes(tick_n, 0, 100);
            unsafe {
                equilibrium_update(
                    nodes.as_mut_ptr(),
                    nodes.len(),
                    edges.as_mut_ptr(),
                    tick_n,
                    &window,
                    true,
                    &mut eq,
                );
            }
            tick_n += 100;
        }
        assert!(eq.rate_loop.integral > -0.3, "sleep must bleed the integral toward zero");
        assert!(eq.rate_loop.integral <= 0.0);
        assert!(cfg.threshold_floor() > 0.10, "sleep must relax the floor toward seed");
        assert!(cfg.threshold_floor() <= THRESHOLD_FLOOR + 1e-6);
        // No relief above seed during sleep (April's validated rule).
        assert!(cfg.noise_amp() <= MIN_NOISE_AMP.max(THRESHOLD_FLOOR * cfg.noise_fraction()) + 1e-6);
        assert!(cfg.input_strength() <= THRESHOLD_FLOOR * cfg.input_ratio() + 1e-6);
    }

    /// Burst → floor pushed up (slow push, step-capped). Collapse →
    /// recovery accumulator winds up, drive recovers toward seed but
    /// never above it.
    #[test]
    fn burst_then_collapse_recovers_drive_via_integrator() {
        let _guard = test_guard();

        let cfg = CFG.get_or_init(BrainConfig::new);
        cfg.reset_all();

        let window = WindowStats { fired: 100, wakeups: 320, new_edges: 5, ..Default::default() };

        // Burst phase: 60% firing → floor pushed up slowly.
        let mut tick_n = 1_000;
        let mut eq = EquilibriumState::new();
        for _ in 0..4 {
            let (mut nodes, mut edges) =
                build_nodes_with_edges(tick_n, 60, 100, 96, TARGET_MEAN_WEIGHT);
            unsafe {
                equilibrium_update(
                    nodes.as_mut_ptr(),
                    nodes.len(),
                    edges.as_mut_ptr(),
                    tick_n,
                    &window,
                    false,
                    &mut eq,
                );
            }
            tick_n += 100;
        }
        let floor_after_burst = cfg.threshold_floor();
        assert!(floor_after_burst > THRESHOLD_FLOOR,
            "burst must push the floor up (slow push)");

        // Collapse phase: sustained silence unwinds the burst charge.
        for _ in 0..100 {
            let (mut nodes, mut edges) =
                build_nodes_with_edges(tick_n, 0, 100, 96, TARGET_MEAN_WEIGHT);
            unsafe {
                equilibrium_update(
                    nodes.as_mut_ptr(),
                    nodes.len(),
                    edges.as_mut_ptr(),
                    tick_n,
                    &window,
                    false,
                    &mut eq,
                );
            }
            tick_n += 100;
        }

        assert!(eq.rate_loop.integral < 0.0,
            "integral must unwind to negative after the burst");
        assert!(eq.rate_loop.recovery > 0.2,
            "recovery lift must rise after collapse");
        // Drive recovers toward seed: above the channel-noise floor
        // (recovery engaged), never above the biological seed.
        assert!(cfg.noise_amp() > MIN_NOISE_AMP,
            "drive must recover above the channel-noise floor");
        assert!(cfg.noise_amp() <= MIN_NOISE_AMP.max(THRESHOLD_FLOOR * cfg.noise_fraction()) + 1e-6);
        assert!(cfg.input_strength() > 0.0);
        assert!(cfg.input_strength() <= THRESHOLD_FLOOR * cfg.input_ratio() + 1e-6);
    }

    /// Event trigger: fires only when the error leaves the band AND the
    /// T_min dwell elapsed. Closed-loop check: sustained out-of-band
    /// error at 100-tick sampling → actuation spacing ≥ T_min.
    #[test]
    fn event_trigger_respects_band_and_min_interval() {
        let _guard = test_guard();

        // In band → never fires (the deadzone IS the hover window).
        assert!(!ctrl_trigger_fires(0.01, CTRL_RATE_BAND, 10_000, 0));
        assert!(!ctrl_trigger_fires(-CTRL_RATE_BAND, CTRL_RATE_BAND, 10_000, 0));
        // Out of band → fires once the dwell elapsed.
        assert!(ctrl_trigger_fires(0.021, CTRL_RATE_BAND, 10_000, 0));
        assert!(ctrl_trigger_fires(-0.07, CTRL_RATE_BAND, 10_000, 9_000));
        // Dwell guard: no fire within T_min of the last event.
        assert!(!ctrl_trigger_fires(0.07, CTRL_RATE_BAND, 10_100, 10_000));
        assert!(!ctrl_trigger_fires(0.07, CTRL_RATE_BAND, 10_299, 10_000));
        assert!(ctrl_trigger_fires(0.07, CTRL_RATE_BAND, 10_300, 10_000));

        // Closed-loop: rate 0 → sustained out-of-band error.
        let cfg = CFG.get_or_init(BrainConfig::new);
        cfg.reset_all();
        let mut eq = EquilibriumState::new();
        let window = WindowStats { fired: 100, wakeups: 80, new_edges: 4, ..Default::default() };
        let mut edges = vec![Edge { target: 0, weight: 0.0, eligibility: 0.0 }];
        let mut actuation_ticks: Vec<u32> = Vec::new();
        let mut tick_n = 1_000;
        for _ in 0..20 {
            let before = cfg.threshold_floor();
            let mut nodes = build_nodes(tick_n, 0, 100);
            unsafe {
                equilibrium_update(
                    nodes.as_mut_ptr(),
                    nodes.len(),
                    edges.as_mut_ptr(),
                    tick_n,
                    &window,
                    false,
                    &mut eq,
                );
            }
            let after = cfg.threshold_floor();
            if (after - before).abs() > 1e-7 {
                actuation_ticks.push(tick_n);
            }
            tick_n += 100;
        }
        assert!(!actuation_ticks.is_empty(), "sustained out-of-band error must actuate");
        for w in actuation_ticks.windows(2) {
            assert!(w[1] - w[0] >= CTRL_MIN_EVENT_INTERVAL,
                "event spacing must respect T_min: {} → {}", w[0], w[1]);
        }
    }

    /// Anti-windup (Åström integrator clamping): at a pinned actuator
    /// bound the integral decays instead of accumulating, so release is
    /// immediate. Contrast: a wound-up integral keeps pushing for many
    /// events after release — the windup delay the clamp prevents.
    #[test]
    fn integrator_clamp_prevents_windup_at_floor_saturation() {
        let _guard = test_guard();

        // Sustained overfire with the floor pinned at the high clamp.
        let mut lp = RateLoop { integral: 0.0, recovery: 0.0, last_update_tick: 0 };
        let mut floor = 0.999;
        for _ in 0..10 {
            let step = rate_loop_step(
                &mut lp,
                0.5,
                TARGET_FIRING_RATE,
                300,
                floor,
                false,
                CTRL_KP_UP,
                CTRL_KP_DOWN,
            );
            assert!(lp.integral.abs() < 0.05, "integral must not wind up at the high clamp");
            floor = (floor + step).clamp(0.01, 1.0);
        }
        assert!(floor >= 0.99, "floor stays pinned at the high clamp");

        // Release to silence: recovery must start immediately — the first
        // release event already pushes down (no unwinding delay).
        let floor_before_release = floor;
        let mut floor2 = floor;
        let mut negative_steps = 0;
        for _ in 0..3 {
            let step = rate_loop_step(
                &mut lp,
                0.0,
                TARGET_FIRING_RATE,
                300,
                floor2,
                false,
                CTRL_KP_UP,
                CTRL_KP_DOWN,
            );
            if step < 0.0 {
                negative_steps += 1;
            }
            floor2 = (floor2 + step).clamp(0.01, 1.0);
            assert!(lp.integral.abs() < 0.1);
        }
        assert!(negative_steps >= 2, "floor must start recovering immediately after release");
        assert!(floor2 < floor_before_release - 0.02, "floor must drop promptly after release");

        // Contrast: April-style wound-up integral at the ±0.5 clamp keeps
        // pushing the floor up for many events after release.
        let mut wound = RateLoop { integral: CTRL_RATE_INTEGRATOR_CLAMP, recovery: 0.0, last_update_tick: 0 };
        let mut floor_w = 1.0;
        let mut positive_steps = 0;
        for _ in 0..5 {
            let step = rate_loop_step(
                &mut wound,
                0.0,
                TARGET_FIRING_RATE,
                300,
                floor_w,
                false,
                CTRL_KP_UP,
                CTRL_KP_DOWN,
            );
            if step > 0.0 {
                positive_steps += 1;
            }
            floor_w = (floor_w + step).clamp(0.01, 1.0);
        }
        assert!(positive_steps >= 3,
            "windup delay: a saturated integral keeps pushing up after release");
    }

    /// Oscillation test (design §5): closed-loop discrete simulation of
    /// the rate loop on a reduced first-order plant (rate follows
    /// excitability = SEED/floor, τ = 50 ticks), 100-tick sampling,
    /// symmetric EMA measurement — driving the REAL rate_loop_step +
    /// ctrl_trigger_fires code path with the REAL constants. Burst
    /// perturbation at t = 5,000, then release.
    ///
    /// April's controller would ring here: asymmetric measurement EMAs
    /// (τ ≈ 2,000) + uncapped ×10·e integral + periodic 100-tick
    /// actuation = limit cycle. The T1.4 loop must settle without
    /// sustained ringing, and the asymmetric gains must not ring harder
    /// than symmetric ones (same oscillation count).
    #[test]
    fn slow_controller_does_not_oscillate_with_asymmetric_gains() {
        let _guard = test_guard();

        fn simulate(kp_up: f32, kp_down: f32) -> (i32, bool, bool, f32) {
            // Returns (ring_count, settled_in_2x_band_by_20k, floor_stayed_bounded, final_rate).
            let target = TARGET_FIRING_RATE;
            let mut floor = THRESHOLD_FLOOR;
            let mut rate = target;
            let mut rate_est = target;
            let mut lp = RateLoop { integral: 0.0, recovery: 0.0, last_update_tick: 0 };

            let mut ring_count = 0i32;
            let mut last_sign = 0i32;
            let mut floor_bounded = true;
            let mut settled_by_20k = false;

            for tick in 1..=25_000u32 {
                // ── Plant: first-order relaxation toward excitability-scaled target
                let plant_target = if (5_000..5_300).contains(&tick) {
                    0.3 // forced burst
                } else {
                    target * (THRESHOLD_FLOOR / floor)
                };
                rate += (plant_target - rate) / 50.0;

                if !(0.01..=1.0).contains(&floor) {
                    floor_bounded = false;
                }

                // ── Sample + actuate check every 100 ticks ──
                if tick % 100 == 0 {
                    rate_est += (rate - rate_est) * CTRL_MEASUREMENT_ALPHA;
                    let error = rate_est - target;

                    // Ringing metric: sign changes of (rate − target) after
                    // the burst, deadbanded to the actuation band (sub-band
                    // jitter is not ringing).
                    if tick > 5_300 {
                        let s = if rate > target + CTRL_RATE_BAND { 1 }
                                else if rate < target - CTRL_RATE_BAND { -1 }
                                else { 0 };
                        if s != 0 {
                            if last_sign != 0 && s != last_sign {
                                ring_count += 1;
                            }
                            last_sign = s;
                        }
                    }

                    // Settling: within 2× band of target by t = 20,000.
                    if tick == 20_000 {
                        settled_by_20k = (rate - target).abs() <= 2.0 * CTRL_RATE_BAND;
                    }

                    // ── The real rate-loop code path ──
                    let dt = tick.saturating_sub(lp.last_update_tick);
                    if ctrl_trigger_fires(error, CTRL_RATE_BAND, tick, lp.last_update_tick) {
                        let delta = rate_loop_step(
                            &mut lp,
                            rate_est,
                            target,
                            dt,
                            floor,
                            false,
                            kp_up,
                            kp_down,
                        );
                        floor = (floor + delta).clamp(0.01, 1.0);
                        lp.last_update_tick = tick;
                    }
                }
            }

            (ring_count, settled_by_20k, floor_bounded, rate)
        }

        let (ring_asym, settled_asym, bounded_asym, final_rate_asym) =
            simulate(CTRL_KP_UP, CTRL_KP_DOWN);
        let (ring_sym, settled_sym, bounded_sym, _) = simulate(0.135, 0.135);

        // (a) rate returns within 2× band of target within 20,000 ticks
        assert!(settled_asym, "rate must settle within 2× band by t=20,000 (asymmetric gains)");
        assert!(settled_sym, "rate must settle within 2× band by t=20,000 (symmetric gains)");
        // (b) no sustained ringing after the burst
        assert!(ring_asym <= 3, "asymmetric gains must not limit-cycle (ring_count = {ring_asym})");
        assert!(ring_sym <= 3, "symmetric gains must not limit-cycle (ring_count = {ring_sym})");
        // (c) threshold stays in [0.01, 1.0]
        assert!(bounded_asym && bounded_sym, "threshold must stay in [0.01, 1.0]");
        // (d) asymmetric gains do not create a limit cycle symmetric
        //     gains wouldn't (same oscillation count).
        assert_eq!(ring_asym, ring_sym, "asymmetric gains must not create extra oscillation");
        // Sanity: final rate near target.
        assert!((final_rate_asym - TARGET_FIRING_RATE).abs() < 2.0 * CTRL_RATE_BAND);
    }

    #[test]
    fn wta_drive_ratio_uses_pre_spike_soma() {
        let ratio = wta_drive_ratio(1.2, 1.0);

        assert!(ratio > 1.0);
        assert_eq!(wta_drive_ratio(-0.05, 1.0), 0.5);
    }

    /// Sleep update: integral bleeds toward zero, floor relaxes toward
    /// seed, drive stays seed-bounded. (April's validated sleep behavior.)
    #[test]
    fn sleep_updates_bleed_controller_state_instead_of_winding_it_up() {
        let _guard = test_guard();

        let cfg = CFG.get_or_init(BrainConfig::new);
        cfg.reset_all();
        af32_store(&cfg.threshold_floor, 0.15);

        let window = WindowStats { fired: 100, wakeups: 80, new_edges: 4, ..Default::default() };
        let mut eq = EquilibriumState::new();
        eq.rate_loop.integral = -0.4;
        let mut tick_n = 1_000;
        let mut edges = vec![Edge { target: 0, weight: 0.0, eligibility: 0.0 }];
        let mut nodes = build_nodes(tick_n, 0, 100);

        unsafe {
            equilibrium_update(
                nodes.as_mut_ptr(),
                nodes.len(),
                edges.as_mut_ptr(),
                tick_n,
                &window,
                true,
                &mut eq,
            );
        }
        tick_n += 100;

        // Sleep bleeds the integral toward zero (April's validated bleed)
        // and never winds it up further.
        assert!(eq.rate_loop.integral > -0.4);
        assert!(eq.rate_loop.integral <= 0.0);
        // The floor relaxes toward seed (stays in (0.1, seed]).
        assert!(cfg.threshold_floor() > 0.1);
        assert!(cfg.threshold_floor() <= THRESHOLD_FLOOR + 1e-6);
        // Drive stays seed-bounded and never below the channel-noise floor.
        assert!(cfg.noise_amp() >= MIN_NOISE_AMP);
        assert!(cfg.input_strength() > 0.0);
        assert!(tick_n > 1_000);
    }

    // ── T1.1: structural contraction (per-tick recurrent drive budget) ──

    #[test]
    fn drive_cap_makes_single_tick_crossing_unreachable() {
        // Pure-function invariant: convergent input cannot push a resting
        // target past cap_frac × adapted threshold in one tick.
        let adapted = 0.25_f32;
        let cap_frac = 0.9_f32;
        let cap = cap_frac * adapted;

        // Three convergent spikes, each individually super-threshold
        // (0.75 = 3×θ).
        let mut received = 0.0_f32;
        let mut applied_total = 0.0_f32;
        for _ in 0..3 {
            let applied = capped_recurrent_drive(0.75, received, adapted, cap_frac);
            assert!(applied <= cap + 1e-6,
                "single application must not exceed budget");
            received += applied;
            applied_total += applied;
        }
        assert!((applied_total - cap).abs() < 1e-6,
            "total drive {} must saturate exactly at the cap {}",
            applied_total, cap);
        assert!(received < adapted,
            "resting target stays sub-threshold after convergent burst");

        // Inhibitory drive passes through uncapped.
        assert_eq!(capped_recurrent_drive(-0.5, 0.0, adapted, cap_frac), -0.5);

        // Budget is consumed in order; later arrivals get clamped first.
        // (Inputs must EXCEED the budget to demonstrate clamping — w below
        // the remaining budget passes through untouched.)
        let first = capped_recurrent_drive(0.30, 0.0, adapted, cap_frac);
        let second = capped_recurrent_drive(0.30, first, adapted, cap_frac);
        assert!((first - cap).abs() < 1e-6,
            "first super-budget arrival saturates the budget exactly");
        assert!(second.abs() < 1e-6,
            "second arrival is fully clamped (budget exhausted)");
        assert!((first + second - cap).abs() < 1e-6);

        // Knob semantics: cap_frac >= 1 restores single-tick crossing.
        // cap_frac = 1.0 → per-tick budget == threshold exactly (boundary
        // crossing reachable: soma >= threshold fires).
        let at_cap = capped_recurrent_drive(0.75, 0.0, adapted, 1.0);
        assert!((at_cap - adapted).abs() < 1e-6,
            "cap_frac=1 budget must equal the threshold");
        // cap_frac = 3.0 → w passes through fully (no structural bound).
        let uncapped = capped_recurrent_drive(0.75, 0.0, adapted, 3.0);
        assert!((uncapped - 0.75).abs() < 1e-6);
    }

    #[test]
    fn burst_propagation_is_bounded_under_drive_cap() {
        // Integration test through the real tick(): a forced burst must
        // produce a bounded wave — cap engages, targets stay sub-threshold
        // on the burst tick, cascade propagates only across ticks, forcing
        // stops → silence. No divergence.
        let _guard = test_guard();
        let cfg = CFG.get_or_init(BrainConfig::new);
        cfg.reset_all();

        // Deterministic probe: no spontaneous noise, no WTA suppression,
        // known mean edge count so threshold arithmetic is exact.
        use std::sync::atomic::Ordering;
        cfg.noise_amp.store(0.0_f32.to_bits(), Ordering::SeqCst);
        cfg.wta_inhibition.store(0.0_f32.to_bits(), Ordering::SeqCst);
        cfg.mean_ec.store(1.0_f32.to_bits(), Ordering::SeqCst);

        // 6-node network. Source 0: 4 outgoing edges (w=0.75). Source 5:
        // 1 outgoing edge (w=0.3). Targets 1-4: 1 incoming edge each.
        // Without the cap, source 5 alone delivers 3.0 drive per target
        // (energy normalization: a single-edge neuron fires its target with
        // full spike_energy) — 12× threshold. With the cap, per-tick drive
        // is bounded to 0.9 × adapted threshold.
        let mut nodes = build_nodes(0, 0, 6);
        let edge_path = std::env::temp_dir()
            .join(format!("rustbrain_t11_burst_{}.bin", std::process::id()));
        let _ = std::fs::remove_file(&edge_path);
        let mut edges = EdgeArena::open(edge_path.to_str().unwrap()).unwrap();
        let node_ptr = nodes.as_mut_ptr();
        unsafe {
            let off0 = edges.alloc(EDGE_INITIAL_CAP);
            let src0 = &mut *node_ptr.add(0);
            src0.edge_offset = off0;
            src0.edge_cap = EDGE_INITIAL_CAP;
            src0.edge_count = 0;
            let off5 = edges.alloc(EDGE_INITIAL_CAP);
            let src5 = &mut *node_ptr.add(5);
            src5.edge_offset = off5;
            src5.edge_cap = EDGE_INITIAL_CAP;
            src5.edge_count = 0;
            for t in 1..=4 {
                add_edge(node_ptr, 6, &mut edges, 0, t, 0.75, 0.0, 0, true);
            }
            add_edge(node_ptr, 6, &mut edges, 5, 1, 0.3, 0.0, 0, true);
        }

        let mut active: HashSet<usize> = [0, 5].into_iter().collect();
        let mut neuro = Neuromodulators::new();
        let region_index = vec![Vec::new(); REGION_COUNT];
        let mut buf_remove = Vec::new();
        let mut buf_fired = Vec::new();
        let mut buf_wake = Vec::new();
        let mut stats = TickStats::default();

        // Threshold arithmetic (mirrors tick()'s adaptive threshold with
        // mean_ec = 1.0: connectivity_scale = sqrt(edge_count)).
        let adapted1 = cfg.threshold_floor() * (1.0_f32 / cfg.mean_ec()).sqrt();

        let mut tick_n = 1_u32;
        let mut fired_after_silence = 0_usize;
        let edge_ptr = edges.ptr();

        // Tick 1: forced burst from both sources.
        unsafe {
            for &s in &[0usize, 5] {
                (*node_ptr.add(s)).soma = 1.0;
            }
        }
        unsafe {
            tick(node_ptr, 6, edge_ptr, &mut edges, &mut active, tick_n,
                 &mut neuro, &region_index, &mut buf_remove, &mut buf_fired,
                 &mut buf_wake, &mut stats);
        }

        // Cap engages: sources deliver far more than budget per target;
        // targets receive exactly the budget and stay sub-threshold.
        assert!(stats.drive_capped_events >= 2,
            "cap must clamp convergent burst drive (got {})",
            stats.drive_capped_events);
        for t in 1..=4 {
            let soma = unsafe { (*node_ptr.add(t)).soma };
            assert!(soma < adapted1,
                "target {} must stay sub-threshold after one tick of drive (soma={} >= {})",
                t, soma, adapted1);
            assert_eq!(unsafe { (*node_ptr.add(t)).fire_count }, 0,
                "target {} fired from single-tick input — cap_frac < 1 invariant broken", t);
        }
        assert_eq!(stats.fired, 2,
            "only the two forced sources fire on the burst tick");

        // Ticks 2-3: sources re-fire; cross-tick accumulation pushes targets
        // over threshold. Cascade propagates — but only at bounded rate.
        for _ in 2..=3 {
            tick_n += 1;
            unsafe {
                for &s in &[0usize, 5] {
                    (*node_ptr.add(s)).soma = 1.0;
                    (*node_ptr.add(s)).refractory = 0;
                }
            }
            unsafe {
                tick(node_ptr, 6, edge_ptr, &mut edges, &mut active, tick_n,
                     &mut neuro, &region_index, &mut buf_remove, &mut buf_fired,
                     &mut buf_wake, &mut stats);
            }
        }
        // A target that fires on tick 2 has fire_count decayed back to 0 by
        // tick 3 (Ca²⁺ clearance, no re-fire while refractory) — so track
        // firing via last_spike (set at fire time, never decays).
        let fired_by_tick3 = (1..=4)
            .filter(|&t| unsafe { (*node_ptr.add(t)).last_spike } >= 2)
            .count();
        assert!(fired_by_tick3 >= 1,
            "cascade must propagate across ticks via accumulation (bounded rate, not single-tick)");

        // Forcing stops. Activity must decay to silence — bounded wave,
        // not divergence.
        for _ in 4..=25 {
            tick_n += 1;
            unsafe {
                tick(node_ptr, 6, edge_ptr, &mut edges, &mut active, tick_n,
                     &mut neuro, &region_index, &mut buf_remove, &mut buf_fired,
                     &mut buf_wake, &mut stats);
            }
            fired_after_silence += stats.fired;
            assert!(active.len() <= 6, "active set must stay bounded");
        }
        assert_eq!(fired_after_silence, 0,
            "after forcing stops, activity must decay to silence (got {} firings — runaway?)",
            fired_after_silence);

        let _ = std::fs::remove_file(&edge_path);
    }

    // ── T1.2: three-factor plasticity (eligibility trace × modulator) ──
    // Design doc: RECON/T1_2_three_factor_design.md §4.

    /// Hold neurochemistry at the waking tonic baseline → M(t) = 0 exactly
    /// (no reward, no surprise escalation). Constructs the controlled
    /// "no modulator" condition and isolates the DA effect in the reward
    /// tests. Same values Neuromodulators::new() initializes.
    fn hold_baseline_neuro(neuro: &mut Neuromodulators) {
        neuro.dopamine = 0.1;
        neuro.vta_rate = 0.1;
        neuro.norepinephrine = 0.1;
        neuro.lc_rate = 0.1;
    }

    /// Deterministic bench for the three-factor tests.
    ///
    /// - 10 nodes, all in cortical column 0: `region_index[0]` holds 10
    ///   members, so the LTP sampling pool is the static column (≥ 8
    ///   members) rather than the volatile active set — eviction can't
    ///   drop the pre-synaptic node before the post-synaptic one fires.
    /// - Noise, spontaneous activity, and WTA are disabled through config;
    ///   firing is forced by hand (soma = 1.0 + active insert), so the
    ///   only events are the ones the test scripts.
    /// - Pairs (0,1), (2,3), (4,5) carry identical unit position vectors
    ///   within a pair (cosine = 1 → the LTP similarity gate passes) and
    ///   orthogonal vectors across pairs (cosine = 0 → cross-pair
    ///   sampling can never tag).
    /// - Every node gets a real edge block (as Arena::alloc does live), so
    ///   the LTP phase's add_edge never hits the zero-capacity growth path.
    struct T12Bench {
        nodes: Vec<Node>,
        edges: EdgeArena,
        region_index: Vec<Vec<usize>>,
        active: HashSet<usize>,
        buf_remove: Vec<usize>,
        buf_fired: Vec<usize>,
        buf_wake: Vec<usize>,
        stats: TickStats,
        edge_path: std::path::PathBuf,
    }

    impl T12Bench {
        fn new(tag: &str) -> Self {
            let cfg = CFG.get_or_init(BrainConfig::new);
            cfg.reset_all();
            use std::sync::atomic::Ordering;
            cfg.noise_amp.store(0.0_f32.to_bits(), Ordering::SeqCst);
            cfg.spontaneous_rate.store(0.0_f32.to_bits(), Ordering::SeqCst);
            cfg.wta_inhibition.store(0.0_f32.to_bits(), Ordering::SeqCst);
            cfg.mean_ec.store(1.0_f32.to_bits(), Ordering::SeqCst);

            let mut nodes = build_nodes(0, 0, 10);
            // Pair embeddings: identical within a pair, orthogonal across.
            nodes[0].pos[0] = 1.0;
            nodes[1].pos[0] = 1.0;
            nodes[2].pos[1] = 1.0;
            nodes[3].pos[1] = 1.0;
            nodes[4].pos[2] = 1.0;
            nodes[5].pos[2] = 1.0;

            let mut region_index = vec![Vec::new(); REGION_COUNT];
            region_index[0] = (0..10).collect();

            let edge_path = std::env::temp_dir()
                .join(format!("rustbrain_t12_{}_{}.bin", tag, std::process::id()));
            let _ = std::fs::remove_file(&edge_path);
            let mut edges = EdgeArena::open(edge_path.to_str().unwrap()).unwrap();

            let node_ptr = nodes.as_mut_ptr();
            unsafe {
                for i in 0..10 {
                    let off = edges.alloc(EDGE_INITIAL_CAP);
                    let n = &mut *node_ptr.add(i);
                    n.edge_offset = off;
                    n.edge_cap = EDGE_INITIAL_CAP;
                    n.edge_count = 0;
                }
            }

            Self {
                nodes,
                edges,
                region_index,
                active: HashSet::new(),
                buf_remove: Vec::new(),
                buf_fired: Vec::new(),
                buf_wake: Vec::new(),
                stats: TickStats::default(),
                edge_path,
            }
        }

        /// Force-fire a node on the next tick (soma above threshold + tracked).
        fn force(&mut self, i: usize) {
            self.nodes[i].soma = 1.0;
            self.active.insert(i);
        }

        /// Advance one physics tick.
        fn run_tick(&mut self, tick_n: u32, neuro: &mut Neuromodulators) {
            let node_ptr = self.nodes.as_mut_ptr();
            let edge_ptr = self.edges.ptr();
            unsafe {
                tick(node_ptr, self.nodes.len(), edge_ptr, &mut self.edges,
                     &mut self.active, tick_n, neuro, &self.region_index,
                     &mut self.buf_remove, &mut self.buf_fired,
                     &mut self.buf_wake, &mut self.stats);
            }
        }

        /// Create an edge with initial weight (no trace).
        fn wire(&mut self, from: usize, to: usize, w: f32) {
            unsafe {
                add_edge(self.nodes.as_mut_ptr(), self.nodes.len(),
                         &mut self.edges, from, to, w, 0.0, 0, true);
            }
        }

        /// Copy of the edge owner → target (soma compartment), if it exists.
        fn edge(&self, from: usize, to: usize) -> Option<Edge> {
            let n = &self.nodes[from];
            let ep = self.edges.ptr();
            unsafe {
                for i in 0..n.edge_count as usize {
                    let e = &*ep.add(n.edge_offset as usize + i);
                    if edge_idx(e.target) == to && edge_compartment(e.target) == 0 {
                        return Some(*e);
                    }
                }
            }
            None
        }

        fn eligibility(&self, from: usize, to: usize) -> f32 {
            self.edge(from, to).map(|e| e.eligibility).unwrap_or(-1.0)
        }

        fn weight(&self, from: usize, to: usize) -> f32 {
            self.edge(from, to).map(|e| e.weight).unwrap_or(f32::NAN)
        }
    }

    impl Drop for T12Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.edge_path);
        }
    }

    /// Full three-factor observation scenario on a fresh bench.
    /// Returns (weight_after_tagging, weight_after_idle, weight_after_window,
    /// eligibility_after_window).
    ///
    /// Script (all ticks awake, deterministic):
    ///   t=1       node 0 fires (forced)
    ///   t=2       node 1 fires (forced) → causal pairing tags edge 0→1
    ///   t=3..22   20 idle ticks; neurochemistry held at tonic baseline
    ///             → M(t) = 0 exactly (nothing may convert)
    ///   t=23..32  10-tick observation window:
    ///             da_level = Some(x) → DA burst x injected each tick
    ///             da_level = None    → baseline held (no modulator)
    fn t12_scenario(da_level: Option<f32>) -> (f32, f32, f32, f32) {
        let mut bench = T12Bench::new("scenario");
        bench.wire(0, 1, cfg().initial_weight());
        let mut neuro = Neuromodulators::new();

        bench.force(0);
        bench.run_tick(1, &mut neuro);
        bench.force(1);
        bench.run_tick(2, &mut neuro);
        let w_tag = bench.weight(0, 1);

        for t in 3..=22 {
            hold_baseline_neuro(&mut neuro);
            bench.run_tick(t, &mut neuro);
        }
        let w_idle = bench.weight(0, 1);

        for t in 23..=32 {
            match da_level {
                Some(da) => neuro.dopamine = da,
                None => hold_baseline_neuro(&mut neuro),
            }
            bench.run_tick(t, &mut neuro);
        }
        let w_window = bench.weight(0, 1);
        let e_window = bench.eligibility(0, 1);
        (w_tag, w_idle, w_window, e_window)
    }

    /// Design doc §4 test 1: causal pairing (pre→post within the STDP
    /// window) sets the eligibility trace; anti-causal and out-of-window
    /// pairs never tag. And tagging alone must not write weight — the
    /// three-factor separation (Phase 3 tags, Phase 2c converts).
    #[test]
    fn eligibility_trace_set_by_causal_pairing() {
        let _guard = test_guard();
        let mut bench = T12Bench::new("causal");
        bench.wire(0, 1, cfg().initial_weight());
        bench.wire(2, 3, cfg().initial_weight());
        bench.wire(4, 5, cfg().initial_weight());
        let w0 = bench.weight(0, 1);

        let mut neuro = Neuromodulators::new();
        // t=1: pre-synaptic nodes of all three pairs fire. Node 3 is the
        // POST of pair (2,3) firing first → anti-causal for 2→3. Node 4's
        // post fires 45 ticks later → outside the STDP window (40).
        bench.force(0);
        bench.force(3);
        bench.force(4);
        bench.run_tick(1, &mut neuro);

        // t=2: node 1 fires one tick after node 0 (causal, in window);
        // node 2 fires one tick after node 3 (anti-causal for 2→3).
        bench.force(1);
        bench.force(2);
        bench.run_tick(2, &mut neuro);

        // The causal pair tagged — and the tagging tick itself wrote NO
        // weight (Phase 2c ran before the trace existed).
        assert!(bench.eligibility(0, 1) > 0.0,
            "causal pre→post pairing within the STDP window must bump e_ij");
        assert_eq!(bench.weight(0, 1), w0,
            "LTP must tag the trace, not write weight (three-factor separation)");

        // Run out the out-of-window case: node 5 fires at t=46 (dt=45 ≥ 40).
        let mut tick_n = 3;
        while tick_n < 46 {
            bench.run_tick(tick_n, &mut neuro);
            tick_n += 1;
        }
        bench.force(5);
        bench.run_tick(46, &mut neuro);

        assert_eq!(bench.eligibility(2, 3), 0.0,
            "anti-causal pair (post fired before pre) must never tag");
        assert_eq!(bench.eligibility(4, 5), 0.0,
            "pair outside the STDP window (dt=45 ≥ 40) must never tag");
        assert!(bench.eligibility(0, 1) > 0.0,
            "causal trace must still be alive 44 ticks after tagging");
    }

    /// Design doc §4 test 2: an eligibility trace with no further pairing
    /// decays to zero over ticks (and its bookkeeping entry is dropped).
    #[test]
    fn eligibility_trace_decays() {
        let _guard = test_guard();
        let mut bench = T12Bench::new("decay");
        bench.wire(0, 1, cfg().initial_weight());

        let mut neuro = Neuromodulators::new();
        bench.force(0);
        bench.run_tick(1, &mut neuro);
        bench.force(1);
        bench.run_tick(2, &mut neuro);

        let e_tag = bench.eligibility(0, 1);
        assert!(e_tag > 0.0, "causal pairing must tag the trace");
        assert_eq!(bench.edges.traces.keys.len(), 1,
            "one tagged edge → exactly one active-trace entry");

        // 10 idle ticks: monotonic decay, still alive.
        let mut tick_n = 3;
        for _ in 0..10 {
            bench.run_tick(tick_n, &mut neuro);
            tick_n += 1;
        }
        let e_mid = bench.eligibility(0, 1);
        assert!(e_mid > 0.0 && e_mid < e_tag,
            "trace must decay monotonically without pairing (e_tag={} e_mid={})", e_tag, e_mid);

        // 290 more idle ticks (300 total): underflows to exactly zero and
        // the active-trace set drains (0.97^300 ≈ 1e-4 of the tag value).
        for _ in 0..290 {
            bench.run_tick(tick_n, &mut neuro);
            tick_n += 1;
        }
        assert_eq!(bench.eligibility(0, 1), 0.0,
            "trace must decay to exactly zero over 300 idle ticks");
        assert!(bench.edges.traces.is_empty(),
            "decayed-away trace must be dropped from the active-trace set");
    }

    /// Design doc §4 test 3 (the three-factor payoff): co-firing at t tags
    /// the synapse; a DA burst 20+ ticks later still strengthens it —
    /// while the modulator-free window in between changes nothing.
    #[test]
    fn delayed_reward_strengths_eligible_synapse() {
        let _guard = test_guard();
        // Tag at t=2, 20 baseline ticks (M=0), then a DA burst (M=0.8).
        let (w_tag, w_idle, w_window, _e) = t12_scenario(Some(0.9));

        assert_eq!(w_idle, w_tag,
            "with M(t) = 0 the eligible trace must NOT convert (no modulator, no learning)");
        assert!(w_window > w_tag + 0.02,
            "delayed DA burst must strengthen the eligible synapse (w_tag={:.6} w_window={:.6})",
            w_tag, w_window);
    }

    /// Design doc §4 test 4 — the defining three-factor property: a tagged
    /// (eligible) synapse with no modulator present does NOT change weight,
    /// no matter how many ticks pass while the trace is alive.
    #[test]
    fn no_modulator_no_learning() {
        let _guard = test_guard();
        // Tag at t=2, then 30 ticks at M = 0 exactly.
        let (w_tag, w_idle, w_window, e_window) = t12_scenario(None);

        assert_eq!(w_idle, w_tag,
            "M = 0 during idle: weight must not move");
        assert_eq!(w_window, w_tag,
            "coincidence with M ~ 0 tags but must NOT change weight — the defining three-factor property");
        assert!(e_window > 0.0,
            "the trace must still be alive (tagged, eligible — just not converted)");
    }

    /// Design doc §4 test 5: the modulator gates the learning rate — for
    /// the same trace, a higher M produces a larger Δw.
    #[test]
    fn modulator_gates_learning_rate() {
        let _guard = test_guard();
        // Identical scripts (same tag, same trace trajectory); only the
        // burst level differs: M = 0.2 vs M = 0.6.
        let (_w_tag_a, _w_idle_a, w_a, _e_a) = t12_scenario(Some(0.3));
        let (_w_tag_b, _w_idle_b, w_b, _e_b) = t12_scenario(Some(0.7));

        assert!(w_a > 0.0 && w_b > w_a,
            "higher modulator M must produce larger Δw for the same trace (w_low={:.6} w_high={:.6})",
            w_a, w_b);
    }

    // ── T1.3: structural inaccessibility (k-WTA floor, input normalization,
    // multiplicative LTD). Design doc: RECON/T1_3_kwta_design.md §5.

    /// T1.3 WTA bench: 12 nodes, all in cortical column 0. Nodes 0-3 are
    /// forced to fire (soma = 1.0, tracked); nodes 4-11 are dormant viable
    /// members (soma = 0.1 — above active_epsilon, below threshold, and NOT
    /// tracked, so Phase 1 never touches them). Strong lateral inhibition;
    /// noise/spontaneous off. Returns (viable survivors, wta_suppressions)
    /// after one tick. Counts are order-independent: the WTA random start
    /// affects WHICH members survive, never HOW MANY when the budget binds.
    fn wta_floor_case(k: usize) -> (usize, usize) {
        let cfg = CFG.get_or_init(BrainConfig::new);
        cfg.reset_all();
        use std::sync::atomic::Ordering;
        cfg.noise_amp.store(0.0_f32.to_bits(), Ordering::SeqCst);
        cfg.spontaneous_rate.store(0.0_f32.to_bits(), Ordering::SeqCst);
        cfg.wta_inhibition.store(0.5_f32.to_bits(), Ordering::SeqCst); // strong WTA
        cfg.mean_ec.store(1.0_f32.to_bits(), Ordering::SeqCst);
        cfg.wta_floor_k.store(k, Ordering::SeqCst);

        let mut nodes = build_nodes(0, 0, 12);
        for i in 4..12 {
            nodes[i].soma = 0.1; // dormant viable members
        }

        let edge_path = std::env::temp_dir()
            .join(format!("rustbrain_t13_wta_{}_{}.bin", k, std::process::id()));
        let _ = std::fs::remove_file(&edge_path);
        let mut edges = EdgeArena::open(edge_path.to_str().unwrap()).unwrap();
        let node_ptr = nodes.as_mut_ptr();
        unsafe {
            for i in 0..12 {
                let off = edges.alloc(EDGE_INITIAL_CAP);
                let n = &mut *node_ptr.add(i);
                n.edge_offset = off;
                n.edge_cap = EDGE_INITIAL_CAP;
                n.edge_count = 0;
            }
            for i in 0..4 {
                (*node_ptr.add(i)).soma = 1.0; // fires on tick 1
            }
        }

        let mut region_index = vec![Vec::new(); REGION_COUNT];
        region_index[0] = (0..12).collect();
        let mut active: HashSet<usize> = (0..4).collect();
        let mut neuro = Neuromodulators::new();
        let mut buf_remove = Vec::new();
        let mut buf_fired = Vec::new();
        let mut buf_wake = Vec::new();
        let mut stats = TickStats::default();
        let edge_ptr = edges.ptr();
        unsafe {
            tick(node_ptr, 12, edge_ptr, &mut edges, &mut active, 1,
                 &mut neuro, &region_index, &mut buf_remove, &mut buf_fired,
                 &mut buf_wake, &mut stats);
        }

        let eps = cfg.active_epsilon();
        let survivors = (0..12).filter(|&i| nodes[i].soma >= eps).count();
        let suppressions = stats.wta_suppressions;
        let _ = std::fs::remove_file(&edge_path);
        (survivors, suppressions)
    }

    /// Design doc §5 test 1: the k-WTA floor caps per-column suppression —
    /// at least k viable members survive every tick, no matter how strong
    /// the lateral inhibition. active_count ∈ [k, N].
    #[test]
    fn wta_floor_caps_column_suppression_at_k() {
        let _guard = test_guard();
        let k = 2;
        let (survivors, suppressions) = wta_floor_case(k);

        assert!(survivors >= k,
            "floor violated: only {} viable survivors for k = {}", survivors, k);
        assert!(survivors <= 12,
            "survivor count cannot exceed column size (got {})", survivors);
        assert_eq!(survivors, k,
            "strong WTA must exhaust the budget down to exactly k survivors");
        assert_eq!(suppressions, 8 - k,
            "exactly viable − k = {} suppressions must land (got {})",
            8 - k, suppressions);
    }

    /// Design doc §5 test 2: total silence is a structurally unreachable
    /// failure class. Same scenario, both knob settings: k = 0 reproduces
    /// legacy unbounded suppression (the floor is opt-in, not a behavior
    /// change), k = 2 leaves exactly k viable members standing.
    #[test]
    fn wta_floor_makes_silence_unreachable() {
        let _guard = test_guard();

        let (survivors_legacy, suppressions_legacy) = wta_floor_case(0);
        assert_eq!(survivors_legacy, 0,
            "k = 0 must preserve legacy behavior: whole column suppressible");
        assert_eq!(suppressions_legacy, 8,
            "legacy suppression count must be complete (got {})", suppressions_legacy);

        let (survivors_floor, _suppressions_floor) = wta_floor_case(2);
        assert_eq!(survivors_floor, 2,
            "k = 2 must leave exactly 2 viable members — silence unreachable");
    }

    /// Design doc §5 test 3: divisive input-current normalization compresses
    /// fan-in growth — the first source passes at full drive, later
    /// converging sources are divided by the running total, so the sum grows
    /// sublinearly (~sqrt) in fan-in. The unbounded-avalanche class is
    /// structurally unreachable. Pure-function test; run-level boundedness
    /// is carried by the T1.1 burst test (upper bounds, unaffected).
    #[test]
    fn input_norm_saturates_convergent_drive() {
        let n = 1.0_f32; // unit norm gain → clean arithmetic

        // First source (received = 0) passes at full drive.
        assert_eq!(normalized_input_drive(0.75, 0.0, n), 0.75);
        // Inhibitory drive bypasses normalization (E/I balance untouched).
        assert_eq!(normalized_input_drive(-0.5, 5.0, 1.0), -0.5);
        // Zero gain bypasses (knob off → legacy behavior).
        assert_eq!(normalized_input_drive(0.75, 0.0, 0.0), 0.75);

        // Saturation: large accumulated input crushes the marginal drive.
        let crushed = normalized_input_drive(0.75, 100.0, 0.125);
        assert!(crushed < 0.01,
            "marginal drive must saturate under large received (got {})", crushed);

        // 5 convergent sources, N = 1: each additional source adds strictly
        // less than the last, and the total stays far below the linear sum.
        let m = 0.75_f32;
        let mut received = 0.0_f32;
        let mut total = 0.0_f32;
        let mut prev = f32::INFINITY;
        for _ in 0..5 {
            let add = normalized_input_drive(m, received, n);
            assert!(add < prev,
                "each convergent source must add strictly less than the last");
            prev = add;
            received += add;
            total += add;
        }
        assert!(total > m, "normalization must not block the first source");
        assert!(total < 5.0 * m,
            "fan-in must grow sublinearly: total {} vs linear {}", total, 5.0 * m);
    }

    /// Design doc §5 test 4: multiplicative (weight-dependent) LTD cannot
    /// drive a positive edge negative — Δw = −c·w with c = clamp(D/cap, 0, 1)
    /// decays positive edges toward 0⁺, sign-preserving through
    /// saturate_weight. The negative-mean-weight collapse class is
    /// structurally unreachable.
    ///
    /// Setup: 2 nodes, one positive edge, anti-causal spike pair (post fires
    /// one tick before pre). ltd_rate is raised directly on the atomic
    /// (equilibrium_update — the only recomputation path — is not called),
    /// so one event carries an additive magnitude that WOULD drive the old
    /// additive rule negative (0.12 − ~0.48 < 0); the multiplicative rule
    /// must land at w ≈ 0.12 × (1 − c) > 0. The test discriminates the two.
    #[test]
    fn multiplicative_ltd_cannot_drive_weight_negative() {
        let _guard = test_guard();
        let mut bench = T12Bench::new("ltd_mult");
        use std::sync::atomic::Ordering;
        cfg().ltd_rate.store(0.5_f32.to_bits(), Ordering::SeqCst);

        let w0 = cfg().initial_weight();
        bench.wire(6, 7, w0);

        let mut neuro = Neuromodulators::new();
        // t=1: POST (7) fires first — anti-causal setup.
        bench.force(7);
        bench.run_tick(1, &mut neuro);
        // t=2: PRE (6) fires one tick later — anti-causal pair inside the
        // STDP window → LTD on edge 6→7.
        bench.force(6);
        bench.run_tick(2, &mut neuro);

        let w1 = bench.weight(6, 7);
        assert!(bench.stats.ltd_events >= 1,
            "anti-causal pair inside the STDP window must fire LTD");
        assert!(w1 > 0.0,
            "multiplicative LTD must never cross zero (w0={} w1={})", w0, w1);
        assert!(w1 < w0,
            "LTD must still weaken the edge (w0={} w1={})", w0, w1);
    }

}

// ── Abstraction neurogenesis ─────────────────────────────────────────

pub(crate) unsafe fn maybe_neurogenesis(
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
        let mut cofire_drive = 0.0f32;
        for &ci in &cofiring {
            let n = &*node_ptr.add(ci);
            cofire_drive += n.soma.max(0.0) + n.dendrite.max(0.0);
            for d in 0..DIM { centroid[d] += n.pos[d]; }
        }
        let n_co = cofiring.len() as f32;
        for d in 0..DIM { centroid[d] /= n_co; }
        let norm: f32 = centroid.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm > 1e-9 { for x in centroid.iter_mut() { *x /= norm; } }

        if arena.count >= NODE_CAP { return; }
        let abs_key = hash64(&centroid[..8].iter()
            .flat_map(|f| f.to_le_bytes())
            .collect::<Vec<u8>>()) ^ (tick_n as u64);
        let abs_idx = arena.alloc(centroid, "", abs_key, MOD_TEXT);

        (*arena.node_ptr().add(abs_idx)).sign = 1;

        let node_ptr2 = arena.node_ptr();
        let count2 = arena.count;
        let base_weight = cfg().initial_weight();
        for &ci in &cofiring {
            add_edge(node_ptr2, count2, &mut arena.edges, abs_idx, ci, base_weight, 0.0, 0, true);
            add_edge(node_ptr2, count2, &mut arena.edges, ci, abs_idx, base_weight, 0.0, 1, true);
        }

        let abstraction_drive = (cofire_drive / n_co.sqrt())
            .clamp(cfg().active_epsilon(), cfg().input_strength());
        (*arena.node_ptr().add(abs_idx)).soma = abstraction_drive;
        active.insert(abs_idx);
    }
}

/// T1.1 structural contraction: bound the positive recurrent drive one
/// target receives per tick to `cap_frac × adapted_threshold`.
///
/// `received` = positive drive already applied to this target earlier in
/// the same tick (multiple firing sources converge on one target).
/// Inhibitory drive (w <= 0) passes through uncapped — bounding inhibition
/// would distort E/I balance.
///
/// Invariant: with cap_frac < 1, a resting target cannot cross its firing
/// threshold from a single tick of recurrent input — the per-tick recurrent
/// operator is a contraction. Cascades still propagate, but only via
/// multi-tick accumulation (biological temporal integration) with bounded
/// per-generation amplification. This is a constraint, not a control: it
/// bounds worst-case gain before any feedback loop runs, so controller
/// oscillation (the April 2026 death) can no longer produce divergence.
#[inline]
pub(crate) fn capped_recurrent_drive(w: f32, received: f32, adapted_threshold: f32, cap_frac: f32) -> f32 {
    if w <= 0.0 {
        return w; // inhibitory drive passes through uncapped
    }
    let room = cap_frac * adapted_threshold - received;
    w.min(room.max(0.0))
}

/// T1.3: divisive input-current normalization. `applied` is the post-T1.1-cap
/// marginal drive, `received` the target's accumulated normalized drive this
/// tick, `norm_gain` N = input_norm_frac × target's adaptive threshold.
/// Factor N/(N + received): the first source (received = 0) passes at full
/// drive; later converging sources are divided by the running total, so
/// fan-in grows sublinearly (~sqrt) — the unbounded-avalanche class is
/// structurally unreachable. Composes with the T1.1 hard budget (both
/// bounds apply). Inhibitory drive and zero gain bypass unchanged.
#[inline]
pub(crate) fn normalized_input_drive(applied: f32, received: f32, norm_gain: f32) -> f32 {
    if applied <= 0.0 || norm_gain <= 0.0 {
        return applied;
    }
    applied * norm_gain / (norm_gain + received.max(0.0))
}

#[inline]
fn wta_drive_ratio(spike_soma: f32, threshold_floor: f32) -> f32 {
    (spike_soma.max(0.0) / threshold_floor.max(0.01)).clamp(0.5, 4.0)
}

/// T1.2 Phase 2c: per-tick eligibility-trace decay + modulator reinforcement
/// (design doc RECON/T1_2_three_factor_design.md §3.2/§3.3).
///
/// DECAY: e *= trace_decay over the ACTIVE-trace set only — the TraceSet on
/// the arena holds exactly the edges the LTP phase bumped within the decay
/// tail (inserted by add_edge whenever trace_delta ≠ 0), never a 500M-slot
/// arena sweep. Traces that decay below TRACE_PRUNE_EPS are zeroed and
/// dropped from the set (in-place compaction of dead keys).
///
/// REINFORCE: Δw = M(t) · e(t) for every surviving eligible edge while a
/// modulator is present. This is the three-factor payoff: co-firing at tick
/// t tags (Phase 3 of an earlier tick); a reward (DA burst) at tick t+50
/// still strengthens those synapses until the trace decays — something
/// two-factor STDP cannot express.
///
/// M = phasic DA + phasic NE: each nucleus concentration ABOVE its own
/// tonic firing rate (vta_rate / lc_rate are the brainstem's tonic
/// references — the same quantities decay() drives toward during sleep).
/// Waking baseline (DA ≈ VTA tonic, NE ≈ LC tonic) gives M = 0 exactly:
/// coincidence alone must not learn (the defining three-factor property).
/// Only genuine phasic bursts convert traces. During NREM both
/// concentrations converge to their state-dependent tonic rates, so M ≈ 0
/// and replay tags without converting until ACh sleep-gating lands
/// (design doc §3.3 defers ACh to the sleep-phase work).
///
/// ANTI-CAUSAL LTD stays INSTANT (design doc §3.2 "decide in impl"): the
/// trace carries CAUSAL credit only (pre before post). Anti-causal timing
/// (post fired before pre) has no deferred credit to wait for — it is
/// pruned on the spot, the standard treatment in three-factor rules where
/// the trace marks causal credit (Frémaux & Gerstner 2016; e-prop applies
/// instant negative updates for negative RPE). Gating LTD through an
/// anti-causal trace would add per-edge state for no first-increment gain.
unsafe fn trace_decay_and_reinforce(
    node_ptr: *mut Node,
    edge_ptr: *mut Edge,
    edges: &mut EdgeArena,
    neuro: &Neuromodulators,
) {
    if edges.traces.is_empty() { return; }

    let da_phasic = (neuro.dopamine - neuro.vta_rate).max(0.0);
    let ne_phasic = (neuro.norepinephrine - neuro.lc_rate).max(0.0);
    let m = da_phasic + ne_phasic;

    let decay = cfg().trace_decay();
    let weight_cap = cfg().weight_cap();

    // Single pass: decay first (time passes), then reinforce survivors.
    // Dead keys are compacted out in place; `truncate` re-syncs the dedup
    // index. Bounded by the active-trace count — see TraceSet docs.
    let mut write = 0usize;
    for read in 0..edges.traces.keys.len() {
        let (owner, slot) = edges.traces.keys[read];
        let n = &*node_ptr.add(owner as usize);
        // Defensive: a key can only outlive its slot if a future code path
        // shrinks edge blocks without rebuilding the set (SHY does rebuild).
        if slot as usize >= n.edge_count as usize { continue; }
        let off = n.edge_offset as usize;
        let e = &mut *edge_ptr.add(off + slot as usize);

        if !e.eligibility.is_finite() {
            e.eligibility = 0.0;
            continue; // corrupt trace — drop the key
        }
        e.eligibility *= decay;
        if e.eligibility < TRACE_PRUNE_EPS {
            e.eligibility = 0.0; // decayed to ~0 — drop the key
            continue;
        }

        if m > 0.0 {
            // Δw = M(t) · e(t): the modulator converts the tagged trace.
            e.weight = saturate_weight(e.weight + m * e.eligibility, weight_cap);
        }

        if write != read {
            edges.traces.keys[write] = (owner, slot);
        }
        write += 1;
    }
    edges.traces.truncate(write);
}

// ══════════════════════════════════════════════════════════════════════
// THE TICK — this is the entire physics engine.
// ══════════════════════════════════════════════════════════════════════

pub(crate) unsafe fn tick(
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
    let mut fired_drive: Vec<f32> = Vec::with_capacity(buf_fired.capacity().max(active.len()));
    
    // ── Phase 0: Spontaneous mEPSPs (baseline cortical activity) ─────
    // Real cortex NEVER goes silent. Spontaneous firing (~1-10 Hz resting
    // rate) arises from intrinsic channel noise, spontaneous vesicle
    // release (minis), and baseline thalamic input. This provides the
    // stochastic exploration that prevents brain death between inputs.
    // Previously this was a rescue mechanism gated by active.is_empty(),
    // which is not biological — spontaneous activity runs continuously.
    //
    // ACh SUPPRESSES spontaneous activity: muscarinic M2 receptors on
    // presynaptic terminals reduce spontaneous vesicle release. High ACh
    // (attention) = less noise, sharper signal. Low ACh (idle/sleep) =
    // more noise, mind wandering, replay-friendly dynamics.
    // Bootstrap boost: small networks need higher spontaneous rate to ignite.
    // Scale inversely with node_count: at 100 nodes → 10x boost, at 1000 → 1x.
    {
        let ach_suppression = 1.0 / (1.0 + neuro.acetylcholine);
        let bootstrap_boost = (1000.0 / (node_count as f32).max(100.0)).min(10.0);
        let spont_n = ((node_count as f32) * cfg().spontaneous_rate() * ach_suppression * bootstrap_boost) as usize;
        let eps = cfg().active_epsilon();
        let base_kick = cfg().noise_amp() * ach_suppression;
        for _ in 0..spont_n {
            let i = rand_usize(node_count);
            let n = &mut *node_ptr.add(i);
            if !n.soma.is_finite() { n.soma = 0.0; }
            // Spontaneous release can occur even during refractory period
            // (mEPSPs bypass Na+ channel state), but won't cause insertion
            // into active set if neuron isn't near threshold
            n.soma += rand_f32() * base_kick;
            if n.soma > eps && n.refractory == 0 {
                active.insert(i);
            }
        }
    }
    
    // ── Phase 1: Leak, noise, homeostatic threshold relaxation ───────
    buf_remove.clear();
    let ahp_tau = cfg().ahp_tau();
    let evict_eps = cfg().active_epsilon();
    for &i in active.iter() {
        if i >= node_count { buf_remove.push(i); continue; }
        let n = &mut *node_ptr.add(i);
        if !n.soma.is_finite() { n.soma = 0.0; }
        if !n.dendrite.is_finite() { n.dendrite = 0.0; }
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
        //   - Neuron CANNOT hyperpolarize below E_K (−0.25)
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
            // ACh suppresses intrinsic noise: muscarinic M1 receptors
            // reduce K⁺ leak conductance and dampen stochastic channel
            // openings. High ACh = focused = less noise. Low ACh = more
            // noise = mind wandering / default mode network activity.
            n.soma += (rand_f32() - 0.5) * cfg().noise_amp() / (1.0 + neuro.acetylcholine);
        }

        // ── Eviction: neuron near resting potential ────────────────────
        // One-sided: only soma matters (dendrite can't cause firing).
        // Neurons below epsilon are near rest — they can't fire and are
        // just passively recovering. Release them from per-tick tracking.
        // Spike propagation re-inserts via buf_wake if input arrives.
        //
        // Soma PRESERVED: the active set is a computational optimization,
        // not physics. Membrane potential doesn't reset because a neuron
        // stopped being tracked. When a spontaneous kick or synaptic
        // input next arrives (Phase 0 / Phase 2), it starts from the
        // current soma, not from zero.
        //
        // fire_count CLEARED: Ca²⁺ clearance (SERCA/PMCA) runs
        // constitutively but can't be tracked per-tick for non-active
        // neurons. By the time the neuron re-enters (hundreds of ticks),
        // all Ca²⁺ has been pumped out. Clearing prevents stale AHP from
        // slamming re-entrant neurons back into eviction.
        if n.soma < evict_eps {
            // soma untouched — physical state persists
            n.dendrite = 0.0;  // fast-decaying compartment, ≈0 by now anyway
            n.fire_count = 0;  // Ca²⁺ cleared during resting period
            buf_remove.push(i);
            stats.evictions += 1;
        }
    }
    for i in &*buf_remove { active.remove(i); }

    // ── Phase 2: Fire → propagate (with E/I sign + compartments) → LTD
    buf_fired.clear();
    fired_drive.clear();
    buf_wake.clear();

    // T1.1 structural contraction: per-target per-tick recurrent drive
    // budget map (target index → positive drive already applied this tick).
    // Fresh map per tick; bounded by active-set size.
    let mut tick_drive: HashMap<usize, f32> = HashMap::new();

    for &i in active.iter() {
        if i >= node_count { continue; }
        let n = &*node_ptr.add(i);
        if n.refractory > 0 { continue; }

        let x = n.fire_count as f32 * cfg().homeo_scale();
        // Intrinsic plasticity: neurons with more synapses need higher
        // thresholds because they receive more background bombardment.
        // sqrt(edge_count) scales with the standard deviation of summed
        // synaptic noise (central limit theorem). Normalize to the actual
        // network mean edge count so scaling adapts to true connectivity.
        let connectivity_scale = ((n.edge_count as f32).max(1.0) / cfg().mean_ec()).sqrt();
        let adapted = cfg().threshold_floor() * connectivity_scale + x / (1.0 + x);
        // Inhibitory interneurons (PV+/SST+) have intrinsically lower spike
        // thresholds due to Nav1.1 channel expression and higher input resistance.
        // They fire faster and more reliably than pyramidal cells.
        let effective_threshold = adapted * (if n.sign < 0 { INHIBITORY_THRESHOLD_RATIO } else { 1.0 });
        let primed = n.dendrite.max(0.0) * cfg().predict_bonus();
        if n.soma < effective_threshold - primed { continue; }

        // ── FIRE ─────────────────────────────────────────────────────
        buf_fired.push(i);
        fired_drive.push(n.soma.max(0.0));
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
        // Post-spike repolarization: real neurons reset to ~-70mV, just
        // below resting potential (-65mV). The refractory period (Na⁺
        // channel inactivation) prevents re-firing; AHP provides the
        // additional afterhyperpolarization. A deep reset to -0.5 was
        // burying neurons so far below threshold that they couldn't
        // participate in reverberatory activity even after refractory ended.
        n.soma = -0.05;
        n.dendrite = 0.0;
        n.refractory = cfg().refractory_ticks() as u8;
        n.fire_count = n.fire_count.saturating_add(cfg().fire_bump());

        let sign = n.sign as f32;
        let ec = n.edge_count as usize;
        let off = n.edge_offset as usize;

        // First pass: sum outgoing weight magnitudes for normalization
        let mut total_w: f32 = 0.0;
        for ei in 0..ec {
            let e = &mut *edge_ptr.add(off + ei);
            let ti = edge_idx(e.target);
            if ti >= node_count { continue; }
            if !e.weight.is_finite() {
                e.weight = 0.0;
                continue;
            }
            total_w += e.weight.abs();
        }
        // Scale factor: total outgoing energy = spike_energy.
        // Each target receives its share proportional to edge weight.
        // Newborn nodes (no edges yet) get minimum broadcast energy to bootstrap.
        let scale = if total_w > 1e-9 {
            spike_energy / total_w
        } else { spike_energy * 0.1 };

        // Second pass: propagate with energy-conserving scale
        for ei in 0..ec {
            let e = &mut *edge_ptr.add(off + ei);
            let ti = edge_idx(e.target);
            let comp = edge_compartment(e.target);
            if !e.weight.is_finite() {
                e.weight = 0.0;
                continue;
            }
            let mut w = e.weight * sign * scale;
            if !w.is_finite() {
                e.weight = 0.0;
                continue;
            }
            if ti >= node_count { continue; }

            // T1.1 structural contraction: per-target per-tick recurrent
            // drive budget. All firing sources converging on one target
            // share a single per-tick budget (cap_frac × adapted threshold);
            // excess is clamped, not stored. cap_frac < 1 makes single-tick
            // threshold crossing unreachable by construction — the per-tick
            // recurrent operator is a contraction. Cascades propagate via
            // multi-tick accumulation (bounded per-generation rate), never
            // single-tick runaways. Inhibitory drive (w <= 0) passes through
            // uncapped; dendritic (comp == 1) input also passes through
            // uncapped for now (priming is a separate pathway — T1.4).
            if w > 0.0 {
                let tn = &*node_ptr.add(ti);
                let tx = tn.fire_count as f32 * cfg().homeo_scale();
                let t_conn = ((tn.edge_count as f32).max(1.0) / cfg().mean_ec()).sqrt();
                let t_adapted = cfg().threshold_floor() * t_conn + tx / (1.0 + tx);
                let received = *tick_drive.get(&ti).unwrap_or(&0.0);
                let applied = capped_recurrent_drive(
                    w, received, t_adapted, cfg().recurrence_drive_cap_frac(),
                );
                if applied < w { stats.drive_capped_events += 1; }
                // T1.3: input-current normalization — divisive saturation by
                // the target's accumulated input (design doc §2). The T1.1
                // hard budget bounds single-tick drive; this compresses its
                // growth in fan-in (~sqrt), so unbounded avalanche is
                // unreachable. First source (received = 0) passes at full
                // capped drive; later convergent sources are attenuated.
                let norm_gain = cfg().input_norm_frac() * t_adapted;
                let normalized = normalized_input_drive(applied, received, norm_gain);
                if normalized < applied { stats.input_norm_events += 1; }
                *tick_drive.entry(ti).or_insert(0.0) += normalized;
                w = normalized;
            }

            stats.propagation_events += 1;
            stats.propagation_energy += w.abs() as f64;

            let target = &mut *node_ptr.add(ti);
            if !target.soma.is_finite() { target.soma = 0.0; }
            if !target.dendrite.is_finite() { target.dendrite = 0.0; }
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
            // Exponential temporal kernel (Bi & Poo 2001): LTD magnitude
            // decays as exp(-Δt/τ) where τ = stdp_window/3. Spikes 1 tick
            // apart get strong depression; 30+ ticks apart get almost none.
            // This is the real STDP kernel shape — a rectangle was causing
            // runaway depression because every edge to a neuron that fired
            // anywhere in the last 40 ticks got full-strength LTD.
            let target_spike = (*node_ptr.add(ti)).last_spike;
            if target_spike > 0 {
                let dt = tick_n.saturating_sub(target_spike);
                if dt > 0 && dt < cfg().stdp_window() {
                    let tau = cfg().stdp_window() as f32 / 3.0;
                    let temporal_decay = (-(dt as f32) / tau).exp();
                    // NE asymmetry: novelty boosts LTP strongly but LTD
                    // only mildly. During surprise, new causal patterns need
                    // encoding (LTP) more than anti-causal pruning (LTD).
                    // β-adrenergic effect on LTD is ~30% of LTP effect.
                    // T1.3: multiplicative (weight-dependent) depression —
                    // Δw = -c·w with c = clamp(D / weight_cap, 0, 1), D the
                    // additive magnitude above. Change is bounded by the
                    // current weight and sign-preserving: positive edges
                    // decay toward 0⁺ without crossing zero (the April
                    // negative-mean-weight collapse class is structurally
                    // unreachable), negative edges heal toward 0⁻. At
                    // |w| = weight_cap the depression equals the old
                    // additive rate (Kempter/Gerstner/van Hemmen 1999-2001).
                    let d_ltd = cfg().ltd_rate() * temporal_decay * (1.0 + neuro.norepinephrine * 0.3);
                    let c_ltd = (d_ltd / cfg().weight_cap()).clamp(0.0, 1.0);
                    (*edge_ptr.add(off + ei)).weight =
                        saturate_weight(
                            (*edge_ptr.add(off + ei)).weight * (1.0 - c_ltd),
                            cfg().weight_cap(),
                        );
                    stats.ltd_events += 1;

                    // Embedding drift-apart: LTD separating anti-causal pairs.
                    // Gated on waking — cortical tuning curves are stable during
                    // NREM; only synaptic weights change during sleep replay.
                    if !neuro.is_sleeping && i != ti {
                        let drift = cfg().embed_drift() * 0.5;
                        let src = &mut *node_ptr.add(i);
                        let target = &mut *node_ptr.add(ti);
                        let drift_step = embedding_step_magnitude(&mut src.pos, &mut target.pos, drift, true);
                        if drift_step > 0.0 {
                            stats.embedding_drift_total += drift_step as f64;
                            stats.embedding_drift_events += 1;
                        }
                    }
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
    if wta_str > 0.0 {
        // T1.3: k-WTA activity floor (design doc §1). Lateral inhibition
        // carries a per-column suppression budget: at most (viable − k)
        // eviction-viable members (soma >= active_epsilon) of a column may
        // be knocked out of the viable population per tick, k = wta_floor_k.
        // The budget is shared across the column's firing neurons this tick
        // and initialized lazily on first touch. k = 0 → budget = viable
        // (legacy unbounded suppression). At least k viable members per
        // column always survive → total silence is structurally
        // unreachable. A bound on the operator, not a setpoint.
        let wta_floor_k = cfg().wta_floor_k();
        let wta_eps = cfg().active_epsilon();
        let mut wta_budget: HashMap<usize, i64> = HashMap::new();
        for (&fi, &spike_soma) in buf_fired.iter().zip(fired_drive.iter()) {
            if fi >= node_count { continue; }
            let fnode = &*node_ptr.add(fi);
            if fnode.sign < 0 { continue; }              // only excitatory fires inhibit
            let col = fnode.region as usize % REGION_COUNT;
            let column = &region_index[col];
            if column.is_empty() { continue; }
            if !wta_budget.contains_key(&col) {
                let mut viable = 0i64;
                for &ci in column.iter() {
                    if ci < node_count {
                        let cn = &*node_ptr.add(ci);
                        if cn.soma >= wta_eps { viable += 1; }
                    }
                }
                wta_budget.insert(col, (viable - wta_floor_k as i64).max(0));
            }
            if wta_budget[&col] <= 0 { continue; }       // floor reached: column done for this tick
            let drive_ratio = wta_drive_ratio(spike_soma, cfg().threshold_floor());
            let local_wta = wta_str * drive_ratio;
            let local_cap = ((column.len() as f32) * cfg().inhibitory_ratio()).ceil() as usize;
            if local_cap == 0 { continue; }
            // Randomize iteration start to prevent positional bias —
            // without this, neurons earlier in the column array are
            // always suppressed first, giving later-allocated neurons
            // a persistent survival advantage. Real basket cell
            // inhibition is distance/weight-dependent, not order-dependent.
            let start = rand_usize(column.len());
            let mut suppressed = 0usize;
            for j in 0..column.len() {
                let ci = column[(start + j) % column.len()];
                if ci == fi || ci >= node_count { continue; }
                let cn = &mut *node_ptr.add(ci);
                if cn.sign < 0 { continue; }              // don't suppress interneurons
                if cn.soma <= 0.0 { continue; }           // only active competitors
                let pre_viable = cn.soma >= wta_eps;
                cn.soma = (cn.soma - local_wta).max(E_K);
                suppressed += 1;
                stats.wta_suppressions += 1;
                // Charge the floor only when a viable member is knocked out
                // of the viable population; doomed members (0 < soma < eps)
                // can be pushed further without affecting the floor count.
                if pre_viable && cn.soma < wta_eps {
                    if let Some(b) = wta_budget.get_mut(&col) { *b -= 1; }
                }
                if suppressed >= local_cap { break; }
                if wta_budget.get(&col).copied().unwrap_or(0) <= 0 { break; }
            }
        }
    }

    for &i in &*buf_wake { active.insert(i); }

    // ── Phase 2b: Population-level neuromodulation ────────────────────
    // During sleep, brainstem nuclei (LC, VTA) are quiescent — no
    // prediction-driven NE/DA generation. decay() handles the NREM
    // neurochemistry trajectory (NE→0, DA→tonic floor).
    if !neuro.is_sleeping {
        let mut predicted: u32 = 0;
        let mut surprised: u32 = 0;
        for &fi in buf_fired.iter() {
            if fi >= node_count { continue; }
            let n = &*node_ptr.add(fi);
            if n.pre_dendrite > cfg().predict_threshold() {
                predicted += 1;
            } else {
                surprised += 1;
            }
        }
        let total = predicted + surprised;
        if total > 0 {
            let current_pred_rate = predicted as f32 / total as f32;
            let ne_target = surprised as f32 / total as f32;
            // DA encodes reward prediction error (RPE), not absolute
            // prediction rate. Real VTA neurons fire when outcomes are
            // BETTER than expected (Schultz 1997), pause when WORSE.
            // TD error: RPE = current - expected.
            // Positive RPE (predicting better than usual) → DA burst.
            // Negative RPE (predicting worse) → DA dip below baseline.
            // The smoothed rate is the brain's running expectation.
            let rpe = current_pred_rate - neuro.expected_prediction_rate;
            // Sigmoid transfer function (neuronal f-I curve):
            // VTA firing rate saturates at 0 and 1 via receptor kinetics,
            // not hard walls. k=5 gives a smooth but responsive curve.
            let da_target = 1.0 / (1.0 + (-5.0 * rpe).exp());
            neuro.expected_prediction_rate +=
                (current_pred_rate - neuro.expected_prediction_rate) * 0.02;
            neuro.dopamine += (da_target - neuro.dopamine) * (1.0 - cfg().da_decay());
            neuro.norepinephrine += (ne_target - neuro.norepinephrine) * (1.0 - cfg().ne_decay());
        }
    }

    // ── Phase 2c: T1.2 three-factor — trace decay + modulator reinforcement
    // (design doc §3.2/§3.3). Runs after Phase 2b so the freshest M(t)
    // (this tick's RPE-driven DA/NE update) converts the traces tagged by
    // earlier ticks' causal pairing. O(active traces) — the TraceSet holds
    // exactly the edges the LTP bumped within the decay tail, never a
    // 500M-slot arena sweep (tick budget ~1ms). See trace_decay_and_reinforce.
    trace_decay_and_reinforce(node_ptr, edge_ptr, edges, neuro);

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

            // Exponential STDP kernel (Bi & Poo 2001): LTP magnitude
            // decays with temporal distance, matching the LTD kernel.
            let tau = cfg().stdp_window() as f32 / 3.0;
            let temporal_decay = (-(dt as f32) / tau).exp();

            let _si_mod = si_mod;

            // Same-modality text core: synaptic growth scales continuously with
            // representational overlap instead of a hard similarity gate.
            let sim = cosine(&(*node_ptr.add(other)).pos, &si_pos);
            if sim > 0.0 {
                // Three-factor STDP: pre-post correlation × neuromodulatory gate.
                // NE (novelty/salience) is the sole learning rate gate.
                // DA is NOT included here — in this model DA tracks prediction
                // correctness, and high prediction accuracy should NOT boost
                // learning (nothing new to encode). DA's role is reinforcement
                // (future work), not Hebbian plasticity gating.
                let dw = cfg().ltp_rate() * temporal_decay * sim * (1.0 + neuro.norepinephrine);
                stats.ltp_events += 1;
                // Three-factor rule (T1.2): bump the eligibility trace (NE-gated via dw),
                // NOT the weight. The weight change is deferred to the DA-reinforcement
                // phase (Δw = M(t) · e), which fires when the reward signal arrives.
                if add_edge(node_ptr, node_count, edges, other, si, 0.0, dw, 0, true) { stats.new_edges += 1; }

                // Embedding drift: co-firing pulls positions together.
                // Symmetric: both neurons move equally (same rate as LTD
                // drift-apart). Gated on waking — cortical tuning curves
                // are stable during NREM sleep.
                if !neuro.is_sleeping {
                    let drift = cfg().embed_drift() * 0.5;
                    let source = &mut *node_ptr.add(si);
                    let other_node = &mut *node_ptr.add(other);
                    let drift_step = embedding_step_magnitude(&mut source.pos, &mut other_node.pos, drift, false);
                    if drift_step > 0.0 {
                        stats.embedding_drift_total += drift_step as f64;
                        stats.embedding_drift_events += 1;
                    }
                }
            }
        }
    }

    // Phase 3a-ii (embedding repulsion) removed.
    // Competitive separation now emerges from LTD-driven embedding drift-apart:
    // when an edge weakens via anti-causal LTD, the two neurons push apart in
    // embedding space. This mirrors the LTP attraction (co-firers pull together)
    // and replaces the explicit force-field repulsion with a mechanism grounded
    // in actual firing dynamics and synaptic plasticity.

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

unsafe fn pull_sleep_state(node_ptr: *mut Node, count: usize, pull_to_ek: f32, dendrite_scale: f32) {
    for ni in 0..count {
        let n = &mut *node_ptr.add(ni);
        if !n.soma.is_finite() { n.soma = 0.0; }
        if !n.dendrite.is_finite() { n.dendrite = 0.0; }
        n.soma += (E_K - n.soma) * pull_to_ek;
        n.dendrite *= dendrite_scale;
        n.refractory = 0;
    }
}

pub(crate) unsafe fn sleep_cycle(
    arena: &mut Arena,
    active: &mut HashSet<usize>,
    tick_n: &mut u32, neuro: &mut Neuromodulators,
    replay: &VecDeque<Vec<usize>>,
    buf_remove: &mut Vec<usize>, buf_fired: &mut Vec<usize>,
    buf_wake: &mut Vec<usize>,
) -> SleepReplaySummary {
    let mut sleep_stats = TickStats::default(); // throwaway — sleep has its own log events
    println!("[sleep] entering consolidation — {} sequences to replay", replay.len());
    active.clear();

    let mut replay_summary = SleepReplaySummary {
        replay_candidates: replay.len(),
        ..SleepReplaySummary::default()
    };

    // ── NREM neurochemistry: suppress brainstem generation, let decay converge ─
    // Setting is_sleeping = true makes decay() suppress NE/ACh generation
    // (LC and basal forebrain go silent) while DA decays toward a tonic
    // floor (VTA stays active) and 5-HT toward elevated baseline (dorsal
    // raphe active). The physics converges to the right NREM neurochemistry
    // instead of hardcoding it.
    neuro.is_sleeping = true;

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
            let e = &mut *edge_ptr.add(off + ei);
            if !e.weight.is_finite() {
                e.weight = 0.0;
                continue;
            }
            sum_w += e.weight as f64;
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
            if !e.weight.is_finite() {
                e.weight = 0.0;
            }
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
    }
    // T1.2: SHY pruning compacts each node's edge block IN PLACE — surviving
    // edges shift slots, so the TraceSet's (owner, slot) keys are stale.
    // Rebuild from the arena (O(edges), once per sleep — sleep already walks
    // every edge twice: SHY mean pass + pruning pass, then compact).
    arena.edges.traces.rebuild(node_ptr, count, edge_ptr);
    // Bias the network toward the potassium floor before replay rather than
    // hard-zeroing every membrane. NREM down states suppress excitability, but
    // they are not a perfect state erase.
    pull_sleep_state(node_ptr, count, 0.8, 0.2);
    println!("[sleep] SHY downscale complete — {} weak edges pruned", pruned);

    // ── Phase 2: Replay with NREM-like up/down structure ─────────────
    // Each replay sequence seeds an up state and is allowed to run until
    // replay-driven spiking actually dies out. The following down state is
    // maintained only until hyperpolarization yields silence again.
    // STDP drives consolidation naturally from spike timing — no forced
    // weight changes. Low ACh shifts the balance toward LTP during replay.
    //
    // Replay order is intentionally stochastic instead of hand-biased.
    // Real replay salience should eventually come from the network's own
    // attractor landscape and synaptic load; until that state exists,
    // explicit recency weighting just injects a policy.
    let n_seq = replay.len();
    let mut sleep_ticks: u32 = 0;
    let sleep_budget = cfg().sleep_ticks();

    // Build a replay order from stochastic reactivation weighted by how
    // recently the current substrate has touched each trace. This keeps
    // replay tied to ongoing salience instead of sweeping a FIFO uniformly.
    let recency_scale = cfg().stdp_window().max(1) as f32;
    let mut weighted_candidates: Vec<(usize, f32)> = replay.iter().enumerate()
        .map(|(seq_idx, indices)| {
            let mut age_sum = 0.0_f32;
            let mut age_n = 0usize;
            for &idx in indices {
                if idx >= count { continue; }
                let last_spike = (*node_ptr.add(idx)).last_spike;
                let age = if last_spike > 0 {
                    tick_n.saturating_sub(last_spike) as f32
                } else {
                    recency_scale * 4.0
                };
                age_sum += age;
                age_n += 1;
            }
            let mean_age = if age_n > 0 {
                age_sum / age_n as f32
            } else {
                recency_scale * 4.0
            };
            let weight = 1.0 / (1.0 + mean_age / recency_scale);
            (seq_idx, weight.max(0.01))
        })
        .collect();

    let mut order: Vec<usize> = Vec::with_capacity(weighted_candidates.len());
    let mut rng = (*tick_n).wrapping_add(0xDEAD_BEEF);
    while !weighted_candidates.is_empty() {
        let total_weight: f32 = weighted_candidates.iter().map(|(_, weight)| *weight).sum();
        if total_weight <= 0.0 {
            order.extend(weighted_candidates.drain(..).map(|(seq_idx, _)| seq_idx));
            break;
        }

        rng = rng.wrapping_mul(0x6C62_272E).wrapping_add(0x07BB_0142);
        let mut pick = (rng as f32 / u32::MAX as f32) * total_weight;
        let mut chosen = weighted_candidates.len() - 1;
        for (i, (_, weight)) in weighted_candidates.iter().enumerate() {
            pick -= *weight;
            if pick <= 0.0 {
                chosen = i;
                break;
            }
        }
        order.push(weighted_candidates.swap_remove(chosen).0);
    }

    let mut replayed = 0usize;
    let mut replay_hashes: Vec<u64> = Vec::new();
    let mut replay_unique_nodes: HashSet<usize> = HashSet::new();
    let mut replay_total_nodes = 0usize;
    for &seq_idx in &order {
        if seq_idx >= n_seq { continue; }
        if sleep_ticks >= sleep_budget { break; }
        if !active.is_empty() { active.clear(); }
        replayed += 1;

        let indices = &replay[seq_idx];
        replay_hashes.push(fingerprint_indices(indices));
        replay_total_nodes += indices.len();
        for &idx in indices {
            replay_unique_nodes.insert(idx);
        }

        // ── Up state: seed the sequence and let STDP do the work ─────
        // Replay strength is intentionally weak relative to waking input.
        // NREM sharp-wave ripple drive should bias cortical sequences toward
        // reinstatement, not re-ignite the full waking avalanche.
        // NREM neurochemistry is maintained by decay() with is_sleeping=true:
        // DA decays toward tonic VTA floor (0.6), NE/ACh drain toward zero.
        // No re-injection needed — the decay dynamics converge naturally.

        for &idx in indices {
            if idx >= count { continue; }
            (*node_ptr.add(idx)).soma = cfg().input_strength() * SLEEP_REPLAY_INPUT_RATIO;
            active.insert(idx);
        }

        loop {
            *tick_n = tick_n.wrapping_add(1);
            sleep_ticks += 1;
            tick(node_ptr, count, arena.edges.ptr(), &mut arena.edges,
                 active, *tick_n, neuro, &arena.region_index,
                 buf_remove, buf_fired, buf_wake, &mut sleep_stats);
            if sleep_ticks >= sleep_budget { break; }
            if sleep_stats.fired == 0 { break; }
        }

        // ── Down state: global hyperpolarization ──────────────────────
        // Pull the network toward the K+ reversal floor instead of forcing a
        // perfect reset. This keeps down states suppressive without turning
        // sleep into a hard boundary that erases all latent state at once.
        // The down state persists only until suppression actually produces a
        // silent tick, instead of consuming a hand-set duration.
        active.clear();
        loop {
            pull_sleep_state(node_ptr, count, 0.9, 0.1);
            *tick_n = tick_n.wrapping_add(1);
            sleep_ticks += 1;
            // tick with empty active set — only decay/leak, no firing
            tick(node_ptr, count, arena.edges.ptr(), &mut arena.edges,
                 active, *tick_n, neuro, &arena.region_index,
                 buf_remove, buf_fired, buf_wake, &mut sleep_stats);
            if sleep_stats.fired == 0 { break; }
            active.clear();
        }

        if sleep_ticks >= sleep_budget { break; }
    }

    active.clear();

    // Compact the edge arena — reclaim dead space from pruning + growth
    arena.edges.compact(node_ptr, count);

    // Gradual wake-up: don't hard-reset neuromodulators. Just clear the
    // sleep flag and let decay() naturally converge from NREM state to
    // waking baselines. NE rises from 0→0.1 (LC reactivation), DA falls
    // from 0.6→0.1 (VTA returns to baseline), ACh follows NE upward.
    // This creates a realistic ~50-100 tick "groggy" transition period.
    neuro.is_sleeping = false;
    if !replay_hashes.is_empty() {
        let unique_hashes: HashSet<u64> = replay_hashes.iter().copied().collect();
        replay_summary.replayed_sequences = replayed;
        replay_summary.replay_diversity = unique_hashes.len() as f32 / replay_hashes.len() as f32;
        replay_summary.replay_overlap = if replay_total_nodes > 0 {
            1.0 - replay_unique_nodes.len() as f32 / replay_total_nodes as f32
        } else {
            0.0
        };
        replay_summary.replay_hashes = replay_hashes;
    }
    println!("[sleep] consolidation complete — {} ticks, {} sequences replayed",
             sleep_ticks, replayed);
    replay_summary
}

