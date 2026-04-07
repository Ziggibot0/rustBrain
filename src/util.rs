// ── Pure utility functions ─────────────────────────────────────────────
// No dependencies on Node, Edge, BrainConfig, or any main.rs types.
// Only depends on constants (DIM) and std.

use crate::constants::*;

pub(crate) fn rand_u32() -> u32 {
    use std::cell::Cell;
    thread_local! { static S: Cell<u64> = Cell::new(0x12345678abcdef01); }
    S.with(|s| {
        let mut x = s.get();
        x ^= x << 13; x ^= x >> 7; x ^= x << 17;
        s.set(x); x as u32
    })
}
pub(crate) fn rand_f32() -> f32 { rand_u32() as f32 / u32::MAX as f32 }
pub(crate) fn rand_usize(n: usize) -> usize { (rand_u32() as usize) % n.max(1) }

pub(crate) fn hash64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes { h ^= b as u64; h = h.wrapping_mul(0x100000001b3); }
    h
}

/// Character-trigram hashing → DIM-dimensional embedding.
pub(crate) fn text_to_pos(text: &str) -> [f32; DIM] {
    let mut v = [0.0f32; DIM];
    let low = text.to_lowercase();
    let b = low.as_bytes();
    if b.len() < 3 {
        let h = hash64(b);
        for i in 0..DIM {
            v[i] = ((h.wrapping_mul(i as u64 + 1)) as f32 * 1e-18).sin();
        }
    } else {
        for w in b.windows(3) {
            let h = hash64(w);
            for k in 0..8u64 {
                let dim = h.wrapping_mul(k.wrapping_mul(0x517cc1b727220a95).wrapping_add(1))
                    as usize % DIM;
                let sign = if (h >> (k + 3)) & 1 == 0 { 1.0f32 } else { -1.0 };
                v[dim] += sign;
            }
        }
    }
    let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-9 { for x in v.iter_mut() { *x /= norm; } }
    v
}

pub(crate) fn cosine(a: &[f32; DIM], b: &[f32; DIM]) -> f32 {
    let mut d = 0.0f32;
    for i in 0..DIM { d += a[i] * b[i]; }
    d
}

/// Split text into sentences at natural boundaries (., !, ?, ;, newlines).
/// Returns non-empty trimmed sentences. A single short clause (no boundary
/// punctuation) is returned as-is — this handles greetings like "hello".
pub(crate) fn split_sentences(text: &str) -> Vec<String> {
    let mut sentences = Vec::new();
    let mut start = 0;
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'.' || b == b'!' || b == b'?' || b == b';' || b == b'\n' {
            let s = text[start..=i].trim();
            if !s.is_empty() {
                sentences.push(s.to_string());
            }
            start = i + 1;
        }
    }
    // Trailing text after last boundary
    if start < text.len() {
        let s = text[start..].trim();
        if !s.is_empty() {
            sentences.push(s.to_string());
        }
    }
    if sentences.is_empty() {
        let t = text.trim();
        if !t.is_empty() {
            sentences.push(t.to_string());
        }
    }
    sentences
}

pub(crate) fn extract_trigrams(word: &str) -> Vec<String> {
    let padded = format!("_{}_", word.to_lowercase());
    let b = padded.as_bytes();
    if b.len() < 3 {
        return vec![padded];
    }
    b.windows(3)
        .map(|w| String::from_utf8_lossy(w).into_owned())
        .collect()
}

/// Sample one index from `candidates` weighted by activation using
/// Gumbel-max trick: draw uniform noise, apply temperature scaling,
/// pick argmax. This is mathematically equivalent to sampling from a
/// softmax distribution — biological analog: Poisson firing rate ∝ activation.
pub(crate) fn gumbel_sample(candidates: &[(usize, f32)], temp: f32, rng_seed: u32) -> Option<usize> {
    if candidates.is_empty() { return None; }
    // Simple LCG for determinism-free noise without pulling in rand crate
    let mut state = rng_seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    let mut best_idx = 0;
    let mut best_score = f32::NEG_INFINITY;
    for (k, &(idx, act)) in candidates.iter().enumerate() {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        // Map state to (0,1) uniform
        let u = (state >> 8) as f32 / (1u32 << 24) as f32;
        // Gumbel noise: -ln(-ln(u))
        let g = -(-(u.max(1e-9)).ln()).ln();
        // Score = (activation / temperature) + Gumbel noise
        let score = (act / temp) + g;
        if k == 0 || score > best_score {
            best_score = score;
            best_idx = idx;
        }
    }
    Some(best_idx)
}

/// Parse a media node label like "~aud:12.4s@kaqFzbe0D3A" into (timestamp_s, source).
pub(crate) fn parse_media_label(label: &str) -> Option<(f32, &str)> {
    // Format: ~aud:12.4s@SOURCE or ~vis:8.0s@SOURCE
    let after_colon = label.find(':').map(|i| &label[i+1..])?;
    let at_pos = after_colon.find('@')?;
    let ts_str = &after_colon[..at_pos].trim_end_matches('s');
    let source = &after_colon[at_pos+1..];
    let ts: f32 = ts_str.parse().ok()?;
    Some((ts, source))
}

/// Convert days since epoch to (year, month, day) — no chrono dependency.
pub(crate) fn days_to_ymd(days_since_epoch: u64) -> (u64, u64, u64) {
    // Algorithm from Howard Hinnant (public domain)
    let z = days_since_epoch as i64 + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe/1461 + doe/36524 - doe/146097) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365*yoe + yoe/4 - yoe/100);
    let mp = (5*doy + 2) / 153;
    let d = doy - (153*mp + 2)/5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y } as u64;
    (y, m, d)
}
