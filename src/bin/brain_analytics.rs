//! Brain Analytics Backend
//!
//! Reads `.jsonl` log files produced by the brain's diagnostic logger and
//! computes neuroscience-inspired health metrics. Serves a JSON health report
//! and an HTML dashboard on http://127.0.0.1:8800.
//!
//! Biomimetic analogs:
//!   - Firing rate stability  → local field potential (LFP) power analysis
//!   - E/I ratio tracking     → interneuron balance (target ~4:1 E:I)
//!   - Neuromodulator curves  → catecholamine/indolamine dynamics
//!   - Sleep cycle scoring    → polysomnographic stage markers
//!   - Criticality index      → edge-of-chaos / self-organised criticality
//!   - Synaptic homeostasis   → Turrigiano-style scaling metrics
//!
//! Usage:
//!   cargo run --release --bin brain_analytics           # latest brain
//!   cargo run --release --bin brain_analytics -- <file> # specific log

use serde::{Deserialize, Serialize};
use std::{fs, io::BufRead, path::PathBuf};

// ═══════════════════════════════════════════════════════════════════════
//  Data types mirroring the logger's LogEntry
// ═══════════════════════════════════════════════════════════════════════

#[derive(Deserialize, Clone, Debug)]
struct LogEntry {
    ts: String,
    tick: u64,
    event: String,
    node_count: usize,
    active_count: usize,
    fired_count: usize,
    firing_rate: f32,
    refractory_count: usize,
    total_edges: usize,
    edge_arena_used: usize,
    mean_edge_count: f32,
    mean_weight: f32,
    positive_edges: usize,
    negative_edges: usize,
    ei_ratio: f32,
    mean_membrane: f32,
    mean_threshold: f32,
    dopamine: f32,
    acetylcholine: f32,
    norepinephrine: f32,
    serotonin: f32,
    sleep_pressure: f32,
    orphan_count: usize,
    dead_count: usize,
    sentences_ingested: u64,
    words_ingested: u64,
    unique_words: usize,
    queue_depth: usize,
    detail: Option<String>,
}

// ═══════════════════════════════════════════════════════════════════════
//  Health report structures
// ═══════════════════════════════════════════════════════════════════════

#[derive(Serialize, Clone, Debug)]
struct HealthReport {
    log_file: String,
    total_samples: usize,
    total_ticks: u64,
    brain_uptime_secs: f64,

    // ── Population activity (LFP analog) ────────────────────────────
    firing_rate: SeriesStats,
    firing_rate_stability: StabilityGrade,
    /// % of samples where firing rate was in [0.05, 0.10]
    firing_rate_in_target_pct: f32,

    // ── Network structure ───────────────────────────────────────────
    node_growth: GrowthStats,
    edge_growth: GrowthStats,
    mean_weight: SeriesStats,
    ei_ratio: SeriesStats,

    // ── Membrane / threshold dynamics ───────────────────────────────
    mean_membrane: SeriesStats,
    mean_threshold: SeriesStats,

    // ── Neuromodulators ─────────────────────────────────────────────
    neuromodulators: NeuromodReport,

    // ── Sleep / wake cycles ─────────────────────────────────────────
    sleep_cycles: SleepReport,

    // ── Neurogenesis ────────────────────────────────────────────────
    neurogenesis_events: usize,
    total_neurons_born: usize,

    // ── Mortality ───────────────────────────────────────────────────
    dead_neurons: MortalityReport,

    // ── Criticality index (edge of chaos) ───────────────────────────
    criticality: CriticalityReport,

    // ── Ingestion progress ──────────────────────────────────────────
    ingestion: IngestionReport,

    // ── Overall grade ───────────────────────────────────────────────
    overall_health: OverallHealth,
}

#[derive(Serialize, Clone, Debug)]
struct SeriesStats {
    min: f32,
    max: f32,
    mean: f32,
    std_dev: f32,
    latest: f32,
    trend: Trend, // rising, falling, stable over last 20% of samples
}

#[derive(Serialize, Clone, Debug)]
enum Trend {
    Rising,
    Falling,
    Stable,
}

#[derive(Serialize, Clone, Debug)]
enum StabilityGrade {
    /// Mean in [0.05, 0.10], std_dev < 0.02
    Excellent,
    /// Mean in [0.03, 0.15], std_dev < 0.04
    Good,
    /// Mean in [0.01, 0.25], std_dev < 0.08
    Fair,
    /// Outside healthy range or high variance
    Poor,
}

#[derive(Serialize, Clone, Debug)]
struct GrowthStats {
    first: usize,
    latest: usize,
    peak: usize,
    net_change: i64,
    growth_rate_per_ktick: f32,
}

#[derive(Serialize, Clone, Debug)]
struct NeuromodReport {
    dopamine: SeriesStats,
    acetylcholine: SeriesStats,
    norepinephrine: SeriesStats,
    serotonin: SeriesStats,
    /// Coefficient of variation across all modulators — low means tonic, high means phasic
    phasic_index: f32,
}

