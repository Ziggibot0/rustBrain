// ═══════════════════════════════════════════════════════════════════════
//  BrainConfig — runtime-tunable parameters (lock-free atomics)
// ═══════════════════════════════════════════════════════════════════════
//
// Every tuning knob above has a corresponding atomic field here.
// The physics thread reads these each tick instead of using const values.
// The HTTP API writes to them so the GUI can adjust in real-time.
//
// f32 values are stored as AtomicU32 via to_bits()/from_bits().
// This is zero-overhead on x86 (single mov instruction).

use std::collections::HashMap;
use std::fs;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use serde::Serialize;

use crate::constants::*;

/// Helper: atomically load an f32 from an AtomicU32.
pub(crate) fn af32_load(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}
/// Helper: atomically store an f32 into an AtomicU32.
pub(crate) fn af32_store(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Ordering::Relaxed);
}

pub(crate) struct BrainConfig {
    // ── Membrane & Decay ────────────────────────────────────────────
    pub(crate) soma_leak_trigram:      AtomicU32,
    pub(crate) soma_leak_episode:      AtomicU32,
    pub(crate) soma_leak_abstraction:  AtomicU32,
    pub(crate) soma_leak_word:         AtomicU32,
    pub(crate) dendrite_leak:          AtomicU32,

    // ── Firing & Threshold ──────────────────────────────────────────
    pub(crate) refractory_ticks:       AtomicU32,
    pub(crate) threshold_floor:        AtomicU32,
    pub(crate) fire_bump:              AtomicU32,
    pub(crate) homeo_scale:            AtomicU32,
    pub(crate) noise_amp:              AtomicU32,
    pub(crate) input_strength:         AtomicU32,

    // ── Learning / STDP ─────────────────────────────────────────────
    pub(crate) ltp_rate:               AtomicU32,
    pub(crate) ltd_rate:               AtomicU32,
    pub(crate) stdp_window:            AtomicU32,
    pub(crate) weight_cap:             AtomicU32,
    pub(crate) embed_drift:            AtomicU32,
    pub(crate) sim_threshold:          AtomicU32,

    // ── E/I Balance ─────────────────────────────────────────────────
    pub(crate) inhibitory_ratio:       AtomicU32,
    pub(crate) predict_bonus:          AtomicU32,
    pub(crate) predict_threshold:      AtomicU32,
    pub(crate) stp_depression_scale:   AtomicU32,
    pub(crate) wta_inhibition:         AtomicU32,
    pub(crate) wta_max_targets:        AtomicUsize,

    // ── Neuromodulation ─────────────────────────────────────────────
    pub(crate) ne_decay:               AtomicU32,
    pub(crate) da_decay:               AtomicU32,
    pub(crate) mismatch_ach_rate:      AtomicU32,

    // ── Reverberatory Memory ────────────────────────────────────────
    pub(crate) reverb_boost:           AtomicU32,
    pub(crate) reverb_window:          AtomicU32,
    pub(crate) reverb_search_cap:      AtomicUsize,
    pub(crate) ltp_fired_cap:          AtomicUsize,
    pub(crate) ltp_sample_cap:         AtomicUsize,

    // ── Re-entrant Feedback ─────────────────────────────────────────
    pub(crate) reentrant_interval:     AtomicU32,
    pub(crate) reentrant_strength:     AtomicU32,
    pub(crate) reentrant_top_k:        AtomicUsize,

    // ── Active Set ──────────────────────────────────────────────────
    pub(crate) ahp_tau:                AtomicU32,
    pub(crate) active_epsilon:         AtomicU32,
    pub(crate) spontaneous_rate:       AtomicU32,
    pub(crate) global_samples:         AtomicUsize,
    pub(crate) active_cap:             AtomicUsize,

    // ── Neurogenesis ────────────────────────────────────────────────
    pub(crate) neurogenesis_interval:  AtomicU32,
    pub(crate) neurogenesis_min_cofire: AtomicUsize,
    pub(crate) neurogenesis_cofire_frac: AtomicU32,
    pub(crate) abstraction_soma_w:     AtomicU32,
    pub(crate) abstraction_dend_w:     AtomicU32,

    // ── Sleep ───────────────────────────────────────────────────────
    pub(crate) sleep_ticks:            AtomicU32,
    pub(crate) sleep_pressure_threshold: AtomicU32,
    pub(crate) sleep_pressure_per_ltp: AtomicU32,
    pub(crate) sleep_pressure_per_edge: AtomicU32,
    pub(crate) sleep_arena_frac:       AtomicU32,
    pub(crate) sleep_replay_debt:      AtomicUsize,
    pub(crate) sleep_quiet_ticks:      AtomicU32,
    pub(crate) sleep_cooldown_ticks:   AtomicU32,
    pub(crate) sleep_shy_scale:        AtomicU32,
    pub(crate) sleep_prune_threshold:  AtomicU32,
    pub(crate) sleep_down_state_ticks: AtomicU32,
    pub(crate) sleep_up_state_ticks:   AtomicU32,

    // ── Speech ──────────────────────────────────────────────────────
    pub(crate) max_gen_steps:          AtomicUsize,
    pub(crate) speak_hops:             AtomicUsize,
    pub(crate) speak_decay:            AtomicU32,
    pub(crate) speak_temp:             AtomicU32,
    pub(crate) efference_atten:        AtomicU32,
    pub(crate) efference_dend:         AtomicU32,
    pub(crate) speech_suppress_init:   AtomicU32,
    pub(crate) speech_suppress_decay:  AtomicU32,

    // ── Modality ────────────────────────────────────────────────────
    pub(crate) enable_audio:           AtomicBool,
    pub(crate) enable_video:           AtomicBool,

    // ── Logging ─────────────────────────────────────────────────────
    pub(crate) log_interval:           AtomicU32,

    // ── Equilibrium-Seeking (source-of-truth params) ────────────────
    pub(crate) target_firing_rate:     AtomicU32,
    pub(crate) noise_fraction:         AtomicU32,
    pub(crate) input_ratio:            AtomicU32,
    pub(crate) ltp_ltd_ratio:          AtomicU32,
    pub(crate) target_mean_weight:     AtomicU32,
    pub(crate) base_half_life:         AtomicU32,
    pub(crate) reverb_fraction:        AtomicU32,
    pub(crate) neurogenesis_sigma:     AtomicU32,
    pub(crate) abstraction_w_ratio:    AtomicU32,
    pub(crate) abstraction_d_ratio:    AtomicU32,
}

