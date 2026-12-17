# Biomimetic Sources

This note records the biological literature being used to constrain rustBrain toward emergent cognition through local dynamics, homeostasis, replay, and plasticity rather than explicit cognitive modules.

## Principles

- Stable cognition needs homeostatic feedback, not manual rescue logic.
- Temporal structure should emerge from recurrent dynamics, asymmetric plasticity, and replay.
- Offline consolidation should renormalize and reactivate learned structure rather than hardcode symbolic memory objects.
- Sequence and relational structure can be carried by overlapping representations and recurrence; they do not require a dedicated episode node per experience.

## Sources

1. Turrigiano GG, Nelson SB. Homeostatic plasticity in the developing nervous system. Nature Reviews Neuroscience. 2004;5(2):97-107.
   URL: https://pubmed.ncbi.nlm.nih.gov/14735113/
   DOI: https://doi.org/10.1038/nrn1327
   Relevance: firing rates should be stabilized by homeostatic feedback rather than by external heuristics or hard caps.

2. Turrigiano G. Homeostatic synaptic plasticity: local and global mechanisms for stabilizing neuronal function. Cold Spring Harbor Perspectives in Biology. 2012;4(1):a005736.
   URL: https://pmc.ncbi.nlm.nih.gov/articles/PMC3249629/
   DOI: https://doi.org/10.1101/cshperspect.a005736
   Relevance: stability should come from local and global synaptic scaling mechanisms, not bespoke behavioral control rules.

3. Bi GQ, Poo MM. Synaptic modifications in cultured hippocampal neurons: dependence on spike timing, synaptic strength, and postsynaptic cell type. Journal of Neuroscience. 1998;18(24):10464-10472.
   URL: https://pubmed.ncbi.nlm.nih.gov/9852584/
   DOI: https://doi.org/10.1523/JNEUROSCI.18-24-10464.1998
   Relevance: temporal association learning should be driven by spike timing rather than explicit sequence rules.

4. Tononi G, Cirelli C. Sleep and the price of plasticity: from synaptic and cellular homeostasis to memory consolidation and integration. Neuron. 2014;81(1):12-34.
   URL: https://pubmed.ncbi.nlm.nih.gov/24411729/
   DOI: https://doi.org/10.1016/j.neuron.2013.12.025
   Relevance: sleep should renormalize synaptic load and support consolidation through offline activity, not through symbolic maintenance logic.

5. Foster DJ. Replay comes of age. Annual Review of Neuroscience. 2017;40:581-602.
   URL: https://www.annualreviews.org/content/journals/10.1146/annurev-neuro-072116-031538
   DOI: https://doi.org/10.1146/annurev-neuro-072116-031538
   Relevance: replay is not mere recency playback; it reflects learned structure, can generate novel trajectories, and is better modeled as recurrent dynamics than as explicit episode records.

6. Buzsaki G. Hippocampal sharp wave-ripple: a cognitive biomarker for episodic memory and planning. Hippocampus. 2015;25(10):1073-1188.
   URL: https://pubmed.ncbi.nlm.nih.gov/26135716/
   DOI: https://doi.org/10.1002/hipo.22488
   Relevance: offline and awake replay-like events are central to planning and episodic computation; this supports preserving replay physics rather than manufacturing a separate symbolic episode layer.

7. Schapiro AC, Turk-Browne NB, Botvinick MM, Norman KA. Complementary learning systems within the hippocampus: a neural network modelling approach to reconciling episodic memory with statistical learning. Philosophical Transactions of the Royal Society B. 2017;372(1711):20160049.
   URL: https://royalsocietypublishing.org/doi/10.1098/rstb.2016.0049
   DOI: https://doi.org/10.1098/rstb.2016.0049
   Relevance: regularities and transitive structure can emerge from overlapping representations plus recurrence, especially CA1-like dynamics, without requiring a hand-built episode object for every sequence.

8. Beggs JM, Plenz D. The criticality hypothesis: how local cortical networks might optimize information processing. Philosophical Transactions of the Royal Society A. 2008;366(1864):329-343.
   URL: https://pubmed.ncbi.nlm.nih.gov/17673410/
   DOI: https://doi.org/10.1098/rsta.2007.2092
   Relevance: the network should be nudged toward self-organized near-critical dynamics instead of being overconstrained by explicit control heuristics.

9. Neske GT. The Slow Oscillation in Cortical and Thalamic Networks: Mechanisms and Functions. Frontiers in Neural Circuits. 2016;9:88.
   URL: https://pubmed.ncbi.nlm.nih.gov/26834569/
   DOI: https://doi.org/10.3389/fncir.2015.00088
   Relevance: NREM up/down states are network-state transitions whose initiation and termination depend on circuit dynamics and excitability, which argues against assigning each replay phase a fixed per-sequence duration.

## Design Consequences In This Pass

- Explicit sentence-level episode construction was removed from text ingest and speech feedback.
- Sequence structure is now left to recurrent word-word connectivity, STDP, spontaneous activity, and replay.
- This is more consistent with replay and complementary-learning-systems literature than creating one synthetic episode node per sentence.
- Sleep down states now pull membranes toward the existing potassium floor instead of hard-resetting soma and dendrite to zero, keeping offline suppression closer to biological hyperpolarization than to a perfect state erase.
- Sleep replay phases no longer consume fixed up/down tick budgets; each phase now ends when replay-driven spiking or hyperpolarized quiescence actually does, which better matches slow-oscillation state transitions.