#[derive(Serialize, Clone, Debug)]
struct SleepReport {
    total_sleep_starts: usize,
    total_sleep_ends: usize,
    /// Avg ticks between sleep_start and sleep_end
    mean_sleep_duration_ticks: f64,
    /// Avg ticks between sleep_end and next sleep_start
    mean_wake_duration_ticks: f64,
    /// Sleep pressure at sleep onset (mean)
    mean_onset_pressure: f32,
    /// Sleep pressure at wake (mean)
    mean_wake_pressure: f32,
}

#[derive(Serialize, Clone, Debug)]
struct MortalityReport {
    first: usize,
    latest: usize,
    peak: usize,
    /// dead / node_count at latest sample
    death_rate: f32,
}

#[derive(Serialize, Clone, Debug)]
struct CriticalityReport {
    /// Branching ratio estimate: mean(fired_t+1 / fired_t). Target: ~1.0
    branching_ratio: f32,
    /// Variance of firing_rate / mean of firing_rate — Fano-factor analog
    fano_factor: f32,
    /// "Critical" if branching ~1.0±0.05 and Fano ~1.0±0.3
    regime: CriticalityRegime,
}

#[derive(Serialize, Clone, Debug)]
enum CriticalityRegime {
    Subcritical,  // branching < 0.95 — activity dies out
    Critical,     // branching ~1.0 — edge of chaos (optimal)
    Supercritical, // branching > 1.05 — runaway excitation
}

#[derive(Serialize, Clone, Debug)]
struct IngestionReport {
    sentences_total: u64,
    words_total: u64,
    unique_words: usize,
    words_per_ktick: f32,
}

#[derive(Serialize, Clone, Debug)]
struct OverallHealth {
    score: f32,   // 0–100
    grade: String, // A+, A, B, C, D, F
    issues: Vec<String>,
    recommendations: Vec<String>,
}

// ═══════════════════════════════════════════════════════════════════════
//  Log parsing
// ═══════════════════════════════════════════════════════════════════════

fn find_latest_log() -> Option<PathBuf> {
    let dir = fs::read_dir("logs").ok()?;
    let mut logs: Vec<PathBuf> = dir
        .filter_map(|e| {
            let e = e.ok()?;
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("brain_") && name.ends_with(".jsonl") {
                Some(e.path())
            } else {
                None
            }
        })
        .collect();
    logs.sort();
    logs.pop()
}

fn parse_log(path: &std::path::Path) -> Vec<LogEntry> {
    let file = fs::File::open(path).expect("cannot open log file");
    let reader = std::io::BufReader::new(file);
    let mut entries = Vec::new();
    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => continue,
        };
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<LogEntry>(&line) {
            Ok(entry) => entries.push(entry),
            Err(e) => eprintln!("[warn] skipping malformed line: {e}"),
        }
    }
    entries
}

// ═══════════════════════════════════════════════════════════════════════
//  Statistical helpers
// ═══════════════════════════════════════════════════════════════════════

fn series_stats(values: &[f32]) -> SeriesStats {
    if values.is_empty() {
        return SeriesStats {
            min: 0.0, max: 0.0, mean: 0.0, std_dev: 0.0, latest: 0.0,
            trend: Trend::Stable,
        };
    }
    let n = values.len() as f32;
    let min = values.iter().cloned().fold(f32::INFINITY, f32::min);
    let max = values.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    let sum: f32 = values.iter().sum();
    let mean = sum / n;
    let var: f32 = values.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / n;
    let std_dev = var.sqrt();
    let latest = *values.last().unwrap();

    // Trend: compare mean of last 20% to mean of first 80%
    let split = (values.len() as f32 * 0.8) as usize;
    let trend = if split > 0 && split < values.len() {
        let early_mean: f32 = values[..split].iter().sum::<f32>() / split as f32;
        let late_mean: f32 = values[split..].iter().sum::<f32>() / (values.len() - split) as f32;
        let delta = late_mean - early_mean;
        let threshold = std_dev * 0.25;
        if delta > threshold {
            Trend::Rising
        } else if delta < -threshold {
            Trend::Falling
        } else {
            Trend::Stable
        }
    } else {
        Trend::Stable
    };

    SeriesStats { min, max, mean, std_dev, latest, trend }
}

fn growth_stats(entries: &[LogEntry], extract: fn(&LogEntry) -> usize) -> GrowthStats {
    if entries.is_empty() {
        return GrowthStats {
            first: 0, latest: 0, peak: 0, net_change: 0, growth_rate_per_ktick: 0.0,
        };
    }
    let first = extract(&entries[0]);
    let latest = extract(entries.last().unwrap());
    let peak = entries.iter().map(|e| extract(e)).max().unwrap_or(0);
    let net_change = latest as i64 - first as i64;
    let tick_span = entries.last().unwrap().tick.saturating_sub(entries[0].tick);
    let growth_rate_per_ktick = if tick_span > 0 {
        (net_change as f64 / tick_span as f64 * 1000.0) as f32
    } else {
        0.0
    };
    GrowthStats { first, latest, peak, net_change, growth_rate_per_ktick }
}

