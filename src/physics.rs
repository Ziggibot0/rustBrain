// ── Physics engine ───────────────────────────────────────────────────

use std::collections::{HashSet, VecDeque};

use crate::arena::*;
use crate::config::*;
use crate::constants::*;
use crate::types::*;
use crate::util::*;
// ══════════════════════════════════════════════════════════════════════
// EQUILIBRIUM UPDATER — replaces hand-tuned heuristics with physics
// ══════════════════════════════════════════════════════════════════════
//
// Runs every ~100 ticks. Reads actual system state (firing rate, mean
// weight, etc.) and computes derived parameters. The system seeks its
// own operating point from a handful of true free parameters.
//
// This is the "invisible hand" that replaces 12 band-aid constants with
// physics-driven self-organization.

/// Compute derived parameters from current system state.
/// Writes directly into `cfg()` atomics so tick() picks them up immediately.
pub(crate) unsafe fn equilibrium_update(
    node_ptr: *mut Node, node_count: usize,
    edge_ptr: *mut Edge,
    tick_n: u32, eq: &mut EquilibriumState,
) {
    if node_count < 100 { return; } // too few nodes for meaningful statistics

    // ── Sample population firing rate + mean weight ──────────────────
    let sample_size = node_count.min(5_000);
    let step = if node_count <= sample_size { 1 } else { node_count / sample_size };
    let mut recently_fired: usize = 0;
    let mut sampled: usize = 0;
    let mut sum_w_abs: f64 = 0.0;
    let mut sum_w_signed: f64 = 0.0;
    let mut edge_count_total: usize = 0;

    let mut i = 0;
    while i < node_count {
        let n = &*node_ptr.add(i);
        sampled += 1;
        if n.last_spike > 0 && tick_n.saturating_sub(n.last_spike) < 100 {
            recently_fired += 1;
        }
        let ec = n.edge_count as usize;
        let off = n.edge_offset as usize;
        for ei in 0..ec {
            let w = (*edge_ptr.add(off + ei)).weight;
            sum_w_abs += w.abs() as f64;
            sum_w_signed += w as f64;
            edge_count_total += 1;
        }
        i += step;
    }

    let current_rate = if sampled > 0 { recently_fired as f32 / sampled as f32 } else { 0.0 };
    let current_mean_w = if edge_count_total > 0 { (sum_w_abs / edge_count_total as f64) as f32 } else { 0.1 };
    let current_signed_w = if edge_count_total > 0 { (sum_w_signed / edge_count_total as f64) as f32 } else { 0.1 };

    // Exponential moving average — asymmetric α for firing rate.
    // Upward spikes use α = 0.02 (~50-update window) so a single burst
    // can't dominate the estimate. Downward drift uses α = 0.1 so
    // silence is detected promptly and recovery kicks in.
    let fr_alpha = if current_rate > eq.smoothed_firing_rate { 0.02 } else { 0.1 };
    eq.smoothed_firing_rate += (current_rate - eq.smoothed_firing_rate) * fr_alpha;
    eq.smoothed_mean_weight += (current_mean_w - eq.smoothed_mean_weight) * 0.1;
    eq.smoothed_signed_weight += (current_signed_w - eq.smoothed_signed_weight) * 0.1;

    let c = cfg();

    // ── 1. Firing rate → threshold_floor (proportional controller) ───
    // If rate too high → raise threshold. If too low → lower it.
    // Asymmetric gain: upward adjustments use a smaller gain (0.05) to
    // prevent transient bursts (e.g. chat input) from slamming the
    // threshold so high the network can't recover. Downward adjustments
    // use a moderate gain (0.3) so a silent network recovers within
    // seconds. This mirrors biological homeostatic plasticity where
    // intrinsic excitability scales down slowly but recovers faster
    // (Turrigiano 2008 — synaptic scaling asymmetry).
    let rate_error = eq.smoothed_firing_rate - c.target_firing_rate();
    let old_floor = c.threshold_floor();
    let gain = if rate_error > 0.0 { 0.05 } else { 0.3 };
    // Minimum floor scales with network density: denser networks need
    // higher thresholds or noise alone can seed cascades. The per-neuron
    // sqrt(edge_count) scaling in tick() handles individual variation;
    // this prevents the equilibrium updater from undermining it.
    let mean_ec = if sampled > 0 { edge_count_total as f32 / sampled as f32 } else { 1.0 };
    af32_store(&c.mean_ec, mean_ec);
    let density_floor = 0.05 * mean_ec.sqrt();
    let new_floor = (old_floor + rate_error * gain).clamp(density_floor.max(0.05), 1.0);
    af32_store(&c.threshold_floor, new_floor);

    // ── 2. Noise & input scale with threshold (ratios, not absolutes) ─
    // Noise has a floor: cortex ALWAYS has intrinsic activity (minis, channel
    // noise) regardless of threshold state. This prevents brain death when idle.
    af32_store(&c.noise_amp, (new_floor * c.noise_fraction()).max(crate::constants::MIN_NOISE_AMP));
    af32_store(&c.input_strength, new_floor * c.input_ratio());

    // ── 3. STDP rate calibration for weight stationarity ─────────────
    // Uses SIGNED mean weight — the actual E/I balance the network feels.
    // If signed weight drifts below target → strengthen LTP (boost ratio).
    // If above target → ease off. This is the true negative feedback loop.
    let signed_error = eq.smoothed_signed_weight - c.target_mean_weight();

    // Dynamic ltp_ltd_ratio: self-correcting via relative error.
    // Gain is implicit: error / target gives a dimensionless fraction.
    // At half the target weight → relative error = -0.5 → ratio_adj = 1.5
    // At double the target     → relative error = +1.0 → ratio_adj clamped to 0.5
    // No manual gain knob — the target itself is the reference scale.
    let base_ratio = c.ltp_ltd_ratio();
    let target_w = c.target_mean_weight().max(0.01); // avoid div-by-zero
    let relative_error = signed_error / target_w;
    let ratio_adj = (1.0 - relative_error).clamp(0.5, 2.5);
    let effective_ratio = (base_ratio * ratio_adj).clamp(2.0, 30.0);

    // LTP rate adjusts from magnitude error — relative, like the ratio.
    // Weights at half the target → relative mag error = -0.5 → ltp_adj = 1.5× base
    // Weights at double target   → relative mag error = +1.0 → ltp_adj clamped to 0.2× base
    let mag_error = eq.smoothed_mean_weight - c.target_mean_weight();
    let relative_mag_error = mag_error / target_w;
    let base_ltp = 0.015_f32;
    let ltp_adj = base_ltp * (1.0 - relative_mag_error).clamp(0.2, 3.0);
    let new_ltp = ltp_adj.clamp(0.001, 0.1);
    let new_ltd = (new_ltp / effective_ratio).clamp(0.0005, 0.05);
    af32_store(&c.ltp_rate, new_ltp);
    af32_store(&c.ltd_rate, new_ltd);

    // ── 4. Soma leak hierarchy from base_half_life ───────────────────
    // leak = exp(-ln2 / half_life)
    let bhl = c.base_half_life();
    let leak_from_hl = |hl: f32| -> f32 { (-0.693147 / hl).exp() };
    af32_store(&c.soma_leak_trigram,     leak_from_hl(bhl));
    af32_store(&c.soma_leak_word,        leak_from_hl(bhl * WORD_HL_MULT));
    af32_store(&c.soma_leak_episode,     leak_from_hl(bhl * EPISODE_HL_MULT));
    af32_store(&c.soma_leak_abstraction, leak_from_hl(bhl * ABSTRACT_HL_MULT));

    // ── 5. Reverb boost tracks mean weight ───────────────────────────
    let new_reverb = (eq.smoothed_mean_weight * c.reverb_fraction()).clamp(0.0, 0.05);
    af32_store(&c.reverb_boost, new_reverb);

    // ── 6. Neurogenesis cofire_frac from firing statistics ────────────
    // Expected co-firing by chance = firing_rate (binomial mean).
    // Threshold = mean + N×σ so only statistically significant clusters
    // trigger neurogenesis.
    let p = eq.smoothed_firing_rate.max(0.01);
    let avg_col = (node_count / REGION_COUNT).max(10) as f32;
    let sigma = (p * (1.0 - p) / avg_col).sqrt();
    let stat_threshold = (p + c.neurogenesis_sigma() * sigma).clamp(0.05, 0.50);
    af32_store(&c.neurogenesis_cofire_frac, stat_threshold);

    // ── 7. Abstraction wiring weights track network norms ────────────
    let mw = eq.smoothed_mean_weight.max(0.01);
    af32_store(&c.abstraction_soma_w, (mw * c.abstraction_w_ratio()).clamp(0.01, 0.5));
    af32_store(&c.abstraction_dend_w, (mw * c.abstraction_d_ratio()).clamp(0.01, 0.5));

    // ── 8. Sleep prune threshold as derived relationship ─────────────
    af32_store(&c.sleep_prune_threshold, c.target_mean_weight() * 0.04);
}