/// Parameter metadata for the GUI — sent with GET /api/config.
#[derive(Serialize, Clone)]
pub(crate) struct ParamMeta {
    pub(crate) name: &'static str,
    pub(crate) value: f64,
    pub(crate) default: f64,
    pub(crate) min: f64,
    pub(crate) max: f64,
    pub(crate) step: f64,
    pub(crate) category: &'static str,
    pub(crate) description: &'static str,
    pub(crate) kind: &'static str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) derived: bool,
}

impl BrainConfig {
    pub(crate) fn new() -> Self {
        Self {
            soma_leak_trigram:      AtomicU32::new(SOMA_LEAK_TRIGRAM.to_bits()),
            soma_leak_episode:      AtomicU32::new(SOMA_LEAK_EPISODE.to_bits()),
            soma_leak_abstraction:  AtomicU32::new(SOMA_LEAK_ABSTRACTION.to_bits()),
            soma_leak_word:         AtomicU32::new(SOMA_LEAK_WORD.to_bits()),
            dendrite_leak:          AtomicU32::new(DENDRITE_LEAK.to_bits()),
            refractory_ticks:       AtomicU32::new(REFRACTORY_TICKS as u32),
            threshold_floor:        AtomicU32::new(THRESHOLD_FLOOR.to_bits()),
            fire_bump:              AtomicU32::new(FIRE_BUMP),
            homeo_scale:            AtomicU32::new(HOMEO_SCALE.to_bits()),
            noise_amp:              AtomicU32::new(NOISE_AMP.to_bits()),
            input_strength:         AtomicU32::new(INPUT_STRENGTH.to_bits()),
            ltp_rate:               AtomicU32::new(LTP_RATE.to_bits()),
            ltd_rate:               AtomicU32::new(LTD_RATE.to_bits()),
            stdp_window:            AtomicU32::new(STDP_WINDOW),
            weight_cap:             AtomicU32::new(WEIGHT_CAP.to_bits()),
            embed_drift:            AtomicU32::new(EMBED_DRIFT.to_bits()),
            sim_threshold:          AtomicU32::new(SIM_THRESHOLD.to_bits()),
            inhibitory_ratio:       AtomicU32::new(INHIBITORY_RATIO.to_bits()),
            predict_bonus:          AtomicU32::new(PREDICT_BONUS.to_bits()),
            predict_threshold:      AtomicU32::new(PREDICT_THRESHOLD.to_bits()),
            stp_depression_scale:   AtomicU32::new(STP_DEPRESSION_SCALE.to_bits()),
            wta_inhibition:         AtomicU32::new(WTA_INHIBITION.to_bits()),
            wta_max_targets:        AtomicUsize::new(WTA_MAX_TARGETS),
            ne_decay:               AtomicU32::new(NE_DECAY.to_bits()),
            da_decay:               AtomicU32::new(DA_DECAY.to_bits()),
            mismatch_ach_rate:      AtomicU32::new(MISMATCH_ACH_RATE.to_bits()),
            reverb_boost:           AtomicU32::new(REVERB_BOOST.to_bits()),
            reverb_window:          AtomicU32::new(REVERB_WINDOW),
            reverb_search_cap:      AtomicUsize::new(REVERB_SEARCH_CAP),
            ltp_fired_cap:          AtomicUsize::new(LTP_FIRED_CAP),
            ltp_sample_cap:         AtomicUsize::new(LTP_SAMPLE_CAP),
            reentrant_interval:     AtomicU32::new(REENTRANT_INTERVAL),
            reentrant_strength:     AtomicU32::new(REENTRANT_STRENGTH.to_bits()),
            reentrant_top_k:        AtomicUsize::new(REENTRANT_TOP_K),
            ahp_tau:                AtomicU32::new(AHP_TAU.to_bits()),
            active_epsilon:         AtomicU32::new(ACTIVE_EPSILON.to_bits()),
            spontaneous_rate:       AtomicU32::new(SPONTANEOUS_RATE.to_bits()),
            global_samples:         AtomicUsize::new(GLOBAL_SAMPLES),
            active_cap:             AtomicUsize::new(ACTIVE_CAP),
            neurogenesis_interval:  AtomicU32::new(NEUROGENESIS_INTERVAL),
            neurogenesis_min_cofire: AtomicUsize::new(NEUROGENESIS_MIN_COFIRE),
            neurogenesis_cofire_frac: AtomicU32::new(NEUROGENESIS_COFIRE_FRAC.to_bits()),
            abstraction_soma_w:     AtomicU32::new(ABSTRACTION_SOMA_W.to_bits()),
            abstraction_dend_w:     AtomicU32::new(ABSTRACTION_DEND_W.to_bits()),
            sleep_ticks:            AtomicU32::new(SLEEP_TICKS),
            sleep_pressure_threshold: AtomicU32::new(SLEEP_PRESSURE_THRESHOLD.to_bits()),
            sleep_pressure_per_ltp: AtomicU32::new(SLEEP_PRESSURE_PER_LTP.to_bits()),
            sleep_pressure_per_edge: AtomicU32::new(SLEEP_PRESSURE_PER_EDGE.to_bits()),
            sleep_arena_frac:       AtomicU32::new(SLEEP_ARENA_FRAC.to_bits()),
            sleep_replay_debt:      AtomicUsize::new(SLEEP_REPLAY_DEBT),
            sleep_quiet_ticks:      AtomicU32::new(SLEEP_QUIET_TICKS),
            sleep_cooldown_ticks:   AtomicU32::new(SLEEP_COOLDOWN_TICKS),
            sleep_shy_scale:        AtomicU32::new(SLEEP_SHY_SCALE.to_bits()),
            sleep_prune_threshold:  AtomicU32::new(SLEEP_PRUNE_THRESHOLD.to_bits()),
            sleep_down_state_ticks: AtomicU32::new(SLEEP_DOWN_STATE_TICKS),
            sleep_up_state_ticks:   AtomicU32::new(SLEEP_UP_STATE_TICKS),
            max_gen_steps:          AtomicUsize::new(MAX_GEN_STEPS),
            speak_hops:             AtomicUsize::new(SPEAK_HOPS),
            speak_decay:            AtomicU32::new(SPEAK_DECAY.to_bits()),
            speak_temp:             AtomicU32::new(SPEAK_TEMP.to_bits()),
            efference_atten:        AtomicU32::new(EFFERENCE_ATTEN.to_bits()),
            efference_dend:         AtomicU32::new(EFFERENCE_DEND.to_bits()),
            speech_suppress_init:   AtomicU32::new(SPEECH_SUPPRESS_INIT.to_bits()),
            speech_suppress_decay:  AtomicU32::new(SPEECH_SUPPRESS_DECAY.to_bits()),
            enable_audio:           AtomicBool::new(ENABLE_AUDIO),
            enable_video:           AtomicBool::new(ENABLE_VIDEO),
            log_interval:           AtomicU32::new(LOG_INTERVAL),
            target_firing_rate:     AtomicU32::new(TARGET_FIRING_RATE.to_bits()),
            noise_fraction:         AtomicU32::new(NOISE_FRACTION.to_bits()),
            input_ratio:            AtomicU32::new(INPUT_RATIO.to_bits()),
            ltp_ltd_ratio:          AtomicU32::new(LTP_LTD_RATIO.to_bits()),
            target_mean_weight:     AtomicU32::new(TARGET_MEAN_WEIGHT.to_bits()),
            base_half_life:         AtomicU32::new(BASE_HALF_LIFE.to_bits()),
            reverb_fraction:        AtomicU32::new(REVERB_FRACTION.to_bits()),
            neurogenesis_sigma:     AtomicU32::new(NEUROGENESIS_SIGMA.to_bits()),
            abstraction_w_ratio:    AtomicU32::new(ABSTRACTION_W_RATIO.to_bits()),
            abstraction_d_ratio:    AtomicU32::new(ABSTRACTION_D_RATIO.to_bits()),
        }
    }

