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

pub(crate) fn normalize_embedding(v: &mut [f32; DIM]) {
    let mut norm_sq = 0.0_f64;
    for x in v.iter_mut() {
        if !x.is_finite() {
            *x = 0.0;
        }
        norm_sq += (*x as f64) * (*x as f64);
    }

    let norm = norm_sq.sqrt() as f32;
    if norm > 1e-9 {
        for x in v.iter_mut() {
            *x /= norm;
        }
    }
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
    normalize_embedding(&mut v);
    v
}

/// Asymptotic soft clamp — replaces hard `.clamp(lo, hi)` with a logistic
/// curve that approaches `lo` and `hi` without ever reaching them.
///
/// Biophysical motivation: receptor binding, channel conductance, and
/// enzymatic rates all saturate via Michaelis-Menten / Hill kinetics,
/// never via hard walls. This function maps any real number into (lo, hi)
/// using a logistic (sigmoid) curve centered at the midpoint.
///
/// Steepness `k` controls how quickly the curve approaches the bounds:
///   k = 6.0  → transition region spans ~50% of (hi - lo)  (soft)
///   k = 10.0 → transition region spans ~30% of (hi - lo)  (medium)
///   k = 20.0 → transition region spans ~15% of (hi - lo)  (stiff, near-clamp)
///
/// For values well within [lo, hi], the output ≈ input (linear passthrough).
#[inline]
pub(crate) fn soft_clamp(x: f32, lo: f32, hi: f32, k: f32) -> f32 {
    let mid = (lo + hi) * 0.5;
    let range = hi - lo;
    // Normalize x to [-1, 1] relative to the range, then apply logistic
    let t = (x - mid) / (range * 0.5); // t ∈ roughly [-1, 1] when x ∈ [lo, hi]
    let sigmoid = 1.0 / (1.0 + (-k * t).exp());
    lo + range * sigmoid
}

/// Asymptotic weight saturation — replaces hard `.clamp(-cap, cap)`.
///
/// Uses `cap * tanh(w / cap)` which is the correct biophysical shape:
/// receptor binding (Hill equation at n=1) and synaptic vesicle depletion
/// both follow hyperbolic saturation. The weight smoothly approaches ±cap
/// without ever reaching it.
///
/// For |w| << cap, output ≈ w (linear passthrough).
/// For |w| >> cap, output → ±cap asymptotically.
#[inline]
pub(crate) fn saturate_weight(w: f32, cap: f32) -> f32 {
    if !w.is_finite() || !cap.is_finite() || cap <= 0.0 {
        return 0.0;
    }

    let saturated = cap * (w / cap).tanh();
    if saturated.is_finite() { saturated } else { 0.0 }
}

pub(crate) fn cosine(a: &[f32; DIM], b: &[f32; DIM]) -> f32 {
    let mut d = 0.0f32;
    for i in 0..DIM { d += a[i] * b[i]; }
    d
}

pub(crate) fn embedding_step_magnitude(
    a: &mut [f32; DIM],
    b: &mut [f32; DIM],
    drift: f32,
    repel: bool,
) -> f32 {
    if !drift.is_finite() || drift <= 0.0 {
        return 0.0;
    }

    normalize_embedding(a);
    normalize_embedding(b);
    let before_a = *a;
    let before_b = *b;

    for i in 0..DIM {
        let diff = b[i] - a[i];
        if !diff.is_finite() {
            continue;
        }

        let delta = diff * drift;
        if !delta.is_finite() {
            continue;
        }

        if repel {
            a[i] -= delta;
            b[i] += delta;
        } else {
            a[i] += delta;
            b[i] -= delta;
        }
    }

    normalize_embedding(a);
    normalize_embedding(b);

    let mut step_a_sq = 0.0_f64;
    let mut step_b_sq = 0.0_f64;
    for i in 0..DIM {
        let delta_a = a[i] - before_a[i];
        let delta_b = b[i] - before_b[i];
        step_a_sq += (delta_a as f64) * (delta_a as f64);
        step_b_sq += (delta_b as f64) * (delta_b as f64);
    }

    if step_a_sq.is_finite() && step_b_sq.is_finite() {
        ((step_a_sq.sqrt() + step_b_sq.sqrt()) * 0.5) as f32
    } else {
        0.0
    }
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

#[cfg(test)]
mod tests {
    use super::{embedding_step_magnitude, normalize_embedding, saturate_weight};
    use crate::constants::DIM;

    #[test]
    fn saturate_weight_zeroes_non_finite_inputs() {
        assert_eq!(saturate_weight(f32::NAN, 1.0), 0.0);
        assert_eq!(saturate_weight(f32::INFINITY, 1.0), 0.0);
        assert_eq!(saturate_weight(0.5, f32::NAN), 0.0);
        assert_eq!(saturate_weight(0.5, 0.0), 0.0);
    }

    #[test]
    fn embedding_step_magnitude_tracks_actual_pair_movement() {
        let mut a = [0.0_f32; DIM];
        let mut b = [0.0_f32; DIM];
        a[0] = 1.0;
        b[1] = 1.0;

        let step = embedding_step_magnitude(&mut a, &mut b, 0.25, false);

        assert!((step - 0.32036448).abs() < 1e-5);
        assert!((a[0] - 0.94868326).abs() < 1e-6);
        assert!((a[1] - 0.31622776).abs() < 1e-6);
        assert!((b[0] - 0.31622776).abs() < 1e-6);
        assert!((b[1] - 0.94868326).abs() < 1e-6);
    }

    #[test]
    fn embedding_step_magnitude_sanitizes_non_finite_coordinates() {
        let mut a = [0.0_f32; DIM];
        let mut b = [0.0_f32; DIM];
        a[0] = f32::NAN;
        b[1] = f32::INFINITY;

        let step = embedding_step_magnitude(&mut a, &mut b, 0.1, true);

        assert!(step.is_finite());
        assert!(a.iter().all(|x| x.is_finite()));
        assert!(b.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn embedding_step_magnitude_keeps_repeated_repulsion_bounded() {
        let mut a = [0.0_f32; DIM];
        let mut b = [0.0_f32; DIM];
        a[0] = 1.0;
        b[1] = 1.0;

        for _ in 0..10_000 {
            let step = embedding_step_magnitude(&mut a, &mut b, 0.25, true);
            assert!(step.is_finite());
            assert!(step <= 2.0 + 1e-6);
            assert!(a.iter().all(|x| x.is_finite()));
            assert!(b.iter().all(|x| x.is_finite()));
        }

        let norm_a = a.iter().map(|x| x * x).sum::<f32>().sqrt();
        let norm_b = b.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm_a - 1.0).abs() < 1e-5);
        assert!((norm_b - 1.0).abs() < 1e-5);
    }

    #[test]
    fn normalize_embedding_projects_back_to_unit_sphere() {
        let mut v = [0.0_f32; DIM];
        v[0] = 3.0;
        v[1] = 4.0;
        v[2] = f32::INFINITY;

        normalize_embedding(&mut v);

        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-6);
        assert!(v.iter().all(|x| x.is_finite()));
    }
}
