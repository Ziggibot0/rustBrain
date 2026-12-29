# rustBrain: A Biologically Grounded Spiking Neural Architecture for Emergent Cognition and Speech Production

---

**Abstract**

We present rustBrain, a large-scale spiking neural network simulator that eschews the dominant paradigm of deep learning in favor of biologically grounded neurophysics. Rather than engineering cognitive capabilities through architectural modules, explicit training objectives, or pretrained representations, rustBrain implements the physical and chemical dynamics of real neural tissue — leaky integrate-and-fire neurons with dendritic compartments, spike-timing-dependent plasticity, short-term synaptic depression, neuromodulatory systems, sleep-dependent memory consolidation, and homeostatic self-regulation — and relies on these dynamics to produce emergent behavior. The system operates on commodity hardware (CPU and RAM only, no GPU), supports up to 5 million neurons and 500 million synaptic connections via memory-mapped arenas, and learns exclusively from raw text and multimedia input without pretraining, embeddings models, or gradient descent. We detail the complete physics engine, the self-tuning equilibrium framework that replaces hand-tuned hyperparameters with a handful of biologically meaningful free parameters, a peer-reviewed literature-grounded speech production system inspired by Broca's area dynamics, and the sleep/wake consolidation cycle implementing the Synaptic Homeostasis Hypothesis. We argue that this approach — getting the physics right and letting cognition emerge — represents a fundamentally different bet on how artificial intelligence might be achieved, one that takes neuroscience seriously as an engineering blueprint rather than a source of metaphors.

---

## 1. Introduction

The history of artificial intelligence is, in many ways, a history of abandoning biology. The field began with McCulloch and Pitts' (1943) logical neurons and Hebb's (1949) learning rule — both directly inspired by neuroscience. But as the decades passed, the most successful approaches drifted steadily away from their biological roots. Backpropagation (Rumelhart et al., 1986) has no known biological analog. Attention mechanisms (Vaswani et al., 2017) are named after a cognitive phenomenon but bear no structural resemblance to the neural circuits that implement it. Large language models predict the next token in a sequence using architectures that share nothing with the brain beyond the word "network."

This drift has been spectacularly productive. Modern deep learning systems achieve superhuman performance on benchmarks, generate coherent text, translate between languages, and even write code. But there is a growing recognition that these systems have fundamental limitations — they are brittle to distribution shift, require enormous amounts of data and compute, hallucinate confidently, and exhibit none of the flexibility, efficiency, or generality of biological intelligence. A human child learns language from a few thousand hours of noisy input, runs on 20 watts, dreams to consolidate memories, and generalizes effortlessly to novel situations. No artificial system comes close.

What if the field abandoned biology too early?

This paper presents rustBrain, a spiking neural network simulator built on the proposition that the road to artificial general intelligence runs through neuroscience — not as a source of poetic inspiration, but as an engineering specification. The system implements a comprehensive model of neural dynamics at a scale sufficient for emergent cognitive phenomena (5 million neurons, 500 million synapses), grounded in peer-reviewed neuroscience at every design decision. It has no backpropagation, no gradient descent, no loss function, no pretrained embeddings, no attention heads, and no transformer blocks. It has instead what the brain has: leaky membranes, synaptic vesicles, dendritic compartments, neuromodulatory chemicals, lateral inhibition, sleep cycles, and the relentless self-organization of a physical system finding its operating point.

The central design philosophy can be stated simply: **the biggest blunder you can make in this project is to think too much like an engineer and not enough like a biologist.** Working memory is not a buffer to be allocated — it is sustained energy in recurrent loops. Attention is not a softmax over key-value pairs — it is winner-take-all competition between cortical columns. Semantic similarity is not a cosine distance in a pretrained embedding space — it emerges from tens of thousands of co-firing events that pull representations together through Hebbian drift. And speech production is not a decoder generating tokens from a hidden state — it is a physics-driven cascade of sequential activations through learned temporal edges, terminated by vesicle depletion and after-hyperpolarization.

Whether this approach will ultimately succeed is an open empirical question. What we can demonstrate is that it is *coherent* — that a system built entirely from biological principles can self-organize, learn from raw input, consolidate memories during sleep, form abstractions through statistical co-firing, and produce sequential output through dynamics alone. This paper documents the complete architecture, the biological rationale for every mechanism, and the current state of emergence.

---

## 2. Background and Motivation

### 2.1 The Emergence Hypothesis

The dominant paradigm in neural network research treats cognitive capabilities as things to be *engineered*. If a system needs working memory, you add a memory bank. If it needs attention, you add an attention mechanism. If it needs to produce structured output, you add a decoder with a grammar. Each capability is a module, explicitly designed and trained for its purpose.

Biology works differently. The brain did not evolve separate modules for language, music, mathematics, and tool use. It evolved a general-purpose computational substrate — cortical columns, roughly 150,000 of them in the human neocortex — and the rich dynamics of this substrate give rise to all cognitive capabilities through self-organization. Language, Lashley (1951) argued, is one instance of the general serial-order problem shared with music and skilled motor action. Fitch and Martins (2014) confirmed this: hierarchical processing in language, music, and action all reuse the same neural substrate (PMID 24697242). Aboitiz and García (1997) traced the language areas to pre-existing networks for temporal organization of motor sequences (PMID 9495565).

rustBrain takes the emergence hypothesis seriously. Rather than adding modules, we implement physics. Rather than training objectives, we provide experience. Rather than hyperparameter searches, we let the system find its own equilibrium. And rather than evaluating against benchmarks, we observe what dynamics emerge.

> **Added 2026-12-29 (Sean) — additive; §2.1 stands as written.** Alternate framing for what this work demonstrates, kept alongside the emergence hypothesis: **online learning from raw experience on little RAM.** The system runs on a laptop / commodity hardware (CPU + memory-mapped files, no GPU, no datacenter — §2.3, §3.2) and learns incrementally as experience arrives, with no offline batch training and no gradient descent. This is the sharper, more directly demonstrable claim; the emergence hypothesis above remains the underlying bet. Both are kept.

### 2.2 Why Spiking?

Rate-coded artificial neural networks — the standard framework since the perceptron — collapse the temporal dimension of neural computation into a single activation value. This is convenient but lossy. Real neurons communicate through discrete spikes whose *timing* carries information. Spike-timing-dependent plasticity (STDP), the dominant form of synaptic learning in cortex, depends on the precise temporal relationship between pre- and post-synaptic spikes: pre-before-post strengthens connections (LTP), post-before-pre weakens them (LTD). This temporal asymmetry is the engine of sequence learning — it is how the brain encodes "A came before B" in the weights of the synapse from A to B.

