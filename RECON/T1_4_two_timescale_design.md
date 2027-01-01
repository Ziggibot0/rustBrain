# T1.4 — Two-timescale controller restructure (design + acceptance criteria)

**Date:** 2026-12-31 (revised 2027-01-01) · **Status:** IMPLEMENTED — 28/28 tests green (debug + release builds), live-validation gate pending
**Predecessor:** T1.3 (live-validated, thorough-fed, 542c143) · **Successor:** T1.5 (criticality targeting)
**Basis:** PROJECT_THREAD.md death diagnosis (April) + RECON/findings_stabilization.md Q5 (redesign recipe,
cited literature) + T1.1/T1.2/T1.3 structural bounds already live.

---

## 1. What killed the April controller (recap, verified against code)

`equilibrium_update()` (every 100 ticks) ran **six-plus coupled delayed feedback loops sharing five EMAs**
onto ~12 cfg actuators, through a nonlinear gain scheduler (`stability_profile`) evaluated on those same
delayed EMAs:

1. firing rate → threshold → excitability → firing rate
2. branching ratio → `recurrent_scale` → input/recurrent drive → branching ratio
3. edge growth → `growth_pressure` → threshold push → firing → growth
4. mean weight → `reverb_scale` → reverb boost → mean weight (positive feedback)
5. signed weight → LTP/LTD ratio **and** magnitude (two actuators, one variable)
6. underfiring → `recovery_drive` → noise/input → firing rate → underfiring

Plant facts: slowest membrane mode = `ABSTRACT_HL_MULT × BASE_HALF_LIFE` = 33.5 × 69 ≈ **2,311 ticks**;
rate measurement EMA used asymmetric α (rise 0.05 → **τ ≈ 2,000 ticks of measurement lag**); actuation
grid 100 ticks. Measurement lag alone put the rate loop's phase past the Hopf point at the gains needed
to track. Gain scheduling on delayed noisy EMAs is the Shamma & Athans (1992) hazard. The asymmetric
proportional gains (up 0.02 / down 0.25) were a minor term next to the ×10 integral — the asymmetry was
nearly cosmetic at steady state; the coupling was the disease.

## 2. What changed since April (why the controller can be smaller now)

The structural interventions took over the safety roles the gain scheduler was (badly) playing:

| April job (stability_profile output) | Now handled by | Controller role after T1.4 |
|---|---|---|
| `recurrent_scale` (brake recurrence when branching hot) | **T1.1** per-target per-tick drive budget (`capped_recurrent_drive`, cap 0.9×threshold) — single-tick threshold crossing unreachable by construction | **deleted** — branching becomes a *measured* quantity (T1.5 target), never an actuator |
| `plasticity_brake`, `ltd_boost` | **T1.2** three-factor (modulator × eligibility gating) + **T1.3** multiplicative sign-preserving LTD | **deleted** — plasticity rates set only by the weight loop |
| silence/avalanche/collapse protection | **T1.3** k-WTA floor + divisive input normalization + bounded LTD | not the controller's job (structurally unreachable) |
| `exploratory_scale`, `sampling_scale`, `reverb_scale` | noise/input/reverb become **derived feedforward tracking values** (fixed ratios of the slow state) | **deleted** as scheduled gains |

## 3. Design: two-timescale separation (Tikhonov / singular perturbation)

**Fast layer (per tick) — unchanged, structurally bounded.** Neuron dynamics, T1.1 drive cap, T1.3
normalization + WTA floor + multiplicative LTD, T1.2 trace decay + modulator gating. All bounded
operators, no parameter feedback → ISS by construction. **T1.4 does not touch `tick()`.**

**Slow layer (event-driven) — the reduced model.** Parameters are states of a slow subsystem updated
only when a trigger fires, with per-event bounded steps. Two loops, one per controlled variable:

### 3.1 Controlled variables and actuators (actuator separation)

| Controlled variable | Sensor (100-tick sample) | Integrator | Actuator | Notes |
|---|---|---|---|---|
| firing rate | `rate_est` (symmetric EMA α=0.2) | `RateLoop.integral` (Ti=2400) | `threshold_floor`, step-capped ±0.03/event | only homeostatic loop |
| signed mean weight | `weight_est` (symmetric EMA α=0.2) | `WeightLoop.integral` (Ti=2400) | plasticity scale ∈ [0.2, 3.0] → `ltp_rate`; `ltd_rate = ltp / LTP_LTD_RATIO` (fixed 5.0, BCM-style) | only plasticity loop; April's redundant ratio+magnitude pair collapsed to ONE scalar actuator |
| branching ratio | `branching_est` | **none** | **none** | measured for T1.5; T1.1 cap makes gain scheduling redundant |
| edge growth | `edge_growth_est` | **none** | **none** | measured; neurogenesis gate is a statistical threshold |
| mean edge count | sampled | **none** | **none** | measured; per-neuron connectivity scaling lives in `tick()` |