    pub(crate) fn load_or_default() -> Self {
        let cfg = Self::new();
        if let Ok(data) = fs::read_to_string("config.json") {
            if let Ok(map) = serde_json::from_str::<HashMap<String, serde_json::Value>>(&data) {
                cfg.apply_map(&map);
                println!("[config] loaded {} params from config.json", map.len());
            }
        }
        cfg
    }

    pub(crate) fn save(&self) -> io::Result<()> {
        let params = self.all_params();
        let map: HashMap<&str, f64> = params.iter().map(|p| (p.name, p.value)).collect();
        let json = serde_json::to_string_pretty(&map)
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
        fs::write("config.json", json)
    }

    pub(crate) fn apply_map(&self, map: &HashMap<String, serde_json::Value>) -> Vec<(String, f64, f64)> {
        let mut changes = Vec::new();
        for (name, val) in map {
            let v = match val.as_f64() {
                Some(v) => v,
                None => match val.as_bool() {
                    Some(b) => if b { 1.0 } else { 0.0 },
                    None => continue,
                },
            };
            if let Some((old, _applied)) = self.set_by_name(name, v) {
                changes.push((name.clone(), old, v));
            }
        }
        changes
    }

    pub(crate) fn set_by_name(&self, name: &str, value: f64) -> Option<(f64, bool)> {
        let meta = self.all_params();
        let pm = meta.iter().find(|p| p.name == name)?;
        if pm.derived { return Some((pm.value, false)); }
        let clamped = value.clamp(pm.min, pm.max);
        let old = pm.value;
        match pm.kind {
            "f32" => {
                let atom = self.atom_f32(name)?;
                af32_store(atom, clamped as f32);
            }
            "u32" => {
                let atom = self.atom_u32(name)?;
                atom.store(clamped as u32, Ordering::Relaxed);
            }
            "usize" => {
                let atom = self.atom_usize(name)?;
                atom.store(clamped as usize, Ordering::Relaxed);
            }
            "bool" => {
                let atom = self.atom_bool(name)?;
                atom.store(clamped > 0.5, Ordering::Relaxed);
            }
            _ => return None,
        }
        Some((old, true))
    }

    pub(crate) fn atom_f32(&self, name: &str) -> Option<&AtomicU32> {
        Some(match name {
            "soma_leak_trigram"     => &self.soma_leak_trigram,
            "soma_leak_episode"    => &self.soma_leak_episode,
            "soma_leak_abstraction"=> &self.soma_leak_abstraction,
            "soma_leak_word"       => &self.soma_leak_word,
            "dendrite_leak"        => &self.dendrite_leak,
            "threshold_floor"      => &self.threshold_floor,
            "homeo_scale"          => &self.homeo_scale,
            "noise_amp"            => &self.noise_amp,
            "input_strength"       => &self.input_strength,
            "ltp_rate"             => &self.ltp_rate,
            "ltd_rate"             => &self.ltd_rate,
            "weight_cap"           => &self.weight_cap,
            "embed_drift"          => &self.embed_drift,
            "sim_threshold"        => &self.sim_threshold,
            "inhibitory_ratio"     => &self.inhibitory_ratio,
            "predict_bonus"        => &self.predict_bonus,
            "predict_threshold"    => &self.predict_threshold,
            "stp_depression_scale" => &self.stp_depression_scale,
            "wta_inhibition"       => &self.wta_inhibition,
            "ne_decay"             => &self.ne_decay,
            "da_decay"             => &self.da_decay,
            "mismatch_ach_rate"    => &self.mismatch_ach_rate,
            "reverb_boost"         => &self.reverb_boost,
            "reentrant_strength"   => &self.reentrant_strength,
            "ahp_tau"              => &self.ahp_tau,
            "active_epsilon"       => &self.active_epsilon,
            "spontaneous_rate"     => &self.spontaneous_rate,
            "neurogenesis_cofire_frac" => &self.neurogenesis_cofire_frac,
            "abstraction_soma_w"   => &self.abstraction_soma_w,
            "abstraction_dend_w"   => &self.abstraction_dend_w,
            "sleep_pressure_threshold" => &self.sleep_pressure_threshold,
            "sleep_pressure_per_ltp"   => &self.sleep_pressure_per_ltp,
            "sleep_pressure_per_edge"  => &self.sleep_pressure_per_edge,
            "sleep_arena_frac"     => &self.sleep_arena_frac,
            "sleep_shy_scale"      => &self.sleep_shy_scale,
            "sleep_prune_threshold"=> &self.sleep_prune_threshold,
            "speak_decay"          => &self.speak_decay,
            "speak_temp"           => &self.speak_temp,
            "efference_atten"      => &self.efference_atten,
            "efference_dend"       => &self.efference_dend,
            "speech_suppress_init" => &self.speech_suppress_init,
            "speech_suppress_decay"=> &self.speech_suppress_decay,
            "target_firing_rate"   => &self.target_firing_rate,
            "noise_fraction"       => &self.noise_fraction,
            "input_ratio"          => &self.input_ratio,
            "ltp_ltd_ratio"        => &self.ltp_ltd_ratio,
            "target_mean_weight"   => &self.target_mean_weight,
            "base_half_life"       => &self.base_half_life,
            "reverb_fraction"      => &self.reverb_fraction,
            "neurogenesis_sigma"   => &self.neurogenesis_sigma,
            "abstraction_w_ratio"  => &self.abstraction_w_ratio,
            "abstraction_d_ratio"  => &self.abstraction_d_ratio,
            _ => return None,
        })
    }

