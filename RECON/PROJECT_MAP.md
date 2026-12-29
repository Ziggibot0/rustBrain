# rustBrain — project map (mapped 2026-12-16 by Juniper)

Location: `C:\Users\skell\Desktop\rustBrain\rustBrain\` (nested — outer folder only contains the inner one)
Crate name: **`caden`** v4.0.0. Magic: `0xCADE_0007_0000_0000` (brain), `0xCADE_ED6E_...` (edges).
Built on the Lenovo T14 under username `seakello` (see `.claude/settings.json` paths), copied to this machine as `skell`.

## What it is
A from-scratch **spiking neural network "text emergence engine"** in Rust. No LLM, no transformer, no
pretrained embeddings, no backprop. Text goes in → trigram/word nodes form → STDP + neuromodulators +
sleep/replay do the rest. Speech was meant to emerge from a Broca's-area-analog cascade (research doc +
stub existed; stripped in the final uncommitted state).

## Lineage (the inspo/ folder gives it away)
- `inspo/cadenGraph_v1.0/v2/v2.3.json`, `rustChat*.json` — **n8n workflow exports**. The brain was first
  prototyped as n8n HTTP-orchestrated steps: Inject Energy, Diffuse Energy, Synaptic Decay, Lateral
  Inhibition, Homeostasis, Edge Pruning... `rustChat` POSTed to `host.docker.internal:8080/input`.
- The Rust engine replaced that orchestration with a real physics thread. Monolith main.rs header:
  "CadenGraph v6 — Spiking cognitive substrate. Eight mechanisms. No heuristics."
- Named `caden` after his previous agent. This was the non-LLM mind project.

## Timeline (from file dates + git)
- Mar 9–21: corpus work — `books/raw_books` (378 files: Dostoevsky, Austen, Twain, Percy Jackson,
  Suffrage...), `clean_books.py` (674 lines), `fetch_wikipedia.py` → 377 cleaned sentence-per-line files.
- Apr 4–5: training runs (logs in git history, deleted by the refactor commit).
- Apr 6: git init. 3 commits only: `monolithBeforeTheRefactor` (5,212-line main.rs + media.rs),
  `small refactor`, `bigRefactorPreBroca` (Apr 7). No remote. Author placeholder "Your Name".
- Apr 9–11: uncommitted working-tree state — modular split (arena/physics/routes/types/config/logging/
  diagnostics), **speech.rs deleted** (was a "TEMPORARY STUB... while restoring self-sustaining physics"),
  **media.rs deleted**, main.rs rewritten to the clean "text emergence engine" version. He stopped mid-refactor.

## Architecture (current working tree)
- **Storage**: memmapped `brain.bin` (~6GB virtual: 64B header + 5M Node structs) + `edges.bin`
  (4GB virtual: 500M Edge structs, dynamic arena, offset/count/cap per node, doubling growth,
  compaction on sleep). brain.bin is gitignored; **edges.bin is tracked in git** (repo bloat: .git = 458MB
  loose + 188MB garbage).
- **Node** (repr(C)): soma/dendrite/pre_dendrite f32, refractory, sign (Dale's law), fire_count,
  last_spike, region (4,096 cortical columns), pos[256] embedding, edge_offset/count/cap, text[128], modality.
- **Physics thread** (1 tick ≈ 1ms), 4 phases per tick:
  0. Spontaneous mEPSPs, ACh-gated (high ACh = less noise), bootstrap boost for small nets.
  1. Leak (hierarchy: trigram 69t / word 139t / episodic 990t / abstraction 2310t half-lives, all derived
     from `base_half_life`), Hodgkin-Huxley AHP toward E_K=-1, noise ∝ threshold, homeostatic threshold ∝ √edge_count.
  2. Fire if soma ≥ threshold − dendrite×predict_bonus; energy-conserving spike budget (STP vesicle
     depletion via fire_count); WTA basket-cell inhibition (max 8 targets, randomized order).
  3. 3-factor STDP: LTP gated by NE (cosine similarity × (1+NE)), LTD anti-causal ÷edge_count,
     embedding drift (co-fire → attract, anti-causal LTD → repel). NE from unpredicted spikes.
- **Neuromodulators**: DA = reward prediction error (Schultz); NE = novelty/surprise, gates LTP + re-entrant
  feedback ("brain thinks harder when surprised"); ACh = NE/(DA+0.1+NE) mismatch → attention; 5-HT = tonic
  stability, elevated in NREM (seizure guard during replay).
- **Sleep** (Process S): pressure += per LTP event; triggers at threshold 50 or arena >70%. SHY downscale
  (2%/cycle toward target_mean_weight 0.12), prune below 0.04×target, replay buffer (cap 10k) with NREM
  up/down states (8/12 ticks), recency-biased (recent 25% replayed twice), arena compaction.
- **Equilibrium framework** (the distinctive idea): every 100 ticks, derived params self-tune from live
  state — threshold from firing-rate controller (asymmetric gain, Turrigiano), noise/input as ratios of
  threshold, LTP/LTD auto-calibrated for weight stationarity, neurogenesis threshold = mean+2σ of firing.
  ~10 true free parameters total (config.json holds the rest).
- **Neurogenesis**: co-firing clusters > mean+2σ spawn abstraction nodes (centroid embedding, bidirectional
  edges, 0.85 cosine dedup). Recursive (abstractions of abstractions).
- **HTTP** (axum, :7070): POST /input, GET /api/context, /api/books, /api/book/:name, /api/sensory.
  Embedded dashboard via `include_str!("index.html")` — "rustBrain Conversational Memory Core".
- **Tools**: `brain_diag` (egui live GUI: criticality, hubs, attractors, weight health),
  `brain_analytics` (log → health dashboard :8800), `brain_report` (log forensics — verified working on
  this machine, Apr 10 binaries in target/ still run).
- **Config**: `config.json` + runtime-tunable atomics (dashboard config drawer, no recompile).

## The trained brain (surviving artifact)
- `brain.bin`: **15,131 nodes, tick 2,801,320**, DA=0.253 ACh≈0 NE=0.479 5HT=0.286. edges.bin: ~363K edges used.
- Last run (Apr 10 22:40 log): 3,046 sentences / 65,220 words ingested, **117 sleep cycles**, 3 neurogenesis events.
- **End state was sick**: mean_weight = **-0.0033** (negative), LTD:LTP = 56.1M:2.9M (LTD dominated ~19:1),
  branching ratio **3.3** (supercritical — brain_report flags "runaway excitation"), firing rate 1.5%,
  active=3 at the end. The equilibrium controller was oscillating, not settled. This matches the
  "brain death between inputs" comments (Step 1b/1e) in the code — the exact problem he was mid-fix on.

## Docs
- `PAPER.md` (583 lines): full paper, PMIDs for every mechanism, parameter tables, removed-mechanics log
  (embedding repulsion, reverberatory boosting, population 5-HT gain, edge-level STP — all removed as redundant).
- `BROCA_RESEARCH.md`: dual-stream model, BA44 as pre-articulatory encoder, serial-order problem — the speech roadmap.
- `BIOMIMETIC_SOURCES.md`: Turrigiano homeostasis, Tononi-Cirelli SHY, Tsodyks-Markram STP, Bi-Poo STDP.

## Loose ends / observations
- `minimal_emergence/` — empty src, no Cargo.toml, abandoned spinoff experiment.
- `brain_3c_failed.bin` / `edges_3c_failed.bin` — tracked in git, deleted from working tree (failed experiment named "3c").
- Working tree ≠ HEAD (all src files modified, speech.rs/media.rs deleted) — the Apr 9–11 state is uncommitted.
- No git remote anywhere. Repo is local-only.
- `cargo check --offline` fails (registry cache exists but index missing); online check was kicked off Dec 16.
- youtube/ folder: empty. enable_audio/enable_video = 0 in config (multimedia pipeline existed in monolith's media.rs, deleted).

## My read (for Sean)
See thread.md 2026-12-16 entry + chat reply.