Short-term synaptic plasticity (STP) — specifically vesicle depletion as described by Tsodyks and Markram (1997, PMID 9012851) — provides another temporal computation that rate codes cannot capture. A synapse that has just fired is temporarily weakened because its vesicle pool is depleted. This prevents perseveration (getting stuck on one representation) and implements burst sensitivity: a neuron responds strongly to the *first* spike in a train but progressively less to subsequent ones. In rustBrain's speech production system, this mechanism alone prevents word repetition without any explicit rule.

### 2.3 Why Not a GPU?

rustBrain runs on CPU and RAM via memory-mapped files. This is a deliberate architectural choice, not a limitation. GPU-accelerated spiking networks (e.g., CarlSim, Brian2CUDA) achieve high throughput but impose constraints on memory access patterns that conflict with the sparse, irregular connectivity of biological neural networks. Our dynamic edge arena — where neurons can grow from 8 to thousands of synapses at runtime — would require constant reallocation on a GPU.

More fundamentally, the brain is not a matrix multiplier. It is a sparse, asynchronous, event-driven system. Memory-mapped arenas on CPU respect this structure: active neurons are paged in, quiescent neurons cost nothing, and the operating system's virtual memory system provides exactly the kind of lazy, demand-driven resource allocation that biological neural tissue achieves through metabolic regulation.

---

## 3. System Architecture

### 3.1 Overview

rustBrain is implemented in approximately 6,000 lines of Rust (crate name: `caden`, version 4.0.0). The system consists of a physics thread running a tick-based simulation (one tick ≈ 1 ms of biological time), an HTTP server (Axum) serving a web-based dashboard and API, and a collection of offline tools for log analysis and diagnostics. The complete stack runs on a single machine with no external dependencies beyond a Rust toolchain and optionally FFmpeg for multimedia processing.

### 3.2 Memory Architecture

All neural state is stored in two memory-mapped files:

**brain.bin** (~4.35 GB virtual): Contains a 64-byte header (magic number, tick counter, node count, neuromodulator state) followed by up to 5 million `Node` structures at 64 bytes each. The `Node` struct is `repr(C)` for direct memory-mapping compatibility:

```
Node (64 bytes):
  soma, dendrite, pre_dendrite : f32     — membrane compartments
  refractory : u8                        — post-spike lockout
  sign : i8                              — excitatory (+1) or inhibitory (−1), Dale's Law
  fire_count, last_spike : u32           — Ca²⁺ proxy, recency
  region : u8                            — cortical column (from embedding hash)
  pos : [f32; 256]                       — embedding vector (SDR)
  edge_offset : u32                      — index into edge arena
  edge_count, edge_cap : u16             — current / allocated edges
  text : [u8; 128], text_len : u8        — node label
  modality : u8                          — text / audio / video
```

**edges.bin** (~4 GB virtual): A flat arena of up to 500 million `Edge` structures (8 bytes each: target index, weight, compartment). Nodes reference contiguous runs of edges via offset and count. When a node's edge block fills, a new block of double the capacity is allocated and the old edges are copied — a doubling strategy identical to `Vec<T>` growth, applied to a memory-mapped arena. During sleep cycles, the arena is compacted (dead space reclaimed, edges defragmented), which can reduce utilization from gigabytes back to megabytes.

This architecture provides persistence across sessions (the brain survives process restarts), lazy physical memory allocation (the OS pages in only what is accessed), and O(1) node access by index.

### 3.3 Cortical Columns

Neurons are assigned to one of 4,096 cortical columns (`REGION_BITS = 12`) based on their embedding coordinates. Each column maintains an index of its member neurons. This organization serves two purposes:

1. **Local wiring**: When a novel neuron is created, it is connected to similar neurons in the same column via dendritic (predictive) edges — mimicking the local lateral connectivity within cortical columns.

2. **Winner-take-all competition**: When a neuron fires, it inhibits other active neurons in its column via a basket cell model of lateral inhibition. This creates sparse, competitive representations where only the strongest activation in a semantic neighborhood survives.

### 3.4 Node Hierarchy

rustBrain processes text through a biomimetic representational ladder:

- **Trigram nodes** (sub-lexical features): For the word "hello," the trigrams "h," "e," "l," "he," "el," "ll," "lo," "hel," "ell," "llo" are each represented as a node with a deterministic 256-dimensional embedding computed via character trigram hashing (FNV-1a). Trigrams have the fastest membrane decay (~69 tick half-life).

- **Word nodes**: Bound from their constituent trigrams via bidirectional edges. The word's embedding is the normalized centroid of its trigram embeddings — a compositional representation where the word IS the distributed pattern of its parts. Words have a moderate decay (~139 tick half-life).

- **Sequence-scale context**: In the current architecture, sentence-level and episodic structure are carried by recurrent word→word connectivity, replay-buffer slices, and sleep-driven reactivation rather than by constructing a dedicated episode node for every sentence. The slower ~990-tick timescale remains in the hierarchy as an episodic-binding / extended working-memory timescale, but sequence structure is left to overlapping representations and replay dynamics.

- **Abstraction nodes**: A higher-order level emerges through neurogenesis when clusters of neurons consistently co-fire above statistical chance.

This hierarchy mirrors the rostral-caudal gradient of membrane time constants in cortex (V1 ~20 ms, IT ~100 ms, PFC ~300 ms) — and it is parameterized by a single free parameter, `base_half_life`, from which all level-specific leak rates are derived.

### 3.5 Embedding Model

Embeddings in rustBrain are not pretrained. The `text_to_pos` function produces a deterministic 256-dimensional unit vector from any text string via character trigram hashing. This provides a starting position in semantic space — nothing more. Over thousands of sentences of exposure, STDP-driven **embedding drift** causes co-firing neurons to move toward each other in embedding space, and anti-causally related neurons to push apart. Semantic similarity is not a property of the hash function; it *emerges* from experience. This mirrors biology: the brain does not ship with a dictionary of word similarities. It learns them from co-occurrence.

Different modalities (text, audio, video) use different hash salts, placing them in disjoint embedding subspaces. Cross-modal associations are formed exclusively through temporal STDP — if a word and a sound co-occur, they become linked through experience, not through shared position.

---

## 4. Neural Physics Engine

The physics engine is the heart of rustBrain. Each tick follows a four-phase pipeline that implements the complete dynamics of a spiking neural network. All mechanisms are derived from peer-reviewed neuroscience; in-code citations reference the specific papers and biological phenomena being modeled.

### 4.1 Phase 0: Spontaneous Activity

Real cortex never goes silent. Spontaneous firing at 1–10 Hz arises from intrinsic channel noise, spontaneous vesicle release (miniature excitatory postsynaptic currents, or mEPSCs), and baseline thalamic input. rustBrain models this as a continuous process where a fraction of neurons (`spontaneous_rate`) receive random depolarization each tick.

