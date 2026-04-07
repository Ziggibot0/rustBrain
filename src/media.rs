/// Multimodal sensory input: audio (mel-spectrogram), video (edges, color, flow).
///
/// All feature extraction is CPU-only. ffmpeg CLI handles media decoding.
/// Features are mapped to DIM=256 embeddings using modality-specific hash salts
/// so they naturally occupy different subspaces — binding happens via STDP,
/// not embedding proximity.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crossbeam_channel::Sender;

// Must match main.rs
const DIM: usize = 256;

// ── Audio constants ──────────────────────────────────────────────────
const SAMPLE_RATE: usize = 16000;
const FFT_SIZE: usize = 512;
const HOP_SIZE: usize = 256;
const MEL_BINS: usize = 64;
const MEL_FMIN: f32 = 80.0;
const MEL_FMAX: f32 = 7600.0;
const AUDIO_CHUNK_MS: u64 = 100; // one audio feature per 100ms — phoneme-level resolution
const AUDIO_CHUNK_SAMPLES: usize = SAMPLE_RATE * AUDIO_CHUNK_MS as usize / 1000;

// ── Video constants ──────────────────────────────────────────────────
const VIDEO_FPS: u32 = 2;
const VIDEO_W: usize = 320;
const VIDEO_H: usize = 240;
const VIDEO_FRAME_BYTES: usize = VIDEO_W * VIDEO_H * 3; // RGB24
// HOG (Histogram of Oriented Gradients) — full-frame
const HOG_CELLS_X: usize = 8;
const HOG_CELLS_Y: usize = 8;
const HOG_ORI_BINS: usize = 8;
const HOG_BINS: usize = HOG_CELLS_X * HOG_CELLS_Y * HOG_ORI_BINS; // 512
// Text-strip HOG — bottom 25% of frame (OCR potential)
const TXT_CELLS_X: usize = 16;
const TXT_CELLS_Y: usize = 4;
const TXT_ORI_BINS: usize = 4;
const TXT_HOG_BINS: usize = TXT_CELLS_X * TXT_CELLS_Y * TXT_ORI_BINS; // 256
const COLOR_BINS_PER_CHANNEL: usize = 8;
const COLOR_BINS: usize = COLOR_BINS_PER_CHANNEL * 3; // 24 (H, S, V)
/// L1 sum threshold over HOG bins between consecutive frames.
/// HOG_BINS=512 each [0,1], so max L1=512; ~25 = modest scene change.
const VISUAL_CHANGE_THRESHOLD: f32 = 25.0;

// ── Feature structs ─────────────────────────────────────────────────

#[derive(Clone)]
pub struct AudioFeatures {
    pub mel: [f32; MEL_BINS],
    pub timestamp_ms: u64,
}

#[derive(Clone)]
pub struct VideoFeatures {
    pub hog: [f32; HOG_BINS],
    pub text_hog: [f32; TXT_HOG_BINS],
    pub color_histogram: [f32; COLOR_BINS],
    pub flow_magnitude: f32,
    pub flow_direction: f32,
    pub timestamp_ms: u64,
}

#[derive(Clone)]
pub struct SubtitleEvent {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// A time-aligned sensory frame: all modalities present at one moment.
pub struct SensoryFrame {
    pub timestamp_ms: u64,
    pub audio: Option<AudioFeatures>,
    pub video: Option<VideoFeatures>,
    pub text: Option<String>,
    /// Raw RGB24 frame (VIDEO_W × VIDEO_H × 3 bytes) for live preview.
    pub frame_rgb: Option<Vec<u8>>,
    /// Source file stem (e.g. "kaqFzbe0D3A") for recall playback.
    pub source: String,
}

// ── Mel filterbank (precomputed) ────────────────────────────────────

fn hz_to_mel(hz: f32) -> f32 { 2595.0 * (1.0 + hz / 700.0).log10() }
fn mel_to_hz(mel: f32) -> f32 { 700.0 * (10.0f32.powf(mel / 2595.0) - 1.0) }

pub struct MelFilterbank {
    filters: Vec<Vec<(usize, f32)>>, // per mel bin: list of (fft_bin, weight)
}

impl MelFilterbank {
    pub fn new() -> Self {
        let fft_bins = FFT_SIZE / 2 + 1;
        let mel_min = hz_to_mel(MEL_FMIN);
        let mel_max = hz_to_mel(MEL_FMAX);
        let mut mel_points: Vec<f32> = Vec::with_capacity(MEL_BINS + 2);
        for i in 0..=(MEL_BINS + 1) {
            mel_points.push(mel_min + (mel_max - mel_min) * i as f32 / (MEL_BINS + 1) as f32);
        }
        let hz_points: Vec<f32> = mel_points.iter().map(|&m| mel_to_hz(m)).collect();
        let bin_points: Vec<f32> = hz_points.iter()
            .map(|&hz| hz * FFT_SIZE as f32 / SAMPLE_RATE as f32)
            .collect();

        let mut filters = Vec::with_capacity(MEL_BINS);
        for m in 0..MEL_BINS {
            let left = bin_points[m];
            let center = bin_points[m + 1];
            let right = bin_points[m + 2];
            let mut filter = Vec::new();
            let start = left.floor() as usize;
            let end = (right.ceil() as usize).min(fft_bins - 1);
            for k in start..=end {
                let kf = k as f32;
                let w = if kf <= center {
                    if center == left { 1.0 } else { (kf - left) / (center - left) }
                } else {
                    if right == center { 1.0 } else { (right - kf) / (right - center) }
                };
                if w > 0.0 {
                    filter.push((k, w));
                }
            }
            filters.push(filter);
        }
        Self { filters }
    }

