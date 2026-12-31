# T1.3 — k-WTA activity floor + input-current normalization + multiplicative STDP

DESIGN by Juniper (builder delegate), 2026-12-31. Predecessor: T1.1 drive-cap
(`1daf841`, live-validated) and T1.2 three-factor plasticity (`d1ddf6a`, 24/24
green). Same design-doc convention as `RECON/T1_2_three_factor_design.md`.

## 0. Failure classes targeted (structurally unreachable, not penalized)

The April 2026 death diagnosis (PROJECT_THREAD.md decision log) names three
runaway classes. T1.1 already closed the single-tick *drive* runaway. T1.3
closes the remaining three, per the codebase principle (see T1.1 decision-log
entry): make the failure class **structurally unreachable**, not merely damped.

| class | mechanism that makes it unreachable |
|---|---|
| total silence (WTA suppresses every active node) | k-WTA activity floor (§1) |
| unbounded avalanche (fan-in drive runs away) | input-current normalization (§2), composing with the T1.1 hard budget |
| negative-mean-weight collapse (additive LTD drives every weight negative) | multiplicative weight-dependent LTD (§3) |

Sean's framing (decision log 12-28) is respected: the floor/ceiling are
**structural bounds**, i.e. windows the dynamics hover inside — *not* setpoints.
No controller-style "seek operating point" logic is added anywhere.

## 1. k-WTA activity floor (per column)

### What exists today
`tick()` Phase 2 WTA block (physics.rs ~1653): every fired excitatory neuron
suppresses up to `local_cap = ceil(column.len × inhibitory_ratio)` same-column
excitatory competitors with `soma > 0`, by `local_wta = wta_inhibition ×
wta_drive_ratio(spike_soma, threshold_floor)`, floored at `E_K`. Suppression is
unbounded below: a hot column can be driven to *zero* active members in one
tick — the silence class.

### The rule
Lateral inhibition carries a **per-column suppression budget**. A column may
have at most `viable − k` of its eviction-viable members (soma ≥
`active_epsilon`) knocked out of the viable population by WTA in a single tick,
where `k = wta_floor_k`. At least `k` viable members per column therefore always
survive WTA → total silence is unreachable.

### Math
Per tick, lazily on first touch of column `c`:

```
budget[c] = max(0, viable(c) − k)        viable(c) = |{ i ∈ c : soma_i ≥ ε }|
```

Each suppression that moves a member from viable to non-viable
(`pre ≥ ε ∧ post < ε`) decrements `budget[c]`. Suppression is skipped for a
column while `budget[c] ≤ 0`. The budget is **shared across all firing neurons
of that column within the tick** (a column-level floor, not per-firing-neuron).
`k = 0` reproduces legacy unbounded suppression exactly (budget = viable).

This is a bound on the *operator*, evaluated once per touched column per tick:
one column scan on first touch (mean column ≈ 3.7 live members in the April
state) + O(1) budget lookup/decrement per suppression. Hot loop stays O(1)
amortized per node; no arena sweep.

### Knobs
| knob | type | default | range | meaning |
|---|---|---|---|---|
| `wta_floor_k` | usize | 2 | 0..=32 | minimum viable members per column that WTA cannot suppress below in one tick; 0 = floor off |

### Properties
- **active_count ∈ [k, N]:** after WTA, every non-empty column retains between
  `k` and `|column|` viable members (floor gives the lower bound; the budget can
  never *create* activity, only refuse to remove it).
- **silence unreachable:** for `k ≥ 1`, no sequence of WTA suppressions can
  empty a column of viable members in a tick.
- Windows, not targets: the floor never *drives* activity toward `k`; it only
  refuses removal below `k`. Columns naturally hover above it.

## 2. Input-current normalization

