# PROJECT THREAD — rustBrain (crate: caden)

> Master thread document. Maintained by Deidre (Hermes agent, profile `deidre`).
> Purpose: this project never goes silent again. Status, next actions, and decisions live here.
> This file travels with the folder. Companions: `TRAJECTORIES.md`, `DEPENDENCIES.md`.
> Last updated: 2026-12-17 by Deidre.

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
1. [ ] Sean: decide repo visibility — private-now-then-public, or public immediately (dated
   commits = priority stamp). Then `gh repo create` + push. (T0)
   NOTE: old history (be658cd..65ad9d6) contains a 4GB edges.bin blob — GitHub rejects >100MB
   files even in history. At push time: either orphan-branch a single clean commit (keeps master
   history local) or `git filter-repo` the blob out. Decide with the visibility call.
2. [ ] T1.1 — spectral radius cap: hard-cap per-column recurrent spectral radius < 1 in
   physics.rs edge propagation; make branching ratio m > 1 unreachable by construction.
   Test: branching-ratio estimator stays ≈ 1 under burst injection.
3. [ ] T1.2 — three-factor conversion: bounded per-edge eligibility trace e; Δw = M(t)·e(t);
   wire existing DA/NE/ACh as modulator M. Test: mean weight stays ≥ 0 under LTD-dominant config.
4. [ ] T1.3 — k-WTA activity floor per column + input-current normalization + multiplicative
   (weight-dependent) STDP term. Test: active_count ∈ [k, N]; silence and avalanche classes both
   unreachable; negative-mean-weight collapse class unreachable.
5. [ ] T1.4 — controller restructure: two-timescale split (fast dynamics per tick, parameters as
   slow reduced model), integral time constant ≥ ~4× total loop delay, one controlled variable
   per integrator, event-triggered parameter updates. DELETE `stability_profile`. Test: the
   oscillation-aware tests in the physics.rs test module pass with asymmetric gains.
6. [ ] T1.5 — define measurable emergence targets (the credit milestones): next-word stability on
   held-out corpus sentences, σ ≈ 1 criticality (branching-ratio estimator), recall recovered
   after replay/sleep, firing rate in 5–10% band. Numbers here = the preprint (T4).
7. [ ] T0 push (after #1), then pick T2 (limbic daemon) or T3 (forkable memory) as the product
   face of T1.

## Decision log (append-only, newest last)
- 2026-04-11 (Sean, from git): deleted `speech.rs`/`media.rs`, removed speech channel from
  main.rs — brain returned to pure physics after the Broca cascade experiments.
- 2026-04-07 (Sean): `bigRefactorPreBroca` — monolith split into arena/physics/routes/books/etc.
- 2026-12-17 (Deidre): literature evaluation complete (`RECON/`). Worth pursuing: sleep/replay +
  SHY consolidation (best-validated piece), neuromodulated plasticity, diagnostic/criticality
  tooling, persistent memmapped substrate. Park/demote: cognition-from-physics-alone claim (→
  hypothesis with measurable targets), Broca cascade (stub at death), trigram-hash as sole prior,
  5M-neuron scale bet (stabilize small first).
- 2026-12-17 (Deidre): PM system stood up — this doc + TRAJECTORIES.md + DEPENDENCIES.md +
  `deidre\projects\REGISTRY.md` + weekly arxiv scoop-watch cron + skill `project-thread-holder`.
  Rationale: Sean's pattern is invent → distract → scooped; the fix is dated public artifacts and
  a thread-holder that flags projects going silent. "Close" isn't enough.
- 2026-12-17 (Deidre): T0 local commit made — April-11 working tree snapshot; 4GB binaries
  untracked (GitHub 100MB/file limit); brain.bin/edges.bin preserved on disk + in
  `Desktop\rustBrain.zip` backup.