    pub fn apply(&self, spectrum: &[f32]) -> [f32; MEL_BINS] {
        let mut mel = [0.0f32; MEL_BINS];
        for (m, filter) in self.filters.iter().enumerate() {
            let mut sum = 0.0f32;
            for &(k, w) in filter {
                if k < spectrum.len() {
                    sum += spectrum[k] * w;
                }
            }
            // Log-scale mel energy (add small epsilon to avoid log(0))
            mel[m] = (sum + 1e-10).ln();
        }
        mel
    }
}

// ── FFT (radix-2 Cooley-Tukey, in-place) ────────────────────────────

fn hann_window(n: usize, total: usize) -> f32 {
    0.5 * (1.0 - (2.0 * std::f32::consts::PI * n as f32 / (total - 1) as f32).cos())
}

/// In-place radix-2 Cooley-Tukey FFT. n must be a power of two.
fn fft_inplace(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    // Bit-reversal permutation
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 { j ^= bit; bit >>= 1; }
        j ^= bit;
        if i < j { re.swap(i, j); im.swap(i, j); }
    }
    // Butterfly stages
    let mut half = 1usize;
    while half < n {
        let len = half * 2;
        let theta = -std::f32::consts::PI / half as f32;
        let (wcos, wsin) = (theta.cos(), theta.sin());
        for chunk_start in (0..n).step_by(len) {
            let (mut uc, mut us) = (1.0f32, 0.0f32);
            for k in 0..half {
                let tr = re[chunk_start + k + half] * uc - im[chunk_start + k + half] * us;
                let ti = re[chunk_start + k + half] * us + im[chunk_start + k + half] * uc;
                re[chunk_start + k + half] = re[chunk_start + k] - tr;
                im[chunk_start + k + half] = im[chunk_start + k] - ti;
                re[chunk_start + k] += tr;
                im[chunk_start + k] += ti;
                let nc = uc * wcos - us * wsin;
                us = uc * wsin + us * wcos;
                uc = nc;
            }
        }
        half = len;
    }
}

/// Compute magnitude spectrum of a real-valued signal using Cooley-Tukey FFT.
/// n must be a power of two. Returns n/2+1 magnitude values.
fn magnitude_spectrum(samples: &[f32], n: usize) -> Vec<f32> {
    let mut re = vec![0.0f32; n];
    let im = &mut vec![0.0f32; n];
    for i in 0..n {
        re[i] = if i < samples.len() {
            samples[i] * hann_window(i, n)
        } else {
            0.0
        };
    }
    fft_inplace(&mut re, im);
    let half = n / 2 + 1;
    let mut mag = vec![0.0f32; half];
    for k in 0..half {
        mag[k] = (re[k] * re[k] + im[k] * im[k]).sqrt();
    }
    mag
}

/// Process a chunk of audio samples into a single mel-spectrogram vector.
/// Averages across multiple FFT windows within the chunk.
pub fn audio_chunk_to_mel(samples: &[f32], filterbank: &MelFilterbank) -> [f32; MEL_BINS] {
    let mut avg_mel = [0.0f32; MEL_BINS];
    let mut n_frames = 0u32;

    let mut offset = 0;
    while offset + FFT_SIZE <= samples.len() {
        let spectrum = magnitude_spectrum(&samples[offset..offset + FFT_SIZE], FFT_SIZE);
        let mel = filterbank.apply(&spectrum);
        for i in 0..MEL_BINS {
            avg_mel[i] += mel[i];
        }
        n_frames += 1;
        offset += HOP_SIZE;
    }

    if n_frames > 0 {
        for i in 0..MEL_BINS {
            avg_mel[i] /= n_frames as f32;
        }
    }
    avg_mel
}

// ── Audio embedding ─────────────────────────────────────────────────

fn hash64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes { h ^= b as u64; h = h.wrapping_mul(0x100000001b3); }
    h
}

/// Map mel-spectrogram to DIM=256 embedding.
/// Uses audio-specific hash salt so embeddings occupy a different subspace than text.
pub fn audio_to_pos(mel: &[f32; MEL_BINS]) -> [f32; DIM] {
    let mut v = [0.0f32; DIM];
    for (bin_idx, &amplitude) in mel.iter().enumerate() {
        let quant = (amplitude * 4.0).round() as i32;
        let h = hash64(&[
            0xAu8, 0xD0, // audio salt
            bin_idx as u8,
            (quant & 0xFF) as u8,
            ((quant >> 8) & 0xFF) as u8,
        ]);
        for k in 0..4u64 {
            let dim = h.wrapping_mul(k.wrapping_mul(0x9E3779B97F4A7C15).wrapping_add(1))
                as usize % DIM;
            let sign = if (h >> (k + 7)) & 1 == 0 { 1.0f32 } else { -1.0 };
            v[dim] += sign * amplitude.abs().min(10.0);
        }
    }
    let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-9 { for x in v.iter_mut() { *x /= norm; } }
    v
}