// ═══════════════════════════════════════════════════════════════════════
//  Analysis engine
// ═══════════════════════════════════════════════════════════════════════

fn analyze(entries: &[LogEntry], log_path: &str) -> HealthReport {
    // Filter to periodic samples for time-series analysis
    let samples: Vec<&LogEntry> = entries.iter()
        .filter(|e| e.event == "sample")
        .collect();

    let all = if samples.is_empty() { entries.iter().collect::<Vec<_>>() } else { samples };

    // ── Firing rate ─────────────────────────────────────────────────
    let fr_values: Vec<f32> = all.iter().map(|e| e.firing_rate).collect();
    let firing_rate = series_stats(&fr_values);

    let in_target = fr_values.iter().filter(|&&r| r >= 0.05 && r <= 0.10).count();
    let firing_rate_in_target_pct = if !fr_values.is_empty() {
        in_target as f32 / fr_values.len() as f32 * 100.0
    } else {
        0.0
    };

    let firing_rate_stability = match (firing_rate.mean, firing_rate.std_dev) {
        (m, s) if m >= 0.05 && m <= 0.10 && s < 0.02 => StabilityGrade::Excellent,
        (m, s) if m >= 0.03 && m <= 0.15 && s < 0.04 => StabilityGrade::Good,
        (m, s) if m >= 0.01 && m <= 0.25 && s < 0.08 => StabilityGrade::Fair,
        _ => StabilityGrade::Poor,
    };

    // ── Network growth ──────────────────────────────────────────────
    let node_growth = growth_stats(
        &all.iter().map(|e| (*e).clone()).collect::<Vec<_>>(),
        |e| e.node_count,
    );
    let edge_growth = growth_stats(
        &all.iter().map(|e| (*e).clone()).collect::<Vec<_>>(),
        |e| e.total_edges,
    );

    // ── Weight & E/I ────────────────────────────────────────────────
    let mw: Vec<f32> = all.iter().map(|e| e.mean_weight).collect();
    let mean_weight = series_stats(&mw);
    let ei: Vec<f32> = all.iter().map(|e| e.ei_ratio).collect();
    let ei_ratio = series_stats(&ei);

    // ── Membrane dynamics ───────────────────────────────────────────
    let mm: Vec<f32> = all.iter().map(|e| e.mean_membrane).collect();
    let mean_membrane = series_stats(&mm);
    let mt: Vec<f32> = all.iter().map(|e| e.mean_threshold).collect();
    let mean_threshold = series_stats(&mt);

    // ── Neuromodulators ─────────────────────────────────────────────
    let da: Vec<f32> = all.iter().map(|e| e.dopamine).collect();
    let ach: Vec<f32> = all.iter().map(|e| e.acetylcholine).collect();
    let ne: Vec<f32> = all.iter().map(|e| e.norepinephrine).collect();
    let ser: Vec<f32> = all.iter().map(|e| e.serotonin).collect();

    let da_s = series_stats(&da);
    let ach_s = series_stats(&ach);
    let ne_s = series_stats(&ne);
    let ser_s = series_stats(&ser);

    // Phasic index: mean CV across all modulators
    let cvs: Vec<f32> = [&da_s, &ach_s, &ne_s, &ser_s]
        .iter()
        .filter(|s| s.mean.abs() > 1e-6)
        .map(|s| s.std_dev / s.mean.abs())
        .collect();
    let phasic_index = if !cvs.is_empty() {
        cvs.iter().sum::<f32>() / cvs.len() as f32
    } else {
        0.0
    };

    let neuromodulators = NeuromodReport {
        dopamine: da_s,
        acetylcholine: ach_s,
        norepinephrine: ne_s,
        serotonin: ser_s,
        phasic_index,
    };

    // ── Sleep cycles ────────────────────────────────────────────────
    let sleep_starts: Vec<&LogEntry> = entries.iter()
        .filter(|e| e.event == "sleep_start")
        .collect();
    let sleep_ends: Vec<&LogEntry> = entries.iter()
        .filter(|e| e.event == "sleep_end")
        .collect();

    let mut sleep_durations = Vec::new();
    let mut wake_durations = Vec::new();
    let mut onset_pressures = Vec::new();
    let mut wake_pressures = Vec::new();

    for (i, start) in sleep_starts.iter().enumerate() {
        onset_pressures.push(start.sleep_pressure);
        // Find matching end (next sleep_end after this start)
        if let Some(end) = sleep_ends.iter().find(|e| e.tick > start.tick) {
            sleep_durations.push((end.tick - start.tick) as f64);
            wake_pressures.push(end.sleep_pressure);
            // Wake duration: ticks from this end to next start
            if i + 1 < sleep_starts.len() {
                wake_durations.push((sleep_starts[i + 1].tick - end.tick) as f64);
            }
        }
    }

    let sleep_cycles = SleepReport {
        total_sleep_starts: sleep_starts.len(),
        total_sleep_ends: sleep_ends.len(),
        mean_sleep_duration_ticks: if sleep_durations.is_empty() { 0.0 }
            else { sleep_durations.iter().sum::<f64>() / sleep_durations.len() as f64 },
        mean_wake_duration_ticks: if wake_durations.is_empty() { 0.0 }
            else { wake_durations.iter().sum::<f64>() / wake_durations.len() as f64 },
        mean_onset_pressure: if onset_pressures.is_empty() { 0.0 }
            else { onset_pressures.iter().sum::<f32>() / onset_pressures.len() as f32 },
        mean_wake_pressure: if wake_pressures.is_empty() { 0.0 }
            else { wake_pressures.iter().sum::<f32>() / wake_pressures.len() as f32 },
    };

    // ── Neurogenesis ────────────────────────────────────────────────
    let neuro_events: Vec<&LogEntry> = entries.iter()
        .filter(|e| e.event == "neurogenesis")
        .collect();
    let total_neurons_born: usize = neuro_events.iter()
        .filter_map(|e| e.detail.as_ref())
        .filter_map(|d| d.strip_prefix('+'))
        .filter_map(|n| n.parse::<usize>().ok())
        .sum();

    // ── Mortality ───────────────────────────────────────────────────
    let dead_first = all.first().map(|e| e.dead_count).unwrap_or(0);
    let dead_latest = all.last().map(|e| e.dead_count).unwrap_or(0);
    let dead_peak = all.iter().map(|e| e.dead_count).max().unwrap_or(0);
    let death_rate = if let Some(last) = all.last() {
        if last.node_count > 0 { last.dead_count as f32 / last.node_count as f32 } else { 0.0 }
    } else { 0.0 };

    // ── Criticality (branching ratio & Fano factor) ─────────────────
    // Branching ratio: successive ratio of fired neurons
    let fired: Vec<f32> = all.iter().map(|e| e.fired_count as f32).collect();
    let mut branch_ratios = Vec::new();
    for w in fired.windows(2) {
        if w[0] > 0.0 {
            branch_ratios.push(w[1] / w[0]);
        }
    }
    let branching_ratio = if !branch_ratios.is_empty() {
        branch_ratios.iter().sum::<f32>() / branch_ratios.len() as f32
    } else {
        0.0
    };

    // Fano factor: var / mean of firing rate (should be ~1.0 at criticality)
    let fano_factor = if firing_rate.mean.abs() > 1e-6 {
        (firing_rate.std_dev * firing_rate.std_dev) / firing_rate.mean
    } else {
        0.0
    };

    let regime = if branching_ratio < 0.95 {
        CriticalityRegime::Subcritical
    } else if branching_ratio > 1.05 {
        CriticalityRegime::Supercritical
    } else {
        CriticalityRegime::Critical
    };

    let criticality = CriticalityReport { branching_ratio, fano_factor, regime };

    // ── Ingestion ───────────────────────────────────────────────────
    let last = all.last().unwrap();
    let tick_span = last.tick.saturating_sub(all[0].tick).max(1);
    let ingestion = IngestionReport {
        sentences_total: last.sentences_ingested,
        words_total: last.words_ingested,
        unique_words: last.unique_words,
        words_per_ktick: (last.words_ingested as f64 / tick_span as f64 * 1000.0) as f32,
    };

    // ── Overall health score ────────────────────────────────────────
    let overall_health = compute_health_score(
        &firing_rate, &firing_rate_stability, firing_rate_in_target_pct,
        &ei_ratio, &criticality, &sleep_cycles, death_rate,
        &node_growth,
    );

    // ── Uptime ──────────────────────────────────────────────────────
    let tick_total = last.tick.saturating_sub(all[0].tick);
    // Each tick ≈ 1ms
    let brain_uptime_secs = tick_total as f64 / 1000.0;

    HealthReport {
        log_file: log_path.to_string(),
        total_samples: all.len(),
        total_ticks: tick_total,
        brain_uptime_secs,
        firing_rate,
        firing_rate_stability,
        firing_rate_in_target_pct,
        node_growth,
        edge_growth,
        mean_weight,
        ei_ratio,
        mean_membrane,
        mean_threshold,
        neuromodulators,
        sleep_cycles,
        neurogenesis_events: neuro_events.len(),
        total_neurons_born,
        dead_neurons: MortalityReport {
            first: dead_first,
            latest: dead_latest,
            peak: dead_peak,
            death_rate,
        },
        criticality,
        ingestion,
        overall_health,
    }
}

