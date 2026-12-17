# rustBrain

A self-organizing text-emergence engine — a spiking brain on CPU. No backprop, no transformer.
Soma leaks per node, STDP edges, neuromodulated plasticity (DA/NE/ACh), efference copy,
sleep/replay consolidation, neurogenesis, criticality-adjacent dynamics.

**Status**: the April 2026 dynamics died from controller oscillation + depression-dominant STDP
(full diagnosis in `PROJECT_THREAD.md`). This repo is the preserve snapshot + the thread docs
that carry the project forward. Revival path is mapped, not guessed.

## Read in this order
- `PROJECT_THREAD.md` — identity, current state, next actions, decision log
- `TRAJECTORIES.md` — every avenue (T0–T9) with dependencies, effort, risk, and the first
  public artifact that earns credit for each
- `DEPENDENCIES.md` — code/data/env/git deps + the literature watch list
- `RECON/` — cited findings: `findings_landscape.md`, `findings_stabilization.md`, `PROJECT_MAP.md`
- `PAPER.md` — full paper draft (PMID-cited)
- `BROCA_RESEARCH.md` — the parked speech-cascade design
- `src/` — the engine (Rust, axum HTTP on :7070; `src/main.rs` header points at the thread docs)

## The engine
`caden` — Rust crate, axum server, memmapped arena (brain.bin / edges.bin), STDP edges with
neuromodulator gating, sleep/replay consolidation, neurogenesis. Tools: `brain_diag` (live egui
dashboard), `brain_analytics` (jsonl health server), `brain_report` (post-mortem log reader).

Started March 2026. Author: Sean ([@Ziggibot0](https://github.com/Ziggibot0)).