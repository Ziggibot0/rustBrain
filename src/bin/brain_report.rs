//! Brain Report — reads the omnipotent log and tells you what happened.
//!
//! Usage:
//!   cargo run --release --bin brain_report           # latest log
//!   cargo run --release --bin brain_report -- <file> # specific log

use std::{fs, io::BufRead, path::PathBuf};

fn main() {
    let path = match std::env::args().nth(1) {
        Some(p) => PathBuf::from(p),
        None => find_latest_log().expect("no log files in logs/"),
    };

    eprintln!("Reading {}", path.display());

    let file = fs::File::open(&path).expect("cannot open log");
    let reader = std::io::BufReader::new(file);

    let mut ticks = 0u64;
    let mut tick_first = u32::MAX;
    let mut tick_last = 0u32;

    // Per-tick accumulators
    let mut total_fired = 0u64;
    let mut total_prop = 0u64;
    let mut _total_prop_e = 0.0f64;
    let mut total_ltp = 0u64;
    let mut total_ltd = 0u64;
    let mut total_new_edges = 0u64;
    let mut total_wta = 0u64;
    let mut total_evictions = 0u64;
    let mut total_wakeups = 0u64;
    let mut max_active = 0usize;
    let mut min_active = usize::MAX;
    let mut sum_active = 0u64;

    // Firing distribution (for percentiles)
    let mut fired_values: Vec<usize> = Vec::new();
    let mut active_values: Vec<usize> = Vec::new();

    // Events
    let mut inputs: Vec<(u32, String)> = Vec::new();
    let mut speaks: Vec<(u32, String)> = Vec::new();
    let mut sleeps: Vec<(u32, String)> = Vec::new();
    let mut neurogenesis: Vec<(u32, String)> = Vec::new();
    let mut boots: Vec<(u32, String)> = Vec::new();
    let mut census_count = 0u64;

    // Last census values (for summary)
    let mut last_node_count = 0usize;
    let mut last_mean_weight = 0.0f32;
    let mut last_mean_threshold = 0.0f32;
    let mut last_ei_ratio = 0.0f32;
    let mut last_firing_rate = 0.0f32;
    let mut last_threshold_floor = 0.0f32;
    let mut last_ltp_rate = 0.0f32;
    let mut last_ltd_rate = 0.0f32;
    let mut last_sleep_pressure = 0.0f32;
    let mut last_dopamine = 0.0f32;
    let mut last_norepinephrine = 0.0f32;
    let mut last_acetylcholine = 0.0f32;

    // Track weight/threshold over time for drift detection
    let mut weight_history: Vec<f32> = Vec::new();
    let mut threshold_history: Vec<f32> = Vec::new();

    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => continue,
        };
        if line.trim().is_empty() { continue; }

        let v: serde_json::Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => continue,
        };

        let event = v.get("e").and_then(|e| e.as_str())
            .or_else(|| v.get("event").and_then(|e| e.as_str()))
            .unwrap_or("");

        match event {
            "tick" => {
                ticks += 1;
                let t = v["t"].as_u64().unwrap_or(0) as u32;
                if t < tick_first { tick_first = t; }
                if t > tick_last { tick_last = t; }

                let f = v["f"].as_u64().unwrap_or(0) as usize;
                let p = v["p"].as_u64().unwrap_or(0);
                let pe = v["pe"].as_f64().unwrap_or(0.0);
                let ltp = v["ltp"].as_u64().unwrap_or(0);
                let ltd = v["ltd"].as_u64().unwrap_or(0);
                let ne = v["ne"].as_u64().unwrap_or(0);
                let wta = v["wta"].as_u64().unwrap_or(0);
                let ev = v["ev"].as_u64().unwrap_or(0);
                let wu = v["wu"].as_u64().unwrap_or(0);
                let a = v["a"].as_u64().unwrap_or(0) as usize;

                total_fired += f as u64;
                total_prop += p;
                _total_prop_e += pe;
                total_ltp += ltp;
                total_ltd += ltd;
                total_new_edges += ne;
                total_wta += wta;
                total_evictions += ev;
                total_wakeups += wu;
                if a > max_active { max_active = a; }
                if a < min_active { min_active = a; }
                sum_active += a as u64;

                fired_values.push(f);
                active_values.push(a);
            }
            "input" => {
                let t = v["t"].as_u64().unwrap_or(0) as u32;
                let d = v["d"].as_str().unwrap_or("").to_string();
                inputs.push((t, d));
            }
            "speak" => {
                let t = v["t"].as_u64().unwrap_or(0) as u32;
                let d = v["d"].as_str().unwrap_or("").to_string();
                speaks.push((t, d));
            }
            "sleep_start" | "sleep_end" => {
                let t = v.get("t").or(v.get("tick")).and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                let d = v.get("d").or(v.get("detail")).and_then(|x| x.as_str()).unwrap_or("").to_string();
                sleeps.push((t, format!("{}: {}", event, d)));
            }
            "neurogenesis" => {
                let t = v.get("t").or(v.get("tick")).and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                let d = v.get("d").or(v.get("detail")).and_then(|x| x.as_str()).unwrap_or("").to_string();
                neurogenesis.push((t, d));
            }
            "boot" => {
                let t = v.get("t").or(v.get("tick")).and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                let d = v.get("d").or(v.get("detail")).and_then(|x| x.as_str()).unwrap_or("").to_string();
                boots.push((t, d));
            }
            "sample" => {
                census_count += 1;
                last_node_count = v["node_count"].as_u64().unwrap_or(0) as usize;
                last_mean_weight = v["mean_weight"].as_f64().unwrap_or(0.0) as f32;
                last_mean_threshold = v["mean_threshold"].as_f64().unwrap_or(0.0) as f32;
                last_ei_ratio = v["ei_ratio"].as_f64().unwrap_or(0.0) as f32;
                last_firing_rate = v["firing_rate"].as_f64().unwrap_or(0.0) as f32;
                last_threshold_floor = v["threshold_floor"].as_f64().unwrap_or(0.0) as f32;
                last_ltp_rate = v["ltp_rate"].as_f64().unwrap_or(0.0) as f32;
                last_ltd_rate = v["ltd_rate"].as_f64().unwrap_or(0.0) as f32;
                last_sleep_pressure = v["sleep_pressure"].as_f64().unwrap_or(0.0) as f32;
                last_dopamine = v["dopamine"].as_f64().unwrap_or(0.0) as f32;
                last_norepinephrine = v["norepinephrine"].as_f64().unwrap_or(0.0) as f32;
                last_acetylcholine = v["acetylcholine"].as_f64().unwrap_or(0.0) as f32;
                
                weight_history.push(last_mean_weight);
                threshold_history.push(last_mean_threshold);
            }
            _ => {}
        }
    }

    if min_active == usize::MAX { min_active = 0; }

    // ── Percentiles ──────────────────────────────────────────────────
    fired_values.sort_unstable();
    active_values.sort_unstable();
    let p = |vals: &[usize], pct: usize| -> usize {
        if vals.is_empty() { return 0; }
        vals[(vals.len() * pct / 100).min(vals.len() - 1)]
    };

    // ── Print report ─────────────────────────────────────────────────
    println!("═══════════════════════════════════════════════════════════");
    println!("  Brain Report — {}", path.display());
    println!("═══════════════════════════════════════════════════════════");
    println!();

    if !boots.is_empty() {
        for (t, d) in &boots {
            println!("  Boot at tick {}: {}", t, d);
        }
        println!();
    }

    println!("── Ticks ─────────────────────────────────────────────────");
    println!("  Recorded ticks:  {}", ticks);
    println!("  Tick range:      {} → {} (span: {})", tick_first, tick_last, tick_last.saturating_sub(tick_first));
    println!("  Census samples:  {}", census_count);
    println!();

    println!("── Physics ───────────────────────────────────────────────");
    if ticks > 0 {
        let mean_fired = total_fired as f64 / ticks as f64;
        let mean_active = sum_active as f64 / ticks as f64;
        let branching = if total_fired > 0 { total_wakeups as f64 / total_fired as f64 } else { 0.0 };
        let ltp_frac = if total_ltp + total_ltd > 0 {
            total_ltp as f64 / (total_ltp + total_ltd) as f64
        } else { 0.0 };
        let prop_per_fired = if total_fired > 0 { total_prop as f64 / total_fired as f64 } else { 0.0 };

        println!("  Fired/tick:      mean {:.1}  median {}  p5 {}  p95 {}  [{}..{}]",
            mean_fired, p(&fired_values, 50), p(&fired_values, 5), p(&fired_values, 95),
            fired_values.first().copied().unwrap_or(0), fired_values.last().copied().unwrap_or(0));
        println!("  Active/tick:     mean {:.0}  [{}..{}]", mean_active, min_active, max_active);
        println!("  Propagation:     total {}  per-fired {:.2}", total_prop, prop_per_fired);
        println!("  Branching:       {:.3} (wakeups/fired)  target: ~1.0", branching);
        println!("  STDP:            LTP={}  LTD={}  ratio={:.2}  new_edges={}", total_ltp, total_ltd, ltp_frac, total_new_edges);
        println!("  WTA:             {} suppressions", total_wta);
        println!("  Evictions:       {}  Wakeups: {}", total_evictions, total_wakeups);
    } else {
        println!("  (no tick data — brain may have been idle)");
    }
    println!();

    if census_count > 0 {
        println!("── Last Census ───────────────────────────────────────────");
        println!("  Nodes:           {}", last_node_count);
        println!("  Mean weight:     {:.4}", last_mean_weight);
        println!("  Mean threshold:  {:.4}", last_mean_threshold);
        println!("  E/I ratio:       {:.2}", last_ei_ratio);
        println!("  Firing rate:     {:.4}", last_firing_rate);
        println!();

        println!("── Equilibrium State ─────────────────────────────────────");
        println!("  Threshold floor: {:.4}", last_threshold_floor);
        println!("  LTP rate:        {:.5}", last_ltp_rate);
        println!("  LTD rate:        {:.5}", last_ltd_rate);
        println!("  Sleep pressure:  {:.2}", last_sleep_pressure);
        println!();

        println!("── Neuromodulators ───────────────────────────────────────");
        println!("  Dopamine:        {:.3}", last_dopamine);
        println!("  Norepinephrine:  {:.3}", last_norepinephrine);
        println!("  Acetylcholine:   {:.3}", last_acetylcholine);
        println!();

        if weight_history.len() >= 2 {
            let weight_first = weight_history.first().copied().unwrap_or(0.0);
            let weight_last = weight_history.last().copied().unwrap_or(0.0);
            let weight_drift_pct = if weight_first.abs() > 1e-6 {
                (weight_last - weight_first) / weight_first * 100.0
            } else { 0.0 };
            let thresh_first = threshold_history.first().copied().unwrap_or(0.0);
            let thresh_last = threshold_history.last().copied().unwrap_or(0.0);
            let thresh_drift_pct = if thresh_first.abs() > 1e-6 {
                (thresh_last - thresh_first) / thresh_first * 100.0
            } else { 0.0 };

            println!("── Parameter Drift ───────────────────────────────────────");
            println!("  Mean weight:     {:.4} → {:.4} ({:+.1}%)",
                weight_first, weight_last, weight_drift_pct);
            println!("  Mean threshold:  {:.4} → {:.4} ({:+.1}%)",
                thresh_first, thresh_last, thresh_drift_pct);
            println!();
        }
    }

    println!("── Inputs ({}) ────────────────────────────────────────────", inputs.len());
    for (t, d) in &inputs {
        println!("  tick {}: {}", t, d);
    }
    println!();

    println!("── Speech ({}) ────────────────────────────────────────────", speaks.len());
    for (t, d) in &speaks {
        println!("  tick {}: {}", t, d);
    }
    println!();

    if !sleeps.is_empty() {
        println!("── Sleep ({}) ─────────────────────────────────────────────", sleeps.len());
        for (t, d) in &sleeps {
            println!("  tick {}: {}", t, d);
        }
        println!();
    }

    if !neurogenesis.is_empty() {
        println!("── Neurogenesis ({}) ─────────────────────────────────────", neurogenesis.len());
        for (t, d) in &neurogenesis {
            println!("  tick {}: {}", t, d);
        }
        println!();
    }

    // ── Issues ───────────────────────────────────────────────────────
    let mut issues: Vec<String> = Vec::new();

    if ticks > 0 {
        let mean_fired = total_fired as f64 / ticks as f64;
        let branching = if total_fired > 0 { total_wakeups as f64 / total_fired as f64 } else { 0.0 };

        if mean_fired < 1.0 && ticks > 100 {
            issues.push(format!("CRITICAL: Mean fired/tick = {:.1} — almost no neurons firing", mean_fired));
        }
        if total_prop == 0 && total_fired > 100 {
            issues.push("CRITICAL: Zero propagation events despite firing — spikes don't spread".into());
        }
        if branching < 0.3 && total_fired > 100 {
            issues.push(format!("CRITICAL: Branching ratio {:.3} — subcritical (target ~1.0)", branching));
        } else if branching > 3.0 {
            issues.push(format!("WARN: Branching ratio {:.1} — supercritical (runaway excitation)", branching));
        }
        if total_ltp == 0 && total_ltd == 0 && ticks > 100 {
            issues.push("WARN: Zero STDP events — no learning happening".into());
        }
    }

    // Equilibrium health checks
    if census_count > 0 {
        if last_threshold_floor < 0.01 {
            issues.push(format!("WARN: Threshold floor very low ({:.4}) — neurons may fire continuously", last_threshold_floor));
        }
        if last_threshold_floor > 1.0 {
            issues.push(format!("WARN: Threshold floor very high ({:.2}) — neurons may never fire", last_threshold_floor));
        }
        if last_ei_ratio < 2.5 {
            issues.push(format!("WARN: E/I ratio {:.2} below target 3:1 — too many inhibitory neurons", last_ei_ratio));
        } else if last_ei_ratio > 5.0 {
            issues.push(format!("WARN: E/I ratio {:.2} above healthy range — insufficient inhibition", last_ei_ratio));
        }
        if last_sleep_pressure < 0.1 && ticks > 1000 {
            issues.push("WARN: Sleep pressure near zero — STDP may not be driving homeostatic sleep".into());
        }

        // Weight drift check
        if weight_history.len() >= 2 {
            let weight_first = weight_history.first().copied().unwrap_or(0.0);
            let weight_last = weight_history.last().copied().unwrap_or(0.0);
            if weight_first.abs() > 1e-6 {
                let drift_pct = ((weight_last - weight_first) / weight_first * 100.0).abs();
                if drift_pct > 50.0 {
                    issues.push(format!("WARN: Mean weight drifted {:.1}% — network may be unstable", drift_pct));
                }
            }
        }
    }

    for (_, d) in &speaks {
        if d.contains("silent=true") {
            issues.push(format!("Speech was silent: {}", d));
        }
        // Parse latency
        if let Some(start) = d.find("latency_us=") {
            let rest = &d[start + 11..];
            if let Some(end) = rest.find(' ') {
                if let Ok(us) = rest[..end].parse::<u64>() {
                    if us > 1_000_000 {
                        issues.push(format!("Speech took {:.1}s (latency_us={})", us as f64 / 1e6, us));
                    }
                }
            }
        }
    }

    if !issues.is_empty() {
        println!("── Issues ({}) ──────────────────────────────────────────", issues.len());
        for issue in &issues {
            println!("  • {}", issue);
        }
        println!();
    } else {
        println!("── No issues detected ────────────────────────────────────");
        println!();
    }
}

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