Crucially, spontaneous activity is modulated by acetylcholine (ACh). Muscarinic M2 receptors on presynaptic terminals reduce spontaneous vesicle release. In the model: `spont_n = node_count × spontaneous_rate × 1/(1 + ACh)`. High ACh (attentive states) suppresses noise for sharper signal processing. Low ACh (idle, sleep) permits more noise — supporting the mind-wandering and replay-friendly dynamics of the default mode network.

### 4.2 Phase 1: Leak, Noise, and Homeostatic Adaptation

**Passive leak**: All neurons decay toward resting potential through voltage-independent K⁺ leak channels: `soma *= soma_leak`. The leak rate depends on the neuron's hierarchical level, implementing the membrane time-constant gradient described in §3.4.

**After-hyperpolarization (AHP)**: A conductance-based Ca²⁺-dependent K⁺ current following The Hodgkin-Huxley formulation:

$$I_{AHP} = g_{AHP} \times (V_m - E_K)$$

where $g_{AHP} = x / (1 + x)$, $x = \text{fire\_count} \times \tau_{AHP}$, and $E_K = -1.0$ (K⁺ reversal potential from the Nernst equation). This produces the biologically correct behavior: recently-fired neurons are driven toward $E_K$; as intracellular Ca²⁺ clears (`fire_count` decays 1 unit per tick), conductance fades and the neuron returns to resting potential. The neuron *cannot* hyperpolarize below $E_K$ — a natural floor that prevents pathological states.

**Intrinsic noise**: Gaussian noise scaled by ACh (suppressed during attention, enhanced during idle states): `soma += (rand - 0.5) × noise_amp / (1 + ACh)`.

**Threshold adaptation (intrinsic plasticity)**: Neurons with more synapses need higher thresholds because they receive more background bombardment. The homeostatic threshold scales with $\sqrt{\text{edge\_count}}$ (central limit theorem: summed synaptic noise standard deviation scales with $\sqrt{n}$), normalized to the actual network mean edge count so scaling adapts as connectivity evolves.

### 4.3 Phase 2: Firing, Propagation, and Winner-Take-All

**Firing criterion**: A neuron fires when its soma exceeds its adapted threshold, reduced by any dendritic prediction bonus: `fire if soma ≥ threshold − dendrite × predict_bonus`. This means top-down predictions (dendritic priming) literally lower the bar for firing — implementing predictive coding at the biophysical level.

**Energy-conserving spike propagation**: The action potential is an all-or-nothing event. The pre-fire soma determines WHETHER to fire, not how much energy the spike carries. A fixed energy budget (modulated by STP-dependent vesicle depletion) is distributed proportionally across outgoing edges:

$$E_{spike} = \frac{3.0}{1 + \text{fire\_count} \times \text{stp\_scale}}$$

$$w_{target} = \text{edge\_weight} \times \text{sign} \times \frac{E_{spike}}{\sum |weights|}$$

Each post-synaptic target receives energy proportional to its edge weight. Inhibitory neurons (sign = −1) produce hyperpolarizing postsynaptic potentials. The STP term (Tsodyks-Markram model) implements vesicle depletion: repeated firing progressively weakens output as the readily releasable vesicle pool is exhausted. Recovery occurs as `fire_count` decays (Ca²⁺ clearance via SERCA/PMCA pumps).

**Winner-take-all (WTA)**: After firing, excitatory neurons suppress competitors in their cortical column via a basket cell interneuron model. Each fired neuron can inhibit up to 8 active competitors, reducing their soma by `wta_inhibition = 0.25`. Iteration order is randomized to prevent allocation-order bias — without this, neurons allocated earlier in the column array would be systematically suppressed first, giving later neurons a perpetual survival advantage. Real basket cell inhibition is distance- and weight-dependent, not order-dependent.

### 4.4 Phase 3: STDP and Embedding Drift

Spike-timing-dependent plasticity is the primary learning mechanism. It operates as three-factor STDP: the conjunction of pre-post temporal correlation and neuromodulatory state.

**LTP (Long-Term Potentiation)**: For each fired neuron, a sample of recently active peers is examined. If a peer fired within the STDP window (~40 ticks) and the two neurons share cosine similarity above threshold in embedding space:

$$\Delta w = \text{ltp\_rate} \times \cos(\mathbf{p}_i, \mathbf{p}_j) \times (1 + NE)$$

Norepinephrine (NE) is the sole learning rate gate. Dopamine is deliberately excluded: "DA tracks prediction correctness, and high prediction accuracy should NOT boost learning — there is nothing new to encode. DA's role is reinforcement (future work), not Hebbian plasticity gating."

**Cross-modal LTP**: When audio or video is enabled, temporal co-occurrence between modalities triggers binding at half the standard LTP rate: `Δw = ltp_rate × 0.5 × (1 + NE)`. This implements Hebbian binding across senses.

**LTD (Long-Term Depression)**: Anti-causal activation (post-before-pre) weakens connections. LTD is scaled per-event by $1/\text{edge\_count}$ to prevent high-connectivity nodes from applying disproportionate weakening:

$$\Delta w = -\text{ltd\_rate} \times \frac{1}{\text{edge\_count}} \times (1 + NE \times 0.3)$$

The NE asymmetry (LTP: full NE boost; LTD: 30% NE boost) reflects β-adrenergic receptor pharmacology: during surprise/novelty, the brain needs to encode new causal patterns more than prune anti-causal ones.

**Embedding drift**: Co-firing neurons move toward each other in embedding space; anti-causally related neurons push apart. Both movements are symmetric (both nodes move equally) and gated on waking state — cortical tuning curves are stable during NREM; only synaptic weights change during sleep replay.

An earlier design included explicit embedding repulsion as a competitive force. This was removed because competitive separation emerges naturally from LTD-driven drift-apart: when an edge weakens via anti-causal LTD, the two neurons push apart in embedding space, mirroring the LTP attraction and grounding separation in actual firing dynamics rather than an artificial force field.

### 4.5 The Equilibrium Framework

Perhaps the most distinctive feature of rustBrain's physics engine is what it does NOT contain: dozens of hand-tuned constants. Instead, an equilibrium updater — running every ~100 ticks — reads the actual system state (firing rate, mean weight, connectivity) and computes derived parameters. The system seeks its own operating point from approximately 10 true free parameters.

The in-code comment captures the philosophy: *"This is the 'invisible hand' that replaces 12 band-aid constants with physics-driven self-organization."*

**Firing rate → threshold**: A proportional controller with asymmetric gain (upward = 0.05, downward = 0.30) adjusts `threshold_floor` to maintain the target firing rate (~7%). The asymmetry follows Turrigiano (2008): homeostatic synaptic scaling operates asymmetrically to prevent transient bursts from slamming the threshold so high the network cannot recover.

