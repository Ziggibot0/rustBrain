# DEPENDENCIES & WATCH LIST — rustBrain

> Every known dependency of this project, and the literature watch list for scoop detection.
> Maintained by Juniper. Last updated 2026-12-28.

## Code
- `src/physics.rs` — equilibrium_update (L79), tick (L711), sleep_cycle (L1181),
  stability_profile (L24 — slated for deletion in T1.4), neurogenesis (L638).
- `src/main.rs` — axum server :7070; physics thread w/ catch_unwind; sleep triggers:
  `sleep_pressure >= threshold` OR `edges.used > EDGE_ARENA_CAP * 0.7`.
- `src/routes.rs` — HTTP API: `/input` (POST), `/api/context`, `/api/books`, `/api/book/:name`,
  `/api/sensory`, `/api/stop_training`.
- `config.json` — ~90 runtime-tunable params (atomics). `speak_*`/`efference_*` keys are orphans
  (speech code deleted Apr 11) — cleanup needed when T1 touches config.
- `src/arena.rs` — BRAIN_MAGIC / EDGE_MAGIC header format; memmap contract for brain.bin/edges.bin.
- Tools (prebuilt in `target/release/`, verified runnable on this machine): `brain_diag` (egui live
  mmap dashboard), `brain_analytics` (jsonl health server :8800), `brain_report` (post-mortem log
  reader). `caden` = the brain itself.

## Data (on disk, NOT in git — GitHub rejects >100MB files)
- `brain.bin` 5.96GB + `edges.bin` 4.0GB — trained state Apr 10 (15,131 nodes, 3,046 sentences,
  tick 2.8M). Will need re-normalization after T1 rule changes, or restart training.
- Backup: `Desktop\rustBrain.zip` (1.7GB) contains both bins + full source (Apr-10 state).
- `books/cleaned_books/` — 377 sentence-per-line corpus files (46MB, tracked in git). Training data.
- `logs/` — Apr-10 jsonl telemetry (788MB, now gitignored). Health history; brain_report reads it.
- `inspo/` — n8n workflow exports (cadenGraph v1/v2/v2.3, rustChat*) — lineage artifacts, tracked.

## Environment (verified 2026-12-17)
- Rust toolchain: cargo 1.98.0 ✓ on this machine (built here; the original Lenovo T14 Gen4 is gone
  from the loop). `cargo check` needs network (registry cache exists but index missing → online).