// ── Abstraction neurogenesis ─────────────────────────────────────────

pub(crate) unsafe fn maybe_neurogenesis(
    arena: &mut Arena, active: &mut HashSet<usize>, tick_n: u32,
) {
    let node_ptr = arena.node_ptr();
    let count = arena.count;

    let mut cofiring: Vec<usize> = Vec::new();
    for region in 0..REGION_COUNT {
        let column = &arena.region_index[region];
        if column.len() < cfg().neurogenesis_min_cofire() { continue; }

        cofiring.clear();
        for &ni in column {
            if ni >= count { continue; }
            let n = &*node_ptr.add(ni);
            if n.last_spike > 0
                && tick_n.saturating_sub(n.last_spike) < cfg().stdp_window()
                && active.contains(&ni)
                && (n.text_len > 0 || n.modality == MOD_TEXT)
                // ↑ allow text abstractions (text_len==0, MOD_TEXT) to
                //   participate in co-firing → recursive abstraction
            {
                cofiring.push(ni);
            }
        }

        let threshold = (column.len() as f32 * cfg().neurogenesis_cofire_frac()) as usize;
        if cofiring.len() < cfg().neurogenesis_min_cofire().max(threshold) { continue; }

        let mut centroid = [0.0f32; DIM];
        for &ci in &cofiring {
            let n = &*node_ptr.add(ci);
            for d in 0..DIM { centroid[d] += n.pos[d]; }
        }
        let n_co = cofiring.len() as f32;
        for d in 0..DIM { centroid[d] /= n_co; }
        let norm: f32 = centroid.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm > 1e-9 { for x in centroid.iter_mut() { *x /= norm; } }

        let mut already_exists = false;
        for &ni in column {
            if ni >= count { continue; }
            let n = &*node_ptr.add(ni);
            if n.text_len == 0 && cosine(&n.pos, &centroid) > 0.85 {
                already_exists = true;
                break;
            }
        }
        if already_exists { continue; }

        if arena.count >= NODE_CAP { return; }
        let abs_key = hash64(&centroid[..8].iter()
            .flat_map(|f| f.to_le_bytes())
            .collect::<Vec<u8>>()) ^ (tick_n as u64);
        let abs_idx = arena.alloc(centroid, "", abs_key, MOD_TEXT);

        (*arena.node_ptr().add(abs_idx)).sign = 1;

        let node_ptr2 = arena.node_ptr();
        let count2 = arena.count;
        for &ci in &cofiring {
            add_edge(node_ptr2, count2, &mut arena.edges, abs_idx, ci, cfg().abstraction_soma_w(), 0);
            add_edge(node_ptr2, count2, &mut arena.edges, ci, abs_idx, cfg().abstraction_dend_w(), 1);
        }

        (*arena.node_ptr().add(abs_idx)).soma = cfg().input_strength() * 0.2;
        active.insert(abs_idx);
    }
}