    pub(crate) fn atom_u32(&self, name: &str) -> Option<&AtomicU32> {
        Some(match name {
            "refractory_ticks"     => &self.refractory_ticks,
            "fire_bump"            => &self.fire_bump,
            "stdp_window"          => &self.stdp_window,
            "reverb_window"        => &self.reverb_window,
            "reentrant_interval"   => &self.reentrant_interval,
            "neurogenesis_interval"=> &self.neurogenesis_interval,
            "sleep_ticks"          => &self.sleep_ticks,
            "sleep_quiet_ticks"    => &self.sleep_quiet_ticks,
            "sleep_cooldown_ticks" => &self.sleep_cooldown_ticks,
            "sleep_down_state_ticks" => &self.sleep_down_state_ticks,
            "sleep_up_state_ticks" => &self.sleep_up_state_ticks,
            "log_interval"         => &self.log_interval,
            _ => return None,
        })
    }

    pub(crate) fn atom_usize(&self, name: &str) -> Option<&AtomicUsize> {
        Some(match name {
            "reverb_search_cap"    => &self.reverb_search_cap,
            "ltp_fired_cap"        => &self.ltp_fired_cap,
            "ltp_sample_cap"       => &self.ltp_sample_cap,
            "reentrant_top_k"      => &self.reentrant_top_k,
            "global_samples"       => &self.global_samples,
            "active_cap"           => &self.active_cap,
            "neurogenesis_min_cofire" => &self.neurogenesis_min_cofire,
            "sleep_replay_debt"    => &self.sleep_replay_debt,
            "max_gen_steps"        => &self.max_gen_steps,
            "speak_hops"           => &self.speak_hops,
            "wta_max_targets"      => &self.wta_max_targets,
            _ => return None,
        })
    }

    pub(crate) fn atom_bool(&self, name: &str) -> Option<&AtomicBool> {
        Some(match name {
            "enable_audio" => &self.enable_audio,
            "enable_video" => &self.enable_video,
            _ => return None,
        })
    }