### What exists today
Propagation second-pass (physics.rs ~1574): each positive marginal is clamped by
`capped_recurrent_drive(w, received, t_adapted, cap_frac)` — all sources
converging on a target share one per-tick budget `cap_frac × t_adapted` (T1.1).
This is a *hard* ceiling: it makes single-tick threshold crossing unreachable,
but convergent drive still accumulates linearly up to the budget, and the
budget itself scales with the target's adaptive threshold.

### The rule
Divisive (normalizing) saturation applied **after** the T1.1 clamp to each
positive marginal: the target's accumulated input acts as the normalizer, so
fan-in grows **sublinearly** (~√) in the number of converging sources instead of
linearly. Combined with the T1.1 hard budget, unbounded avalanche is
unreachable: per-tick drive is bounded *and* its growth in fan-in is compressed.

### Math
With `N = input_norm_frac × t_adapted` and `received` the target's running
normalized drive this tick (before this edge):

```
normalized = applied × N / (N + received)          (applied = T1.1-capped marginal)
received  ← received + normalized
```

- First source (`received = 0`): factor `N/N = 1` → passes at full capped drive
  (normalization never attenuates a lone input).
- k unit sources with `N = 1`: totals `1, 1.5, 1.9, …` → recurrence
  `received_{i+1} = received_i + m·N/(N + received_i)` grows as `√(2·m·N·k)`,
  i.e. sublinear. Effective per-tick drive `≤ min(cap_frac·t_adapted, √-growth)`.
- Inhibitory (`w ≤ 0`) and the `w ≤ 0` early-out bypass normalization unchanged
  (Dale's law: inhibition is the scaffold, not normalized away).

O(1) per edge: one extra multiply + divide on the already-computed marginal,
reusing the `tick_drive` HashMap. No new per-tick allocation.

### Knobs
| knob | type | default | range | meaning |
|---|---|---|---|---|
| `input_norm_frac` | f32 | 0.5 | 0.05..=5.0 | divisive gain N as a fraction of the target's adaptive threshold; smaller = harder saturation |

Default 0.5 keeps the first-source passthrough exact and only compresses the
multi-source tail, so the existing 24-test suite (notably the T1.1 burst test,
whose bounds are all *upper* bounds and whose `drive_capped_events` counter is
computed pre-normalization) stays green by construction.

## 3. Multiplicative (weight-dependent) STDP — LTD path

### What exists today
T1.2 made reinforcement three-factor (`Δw = M(t)·e(t)`, bounded by
`saturate_weight`). The *anti-causal* LTD path is still pairwise additive
(physics.rs ~1626): `w ← saturate_weight(w − ltd_rate·decay·(1+0.3·NE), cap)`.
Additive depression subtracts the same absolute amount from every edge, so
weights are pushed algebraically negative without bound — the April collapse
(mean weight −0.003 → −0.026, negative edges 791 K → 1.5 M; Kempter/Gerstner/van
Hemmen 1999–2001: pairwise additive STDP diverges/collapses without
weight-dependent terms).

### The rule
Depression becomes **multiplicative in the current weight**:

```
D  = ltd_rate · temporal_decay · (1 + 0.3·NE)        (existing depression magnitude)
c  = clamp(D / weight_cap, 0, 1)                      (fractional depression)
w ← saturate_weight( w · (1 − c), weight_cap )        (Δw = −c·w)
```

### Properties
- `|Δw| = c·|w| ≤ |w|` — synaptic change is bounded by the current weight.
- Sign-preserving: `w > 0` decays toward 0⁺, `w < 0` toward 0⁻; **no edge can
  be driven across zero**, so the negative-mean-weight collapse class is
  unreachable for non-negative initial weights (all new edges: `INITIAL_WEIGHT
  = 0.12 > 0`). Existing negative edges heal toward 0 instead of diverging.
- At `|w| = weight_cap` the depression equals the old additive rate (D); below
  it the depression is proportionally gentler — weak edges are already weak.
- The `+∞` direction was already bounded (T1.2 reinforcement only adds
  `M·e ≥ 0` inside `saturate_weight`; traces are `trace_cap`-bounded), so no
  change is needed on the LTP/reinforcement side.
- No new knob: reuses `ltd_rate` (derived: `ltp_rate / ltp_ltd_ratio`) and
  `weight_cap`. The clamp `c ≤ 1` guarantees no overshoot/sign-flip even if
  `ltd_rate` is pushed far above its calibrated range.

## 4. Stats

New per-tick counter `TickStats.input_norm_events` (usize) — edges where
normalization actually attenuated the marginal (`normalized < applied`).
Precedent: T1.1's `drive_capped_events` lives in `TickStats` only (not
`WindowStats`); this counter follows the same pattern.