**Noise and input strength as ratios**: Rather than absolute values, noise amplitude and input strength are expressed as fractions of the current threshold: `noise_amp = threshold × noise_fraction`, `input_strength = threshold × input_ratio`. A minimum noise floor (`MIN_NOISE_AMP = 0.015`) ensures cortex always has intrinsic activity regardless of threshold state — preventing brain death when idle.

**STDP rate calibration**: The LTP/LTD ratio is the biological parameter (BCM theory: Bienenstock, Cooper, and Munro, 1982). Absolute magnitudes auto-calibrate to maintain weight stationarity: if the signed mean weight drifts below target, LTP strengthens; if above, it eases off. This replaces hand-tuned `ltp_rate` and `ltd_rate` with a self-correcting system.

**Neurogenesis threshold**: The co-firing threshold for abstraction creation is statistical: `mean + N×σ` where $N = 2$ (neurogenesis_sigma), and mean and σ are derived from the actual firing rate. Only statistically significant clusters ($p < 0.05$) trigger neurogenesis — not an arbitrary count.

**Soma leak hierarchy**: One base half-life parameter generates the current four-timescale leak hierarchy through fixed multipliers derived from neuroscience (cortical gradient: V1 ~20 ms, IT ~100 ms, PFC ~300 ms):

| Level | Multiplier | Half-life (ticks) | Biological analog |
|---|---|---|---|
| Trigram | 1× | ~69 | Sensory buffer (V1) |
| Word | 2× | ~139 | Lexical access (IT) |
| Sequence / episodic-binding | 14.3× | ~990 | Extended working memory / episodic binding |
| Abstraction | 33.5× | ~2,310 | Semantic memory (PFC) |

---

## 5. Neuromodulatory Systems

rustBrain models four neuromodulatory systems, each with distinct waking and sleep dynamics. These are not hand-tuned gain knobs — they emerge from the interaction of neural activity with biologically grounded decay equations.

### 5.1 Dopamine (DA) — Reward Prediction Error

Following Schultz (1997), dopamine encodes reward prediction error (RPE), not absolute prediction rate. Real VTA neurons fire when outcomes are *better* than expected and pause when *worse*. The implementation tracks a running expected prediction rate and computes temporal-difference error:

$$RPE = \text{current\_pred\_rate} - \text{expected\_pred\_rate}$$
$$DA_{target} = \text{clamp}(0.5 + RPE \times 0.5, \; 0, \; 1)$$

During waking, DA decays toward a tonic baseline of 0.1 (resting VTA firing). During NREM sleep, VTA maintains tonically elevated firing; DA baseline rises to 0.6 — consistent with neuroimaging data showing elevated striatal dopamine during sleep.

### 5.2 Norepinephrine (NE) — Novelty and Surprise

NE is driven by surprised (unpredicted) spikes during Phase 2b. Each novel spike that was NOT predicted by dendritic priming contributes to NE release, modeling locus coeruleus (LC) firing in response to unexpected events. NE gates both LTP (strongly) and LTD (weakly, at 30%), and modulates re-entrant feedback strength — the brain "thinks harder" when surprised. During NREM, LC goes silent (NE baseline → 0), consistent with the near-complete suppression of noradrenergic tone during slow-wave sleep.

### 5.3 Acetylcholine (ACh) — Prediction Mismatch

ACh is computed from the *mismatch* between NE and DA:

$$ACh_{target} = \frac{NE}{DA + 0.1 + NE}$$

This captures the biological logic: high NE (novelty) with low DA (unexpected outcome) produces high ACh (need for focused attention). High DA (predicted success) suppresses ACh regardless of NE. The same formula operates during sleep — but because NE → 0 during NREM, `ACh_target → 0` naturally, modeling the dramatic cholinergic suppression during slow-wave sleep without any special-case constant.

### 5.4 Serotonin (5-HT) — Tonic Stability

Dorsal raphe nuclei fire tonically during both wake and NREM, but at different rates. During NREM, 5-HT is elevated (baseline 0.7) to moderate excitability and prevent seizure during replay. During waking, 5-HT maintains a moderate baseline (0.4) modulated by arousal through raphe-LC reciprocal inhibition: high NE slightly suppresses 5-HT, shifting the balance toward plasticity over stability:

$$5\text{-}HT_{wake} = \text{clamp}(0.4 - NE \times 0.15, \; 0.2, \; 0.5)$$

---

## 6. Sleep and Memory Consolidation

### 6.1 Homeostatic Sleep Pressure (Process S)

rustBrain implements a homeostatic sleep drive modeled on the adenosine accumulation hypothesis. Sleep pressure rises with every LTP event (`+0.002` per weight increase) and every novel edge creation (`+0.01` per edge). Three independent triggers can initiate sleep:

1. **Synaptic load**: Accumulated pressure exceeds threshold (~50 units, corresponding to ~500–1,000 sentences of learning).
2. **Arena fragmentation**: Edge arena utilization exceeds 70%, necessitating compaction.
3. **Replay debt**: More than 2,000 unconsolidated sequences have accumulated.

Safety guards prevent pathological sleep: the input queue must be drained, sufficient quiet time must have elapsed (2,000 ticks since last input), and a cooldown period (10,000 ticks) must pass between cycles. The brain will not sleep mid-thought.

### 6.2 Synaptic Homeostasis (SHY) Downscaling

The first phase of each sleep cycle implements the Synaptic Homeostasis Hypothesis (Tononi & Cirelli, 2003, 2006, 2014): net synaptic strength accumulated during wakefulness is renormalized during sleep. The scale factor is computed as a relationship, not a constant:

$$\text{shy\_scale} = \min\left(\frac{\text{target\_mean\_weight}}{|\text{current\_mean\_weight}|}, \; 1.0\right)$$

If weights have drifted above target during wake, SHY pulls them back exactly to target. If weights are at or below target, SHY does nothing. After scaling, edges below the noise floor (`0.04 × target_mean_weight`) are pruned — synaptic elimination of the weakest, most noisy connections.

The biological literature suggests 18–20% total reduction per full night across 4–6 NREM cycles. Each rustBrain cycle is a short nap; the 2% reduction per cycle (`SLEEP_SHY_SCALE = 0.98`) aggregates to the appropriate magnitude over multiple cycles.

### 6.3 Replay with NREM Slow-Oscillation Structure

Following SHY downscaling, the brain replays previously experienced input sequences. Real NREM slow oscillations (~0.5–1 Hz) alternate between up states (brief population firing, ~300 ms) and down states (silence, ~200 ms). rustBrain models this explicitly:

**Up state** (8 ticks): Seed activation at 50% of waking input strength — modeling hippocampal sharp-wave ripple reactivation, which is subthreshold for many neurons. STDP drives consolidation naturally from spike timing during replay. Low ACh (because NE → 0 during NREM) shifts the balance toward LTP.