// ══════════════════════════════════════════════════════════════════════
// THE TICK — this is the entire physics engine.
// ══════════════════════════════════════════════════════════════════════

pub(crate) unsafe fn tick(
    node_ptr: *mut Node, node_count: usize,
    edge_ptr: *mut Edge,
    edges: &mut EdgeArena,
    active: &mut HashSet<usize>,
    tick_n: u32, neuro: &mut Neuromodulators,
    region_index: &[Vec<usize>],
    buf_remove: &mut Vec<usize>, buf_fired: &mut Vec<usize>,
    buf_wake: &mut Vec<usize>,
    stats: &mut TickStats,
) {
    *stats = TickStats::default();
    
    // ── Phase 0: Spontaneous mEPSPs (baseline cortical activity) ─────
    // Real cortex NEVER goes silent. Spontaneous firing (~1-10 Hz resting
    // rate) arises from intrinsic channel noise, spontaneous vesicle
    // release (minis), and baseline thalamic input. This provides the
    // stochastic exploration that prevents brain death between inputs.
    // Previously this was a rescue mechanism gated by active.is_empty(),
    // which is not biological — spontaneous activity runs continuously.
    //
    // ACh SUPPRESSES spontaneous activity: muscarinic M2 receptors on
    // presynaptic terminals reduce spontaneous vesicle release. High ACh
    // (attention) = less noise, sharper signal. Low ACh (idle/sleep) =
    // more noise, mind wandering, replay-friendly dynamics.
    {
        let ach_suppression = 1.0 / (1.0 + neuro.acetylcholine);
        let spont_n = ((node_count as f32) * cfg().spontaneous_rate() * ach_suppression) as usize;
        let eps = cfg().active_epsilon();
        let base_kick = cfg().noise_amp() * ach_suppression;
        for _ in 0..spont_n {
            let i = rand_usize(node_count);
            let n = &mut *node_ptr.add(i);
            // Spontaneous release can occur even during refractory period
            // (mEPSPs bypass Na+ channel state), but won't cause insertion
            // into active set if neuron isn't near threshold
            n.soma += rand_f32() * base_kick;
            if n.soma > eps && n.refractory == 0 {
                active.insert(i);
            }
        }
    }
    
    // ── Phase 1: Leak, noise, homeostatic threshold relaxation ───────
    buf_remove.clear();
    let ahp_tau = cfg().ahp_tau();
    let evict_eps = cfg().active_epsilon();
    for &i in active.iter() {
        if i >= node_count { buf_remove.push(i); continue; }
        let n = &mut *node_ptr.add(i);
        let leak = soma_leak_for(n);

        // ── Passive leak (always — K⁺ leak channels are voltage-independent)
        n.soma *= leak;
        n.dendrite *= cfg().dendrite_leak();

        // ── After-hyperpolarization (AHP) ────────────────────────────
        // Conductance-based Ca²⁺-dependent K⁺ current:
        //   I_AHP = g_AHP × (V_m − E_K)
        //   g_AHP = x/(1+x) where x = [Ca²⁺] × τ  (fire_count × ahp_tau)
        //
        // This is the correct Hodgkin-Huxley formulation:
        //   - Current is proportional to the driving force (V_m − E_K)
        //   - When depolarized: strong outward K⁺ current (hyperpolarizing)
        //   - Near E_K: driving force → 0, current → 0 (natural floor)
        //   - Neuron CANNOT hyperpolarize below E_K (− 1.0)
        //   - Conductance ↑ with intracellular Ca²⁺ (fire_count)
        //
        // Combined effect: recently-fired neurons are driven toward E_K;
        // as [Ca²⁺] clears (fire_count decays 1/tick), conductance fades
        // and the neuron returns to resting potential (~0).
        let x_ahp = n.fire_count as f32 * ahp_tau;
        let g_ahp = x_ahp / (1.0 + x_ahp);
        n.soma -= g_ahp * (n.soma - E_K).max(0.0);

        // ── Ca²⁺ clearance (always — SERCA/PMCA pumps are constitutive)
        n.fire_count = n.fire_count.saturating_sub(1);

        if n.refractory > 0 {
            n.refractory -= 1;
            // Na⁺ channels inactivated: no noise, no firing.
            // K⁺ leak, AHP, and Ca²⁺ clearance continue (applied above).
        } else {
            // ACh suppresses intrinsic noise: muscarinic M1 receptors
            // reduce K⁺ leak conductance and dampen stochastic channel
            // openings. High ACh = focused = less noise. Low ACh = more
            // noise = mind wandering / default mode network activity.
            n.soma += (rand_f32() - 0.5) * cfg().noise_amp() / (1.0 + neuro.acetylcholine);
        }

        // ── Eviction: neuron at resting potential ─────────────────────
        // One-sided: only soma matters (dendrite can't cause firing).
        // Neurons below epsilon are at or below rest — they can't fire
        // and are just passively recovering. Release them.
        // Spike propagation re-inserts via buf_wake if input arrives.
        // Full state reset: soma/dendrite to resting, fire_count cleared
        // (Ca²⁺ would have been pumped out during inactivity).
        if n.soma < evict_eps {
            n.soma = 0.0;
            n.dendrite = 0.0;
            n.fire_count = 0;
            buf_remove.push(i);
            stats.evictions += 1;
        }
    }
    for i in &*buf_remove { active.remove(i); }

    // ── Phase 2: Fire → propagate (with E/I sign + compartments) → LTD
    buf_fired.clear();
    buf_wake.clear();

    for &i in active.iter() {
        if i >= node_count { continue; }
        let n = &*node_ptr.add(i);
        if n.refractory > 0 { continue; }

        let x = n.fire_count as f32 * cfg().homeo_scale();
        // Intrinsic plasticity: neurons with more synapses need higher
        // thresholds because they receive more background bombardment.
        // sqrt(edge_count) scales with the standard deviation of summed
        // synaptic noise (central limit theorem). Normalize to the actual
        // network mean edge count so scaling adapts to true connectivity.
        let connectivity_scale = ((n.edge_count as f32).max(1.0) / cfg().mean_ec()).sqrt();
        let adapted = cfg().threshold_floor() * connectivity_scale + x / (1.0 + x);
        // Inhibitory interneurons (PV+/SST+) have intrinsically lower spike
        // thresholds due to Nav1.1 channel expression and higher input resistance.
        // They fire faster and more reliably than pyramidal cells.
        let effective_threshold = adapted * (if n.sign < 0 { INHIBITORY_THRESHOLD_RATIO } else { 1.0 });
        let primed = n.dendrite.max(0.0) * cfg().predict_bonus();
        if n.soma < effective_threshold - primed { continue; }

        // ── FIRE ─────────────────────────────────────────────────────
        buf_fired.push(i);
        stats.fired += 1;
        let n = &mut *node_ptr.add(i);

        n.last_spike = tick_n;
        // Save pre-fire dendrite for prediction check in Phase 2b.
        // "Was this spike predicted by dendritic priming?" requires the
        // pre-fire state, not the post-reset zero.
        n.pre_dendrite = n.dendrite;

        // ── Conservation of energy ───────────────────────────────────
        // The spike is an all-or-nothing event (like a real action potential).
        // Pre-fire soma decides WHETHER to fire, not how much energy the
        // spike carries. ATP powers a fixed-amplitude spike; the budget is
        // distributed proportionally across outgoing edges weighted by
        // synaptic strength. Budget is high enough that ~3-5 convergent
        // inputs can push a target past threshold (biological: ~20-50
        // EPSPs needed, but we have fewer edges per node than biology).
        // ── STP: Tsodyks-Markram vesicle depletion ─────────────
        // fire_count is our Ca²⁺ proxy. High Ca²⁺ ⇒ depleted vesicles
        // ⇒ weaker release. release = 1/(1 + fire_count × scale).
        let stp_x = n.fire_count as f32 * cfg().stp_depression_scale();
        let spike_energy: f32 = 3.0 / (1.0 + stp_x);
        n.soma = -0.5;
        n.dendrite = 0.0;
        n.refractory = cfg().refractory_ticks() as u8;
        n.fire_count = n.fire_count.saturating_add(cfg().fire_bump());

        let sign = n.sign as f32;
        let ec = n.edge_count as usize;
        let off = n.edge_offset as usize;

        // First pass: sum outgoing weight magnitudes for normalization
        let mut total_w: f32 = 0.0;
        for ei in 0..ec {
            let e = &*edge_ptr.add(off + ei);
            let ti = edge_idx(e.target);
            if ti >= node_count { continue; }
            total_w += e.weight.abs();
        }
        // Scale factor: total outgoing energy = spike_energy.
        // Each target receives its share proportional to edge weight.
        let scale = if total_w > 1e-9 {
            spike_energy / total_w
        } else { 0.0 };

        // Second pass: propagate with energy-conserving scale
        for ei in 0..ec {
            let e = &*edge_ptr.add(off + ei);
            let ti = edge_idx(e.target);
            let comp = edge_compartment(e.target);
            let w = e.weight * sign * scale;
            if ti >= node_count { continue; }

            stats.propagation_events += 1;
            stats.propagation_energy += w.abs() as f64;

            let target = &mut *node_ptr.add(ti);
            if comp == 0 {
                target.soma += w;
            } else {
                target.dendrite += w;
            }

            // Only wake depolarized targets (soma above resting potential).
            // Inhibitory input pushing soma negative doesn't need tracking
            // — the node can't fire and the charge is remembered in the
            // Node struct for whenever an excitatory spike arrives.
            if comp == 0 && target.soma >= cfg().active_epsilon() {
                buf_wake.push(ti);
                stats.wakeups += 1;
            }

            // LTD: anticausal (post before pre) → weaken.
            // Scale per-event LTD by 1/edge_count — each synapse gets a
            // proportional share of the depression budget. Without this,
            // high-connectivity nodes apply LTD across all ~90 edges per
            // spike while LTP only samples 32 peers, causing systematic
            // weight drift toward negative.
            let ltd_scale = 1.0 / (ec as f32).max(1.0);
            let target_spike = (*node_ptr.add(ti)).last_spike;
            if target_spike > 0 {
                let dt = tick_n.saturating_sub(target_spike);
                if dt > 0 && dt < cfg().stdp_window() {
                    // NE asymmetry: novelty boosts LTP strongly but LTD
                    // only mildly. During surprise, new causal patterns need
                    // encoding (LTP) more than anti-causal pruning (LTD).
                    // β-adrenergic effect on LTD is ~30% of LTP effect.
                    (*edge_ptr.add(off + ei)).weight =
                        ((*edge_ptr.add(off + ei)).weight
                         - cfg().ltd_rate() * ltd_scale * (1.0 + neuro.norepinephrine * 0.3))
                        .clamp(-cfg().weight_cap(), cfg().weight_cap());
                    stats.ltd_events += 1;

                    // Embedding drift-apart: LTD separating anti-causal pairs.
                    // Gated on waking — cortical tuning curves are stable during
                    // NREM; only synaptic weights change during sleep replay.
                    if !neuro.is_sleeping {
                        let drift = cfg().embed_drift() * 0.5;
                        for d in 0..DIM {
                            let diff = (*node_ptr.add(ti)).pos[d] - (*node_ptr.add(i)).pos[d];
                            (*node_ptr.add(i)).pos[d] -= diff * drift;
                            (*node_ptr.add(ti)).pos[d] += diff * drift;
                        }
                    }
                }
            }

        }
    }

    // ── WTA: Columnar lateral inhibition (basket cell model) ──────────
    // Each fired neuron inhibits competitors in its column, creating
    // winner-take-all competition between representations. Only
    // excitatory neurons participate (inhibitory interneurons are the
    // mechanism, not the targets of WTA).
    let wta_str = cfg().wta_inhibition();
    let wta_max = cfg().wta_max_targets();
    if wta_str > 0.0 && wta_max > 0 {
        for &fi in buf_fired.iter() {
            if fi >= node_count { continue; }
            let fnode = &*node_ptr.add(fi);
            if fnode.sign < 0 { continue; }              // only excitatory fires inhibit
            let col = fnode.region as usize % REGION_COUNT;
            let column = &region_index[col];
            if column.is_empty() { continue; }
            // Randomize iteration start to prevent positional bias —
            // without this, neurons earlier in the column array are
            // always suppressed first, giving later-allocated neurons
            // a persistent survival advantage. Real basket cell
            // inhibition is distance/weight-dependent, not order-dependent.
            let start = rand_usize(column.len());
            let mut suppressed = 0usize;
            for j in 0..column.len() {
                let ci = column[(start + j) % column.len()];
                if ci == fi || ci >= node_count { continue; }
                let cn = &mut *node_ptr.add(ci);
                if cn.sign < 0 { continue; }              // don't suppress interneurons
                if cn.soma <= 0.0 { continue; }           // only active competitors
                cn.soma = (cn.soma - wta_str).max(-0.5);
                suppressed += 1;
                stats.wta_suppressions += 1;
                if suppressed >= wta_max { break; }
            }
        }
    }

    for &i in &*buf_wake { active.insert(i); }

    // ── Phase 2b: Population-level neuromodulation ────────────────────
    // During sleep, brainstem nuclei (LC, VTA) are quiescent — no
    // prediction-driven NE/DA generation. decay() handles the NREM
    // neurochemistry trajectory (NE→0, DA→tonic floor).
    if !neuro.is_sleeping {
        let mut predicted: u32 = 0;
        let mut surprised: u32 = 0;
        for &fi in buf_fired.iter() {
            if fi >= node_count { continue; }
            let n = &*node_ptr.add(fi);
            if n.pre_dendrite > cfg().predict_threshold() {
                predicted += 1;
            } else {
                surprised += 1;
            }
        }
        let total = predicted + surprised;
        if total > 0 {
            let current_pred_rate = predicted as f32 / total as f32;
            let ne_target = surprised as f32 / total as f32;
            // DA encodes reward prediction error (RPE), not absolute
            // prediction rate. Real VTA neurons fire when outcomes are
            // BETTER than expected (Schultz 1997), pause when WORSE.
            // TD error: RPE = current - expected.
            // Positive RPE (predicting better than usual) → DA burst.
            // Negative RPE (predicting worse) → DA dip below baseline.
            // The smoothed rate is the brain's running expectation.
            let rpe = current_pred_rate - neuro.expected_prediction_rate;
            let da_target = (0.5 + rpe * 0.5).clamp(0.0, 1.0);
            neuro.expected_prediction_rate +=
                (current_pred_rate - neuro.expected_prediction_rate) * 0.02;
            neuro.dopamine += (da_target - neuro.dopamine) * (1.0 - DA_DECAY);
            neuro.norepinephrine += (ne_target - neuro.norepinephrine) * (1.0 - NE_DECAY);
        }
    }

    // ── Phase 3: STDP LTP — region-local co-firing strengthens edges ─
    buf_wake.clear();
    buf_wake.extend(active.iter().copied());

    for &si in buf_fired.iter().take(cfg().ltp_fired_cap()) {
        if si >= node_count { continue; }
        let si_node = &*node_ptr.add(si);
        let si_pos = si_node.pos;
        let si_region = si_node.region as usize % REGION_COUNT;
        let si_mod = si_node.modality;

        let column = &region_index[si_region];
        let sample_from: &[usize] = if column.len() >= 8 { column } else { &buf_wake };

        let (offset, len) = if sample_from.len() > cfg().ltp_sample_cap() {
            (rand_usize(sample_from.len() - cfg().ltp_sample_cap()), cfg().ltp_sample_cap())
        } else {
            (0, sample_from.len())
        };

        for &other in &sample_from[offset..offset + len] {
            if other == si || other >= node_count { continue; }
            let on = &*node_ptr.add(other);
            if on.last_spike == 0 { continue; }
            let dt = tick_n.saturating_sub(on.last_spike);
            if dt == 0 || dt >= cfg().stdp_window() { continue; }

            let other_mod = on.modality;
            let cross_modal = (cfg().enable_audio() || cfg().enable_video())
                && si_mod != other_mod
                && si_mod != MOD_EPISODE && other_mod != MOD_EPISODE;

            // Cross-modal co-firing: temporal Hebbian binding across senses.
            // Only active when multimedia modalities are enabled.
            if cross_modal {
                let dw = cfg().ltp_rate() * 0.5 * (1.0 + neuro.norepinephrine);
                stats.ltp_events += 1;
                if add_edge(node_ptr, node_count, edges, other, si, dw, 0) { stats.new_edges += 1; }
            } else {
                // Same-modality: use cosine similarity as before
                let sim = cosine(&(*node_ptr.add(other)).pos, &si_pos);
                if sim > cfg().sim_threshold() {
                    // Three-factor STDP: pre-post correlation × neuromodulatory gate.
                    // NE (novelty/salience) is the sole learning rate gate.
                    // DA is NOT included here — in this model DA tracks prediction
                    // correctness, and high prediction accuracy should NOT boost
                    // learning (nothing new to encode). DA's role is reinforcement
                    // (future work), not Hebbian plasticity gating.
                    let dw = cfg().ltp_rate() * sim * (1.0 + neuro.norepinephrine);
                    stats.ltp_events += 1;
                    if add_edge(node_ptr, node_count, edges, other, si, dw, 0) { stats.new_edges += 1; }

                    // Embedding drift: co-firing pulls positions together.
                    // Symmetric: both neurons move equally (same rate as LTD
                    // drift-apart). Gated on waking — cortical tuning curves
                    // are stable during NREM sleep.
                    if !neuro.is_sleeping {
                        let drift = cfg().embed_drift() * 0.5;
                        for d in 0..DIM {
                            let diff = (*node_ptr.add(other)).pos[d] - (*node_ptr.add(si)).pos[d];
                            (*node_ptr.add(si)).pos[d] += diff * drift;
                            (*node_ptr.add(other)).pos[d] -= diff * drift;
                        }
                    }
                }
            }
        }
    }

    // Phase 3a-ii (embedding repulsion) removed.
    // Competitive separation now emerges from LTD-driven embedding drift-apart:
    // when an edge weakens via anti-causal LTD, the two neurons push apart in
    // embedding space. This mirrors the LTP attraction (co-firers pull together)
    // and replaces the explicit force-field repulsion with a mechanism grounded
    // in actual firing dynamics and synaptic plasticity.

    // Phase 3b (reverberatory weight boosting) removed.
    // It was redundant with STDP (which already strengthens co-firing edges)
    // and re-entrant feedback (which already sustains salient activation).
    // The per-tick reciprocal weight strengthening created runaway positive
    // feedback: reciprocal pairs grew to target_mean_weight and locked into
    // self-sustaining attractors that prevented sleep and drove membrane
    // potentials deeply negative. Working memory is now sustained by the
    // physics that already exists: hierarchical soma leak timescales
    // (episodes ~990 ticks, abstractions ~2310 ticks), STDP on temporal
    // correlations, and re-entrant top-K feedback.

    // ── Phase 4: Neuromodulator dynamics ─────────────────────────────
    neuro.decay();
}

