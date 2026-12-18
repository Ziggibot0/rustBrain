# rustBrain (caden) — Prior-Art Novelty Check

Date: 2026-12-17. Scope: are the four revival components individually published, and is the combination published?
Verdict up front: **each component alone is largely published in some form; (a) structural spectral cap and (d) equilibrium reference model are the only pieces with no direct hit in the plasticity-driven persistent-SNN setting. The specific combination (a)+(b)+(c) in a backprop-free persistent SNN text engine appears unclaimed — but EMBER (arXiv:2604.12167, Apr 2026) occupies most of the surrounding territory and must be cited/differentiated.**

---

## Claim (a): Hard-cap per-column recurrent spectral radius < 1 (stability by construction, not control)

**Published? — Partially. The mechanism is published for trained RNNs; not found for plastic/neuromodulated SNNs.**

Closest prior work:
- **ENRNN — arXiv:1911.07964** ("Eigenvalue Normalized Recurrent Neural Networks"): constructs the recurrent matrix with **spectral radius < 1 by normalizing a parametric matrix by its spectral radius**, with a gradient algorithm that preserves the property. This is essentially claim (a) — structural ρ<1 — but in a *backprop-trained RNN*, not a plasticity-driven SNN.
- **Vorontsov et al., ICML 2017 — arXiv:1702.00071**: hard constraints via SVD factorization bounding spectral norm/gain of recurrent matrices; finds hard constraints can hurt convergence. Trained RNNs.
- **Miyato et al. 2018 — arXiv:1802.05957** (SN-GAN): spectral normalization as hard per-layer cap (GANs, later RNNs).
- **Echo State Networks (Jaeger)**: ρ<1 *by construction* because W_rec is fixed/frozen — reservoir, no plasticity. Cited in Pascanu et al. 2013 (proceedings.mlr.press/v28/pascanu13.pdf), which also proves ρ<1 sufficient to kill exploding gradient components (analysis, not enforcement).
- Contrast mechanisms (not structural caps): divisive normalization stabilizes RNNs even with ρ>1 (PMC12139785); spectral-norm *regularization* in SNNs is soft (arXiv:2405.20694); spectral-radius-0.9 *initialization* in SNNs (arXiv:2512.23916); spectral radius as stability *diagnostic* (arXiv:1909.01012, arXiv:2408.01166, arXiv:2605.17399).
- Per-synapse hard bounds / weight normalization under STDP exist in balanced-network theory (Litwin-Kumar & Doiron triplet STDP, referenced in PLoS Comput Biol 10.1371/journal.pcbi.1008958; multi-spike STDP hard bounds, 10.1371/journal.pcbi.1004750) — but these are per-synapse weight caps, **not per-column spectral-radius caps**.

Gap remaining: no hit for "spectral radius < 1 enforced structurally *during online STDP/three-factor plasticity* in a persistent neuromodulated SNN, so instability is unreachable by construction." ENRNN is the closest single paper and it is gradient-trained RNN territory. The "instability unreachable by construction as a design axiom replacing feedback control" framing is not found. Note: per-*column* caps are a novel-looking refinement; nothing found caps columns of the recurrent operator specifically.

---

## Claim (b): Three-factor plasticity Δw = M(t)·e(t) with DA/NE/ACh as modulators

**Published? — Yes for the form; partially for DA-gating in SNNs; the multi-modulator (DA+NE+ACh) M in a persistent SNN is not directly found.**

