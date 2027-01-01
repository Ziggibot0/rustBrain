// ── Diagnostic logger ────────────────────────────────────────────────
// Inspired by EEG/LFP recording: periodic snapshots of population-level
// signals written as JSON lines. Each fresh brain (count==0 at open)
// starts a new log file; resuming an existing brain appends to the most
// recent log. Sampling rate: every LOG_INTERVAL ticks (~100 ticks ≈ 100ms).
//
// Biomimetic analog: this is the system's "scalp EEG" — population firing
// rate is the LFP, neuromodulators are the slow oscillation envelope,
// E/I ratio tracks interneuron balance, and sleep events are scored like
// polysomnographic staging markers.

use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io;

use crate::constants::*;
use crate::types::*;
use crate::util::*;

#[derive(Serialize, Clone, Default)]
pub(crate) struct DiagSnapshot {
    pub(crate) tick: u64,
    pub(crate) node_count: usize,
    pub(crate) active_count: usize,
    pub(crate) total_edges: usize,
    pub(crate) mean_edge_count: f32,
    pub(crate) edge_arena_used: usize,
    pub(crate) recently_fired: usize,
    pub(crate) firing_rate: f32,
    pub(crate) refractory_count: usize,
    pub(crate) mean_membrane: f32,
    pub(crate) mean_threshold: f32,
    pub(crate) mean_weight: f32,
    pub(crate) positive_edges: usize,
    pub(crate) negative_edges: usize,
    pub(crate) orphan_count: usize,
    pub(crate) dead_count: usize,
    pub(crate) inhibitory_count: usize,
    pub(crate) sentences_ingested: u64,
    pub(crate) words_ingested: u64,
    pub(crate) unique_words: usize,
    pub(crate) queue_depth: usize,
    pub(crate) top_active: Vec<(String, f32)>,
    pub(crate) dopamine: f32,
    pub(crate) acetylcholine: f32,
    pub(crate) norepinephrine: f32,
    pub(crate) serotonin: f32,
    pub(crate) sleeping: bool,
    pub(crate) sleep_pressure: f32,
    pub(crate) active_set_hash: u64,
    pub(crate) active_set_recurrence: u32,
    pub(crate) embedding_drift_mean: f32,
    pub(crate) replay_candidates: u32,
    pub(crate) replay_replayed: u32,
    pub(crate) replay_overlap: f32,
    pub(crate) replay_novelty: f32,
    pub(crate) replay_diversity: f32,
    pub(crate) replay_plasticity_delta: f32,

    // ── Per-window tick stats (accumulated over LOG_INTERVAL) ────────
    #[serde(flatten)]
    pub(crate) window: WindowStats,

    // ── Equilibrium-derived parameters (what the PID controllers converged to) ─
    pub(crate) threshold_floor: f32,
    pub(crate) ltp_rate: f32,
    pub(crate) ltd_rate: f32,
    pub(crate) noise_amp: f32,
    pub(crate) input_strength: f32,
    // ── T1.5 measurement layer: equilibrium observables (MEASURED, never actuate) ─
    // Copied from EquilibriumState by the caller (apply_sample_telemetry). These are
    // the branching-ratio / edge-growth signals physics.rs computes every equilibrium
    // update but never emitted until T1.5. Zero on paths that don't set them (boot).
    pub(crate) smoothed_branching_ratio: f32,
    pub(crate) smoothed_edge_growth: f32,

    // ── Soma distribution of active neurons ─────────────────────────
    pub(crate) soma_min: f32,
    pub(crate) soma_max: f32,
    pub(crate) soma_p90: f32,     // 90th percentile soma in active set
    pub(crate) soma_mean_active: f32, // mean soma of active-set neurons (not population)

    // Region (LSH column) stats for heatmap visualization
    // Each entry: (active_count, fired_recently, node_count) for one of 4096 columns
    pub(crate) region_stats: Vec<(u16, u16, u16)>,
}

