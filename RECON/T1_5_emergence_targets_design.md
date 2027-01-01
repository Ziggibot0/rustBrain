# T1.5 — Emergence targets: measure first, hover second (design + acceptance criteria)

**Date:** 2027-01-01 · **Status:** DESIGN — pending Sean's review
**Predecessor:** T1.4 (live-validated PASS, cadd1cf) · **Successor:** T1.6 / T4 preprint
**Basis:** PROJECT_THREAD.md item 6 + Sean's astability framing (12-28: "windows to hover in
perpetually, not setpoints to converge to… equilibrium = death"; 12-29: additive, emergence =
the bet, laptop-class falsifiable demonstration) + T1.4 live-run observations
(run_live/OBSERVATIONS.md, tier-1 measurements).

---

## 1. What T1.5 is (and what it is not)

Item 6 defines four measurable emergence targets: **next-word stability on held-out corpus
sentences; σ ≈ 1 criticality (branching-ratio estimator); recall recovered after replay/sleep;
firing rate in the 5–10% band.** "Numbers here = the preprint (T4)" — T1.5 produces the
measurements, not the claims.

Sean's framing is binding on the design:

- Targets are **windows to hover in perpetually, not setpoints to converge to**. The target is
  *astability*: perpetual imbalance, balance asymptotic/unachievable. Measure "distance from
  balance": it must stay > 0, stay in-window, and keep driving correction.
- σ ≈ 1 is a **dynamic-regime anchor**, not a settled state. A metric that converges to a fixed
  point and sits there is a FAILURE signal (equilibrium = death), not a success.
- **Additive**: nothing removed from T1.3/T1.4 machinery. Emergence is the bet.
- **Laptop-class**: online learning from raw experience on little RAM, no GPU, no datacenter —
  the falsifiable demonstration.

T1.5 is NOT a convergence controller, NOT new learning machinery, NOT a rewrite of tick().

## 2. Tier-1 baseline from the T1.4 live run (what we already know)

All from run_live/OBSERVATIONS.md + source verification (2027-01-01):

1. **The firing band is already achieved under input, without any targeting controller.**
   Feed-phase firing_rate: mean 0.0890, median 0.0886, p90 0.0930 — hovering inside 5–10%.
   Peak fired_count 7,599 (12.6% of nodes); no avalanche.
2. **The band collapses without input.** Idle phase: 638/677 samples zero-fired (94.2%);
   longest zero-run 294 samples. Feed phase: 0/500 zero-fired. Quiescence is inherited
   (T1.3 archived tail: 88% zero-fired, longest run 239) — it lives in neuron dynamics, not
   in controller authority. Idle hovering is T1.5's problem statement, not a T1.4 regression.