**Down state** (12 ticks): Global hyperpolarization clears working memory before the next replay event, preventing cross-sequence association bleed.

**Recency-biased replay**: Recently acquired sequences (the most recent 25%) are added twice to the replay order — a recency gradient in consolidation consistent with the observation that newer memories benefit more from sleep than older ones.

### 6.4 Wake-Up Transition

On sleep completion, neuromodulators are NOT hard-reset. The `is_sleeping` flag is cleared, and the `decay()` function naturally converges from NREM baselines to waking baselines over ~50–100 ticks. This creates the biologically realistic "groggy" transition — a gradual, physics-driven wake-up rather than an instantaneous state change.

---

## 7. Speech Production: A Physics-Driven Broca's Area Analog

### 7.1 Motivation from Neuroscience

The speech production system in rustBrain was designed from a comprehensive review of peer-reviewed neurolinguistics literature, documented in full in the accompanying research memorandum (BROCA_RESEARCH.md). The key findings that shaped the design:

- **Dual-stream model** (Chang et al., 2015, PMID 25423277; Fujii et al., 2016, PMID 27087195): Language processing proceeds through parallel dorsal (phonological/sequential) and ventral (semantic) streams. Both streams already exist implicitly in rustBrain's edge topology: STDP sequential edges (dorsal) and re-entrant word/abstraction activation plus replay-conditioned context (ventral).

- **Broca's area as pre-articulatory encoder, not grammar engine** (Neef et al., 2016, PMID 27542724; Ferpozzi et al., 2018, PMID 29520225): BA44 sequences phonemes into articulatory plans. Syntax is an emergent property of sequential planning, not a stored rulebook. Stuttering is linked to deficient sequencing, not missing grammar.

- **The serial-order problem is domain-general** (Fitch & Martins, 2014, PMID 24697242; Aboitiz & García, 1997, PMID 9495565): Temporal ordering in language reuses the same neural substrate as music and skilled motor action. No special-purpose language mechanism is biologically justified.

- **Articulatory neural code** (Willett et al., 2023, PMID 37612500; Metzger et al., 2023, PMID 37612505): Speech is encoded as motor gestures (articulatory features), spatially intermixed within small cortical patches. The temporal pattern of activation carries sequential information — supporting our approach of recording firing order rather than activation magnitude.

- **Cascading activation** (Conner et al., 2019, PMID 31860640): Word production involves overlapping waves of activation (semantic → lexical → phonological → articulatory), not a discrete pipeline.

### 7.2 Implementation: The Speech Cascade

When speech is requested, the system executes a four-stage process that runs the real physics engine — no bypasses, no shortcuts, no syntax templates:

**Stage 1 — Initiation (SMA "go" signal)**: Active word nodes with positive soma receive a normalized energy injection. A fixed go budget of `input_strength × EFFERENCE_ATTEN` is distributed across the currently active lexical set in proportion to existing activation. This keeps initiation stimulus-driven without imposing a top-k chooser or a symbolic start token.

**Stage 2 — Cascade**: The full `tick()` function runs with all its physics — STDP, WTA, AHP, STP, and neuromodulator dynamics. Word nodes that fire during this cascade are recorded in temporal order. The cascade is allowed to continue until word-level energy dissipates naturally; a 512-tick ceiling exists only as a pathology guard against runaway loops.

**Stage 3 — Corollary discharge during the cascade**: For each spoken word, the just-fired node is attenuated by a neuromodulator-modulated efference copy rather than by a fixed subtractive suppressor. Base attenuation is set by `EFFERENCE_ATTEN`; downstream targets receive dendritic priming (`dendrite += EFFERENCE_DEND × edge_weight`). This is the inner-speech prediction signal that pushes the cascade forward without introducing a rule-based decoder.

After at least one word has been spoken, the utterance terminates when aggregate active word energy falls back below the active-set threshold — the speech analogue of Broca's area running out of steam.

**Stage 4 — Output assembly**: Fired word nodes are extracted in temporal order, labels are cleaned (the "w:" prefix stripped), and the sequence is joined into the output utterance.

### 7.3 Anti-Perseveration Mechanisms

A persistent challenge in neural speech production models is preventing the system from repeating the same word. rustBrain addresses this through three convergent biological mechanisms, none of which involve explicit "don't repeat" rules:

1. **Tsodyks-Markram STP** (PMID 9012851): Vesicle depletion progressively weakens a repeatedly-firing neuron's output. The first spike transmits at full strength; subsequent spikes are weaker.
2. **AHP (Hodgkin-Huxley K⁺ current)**: After firing, Ca²⁺-dependent K⁺ channels drive the membrane toward $E_K = -1.0$, creating a refractory period.
3. **Corollary discharge attenuation**: During the speech cascade, self-generated output is attenuated by a neuromodulator-modulated efference copy while downstream targets are dendritically primed. This suppresses immediate refiring and biases the network toward forward progression without any explicit "don't repeat" rule.

### 7.4 What Is Not Built

Equally important is what the speech system does NOT contain:

- No grammar rules, syntax parsers, or sentence templates.
- No word-order constraints or part-of-speech tagging.
- No language model, next-token prediction, or beam search.
- No vocabulary, dictionary, or word frequency tables.

If the output is incoherent, the correct response — per the design philosophy — is better physics, more training data, or better sleep consolidation. Never hardcoded language rules. As López-Barroso et al. (2013, PMID 23884655) demonstrated, the strength of arcuate fasciculus connectivity predicts word-learning ability. In rustBrain, the "arcuate fasciculus" is the STDP edges formed during text ingestion. A brain that has read extensively and slept well will produce more coherent speech. A brain with weak sequential edges will produce word salad — which is exactly what conduction aphasia (arcuate fasciculus damage) looks like.

---

## 8. Abstraction Neurogenesis

Rather than pre-defining concept nodes, rustBrain forms abstractions through a statistical neurogenesis process inspired by adult hippocampal and cortical neurogenesis. Every 500 ticks, the system scans each cortical column for clusters of neurons that have recently co-fired. If the number of co-firing neurons exceeds a statistically derived threshold (mean + 2σ above chance, where chance is the binomial expected co-firing from the current firing rate), a new abstraction node is created:

- **Embedding**: The centroid of co-firing neurons' positions, normalized to the unit sphere.
- **Edges**: Bidirectional connections to all co-firing constituents (abstraction → constituent: driving; constituent → abstraction: dendritic/predictive).
- **Deduplication**: If a proposed abstraction has > 0.85 cosine similarity with an existing abstraction in the same region, it is skipped.

Existing text-less abstraction nodes can participate in co-firing detection, enabling recursive abstraction — abstractions of abstractions. This creates an emergent representational hierarchy without any predefined ontology or concept taxonomy.

