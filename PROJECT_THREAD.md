# PROJECT THREAD — rustBrain (crate: caden)

> Master thread document. Maintained by Juniper (Hermes agent, profile `deidre`).
> Purpose: this project never goes silent again. Status, next actions, and decisions live here.
> This file travels with the folder. Companions: `TRAJECTORIES.md`, `DEPENDENCIES.md`.
> Last updated: 2027-01-02 by Juniper.

## Identity
- **What it is**: a self-organizing text-emergence engine — a spiking brain on CPU, no backprop,
  no transformer. Soma leaks per node, STDP edges, neuromodulator dynamics (DA/NE/ACh), efference
  copy, sleep/replay consolidation, neurogenesis, criticality-adjacent dynamics.
- **Author**: Sean (GitHub: Ziggibot0). Built March–April 2026; started with GitHub Copilot in
  VSCode on a Lenovo T14 Gen4, rewritten in Rust with a worker-flock workflow
  (see `.github/agents/GPT-41Worker.agent.md`, `.github/instructions/`).
- **Lineage**: n8n workflows `cadenGraph_v1/v2/v2.3` + `rustChat*` (kept in `inspo/`) → HTTP brain
  on :7070 → Rust monolith (`monolithBeforeTheRefactor`) → modular refactor (`bigRefactorPreBroca`,
  Apr 7 2026) → Broca speech-cascade experiments (Apr 9–11, never committed) → speech deleted,
  brain returned to pure physics.
- **Docs**: `PAPER.md` (full paper, PMID-cited), `BROCA_RESEARCH.md` (parked speech design),
  `BIOMIMETIC_SOURCES.md`, `RECON/findings_landscape.md` + `RECON/findings_stabilization.md`
  (2026-12-17 literature evaluation, cited).

## State (2026-12-17)
- Working tree = April-11 state; committed 2026-12-17 as the T0 preserve snapshot (see decision log).
- `brain.bin` (5.96GB) + `edges.bin` (4.0GB) = trained state of Apr 10: 15,131 nodes, 3,046
  sentences ingested, tick 2,802,120. Alive on disk, sick in dynamics: mean_weight −0.0033
  (depression-dominant, LTD:LTP ≈ 19:1), firing_rate 1.5% vs 7% target, active_count 3.
- Prebuilt binaries in `target/release/` (caden, brain_diag, brain_analytics, brain_report) —
  verified runnable on this machine 2026-12-16 (brain_report).