**Derived feedforward tracking values** (recomputed every sample, cheap arithmetic, no feedback loop):
`noise_amp`, `input_strength`, `active_epsilon` (track `threshold_floor` via `drive_seed = min(floor,
THRESHOLD_FLOOR)` + recovery lift), `reverb_boost` (tracks `mean_weight_est`), `ltp_sample_cap`
(fixed), soma leak / neurogenesis cofire / abstraction weights (same derived formulas as April, now fed
by measured estimates). April's rule preserved: **braking must never inflate noise or input above seed.**

**Recovery without a second loop:** April's `recovery_drive` EMA (a separate delayed state coupling to
noise/input) is deleted. ~~The recovery lift is derived from the *same* rate integrator:
`recovery_lift = clamp(−I / 0.07, 0, 1)` — one integrator, one controlled variable, derived uses only.~~
**REVISED 2027-01-01 (caught by the §5 acceptance tests):** deriving the lift from the control integral
conflicts with the §3.3 anti-windup — at the low bound the integral bleeds toward zero, erasing the lift
exactly when the floor is pinned and the network is starved (burst/collapse test measured lift ≈ 0.16
after 10,000 ticks of pinned silence, design assumed ≈ 0.9). The lift now lives in a **dedicated
one-way accumulator** `RateLoop.recovery`: EMA of the deficit `clamp((target − rate)/target, 0, 1)`,
α = 0.05 per sample (τ ≈ 2,000 ticks), updated every sample, sleep-bleeded. It is NOT a control loop —
no setpoint, no actuator feedback, immune to actuator clamps. Astability kept: lift → 1 only
asymptotically. See Addendum A.

### 3.2 Delay budget (the core inequality)

| Component | Lag |
|---|---|
| sampling grid (fixed, 100 ticks) | 100 ticks |
| symmetric window EMA (α=0.2 → τ = 5 updates) | ≈ 500 ticks |
| **total measurement delay L (conservative)** | **≈ 600 ticks** |

**Integral time constant Ti = 2,400 ticks = 4 × L** (Åström/Ziegler–Nichols rule of thumb: Ti ≥ 4L for
delay-dominated loops; findings_stabilization.md Q5). Event spacing does not change Ti: the integral
accumulates `e·dt/Ti` with leaky decay `exp(−dt/Ti)`, so `I_ss ≈ e` for any event spacing ≪ Ti — the
design is event-spacing invariant. April's measurement lag (τ ≈ 2,000 ticks asymmetric) is replaced by
symmetric α=0.2 (τ = 500): **speed moved from the integrator to the measurement**, which is exactly the
two-timescale fix — fast measurement (less phase lag), slow integral (larger delay margin).

Actuation latency between events (≤ T_min = 300 ticks, zero-order hold) adds no destabilizing phase lag
at the crossover — it coarsens correction, bounded by the per-event step cap.

### 3.3 Rate loop (asymmetric gains kept, now step-capped)

```
e      = 0.1 · tanh((rate_est − target) / 0.1)        // soft setpoint: saturating error (findings Q5)
kp     = KP_DOWN (0.25) if e < 0 else KP_UP (0.02)   // April's asymmetry KEPT: fast relief, slow push
I     *= exp(−dt / Ti)                                 // leaky, Ti = 2400 ticks, dt clamped ≤ 1200
I     += e · dt / Ti                                   // event-spacing invariant
step   = clamp(kp·e + I, −0.03, +0.03)                 // per-event step cap δ_max
floor  = clamp(floor + step, 0.01, 1.0)
```