/// Generate a dedup key for audio features (quantized mel bins).
pub fn audio_key(mel: &[f32; MEL_BINS]) -> u64 {
    let mut bytes: Vec<u8> = Vec::with_capacity(MEL_BINS + 2);
    bytes.push(0xAu8);
    bytes.push(0xD0);
    for &m in mel.iter() {
        bytes.push((m * 4.0).round().max(-128.0).min(127.0) as i8 as u8);
    }
    hash64(&bytes)
}

/// Short text label for an audio feature node.
pub fn audio_label(timestamp_ms: u64, source: &str) -> String {
    format!("~aud:{:.1}s@{}", timestamp_ms as f64 / 1000.0, source)
}

// ── Video feature extraction ────────────────────────────────────────

/// Convert RGB frame to grayscale.
fn rgb_to_gray(rgb: &[u8], w: usize, h: usize) -> Vec<f32> {
    let mut gray = vec![0.0f32; w * h];
    for i in 0..(w * h) {
        let r = rgb[i * 3] as f32;
        let g = rgb[i * 3 + 1] as f32;
        let b = rgb[i * 3 + 2] as f32;
        gray[i] = 0.299 * r + 0.587 * g + 0.114 * b;
    }
    gray
}

/// Sobel gradient (gx, gy) at each pixel (interior only; border = 0).
fn sobel_gradients(gray: &[f32], w: usize, h: usize) -> (Vec<f32>, Vec<f32>) {
    let mut gx_out = vec![0.0f32; w * h];
    let mut gy_out = vec![0.0f32; w * h];
    for y in 1..(h - 1) {
        for x in 1..(w - 1) {
            let px = |dy: i32, dx: i32| gray[(y as i32 + dy) as usize * w + (x as i32 + dx) as usize];
            let gx = -px(-1,-1) + px(-1,1) - 2.0*px(0,-1) + 2.0*px(0,1) - px(1,-1) + px(1,1);
            let gy = -px(-1,-1) - 2.0*px(-1,0) - px(-1,1) + px(1,-1) + 2.0*px(1,0) + px(1,1);
            gx_out[y * w + x] = gx;
            gy_out[y * w + x] = gy;
        }
    }
    (gx_out, gy_out)
}

/// Compute HOG over a rectangular region [x0..x0+rw, y0..y0+rh] of the frame.
/// `cells_x × cells_y` spatial cells, `ori_bins` unsigned orientation bins.
/// Returns L2-per-cell normalized flat histogram of length cells_x*cells_y*ori_bins.
fn compute_hog(
    gx: &[f32], gy: &[f32], frame_w: usize,
    x0: usize, y0: usize, rw: usize, rh: usize,
    cells_x: usize, cells_y: usize, ori_bins: usize,
) -> Vec<f32> {
    let total = cells_x * cells_y * ori_bins;
    let mut hist = vec![0.0f32; total];

    let cell_w = rw / cells_x;
    let cell_h = rh / cells_y;
    if cell_w == 0 || cell_h == 0 { return hist; }

    for py in 0..rh {
        let fy = y0 + py;
        for px_col in 0..rw {
            let fx = x0 + px_col;
            let idx = fy * frame_w + fx;
            let gx_v = gx[idx];
            let gy_v = gy[idx];
            let mag = (gx_v * gx_v + gy_v * gy_v).sqrt();
            if mag < 1e-6 { continue; }
            // Unsigned orientation: [0, π)
            let angle = gy_v.atan2(gx_v);
            let angle_u = if angle < 0.0 { angle + std::f32::consts::PI } else { angle };
            let bin_f = angle_u * ori_bins as f32 / std::f32::consts::PI;
            let bin = (bin_f as usize).min(ori_bins - 1);
            let cx = (px_col / cell_w).min(cells_x - 1);
            let cy = (py / cell_h).min(cells_y - 1);
            hist[(cy * cells_x + cx) * ori_bins + bin] += mag;
        }
    }

    // L2 normalise per cell
    for cell in 0..(cells_x * cells_y) {
        let start = cell * ori_bins;
        let end = start + ori_bins;
        let norm: f32 = hist[start..end].iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm > 1e-6 {
            for v in &mut hist[start..end] { *v /= norm; }
        }
    }

    hist
}

/// RGB → HSV, bin into histograms.
fn color_histogram(rgb: &[u8], w: usize, h: usize) -> [f32; COLOR_BINS] {
    let mut hist = [0.0f32; COLOR_BINS];
    let n = w * h;
    for i in 0..n {
        let r = rgb[i * 3] as f32 / 255.0;
        let g = rgb[i * 3 + 1] as f32 / 255.0;
        let b = rgb[i * 3 + 2] as f32 / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;

        // Hue
        let hue = if delta < 1e-6 { 0.0 }
            else if max == r { ((g - b) / delta).rem_euclid(6.0) / 6.0 }
            else if max == g { ((b - r) / delta + 2.0) / 6.0 }
            else { ((r - g) / delta + 4.0) / 6.0 };
        let sat = if max < 1e-6 { 0.0 } else { delta / max };
        let val = max;

        let h_bin = ((hue * COLOR_BINS_PER_CHANNEL as f32) as usize).min(COLOR_BINS_PER_CHANNEL - 1);
        let s_bin = ((sat * COLOR_BINS_PER_CHANNEL as f32) as usize).min(COLOR_BINS_PER_CHANNEL - 1);
        let v_bin = ((val * COLOR_BINS_PER_CHANNEL as f32) as usize).min(COLOR_BINS_PER_CHANNEL - 1);

        hist[h_bin] += 1.0;
        hist[COLOR_BINS_PER_CHANNEL + s_bin] += 1.0;
        hist[COLOR_BINS_PER_CHANNEL * 2 + v_bin] += 1.0;
    }
    // Normalize each channel independently
    for ch in 0..3 {
        let start = ch * COLOR_BINS_PER_CHANNEL;
        let end = start + COLOR_BINS_PER_CHANNEL;
        let sum: f32 = hist[start..end].iter().sum();
        if sum > 0.0 {
            for i in start..end { hist[i] /= sum; }
        }
    }
    hist
}