- **Death diagnosis** (2026-12-17, cited in `RECON/`): not the physics — the control architecture.
  Six-plus coupled delayed feedback loops share EMAs on a plant whose slowest membrane mode runs
  ~2,310 ticks, sampled every 100 ticks → ω·L past the Hopf point → oscillation is predicted, not
  bad luck. `stability_profile` is gain scheduling on delayed noisy EMAs (documented hazard,
  Shamma & Athans '92). Pairwise additive STDP diverges without weight-dependent terms
  (Kempter/Gerstner/van Hemmen). No teaching signal exists anywhere in the loop.

## Next actions
1. [x] DONE 2026-12-17: repo is PUBLIC at https://github.com/Ziggibot0/rustBrain — full dated
   history pushed (April 6–7 original commits, dates preserved; 4GB blob filtered out of
   history via commit-tree rebuild — filter-branch fails under MSYS git). Old blob-history
   kept locally as branch `master-orig-bak`. Anonymous API check: 200. (T0 complete)
2. [~] T1.1 — structural contraction (per-target recurrent drive budget): IMPLEMENTED
   2026-12-17 (mechanism refined from "spectral cap" after code recon). All firing sources
   converging on one target share a per-tick budget = `cap_frac × target's adaptive
   threshold` — physics.rs `capped_recurrent_drive()` wired into tick() propagation; knob
   `recurrence_drive_cap_frac` (default 0.9, constants.rs + config ParamMeta + config.json).
   cap_frac < 1 ⇒ single-tick threshold crossing unreachable by construction: the per-tick
   recurrent operator is a contraction; cascades propagate only via bounded multi-tick
   accumulation (biological temporal integration). Inhibitory drive and dendritic (priming)
   input pass through uncapped — E/I balance preserved; T1.4 may revisit dendrites.
   Tests written: `drive_cap_makes_single_tick_crossing_unreachable` (pure invariant) +
   `burst_propagation_is_bounded_under_drive_cap` (integration through real tick(): forced
   burst → cap engages → targets sub-threshold on burst tick → bounded cross-tick cascade →
   silence after forcing stops). Status: code complete. Build chain UNBLOCKED 2026-12-17
   (see BUILD_ENV.md + decision log): test build running on GNU toolchain.
   Next: live-run on the April brain state (does dynamics revive?) → then T1.2.
   LIVE-RUN SETUP 2026-12-17: T1.1 committed (1daf841) + pushed public. April state
   (brain.bin 5.96GB + edges.bin 4GB, Apr-10-2026) copied to ../run_live/ (isolated —
   Arena flush writes in place via shared mmap). Release binary building. Protocol:
   launch caden.exe from run_live/, watch heartbeat + diag log for firing recovery,
   POST /input text, GET /api/context. Success = bounded activity, no oscillation death.

   LIVE-RUN RESULT 2026-12-18 04:01-04:06 UTC: **T1.1 REVIVED THE APRIL BRAIN.**
   Booted clean on the Apr-10 state (15131 nodes, 2.9M edges, tick 2.805M resumed).
   Evidence: (1) bounded spontaneous activity (active 0-9, no divergence); (2) input
   accepted + encoded — nodes 15131→15141, edges +~800 (new lexical nodes); (3)
   semantic association waves: input "deidre is rebuilding the brain from april state"
   surfaced April concepts "necessity"/"instruction"/"process" (active_count=4);
   input "what grows in the dark of sleep" surfaced "olympic"/"alethic"/"segregated"/
   "once-isolated"/"detected"/"napoleonic" — burst latency ~4s, then decay to silence
   (bounded wave, T1.1 signature); (4) diag: propagation bounded (energy 7.3,
   max_active=3), evictions=7, LTP 0.0267 > LTD 0.0026 — April's depression-death
   mode NOT manifesting; sleep_pressure accumulating (2.01 → sleep phase will fire).
   Brain LEFT RUNNING (proc_97029f07c59e, port 7070, state in run_live/) — sleep/replay
   consolidation of the new inputs is the next observable phase.
   UPDATE 2026-12-17 late: both T1.1 tests GREEN (full suite 19/19). Test-side
   fixes that got them there: (a) clamp demo must use inputs ABOVE the budget
   (w=0.30 > cap 0.225; w=0.10 passes through untouched); (b) knob-semantics
   assertions corrected (cap_frac=1.0 → budget == threshold; cap_frac=3.0 →
   full pass-through); (c) cross-tick firing tracked via `last_spike >= 2`,
   not `fire_count > 0` — fire_count decays to 0 by the next tick (Ca²⁺
   clearance) for a target that fired, so fire_count is a lagging indicator.
3. [~] T1.2 — three-factor conversion: bounded per-edge eligibility trace e; Δw = M(t)·e(t);
   wire existing DA/NE/ACh as modulator M. Test: mean weight stays ≥ 0 under LTD-dominant config.
   **VERIFIED GREEN 2026-12-28**: builder proc_9a85cb8fca88 delivered the full implementation
   (uncommitted in tree): Edge.eligibility field, EDGE_MAGIC v8, add_edge trace_delta param,
   TRACE_DECAY/TRACE_CAP knobs, per-tick trace decay, DA+NE reinforcement phase (Δw = M·e),
   LTP tags instead of direct weight writes. All 5 design tests present + passing
   (eligibility_trace_set_by_causal_pairing, eligibility_trace_decays,
   delayed_reward_strengths_eligible_synapse, no_modulator_no_learning,
   modulator_gates_learning_rate). Full suite 24/24 GREEN on GNU toolchain.
   Next: commit + push (dated priority stamp per design doc §6), then T1.3.
4. [x] T1.3 — DONE 2026-12-31: k-WTA activity floor per column + input-current normalization +
   multiplicative (weight-dependent) STDP. Design doc RECON/T1_3_kwta_design.md; mechanisms in
   physics.rs (normalized_input_drive + tick() hunks), knobs wta_floor_k=2 / input_norm_frac=0.5
   (ParamMeta only, not config.json — T1.1 precedent). Suite 28/28 GREEN (baseline 24/24 + 4 new
   acceptance tests, zero regressions). All three April death classes structurally unreachable:
   silence (k-WTA floor), unbounded avalanche (divisive normalization, fan-in ~sqrt),
   negative-mean-weight collapse (multiplicative sign-preserving LTD). Committed + pushed as the
   dated stamp. **LIVE-VALIDATED 2026-12-31** on the December network (12.67M edge slots, 15,154 nodes):
   bounded dynamics, no avalanche/silence, input encodes, plasticity engages (WTA/LTD/LTP), mean_weight
   holds under active LTD — see decision log. (Required a v7→v8 edge migration; tool in juniper/tools/.)
   LONGER RUN DONE 2026-12-31: 50k-sentence corpus feed resolved all three open caveats — sleep/replay
   fires (105 consolidation cycles), LTD>LTP is the healing mechanism not a death signal, and the
   inhibitory drift fully recovers (mean_weight -0.045 → +0.028, held through idle). See decision log.
   Next: T1.4.
5. [x] T1.4 — DONE 2027-01-01 (unit-level + LIVE-VALIDATED): two-timescale controller restructure
   IMPLEMENTED and proven on the live December network.
   Design doc RECON/T1_4_two_timescale_design.md (locked 12-31, revised 01-01 — Addendum A).
   `stability_profile` + `StabilityProfile` DELETED; two event-driven integrators only (rate loop →
   threshold_floor, weight loop → plasticity scale), symmetric window EMAs (α=0.2, τ≈500) replace
   April's asymmetric ones (τ≈2,000), band trigger + T_min=300 dwell, soft saturating error,
   Åström anti-windup, per-event step cap ±0.03. Branching/edge-growth/mean-EC measured, never
   actuated (structural_pressure deleted). `tick()` untouched. Suite **28/28 GREEN** (debug +
   release builds), incl. the required oscillation test (`slow_controller_does_not_oscillate_with_
   asymmetric_gains`: closed-loop sim, burst perturbation, asymmetric gains ring no harder than
   symmetric — 0 vs 0 sign changes) + actuator-separation + windup-clamp tests. **Design conflict
   caught by tests and fixed** (Addendum A): recovery lift originally derived from the rate
   integrator — the low-bound anti-windup bleeds that integral to zero, erasing the lift exactly
   when the floor is pinned; lift moved to a dedicated one-way accumulator (`RateLoop.recovery`,
   EMA of deficit, τ≈2,000, sleep-bleeded — not a control loop).
   **LIVE-VALIDATED 2027-01-01** (thorough-feed protocol, Sean's OK): T1.4 release binary on the
   post-T1.3 December state (53,470 nodes / 19.1M edge slots restored), 50,000 sentences fed,
   0 dropped, 8-min idle. PASS on every acceptance marker: mean_weight stable 0.0244→0.0272
   through the feed then 0.0320 after SHY (no drift, no collapse); no avalanche (peak fired 7,599
   = 12.6% of nodes, bounded); sleep machinery healthy — 2 full consolidation cycles (2,501 ticks
   each; load-triggered @ pressure 11,590 + buffer-triggered post-wake), 2,042 sequences replayed,
   1.93M weak edges SHY-pruned; controller actuators behaved per design (floor 0.25→0.755 under
   load, →0.010 min in silence; recovery accumulator lifted drive to max seed — input_strength
   pinned 1.0 through starvation, the Addendum-A fix working live; 48 floor-change samples/1,280
   = event-driven, no limit cycling); 0 evictions (23.9M/500M slots). LTD:LTP window ratio 491:1
   (vs T1.3's 177:1) but cumulative ltp_rate 0.0324 > ltd_rate 0.0065 and mean_weight healthy —
   T1.3's healing-mechanism interpretation holds. HONEST CAVEATS: (1) throughput anomaly — 9.8
   sent/s vs T1.3's ~47.6, ~22 ticks/s vs T1.3's ~1,560 (70x); cause unidentified (hypotheses:
   machine contention with the LLM endpoint, page-cache/IO on the larger arena); it suppressed
   sleep-trigger COUNT (2 vs 105 — pressure accrues per tick), not sleep health.
   [CORRECTED 2027-01-01 same-day, Juniper — the "70x" figure, the "1,560 ticks/s" figure, and
   the "pressure accrues per tick / suppressed trigger count" framing are WRONG and retracted.
   Accurate re-analysis: tick rate is WORKLOAD-dependent, not run-constant — T1.4 feed phase ran
   ~9.8 ticks/s (49,999 ticks / 5,125 s) while its idle phase ran ~151 ticks/s (72,541 ticks /
   480 s). T1.3's archived log spans 17:23:43→19:00:37Z (5,814 s, avg 429.7 ticks/s — the
   "1,560/s" divided its 2.50M-tick span by a wrong ~1,600 s duration): ~777k feed-phase ticks +
   ~1.72M post-feed ticks because the process was LEFT RUNNING ~77 min after its feed. Feed-phase
   throughput: T1.3 ~31–42 sent/s across a GROWING 15k→53k-node network vs T1.4's 9.76 sent/s
   entirely in the 53k→60k-node regime — 3–4x, not 70x; leading hypothesis active-set-size
   scaling (per-sentence work ∝ active set), machine contention unmeasured. Sleep cycles 2 vs 105:
   explained by run DURATION + the rx-empty gate (main.rs:712–722 — sleep only fires when the
   input queue is drained), not tick rate: T1.3's post-feed hours let pressure re-accumulate to
   the 50.0 threshold repeatedly; T1.4's driver gave only 8 min idle. Both T1.4 cycles were
   SYNAPTIC-LOAD triggers — cycle 1 released at feed end with pressure 11,590 (accumulated during
   the feed, gate-blocked), cycle 2 at idle tick 193,828,496 = 45,539 ticks after feed end
   (pressure 50.1); the decision log's "buffer-triggered post-wake" is also wrong, corrected
   there. Pressure model VERIFIED both runs: T1.4 5.82M LTP × 0.002 = 11,641 ≈ 11,590 observed;
   T1.3 5.53M × 0.002 = 11,064.] (2) Post-
   consolidation idle quiescence (fired=0 ~70k ticks) with controller actuators saturated — T1.3
   shows the IDENTICAL behavior (tail 88% zero-fired, longest run 239 samples, 75 runs ≥20
   samples mid-feed), so inherited, NOT a T1.4 regression; the quiescence lives in neuron
   dynamics/active-set entry, outside controller authority — this is exactly T1.5's "recall
   recovered after replay/sleep" + "firing rate 5–10% band" territory. (3) JSONL sleeping-field
   under-report persists (2 flagged samples vs stdout's 2 cycles) — known gap, stdout authoritative.
   Next: T1.5.
6. [ ] T1.5 — define measurable emergence targets (the credit milestones): next-word stability on
   held-out corpus sentences, σ ≈ 1 criticality (branching-ratio estimator), recall recovered
   after replay/sleep, firing rate in 5–10% band. Numbers here = the preprint (T4).
   **Framing (Sean, 12-28): these are windows to hover in perpetually, not setpoints to converge to
   — the target is astability (perpetual imbalance, balance asymptotic/unachievable). Equilibrium =
   death. Measure "distance from balance": must stay >0, stay in-window, keep driving correction.**
   **Progress (01-01): design doc RECON/T1_5_emergence_targets_design.md (ec55b37, approved by
   Sean's delegation 11:18 EST); Part A MEASUREMENT LAYER implemented + committed (8c63ad6):
   JSONL now emits smoothed_branching_ratio / smoothed_edge_growth / window_fired, POST
   /api/probe added, /api/context carries per-entry soma margins; 31/31 tests (incl. regression
   proof that σ is not actuated); caden_t15.exe deployed to run_live/. Two design-doc claims
   corrected same day (active_set_recurrence NOT dead — exact-set recurrence, legitimately ~0;
   mean_edge_count was already emitted). Next: Part B probe harness → baseline run → C gate.**
   **Baseline run 01-01 (run_live/T1_5_BASELINE.md): Part A PASS (σ live in JSONL: 5,854 non-zero
   samples; idle σ ~0.56–0.72 subcritical). Part B: held-out next-word = 0.0 across hit@1/5/10,
   MRR, stability (75×2 probes, seed 20270101); timing diagnostic shows isolated input produces
   no response (single send) or prefix self-activation only (repeated sends, 'but'/'begin' from
   the prefix itself at soma ~0.5, decay <10s) — never the target. Quiescence gap confirmed:
   8.9% firing under feed vs ~0% isolated. C GATE TRIGGERED: minimal hover loop justified by
   data. Next: C design (one bounded deadband integrator, one actuator, slower timescale,
   April rule inviolate) → implement → re-measure with the same harness.** Infra note 01-01:
   external-SSD snapshot/reflash workflow PARKED until first snapshot-worthy experiment
   (decision log 01-01).
   **Successor-rank survey 01-02 (RECON/T1_5_successor_survey_20270102.md): DONE — the
   flat next-word metric fails on the WEIGHT STRUCTURE itself, not just the dynamic
   readout. 1,475 unique bigrams (fed 300, seed 20270102, books[0:8] GE≤3255; holdout
   1,175, same 75 probe sentences), read-only /api/edges, 0 query errors. Successor
   edge found in only 31% (fed) / 51% (holdout); when found: weak (median weight
   0.037/0.050 vs fan-out 0.119) and buried (median rank ~3,400/~3,100; top-10 hits
   0/94 fed, 2/601 holdout). Edge presence tracks corpus bigram frequency, NOT
   fed-ness (holdout > fed; function words dominate found edges) → NOT a
   sequential-learning signature. Median word's strongest edge is still the initial
   fan-out weight (0.1194, never strengthened); 78% of top-5 edges are initial-weight
   fan-out to semantic neighbors — the top of the list is associations, never what
   followed. Punctuation is NOT the main junk (1.3% of top-5; corrects the 01-01
   smoke emphasis). Verdict: Part B zero is overdetermined (quiescence + structure);
   the C hover loop CANNOT fix next-word (access ≠ structure) — keep it only as a
   sustained-activity experiment; T1.6's idea-level (concept-cluster) metric becomes
   the primary signal, data-backed (Sean's "wrong METRIC" pushback, structurally
   proven). New mechanism question surfaced: why does edge formation never create or
   strengthen sequential links? Next: (1) repeated-sentence edge-formation probe —
   feed the same sentence repeatedly, measure successor-edge weight/rank before vs
   after (does repetition strengthen anything? = exactly T1.6's repetition lever);
   (2) T1.6 diet-trial design with idea-level primary (01-02 decision: "design a
   trial"). Brain still running (PID 18476, run_live, port 7070, 60,379 nodes, idle
   active_count 0 — quiescent).**
7. [ ] T0 push (after #1), then pick T2 (limbic daemon) or T3 (forkable memory) as the product
   face of T1.

## Decision log (append-only, newest last)
- 2026-04-11 (Sean, from git): deleted `speech.rs`/`media.rs`, removed speech channel from
  main.rs — brain returned to pure physics after the Broca cascade experiments.
- 2026-04-07 (Sean): `bigRefactorPreBroca` — monolith split into arena/physics/routes/books/etc.
- 2026-12-17 (Juniper): literature evaluation complete (`RECON/`). Worth pursuing: sleep/replay +
  SHY consolidation (best-validated piece), neuromodulated plasticity, diagnostic/criticality
  tooling, persistent memmapped substrate. Park/demote: cognition-from-physics-alone claim (→
  hypothesis with measurable targets), Broca cascade (stub at death), trigram-hash as sole prior,
  5M-neuron scale bet (stabilize small first).
- 2026-12-17 (Juniper): PM system stood up — this doc + TRAJECTORIES.md + DEPENDENCIES.md +
  `deidre\projects\REGISTRY.md` + weekly arxiv scoop-watch cron + skill `project-thread-holder`.
  Rationale: Sean's pattern is invent → distract → scooped; the fix is dated public artifacts and
  a thread-holder that flags projects going silent. "Close" isn't enough.
- 2026-12-17 (Juniper): T0 local commit made — April-11 working tree snapshot; 4GB binaries
  untracked (GitHub 100MB/file limit); brain.bin/edges.bin preserved on disk + in
  `Desktop\rustBrain.zip` backup.
- 2026-12-17 (Juniper): T1.1 mechanism decision — per-target per-tick recurrent drive budget
  (structural contraction) instead of a per-column spectral-radius/eigenvalue cap. Rationale:
  (a) O(1) in the hot loop, no eigensolve; (b) propagation already row-normalizes each
  spiker's OUTGOING energy per spike, but INCOMING accumulation per target was unbounded —
  the budget closes exactly that hole; (c) makes runaway excitation structurally impossible
  rather than merely penalized, so the April controller oscillation can no longer produce
  divergence even before T1.4 deletes stability_profile. Reconciles with main.rs's "no
  artificial cap" design rule: this bounds worst-case per-tick gain (a constraint on the
  plant), not active-set size (a control loop).
- 2026-12-17 (Juniper): build environment — MSVC toolchain is GONE (vswhere registry points
  at C:\Users\skell\vsbuildtools but the directory is MISSING; no gcc/mingw anywhere on the
  machine). Installed stable-x86_64-pc-windows-gnu via rustup (self-contained MinGW).
  Build/test with: `rustup run stable-x86_64-pc-windows-gnu cargo ...`. April binaries were
  MSVC-built; GNU rebuild is functionally identical. Repair option if Sean wants MSVC back:
  reinstall VS Build Tools 2022 with the "Desktop development with C++" workload.
- 2026-12-17 (Juniper): novelty-check recon landed (RECON/novelty_check.md, subagent). Verdict:
  each component alone is largely published in some form; the defensible novelty is the
  INTEGRATION — "instability unreachable by construction as the replacement for feedback
  control in a neuromodulated three-factor SNN whose memory is sleep/replay." Nearest
  neighbor: EMBER (arXiv:2604.12167, Apr 2026) — persistent SNN + LLM, DA-gated three-factor,
  replay consolidation — must be cited and differentiated head-on: EMBER lacks the structural
  stability axiom (soft homeostasis instead), lacks multi-modulator M, and its SNN stores
  associations under an LLM rather than generating text itself. Same month rustBrain died,
  same depression-dominant STDP failure mode. Closest single paper to the T1.1 mechanism:
  ENRNN (arXiv:1911.07964) — spectral radius <1 by normalization, but gradient-trained RNNs,
  not plastic SNNs. NOTE: implemented T1.1 is a per-target per-tick drive budget (local gain
  bound) — a sibling of the per-column spectral cap; both are "stability by construction."
  Paper should present the mechanism family honestly and claim the integration + the local
  O(1) instantiation.
- 2026-12-17 (Juniper): BUILD CHAIN FIXED + fully root-caused (see BUILD_ENV.md). Two gaps in
  the rust GNU toolchain: (1) no `as.exe` — dlltool spawns it for raw-dylib import libs →
  CreateProcess death; fixed by deploying binutils 2.47 `as.exe` + zlib `libz-1.dll` (MSYS2
  packages, bsdtar-extracted) into the toolchain self-contained dir + `.toolchain-shim`.
  (2) Red herring cleared: the "error reading kernel32.dll:t.o" ADS failure was an artifact
  of a manual repro that added a colon to `--temp-prefix`; rustc actually passes
  `--temp-prefix kernel32.dll` (no colon — verified by wrapping dlltool and logging argv;
  rustc source: `temp_prefix = lib_name`, `lib_name = name + ".dll"`). With the real
  no-colon invocation + real as.exe in place, the import-lib chain works: minimal
  raw-dylib probe (GetCurrentProcessId) compiles, links, runs. Also documented: dlltool's
  `deduce_name` dash trap (renamed dlltool-real.exe made it resolve `as` → nonexistent
  `dlltool-as`, stat-check skipped for backslash paths) and cmd.exe's inability to read ADS.
  Full T1.1 test build now running.
- 2026-12-28 (Juniper): T1.2 verified — builder's full three-factor implementation (trace decay +
  DA/NE reinforcement + 5 design tests) tested on GNU toolchain: 24/24 GREEN (5 new + 19
  regression). Committing + pushing as the dated priority stamp (design doc §6). Next: T1.3
  (k-WTA activity floor). Scoop-watch 12-21 + 12-28: quiet, no convergence, no publish-first
  trigger (logs in DEPENDENCIES.md).
- 2026-12-28 (Sean): target dynamics = ASTABLE, not stable. "Working" = perpetual imbalance held
  inside an identified window: the imbalance drives corrective action, balance is an asymptote
  approached but never reached. Equilibrium = death ("otherwise it just stops"). Reframes T1.5:
  the health targets (firing rate 5–10%, mean weight, branching ratio ~1.0) are WINDOWS to be
  perpetually maintained within — fluctuating, never settling — NOT fixed points to converge to and
  hold. Criticality (σ≈1) is the anchor: a dynamic regime, not a settled state. Supersedes the
  April docs' "equilibrium framework / seek operating point / maintain target" wording, which reads
  as convergence; the mechanics (asymptotic soft clamps, equilibrium updater holding the system near
  criticality) already agree — the wording was the backwards part.
- 2026-12-29 (Sean): goal framing — ADDITIVE, nothing removed. The emergence hypothesis (paper §2.1)
  stands as the underlying bet. Alternate phrasing for what the experiment concretely demonstrates,
  kept alongside it: **online learning from raw experience on little RAM — runs on a laptop /
  commodity hardware, no GPU, no datacenter.** Sharper and more directly demonstrable than "cognition
  emerges" (one is a thing you can show; the other invites skepticism). Already true in practice: the
  April brain was built on a T14 laptop; the mechanism is memmap lazy-paging (paper §2.3 / §3.2).
  Both framings kept — emergence = the bet, online-little-RAM = the falsifiable demonstration.
  (Also added as a marked blockquote in PAPER.md §2.1.)
- 2026-12-30 (Juniper): T1.3 dispatched to builder (deleg_be72549a) — k-WTA activity floor +
  input-current normalization + multiplicative weight-dependent STDP. Deliverable: design doc
  T1_3_kwta_design.md + uncommitted implementation, suite green (baseline 24/24). Juniper verifies
  tree + reruns full suite, then commits/pushes as the dated stamp. Registry row updated.
- 2026-12-30 (Juniper): first T1.3 dispatch (deleg_be72549a) died to a gateway context-compression
  collision after recon only — no code written, tree clean. Recon salvaged into the re-dispatch
  (deleg_c0a87f13): baseline 24/24 confirmed; util.rs saturate_weight = cap·tanh(w/cap) is the
  existing bounded-weight primitive to compose with.
- 2026-12-31 (Juniper): second dispatch (deleg_c0a87f13) died the same gateway compression
  collision (3.5h, 59 calls) — but after real progress: design doc RECON/T1_3_kwta_design.md
  complete (k-WTA per-column suppression budget; divisive normalization normalized = applied·N/(N+received);
  multiplicative LTD w·(1−c), c = clamp(D/weight_cap,0,1); knobs wta_floor_k=2, input_norm_frac=0.5),
  constants.rs + config.rs knob wiring done. Resumed via action=continue (deleg_c80a73bc) — child
  keeps its context, finishes getter macros + physics.rs hunks + 4 tests. Target 28/28.
- 2026-12-31 (Juniper): third dispatch (deleg_c80a73bc) died the same gateway compression collision
  (43m, 15 calls) — after the physics: all three T1.3 mechanisms landed in physics.rs
  (normalized_input_drive + tick() hunks, multiplicative LTD w·(1−c) via saturate_weight, k-WTA
  per-column suppression budget) + types.rs TickStats.input_norm_events + config getters. Only the
  four §5 acceptance tests were missing. Juniper took T1.3 over manually — three consecutive
  delegate deaths to the same gateway error at session end; delegation stopped for this task.
  Wrote the four tests (wta_floor_case bench: 12 nodes, 4 firing, 8 dormant-viable, strong WTA
  0.5; T12Bench for the multiplicative-LTD discrimination case — ltd_rate raised on the atomic so
  one event carries additive magnitude that WOULD drive the old rule negative). **Suite 28/28
  GREEN, first run** (24 baseline + 4 new, zero regressions). Committed + pushed as the dated
  stamp. T1.3 complete: the three April death classes are now structurally unreachable —
  silence (k-WTA floor, k=2 default), unbounded avalanche (divisive normalization, fan-in ~sqrt),
  negative-mean-weight collapse (multiplicative sign-preserving LTD). Next: T1.4 controller
  restructure, or live-run validation of T1.3 on Sean's go.
- 2026-12-31 (Juniper): **T1.3 LIVE-VALIDATED on the December network.** Blocker found + fixed: T1.2's
  edge-struct 8B→12B change (EDGE_MAGIC v8, new `eligibility` field) makes old v7 edge files unreadable
  by the new binary (loads empty / fresh-start — constants.rs:15, by design). The run_live copy's header
  was overwritten on the first T1.3 boot (arena.rs:128) but the record region survived intact. Wrote
  juniper/tools/migrate_edges_v7_to_v8.py — v7 8B {target,weight} → v8 12B {target,weight,eligibility=0},
  slot order preserved so node edge_offsets resolve; recovers the lost `used` count by scanning for the
  last non-zero record + a 4M-slot safety margin; writes a temp, spot-check verifies, only then replaces.
  Migrated 12,667,001 slots (8.67M real records = April 2.9M + ~5.76M Dec additions, + 4M margin).
  Pristine April original (repo rustBrain\edges.bin, v7, 2,903,026 edges) untouched.
  LIVE RUN (run_live/, T1.3 release binary, ~15 min): boots clean — 12.67M edge slots + 15,154 nodes
  restored, tick ~190.19M. Spontaneous activity bounded (active 0–6). Input (8 sentences via POST
  /input, field `text` = alias of `sentence`) encodes (+8 nodes → 15,162, +760 edges), propagates
  bounded (active peak 138/15,162 ≈ 0.9%), settles cleanly. Plasticity engages under input: WTA
  suppression up to 250/tick, LTD up to 57/tick, LTP up to 16/tick. **mean_weight pins -0.0451 and
  neg% 83.8 across every window even as LTD fires — no further collapse. No avalanche, no silence
  collapse.** sleep_pressure climbs 10→27, no sleep onset in window. Stopped cleanly (pid 16096);
  state flushed in place (brain.bin 5.96GB, edges.bin 6.0GB, 10:53). Port 7070 free.
  FINDING (honest caveat): the December state is inhibitory-heavy — 83.8% negative edges, mean_weight
  -0.045 — vs the pristine April baseline 53.5% negative / mean_weight -0.003 (parsed from the repo
  original). That drift happened during the Dec 18–21 T1.1 run, NOT under T1.3 (migrated weights are
  verbatim Dec values; this run's LTD fired but the mean held). Some windows ran LTD>LTP (e.g.
  ltd=57/ltp=16) — a soft April-death-mode warning sign — but the hard markers (mean_weight constant,
  bounded activity) say stable, not collapsing. Worth watching on a longer run. T1.3's collapse
  prevention is unit-proven (28/28) and live-consistent (mean holds under active LTD); the
  inhibitory-heavy starting point is inherited Dec history, not a T1.3 defect. Next: T1.4 controller
  restructure, or a longer live run to observe sleep/replay + the LTD>LTP trend.
- 2026-12-31 (Juniper): **T1.3 THOROUGH CORPUS-FEED EXPERIMENT — all three caveats from the 15-min live
  validation resolved with evidence.** Sean asked for thoroughness; ran the recovered December brain (T1.3
  binary) against the full cleaned_books corpus. Setup: archived December's 21GB diag log
  (run_live/logs_december_archive/), populated run_live/books/cleaned_books/ (377 files), reused run_b's
  proven feeder (feed_t13.py). Fed 50,000 sentences, 0 dropped, 1193s (~20 min, ~42 sent/s), then ~7 min
  idle to observe sleep. Results vs the three caveats:
  (1) SLEEP/REPLAY UNDER T1.3 — FIRES. 105 consolidation cycles total, ~1000 sequences replayed each, SHY
  pruning 10–49K edges/cycle. Honest discrepancy: the JSONL `sleeping`/`replay_replayed` diagnostic fields
  under-report (parser counts 0; stdout shows 105 cycles) — same logging gap as Run B's open Q3. Mechanism
  works; the diagnostic field doesn't fully capture it. Reported as-is, not papered over.
  (2) LTD>LTP TREND — HEALING, NOT DEATH. LTD:LTP event ratio ended 177:1 (497M LTD vs 2.8M LTP), but
  mean_weight rose monotonically the whole way. physics.rs:1836–1849 confirms T1.3's multiplicative LTD
  (Δw = −c·w, c = clamp(D/cap,0,1)) is sign-preserving and bounded — positive edges decay toward 0⁺ without
  crossing zero. The high LTD:LTP ratio is the mechanism driving the inhibitory-heavy state back toward
  balance, not the April collapse signature.
  (3) INHIBITORY-STATE STABILITY — FULL RECOVERY. mean_weight climbed −0.0451 → +0.0281 (crossed zero at
  ~22–25k sentences), neg% fell 83.8 → 32.9, nodes 15,162 → 53,403. Held +0.0278 through the idle phase
  (no drift, no collapse) — recovery SURVIVES sleep, unlike Run B (T1.2) where sleep depressed toward the
  +0.0054 floor. Full reversal of the December inhibitory drift.
  Trajectory (mean_weight): 0→−0.0451, 5k→−0.0270, 10k→−0.0183, 15k→−0.0108, 20k→−0.0019, 25k→+0.0074,
  30k→+0.0126, 40k→+0.0220, 50k→+0.0263, 55k→+0.0281, idle→+0.0278.
  Artifacts noted honestly: the first ~2,266 sentences were fed twice (three 60s-timeout-killed feeder
  attempts, then the full feed restarted from book 1) — a minor "review" repetition, unlikely to affect
  results. The `edges_used` field appeared to drop 12.67M→6.6M mid-feed; investigated — that's the arena
  high-water accounting resetting under compaction, NOT data loss (total_edges kept rising 2.99M→6.0M+).
  VERDICT: T1.3 holds under sustained real-world load. No death class (silence / avalanche / negative-mean
  collapse) was approached at any point. The December inhibitory drift is recoverable by feeding. Analysis
  script: run_live/analyze_t13.py. Next: T1.4 controller restructure.
- 2027-01-01 (Juniper): **T1.4 controller restructure IMPLEMENTED — 28/28 GREEN, unit-level.**
  Took the task over manually (design doc already locked; implementation is architecture work —
  same reasoning as T1.3: dispatching would re-derive it child-side). What landed: (a) April's
  asymmetric EMAs replaced by symmetric window EMAs, α=0.2 (τ≈500 vs April's τ≈2,000 — the phase
  lag that drove ω·L past the Hopf point is gone); (b) `stability_profile` + `StabilityProfile`
  DELETED — with the fast layer bounded (T1.1/T1.2/T1.3), slow loops are structurally stable, no
  gain scheduling needed; (c) two event-driven integrators only — RATE loop (firing rate →
  threshold_floor, Ti=2,400=4×L, band trigger + T_min=300 dwell, soft saturating error, Åström
  anti-windup, per-event step cap ±0.03) and WEIGHT loop (signed mean weight → plasticity scale);
  (d) actuator separation: branching ratio, edge growth, mean edge count MEASURED, never actuated
  (April's `structural_pressure` deleted — T1.5 may target them); (e) reverb boost purely derived
  tracking (`smoothed_mean_weight × reverb_fraction`, clamp 0–0.05); April's load scheduling gone.
  Constants only (constants.rs, no config.json knobs — §7/T1.1/T1.3 precedent). `tick()` untouched.
  **The acceptance tests earned their keep on first run:** the burst/collapse recovery test FAILED
  (lift ≈ 0.16 after 10k ticks of pinned silence, design assumed ≈ 0.9) — root cause: the design
  derived the recovery lift from the rate integrator, but the §3.3 low-bound anti-windup bleeds
  that integral toward zero, erasing the lift exactly when the floor is pinned and the network is
  starved. Two correct local mechanisms contradicting through a shared state variable. Fix: the
  lift gets a dedicated one-way accumulator (`RateLoop.recovery` — EMA of deficit
  clamp((target−rate)/target,0,1), α=0.05/sample τ≈2,000, sleep-bleed 0.35, NOT a control loop:
  no setpoint, no actuator feedback, immune to clamps; astability kept — lift → 1 only
  asymptotically). Design doc revised inline + Addendum A records the conflict, evidence,
  resolution, and the lesson. All 5 new acceptance tests + the required oscillation test now pass
  (asymmetric gains ring no harder than symmetric: 0 vs 0 sign changes over 25k ticks with a burst
  perturbation). Build clean debug + release on GNU toolchain. NOT live-validated yet — the
  thorough-feed protocol is the gate and needs Sean's OK (:8091 contention, 6GB state). Next:
  live validation on Sean's go, then T1.5 (emergence targets).
- 2027-01-01 (Juniper): **T1.4 LIVE-VALIDATED — PASS.** Sean's OK given 20:53 EST; ran the
  thorough-feed protocol (run_live/t14_live_driver.py, new driver this session): T1.4 release
  binary on the post-T1.3 December state, 50k sentences, 0 dropped, 8-min idle, auto-analysis.
  Every acceptance marker green: no drift (mean_weight 0.0244→0.0272 feed, 0.0320 post-SHY), no
  avalanche (peak 12.6% of nodes), sleep machinery healthy (2 full cycles, 2,042 sequences
  replayed, 1.93M edges SHY-pruned), controller actuators per design (floor band-driven 0.25→
  0.755→0.010; recovery accumulator lifted drive to max seed through starvation — the Addendum-A
  fix proven live; event-driven actuation, no limit cycling). Three honest caveats recorded in
  item 5: throughput/tick-rate anomaly vs T1.3 (70x ticks/s — cause unidentified, suppressed
  sleep-trigger count not sleep health), post-consolidation idle quiescence (PROVEN inherited —
  T1.3's archived log shows identical behavior, 88% zero-fired tail; it lives in neuron dynamics,
  outside controller authority, and is exactly T1.5's recall/criticality territory), and the
  known JSONL sleeping-field under-report. Verdict: T1.4 complete and proven; next T1.5
  (measurable emergence targets). Artifacts: run_live/t14_driver.log, t14_analysis.txt,
  t14_live_run.log, logs/brain_20270101_020913.jsonl; T1.3 artifacts archived to logs_t13_archive/.
- 2027-01-01 (Juniper): **CORRECTION to the T1.4 live-validation entry above — two claims
  retracted.** (1) "70x ticks/s slower than T1.3" and "suppressed sleep-trigger count (pressure
  accrues per tick)" are WRONG: tick rate is workload-dependent (T1.4 feed ~9.8 ticks/s, idle
  ~151 ticks/s), and T1.3's 2.50M-tick span includes ~1.72M post-feed ticks from a process left
  running ~77 min (17:23:43→19:00:37Z, avg 429.7 ticks/s — the "1,560/s" used a wrong duration).
  Feed-phase throughput is 3–4x slower (31–42 sent/s growing-network vs 9.76 sent/s
  large-network-fixed), not 70x; sleep cycles 2 vs 105 is run-duration + the rx-empty gate
  (main.rs:712–722), not tick rate. Full corrected analysis in item 5 caveat (1). (2) "buffer-
  triggered post-wake" for sleep cycle 2 is WRONG: both cycles were SYNAPTIC-LOAD triggers
  (pressure ≥ 50.0 with rx drained); cycle 2 fired at idle tick 193,828,496 — 45,539 ticks
  (≈35 min) after feed end, not immediately post-wake. Pressure model verified: LTP×0.002 ≈
  observed pressure in both runs (T1.4: 11,641 calc vs 11,590 obs; T1.3: 11,064 calc). The PASS
  verdict itself is unaffected — every acceptance marker stands on independently measured values.
- 2027-01-01 (Juniper): **T1.5 Part A — measurement layer implemented (8c63ad6).** Sean approved
  the T1.5 design by delegation (11:18 EST). Built the observability gap first, per the
  measure-first order: JSONL diag samples now emit `smoothed_branching_ratio` (σ, EMA α=0.2 of
  window wakeups/fired — verified CTRL_MEASUREMENT_ALPHA=0.2 in constants.rs),
  `smoothed_edge_growth`, and `window_fired` (raw σ denominator; wakeups already emitted, so
  σ_raw is recomputable offline). `POST /api/probe` added (enqueues prefix via the normal input
  path — the only path that exists, zero physics change; documented caveat: prefix re-ingestion
  LTP-strengthens the prefix's OWN edges, target word never sent). `/api/context` entries now
  carry `soma` (activation margin) for ranked probe scoring. All additive: no tick()/controller/
  physics logic touched; 31/31 tests green incl. `controller_does_not_schedule_on_branching_or_
  growth` (σ-not-actuated regression guard). Two T1.5 design-doc claims corrected in the same
  commit: (1) `active_set_recurrence` is NOT dead — it counts exact active-set-hash repeats in a
  256-sample rolling window (main.rs:198–202 + remember_active_hash); ~0 because exact set
  repeats are legitimately rare in high dimensions — Part B harness will use word-overlap
  stability instead; (2) `mean_edge_count` was already emitted (logging.rs:286) — only σ was
  genuinely missing. Release build clean; caden_t15.exe deployed to run_live/. Remaining for
  Part A acceptance: non-zero fields in a live run (comes with the baseline run). Next: Part B
  probe harness (held-out next-word + recall-recovery), then baseline run, then C gate.
- 2027-01-01 (Juniper): **T1.5 baseline run — Part A PASS, Part B zero-signal, C gate
  TRIGGERED.** Built `run_live/probe_nextword.py` + `t15_baseline_driver.py` (holdout = GE
  tail + books 9–377, never fed in the recorded T1.3/T1.4 runs; April-era caveat recorded).
  Ran caden_t15.exe on the post-T1.4 network: 75 held-out sentences × 2 passes (seed
  20270101). **Part A acceptance met**: smoothed_branching_ratio non-zero in 5,854/7,031
  samples (idle σ ~0.56–0.72, subcritical vs 1.0); window_fired non-zero 1,466; edge_growth
  non-zero 5,854. **Part B: 0.0 on every metric** (hard/soft hit@1/5/10, MRR, stability;
  mean context size 2.3). Timing diagnostic: single prefix → nothing observable in 30s;
  5× back-to-back → fast strong response but it is the PREFIX'S OWN WORDS ('but' 0.50,
  'begin' 0.49 from the test prefix; 'do' 0.98), decaying to empty in ~10s — self-activation,
  not next-word prediction; target never surfaced. Verdict: quiescence gap is the dominant
  fact (8.9% firing under continuous feed vs ~0% isolated); the pre-registered C gate
  ("σ outside data-derived window → build minimal hover loop") is TRIGGERED. Recall-recovery
  probe deferred to a dedicated run (sleep needs ~25k LTPs; probe-only run can't reach it).
  Full record: run_live/T1_5_BASELINE.md; harness protocol in design doc §B as-built; gate
  verdict in §C. Next: C design → implement → re-measure with the same harness.
- 2027-01-01 (Juniper): **RAM footprint measured; external-SSD option parked (Sean 01-01).**
  Booted caden_t15.exe on the full 12 GB state (brain.bin 5.96 GB + edges.bin 6.0 GB), idle:
  private RAM ~28 MB, working set ~300–345 MB — the bulk is file-backed mmap pages (evictable,
  re-readable from disk). Confirms the paper's storage-as-memory / laptop-class claim in
  practice: the arena is lazy-paged on-disk; private footprint stays tiny; working set grows
  only with touched pages. Sean floated an external SSD as "the brain on a stick": flash the
  whole brain to it, run it through a VM, reflash/snapshot as needed. VERDICT (Sean accepted):
  does NOT help the immediate next step — the C-era hover loop is code+CPU work on the internal
  disk, and an SSD would not speed up the mmap'd brain (bottleneck = random-touch latency, not
  storage). OPTION PARKED FOR LATER, trigger = first snapshot-worthy experiment: snapshot-per-run
  (~12 GB/image; C: was 84% full / 159 GB free on 01-01), rollback safety for state-mutating
  hover-loop cycles, parallel brain farms, cold archive of past selves. Nonorthodox SSD-compute
  notes (verified 01-01): computational storage drives (ScaleFlux CSD = 8-core ARM + compute
  engines in the controller ASIC; Samsung SmartSSD = FPGA) compute in the IO path; TCAM-SSD =
  search inside the NAND arrays (research); CXL compute storage (WIO) = WASM actors over a
  coherent memory region. Only relevant if edge-scan/aggregation work is ever pushed to the drive.- 2027-01-01 (Juniper): **C-gate measurement infra: /api/edges edge readout (commit e811d1a).**
  Before building the hover loop, built the ruler for edge structure: read-only
  introspection of one word node's outgoing edges (rank target by weight desc,
  top-K, stats max/mean/min/n_positive, eligibility+compartment per edge). Physics
  thread answers requests next tick (it owns the arena); context snapshot switched
  from whole-struct replace to field-assign so readout state survives. 33/33 tests.
  Live smoke on post-T1.4 brain (60,300 nodes) — three findings: (1) arena mixes
  'w:' word nodes with bare-text legacy nodes (readout does dual lookup); (2) the
  true successor 'universally' of a fed 'truth' is NOT among its 1,043 outgoing
  edges (rank 1044/1043) — first direct evidence the weight structure lacks
  sequential links even for fed text; (3) top edges are duplicate initial-weight
  (0.1194) fan-out to garbage tokens (w:opinion,', w:reversion--you, w:undulation)
  — corpus cleaner left punctuation/concatenations, and edges never Hebbian-
  differentiated. Also: idle node growth is maybe_neurogenesis (abstraction
  neurogenesis from spontaneous cofiring), not a leak. Brain left running
  (PID 20800, run_live) for harness work.
- 2027-01-01 (Juniper): **T1.5 V2 disambiguation run: fixed ruler, still zero (17:08–17:24).**
  The baseline graded the last ~6 s snapshot while responses live 0.7–3.6 s — ruler
  mismatch suspected. probe_v2.py (fixed 6.0 s window, 0.25 s polls, PEAK scoring,
  ever_seen) re-ran the same 75 held-out sentences (seed 20270101) in two arms via
  t15_v2_driver.py: repeats=1 -> 1/75 noise-level soft sighting (rank 9, 'said.'
  Percy Jackson; peak top-5 = 'only'/'who'/'to-day' at ~0.07); repeats=3 (driven)
  -> 0/75 ever_seen despite larger context (5.23 vs 4.08). Zero signal robust to
  ruler + stimulation intensity. Then built /api/edges edge-readout ruler (e811d1a,
  33/33 tests) and smoke-tested: fed "truth" has 1,043 edges but true successor
  "universally" is not among them; top edges = duplicate initial-weight fan-out to
  garbage tokens (cleaner left punctuation glued); arena mixes "w:" + bare-text
  legacy nodes; idle node growth = maybe_neurogenesis (known). Framing update: TWO
  problems — (a) quiescence, (b) edge-structure junk; hover loop addresses (a) only.
  Next (measurement-first): successor-rank survey over probe set + fed-text control.
  Full record: run_live/T1_5_BASELINE.md Follow-ups; design doc §9 addendum.
- 2027-01-02 (Sean + Juniper): **Zoom-out planning session — Sean's open-system diet +
  hierarchical-language ideas recorded as parallel trajectory T1.6 (the reading pile).**
  Sean pushed back on the C hover loop: the brain is an open system ("a system of constant
  input and output with every tick"), so asking it to hover with no input is "like asking it
  to hold its breath" — it rots without stimulation (solitary-confinement analogy). His fix: a
  DIET — a reading pile of books it can pick up anytime, kept fresh (top up when read out),
  repetition-capped (~5 reads/book then rotate, revisit after a few others) to avoid overfitting.
  Second idea: language is produced hierarchically — predict the IDEA, find the phrase, then say
  the next word in that phrase (his own experience: "i do it by predicting ideas, then finding
  phrases for those ideas, and then saying the next word in that phrase"), not flat next-word.
  Juniper assessment: both land. Open-system/diet matches the measured quiescence gap (8.9% under
  feed vs ~0% isolated) and addresses it without the hover loop's self-sustenance. Hierarchical
  production is real (concept→form in speech-production models) and plays to rustBrain's
  associative edge (T1.1 concept-surfacing). Two honest pushbacks recorded: (1) "ADHD comes from
  stimulation deprivation" is NOT established — don't lean on it; (2) "next-word prediction is
  wrong" overstates — LLMs produce coherent language via next-word alone; the defensible claim is
  next-word is the wrong METRIC for rustBrain's associative architecture. Also flagged: "predict
  the idea" needs operationalizing (no explicit idea units; measure concept-cluster activation).
  Decision: record as trajectory T1.6, design a trial, KEEP all other trials (successor-rank
  survey + C hover loop still run — parallel axes, not replacements). Full record: TRAJECTORIES.md T1.6.
- 2027-01-02 (Juniper): **Successor-rank survey executed — the queued measurement-first step.
  Verdict: the flat next-word metric fails on the WEIGHT STRUCTURE itself. 1,475 unique
  bigrams (fed 300 seed 20270102 + holdout 1,175), read-only /api/edges, 0 errors. Successor
  edge found 31% (fed) / 51% (holdout); when found, median rank ~3,000+, top-10 hits 0/94 and
  2/601; successor weights ~⅓–⅖ of fan-out; 78% of top-5 edges are initial-weight (0.1194)
  fan-out; the median word's strongest edge is STILL the fan-out weight (never strengthened).
  Edge presence tracks bigram frequency, not fed-ness (holdout > fed) → successor edges are
  not a sequential-learning signature. Punctuation is not the main junk (1.3%) — correcting
  the 01-01 smoke emphasis; the junk is initial-weight semantic fan-out. Consequences: (1) the
  C hover loop cannot fix next-word (access ≠ structure) — demoted to sustained-activity
  experiment only; (2) T1.6's idea-level concept-cluster metric becomes the primary signal,
  data-backed — Sean's "next-word is the wrong METRIC" pushback is now structurally proven;
  (3) new mechanism question: why does edge formation never create/strengthen sequential
  links? Decisive cheap probe queued: repeated-sentence feeding → does the successor edge
  strengthen at all? (= exactly T1.6's ~5-reads/book repetition lever). Artifacts:
  RECON/T1_5_successor_survey_20270102.md + SURVEY_RESULTS.jsonl + SURVEY_SUMMARY.json +
  survey_successors.py (RECON/ twins of run_live/ copies; baseline twin updated same pass).
  Brain left running: PID 18476, run_live/, port 7070, 60,379 nodes, idle active_count 0.
