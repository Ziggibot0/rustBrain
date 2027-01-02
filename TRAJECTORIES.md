# TRAJECTORIES — rustBrain

> Every avenue this project can take, with prerequisites, dependencies, effort, risk, and the
> FIRST PUBLIC ARTIFACT that earns credit for each. Maintained by Juniper. Last updated 2026-12-18.
> Rule: a trajectory is not "done working on" until its first public artifact exists. Dated
> artifacts are priority stamps; private progress is invisible.

## T0 — Preserve & Publish (foundation; everything else depends on it)
- **What**: commit the April-11 working tree (done 2026-12-17, local); push to GitHub with dated
  commits; keep brain.bin/edges.bin on disk (untracked — GitHub rejects >100MB files).
- **Why**: dated public history = credit timestamp. The scoop pattern is partly a priority problem.
- **Dependencies**: GitHub account (gh auth: Ziggibot0 ✓); Sean's visibility decision (private →
  public later, or public immediately).
- **Effort**: hours. **Risk**: none.
- **First public artifact**: public repo URL.
- **Status**: DONE 2026-12-17 — public repo live at https://github.com/Ziggibot0/rustBrain
  (full April-dated history pushed, blob-filtered via commit-tree rebuild; anonymous access
  verified 200).

## T1 — Stabilization Revival → Persistent Brain (core technical path)
- **What**: make the dynamics survive, then make them learn. Patch list, each independently testable:
  1. structural contraction: per-target per-tick recurrent drive budget ≤ cap_frac × adaptive
     threshold, cap_frac < 1 ⇒ single-tick branching m > 1 unreachable by construction —
     IMPLEMENTED + committed 1daf841 (tests 19/19, pushed public). LIVE-VALIDATED 2026-12-18:
     April brain booted clean on Apr-10 state, bounded association waves ("necessity"/"instruction"/
     "process" surfaced from input), LTP 0.027 > LTD 0.0026, held ~30M ticks overnight w/o divergence.
     Knob `recurrence_drive_cap_frac`=0.9, physics.rs `capped_recurrent_drive`. See PROJECT_THREAD.md.
  2. three-factor conversion Δw = M(t)·e(t) — bounded eligibility trace × modulator; wire existing
     DA/NE/ACh as M (they already exist as config + physics state). ← CURRENT BUILD TARGET.
     Empirical justification from the live run: the brain drifted inhibitory overnight (mean_weight
     -0.003→-0.026, negative edges 791K→1.5M) because two-factor STDP has no reward signal to gate
     plasticity. Three-factor IS the principled cure — it's both the missing novelty piece (b) and
     the fix for the observed pathology. Note: rule change likely invalidates old weights → the
     running April brain becomes the "under the old rule" baseline to compare against, not discarded.
  3. k-WTA activity floor + input-current normalization + multiplicative (weight-dependent) STDP
  4. two-timescale controller; delete `stability_profile`; actuator separation; event-triggered
     parameter updates; integral time ≥ ~4× total loop delay
  5. measurable emergence targets (see PROJECT_THREAD.md next actions #6) — sequence stability on
     held-out sentences, σ ≈ 1 criticality, replay-recovered recall, firing rate 5–10% band
  6. scale ladder 15k → 100k → 1M nodes; each rung must pass the targets before the next
- **Dependencies**: Rust toolchain (cargo 1.98.0 on this machine ✓); rule changes likely invalidate
  old brain weights → restart training (3k sentences is small anyway); config.json param migration;
  cited baselines in `RECON/findings_stabilization.md`.
- **Effort**: patches = weekend-scale each; milestone 5 = weeks. **Risk**: medium (old brain.bin
  becomes a historical artifact, not a starting point — acceptable, it was sick).
- **First public artifact**: technical report / arXiv short paper with the milestone numbers.

## T1.6 — The Reading Pile: open-system diet + hierarchical language (Sean's zoom-out, 01-02)
- **What**: two moves, both from Sean's zoom-out (the planning session queued in the T1.5 record).
  (a) INPUT — stop feeding isolated sentences; give the brain a "reading pile": a rotating corpus
  it can pick up at any time, kept fresh (top up new material once it's read what's there),
  repetition-capped (~5 reads/book, then force a different book, revisit after a few others) to
  avoid overfitting. (b) OUTPUT — model language hierarchically: predict the IDEA, retrieve the
  phrase, then say the next word in that phrase. Sean on himself: "i do it by predicting ideas,
  then finding phrases for those ideas, and then saying the next word in that phrase."
- **Why**: the brain is an open system — constant input/output every tick is what being alive
  means; it rots without stimulation. This targets the measured quiescence gap (8.9% firing under
  feed vs ~0% isolated) by supplying a diet instead of the C hover loop's self-sustenance ("like
  asking it to hold its breath"). rustBrain's edge is association (T1.1 concept-surfacing), so
  idea-level prediction plays to its architecture instead of fighting it with autoregressive
  next-word.
- **Trial**: feed a fresh rotating diet; measure sustained activity (firing in the 5-10% band? σ?)
  + an idea-level signal (does the right concept cluster surface?) with next-word as a canary.
  Compare vs the isolated-feeding baseline. The successor-rank survey (already planned) feeds the
  phrase/word-realization half.
- **Dependencies**: the ingest door (POST /input / kinetic_pipeline ingest_text); a pile manager
  (freshness + read-count + rotation); edge/activation readouts for idea-level scoring.
- **Effort**: trial = days once the pile manager exists. **Risk**: medium — the diet may not fix
  quiescence if it's a dynamics problem, not a supply problem (the C hover loop tests that axis in
  parallel).