/// Simple block-matching optical flow between two grayscale frames.
/// Returns (mean_magnitude, dominant_direction_radians).
pub fn optical_flow(prev: &[f32], curr: &[f32], w: usize, h: usize) -> (f32, f32) {
    let block = 8;
    let search = 4;
    let mut total_dx = 0.0f32;
    let mut total_dy = 0.0f32;
    let mut total_mag = 0.0f32;
    let mut count = 0u32;

    let blocks_x = w / block;
    let blocks_y = h / block;

    for by in 1..(blocks_y.saturating_sub(1)) {
        for bx in 1..(blocks_x.saturating_sub(1)) {
            let bx0 = bx * block;
            let by0 = by * block;

            let mut best_dx: i32 = 0;
            let mut best_dy: i32 = 0;
            let mut best_sad = f32::MAX;

            for dy in -(search as i32)..=(search as i32) {
                for dx in -(search as i32)..=(search as i32) {
                    let tx = bx0 as i32 + dx;
                    let ty = by0 as i32 + dy;
                    if tx < 0 || ty < 0 || (tx + block as i32) as usize > w || (ty + block as i32) as usize > h {
                        continue;
                    }
                    let mut sad = 0.0f32;
                    for py in 0..block {
                        for px in 0..block {
                            let c = curr[(by0 + py) * w + (bx0 + px)];
                            let p = prev[(ty as usize + py) * w + (tx as usize + px)];
                            sad += (c - p).abs();
                        }
                    }
                    if sad < best_sad {
                        best_sad = sad;
                        best_dx = dx;
                        best_dy = dy;
                    }
                }
            }

            total_dx += best_dx as f32;
            total_dy += best_dy as f32;
            total_mag += ((best_dx * best_dx + best_dy * best_dy) as f32).sqrt();
            count += 1;
        }
    }

    if count == 0 { return (0.0, 0.0); }
    let mean_mag = total_mag / count as f32;
    let mean_dir = (total_dy / count as f32).atan2(total_dx / count as f32);
    (mean_mag, mean_dir)
}

/// Extract all video features from a single RGB frame.
pub fn extract_video_features(
    rgb: &[u8], prev_gray: Option<&[f32]>, timestamp_ms: u64,
) -> (VideoFeatures, Vec<f32>) {
    let gray = rgb_to_gray(rgb, VIDEO_W, VIDEO_H);
    let (gx, gy) = sobel_gradients(&gray, VIDEO_W, VIDEO_H);

    // Full-frame HOG (8×8 cells, 8 orientation bins)
    let hog_vec = compute_hog(&gx, &gy, VIDEO_W, 0, 0, VIDEO_W, VIDEO_H,
        HOG_CELLS_X, HOG_CELLS_Y, HOG_ORI_BINS);
    let mut hog = [0.0f32; HOG_BINS];
    hog.copy_from_slice(&hog_vec);

    // Text-strip HOG — bottom 25% of frame (16×4 cells, 4 orientation bins)
    let txt_y = VIDEO_H * 3 / 4;
    let txt_h = VIDEO_H - txt_y;
    let txt_vec = compute_hog(&gx, &gy, VIDEO_W, 0, txt_y, VIDEO_W, txt_h,
        TXT_CELLS_X, TXT_CELLS_Y, TXT_ORI_BINS);
    let mut text_hog = [0.0f32; TXT_HOG_BINS];
    text_hog.copy_from_slice(&txt_vec);

    let color_hist = color_histogram(rgb, VIDEO_W, VIDEO_H);
    let (flow_mag, flow_dir) = if let Some(prev) = prev_gray {
        optical_flow(prev, &gray, VIDEO_W, VIDEO_H)
    } else {
        (0.0, 0.0)
    };

    let feat = VideoFeatures {
        hog,
        text_hog,
        color_histogram: color_hist,
        flow_magnitude: flow_mag,
        flow_direction: flow_dir,
        timestamp_ms,
    };
    (feat, gray)
}

// ── Video embedding ─────────────────────────────────────────────────