// ═══════════════════════════════════════════════════════════════════════
//  Health scoring — biomimetic grading
// ═══════════════════════════════════════════════════════════════════════
//
//  Inspired by clinical EEG grading and the "edge of chaos" hypothesis:
//  a healthy brain operates near criticality with balanced E/I, stable
//  firing rate in 5–10%, regular sleep–wake cycling, and moderate
//  neuromodulator fluctuations.

fn compute_health_score(
    fr: &SeriesStats,
    fr_stability: &StabilityGrade,
    fr_in_target: f32,
    ei: &SeriesStats,
    crit: &CriticalityReport,
    sleep: &SleepReport,
    death_rate: f32,
    node_growth: &GrowthStats,
) -> OverallHealth {
    let mut score: f32 = 0.0;
    let mut issues = Vec::new();
    let mut recommendations = Vec::new();

    // 1. Firing rate (30 points max)
    let fr_score = match fr_stability {
        StabilityGrade::Excellent => 30.0,
        StabilityGrade::Good => 22.0,
        StabilityGrade::Fair => 14.0,
        StabilityGrade::Poor => 5.0,
    };
    score += fr_score;
    if fr.mean < 0.05 {
        issues.push(format!("Firing rate too low ({:.3}) — network may be subcritical", fr.mean));
        recommendations.push("Lower thresholds or increase excitatory drive".into());
    } else if fr.mean > 0.10 {
        issues.push(format!("Firing rate too high ({:.3}) — risk of seizure-like runaway", fr.mean));
        recommendations.push("Increase inhibitory fraction or raise thresholds".into());
    }
    if fr_in_target < 50.0 {
        issues.push(format!("Only {:.1}% of samples in target range [5-10%]", fr_in_target));
    }

    // 2. E/I balance (20 points max) — biological target ~4:1
    let ei_dist = (ei.mean - 4.0).abs();
    let ei_score = (20.0 - ei_dist * 4.0).clamp(0.0, 20.0);
    score += ei_score;
    if ei.mean < 2.0 {
        issues.push(format!("E/I ratio too low ({:.2}) — over-inhibited", ei.mean));
        recommendations.push("Reduce inhibitory neuron fraction or weaken inhibition".into());
    } else if ei.mean > 8.0 {
        issues.push(format!("E/I ratio too high ({:.2}) — under-inhibited", ei.mean));
        recommendations.push("Increase inhibitory neurons via neurogenesis tuning".into());
    }

    // 3. Criticality (20 points max)
    let br_dist = (crit.branching_ratio - 1.0).abs();
    let crit_score = (20.0 - br_dist * 40.0).clamp(0.0, 20.0);
    score += crit_score;
    match crit.regime {
        CriticalityRegime::Subcritical => {
            issues.push("Network is subcritical — activity tends to die out".into());
            recommendations.push("Increase connectivity or lower firing thresholds".into());
        }
        CriticalityRegime::Supercritical => {
            issues.push("Network is supercritical — activity tends to explode".into());
            recommendations.push("Strengthen inhibition or prune excess edges".into());
        }
        CriticalityRegime::Critical => {} // optimal
    }

    // 4. Sleep cycling (15 points max)
    let sleep_score = if sleep.total_sleep_starts > 0 {
        let regularity = if sleep.mean_wake_duration_ticks > 0.0 {
            let ratio = sleep.mean_sleep_duration_ticks / sleep.mean_wake_duration_ticks;
            // Biological sleep ~8h/16h = 0.5; we accept 0.2–1.0
            if (0.2..=1.0).contains(&ratio) { 10.0 } else { 5.0 }
        } else {
            5.0
        };
        // Pressure dynamics: onset should be high, wake should be low
        let pressure_ok = if sleep.mean_onset_pressure > sleep.mean_wake_pressure {
            5.0
        } else {
            2.0
        };
        regularity + pressure_ok
    } else {
        issues.push("No sleep cycles recorded — brain has not slept".into());
        recommendations.push("Ensure sleep pressure accumulates and triggers consolidation".into());
        0.0
    };
    score += sleep_score;

    // 5. Network vitality (15 points max)
    let mut vitality = 15.0_f32;
    if death_rate > 0.20 {
        vitality -= 8.0;
        issues.push(format!("High neuron death rate ({:.1}%)", death_rate * 100.0));
        recommendations.push("Check for runaway pruning or insufficient activation".into());
    }
    if node_growth.net_change < 0 {
        vitality -= 5.0;
        issues.push("Net neuron loss — brain is shrinking".into());
        recommendations.push("Ensure neurogenesis compensates for cell death".into());
    }
    score += vitality.clamp(0.0, 15.0);

    let grade = match score as u32 {
        90..=100 => "A+",
        80..=89 => "A",
        70..=79 => "B",
        60..=69 => "C",
        50..=59 => "D",
        _ => "F",
    }
    .to_string();

    if issues.is_empty() {
        issues.push("No significant issues detected".into());
    }

    OverallHealth { score, grade, issues, recommendations }
}