- **Honest caveats (Juniper)**: "ADHD comes from stimulation deprivation" is NOT established —
  don't build the justification on it. "Next-word prediction is wrong" overstates — LLMs produce
  coherent language via next-word alone; the defensible claim is it's the wrong metric for THIS
  architecture. "Predict the idea" needs operationalizing — no explicit idea units; measure
  concept-cluster activation.
- **First public artifact**: tech-report section / demo — "a brain that reads a rotating diet and
  predicts ideas, not words."
- **Status**: RECORDED 2027-01-02 (Sean's zoom-out; trial design pending refinement). PARALLEL to
  the C hover loop — both run; T1.6 tests the diet axis, C tests the self-sustenance axis.

## T2 — Limbic Daemon Under an LLM (product face)
- **What**: rustBrain runs persistently; exposes affect/novelty/DA state over HTTP (:7070); an LLM
  agent (Hermes, n8n, llama-server clients) queries it and uses state to bias sampling temperature,
  system-prompt framing, and retrieval gating.
- **Why**: EMBER (arXiv 2604.12167, 2026) proved dopamine-gated plasticity can shape LLM actions —
  concurrent, not prior art against us. Differentiators: persistence + sleep cycle + persistent
  affect-state modulation (less explored than action triggering). Fits the n8n rustChat lineage —
  the brain as the chat substrate, not the chat.
- **Dependencies**: T1 milestone (a stable running brain); API contract for state endpoints;
  LLM endpoint (llama-server :8091 exists); agent integration (Hermes plugin or n8n node).
- **Effort**: weeks after T1. **Risk**: scoop timing (EMBER-adjacent) → publish demo + tech report
  early; the scoop-watch cron exists precisely for this.
- **First public artifact**: demo video + tech report + arXiv short paper.

## T3 — Forkable Lifelong Memory Substrate
- **What**: memmapped brain + snapshot/fork/checkpoint tooling + replay consolidation as the memory
  engine; agents use it as an associative memory/retrieval backend alongside vector DBs (Hermes's
  Mnemosyne is SQLite+vector — rustBrain could be the dynamic associative layer: "ask the brain").
- **Why**: persistence across restarts is rare; forkable memory states are a genuinely open niche.
- **Dependencies**: T1 stability; checkpoint/fork CLI (extend brain_diag); storage ~10GB/brain
  (298G free ✓); agent-facing API.
- **Effort**: months. **Risk**: low-medium.
- **First public artifact**: open-source tool + write-up ("a brain you can fork").

## T4 — Systems Paper (the credit path)
- **What**: frame T1 as research: "stability analysis of online parameter adaptation in persistent
  neuromodulated SNNs" (two-timescale control + three-factor rules on commodity CPU + measurable
  emergence targets). Or: "a persistent sleep-consolidating SNN on commodity hardware."