pub fn video_to_pos(feat: &VideoFeatures) -> [f32; DIM] {
    let mut v = [0.0f32; DIM];

    // Full-frame HOG → visual subspace (salt 0xB1, 0xD0)
    for (i, &val) in feat.hog.iter().enumerate() {
        let h = hash64(&[0xB1, 0xD0, (i & 0xFF) as u8, (i >> 8) as u8, (val * 16.0).round() as u8]);
        for k in 0..4u64 {
            let dim = h.wrapping_mul(k.wrapping_mul(0x517cc1b727220a95).wrapping_add(1))
                as usize % DIM;
            let sign = if (h >> (k + 3)) & 1 == 0 { 1.0f32 } else { -1.0 };
            v[dim] += sign * val;
        }
    }

    // Text-strip HOG → text-visual subspace (salt 0xB2, 0xD0)
    for (i, &val) in feat.text_hog.iter().enumerate() {
        let h = hash64(&[0xB2, 0xD0, (i & 0xFF) as u8, (i >> 8) as u8, (val * 16.0).round() as u8]);
        for k in 0..3u64 {
            let dim = h.wrapping_mul(k.wrapping_mul(0x9E3779B97F4A7C15).wrapping_add(1))
                as usize % DIM;
            let sign = if (h >> (k + 5)) & 1 == 0 { 1.0f32 } else { -1.0 };
            v[dim] += sign * val;
        }
    }

    // Color features
    for (i, &val) in feat.color_histogram.iter().enumerate() {
        let h = hash64(&[0xC0, 0x10, i as u8, (val * 16.0).round() as u8]);
        for k in 0..2u64 {
            let dim = h.wrapping_mul(k.wrapping_mul(0x9E3779B97F4A7C15).wrapping_add(1))
                as usize % DIM;
            let sign = if (h >> k) & 1 == 0 { 1.0f32 } else { -1.0 };
            v[dim] += sign * val;
        }
    }

    // Optical flow
    let fh = hash64(&[0xF0, (feat.flow_magnitude * 10.0) as u8, (feat.flow_direction * 10.0) as u8]);
    for k in 0..4usize {
        let dim = (fh as usize + k * 67) % DIM;
        v[dim] += feat.flow_magnitude * ((feat.flow_direction * k as f32).sin());
    }

    let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-9 { for x in v.iter_mut() { *x /= norm; } }
    v
}

pub fn video_key(feat: &VideoFeatures) -> u64 {
    let mut bytes: Vec<u8> = Vec::with_capacity(HOG_BINS + TXT_HOG_BINS / 4 + COLOR_BINS + 2);
    bytes.push(0xB1);
    bytes.push(0xD0);
    // Quantise HOG at 1/16 resolution to get stable dedup keys
    for &e in feat.hog.iter() {
        bytes.push((e * 16.0).round().max(0.0).min(255.0) as u8);
    }
    // Include a coarser digest of text_hog (every 4th bin to save key length)
    for (i, &e) in feat.text_hog.iter().enumerate() {
        if i % 4 == 0 {
            bytes.push((e * 16.0).round().max(0.0).min(255.0) as u8);
        }
    }
    for &c in feat.color_histogram.iter() {
        bytes.push((c * 16.0).round().max(0.0).min(255.0) as u8);
    }
    hash64(&bytes)
}

pub fn video_label(timestamp_ms: u64, source: &str) -> String {
    format!("~vis:{:.1}s@{}", timestamp_ms as f64 / 1000.0, source)
}

// ── SRT subtitle parsing ────────────────────────────────────────────

pub fn parse_srt(srt_text: &str) -> Vec<SubtitleEvent> {
    let mut events = Vec::new();
    let mut lines = srt_text.lines().peekable();

    while lines.peek().is_some() {
        // Skip sequence number
        if let Some(line) = lines.next() {
            let trimmed = line.trim();
            if trimmed.is_empty() { continue; }
            // Try to parse as sequence number (just skip it)
            if trimmed.chars().all(|c| c.is_ascii_digit()) {
                // Next line should be timestamp
                if let Some(ts_line) = lines.next() {
                    if let Some((start, end)) = parse_srt_timestamp(ts_line.trim()) {
                        // Collect text lines until blank line
                        let mut text = String::new();
                        while let Some(text_line) = lines.peek() {
                            let t = text_line.trim();
                            if t.is_empty() { lines.next(); break; }
                            if !text.is_empty() { text.push(' '); }
                            // Strip HTML-style tags
                            let clean: String = strip_tags(t);
                            text.push_str(&clean);
                            lines.next();
                        }
                        if !text.is_empty() {
                            events.push(SubtitleEvent { start_ms: start, end_ms: end, text });
                        }
                    }
                }
            }
        }
    }
    events
}

/// Parse WebVTT subtitle text (yt-dlp produces these when ffmpeg is absent).
/// Handles cue headers, NOTE blocks, and timestamp lines with optional settings.
pub fn parse_vtt(vtt_text: &str) -> Vec<SubtitleEvent> {
    let mut events = Vec::new();
    let lines: Vec<&str> = vtt_text.lines().collect();
    let mut i = 0;
    // Skip WEBVTT header
    while i < lines.len() && !lines[i].contains("WEBVTT") { i += 1; }
    if i < lines.len() { i += 1; }

    while i < lines.len() {
        let line = lines[i].trim();
        // Skip NOTE blocks
        if line.starts_with("NOTE") {
            i += 1;
            while i < lines.len() && !lines[i].trim().is_empty() { i += 1; }
            continue;
        }
        // Skip cue identifier (non-empty line that isn't a timestamp)
        if !line.is_empty() && !line.contains("-->") {
            i += 1;
            continue;
        }
        // Timestamp line — pass directly; parse_vtt_timestamp strips cue settings
        if line.contains("-->") {
            if let Some((start, end)) = parse_vtt_timestamp(line) {
                i += 1;
                let mut text = String::new();
                while i < lines.len() && !lines[i].trim().is_empty() {
                    let t = strip_tags(lines[i].trim());
                    if !t.is_empty() {
                        if !text.is_empty() { text.push(' '); }
                        text.push_str(&t);
                    }
                    i += 1;
                }
                if !text.is_empty() {
                    // Deduplicate: yt-dlp auto-captions repeat lines across cues
                    if events.last().map(|e: &SubtitleEvent| e.text.as_str()) != Some(text.as_str()) {
                        events.push(SubtitleEvent { start_ms: start, end_ms: end, text });
                    }
                }
                continue;
            }
        }
        i += 1;
    }
    events
}

