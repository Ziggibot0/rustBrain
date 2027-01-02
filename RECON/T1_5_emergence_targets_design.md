# T1.5 — Emergence targets: measure first, hover second (design + acceptance criteria)

**Date:** 2027-01-01 · **Status:** APPROVED — Sean delegated execution (01-01 11:18 EST: "you have the next part to work on as per the trajectory plan"). Part A implemented same day; see §8.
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
4. **`active_set_recurrence` is NOT dead — it is exact-set recurrence, and it is legitimately
   ~0.** *(Corrected 2027-01-01 during Part A implementation; the original "dead/unwired"
   claim below is retracted.)* Verified wiring: main.rs:198–202 counts how many of the last
   256 diag samples had the SAME active-set hash (`remember_active_hash`, FNV over exact
   membership, rolling window of 256). It returned 0 in all feed samples because exact active
   -set repeats are rare in a high-dimensional set — the field measures something real, just
   too strict for next-word stability. Harness should use word-overlap stability instead
   (Part B); the field stays as-is (additive, zero behavior change).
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

### A. Measurement layer (additive, zero behavior change) — IMPLEMENTED 2027-01-01

- Emit into the JSONL diag sample: `smoothed_branching_ratio` + `smoothed_edge_growth` (both
  EMA'd in EquilibriumState, copied read-only by `apply_sample_telemetry`) + `window_fired`
  (the raw σ denominator; `wakeups` was already emitted, so σ_raw = wakeups/window_fired is
  recomputable offline). *Correction: `mean_ec` needed no work — `mean_edge_count` was already
  emitted (logging.rs:286).* Pure observability: the controller does not read these fields, so
  emitting them cannot change behavior — enforced by the existing regression test
  `controller_does_not_schedule_on_branching_or_growth` (green).
- `active_set_recurrence`: investigated, NOT dead — see §2 item 4 (corrected). Left as-is.
- New endpoint `POST /api/probe` ({"text": prefix}): enqueues through the normal input path —
  the only input path that exists, so zero physics change — and returns
  `{"status","tick","poll"}`. Ranked output comes from `/api/context`, which now carries
  per-entry `soma` (activation margin) alongside text + recency; entries are already sorted
  by soma then recency (diagnostics.rs build_context). *Documented caveat: re-sending a probe
  prefix LTP-strengthens edges among its OWN words; the target next word is never sent, so the
  prediction itself stays honest.*
- **Acceptance**: unit tests for emission + probe payload ✓ (31/31, incl. 3 new);
  `tick()` and controller outputs untouched (no tick()/controller code changed — measurement
  paths only); diag fields non-zero in a live run → pending the T1.5 baseline run.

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
- **As-built record (2027-01-01)**: `run_live/probe_nextword.py` + `t15_baseline_driver.py`.
  Holdout policy: T1.3 and T1.4 feeds (feed_log.txt / feed_log_t13.txt) both covered books
  1–8 alphabetically and stopped at exactly 50,000 sentences mid-GreatExpectations (+3,255),
  so holdout = GreatExpectations tail + books 9–377. CAVEAT recorded in the harness: coverage
  of pre-December (April-era) feeds is not verifiable from logs at hand — holdout status is
  relative to the recorded T1.3/T1.4 feeds only. Protocol: 75 sentences × 2 passes, seed
  20270101, prefix = all words but last, target never sent; POST /api/probe → poll
  /api/context 6s @ 0.7s → last snapshot scored (hard exact + soft alnum-normalized rank,
  hit@1/5/10, MRR); stability = top-5 Jaccard between passes. Residual-activity contamination
  across probes (3s gap) is a known caveat — first baseline, not a clean-room measurement.
  **Scope decision**: recall-recovery probe (pre/post sleep) deferred to a dedicated run —
  sleep needs ~25k LTP events (pressure ≥ 50.0 at 0.002/LTP), which a probe-only run won't
  accumulate; forcing it would mean a full feed (~85 min) and would contaminate the holdout.
  Baseline run: first numbers from the post-T1.4 network, plus Part A acceptance (σ fields
  non-zero in the diag JSONL).

### C. Hover mechanism (CONDITIONAL — gated on A+B data, never built speculatively)

- **Decision gate**: after a baseline run with A+B, if σ or mean_ec drifts outside a
  data-derived window, add the minimal hover loop. If the baseline already hovers, C stays
  unbuilt and T1.5 closes as a measurement milestone.
- **Gate verdict (2027-01-01 baseline, run_live/T1_5_BASELINE.md): TRIGGERED — build C.**
  Data: idle σ ~0.56–0.72 (subcritical vs 1.0), idle firing ~0% under isolated input vs 8.9%
  under continuous feed (T1.4); held-out next-word probes scored 0.0 across hit@1/5/10, MRR
  and stability (75×2, seed 20270101) — isolated input produces either no observable response
  (single send, 30s) or prefix self-activation only (repeated sends, decay <10s), never the
  target word. The network does not maintain activation from isolated input; that is the
  quiescence gap C exists to address. Part A acceptance (σ fields live in JSONL) PASSED in
  the same run.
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
- Open questions to settle during A: (a) what exactly `recent_window` counts and its length —
  *settled: `WindowStats.fired`/`.wakeups` accumulate between consecutive diag samples
  (sample-interval window), σ_raw = wakeups/fired over that window*; (b) whether /api/probe
  ranks by activation margin or edge weight — *settled: context ranks by soma (activation),
  margin now emitted per entry; edge-weight ranking deferred to Part B if needed*;
  (c) held-out split policy (random vs last-N) — still open, recorded in the run manifest
  either way.

## 8. Part A implementation record (2027-01-01)

**Code changes** (all additive, measurement paths only — no tick()/controller/physics logic
touched):

| file | change |
|---|---|
| src/logging.rs | DiagSnapshot + LogEntry gain `smoothed_branching_ratio`, `smoothed_edge_growth`, `window_fired`; `entry_from_diag` maps them; 2 new tests |
| src/diagnostics.rs | `build_diag` initializes the two smoothed fields to 0.0 (caller fills); `build_context` now emits per-entry `soma` |
| src/types.rs | `ContextEntry` gains `soma: f32`; 1 new test (InputPayload `{"text":…}` alias the probe harness sends) |
| src/main.rs | `apply_sample_telemetry` takes `&EquilibriumState` and copies the two smoothed observables read-only; 4 call sites updated |
| src/routes.rs | `POST /api/probe` — enqueues prefix via the input path, returns ack + poll hint |

**Evidence:**
- `cargo test --bin caden`: **31 passed, 0 failed** (28 pre-existing + 3 new), including
  `controller_does_not_schedule_on_branching_or_growth` (proves σ is not actuated).
- Release build clean (49.8 s, stable-x86_64-pc-windows-gnu per BUILD_ENV.md); binary deployed
  as `run_live/caden_t15.exe`.
- Two design-doc claims corrected in this same commit (§2 item 4 retraction; mean_ec already
  emitted) — dated, per the thread-doc protocol.

**Remaining for Part A acceptance:** diag fields non-zero in a live run → comes with the
T1.5 baseline run (Part B harness first, then the gated live run).
## 9. Addendum (2027-01-01 evening): V2 ruler, edge readout, and what the data says about C

Post-baseline same-day work (full record: run_live/T1_5_BASELINE.md "Follow-ups"
section + PROJECT_THREAD.md entries):

- **F1 — V2 disambiguation (fixed ruler)**: probe_v2.py (fixed 6.0 s window,
  0.25 s polling, peak scoring, ever_seen tracking) re-ran the same 75 held-out
  sentences under two stimulation arms (repeats=1, repeats=3). Result: still
  zero — 1/75 noise-level soft sighting in the repeats=1 arm, 0/75 in the driven
  arm. The zero signal is robust to ruler changes and stimulation intensity.
- **F2 — Edge readout ruler**: /api/edges (e811d1a, read-only, physics-thread
  serviced) answers "is the true successor among this word's outgoing edges, and
  at what rank?" Live smoke: fed word "truth" has 1,043 outgoing edges and its
  true successor "universally" is NOT among them; top edges are duplicate
  initial-weight (0.1194) fan-out to garbage tokens (cleaner left punctuation
  glued to words). The arena also mixes "w:" word nodes with bare-text legacy
  nodes.
- **F3 — Implication for §C**: two distinct problems — (a) idle quiescence,
  (b) edge-structure junk. The pre-registered hover loop addresses (a) only.
  Before building C: a successor-rank survey via /api/edges over the 75-probe
  set + a fed-text control set, to establish whether (b) is universal or
  split-specific. Measurement-first, per §3's ordering principle.
