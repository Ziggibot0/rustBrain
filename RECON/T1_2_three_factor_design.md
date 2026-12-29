# T1.2 — Three-Factor Plasticity: Design

> Status: DESIGN (pre-implementation). Author: Juniper. 2026-12-18.
> Trajectory: T1 patch #2 (TRAJECTORIES.md). Predecessor: T1.1 drive cap (committed 1daf841, live-validated).
> Rule this implements: Δw = M(t) · e(t) — bounded eligibility trace × neuromodulator.

## 1. What exists today (the two-and-a-half-factor rule)

physics.rs Phase 3 (LTP, ~line 1363):
```
dw = ltp_rate * temporal_decay * sim * (1.0 + NE)
```
applied *instantly* on co-firing via `add_edge(..., accumulate=true)` → `e.weight += dw`.

physics.rs Phase 2 (LTD, ~line 1212):
```
dw = -ltd_rate * temporal_decay * (1.0 + NE*0.3)
```
applied instantly on anti-causal timing.

The code comment calls this "three-factor STDP" but it is really **two factors**:
an instantaneous pre-post correlation term × a neuromodulatory gain (NE). The
correlation term is computed from *current* spike timing only. There is no
persistent memory of "this synapse was recently eligible."

**Consequence (observed in the live run):** with no reward signal gating
plasticity, uncorrelated synapses drift — the April brain slid inhibitory
overnight (mean_weight -0.003 → -0.026, negative edges 791K → 1.5M) with
nothing to say "this learning mattered." Two-factor Hebbian STDP strengthens
whatever co-fires; it has no notion of *value*.

## 2. The three-factor rule (what we're building)

Three factors, per Frémaux & Gerstner 2016 (doi:10.3389/fncir.2015.00085) and
e-prop (NatComm 2020, doi:10.1038/s41467-020-17236-y):

1. **Eligibility trace `e`** — a per-synapse, transient, decaying tag.
   Set by *causal* pre→post pairing (pre fires, then post fires within the
   STDP window — the synapse demonstrably helped cause the post's spike).
   Decays exponentially each tick: `e ← e · decay`.
2. **Neuromodulator `M(t)`** — a global (population-level) signal.
   - **DA** = reward prediction error (already computed, Phase 2b: RPE →
     sigmoid → DA). The *reinforcement* factor.
   - **NE** = novelty/salience (already computed). The *attention* factor.
3. **Weight update** — `Δw = M(t) · e(t)`.
   Learning happens when a modulator is present AND synapses are eligible.
   Coincidence alone tags; the modulator decides whether the tag becomes
   permanent change.

**The key behavioral change:** the modulator no longer has to coincide with
the synapse's activity. Co-firing at tick t sets eligibility; a reward (DA
burst) at tick t+50 still strengthens those traced synapses (until the trace
decays). This is the thing two-factor STDP cannot do — and it's exactly what
the observed inhibitory drift needs: a *value* signal that gates plasticity
instead of blind timing.

## 3. Design decisions

### 3.1 Trace storage: inside the Edge struct

`Edge { target: u32, weight: f32 }` (8B) → `Edge { target: u32, weight: f32,
eligibility: f32 }` (12B).

Why inside the struct, not a parallel array:
- The trace **moves with the edge** when a node's block grows/reallocs
  (add_edge copies blocks to new arena offsets) — a slot-indexed parallel
  array would have to be remapped on every growth. Inside the struct, it's
  free.
- It **persists** across restarts (a mid-eligibility state can resume). The
  trace decays fast anyway, so this is mostly harmless.
- Biologically coherent: the eligibility trace is a per-synapse molecular
  state (Ca²⁺/calmodulin), not a separate object.

Cost: edges.bin on-disk format changes (8→12B/edge). The April edges.bin
becomes a historical artifact — **accepted per TRAJECTORIES.md T1** ("rule
changes likely invalidate old brain weights → the running April brain becomes
the 'under the old rule' baseline"). brain.bin (Node struct) is untouched.

### 3.2 Trace dynamics

- **Set (causal pairing):** when pre i fires and post j fires within the STDP
  window *because of* i's drive, bump the trace on edge i→j:
  `e_ij = min(e_ij + ltp_rate * temporal_decay * sim, trace_cap)`.
  (This replaces the instant `weight += dw` — the weight is NOT touched here.)
- **Decay:** every tick, `e_ij *= trace_decay` (trace_decay ~0.97 ⇒ ~30-tick
  half-life; tunable knob). Decay runs over used edge slots.
- **Reinforce (modulator acts):** when M(t) is present, for each eligible
  edge: `Δw = M(t) * e_ij`. DA (reward) and/or NE (salience) — see 3.3.
- **Anti-causal (LTD):** unchanged in shape, but also gated through the trace
  so pruning is likewise value-modulated (or kept instant — decide in impl).

### 3.3 Modulator mapping (the multi-modulator M — our differentiator)

RECON/novelty_check.md item 4: "DA+NE+ACh jointly as M with each modulator's
brain role mapped to its plasticity effect" is unclaimed. Map:
- **DA (RPE) → reinforcement:** positive RPE (better than expected) gates LTP
  of eligible synapses. This is reward-modulated Hebbian learning.
- **NE (novelty/salience) → attention:** high NE raises the learning rate on
  eligible synapses during surprise (encoding new causal patterns).
- **ACh → sleep/replay gating:** ACh is low in NREM; it gates whether replay
  consolidation writes (already partly modeled via is_sleeping).
First increment: **DA + NE jointly as M** (M = w_da·DA + w_ne·NE, or
max). ACh gating deferred to the sleep-phase work.

### 3.4 The cap interaction (T1.1 stays)

The drive cap (capped_recurrent_drive) bounds *propagation* gain. The
three-factor rule bounds *plasticity* (weight change) — it requires a modulator
+ eligibility, so no blind runaway LTP. They compose: cap bounds the dynamics,
three-factor bounds the learning. Both are "stability by construction."

## 4. Tests to write (TDD — tests land with the change)

1. `eligibility_trace_set_by_causal_pairing` — pre→post within window bumps
   e_ij; e_ij stays 0 for anti-causal / out-of-window.
2. `eligibility_trace_decays` — e_ij → 0 over ticks with no pairing.
3. `delayed_reward_strengths_eligible_synapse` — co-fire at t, DA burst at
   t+20 → weight increased (the three-factor payoff two-factor can't do).
4. `no_modulator_no_learning` — coincidence with M≈0 tags but does NOT change
   weight (the defining three-factor property).
5. `modulator_gates_learning_rate` — higher M ⇒ larger Δw for same trace.
6. Regression: existing 19 tests still pass (cap, controllers, etc.).

## 5. Migration / risk

- edges.bin format change → old edges.bin unreadable as 12B. The running April
  brain (run_live/) keeps its 8B file; it is the **baseline**, not migrated.
- New runs start from a fresh brain (or a converted snapshot). 3k-sentence
  training is small anyway (TRAJECTORIES.md T1 deps).
- Rule change may shift firing statistics → re-check the emergence targets
  (PROJECT_THREAD next actions) after the rule is in.

## 6. First public artifact

Commit + push (dated priority stamp) the moment the rule + tests are green.
Then: technical report section "value-gated plasticity in a persistent SNN."