fn parse_vtt_timestamp(line: &str) -> Option<(u64, u64)> {
    // "00:00:01.234 --> 00:00:05.678" (hours optional in VTT)
    let parts: Vec<&str> = line.split("-->").collect();
    if parts.len() != 2 { return None; }
    let start = vtt_time_to_ms(parts[0].trim())?;
    let end   = vtt_time_to_ms(parts[1].trim().split_whitespace().next().unwrap_or(""))?;
    Some((start, end))
}

fn vtt_time_to_ms(s: &str) -> Option<u64> {
    // Accepts "HH:MM:SS.mmm" or "MM:SS.mmm"
    let parts: Vec<&str> = s.split(':').collect();
    match parts.len() {
        3 => {
            let h: u64 = parts[0].parse().ok()?;
            let m: u64 = parts[1].parse().ok()?;
            let (sec, ms) = parse_sec_ms(parts[2])?;
            Some(h * 3_600_000 + m * 60_000 + sec * 1_000 + ms)
        }
        2 => {
            let m: u64 = parts[0].parse().ok()?;
            let (sec, ms) = parse_sec_ms(parts[1])?;
            Some(m * 60_000 + sec * 1_000 + ms)
        }
        _ => None,
    }
}

fn parse_sec_ms(s: &str) -> Option<(u64, u64)> {
    let p: Vec<&str> = s.split('.').collect();
    let sec: u64 = p[0].parse().ok()?;
    let ms: u64 = if p.len() > 1 {
        let raw: u64 = p[1].parse().ok()?;
        match p[1].len() { 1 => raw * 100, 2 => raw * 10, _ => raw }
    } else { 0 };
    Some((sec, ms))
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        if c == '<' { in_tag = true; continue; }
        if c == '>' { in_tag = false; continue; }
        if !in_tag { out.push(c); }
    }
    out
}

fn parse_srt_timestamp(line: &str) -> Option<(u64, u64)> {
    // Format: "00:01:23,456 --> 00:01:25,789"
    let parts: Vec<&str> = line.split("-->").collect();
    if parts.len() != 2 { return None; }
    let start = srt_time_to_ms(parts[0].trim())?;
    let end = srt_time_to_ms(parts[1].trim())?;
    Some((start, end))
}

fn srt_time_to_ms(s: &str) -> Option<u64> {
    // "00:01:23,456" or "00:01:23.456"
    let s = s.replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() != 3 { return None; }
    let hours: u64 = parts[0].parse().ok()?;
    let minutes: u64 = parts[1].parse().ok()?;
    let sec_parts: Vec<&str> = parts[2].split('.').collect();
    let seconds: u64 = sec_parts[0].parse().ok()?;
    let millis: u64 = if sec_parts.len() > 1 {
        let ms_str = sec_parts[1];
        let ms: u64 = ms_str.parse().ok()?;
        // Pad to 3 digits
        if ms_str.len() == 1 { ms * 100 }
        else if ms_str.len() == 2 { ms * 10 }
        else { ms }
    } else { 0 };
    Some(hours * 3600000 + minutes * 60000 + seconds * 1000 + millis)
}

// ── ffmpeg media pipeline ────────────────────────────────────────────
// One tool. One dependency. Audio, video, subtitles — all through ffmpeg.
// No fallbacks, no graceful degradation. All three modalities or nothing.

/// Find ffmpeg — checks PATH, then WinGet links, then local AppData install.
pub fn ffmpeg_exe() -> std::path::PathBuf {
    // 1. On PATH
    if let Ok(output) = Command::new("ffmpeg").arg("-version")
        .stdout(Stdio::null()).stderr(Stdio::null()).status() {
        if output.success() { return std::path::PathBuf::from("ffmpeg"); }
    }
    // 2. WinGet links (common on Windows)
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let p = std::path::PathBuf::from(&profile)
            .join("AppData\\Local\\Microsoft\\WinGet\\Links\\ffmpeg.exe");
        if p.exists() { return p; }
        // 3. Local AppData install (auto-downloaded builds)
        let local = std::path::PathBuf::from(&profile).join("AppData\\Local\\ffmpeg");
        if local.exists() {
            // Walk for ffmpeg.exe inside versioned subdirs
            if let Ok(rd) = std::fs::read_dir(&local) {
                for entry in rd.flatten() {
                    let candidate = entry.path().join("bin").join("ffmpeg.exe");
                    if candidate.exists() { return candidate; }
                }
            }
        }
    }
    // Fallback — will produce a clear error downstream
    std::path::PathBuf::from("ffmpeg")
}