    pub(crate) fn all_params(&self) -> Vec<ParamMeta> {
        vec![
            ParamMeta { name: "target_firing_rate", value: af32_load(&self.target_firing_rate) as f64, default: TARGET_FIRING_RATE as f64, min: 0.01, max: 0.20, step: 0.01, category: "Equilibrium", description: "Target fraction of neurons firing. Auto-adjusts threshold, noise, and input to maintain this. Cortical sparse coding: 5-10%.", kind: "f32", derived: false },
            ParamMeta { name: "noise_fraction", value: af32_load(&self.noise_fraction) as f64, default: NOISE_FRACTION as f64, min: 0.01, max: 0.30, step: 0.01, category: "Equilibrium", description: "Noise as fraction of threshold (noise_amp = threshold × this). Stochastic exploration.", kind: "f32", derived: false },
            ParamMeta { name: "input_ratio", value: af32_load(&self.input_ratio) as f64, default: INPUT_RATIO as f64, min: 2.0, max: 10.0, step: 0.2, category: "Equilibrium", description: "Input strength as multiple of threshold (input_strength = threshold × this). Reliable activation.", kind: "f32", derived: false },
            ParamMeta { name: "ltp_ltd_ratio", value: af32_load(&self.ltp_ltd_ratio) as f64, default: LTP_LTD_RATIO as f64, min: 1.0, max: 20.0, step: 0.5, category: "Equilibrium", description: "LTP/LTD strength ratio (BCM theory). Absolute rates auto-calibrate; this ratio is the biological parameter.", kind: "f32", derived: false },
            ParamMeta { name: "target_mean_weight", value: af32_load(&self.target_mean_weight) as f64, default: TARGET_MEAN_WEIGHT as f64, min: 0.02, max: 0.50, step: 0.01, category: "Equilibrium", description: "Homeostatic weight setpoint. STDP rates auto-scale to converge here. Higher = stronger connections.", kind: "f32", derived: false },
            ParamMeta { name: "base_half_life", value: af32_load(&self.base_half_life) as f64, default: BASE_HALF_LIFE as f64, min: 20.0, max: 200.0, step: 5.0, category: "Equilibrium", description: "Trigram (sensory) half-life in ticks. All timescales derive from this: word=2×, episode=14×, abstraction=34×.", kind: "f32", derived: false },
            ParamMeta { name: "reverb_fraction", value: af32_load(&self.reverb_fraction) as f64, default: REVERB_FRACTION as f64, min: 0.01, max: 0.20, step: 0.01, category: "Equilibrium", description: "Reverb boost as fraction of mean weight. Scales with network state.", kind: "f32", derived: false },
            ParamMeta { name: "neurogenesis_sigma", value: af32_load(&self.neurogenesis_sigma) as f64, default: NEUROGENESIS_SIGMA as f64, min: 1.0, max: 4.0, step: 0.25, category: "Equilibrium", description: "Co-firing must be this many σ above chance to trigger neurogenesis. Lower = more abstractions.", kind: "f32", derived: false },
            ParamMeta { name: "abstraction_w_ratio", value: af32_load(&self.abstraction_w_ratio) as f64, default: ABSTRACTION_W_RATIO as f64, min: 0.5, max: 3.0, step: 0.1, category: "Equilibrium", description: "Abstraction→constituent edge weight = mean_weight × this.", kind: "f32", derived: false },
            ParamMeta { name: "abstraction_d_ratio", value: af32_load(&self.abstraction_d_ratio) as f64, default: ABSTRACTION_D_RATIO as f64, min: 0.5, max: 3.0, step: 0.1, category: "Equilibrium", description: "Constituent→abstraction edge weight = mean_weight × this.", kind: "f32", derived: false },
            ParamMeta { name: "threshold_floor", value: af32_load(&self.threshold_floor) as f64, default: THRESHOLD_FLOOR as f64, min: 0.05, max: 1.0, step: 0.01, category: "Derived (auto)", description: "[AUTO] Baseline firing threshold — PID-adjusted to maintain target_firing_rate.", kind: "f32", derived: true },
            ParamMeta { name: "noise_amp", value: af32_load(&self.noise_amp) as f64, default: NOISE_AMP as f64, min: 0.0, max: 0.2, step: 0.005, category: "Derived (auto)", description: "[AUTO] Noise amplitude — threshold_floor × noise_fraction.", kind: "f32", derived: true },
            ParamMeta { name: "input_strength", value: af32_load(&self.input_strength) as f64, default: INPUT_STRENGTH as f64, min: 0.1, max: 5.0, step: 0.1, category: "Derived (auto)", description: "[AUTO] Sensory input activation — threshold_floor × input_ratio.", kind: "f32", derived: true },
            ParamMeta { name: "ltp_rate", value: af32_load(&self.ltp_rate) as f64, default: LTP_RATE as f64, min: 0.001, max: 0.1, step: 0.001, category: "Derived (auto)", description: "[AUTO] LTP rate — auto-calibrated for weight stationarity.", kind: "f32", derived: true },
            ParamMeta { name: "ltd_rate", value: af32_load(&self.ltd_rate) as f64, default: LTD_RATE as f64, min: 0.001, max: 0.05, step: 0.001, category: "Derived (auto)", description: "[AUTO] LTD rate — ltp_rate / ltp_ltd_ratio.", kind: "f32", derived: true },
            ParamMeta { name: "soma_leak_trigram", value: af32_load(&self.soma_leak_trigram) as f64, default: SOMA_LEAK_TRIGRAM as f64, min: 0.90, max: 1.0, step: 0.001, category: "Derived (auto)", description: "[AUTO] Trigram soma decay — from base_half_life.", kind: "f32", derived: true },
            ParamMeta { name: "soma_leak_word", value: af32_load(&self.soma_leak_word) as f64, default: SOMA_LEAK_WORD as f64, min: 0.90, max: 1.0, step: 0.001, category: "Derived (auto)", description: "[AUTO] Word soma decay — from base_half_life × 2.", kind: "f32", derived: true },
            ParamMeta { name: "soma_leak_episode", value: af32_load(&self.soma_leak_episode) as f64, default: SOMA_LEAK_EPISODE as f64, min: 0.99, max: 1.0, step: 0.0001, category: "Derived (auto)", description: "[AUTO] Episode soma decay — from base_half_life × 14.3.", kind: "f32", derived: true },
            ParamMeta { name: "soma_leak_abstraction", value: af32_load(&self.soma_leak_abstraction) as f64, default: SOMA_LEAK_ABSTRACTION as f64, min: 0.99, max: 1.0, step: 0.0001, category: "Derived (auto)", description: "[AUTO] Abstraction soma decay — from base_half_life × 33.5.", kind: "f32", derived: true },
            ParamMeta { name: "reverb_boost", value: af32_load(&self.reverb_boost) as f64, default: REVERB_BOOST as f64, min: 0.0, max: 0.05, step: 0.001, category: "Derived (auto)", description: "[AUTO] Reverb weight boost — mean_weight × reverb_fraction.", kind: "f32", derived: true },
            ParamMeta { name: "neurogenesis_cofire_frac", value: af32_load(&self.neurogenesis_cofire_frac) as f64, default: NEUROGENESIS_COFIRE_FRAC as f64, min: 0.05, max: 0.50, step: 0.05, category: "Derived (auto)", description: "[AUTO] Co-firing fraction — firing_rate + neurogenesis_sigma × σ.", kind: "f32", derived: true },
            ParamMeta { name: "abstraction_soma_w", value: af32_load(&self.abstraction_soma_w) as f64, default: ABSTRACTION_SOMA_W as f64, min: 0.01, max: 0.5, step: 0.01, category: "Derived (auto)", description: "[AUTO] Abstraction→constituent weight — mean_weight × abstraction_w_ratio.", kind: "f32", derived: true },
            ParamMeta { name: "abstraction_dend_w", value: af32_load(&self.abstraction_dend_w) as f64, default: ABSTRACTION_DEND_W as f64, min: 0.01, max: 0.5, step: 0.01, category: "Derived (auto)", description: "[AUTO] Constituent→abstraction weight — mean_weight × abstraction_d_ratio.", kind: "f32", derived: true },
            ParamMeta { name: "dendrite_leak", value: af32_load(&self.dendrite_leak) as f64, default: DENDRITE_LEAK as f64, min: 0.50, max: 0.99, step: 0.01, category: "Firing & Membrane", description: "Distal dendrite decay (fast, all levels). Higher = longer predictive priming.", kind: "f32", derived: false },
            ParamMeta { name: "refractory_ticks", value: self.refractory_ticks.load(Ordering::Relaxed) as f64, default: REFRACTORY_TICKS as f64, min: 1.0, max: 20.0, step: 1.0, category: "Firing & Membrane", description: "Ticks a neuron stays silent after firing (Na⁺ channel recovery).", kind: "u32", derived: false },
            ParamMeta { name: "fire_bump", value: self.fire_bump.load(Ordering::Relaxed) as f64, default: FIRE_BUMP as f64, min: 1.0, max: 100.0, step: 1.0, category: "Firing & Membrane", description: "Homeostatic counter increment per spike. Determines adaptation timescale.", kind: "u32", derived: false },
            ParamMeta { name: "homeo_scale", value: af32_load(&self.homeo_scale) as f64, default: HOMEO_SCALE as f64, min: 0.0001, max: 0.01, step: 0.0001, category: "Firing & Membrane", description: "Per-neuron homeostasis rate. threshold = floor + x/(1+x) where x = fire_count × this.", kind: "f32", derived: false },
            ParamMeta { name: "ahp_tau", value: af32_load(&self.ahp_tau) as f64, default: AHP_TAU as f64, min: 0.0001, max: 0.01, step: 0.0005, category: "Firing & Membrane", description: "After-hyperpolarization conductance (Ca²⁺-gated K⁺). AHP = x/(1+x) where x = fire_count × this. Actively hyperpolarizes recently-fired neurons.", kind: "f32", derived: false },
            ParamMeta { name: "stdp_window", value: self.stdp_window.load(Ordering::Relaxed) as f64, default: STDP_WINDOW as f64, min: 5.0, max: 200.0, step: 5.0, category: "Learning", description: "STDP eligibility window in ticks. Wider = more temporal associations.", kind: "u32", derived: false },
            ParamMeta { name: "weight_cap", value: af32_load(&self.weight_cap) as f64, default: WEIGHT_CAP as f64, min: 0.1, max: 5.0, step: 0.1, category: "Learning", description: "Maximum absolute synaptic weight (±cap). Hard physical constraint.", kind: "f32", derived: false },
            ParamMeta { name: "embed_drift", value: af32_load(&self.embed_drift) as f64, default: EMBED_DRIFT as f64, min: 0.0001, max: 0.01, step: 0.0001, category: "Learning", description: "Co-firing embedding position update rate.", kind: "f32", derived: false },
            ParamMeta { name: "sim_threshold", value: af32_load(&self.sim_threshold) as f64, default: SIM_THRESHOLD as f64, min: 0.1, max: 0.9, step: 0.05, category: "Learning", description: "Cosine similarity threshold for wiring new edges.", kind: "f32", derived: false },
            ParamMeta { name: "inhibitory_ratio", value: af32_load(&self.inhibitory_ratio) as f64, default: INHIBITORY_RATIO as f64, min: 0.05, max: 0.50, step: 0.01, category: "E/I Balance", description: "Fraction of new neurons that are inhibitory (Dale's Law). Biological: ~20%.", kind: "f32", derived: false },
            ParamMeta { name: "predict_bonus", value: af32_load(&self.predict_bonus) as f64, default: PREDICT_BONUS as f64, min: 0.0, max: 1.0, step: 0.05, category: "E/I Balance", description: "How much dendritic priming lowers the firing threshold.", kind: "f32", derived: false },
            ParamMeta { name: "predict_threshold", value: af32_load(&self.predict_threshold) as f64, default: PREDICT_THRESHOLD as f64, min: 0.0, max: 1.0, step: 0.05, category: "E/I Balance", description: "Minimum dendrite level for dopamine prediction signal.", kind: "f32", derived: false },
            ParamMeta { name: "stp_depression_scale", value: af32_load(&self.stp_depression_scale) as f64, default: STP_DEPRESSION_SCALE as f64, min: 0.0001, max: 0.01, step: 0.0005, category: "E/I Balance", description: "Vesicle depletion rate (Tsodyks-Markram STP). Higher = faster depression on repeated firing.", kind: "f32", derived: false },
            ParamMeta { name: "wta_inhibition", value: af32_load(&self.wta_inhibition) as f64, default: WTA_INHIBITION as f64, min: 0.0, max: 0.5, step: 0.01, category: "E/I Balance", description: "Lateral inhibition strength per competing neuron in same column (basket cell model).", kind: "f32", derived: false },
            ParamMeta { name: "wta_max_targets", value: self.wta_max_targets.load(Ordering::Relaxed) as f64, default: WTA_MAX_TARGETS as f64, min: 0.0, max: 32.0, step: 1.0, category: "E/I Balance", description: "Max neurons suppressed per spike via columnar WTA inhibition.", kind: "usize", derived: false },
            ParamMeta { name: "ne_decay", value: af32_load(&self.ne_decay) as f64, default: NE_DECAY as f64, min: 0.80, max: 1.0, step: 0.005, category: "Neuromodulation", description: "Norepinephrine per-tick retention (reuptake rate).", kind: "f32", derived: false },
            ParamMeta { name: "da_decay", value: af32_load(&self.da_decay) as f64, default: DA_DECAY as f64, min: 0.80, max: 1.0, step: 0.005, category: "Neuromodulation", description: "Dopamine per-tick retention (reuptake rate).", kind: "f32", derived: false },
            ParamMeta { name: "mismatch_ach_rate", value: af32_load(&self.mismatch_ach_rate) as f64, default: MISMATCH_ACH_RATE as f64, min: 0.001, max: 0.1, step: 0.001, category: "Neuromodulation", description: "Acetylcholine update rate from prediction mismatch.", kind: "f32", derived: false },
            ParamMeta { name: "reverb_window", value: self.reverb_window.load(Ordering::Relaxed) as f64, default: REVERB_WINDOW as f64, min: 5.0, max: 200.0, step: 5.0, category: "Reverb & Re-entry", description: "Recency window for reverberatory boosting (ticks).", kind: "u32", derived: false },
            ParamMeta { name: "reverb_search_cap", value: self.reverb_search_cap.load(Ordering::Relaxed) as f64, default: REVERB_SEARCH_CAP as f64, min: 8.0, max: 128.0, step: 8.0, category: "Reverb & Re-entry", description: "Max edges scanned per target for reciprocal checking.", kind: "usize", derived: false },
            ParamMeta { name: "ltp_fired_cap", value: self.ltp_fired_cap.load(Ordering::Relaxed) as f64, default: LTP_FIRED_CAP as f64, min: 16.0, max: 256.0, step: 16.0, category: "Reverb & Re-entry", description: "Max fired neurons processed for LTP per tick.", kind: "usize", derived: false },
            ParamMeta { name: "ltp_sample_cap", value: self.ltp_sample_cap.load(Ordering::Relaxed) as f64, default: LTP_SAMPLE_CAP as f64, min: 8.0, max: 128.0, step: 8.0, category: "Reverb & Re-entry", description: "Max neurons sampled per fired neuron for STDP.", kind: "usize", derived: false },
            ParamMeta { name: "reentrant_interval", value: self.reentrant_interval.load(Ordering::Relaxed) as f64, default: REENTRANT_INTERVAL as f64, min: 1.0, max: 20.0, step: 1.0, category: "Reverb & Re-entry", description: "Ticks between re-entrant feedback cycles.", kind: "u32", derived: false },
            ParamMeta { name: "reentrant_strength", value: af32_load(&self.reentrant_strength) as f64, default: REENTRANT_STRENGTH as f64, min: 0.01, max: 0.5, step: 0.01, category: "Reverb & Re-entry", description: "Energy re-injected per re-entrant cycle.", kind: "f32", derived: false },
            ParamMeta { name: "reentrant_top_k", value: self.reentrant_top_k.load(Ordering::Relaxed) as f64, default: REENTRANT_TOP_K as f64, min: 1.0, max: 20.0, step: 1.0, category: "Reverb & Re-entry", description: "Top active nodes generating re-entrant feedback.", kind: "usize", derived: false },
            ParamMeta { name: "active_epsilon", value: af32_load(&self.active_epsilon) as f64, default: ACTIVE_EPSILON as f64, min: 0.001, max: 0.1, step: 0.005, category: "Structure", description: "Minimum soma/dendrite level to stay in active set.", kind: "f32", derived: false },
            ParamMeta { name: "spontaneous_rate", value: af32_load(&self.spontaneous_rate) as f64, default: SPONTANEOUS_RATE as f64, min: 0.0, max: 0.02, step: 0.0005, category: "Structure", description: "Fraction of all neurons receiving a spontaneous mEPSP kick per tick.", kind: "f32", derived: false },
            ParamMeta { name: "global_samples", value: self.global_samples.load(Ordering::Relaxed) as f64, default: GLOBAL_SAMPLES as f64, min: 10.0, max: 200.0, step: 10.0, category: "Structure", description: "Random nodes sampled for similarity-based wiring.", kind: "usize", derived: false },
            ParamMeta { name: "active_cap", value: self.active_cap.load(Ordering::Relaxed) as f64, default: ACTIVE_CAP as f64, min: 1024.0, max: 200000.0, step: 1024.0, category: "Structure", description: "Target active set size.", kind: "usize", derived: false },
            ParamMeta { name: "neurogenesis_interval", value: self.neurogenesis_interval.load(Ordering::Relaxed) as f64, default: NEUROGENESIS_INTERVAL as f64, min: 100.0, max: 5000.0, step: 100.0, category: "Structure", description: "Ticks between neurogenesis checks.", kind: "u32", derived: false },
            ParamMeta { name: "neurogenesis_min_cofire", value: self.neurogenesis_min_cofire.load(Ordering::Relaxed) as f64, default: NEUROGENESIS_MIN_COFIRE as f64, min: 2.0, max: 20.0, step: 1.0, category: "Structure", description: "Minimum co-firing neurons to birth an abstraction.", kind: "usize", derived: false },
            ParamMeta { name: "sleep_ticks", value: self.sleep_ticks.load(Ordering::Relaxed) as f64, default: SLEEP_TICKS as f64, min: 500.0, max: 10000.0, step: 500.0, category: "Sleep", description: "Maximum ticks per sleep cycle.", kind: "u32", derived: false },
            ParamMeta { name: "sleep_pressure_threshold", value: af32_load(&self.sleep_pressure_threshold) as f64, default: SLEEP_PRESSURE_THRESHOLD as f64, min: 5.0, max: 200.0, step: 5.0, category: "Sleep", description: "Synaptic load needed to trigger sleep.", kind: "f32", derived: false },
            ParamMeta { name: "sleep_pressure_per_ltp", value: af32_load(&self.sleep_pressure_per_ltp) as f64, default: SLEEP_PRESSURE_PER_LTP as f64, min: 0.0001, max: 0.01, step: 0.0001, category: "Sleep", description: "Sleep pressure per STDP event.", kind: "f32", derived: false },
            ParamMeta { name: "sleep_pressure_per_edge", value: af32_load(&self.sleep_pressure_per_edge) as f64, default: SLEEP_PRESSURE_PER_EDGE as f64, min: 0.001, max: 0.1, step: 0.001, category: "Sleep", description: "Sleep pressure per novel edge.", kind: "f32", derived: false },
            ParamMeta { name: "sleep_arena_frac", value: af32_load(&self.sleep_arena_frac) as f64, default: SLEEP_ARENA_FRAC as f64, min: 0.30, max: 0.95, step: 0.05, category: "Sleep", description: "Arena utilization threshold for compaction sleep.", kind: "f32", derived: false },
            ParamMeta { name: "sleep_replay_debt", value: self.sleep_replay_debt.load(Ordering::Relaxed) as f64, default: SLEEP_REPLAY_DEBT as f64, min: 100.0, max: 10000.0, step: 100.0, category: "Sleep", description: "Unconsolidated replay sequences before sleep.", kind: "usize", derived: false },
            ParamMeta { name: "sleep_quiet_ticks", value: self.sleep_quiet_ticks.load(Ordering::Relaxed) as f64, default: SLEEP_QUIET_TICKS as f64, min: 100.0, max: 10000.0, step: 100.0, category: "Sleep", description: "Quiet period required before sleeping.", kind: "u32", derived: false },
            ParamMeta { name: "sleep_cooldown_ticks", value: self.sleep_cooldown_ticks.load(Ordering::Relaxed) as f64, default: SLEEP_COOLDOWN_TICKS as f64, min: 1000.0, max: 50000.0, step: 1000.0, category: "Sleep", description: "Minimum ticks between sleep cycles.", kind: "u32", derived: false },
            ParamMeta { name: "sleep_shy_scale", value: af32_load(&self.sleep_shy_scale) as f64, default: SLEEP_SHY_SCALE as f64, min: 0.0, max: 1.0, step: 0.005, category: "Derived (auto)", description: "[AUTO] SHY scale = target_mean_weight / current_mean_weight (capped at 1.0).", kind: "f32", derived: true },
            ParamMeta { name: "sleep_prune_threshold", value: af32_load(&self.sleep_prune_threshold) as f64, default: SLEEP_PRUNE_THRESHOLD as f64, min: 0.0, max: 0.05, step: 0.001, category: "Derived (auto)", description: "[AUTO] = target_mean_weight × 0.04. Edges below 4% of target are noise.", kind: "f32", derived: true },
            ParamMeta { name: "sleep_down_state_ticks", value: self.sleep_down_state_ticks.load(Ordering::Relaxed) as f64, default: SLEEP_DOWN_STATE_TICKS as f64, min: 1.0, max: 50.0, step: 1.0, category: "Sleep", description: "NREM down-state ticks between replays.", kind: "u32", derived: false },
            ParamMeta { name: "sleep_up_state_ticks", value: self.sleep_up_state_ticks.load(Ordering::Relaxed) as f64, default: SLEEP_UP_STATE_TICKS as f64, min: 1.0, max: 50.0, step: 1.0, category: "Sleep", description: "NREM up-state ticks per replay sequence.", kind: "u32", derived: false },
            ParamMeta { name: "max_gen_steps", value: self.max_gen_steps.load(Ordering::Relaxed) as f64, default: MAX_GEN_STEPS as f64, min: 10.0, max: 200.0, step: 5.0, category: "Output", description: "Maximum trigram steps per generation.", kind: "usize", derived: false },
            ParamMeta { name: "speak_hops", value: self.speak_hops.load(Ordering::Relaxed) as f64, default: SPEAK_HOPS as f64, min: 1.0, max: 10.0, step: 1.0, category: "Output", description: "Spreading activation hops during speech.", kind: "usize", derived: false },
            ParamMeta { name: "speak_decay", value: af32_load(&self.speak_decay) as f64, default: SPEAK_DECAY as f64, min: 0.1, max: 1.0, step: 0.05, category: "Output", description: "Activation decay per hop during speech.", kind: "f32", derived: false },
            ParamMeta { name: "speak_temp", value: af32_load(&self.speak_temp) as f64, default: SPEAK_TEMP as f64, min: 0.1, max: 5.0, step: 0.1, category: "Output", description: "Gumbel-max sampling temperature.", kind: "f32", derived: false },
            ParamMeta { name: "efference_atten", value: af32_load(&self.efference_atten) as f64, default: EFFERENCE_ATTEN as f64, min: 0.0, max: 1.0, step: 0.05, category: "Output", description: "Corollary discharge soma as fraction of input_strength.", kind: "f32", derived: false },
            ParamMeta { name: "efference_dend", value: af32_load(&self.efference_dend) as f64, default: EFFERENCE_DEND as f64, min: 0.0, max: 0.5, step: 0.01, category: "Output", description: "Corollary discharge dendrite priming (predictive self-monitoring).", kind: "f32", derived: false },
            ParamMeta { name: "speech_suppress_init", value: af32_load(&self.speech_suppress_init) as f64, default: SPEECH_SUPPRESS_INIT as f64, min: 0.0, max: 1.0, step: 0.05, category: "Output", description: "Initial AHP-like suppression on just-spoken word (0=none, 1=full).", kind: "f32", derived: false },
            ParamMeta { name: "speech_suppress_decay", value: af32_load(&self.speech_suppress_decay) as f64, default: SPEECH_SUPPRESS_DECAY as f64, min: 0.1, max: 1.0, step: 0.05, category: "Output", description: "Per-step exponential recovery of speech suppression.", kind: "f32", derived: false },
            ParamMeta { name: "enable_audio", value: if self.enable_audio.load(Ordering::Relaxed) { 1.0 } else { 0.0 }, default: if ENABLE_AUDIO { 1.0 } else { 0.0 }, min: 0.0, max: 1.0, step: 1.0, category: "Output", description: "Enable audio processing.", kind: "bool", derived: false },
            ParamMeta { name: "enable_video", value: if self.enable_video.load(Ordering::Relaxed) { 1.0 } else { 0.0 }, default: if ENABLE_VIDEO { 1.0 } else { 0.0 }, min: 0.0, max: 1.0, step: 1.0, category: "Output", description: "Enable video processing.", kind: "bool", derived: false },
            ParamMeta { name: "log_interval", value: self.log_interval.load(Ordering::Relaxed) as f64, default: LOG_INTERVAL as f64, min: 10.0, max: 1000.0, step: 10.0, category: "Output", description: "Ticks between diagnostic log entries.", kind: "u32", derived: false },
        ]
    }