/// A single log entry — one JSON line per sample.
#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct LogEntry {
    /// Wall-clock timestamp (ISO 8601)
    pub(crate) ts: String,
    /// Brain tick number
    pub(crate) tick: u64,
    /// Event type: "sample", "sleep_start", "sleep_end", "neurogenesis", "boot"
    pub(crate) event: String,

    // ── Population activity (LFP analog) ────────────────────────────
    pub(crate) node_count: usize,
    pub(crate) active_count: usize,
    pub(crate) fired_count: usize,       // neurons that fired in the last 100 ticks
    pub(crate) firing_rate: f32,         // fired / sampled (target: 0.05–0.10)
    pub(crate) refractory_count: usize,

    // ── Synaptic statistics ─────────────────────────────────────────
    pub(crate) total_edges: usize,
    pub(crate) edge_arena_used: usize,
    pub(crate) mean_edge_count: f32,
    pub(crate) mean_weight: f32,
    pub(crate) positive_edges: usize,
    pub(crate) negative_edges: usize,
    pub(crate) ei_ratio: f32,            // excitatory / inhibitory neuron ratio

    // ── Membrane dynamics ───────────────────────────────────────────
    pub(crate) mean_membrane: f32,
    pub(crate) mean_threshold: f32,

    // ── Neuromodulators (slow oscillation envelope) ─────────────────
    pub(crate) dopamine: f32,
    pub(crate) acetylcholine: f32,
    pub(crate) norepinephrine: f32,
    pub(crate) serotonin: f32,

    // ── Homeostatic state ───────────────────────────────────────────
    pub(crate) sleep_pressure: f32,
    pub(crate) active_set_hash: u64,
    pub(crate) active_set_recurrence: u32,
    pub(crate) embedding_drift_mean: f32,
    pub(crate) orphan_count: usize,
    pub(crate) dead_count: usize,

    // ── Ingestion counters ──────────────────────────────────────────
    pub(crate) sentences_ingested: u64,
    pub(crate) words_ingested: u64,
    pub(crate) unique_words: usize,
    pub(crate) queue_depth: usize,

    // ── Per-window tick stats (STDP / propagation diagnostics) ────
    /// Total LTP events in this window
    pub(crate) ltp_events: u64,
    /// Total LTD events in this window
    pub(crate) ltd_events: u64,
    /// New edges created by STDP this window
    pub(crate) new_edges_created: u64,
    /// Total spike propagation events
    pub(crate) propagation_events: u64,
    /// Sum of |w| delivered across all propagations
    pub(crate) propagation_energy: f64,
    /// WTA lateral inhibition suppressions
    pub(crate) wta_suppressions: u64,
    /// Neurons evicted from active set (below epsilon)
    pub(crate) evictions: u64,
    /// Neurons woken into active set via propagation
    pub(crate) wakeups: u64,
    /// Max active set size in window
    pub(crate) max_active: usize,
    /// Min active set size in window
    pub(crate) min_active: usize,

    // ── Soma distribution (active neurons only) ─────────────────────
    pub(crate) soma_min: f32,
    pub(crate) soma_max: f32,
    pub(crate) soma_p90: f32,
    pub(crate) soma_mean_active: f32,

    // ── Equilibrium-derived parameters ──────────────────────────────
    pub(crate) threshold_floor: f32,
    pub(crate) ltp_rate: f32,
    pub(crate) ltd_rate: f32,
    pub(crate) noise_amp: f32,
    pub(crate) input_strength: f32,
    // ── T1.5 measurement layer (emitted, never actuate) ────────────────
    /// EMA-smoothed branching ratio σ (window wakeups/fired, physics.rs equilibrium update).
    pub(crate) smoothed_branching_ratio: f32,
    /// EMA-smoothed edge growth rate (new_edges per fired, physics.rs).
    pub(crate) smoothed_edge_growth: f32,
    /// Whole-window firing-event count — the denominator of the raw σ estimate
    /// (σ_raw = wakeups / window_fired). Distinct from fired_count (per-neuron, 100-tick).
    pub(crate) window_fired: u64,
    pub(crate) sleeping: bool,
    pub(crate) replay_candidates: u32,
    pub(crate) replay_replayed: u32,
    pub(crate) replay_overlap: f32,
    pub(crate) replay_novelty: f32,
    pub(crate) replay_diversity: f32,
    pub(crate) replay_plasticity_delta: f32,

    // ── Event-specific payload ──────────────────────────────────────
    /// Extra data for events (e.g., sleep reason, neurogenesis count)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) detail: Option<String>,
}