pub struct MediaPipeline {
    pub frame_interval_ms: u64,
    pub ffmpeg: std::path::PathBuf,
}

impl MediaPipeline {
    pub fn new() -> Self {
        Self {
            frame_interval_ms: 1000 / VIDEO_FPS as u64,
            ffmpeg: ffmpeg_exe(),
        }
    }

    /// Extract subtitles from a video file.
    /// Checks for sidecar .en.srt / .srt files (from yt-dlp) before trying ffmpeg.
    pub fn extract_subtitles(&self, video_path: &str) -> Vec<SubtitleEvent> {
        // 1. Sidecar subtitle files (yt-dlp output — srt preferred, vtt fallback)
        let base = Path::new(video_path).with_extension("");
        for (suffix, is_vtt) in &[
            (".en.srt", false), (".srt", false),
            (".en.vtt", true),  (".vtt", true),
        ] {
            let path = format!("{}{}", base.display(), suffix);
            if Path::new(&path).exists() {
                if let Ok(content) = std::fs::read_to_string(&path) {
                    let events = if *is_vtt { parse_vtt(&content) } else { parse_srt(&content) };
                    if !events.is_empty() {
                        println!("[media] using sidecar subtitles: {path}");
                        return events;
                    }
                }
            }
        }

        // 2. Embedded subtitle track via ffmpeg
        let output = Command::new(&self.ffmpeg)
            .args(["-i", video_path, "-map", "0:s:0?", "-f", "srt", "pipe:1"])
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .output();

        match output {
            Ok(out) => {
                let srt = String::from_utf8_lossy(&out.stdout);
                parse_srt(&srt)
            }
            Err(e) => {
                eprintln!("[media] subtitle extraction failed: {e}");
                Vec::new()
            }
        }
    }

    /// Run the full pipeline: extract audio + video + subtitles, produce
    /// time-aligned SensoryFrames, and send them to the brain channel.
    /// All media decode goes through ffmpeg — one tool, unified stream.
    /// Pacing is brain-driven: the bounded channel applies back-pressure when
    /// the brain can't keep up, and minimum frame delay ensures real-time pacing.
    pub fn run(
        &self,
        video_path: &str,
        tx: Sender<SensoryFrame>,
        cancel: Arc<AtomicBool>,
    ) -> Result<u64, String> {
        let frame_ms = self.frame_interval_ms;
        let ffmpeg = &self.ffmpeg;

        // Source file stem for recall — e.g. "kaqFzbe0D3A" from "youtube/kaqFzbe0D3A.mp4"
        let source_stem = std::path::Path::new(video_path)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();

        // 1. Subtitles — sidecar VTT/SRT first, then ffmpeg embedded extraction
        println!("[media] extracting subtitles from {video_path}...");
        let subtitles = self.extract_subtitles(video_path);
        println!("[media] found {} subtitle events", subtitles.len());

        // 2. Audio — ffmpeg decodes to PCM f32le mono 16 kHz, piped to reader thread
        let mut audio_child = Command::new(ffmpeg)
            .args([
                "-i", video_path,
                "-vn",
                "-acodec", "pcm_f32le",
                "-ar", &SAMPLE_RATE.to_string(),
                "-ac", "1",
                "-f", "f32le",
                "pipe:1",
            ])
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("ffmpeg not found ({ffmpeg:?}) — cannot decode audio: {e}"))?;

        let audio_stdout = match audio_child.stdout.take() {
            Some(s) => s,
            None => {
                let _ = audio_child.kill();
                let _ = audio_child.wait();
                return Err("no audio stdout".into());
            }
        };
        let (audio_tx, audio_rx) = crossbeam_channel::bounded::<Option<Vec<f32>>>(32);
        {
            let cancel_a = cancel.clone();
            std::thread::spawn(move || {
                let mut reader = std::io::BufReader::new(audio_stdout);
                let chunk_bytes = AUDIO_CHUNK_SAMPLES * 4; // f32 = 4 bytes
                let mut buf = vec![0u8; chunk_bytes];
                loop {
                    if cancel_a.load(Ordering::Relaxed) { break; }
                    match reader.read_exact(&mut buf) {
                        Ok(()) => {
                            let samples: Vec<f32> = buf.chunks_exact(4)
                                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                                .collect();
                            if audio_tx.send(Some(samples)).is_err() { break; }
                        }
                        Err(_) => { let _ = audio_tx.send(None); break; }
                    }
                }
            });
        }

        // 3. Video — ffmpeg decodes to raw RGB24 frames, piped to reader thread
        let mut video_child = match Command::new(ffmpeg)
            .args([
                "-i", video_path,
                "-an",
                "-vf", &format!("fps={VIDEO_FPS},scale={VIDEO_W}:{VIDEO_H}"),
                "-pix_fmt", "rgb24",
                "-f", "rawvideo",
                "pipe:1",
            ])
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
        {
            Ok(c) => c,
            Err(e) => {
                let _ = audio_child.kill();
                let _ = audio_child.wait();
                return Err(format!("ffmpeg not found ({ffmpeg:?}) — cannot decode video: {e}"));
            }
        };