3. **σ is computed but invisible.** `smoothed_branching_ratio` = EMA(α = 0.2) of
   `recent_window.wakeups / recent_window.fired` (physics.rs:198–216), initialized at
   `TARGET_BRANCHING_RATIO = 1.0` (constants.rs:35: "each spike should wake roughly one future
   spike on average"). It is **never emitted to the JSONL and never actuated** — pure
   measurement state today. The estimator exists; the observation does not.
4. **`active_set_recurrence` is dead**: 0 in all 500 feed samples. Candidate hook for
   next-word stability, currently unwired or measuring something that never occurs. Must be
   investigated before trusting it.
5. **`embedding_drift_mean` works** (~0.0005 during feed) — usable drift signal.
6. **Mean edge count is the nominated controlled variable.** physics.rs:223–226 (T1.4 comment):
   "Measured, never actuates… T1.5 may target it as a controlled variable. April's
   structural_pressure (a control input) is deleted."
7. **Sleep machinery is real and measurable**: 2 cycles in the T1.4 run, 2,042 sequences
   replayed, 1,929,521 edges SHY-pruned; triggers = synaptic pressure ≥ 50.0 with rx drained
   (main.rs:712–722); pressure model verified (LTP × 0.002 ≈ observed). Recall-recovery probes
   have genuine sleep events to measure across.
8. **No prediction endpoint exists.** Routes: /api/books, /api/book/:name, /api/context,
   /api/sensory, /api/stop_training. The observation protocol polls /api/context (~0.7 s,
   association waves lag input 2–4 s) — workable but coarse for ranked next-word scores.

## 3. Design — three deliverables, in strict order

### A. Measurement layer (additive, zero behavior change)

- Emit into the JSONL diag sample: `smoothed_branching_ratio` + the raw window components
  (`recent_window.fired`, `recent_window.wakeups`) + `mean_ec`. Pure observability: the
  controller does not read these fields, so emitting them cannot change behavior.
- Investigate `active_set_recurrence` (why always 0?): wire it to a real recurrence measure or
  document it as dead and stop counting it.
- New endpoint `GET/POST /api/probe`: prefix in → ranked candidate word nodes out (top-k with
  activation margin). Built on /api/context internals; returns scores, not just the active set.
- **Acceptance**: unit tests for emission + probe (fixed k, fixed seed); diag fields non-zero in
  a debug run; `tick()` and controller outputs bit-identical on a fixed seed (regression test).

### B. Probe harness (run_live tooling, additive)

- **Held-out set**: N sentences withheld from the feed (e.g. 5,000; split recorded in the run
  manifest). Probe = prefix → expected next word. Score: top-1 / top-5 hit rate against the
  chance baseline (1 / unique_words ≈ 1/59,322 on the T1.4 corpus).
- **Stability**: repeat probes across R noise realizations → top-1 agreement rate. Stability =
  consistency under perturbation, not correctness alone.
- **Recall recovery**: probe before a sleep cycle → sleep → probe after → recovery ratio
  (post/pre). Measured at every sleep cycle via the lifecycle stream.
- **Band stats**: firing_rate time-in-band, feed vs idle, per run.
- **Acceptance**: harness runs end-to-end in run_live isolation, emits a scores JSON next to
  OBSERVATIONS.jsonl, reproducible from the same brain.bin + probe list.

### C. Hover mechanism (CONDITIONAL — gated on A+B data, never built speculatively)

- **Decision gate**: after a baseline run with A+B, if σ or mean_ec drifts outside a
  data-derived window, add the minimal hover loop. If the baseline already hovers, C stays
  unbuilt and T1.5 closes as a measurement milestone.
- The loop, if built: ONE bounded integrator with a deadband (the window), ONE actuator,
  timescale strictly slower than T1.4's rate/weight loops (three-timescale separation),
  event-driven updates (Tabuada 2007), and the April rule inviolate: braking/hover actuation
  must NEVER inflate noise or input above seed. Windows are derived from the baseline
  distributions, never invented.
- **Idle hovering candidate** (if quiescence persists after B): endogenous reverb floor
  (`recurrent_scale`) so the active set self-sustains without input — additive, bounded.
  Measure first; the T1.4 controller already lifts drive to max seed in idle
  (input_strength 0.934–1.0) and neurons stay silent, which says the gap is endogenous
  activity, not drive magnitude.
- **Explicit non-goals**: no convergence to setpoints; no new coupled delayed loops (T1.4's
  death diagnosis, §1 of that doc); no removal of T1.3/T1.4 machinery; no GPU/cloud dependency.

## 4. Metrics and windows (astability, per Sean's framing)

| metric | estimator | window | distance-from-balance rule |
|---|---|---|---|
| σ (criticality) | smoothed_branching_ratio (wakeups/fired, EMA α=0.2) | ≈ 1.0 anchor; window from baseline data | hovers around 1; settling AT 1 forever = failure signal |
| firing rate | per-sample firing_rate | 5–10% (item 6) | time-in-band; idle gap = the problem statement |
| next-word stability | /api/probe top-1/top-5 vs held-out | no invented numbers — baseline first | consistency across noise realizations ≥ threshold set from data |
| recall recovery | post/pre sleep probe ratio | ≥ 1.0 (no decay) | measured at every sleep cycle |
| mean edge count | mean_ec (measured, never actuated) | from baseline | nominated control variable (T1.4 comment); actuated only via C's gate |

Every metric must keep driving correction: a window entry that stops moving for an extended
period is treated as a stall to investigate, not a victory to record.

## 5. Test plan (acceptance criteria)

1. Unit: emission fields present + correct on a seeded debug run; /api/probe returns ranked
   candidates for a known prefix; active_set_recurrence investigated (fixed or documented dead).
2. Regression: tick() untouched; controller actuator outputs bit-identical on fixed seed vs
   pre-T1.5 binary (measurement-only guarantee).
3. Live gate (run_live, thorough-feed protocol): a run producing (i) σ trace, (ii) probe scores
   across ≥ 1 sleep cycle (recall recovery), (iii) band stats feed vs idle, (iv) stability
   across R noise realizations. Verdict recorded in PROJECT_THREAD.md item 6 + OBSERVATIONS.md.
4. Binary: `caden_t15.exe`; run_live isolation (April state pristine); UTF-8 char-boundary rule;
   process status by polling, never tasklist/mtime.

## 6. Honest behavior changes vs T1.4

- A + B: **none** — measurement only. Any observed behavior delta is a bug, by definition.
- C (only if gated in): idle activity appears (quiescence resolved by design, not by accident);
  feed behavior unchanged; σ / mean_ec bounded to data-derived windows instead of drifting free.

## 7. Execution notes

- Order is A → B → baseline run → C gate. Do not build C before the data.
- Artifacts: run_live/OBSERVATIONS.* pattern extended with probe scores; this doc gains a
  results section at the live gate; PROJECT_THREAD.md item 6 flips to live-validated on pass.
- Open questions to settle during A: (a) what exactly `recent_window` counts and its length;
  (b) whether /api/probe ranks by activation margin or edge weight; (c) held-out split policy
  (random vs last-N) — recorded in the run manifest either way.