pub(crate) struct DiagLogger {
    pub(crate) writer: std::io::BufWriter<std::fs::File>,
}

impl DiagLogger {
    /// Open or create a log file. If `fresh` is true, always create a new
    /// timestamped log. Otherwise, find the most recent log to append to.
    pub(crate) fn open(fresh: bool) -> io::Result<Self> {
        let _ = fs::create_dir_all(LOG_DIR);

        let path = if fresh {
            Self::new_log_path()
        } else {
            // Try to find the most recent log file to append to
            Self::latest_log().unwrap_or_else(Self::new_log_path)
        };

        let file = OpenOptions::new()
            .create(true).append(true).open(&path)?;
        let writer = std::io::BufWriter::new(file);
        println!("[log] diagnostics → {path}");
        Ok(Self { writer })
    }

    fn new_log_path() -> String {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let secs = now.as_secs();
        // Format as YYYYMMDD_HHMMSS using simple arithmetic (no chrono dep)
        let s = secs % 60;
        let m = (secs / 60) % 60;
        let h = (secs / 3600) % 24;
        let days = secs / 86400;
        // Approximate date (good enough for filenames)
        let (y, mo, d) = days_to_ymd(days);
        format!("{LOG_DIR}/brain_{y:04}{mo:02}{d:02}_{h:02}{m:02}{s:02}.jsonl")
    }

    pub(crate) fn latest_log() -> Option<String> {
        let dir = fs::read_dir(LOG_DIR).ok()?;
        let mut logs: Vec<String> = dir.filter_map(|e| {
            let e = e.ok()?;
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("brain_") && name.ends_with(".jsonl") {
                Some(format!("{LOG_DIR}/{name}"))
            } else { None }
        }).collect();
        logs.sort();
        logs.pop()
    }

    pub(crate) fn write(&mut self, entry: &LogEntry) {
        use std::io::Write;
        if let Ok(json) = serde_json::to_string(entry) {
            let _ = writeln!(self.writer, "{json}");
            let _ = self.writer.flush();
        }
    }

    /// Write a compact per-tick line. Buffered — no flush (fast).
    pub(crate) fn write_tick(&mut self, tick: u32, ts: &crate::types::TickStats, active: usize) {
        use std::io::Write;
        let _ = writeln!(self.writer,
            r#"{{"e":"tick","t":{},"f":{},"p":{},"pe":{:.2},"ltp":{},"ltd":{},"ne":{},"wta":{},"ev":{},"wu":{},"a":{}}}"#,
            tick, ts.fired, ts.propagation_events, ts.propagation_energy,
            ts.ltp_events, ts.ltd_events, ts.new_edges,
            ts.wta_suppressions, ts.evictions, ts.wakeups, active);
    }

    /// Write a one-off event line. Flushed immediately.
    pub(crate) fn write_event(&mut self, tick: u32, event: &str, detail: &str) {
        use std::io::Write;
        // Escape quotes in detail for valid JSON
        let safe = detail.replace('\\', "\\\\").replace('"', "\\\"");
        let _ = writeln!(self.writer,
            r#"{{"e":"{}","t":{},"d":"{}"}}"#,
            event, tick, safe);
        let _ = self.writer.flush();
    }