// ═══════════════════════════════════════════════════════════════════════
//  Time-series data for dashboard charts
// ═══════════════════════════════════════════════════════════════════════

#[derive(Serialize, Clone)]
struct TimeSeriesData {
    ticks: Vec<u64>,
    firing_rate: Vec<f32>,
    ei_ratio: Vec<f32>,
    mean_weight: Vec<f32>,
    dopamine: Vec<f32>,
    acetylcholine: Vec<f32>,
    norepinephrine: Vec<f32>,
    serotonin: Vec<f32>,
    sleep_pressure: Vec<f32>,
    node_count: Vec<usize>,
    dead_count: Vec<usize>,
    branching_ratio: Vec<f32>,
}

fn build_time_series(entries: &[LogEntry]) -> TimeSeriesData {
    let samples: Vec<&LogEntry> = entries.iter()
        .filter(|e| e.event == "sample")
        .collect();
    let src = if samples.is_empty() {
        entries.iter().collect::<Vec<_>>()
    } else {
        samples
    };

    // Downsample to max ~2000 points for dashboard rendering
    let step = (src.len() / 2000).max(1);
    let ds: Vec<&&LogEntry> = src.iter().step_by(step).collect();

    let mut branching = Vec::with_capacity(ds.len());
    for i in 0..ds.len() {
        if i == 0 || ds[i - 1].fired_count == 0 {
            branching.push(1.0);
        } else {
            branching.push(ds[i].fired_count as f32 / ds[i - 1].fired_count as f32);
        }
    }

    TimeSeriesData {
        ticks: ds.iter().map(|e| e.tick).collect(),
        firing_rate: ds.iter().map(|e| e.firing_rate).collect(),
        ei_ratio: ds.iter().map(|e| e.ei_ratio).collect(),
        mean_weight: ds.iter().map(|e| e.mean_weight).collect(),
        dopamine: ds.iter().map(|e| e.dopamine).collect(),
        acetylcholine: ds.iter().map(|e| e.acetylcholine).collect(),
        norepinephrine: ds.iter().map(|e| e.norepinephrine).collect(),
        serotonin: ds.iter().map(|e| e.serotonin).collect(),
        sleep_pressure: ds.iter().map(|e| e.sleep_pressure).collect(),
        node_count: ds.iter().map(|e| e.node_count).collect(),
        dead_count: ds.iter().map(|e| e.dead_count).collect(),
        branching_ratio: branching,
    }
}