---

## 9. Training Pipeline

### 9.1 Corpus

rustBrain is trained on a diverse corpus of approximately 377 cleaned text files spanning literature (Dostoevsky, Austen, Twain, Dickens, Fitzgerald), philosophy (Plato, Russell, Epictetus), science (Darwin's *On the Origin of Species*), and Wikipedia articles across 10 semantic domains (history, science, geography, nature, biology, English, philosophy, wisdom, physical laws, wonder). Wikipedia articles are fetched programmatically (~600 core pages plus category-crawl backfill) and cleaned through an aggressive pipeline that:

- Fixes mojibake and applies Unicode NFKC normalization
- Strips Wikipedia editorial artifacts, academic citations, and metadata
- Detects and removes front matter (title pages, TOC) and back matter (references, bibliographies)
- Assembles paragraphs from line-wrapped text
- Splits into sentences respecting abbreviations
- Validates: 20–2,000 characters, ≥ 3 words, ≥ 55% alphabetic, not headers or OCR garbage

The result is one clean sentence per line — the atomic unit of input to the brain.

### 9.2 Ingestion

Each sentence is fed to the brain as a sequence of words. For each word: trigram nodes are created or reused, bidirectional edges link consecutive trigrams, the word node is created as the centroid of its trigrams, and sequential word→word edges are established. The replay buffer stores the trigram and word indices from each input slice for later sleep consolidation, leaving sentence-scale structure to recurrent connectivity and replay rather than to a dedicated episode object.

Sleep pressure accumulates with each frame (proportional to the number of nodes activated), and when sufficient pressure builds, the brain autonomously enters a sleep cycle — processing halts, SHY downscaling and replay consolidation proceed, and the brain wakes up with renormalized weights ready for more input.

### 9.3 Multimedia Pipeline

When enabled, rustBrain can process video and audio through an FFmpeg-driven pipeline that extracts mel-spectrogram features (audio) and HOG+optical flow features (video), maps them to nodes in modality-specific embedding subspaces, and binds them to concurrent text nodes through temporal STDP. YouTube videos with English subtitles can be automatically downloaded, processed, and fed alongside their transcripts. This multimedia capability is currently toggled off by default (`ENABLE_AUDIO = false`, `ENABLE_VIDEO = false`) while the text-only physics are being refined.

---

## 10. Diagnostics and Monitoring

### 10.1 Population-Level Metrics

Every 100 ticks, a diagnostic snapshot samples up to 10,000 neurons and computes population-level metrics analogous to local field potential (LFP) recordings: firing rate, active count, mean membrane potential, mean threshold, mean weight, mean edge count, neuromodulator concentrations, soma distribution statistics (min, max, p90), and dynamics metrics (LTP/LTD event counts, propagation energy, WTA suppressions, branching ratio).

The **branching ratio** — defined as wakeups per fired neuron — is a key indicator of the system's dynamical regime. A branching ratio of ~1.0 indicates the critical regime (the "edge of chaos"), where computational capacity is maximized, consistent with the theory of self-organized criticality in neural systems.

### 10.2 Health Check System

An automated health check system evaluates 16 physics metrics and 8 speech metrics against biologically derived target ranges, categorized as "ok," "warn," or "critical." Key targets include:

| Metric | Target | Biological basis |
|---|---|---|
| Firing rate | 5–10% | Cortical sparse coding |
| E/I ratio | ~4:1 | Dale's Law interneuron balance |
| Branching ratio | ~1.0 | Self-organized criticality |
| Mean weight | 0.01–0.50 | Synaptic homeostatic range |
| Death rate | < 15% | Neurogenesis should compensate |
| Fano factor | ~1.0 | Poisson-like variability at criticality |

### 10.3 Web Dashboard

A single-page web application (served at the HTTP endpoint) provides real-time visualization through four panels:

1. **Activity constellation**: Top-N active nodes rendered as glowing orbs with soma-proportional size.
2. **Heatmap**: 64×64 grid of cortical columns color-coded by firing density (log scale, Inferno colormap).
3. **3D graph**: Three.js WebGL visualization of active nodes with edges weighted by synaptic strength, colored by region.
4. **Raster plot**: Spike time × neuron (modality-colored: text=blue, audio=green, video=orange, legacy episode slot=red when present).

A real-time timeline shows active count and firing rate percentage, and a diagnostics sidebar displays all metrics, neuromodulator bars, learning statistics, and equilibrium-derived parameters. A configuration drawer provides runtime parameter tuning without recompilation.

---

## 11. Discussion

### 11.1 What We Expect to Emerge

rustBrain is designed to produce emergent behavior, and there is a meaningful hierarchy of confidence in what will emerge given correctly tuned physics:

**High confidence** — These are direct consequences of the implemented mechanisms:
- *Sparse, distributed representations*: WTA + homeostatic threshold adaptation mathematically guarantee sparse coding.
- *Sequence memory*: STDP on sequential edges is the textbook mechanism.
- *Sleep consolidation*: SHY downscaling + replay is directly implemented.
- *Semantic clustering*: Embedding drift from co-firing is a continuous attractor.
- *Anti-perseveration in speech*: STP + AHP provide mechanistic guarantees.

**Moderate confidence** — These require sustained dynamics over longer timescales:
- *Compositional representations*: Abstractions forming from co-firing clusters could create hierarchical semantics, but whether they form richly enough is an empirical question.
- *Context-sensitive output*: Re-entrant feedback + neuromodulator gating should drive contextual variation in speech, but the fidelity depends on edge topology quality.
- *Working memory*: Energy trapped in recurrent loops should sustain activation, but loop stability is sensitive to leak rates and WTA parameters.

**Lower confidence** — These require complex emergent interactions:
- *Grammar-like sequential structure*: STDP edges from text ingestion encode local word-to-word transitions, but whether this scales to clause-level or sentence-level structure depends on the interaction of timescale hierarchy, re-entrant dynamics, and sleep consolidation in ways that are difficult to predict analytically.
- *Generalization to novel constructions*: Whether the system can produce word combinations it has never encountered depends on the quality of the attractor landscape in embedding space.

### 11.2 Removed Mechanisms and Architectural Decisions

Several mechanisms were implemented, tested, and deliberately removed during development — a record preserved in code comments that documents the system's evolutionary pressure:

- **Embedding repulsion** (explicit force-field separation of dissimilar neurons): Removed because competitive separation emerges naturally from LTD-driven embedding drift-apart. The explicit force was redundant and biologically unmotivated.

- **Reverberatory weight boosting** (per-tick strengthening of reciprocal edge pairs): Removed because it was redundant with STDP and re-entrant feedback, and created runaway positive feedback — reciprocal pairs grew to maximum weight and locked into self-sustaining attractors that prevented sleep and drove deep hyperpolarization.

- **Population-level serotonin gain control**: Removed because energy conservation (fixed spike budget distributed across edges) naturally limits population activity without requiring a separate gain mechanism.

- **Vesicle depletion as a separate edge-level mechanism**: Removed because leak, refractory periods, inhibition, and energy conservation already prevent runaway excitation. The Tsodyks-Markram STP at the neuron level (via `fire_count`) provides the relevant temporal dynamics.

These removals reflect a consistent design pressure: if the physics already produces the desired behavior, the explicit mechanism is redundant and should be eliminated. Every remaining mechanism earns its place by being necessary.

### 11.3 Comparison with Existing Approaches

rustBrain occupies a unique position in the landscape of neural simulation. It is not a neuroscience simulator (like NEURON or Brian2) aimed at reproducing electrophysiological data from specific brain regions. It is not an artificial neural network (like PyTorch models) aimed at task performance. It is, instead, an attempt to build a *cognitive system* from biological principles — a synthetic organism that learns, sleeps, forms memories, and speaks through physics alone.

The closest relatives are perhaps the large-scale cortical simulations of Izhikevich (2006) and Markram's Blue Brain Project (2015), but those projects focused on reproducing biological fidelity at the cellular level rather than pursuing emergent cognition. On the AI side, Numenta's Hierarchical Temporal Memory (HTM) shares the commitment to biological principles but diverges significantly in architecture.

### 11.4 Limitations and Future Work

1. **Scale**: At 5 million neurons and 500 million synapses, rustBrain is approximately 1,000× smaller than the human neocortex. Whether the dynamics that emerge at this scale are qualitatively similar to those at biological scale is unknown.

2. **Single-threaded physics**: The current implementation runs the physics loop on a single thread. Parallelizing the tick across cortical columns (each column is largely independent during the leak and fire phases) could improve throughput by an order of magnitude.

3. **Phonological representation**: The current system operates at the word/trigram level. A phonological layer (mapping words to articulatory motor plans) would more faithfully model the speech production pipeline described by Willett et al. (2023).

4. **Reinforcement learning**: Dopamine is currently modeled as RPE but is not yet used to modulate behavior selection. Closing the loop — using DA signals to bias future action selection — is necessary for goal-directed behavior.

5. **Evaluation methodology**: Standard NLP benchmarks are inappropriate for a system designed around emergence. Developing evaluation frameworks that can detect and quantify emergent linguistic structure is an open methodological challenge.

---

## 12. Conclusion

rustBrain represents a commitment to a simple but radical proposition: that the road to artificial intelligence runs through biology, and that getting the physics right — the membranes, the vesicles, the neuromodulators, the sleep cycles — is sufficient for cognition to emerge. Whether this bet pays off remains to be seen. What we have demonstrated is that such a system can be built at meaningful scale on commodity hardware, can self-organize through biologically grounded mechanisms, and can be analyzed through the same tools used to study real neural tissue.

The brain is not a computer running software. It is a physical system whose behavior arises from the interaction of simple parts under simple rules. If this paper contributes one idea, it is this: perhaps we should take that observation literally and build accordingly.

---

## References

1. Aboitiz F, García VR. The evolutionary origin of the language areas in the human brain. A neuroanatomical perspective. *Brain Res Brain Res Rev.* 1997 Dec;25(3):381–96. doi:10.1016/s0165-0173(97)00053-2. **PMID 9495565**

2. Bienenstock EL, Cooper LN, Munro PW. Theory for the development of neuron selectivity: orientation specificity and binocular interaction in visual cortex. *J Neurosci.* 1982 Jan;2(1):32–48.

3. Bullock L, Forseth KJ, Woolnough O, et al. Supplementary motor area in speech initiation. *iScience.* 2024 Dec 4;28(1):111531. doi:10.1016/j.isci.2024.111531. **PMID 39807169**

4. Chang EF, Raygor KP, Berger MS. Contemporary model of language organization: an overview for neurosurgeons. *J Neurosurg.* 2015 Feb;122(2):250–61. doi:10.3171/2014.10.JNS132647. **PMID 25423277**

5. Conner CR, Kadipasaoglu CM, Shouval HZ, et al. Network dynamics of Broca's area during word selection. *PLoS One.* 2019 Dec 20;14(12):e0225756. doi:10.1371/journal.pone.0225756. **PMID 31860640**

6. Dell GS. A spreading-activation theory of retrieval in sentence production. *Psychol Rev.* 1986;93(3):283–321.

7. Ferpozzi V, Fornia L, Montagna M, et al. Broca's Area as a Pre-articulatory Phonetic Encoder: Gating the Motor Program. *Front Hum Neurosci.* 2018 Feb 22;12:64. doi:10.3389/fnhum.2018.00064. **PMID 29520225**

8. Fitch WT, Martins MD. Hierarchical processing in music, language, and action: Lashley revisited. *Ann N Y Acad Sci.* 2014 May;1316(1):87–104. doi:10.1111/nyas.12406. **PMID 24697242**

9. Fujii M, Maesawa S, Ishiai S, et al. Neural Basis of Language: An Overview of An Evolving Model. *Neurol Med Chir (Tokyo).* 2016 Jul 15;56(7):379–86. doi:10.2176/nmc.ra.2016-0014. **PMID 27087195**

10. Hebb DO. *The Organization of Behavior.* New York: Wiley; 1949.

11. Hodgkin AL, Huxley AF. A quantitative description of membrane current and its application to conduction and excitation in nerve. *J Physiol.* 1952;117(4):500–544.

12. Lashley KS. The problem of serial order in behavior. In: Jeffress LA, ed. *Cerebral Mechanisms in Behavior.* New York: Wiley; 1951:112–136.

13. Levelt WJM. Producing spoken language: a blueprint of the speaker. In: Brown CM, Hagoort P, eds. *The Neurocognition of Language.* Oxford: Oxford University Press; 1999:83–122.

14. López-Barroso D, Catani M, Ripollés P, et al. Word learning is mediated by the left arcuate fasciculus. *Proc Natl Acad Sci USA.* 2013 Aug 6;110(32):13168–73. doi:10.1073/pnas.1301696110. **PMID 23884655**

15. McCulloch WS, Pitts W. A logical calculus of the ideas immanent in nervous activity. *Bull Math Biophys.* 1943;5(4):115–133.

16. Metzger SL, Littlejohn KT, Silva AB, et al. A high-performance neuroprosthesis for speech decoding and avatar control. *Nature.* 2023 Aug;620(7976):1037–1046. doi:10.1038/s41586-023-06443-4. **PMID 37612505**

17. Neef NE, Bütfering C, Anwander A, et al. Left posterior-dorsal area 44 couples with parietal areas to promote speech fluency, while right area 44 activity promotes the stopping of motor responses. *Neuroimage.* 2016 Nov 15;142:628–644. doi:10.1016/j.neuroimage.2016.08.030. **PMID 27542724**

18. Niedermeyer E. Frontal lobe functions and dysfunctions. *Clin Electroencephalogr.* 1998 Apr;29(2):79–90. doi:10.1177/155005949802900206. **PMID 9571295**

19. Oestreich LKL, Whitford TJ, Garrido MI. Prediction of Speech Sounds Is Facilitated by a Functional Fronto-Temporal Network. *Front Neural Circuits.* 2018 May 23;12:43. doi:10.3389/fncir.2018.00043. **PMID 29875638**

20. Rumelhart DE, Hinton GE, Williams RJ. Learning representations by back-propagating errors. *Nature.* 1986;323(6088):533–536.

21. Schultz W. A neural substrate of prediction and reward. *Science.* 1997;275(5306):1593–1599.

22. Tononi G, Cirelli C. Sleep and the price of plasticity: from synaptic and cellular homeostasis to memory consolidation and integration. *Neuron.* 2014 Jan 8;81(1):12–34.

23. Tsodyks MV, Markram H. The neural code between neocortical pyramidal neurons depends on neurotransmitter release probability. *Proc Natl Acad Sci USA.* 1997 Jan 21;94(2):719–723. **PMID 9012851**

24. Turrigiano GG. The self-tuning neuron: synaptic scaling of excitatory synapses. *Cell.* 2008;135(3):422–435.

25. Vaswani A, Shazeer N, Parmar N, et al. Attention is all you need. *Adv Neural Inf Process Syst.* 2017;30.

26. Willett FR, Kunz EM, Fan C, et al. A high-performance speech neuroprosthesis. *Nature.* 2023 Aug;620(7976):1031–1036. doi:10.1038/s41586-023-06377-x. **PMID 37612500**

27. Morales H. Current and Future Challenges of Functional MRI and Diffusion Tractography in the Surgical Setting. *Semin Ultrasound CT MR.* 2021 Oct;42(5):474–489. doi:10.1053/j.sult.2021.07.005. **PMID 34537116**

---

## Appendix A: Complete Parameter Table

### A.1 Equilibrium Free Parameters (True Degrees of Freedom)

| Parameter | Default | Unit | Biological basis |
|---|---|---|---|
| `target_firing_rate` | 0.07 | fraction | Cortical sparse coding (5–10%) |
| `noise_fraction` | 0.08 | ratio | Stochastic exploration relative to threshold |
| `input_ratio` | 4.8 | ratio | ~4–5× threshold for reliable activation |
| `ltp_ltd_ratio` | 5.0 | ratio | BCM theory (Bienenstock et al., 1982) |
| `target_mean_weight` | 0.12 | a.u. | Homeostatic weight setpoint |
| `base_half_life` | 69.0 | ticks | Cortical time-constant gradient (V1→PFC) |
| `reverb_fraction` | 0.06 | ratio | Working memory sustain strength |
| `neurogenesis_sigma` | 2.0 | σ | Statistical co-firing threshold (p < 0.05) |

### A.2 Fixed Biophysical Constants

| Constant | Value | Biological basis |
|---|---|---|
| `E_K` | −1.0 | K⁺ reversal potential (Nernst equation) |
| `AHP_TAU` | 0.003 | Ca²⁺-dependent K⁺ conductance |
| `FIRE_BUMP` | 10 | Ca²⁺ increment per spike |
| `HOMEO_SCALE` | 0.003 | Intrinsic plasticity rate |
| `INHIBITORY_RATIO` | 0.20 | Dale's Law: ~20% interneurons |
| `INHIBITORY_THRESHOLD_RATIO` | 0.80 | PV+/SST+ lower threshold (Nav1.1) |
| `STP_DEPRESSION_SCALE` | 0.002 | Tsodyks-Markram vesicle depletion |
| `STDP_WINDOW` | 40 ticks | ~40 ms temporal coincidence window |
| `REFRACTORY_TICKS` | 5 | Post-spike Na⁺ channel inactivation |
| `DIM` | 256 | Embedding dimensionality |
| `REGION_COUNT` | 4,096 | Cortical columns |

### A.3 Derived Parameters (Computed by Equilibrium Updater)

| Parameter | Derivation |
|---|---|
| `threshold_floor` | PID from `target_firing_rate` (Turrigiano 2008 asymmetric gain) |
| `noise_amp` | `threshold_floor × noise_fraction` (min: `MIN_NOISE_AMP`) |
| `input_strength` | `threshold_floor × input_ratio` |
| `ltp_rate` | Auto-calibrated from `ltp_ltd_ratio` × weight stationarity |
| `ltd_rate` | `ltp_rate / ltp_ltd_ratio` |
| `soma_leak_*` | `exp(−ln2 / (base_half_life × level_mult))` |
| `reverb_boost` | `mean_weight × reverb_fraction` |
| `neurogenesis_cofire_frac` | `firing_rate + neurogenesis_sigma × σ(firing_rate)` |
| `abstraction_soma_w` | `mean_weight × abstraction_w_ratio` |
| `sleep_prune_threshold` | `target_mean_weight × 0.04` |

### A.4 Speech Production Constants

| Constant | Value | Biological basis |
|---|---|---|
| `EFFERENCE_ATTEN` | 0.40 | ~6 dB self-generated signal suppression (Oestreich et al., 2018) |
| `EFFERENCE_DEND` | 0.15 | Predictive dendritic priming (corollary discharge) |
| `CASCADE_SAFETY_CEILING` | 512 ticks | Pathology guard for runaway cascades; normal termination is energy-based |

### A.5 Sleep Consolidation Parameters

| Constant | Value | Biological basis |
|---|---|---|
| `SLEEP_SHY_SCALE` | 0.98 | 2% per cycle (Tononi & Cirelli: 18–20% per night) |
| `SLEEP_PRUNE_THRESHOLD` | 0.005 | Noise-floor edge elimination |
| `SLEEP_UP_STATE_TICKS` | 8 | Compressed hippocampal replay (~100 ms) |
| `SLEEP_DOWN_STATE_TICKS` | 12 | Silent phase (~200 ms, NREM slow oscillation) |
| `SLEEP_PRESSURE_THRESHOLD` | 50.0 | Accumulated synaptic load (~500–1000 sentences) |
| `SLEEP_PRESSURE_PER_LTP` | 0.002 | Per weight-increase event |
| `SLEEP_PRESSURE_PER_EDGE` | 0.01 | Per novel edge creation |
| `REPLAY_CAP` | 10,000 | Maximum sequences in replay buffer |

---

*Correspondence: S. Akello*
*Software and documentation available at: https://github.com/[repository]*