## 5. Tests (all new; baseline 24/24 must stay green)

1. `wta_floor_caps_column_suppression_at_k` — **active_count ∈ [k, N]**.
   12 nodes, one column, 4 fired + 8 viable, `k = 2`, strong WTA: exactly
   `k = 2` viable survivors and exactly `viable − k = 6` suppressions.
2. `wta_floor_makes_silence_unreachable` — **silence class unreachable**.
   Same setup, `k = 0` → 0 survivors (silence reachable without the floor,
   legacy behavior preserved); `k = 2` → 2 survivors (unreachable with it).
3. `input_norm_saturates_convergent_drive` — **avalanche class unreachable**.
   Pure-function tests of `normalized_input_drive`: first-source passthrough,
   saturation under large `received`, 3-source sublinear sum (< linear sum),
   inhibitory / zero-gain passthrough. Run-level boundedness is carried by the
   existing T1.1 burst test (upper bounds, unaffected).
4. `multiplicative_ltd_cannot_drive_weight_negative` — **negative-mean-weight
   collapse unreachable**. Two nodes, one positive edge, anti-causal spike pair
   through `tick()` with an elevated `ltd_rate` (single-event visibility; the
   rate is set on the atomic directly, as the burst test does — `equilibrium_
   update`, the only recomputation path, is not called): weight stays `> 0` and
   decreases. Under the old additive formula the same event yields a negative
   weight, so the test discriminates the two rules.

Determinism: WTA/LTD tests run with `noise_amp = 0`, `spontaneous_rate = 0`,
WTA enabled/disabled explicitly per case; counts are order-independent (the
WTA random-start affects *which* members survive, never *how many* when the
budget binds).

## 6. Acceptance criteria

- Full suite green: 24 baseline + 4 new = **28/28**, zero regressions.
- Defaults (`wta_floor_k = 2`, `input_norm_frac = 0.5`) keep the baseline green
  — regression is the bar.
- Knobs registered the T1.1 way: `constants.rs` + `config.rs` atomic field +
  `new()` + `atom_f32`/`atom_usize` match + `ParamMeta` in `all_params()`
  (`reset_all` picks them up automatically). Following T1.1 precedent, they are
  **not** written into `config.json` (that file is live runtime state and
  `recurrence_drive_cap_frac` likewise lives only in ParamMeta); they remain
  settable via the config map / dashboard through `set_by_name`.
- Hot loop: O(1) per edge/node added (one HashMap budget per touched column,
  one mul+div per capped marginal, one clamp per LTD event). No new allocations
  per tick beyond the two small per-tick HashMaps already in the tick's idiom.
- No controller-style logic; bounds only. Nothing committed/pushed; working
  tree left dirty for parent verification.

## 7. Risk / rollback

- `wta_floor_k = 0` and `input_norm_frac` at the top of its range disable the
  new mechanisms' *effect* without touching code paths (floor budget = viable;
  normalization factor → 1 as N grows). Rollback = set the knobs, or revert the
  four physics.rs hunks.
- The multiplicative LTD is gentler than additive for weak weights; if future
  runs show pruning too slow, raise `ltp_ltd_ratio`'s reciprocal effect via
  `ltp_rate` calibration rather than reverting the sign-preservation property.
- `edges.bin`/`brain.bin` untouched; no format changes; `Edge` stays 12 B.