    pub(crate) fn reset_all(&self) {
        let defaults = BrainConfig::new();
        for p in defaults.all_params() {
            self.set_by_name(p.name, p.default);
        }
    }
}

// ── Getter macros (zero-overhead reads) ──────────────────────────────
macro_rules! cfg_getters_f32 {
    ($($name:ident),* $(,)?) => {
        $(#[inline] pub(crate) fn $name(&self) -> f32 { af32_load(&self.$name) })*
    };
}
macro_rules! cfg_getters_u32 {
    ($($name:ident),* $(,)?) => {
        $(#[inline] pub(crate) fn $name(&self) -> u32 { self.$name.load(Ordering::Relaxed) })*
    };
}
macro_rules! cfg_getters_usize {
    ($($name:ident),* $(,)?) => {
        $(#[inline] pub(crate) fn $name(&self) -> usize { self.$name.load(Ordering::Relaxed) })*
    };
}
macro_rules! cfg_getters_bool {
    ($($name:ident),* $(,)?) => {
        $(#[inline] pub(crate) fn $name(&self) -> bool { self.$name.load(Ordering::Relaxed) })*
    };
}

impl BrainConfig {
    cfg_getters_f32!(
        soma_leak_trigram, soma_leak_episode, soma_leak_abstraction, soma_leak_word,
        dendrite_leak, threshold_floor, homeo_scale, noise_amp, input_strength,
        ltp_rate, ltd_rate, weight_cap, embed_drift, sim_threshold,
        inhibitory_ratio, predict_bonus, predict_threshold,
        stp_depression_scale, wta_inhibition,
        ne_decay, da_decay, mismatch_ach_rate,
        reverb_boost, reentrant_strength, active_epsilon, ahp_tau, spontaneous_rate,
        neurogenesis_cofire_frac, abstraction_soma_w, abstraction_dend_w,
        sleep_pressure_threshold, sleep_pressure_per_ltp, sleep_pressure_per_edge,
        sleep_arena_frac, sleep_shy_scale, sleep_prune_threshold,
        speak_decay, speak_temp,
        efference_atten, efference_dend, speech_suppress_init, speech_suppress_decay,
        target_firing_rate, noise_fraction, input_ratio,
        ltp_ltd_ratio, target_mean_weight, base_half_life,
        reverb_fraction, neurogenesis_sigma,
        abstraction_w_ratio, abstraction_d_ratio,
    );
    cfg_getters_u32!(
        refractory_ticks, fire_bump, stdp_window, reverb_window,
        reentrant_interval, neurogenesis_interval,
        sleep_ticks, sleep_quiet_ticks, sleep_cooldown_ticks,
        sleep_down_state_ticks, sleep_up_state_ticks, log_interval,
    );
    cfg_getters_usize!(
        reverb_search_cap, ltp_fired_cap, ltp_sample_cap,
        reentrant_top_k, global_samples, active_cap,
        neurogenesis_min_cofire, sleep_replay_debt,
        max_gen_steps, speak_hops, wta_max_targets,
    );
    cfg_getters_bool!(enable_audio, enable_video);
}

// ── Global config (lock-free, initialized once at startup) ───────────
pub(crate) static CFG: std::sync::OnceLock<BrainConfig> = std::sync::OnceLock::new();

/// Access the runtime-tunable configuration.
/// Panics if called before main() initializes it.
pub(crate) fn cfg() -> &'static BrainConfig {
    CFG.get().expect("BrainConfig not initialized")
}