- **Why**: preprint = dated priority stamp. This is the anti-scoop mechanism, not a side effect.
- **Dependencies**: T1 milestone numbers; writing; arXiv ( Sean's ORCID — open item).
- **Effort**: writing weeks after T1. **First public artifact**: arXiv preprint.

## T5 — Neuromorphic Hardware Port
- **What**: three-factor rules on Loihi 2 (three-factor native), Darwin3 (2.35M neurons/chip on-die
  STDP), SpiNNaker2 (>150k neurons/chip, 2.7 TOPS/W).
- **Dependencies**: hardware access (Intel Loihi toolchain, Darwin boards); T1 rule formalization.
- **Effort**: far-term. **Risk**: hardware availability. **First public artifact**: workshop paper /
  collaboration.

## T6 — Speech (Broca cascade) — PARKED
- **What**: revive the 4-stage speech cascade designed in `BROCA_RESEARCH.md`.
- **Dependency**: T1 must first produce coherent sequential output; phonological layer needed
  (words → articulatory plans). It was a stub at death — do not rebuild until T1 milestone hits.
- **First public artifact**: n/a until T1.

## T7 — Associative Retrieval Layer (long shot)
- **What**: node activations + embedding drift as a dynamic similarity index for retrieval —
  drifted embeddings = learned similarity, not cosine on static vectors.
- **Dependencies**: T1; embedding drift must organize semantics first (measure: cluster purity on
  corpus). **Effort**: exploratory. **First public artifact**: none until it works.

## T8 — Music/Sequence Engine (long shot)
- **What**: STDP sequential edges + reverb/loop dynamics as a sequence generator for music.
  Fitch & Martins 2014: the serial-order substrate is domain-general (language/music/action) —
  PAPER.md itself cites this. Sean's side (guitar, emo/punk) is a natural fit.
- **Dependencies**: T1 stability; a note/parameter mapping layer. **Effort**: exploratory.
- **First public artifact**: demo.

## T9 — Novelty/Anomaly Detector (long shot)
- **What**: NE + cofiring statistics as an intrusion/anomaly signal (CLP-SNN-adjacent); the brain's
  surprise channel as a security/attention tool.
- **Dependencies**: T1; baseline comparison vs CLP-SNN. **Effort**: exploratory.
- **First public artifact**: write-up.

## Cross-cutting mechanisms (the PM system)
- **Scoop watch**: weekly arxiv/web scan for convergence on T1–T4 mechanisms (SNN language,
  three-factor plasticity, neuromodulated learning, continual learning + replay, sleep
  consolidation, affect layers under LLMs). On convergent paper: same-week decision — publish
  first (preprint stamp) or differentiate (move to next trajectory). [cron: see registry note]
- **Publication checkpoint rule**: any trajectory idle > 30 days without its first public artifact
  → flagged in weekly review. "Close" isn't enough.
- **Thread holder**: Juniper maintains PROJECT_THREAD.md / TRAJECTORIES.md / DEPENDENCIES.md in this
  folder + `deidre\projects\REGISTRY.md`; logs every decision.
- **Recon protocol**: subagents with hard context budgets (~55K tokens, web_extract char_limit
  ≤ 7000); cited findings land in `RECON/`; local llama-server must run with `-np 2`
  (`Juniper LLM.cmd`) or delegates die on KV-pool exhaustion.