    pub(crate) fn entry_from_diag(diag: &DiagSnapshot, event: &str, detail: Option<String>) -> LogEntry {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let secs = now.as_secs();
        let s = secs % 60;
        let m = (secs / 60) % 60;
        let h = (secs / 3600) % 24;
        let days = secs / 86400;
        let (y, mo, d) = days_to_ymd(days);

        let excitatory = diag.node_count.saturating_sub(diag.inhibitory_count);
        let ei_ratio = if diag.inhibitory_count > 0 {
            excitatory as f32 / diag.inhibitory_count as f32
        } else { 0.0 };

        LogEntry {
            ts: format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z"),
            tick: diag.tick,
            event: event.to_string(),
            node_count: diag.node_count,
            active_count: diag.active_count,
            fired_count: diag.recently_fired,
            firing_rate: diag.firing_rate,
            refractory_count: diag.refractory_count,
            total_edges: diag.total_edges,
            edge_arena_used: diag.edge_arena_used,
            mean_edge_count: diag.mean_edge_count,
            mean_weight: diag.mean_weight,
            positive_edges: diag.positive_edges,
            negative_edges: diag.negative_edges,
            ei_ratio,
            mean_membrane: diag.mean_membrane,
            mean_threshold: diag.mean_threshold,
            dopamine: diag.dopamine,
            acetylcholine: diag.acetylcholine,
            norepinephrine: diag.norepinephrine,
            serotonin: diag.serotonin,
            sleep_pressure: diag.sleep_pressure,
            active_set_hash: diag.active_set_hash,
            active_set_recurrence: diag.active_set_recurrence,
            embedding_drift_mean: diag.embedding_drift_mean,
            orphan_count: diag.orphan_count,
            dead_count: diag.dead_count,
            sentences_ingested: diag.sentences_ingested,
            words_ingested: diag.words_ingested,
            unique_words: diag.unique_words,
            queue_depth: diag.queue_depth,
            ltp_events: diag.window.ltp_events,
            ltd_events: diag.window.ltd_events,
            new_edges_created: diag.window.new_edges,
            propagation_events: diag.window.propagation_events,
            propagation_energy: diag.window.propagation_energy,
            wta_suppressions: diag.window.wta_suppressions,
            evictions: diag.window.evictions,
            wakeups: diag.window.wakeups,
            max_active: diag.window.max_active,
            min_active: diag.window.min_active,
            soma_min: diag.soma_min,
            soma_max: diag.soma_max,
            soma_p90: diag.soma_p90,
            soma_mean_active: diag.soma_mean_active,
            threshold_floor: diag.threshold_floor,
            ltp_rate: diag.ltp_rate,
            ltd_rate: diag.ltd_rate,
            noise_amp: diag.noise_amp,
            input_strength: diag.input_strength,
            smoothed_branching_ratio: diag.smoothed_branching_ratio,
            smoothed_edge_growth: diag.smoothed_edge_growth,
            window_fired: diag.window.fired,
            sleeping: diag.sleeping,
            replay_candidates: diag.replay_candidates,
            replay_replayed: diag.replay_replayed,
            replay_overlap: diag.replay_overlap,
            replay_novelty: diag.replay_novelty,
            replay_diversity: diag.replay_diversity,
            replay_plasticity_delta: diag.replay_plasticity_delta,
            detail,
        }
    }
}

#[cfg(test)]
mod t15_tests {
    use super::*;

    /// T1.5 Part A: the measurement layer must reach the JSONL. σ, edge growth and
    /// the window firing denominator are emitted verbatim from the snapshot.
    #[test]
    fn entry_from_diag_emits_t15_measurement_fields() {
        let mut diag = DiagSnapshot::default();
        diag.smoothed_branching_ratio = 0.87;
        diag.smoothed_edge_growth = 0.12;
        diag.window.fired = 4242;
        let entry = DiagLogger::entry_from_diag(&diag, "sample", None);
        assert!((entry.smoothed_branching_ratio - 0.87).abs() < 1e-6);
        assert!((entry.smoothed_edge_growth - 0.12).abs() < 1e-6);
        assert_eq!(entry.window_fired, 4242);
        let json = serde_json::to_string(&entry).unwrap();
        assert!(json.contains("\"smoothed_branching_ratio\""));
        assert!(json.contains("\"smoothed_edge_growth\""));
        assert!(json.contains("\"window_fired\":4242"));
    }

    /// Regression guard: build_diag leaves the T1.5 fields at zero — they are only
    /// ever filled by apply_sample_telemetry from EquilibriumState at sample time.
    #[test]
    fn default_diag_snapshot_t15_fields_are_zero() {
        let diag = DiagSnapshot::default();
        assert_eq!(diag.smoothed_branching_ratio, 0.0);
        assert_eq!(diag.smoothed_edge_growth, 0.0);
    }
}