// ── Sleep consolidation ──────────────────────────────────────────────

pub(crate) unsafe fn sleep_cycle(
    arena: &mut Arena,
    active: &mut HashSet<usize>,
    tick_n: &mut u32, neuro: &mut Neuromodulators,
    replay: &VecDeque<Vec<usize>>,
    buf_remove: &mut Vec<usize>, buf_fired: &mut Vec<usize>,
    buf_wake: &mut Vec<usize>,
) {
    let mut sleep_stats = TickStats::default(); // throwaway — sleep has its own log events
    println!("[sleep] entering consolidation — {} sequences to replay", replay.len());
    active.clear();

    // ── NREM neurochemistry: suppress brainstem generation, let decay converge ─
    // Setting is_sleeping = true makes decay() suppress NE/ACh generation
    // (LC and basal forebrain go silent) while DA decays toward a tonic
    // floor (VTA stays active) and 5-HT toward elevated baseline (dorsal
    // raphe active). The physics converges to the right NREM neurochemistry
    // instead of hardcoding it.
    neuro.is_sleeping = true;

    let node_ptr = arena.node_ptr();
    let count    = arena.count;
    let edge_ptr = arena.edges.ptr();

    // ── Phase 1: Synaptic Homeostasis (SHY) ──────────────────────────
    // Before replay, globally downscale all weights. This implements the
    // Synaptic Homeostasis Hypothesis (Tononi & Cirelli): net synaptic
    // strength built up during wakefulness is renormalized during sleep,
    // allowing signal-to-noise ratio to be restored. Weak, noisy edges
    // (below prune threshold after scaling) are eliminated (synaptic pruning).
    //
    // SHY scale is a relationship, not a knob: scale = target / current (capped at 1.0).
    // If weights drifted above target during wake, SHY pulls them back exactly to target.
    // If weights are at or below target, SHY does nothing (scale = 1.0).
    // Prune threshold is also relative: a fixed fraction of target_mean_weight.
    // Compute current mean weight directly from edges for accuracy at sleep onset.
    let mut sum_w = 0.0_f64;
    let mut edge_n = 0_u64;
    for ni in 0..count {
        let n = &*node_ptr.add(ni);
        let ec = n.edge_count as usize;
        let off = n.edge_offset as usize;
        for ei in 0..ec {
            sum_w += (*edge_ptr.add(off + ei)).weight as f64;
            edge_n += 1;
        }
    }
    let current_mean_w = if edge_n > 0 { (sum_w / edge_n as f64) as f32 } else { 0.01 };
    let shy_scale = (cfg().target_mean_weight() / current_mean_w.abs().max(0.001)).min(1.0);
    let prune_thresh = cfg().target_mean_weight() * 0.04; // 4% of target = noise floor
    let mut pruned: usize = 0;
    for ni in 0..count {
        let n = &mut *node_ptr.add(ni);
        let ec  = n.edge_count as usize;
        let off = n.edge_offset as usize;
        let mut write = 0usize;
        for ei in 0..ec {
            let e = &mut *edge_ptr.add(off + ei);
            e.weight *= shy_scale;
            if e.weight.abs() >= prune_thresh {
                if write < ei {
                    *edge_ptr.add(off + write) = *edge_ptr.add(off + ei);
                }
                write += 1;
            } else {
                pruned += 1;
            }
        }
        n.edge_count = write as u16;
        // Also bleed soma toward zero — neurons don't carry waking
        // activation into the sleep replay (down-state baseline)
        n.soma     = 0.0;
        n.dendrite = 0.0;
        n.refractory = 0;
    }
    println!("[sleep] SHY downscale complete — {} weak edges pruned", pruned);

    // ── Phase 2: Replay with NREM slow-oscillation structure ─────────
    // Real NREM slow oscillations (~0.5–1 Hz) have alternating up states
    // (brief population firing, ~300ms) and down states (silence, ~200ms).
    // Each replay sequence = one up state. Between sequences = down state.
    // STDP drives consolidation naturally from spike timing — no forced
    // weight changes. Low ACh shifts the balance toward LTP during replay.
    //
    // Recency-biased shuffled replay: recently acquired sequences are
    // replayed with higher probability (memory consolidation gradient).
    // We build a weighted index: sequences in the back of the deque
    // (most recent) get higher weight.
    let n_seq = replay.len();
    let mut sleep_ticks: u32 = 0;

    // Build a replay order: sample with recency bias.
    // Weight = position_from_end + 1 (recent = high weight).
    let mut order: Vec<usize> = Vec::with_capacity(n_seq);
    if n_seq > 0 {
        // Simple reservoir: walk from most recent, accept with probability
        // proportional to recency. Deterministic fallback: just reverse order
        // so newest are replayed first.
        order.extend((0..n_seq).rev()); // newest first
        // Shuffle with a simple LCG seeded from tick_n for variability
        let mut rng = (*tick_n).wrapping_add(0xDEAD_BEEF);
        for i in (1..order.len()).rev() {
            rng = rng.wrapping_mul(0x6C62_272E).wrapping_add(0x07BB_0142);
            let j = (rng as usize) % (i + 1);
            order.swap(i, j);
        }
        // Re-bias: move recent sequences (low original index in reversed order,
        // i.e. high deque index) toward the front by partial sort isn't needed —
        // the shuffle above gives uniform order; recency bias is applied by
        // weighting via duplicate entries for recent sequences instead.
        // For simplicity: replay the newest quarter twice.
        let recent_start = n_seq.saturating_sub(n_seq / 4 + 1);
        let extras: Vec<usize> = (recent_start..n_seq).collect();
        order.extend(extras);
    }

    for &seq_idx in &order {
        if seq_idx >= n_seq { continue; }
        if sleep_ticks >= cfg().sleep_ticks() { break; }
        if !active.is_empty() { active.clear(); }

        let indices = &replay[seq_idx];

        // ── Up state: seed the sequence and let STDP do the work ─────
        // Replay strength is 50% of waking input — real hippocampal
        // sharp-wave ripple reactivation is subthreshold for many neurons,
        // only the most strongly associated ones fire.
        // NREM neurochemistry is maintained by decay() with is_sleeping=true:
        // DA decays toward tonic VTA floor (0.6), NE/ACh drain toward zero.
        // No re-injection needed — the decay dynamics converge naturally.

        for &idx in indices {
            if idx >= count { continue; }
            (*node_ptr.add(idx)).soma = cfg().input_strength() * 0.5;
            active.insert(idx);
        }

        for _ in 0..cfg().sleep_up_state_ticks() {
            *tick_n = tick_n.wrapping_add(1);
            sleep_ticks += 1;
            tick(node_ptr, count, arena.edges.ptr(), &mut arena.edges,
                 active, *tick_n, neuro, &arena.region_index,
                 buf_remove, buf_fired, buf_wake, &mut sleep_stats);
            if sleep_ticks >= cfg().sleep_ticks() { break; }
        }

        // ── Down state: global silence ────────────────────────────────
        // Membrane potentials driven to zero — simulates the cortical
        // hyperpolarization phase. Clears working memory before next
        // replay event, preventing cross-sequence association bleed.
        active.clear();
        for ni in 0..count {
            let n = &mut *node_ptr.add(ni);
            n.soma     = 0.0;
            n.dendrite = 0.0;
            n.refractory = 0;
        }
        for _ in 0..cfg().sleep_down_state_ticks() {
            *tick_n = tick_n.wrapping_add(1);
            sleep_ticks += 1;
            // tick with empty active set — only decay/leak, no firing
            tick(node_ptr, count, arena.edges.ptr(), &mut arena.edges,
                 active, *tick_n, neuro, &arena.region_index,
                 buf_remove, buf_fired, buf_wake, &mut sleep_stats);
            if sleep_ticks >= cfg().sleep_ticks() { break; }
        }
    }

    active.clear();

    // Compact the edge arena — reclaim dead space from pruning + growth
    arena.edges.compact(node_ptr, count);

    // Gradual wake-up: don't hard-reset neuromodulators. Just clear the
    // sleep flag and let decay() naturally converge from NREM state to
    // waking baselines. NE rises from 0→0.1 (LC reactivation), DA falls
    // from 0.6→0.1 (VTA returns to baseline), ACh follows NE upward.
    // This creates a realistic ~50-100 tick "groggy" transition period.
    neuro.is_sleeping = false;
    println!("[sleep] consolidation complete — {} ticks, {} sequences replayed",
             sleep_ticks, order.len().min((sleep_ticks / (cfg().sleep_up_state_ticks() + cfg().sleep_down_state_ticks())) as usize + 1));
}