- Disk: 298G free ✓ (bins need ~10GB). RAM: 63GB ✓ (memmap of 10GB is fine).
- Ports: 7070 (brain HTTP), 8091 (llama-server = Juniper's inference).
- **Operational**: llama-server must run with `-np 2` (`Desktop\Juniper LLM.cmd`) for recon/delegate
  agents to survive — 4 slots share one 262,144-token KV pool; without -np 2 the pool exhausts and
  delegates die mid-run ("model server rejected this request as too large"). Current live process
  was started WITHOUT -np 2 — restart from the .cmd when convenient (cold-restarts Juniper's session KV).

## Git / Credit
- Repo: local only until T0 push. No remote configured yet.
- GitHub: gh auth ✓ as **Ziggibot0** (scopes: repo, workflow, gist, read:org).
- Open items (Sean): repo visibility decision (private → public later vs public immediately);
  public handle confirmation (Ziggibot0?); arXiv ORCID for T4 preprints.
- Untracked-by-design: brain.bin, edges.bin, *.jsonl logs, /target, .venv, Cargo.lock.

## Literature watch list (scoop-detection targets — the weekly cron scans these topics)
Closest to our trajectories (check these first on any convergence report):
- **EMBER** — arXiv 2604.12167 (2026): dopamine-gated (RPE) plasticity shaping LLM actions,
  220k-neuron STDP SNN. Closest published analogue to T2. Concurrent, not prior.
- **CLP-SNN** — arXiv 2511.01553: on-chip continual learning w/ novelty-driven neurogenesis. T1/T9.
- **SPICED** — NeurIPS 2025: synaptic normalization + replay. T1/T3.
- **Two-factor synapses + replay** — PNAS 2025, doi 10.1073/pnas.2422602122. T1.
- **Sleep Replay Consolidation** — Nat Commun 2022, doi 10.1038/s41467-022-34938-7. T1/T3.
- **e-prop** — Nat Commun 2020, doi 10.1038/s41467-020-17236-y. T1 (three-factor basis).
- **Frémaux & Gerstner 2016** — Front Neural Circuits, doi 10.3389/fncir.2015.00085. T1.
- **Cramer et al. 2020** — Nat Commun, doi 10.1038/s41467-020-16548-3 (input drive tunes criticality). T1.
- **Zenke et al. 2021** — Neural Computation (silence floor ~26 spikes/input). T1.
- **Kempter/Gerstner/van Hemmen 1999–2001** — multiplicative STDP / Fokker-Planck divergence. T1.
- **Criticality meta-analysis** — Neuron 2025, S0896-6273(25)00391-5. T1 targets.
- **Mayzel 2024** — eLife (synaptic normalization). T1.
- **SpikeAEC 2026** — Front Robot AI, doi 10.3389/fnbot.2026.1757795 (phasic DA+ACh
  actor-explorer-critic spiking controller). T2.
Competition (backprop/teacher spiking LMs — the bar "close" must beat):
- **SpikeGPT** — arXiv 2302.13939 (216M, backprop, ICLR 2025). **BiSpikCLM** — arXiv 2605.13859
  (binary MatMul-free spiking causal LM, ANN-teacher distillation). **SpikeOPD** — arXiv 2608.27857.
Hardware (T5):
- **Loihi 2 three-factor brief** (Intel 2021). **Darwin3** — PMC11060491 (2.35M neurons/chip).
  **SpiNNaker2** — arXiv 2607.24396. **Hala Point** (1.15B neurons).

Scan log:
- 2026-12-28 weekly scoop-watch: quiet week. Dec 18–28 window (plus SNN-Daily-Arxiv digest sweep,
  updated 12-28). Adjacent-only, no convergence on T1–T4, no publish-first trigger:
  2612.33343 "When Weak Attention Goes Silent" (Dec 20, ICLR 2027 — ANN→SNN LM conversion repair,
  competition bar); 2612.29758 "Thresholds, Not Normalization" (Dec 17 — homeostatic spiking layer,
  T1-adjacent stabilization but threshold-based, different mechanism than spectral cap);
  2612.37466 plasticity/stability/criticality "distinct coordinates" (Dec 22 — theory, T1-adjacent
  framing); 2612.36394 Firefly multiplier-free spiking SSM (Dec 22 — hardware/deployment, T5-adjacent).
  Missed-earlier STDP theory pair (Dec 4, pre-dates last scan window): 2612.04176 + 2612.07920
  (Danesh/Valizadeh — STDP window shape + decorrelated-input pattern division; single-population
  pattern learning, T1-adjacent, not language-scale). EMBER still v1 (no revision). SMCF (2612.08880,
  Dec 5) spiking sentiment analysis — T2-adjacent at best, hybrid BERT, not a limbic daemon.
- 2026-12-21 weekly scoop-watch: quiet week, no convergence on T1–T4. EMBER still v1 (no new
  version). Adjacent-only items logged: ITL-RSTDP (arXiv 2612.24685, hardware R-STDP engine, T1/T2
  adjacent); CA3 pattern storage at reduced scales (2612.25084, T3 adjacent); Biological Realism in
  SNNs tests reward-modulated plasticity (2612.25274, T1 adjacent, MNIST-scale); parallel spiking LM
  StateLeaky (2612.06446, Dec 3, competition bar — trails GRU/Transformer). No publish-first trigger.

## People
- Sean — author, ideas, credit. Handle: Ziggibot0 (GitHub). ORCID: open item.
- No collaborators identified. If T4/T5 needs co-authors, decide before writing, not after.