Closest prior work:
- **Frémaux & Gerstner 2016 — doi:10.3389/fncir.2015.00085**: the canonical review; formalizes exactly Δw = g(M)·F(pre,post) with eligibility traces, R-max/policy-gradient derivations, dopamine and NE as candidate M. The *mathematical form* of claim (b) is 10 years old here.
- **e-prop — Bellec et al., Nat Commun 11:3625 (2020), doi:10.1038/s41467-020-17236-y**: online learning in recurrent SNNs as per-synapse eligibility trace × global learning signal (three-factor structure with a broadcast third factor); "random e-prop" variant; no BPTT unrolling. Covers trace × global-signal in R-SNNs, but M is a task/error signal, not a neuromodulator state.
- **Izhikevich 2007** (DA-modulated STDP, as implemented in the NESTML `dopa_stp` tutorial): dC/dt = STDP kernel (eligibility trace), dD/dt = dopamine, dW = C·D. This is Δw = M·e with dopamine M — published circa 2007.
- **SpiNNaker implementation — doi:10.3389/fnins.2018.00105**: three-factor STDP with dopaminergic spikes as third factor, real-time on neuromorphic hardware (credit assignment in Pavlovian task).
- **bioRxiv 2026 — doi:10.64898/2026.07.17.739276**: DA-modulated STDP in recurrent Izhikevich SNNs; DA nonlinearly reshapes the STDP window (LTD→LTP conversion), receptor saturation; shows conditioning only works in biologically realistic DA range.
- **NACA — PMC10456855 (2023)**: neuromodulator-modulated metaplasticity (DA, NA, 5-HT, ACh levels per synapse) mitigating catastrophic forgetting in ANNs *and* SNNs — closest to multi-modulator M, used for forgetting mitigation, not as the core learning law.
- Reviews: **arXiv:2504.05341** / Patterns 2025 (S2666-3899(25)00262-4) survey three-factor SNN learning; **arXiv:2501.06762** argues DA/ACh/5-HT/NA dynamics improve continual learning in ANNs (position paper).
- **EMBER — arXiv:2604.12167** (see Claim c): uses eligibility traces gated by a *global dopamine signal* driven by conversational salience — i.e., DA three-factor plasticity in a persistent SNN, Apr 2026.

Gap remaining: the general Δw = M·e is not novel. Not found: a system where **DA (reward/RPE), NE (arousal/salience), and ACh (attention/plasticity-permissiveness) dynamics jointly constitute M** in one persistent SNN, with each modulator's known brain role mapped to its plasticity effect (ACh gating LTP, NE gating exploration/learning-rate, DA sign of update). NACA and the multi-modulator position papers gesture at this; none implement it as the core engine.

---

## Claim (c): Sleep/replay consolidation as the memory mechanism of a persistent SNN

**Published? — Yes for replay consolidation generally; yes for persistent SNN + LLM hybrid (EMBER); no for replay-consolidated SNN as the language model itself.**

Closest prior work:
- **Anchor — Tadros et al., Nat Commun 13:7742 (2022), doi:10.1038/s41467-022-34938-7 (PMID 36522325)**: Sleep Replay Consolidation — offline sleep phase with Poisson input + local Hebbian plasticity in an Heaviside (spiking) conversion of a BPTT-trained ANN; recovers forgotten tasks. Caveat: awake training is backprop; the SNN is a conversion target, not a self-organizing engine.
- **arXiv:2508.14081**: extends SRC to *recurrent* networks trained with equilibrium propagation (no BPTT); sleep-like replay + awake rehearsal beat BPTT+regularization on several datasets. Closest to (c)+(d) together.
- **arXiv:2507.02901 (SESLR)**: SNN continual learning with noise-enhanced sleep phase over a replay buffer (supervised classification).
- **arXiv:2402.10956**: sleep-like unsupervised replay improves limited/imbalanced-data performance (SRC follow-up). **arXiv:2504.14727**: wake-sleep semi-parametric consolidation for DNNs.
- **EMBER — arXiv:2604.12167 (Savage, submitted 14 Apr 2026)** — the big one. Persistent 220k-neuron SNN (4-layer hierarchical, E/I balanced) as an associative substrate under an LLM ("replaceable reasoning engine," Claude Sonnet 4.6): depression-dominant STDP (Song et al. 2000, A⁻=1.05A⁺, τ⁺=20ms/τ⁻=30ms), reward-modulated learning (eligibility trace × global dopamine signal gated by conversational salience), z-score top-k embedding encoding, person concept cells, nightly sleep consolidation with episodic replay (replay → 5× connection growth), autonomous SNN-triggered LLM actions. Same month rustBrain died (Apr 2026) and same STDP failure mode (depression-dominant).
- Sequence-generation with reward-modulated STDP: **SP-SNN — doi:10.3389/fncom.2021.612041 (PMC7921721)**: SNN producing embedded-sequence "syntax" via reward-modulated STDP + working memory. Backprop-trained LSTM-SNNs do character/word LM (doi:10.1145/3407197.3407211). Brian2 "Dynamic Language Model" (github.com/robjfr): multi-delay STDP + inhibitory plasticity + homeostatic normalization for emergent-symbolic sequence modeling.