**Anti-windup (integrator clamping, Åström):** when the floor is pinned against the error direction
(`floor ≤ 0.01 && step < 0` or `floor ≥ 1.0 && step > 0`), `I` does not accumulate that event. Sleep
bleeds `I` toward the saturation-consistent value (back-calculation flavor) and relaxes the floor toward
seed (0.12 drift — April's validated sleep behavior kept).

**Why the asymmetry is safe now:** April's 12.5× gain ratio wound up because the integral (×10·e) and
the coupled loops had no step cap and shared EMAs. Here both directions share Ti, δ_max, and the trigger
band; the proportional asymmetry only shapes transient approach speed. The oscillation test (§5) runs
the closed loop *with* the asymmetric gains to prove it.

### 3.4 Weight loop (symmetric, one actuator)

```
e_w    = clamp((weight_est − target_w) / target_w, −1, +1)   // relative, soft-clamped
I_w   *= exp(−dt / Ti);  I_w += e_w · dt / Ti
scale  = clamp(1.0 − KP_W·e_w − I_w, 0.2, 3.0)               // KP_W = 0.5
ltp    = clamp(LTP_RATE · scale, 0.001, 0.1)
ltd    = clamp(ltp / LTP_LTD_RATIO, 0.0005, 0.05)            // ratio FIXED at 5.0
```

Same integrator clamp on scale saturation. April drove ratio AND magnitude from two independent error
terms on one variable (redundant coupling) — collapsed to one integrator → one scalar actuator. The
fixed 5:1 LTP:LTD ratio is a biological parameter (BCM-style), not a control output. T1.3's live run
showed sign-preserving LTD heals E/I imbalance under feeding; the magnitude actuator preserves that.

### 3.5 Event-driven updates (Tabuada 2007)

Replace unconditional every-100-tick actuation with a **band trigger + dwell time**:

- sample every 100 ticks (fixed grid — keeps measurement delay analyzable and sampling cost bounded);
- update window estimates + derived tracking values every sample (cheap);
- actuate a loop only when its error leaves the band: `|rate_est − target| > 0.02` OR
  `|weight_est − target_w|/target_w > 0.2`, with minimum inter-event interval **T_min = 300 ticks**
  (anti-chatter / Zeno guard);
- inside the band, parameters freeze — the system **hovers in a window, it does not converge to a
  fixed point** (astability framing, Sean 12-28: "equilibrium is death, windows to hover in"). The band
  deadzone IS the hover window; a small steady-state offset inside it is a feature, not a bug.

April's fixed 100-tick actuation grid was a periodic sampler — a classic limit-cycle source in delay
loops. Event-driven actuation removes the periodic excitation.

## 4. Deletions

- `stability_profile()` + `StabilityProfile` struct (8 scheduled gains) — **deleted**.
- `recovery_drive` EMA — **deleted** (recovery lift moved to the dedicated `RateLoop.recovery`
  accumulator — see §3.1 revision and Addendum A; originally planned as a derived use of the rate
  integrator, which the anti-windup conflict killed).
- `firing_rate_integral` on `EquilibriumState` — **moved into `RateLoop`** (with explicit Ti + clamp).
- Asymmetric measurement EMAs (fr 0.05/0.1, br 0.2/0.05) — **replaced** by symmetric α=0.2 windows.
- `branch_pressure` / `growth_pressure` / `structural_pressure` as control inputs — **deleted**
  (those quantities remain *measured* on `EquilibriumState` for diagnostics and T1.5).
- 3 unit tests that tested `stability_profile` directly — **deleted** (their intent is covered by the
  structural-bounds tests in T1.1/T1.3 plus the new actuator-separation test).

## 5. Test plan (acceptance criteria)

GNU toolchain, full suite green (BUILD_ENV.md commands). Test inventory changes:

**Deleted (3):** `stability_profile_uses_one_load_signal_for_all_brakes`,
`structural_load_adds_braking_before_growth_ratio_runs_hot`,
`underfiring_relief_reduces_threshold_push_and_restores_exploration`.

**Rewritten (4):**
1. `controller_does_not_schedule_on_branching_or_growth` — identical rate/weight windows differing only
   in branching/growth produce identical `threshold_floor` and LTP/LTD (actuator separation: measured
   quantities never actuate). Replaces the supercritical-braking test; structural braking is asserted
   by T1.1's `drive_cap_makes_single_tick_crossing_unreachable` + `burst_propagation_is_bounded_under_drive_cap`.
2. `sleep_relaxes_floor_and_bleeds_integral_vs_wake` — wake silence raises recovery lift and relieves
   the floor; sleep bleeds the integral and relaxes the floor toward seed without relief.
3. `burst_then_collapse_recovers_drive_via_integrator` — burst raises the floor (slow push), collapse
   below band triggers relief; recovery lift > 0.2 and noise/input recover toward seed.
4. `sleep_updates_bleed_controller_state_instead_of_winding_it_up` — same assertions, new state
   (`RateLoop` integral bleed, floor stays > 0.1, relaxes toward seed).

**New (3):**
5. `slow_controller_does_not_oscillate_with_asymmetric_gains` — **the required oscillation-aware test.**
   Closed-loop discrete simulation: per-tick plant (rate follows excitability = SEED/floor with τ = 50),
   100-tick sampling, symmetric EMA measurement (α=0.2), `RateLoop` + band trigger with the real
   constants. Burst perturbation at t = 5,000 (rate forced to 0.3 for 300 ticks), then release.
   Asserts: (a) rate returns within 2×band of target within 20,000 ticks; (b) sign changes of
   (rate − target) after the burst ≤ 3 (no sustained ringing — April's controller would ring);
   (c) threshold stays in [0.01, 1.0]; (d) repeated with symmetric gains (0.135/0.135) → same
   oscillation count, i.e. **the asymmetric gains do not create a limit cycle**.
6. `event_trigger_respects_band_and_min_interval` — no actuation inside the band; actuation outside;
   event spacing ≥ T_min = 300.
7. `integrator_clamp_prevents_windup_at_floor_saturation` — sustained overfire pins the floor at 1.0;
   integral stops accumulating (clamp); release to silence → floor recovers promptly (no windup delay).

**Untouched (all T1.1/T1.2/T1.3 tests):** drive cap, burst propagation, eligibility/triple, three-factor,
WTA floor, input normalization, multiplicative LTD — they exercise `tick()` mechanisms, which T1.4
does not modify.

## 6. Honest behavior changes vs. April (for the live-validation gate)

1. Branching ratio, edge growth, mean edge count no longer move any actuator (measured only).
2. `ltd_boost`, `exploratory_scale`, `sampling_scale`, `reverb_scale` fixed at 1.0 / removed — noise,
   input, reverb, sampling cap are derived tracking values, not scheduled gains.
3. Recovery lift comes from a dedicated one-way accumulator (`RateLoop.recovery`, EMA of deficit,
   τ ≈ 2,000) instead of April's `recovery_drive` EMA (τ ≈ 3,300) and instead of the originally
   planned rate-integral derivation (Addendum A) — recovery is slightly faster, sleep-bleeded, and
   immune to actuator clamps.
4. Weight loop drives magnitude only; the LTP:LTD ratio is fixed at 5.0 (was adaptive 0.5–2.5×).
5. Actuation is event-driven: between band crossings, threshold/LTP/LTD are frozen (derived tracking
   values still update every sample).

None of these touch the fast layer or the structural bounds. The T1.3 live-validation protocol (thorough
corpus feed + sleep cycles, mean_weight/neg%/active_count trajectory) is the gate before T1.4 is called
live-validated; that run needs Sean's OK (single-slot :8091 contention, 6GB state).

## 7. Execution notes

- Implemented by Juniper directly (not delegated): three consecutive builder dispatches died earlier
  today (12-31) on gateway compression collisions (see PROJECT_THREAD T1.3 dispatch record); T1.4 is
  architecture work with full context already loaded — dispatching would re-derive it child-side, which
  is the failure mode that killed the T1.3 delegates.
- Knobs: constants only (T1.1/T1.3 ParamMeta precedent), no config.json additions.
- `tick()` untouched; blast radius = `equilibrium_update`, `EquilibriumState`, constants, tests.

---

## Addendum A — the recovery-lift conflict (found by the acceptance tests, 2027-01-01)

**The conflict.** The original design (§3.1) derived the recovery lift from the rate loop's control
integral (`lift = clamp(−I / 0.07, 0, 1)`), assuming sustained silence would wind I to ≈ −0.064 and
hold the lift near 1. But §3.3's anti-windup (correct for the control integral) *bleeds* I toward zero
while the floor is pinned at the low bound. The two design elements contradict: the anti-windup erases
the lift exactly when it is needed most — floor at 0.01, network starved, drive about to collapse to
the channel-noise floor.

**Evidence.** `burst_then_collapse_recovers_drive_via_integrator` failed on first run: after 4 burst
samples + 100 collapse samples (10,000 ticks), the floor pinned at 0.01 around t ≈ 7,700, and the
remaining ~12 events each bled the integral (leak-only at the bound), decaying lift from ≈ 0.70 to
≈ 0.16 — below the 0.2 acceptance threshold. The design trace had assumed accumulation continued at
the bound.

**Resolution.** The lift gets its own one-way accumulator, `RateLoop.recovery`:

```
deficit  = clamp((target_rate − rate_est) / target_rate, 0, 1)   // one-sided underfire severity
recovery += (deficit − recovery) · 0.05                          // every sample, τ ≈ 2,000 ticks
sleep:   recovery *= 0.65                                        // April's validated bleed
lift      = clamp(recovery, 0, 1)
```

This is not a second control loop: no setpoint, no actuator feedback, no trigger — it is a derived
tracking value in the same category as the window EMAs (updated every sample, cheap arithmetic). It
is immune to actuator clamps by construction. Astability is preserved: deficit ≤ 1 and the EMA is
contraction-mapping, so lift → 1 only asymptotically — recovery approaches the seed gap but never
fully reaches it; the network keeps searching.

**Lesson (for the ledger).** Two correct local mechanisms (anti-windup, lift-from-integral) can
contradict globally when they share a state variable. The §5 acceptance tests caught it on first run
before any live validation — the test-first gate doing exactly its job. When a design says "derived
from X", verify X survives the other mechanisms acting on it.