// ═══════════════════════════════════════════════════════════════════════
//  HTTP server (axum)
// ═══════════════════════════════════════════════════════════════════════

async fn serve(report: HealthReport, ts: TimeSeriesData) {
    use axum::{routing::get, Json, Router};

    let report = std::sync::Arc::new(report);
    let ts = std::sync::Arc::new(ts);

    let r1 = report.clone();
    let r2 = report.clone();
    let ts1 = ts.clone();

    let app = Router::new()
        .route("/api/health", get(move || {
            let r = r1.clone();
            async move { Json((*r).clone()) }
        }))
        .route("/api/timeseries", get(move || {
            let t = ts1.clone();
            async move { Json((*t).clone()) }
        }))
        .route("/", get(move || {
            let r = r2.clone();
            async move { axum::response::Html(dashboard_html(&r)) }
        }));

    let addr = "127.0.0.1:8800";
    println!("╔══════════════════════════════════════════════════════════╗");
    println!("║  Brain Analytics Dashboard: http://{addr}          ║");
    println!("║  Health API:  http://{addr}/api/health             ║");
    println!("║  Time Series: http://{addr}/api/timeseries         ║");
    println!("╚══════════════════════════════════════════════════════════╝");
    println!();
    print_summary(&report);

    let listener = tokio::net::TcpListener::bind(addr).await
        .expect("cannot bind analytics server");
    axum::serve(listener, app).await.unwrap();
}

fn print_summary(r: &HealthReport) {
    println!("── Brain Health Report ─────────────────────────────────────");
    println!("  Log:            {}", r.log_file);
    println!("  Samples:        {}", r.total_samples);
    println!("  Uptime:         {:.1}s ({} ticks)", r.brain_uptime_secs, r.total_ticks);
    println!();
    println!("  Firing Rate:    {:.4} ± {:.4}  [{:.4} – {:.4}]",
        r.firing_rate.mean, r.firing_rate.std_dev, r.firing_rate.min, r.firing_rate.max);
    println!("  In Target (5-10%): {:.1}%", r.firing_rate_in_target_pct);
    println!("  Stability:      {:?}", r.firing_rate_stability);
    println!();
    println!("  E/I Ratio:      {:.2} ± {:.2}", r.ei_ratio.mean, r.ei_ratio.std_dev);
    println!("  Branching:      {:.3}  (regime: {:?})", r.criticality.branching_ratio, r.criticality.regime);
    println!("  Fano Factor:    {:.3}", r.criticality.fano_factor);
    println!();
    println!("  Nodes:          {} → {} (Δ{:+})", r.node_growth.first, r.node_growth.latest, r.node_growth.net_change);
    println!("  Edges:          {} → {} (Δ{:+})", r.edge_growth.first, r.edge_growth.latest, r.edge_growth.net_change);
    println!("  Deaths:         {} ({:.1}%)", r.dead_neurons.latest, r.dead_neurons.death_rate * 100.0);
    println!("  Neurogenesis:   {} events, {} neurons born", r.neurogenesis_events, r.total_neurons_born);
    println!();
    println!("  Sleep Cycles:   {} starts, {} ends", r.sleep_cycles.total_sleep_starts, r.sleep_cycles.total_sleep_ends);
    if r.sleep_cycles.total_sleep_starts > 0 {
        println!("  Sleep Duration: {:.0} ticks avg", r.sleep_cycles.mean_sleep_duration_ticks);
        println!("  Wake Duration:  {:.0} ticks avg", r.sleep_cycles.mean_wake_duration_ticks);
    }
    println!();
    println!("  Words Ingested: {} ({} unique)", r.ingestion.words_total, r.ingestion.unique_words);
    println!("  Throughput:     {:.1} words/ktick", r.ingestion.words_per_ktick);
    println!();
    println!("  ══════════════════════════════════════════════════════════");
    println!("  HEALTH SCORE:   {:.0}/100  ({})", r.overall_health.score, r.overall_health.grade);
    println!("  ══════════════════════════════════════════════════════════");
    for issue in &r.overall_health.issues {
        println!("  ⚠ {issue}");
    }
    for rec in &r.overall_health.recommendations {
        println!("  → {rec}");
    }
    println!("──────────────────────────────────────────────────────────");
}