        let video_stdout = match video_child.stdout.take() {
            Some(s) => s,
            None => {
                let _ = audio_child.kill();
                let _ = audio_child.wait();
                let _ = video_child.kill();
                let _ = video_child.wait();
                return Err("no video stdout".into());
            }
        };
        let (video_tx_ch, video_rx_ch) = crossbeam_channel::bounded::<Option<Vec<u8>>>(16);
        {
            let cancel_v = cancel.clone();
            std::thread::spawn(move || {
                let mut reader = std::io::BufReader::new(video_stdout);
                let mut buf = vec![0u8; VIDEO_FRAME_BYTES];
                loop {
                    if cancel_v.load(Ordering::Relaxed) { break; }
                    match reader.read_exact(&mut buf) {
                        Ok(()) => { if video_tx_ch.send(Some(buf.clone())).is_err() { break; } }
                        Err(_) => { let _ = video_tx_ch.send(None); break; }
                    }
                }
            });
        }

        let filterbank = MelFilterbank::new();

        // Main loop: time-align and produce SensoryFrames
        let mut timestamp_ms: u64 = 0;
        let mut frames_sent: u64 = 0;
        let mut prev_gray: Option<Vec<f32>> = None;
        let mut prev_video_feat: Option<VideoFeatures> = None;
        let mut audio_done = false;
        let mut video_done = false;
        let mut sub_idx = 0; // current position in sorted subtitle list

        println!("[media] streaming (brain-paced)...");

        loop {
            if cancel.load(Ordering::Relaxed) { break; }
            if audio_done || video_done {
                // When either stream ends, stop both — no value in trailing single-modality frames
                if !audio_done || !video_done {
                    println!("[media] {} ended first, stopping pipeline",
                        if video_done { "video" } else { "audio" });
                }
                // Fast-forward through remaining subtitle events then stop
                let last_sub_ms = subtitles.last().map(|s| s.end_ms).unwrap_or(0);
                if timestamp_ms > last_sub_ms { break; }
            }

            let mut frame = SensoryFrame {
                timestamp_ms,
                audio: None,
                video: None,
                text: None,
                frame_rgb: None,
                source: source_stem.clone(),
            };

            // Audio: consume chunks up to current timestamp
            if !audio_done {
                match audio_rx.try_recv() {
                    Ok(Some(samples)) => {
                        let mel = audio_chunk_to_mel(&samples, &filterbank);
                        frame.audio = Some(AudioFeatures { mel, timestamp_ms });
                    }
                    Ok(None) => { audio_done = true; }
                    Err(_) => {} // no data yet
                }
            }

            // Video: one frame per tick — only emit if scene changed
            if !video_done {
                match video_rx_ch.try_recv() {
                    Ok(Some(rgb)) => {
                        let (feat, gray) = extract_video_features(
                            &rgb, prev_gray.as_deref(), timestamp_ms,
                        );
                        // Always save raw frame for live preview
                        frame.frame_rgb = Some(rgb);
                        // Compute L1 distance from previous visual features
                        let changed = match &prev_video_feat {
                            None => true,
                            Some(pv) => {
                                let mut diff = 0.0f32;
                                for i in 0..HOG_BINS {
                                    diff += (feat.hog[i] - pv.hog[i]).abs();
                                }
                                for i in 0..COLOR_BINS {
                                    diff += (feat.color_histogram[i] - pv.color_histogram[i]).abs();
                                }
                                diff > VISUAL_CHANGE_THRESHOLD
                            }
                        };
                        // Only set frame.video if visually distinct from last frame
                        if changed {
                            frame.video = Some(feat.clone());
                        }
                        prev_video_feat = Some(feat);
                        prev_gray = Some(gray);
                    }
                    Ok(None) => { video_done = true; }
                    Err(_) => {}
                }
            }

            // Subtitles: check if any subtitle is active at this timestamp
            while sub_idx < subtitles.len() && subtitles[sub_idx].end_ms < timestamp_ms {
                sub_idx += 1;
            }
            if sub_idx < subtitles.len() {
                let sub = &subtitles[sub_idx];
                // Emit text on every frame within the cue's active window so the
                // brain sees audio+video+text co-present for the full duration.
                if timestamp_ms >= sub.start_ms && timestamp_ms <= sub.end_ms {
                    frame.text = Some(sub.text.clone());
                }
            }

            // Send if we have any content (including raw frame for preview).
            // The bounded channel (cap 64) is the pacing mechanism:
            // - If the brain is keeping up, send() returns immediately → fast
            // - If the brain is saturated, send() blocks → we wait
            // This is the same back-pressure the book feed uses (queue_depth >= 16).
            if frame.audio.is_some() || frame.video.is_some() || frame.text.is_some() || frame.frame_rgb.is_some() {
                if tx.send(frame).is_err() { break; }
                frames_sent += 1;
            }

            timestamp_ms += frame_ms;

            // Minimum real-time pacing — never faster than the source framerate.
            // The brain's channel back-pressure adds delay on top when it needs to.
            std::thread::sleep(std::time::Duration::from_millis(frame_ms));
        }

        // Cleanup — kill both ffmpeg processes and wait for them to exit
        let _ = audio_child.kill();
        let _ = video_child.kill();
        let _ = audio_child.wait();
        let _ = video_child.wait();

        println!("[media] pipeline complete: {frames_sent} frames, {timestamp_ms}ms processed");
        Ok(frames_sent)
    }
}