Gap remaining: replay-consolidated persistent SNNs exist (EMBER). Not found: an SNN that *is* the text-emergence/generation engine (no external LLM), with sleep/replay as its sole long-term memory mechanism, backprop-free end-to-end. EMBER's SNN stores associations; the LLM generates. rustBrain's "SNN generates text" remains distinct — but EMBER must be cited and differentiated head-on.

---

## Claim (d): Equilibrium-framework reference model on a slow timescale

**Published? — No direct hit as a *reference model*; equilibrium methods themselves are published.**
- Equilibrium propagation (Scellier & Bengio 2017, Sci. Adv.) is the established equilibrium-based alternative to BPTT; **arXiv:2508.14081** already combines EP-trained RNNs with sleep-like replay consolidation. Nothing found using a slow-timescale equilibrium framework as a *reference/target model* that a fast plastic network tracks. This framing appears open, but it is the thinnest-evidenced claim — treat as unvalidated rather than novel-by-search alone.

---

## Combination (a)+(b)+(c) novelty

- No single paper found combining: structural spectral-radius cap + multi-modulator (DA/NE/ACh) three-factor plasticity + sleep/replay consolidation in a backprop-free persistent SNN.
- **EMBER (2604.12167) covers (b-partial: DA-gated three-factor) + (c: persistent SNN + replay consolidation) + LLM integration**, published Apr 2026. It lacks (a) — it relies on weight homeostasis / cascade-scaled decay (soft mechanisms), not a structural spectral cap — and lacks multi-modulator M and self-generated text.
- (a) alone is closest to ENRNN (arXiv:1911.07964), but that is gradient-trained RNN territory.
- Honest novelty statement: the defensible claim is **the integration** — "instability unreachable by construction (spectral cap) as the *replacement* for feedback control in a neuromodulated three-factor SNN whose memory is sleep/replay" — with EMBER as the nearest neighbor to cite and distinguish.

## Key citations
| Item | ID |
|---|---|
| ENRNN (spectral radius <1 by normalization) | arXiv:1911.07964 |
| Orthogonal/hard-constrained RNNs | arXiv:1702.00071 |
| Spectral normalization (SN-GAN) | arXiv:1802.05957 |
| Frémaux & Gerstner 2016 (three-factor rules) | doi:10.3389/fncir.2015.00085 |
| e-prop (Nat Commun 2020) | doi:10.1038/s41467-020-17236-y |
| DA-modulated STDP on SpiNNaker | doi:10.3389/fnins.2018.00105 |
| DA-modulated STDP, Izhikevich SNNs | doi:10.64898/2026.07.17.739276 |
| NACA (multi-neuromodulator metaplasticity) | PMC10456855 |
| Three-factor SNN review | arXiv:2504.05341 |
| Multi-neuromodulator continual learning | arXiv:2501.06762 |
| SRC anchor (Nat Commun 2022) | doi:10.1038/s41467-022-34938-7, PMID 36522325 |
| SRC for EP-trained RNNs | arXiv:2508.14081 |
| SNN sleep-phase continual learning | arXiv:2507.02901 |
| EMBER (persistent SNN + LLM, DA-gated STDP, replay) | arXiv:2604.12167 |
| Reward-modulated STDP sequence production | doi:10.3389/fncom.2021.612041 |
| Spectral-radius diagnostics in SNNs | arXiv:1909.01012, arXiv:2408.01166, arXiv:2605.17399 |