// ═══════════════════════════════════════════════════════════════════════
//  Dashboard HTML (self-contained, uses Chart.js from CDN)
// ═══════════════════════════════════════════════════════════════════════

fn dashboard_html(report: &HealthReport) -> String {
    let grade_color = match report.overall_health.grade.as_str() {
        "A+" | "A" => "#22c55e",
        "B" => "#eab308",
        "C" => "#f97316",
        _ => "#ef4444",
    };
    let issues_html: String = report.overall_health.issues.iter()
        .map(|i| format!("<li>{i}</li>"))
        .collect();
    let recs_html: String = report.overall_health.recommendations.iter()
        .map(|r| format!("<li>{r}</li>"))
        .collect();

    format!(r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Brain Analytics</title>
<script src="https://cdn.jsdelivr.net/npm/chart.js@4"></script>
<style>
  * {{ margin:0;padding:0;box-sizing:border-box }}
  body {{ font-family:'Segoe UI',system-ui,sans-serif;background:#0f172a;color:#e2e8f0;padding:20px }}
  h1 {{ text-align:center;font-size:1.8em;margin-bottom:8px }}
  .grade {{ text-align:center;font-size:3em;font-weight:900;color:{grade_color};margin:8px 0 }}
  .score {{ text-align:center;color:#94a3b8;font-size:1.1em;margin-bottom:20px }}
  .grid {{ display:grid;grid-template-columns:repeat(auto-fit,minmax(500px,1fr));gap:16px;margin-bottom:20px }}
  .card {{ background:#1e293b;border-radius:12px;padding:16px }}
  .card h2 {{ font-size:1em;color:#94a3b8;margin-bottom:8px;text-transform:uppercase;letter-spacing:1px }}
  canvas {{ width:100%!important;height:250px!important }}
  .stats {{ display:grid;grid-template-columns:repeat(auto-fit,minmax(140px,1fr));gap:8px;margin-bottom:20px }}
  .stat {{ background:#1e293b;border-radius:8px;padding:12px;text-align:center }}
  .stat .val {{ font-size:1.4em;font-weight:700;color:#38bdf8 }}
  .stat .lbl {{ font-size:0.75em;color:#64748b;margin-top:4px }}
  .issues {{ background:#1e293b;border-radius:12px;padding:16px;margin-bottom:20px }}
  .issues h2 {{ font-size:1em;color:#f97316;margin-bottom:8px }}
  .issues li {{ margin:4px 0 4px 20px;color:#fbbf24 }}
  .recs li {{ color:#22d3ee }}
</style>
</head>
<body>
<h1>🧠 Brain Analytics Dashboard</h1>
<div class="grade">{grade}</div>
<div class="score">{score:.0}/100 — {stability:?} Firing Stability</div>

<div class="stats">
  <div class="stat"><div class="val">{fr:.4}</div><div class="lbl">Firing Rate</div></div>
  <div class="stat"><div class="val">{ei:.2}</div><div class="lbl">E/I Ratio</div></div>
  <div class="stat"><div class="val">{br:.3}</div><div class="lbl">Branching Ratio</div></div>
  <div class="stat"><div class="val">{nodes}</div><div class="lbl">Neurons</div></div>
  <div class="stat"><div class="val">{edges}</div><div class="lbl">Synapses</div></div>
  <div class="stat"><div class="val">{sleeps}</div><div class="lbl">Sleep Cycles</div></div>
  <div class="stat"><div class="val">{words}</div><div class="lbl">Words Ingested</div></div>
  <div class="stat"><div class="val">{death:.1}%</div><div class="lbl">Death Rate</div></div>
</div>

<div class="issues">
  <h2>Issues</h2><ul>{issues_html}</ul>
  <h2 style="margin-top:12px">Recommendations</h2><ul class="recs">{recs_html}</ul>
</div>

<div class="grid">
  <div class="card"><h2>Firing Rate</h2><canvas id="frChart"></canvas></div>
  <div class="card"><h2>E/I Ratio</h2><canvas id="eiChart"></canvas></div>
  <div class="card"><h2>Neuromodulators</h2><canvas id="nmChart"></canvas></div>
  <div class="card"><h2>Sleep Pressure</h2><canvas id="spChart"></canvas></div>
  <div class="card"><h2>Network Size</h2><canvas id="nsChart"></canvas></div>
  <div class="card"><h2>Branching Ratio</h2><canvas id="brChart"></canvas></div>
</div>

<script>
fetch('/api/timeseries').then(r=>r.json()).then(d=>{{
  const opts = (ylabel) => ({{
    responsive:true,maintainAspectRatio:false,
    plugins:{{legend:{{labels:{{color:'#94a3b8',font:{{size:10}}}}}}}},
    scales:{{x:{{display:false}},y:{{ticks:{{color:'#64748b'}},title:{{display:true,text:ylabel,color:'#64748b'}},grid:{{color:'#334155'}}}}}}
  }});
  const mk = (id,datasets,ylabel) => new Chart(document.getElementById(id),{{type:'line',data:{{labels:d.ticks,datasets}},options:opts(ylabel)}});

  mk('frChart',[
    {{label:'Firing Rate',data:d.firing_rate,borderColor:'#38bdf8',borderWidth:1.5,pointRadius:0,fill:false}},
    {{label:'Target Low',data:d.ticks.map(()=>0.05),borderColor:'#22c55e44',borderWidth:1,borderDash:[4,4],pointRadius:0,fill:false}},
    {{label:'Target High',data:d.ticks.map(()=>0.10),borderColor:'#22c55e44',borderWidth:1,borderDash:[4,4],pointRadius:0,fill:false}},
  ],'Rate');

  mk('eiChart',[
    {{label:'E/I Ratio',data:d.ei_ratio,borderColor:'#a78bfa',borderWidth:1.5,pointRadius:0,fill:false}},
    {{label:'Target',data:d.ticks.map(()=>4.0),borderColor:'#22c55e44',borderWidth:1,borderDash:[4,4],pointRadius:0,fill:false}},
  ],'Ratio');

  mk('nmChart',[
    {{label:'Dopamine',data:d.dopamine,borderColor:'#f472b6',borderWidth:1,pointRadius:0,fill:false}},
    {{label:'ACh',data:d.acetylcholine,borderColor:'#34d399',borderWidth:1,pointRadius:0,fill:false}},
    {{label:'NE',data:d.norepinephrine,borderColor:'#fb923c',borderWidth:1,pointRadius:0,fill:false}},
    {{label:'Serotonin',data:d.serotonin,borderColor:'#60a5fa',borderWidth:1,pointRadius:0,fill:false}},
  ],'Level');

  mk('spChart',[
    {{label:'Sleep Pressure',data:d.sleep_pressure,borderColor:'#818cf8',borderWidth:1.5,pointRadius:0,fill:{{target:'origin',above:'#818cf820'}}}},
  ],'Pressure');

  mk('nsChart',[
    {{label:'Neurons',data:d.node_count,borderColor:'#22d3ee',borderWidth:1.5,pointRadius:0,yAxisID:'y',fill:false}},
    {{label:'Dead',data:d.dead_count,borderColor:'#ef444488',borderWidth:1,pointRadius:0,yAxisID:'y',fill:false}},
  ],'Count');

  mk('brChart',[
    {{label:'Branching Ratio',data:d.branching_ratio,borderColor:'#facc15',borderWidth:1.5,pointRadius:0,fill:false}},
    {{label:'Critical',data:d.ticks.map(()=>1.0),borderColor:'#22c55e44',borderWidth:1,borderDash:[4,4],pointRadius:0,fill:false}},
  ],'Ratio');
}});
</script>
</body>
</html>"##,
        grade = report.overall_health.grade,
        score = report.overall_health.score,
        stability = report.firing_rate_stability,
        fr = report.firing_rate.latest,
        ei = report.ei_ratio.latest,
        br = report.criticality.branching_ratio,
        nodes = report.node_growth.latest,
        edges = report.edge_growth.latest,
        sleeps = report.sleep_cycles.total_sleep_starts,
        words = report.ingestion.words_total,
        death = report.dead_neurons.death_rate * 100.0,
        issues_html = issues_html,
        recs_html = recs_html,
    )
}

// ═══════════════════════════════════════════════════════════════════════
//  Main
// ═══════════════════════════════════════════════════════════════════════

#[tokio::main]
async fn main() {
    let log_path = std::env::args().nth(1)
        .map(PathBuf::from)
        .or_else(|| find_latest_log())
        .expect("No log files found in logs/. Run the brain first to generate diagnostics.");

    println!("[analytics] reading {}", log_path.display());
    let entries = parse_log(&log_path);
    if entries.is_empty() {
        eprintln!("Log file is empty — no entries to analyze.");
        std::process::exit(1);
    }
    println!("[analytics] parsed {} entries", entries.len());

    let report = analyze(&entries, &log_path.to_string_lossy());
    let ts = build_time_series(&entries);

    serve(report, ts).await;
}
