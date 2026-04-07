// ── Book & YouTube helpers ─────────────────────────────────────────────

use std::path::PathBuf;
use std::fs;
use serde::{Serialize, Deserialize};

pub(crate) fn books_dir() -> PathBuf { PathBuf::from("books") }
pub(crate) fn cleaned_dir() -> PathBuf { books_dir().join("cleaned_books") }
pub(crate) fn raw_dir() -> PathBuf { books_dir().join("raw_books") }

pub(crate) fn read_book_sentences(name: &str) -> Vec<String> {
    let dir = cleaned_dir();
    let txt_path = dir.join(format!("{name}.txt"));
    if txt_path.exists() {
        if let Ok(content) = fs::read_to_string(&txt_path) {
            return content.lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
        }
    }
    let csv_path = dir.join(format!("{name}.csv"));
    let mut out = Vec::new();
    if let Ok(mut rdr) = csv::ReaderBuilder::new().has_headers(false).from_path(&csv_path) {
        for result in rdr.records() {
            if let Ok(rec) = result {
                if let Some(s) = rec.get(0) {
                    let s = s.trim();
                    if !s.is_empty() { out.push(s.to_string()); }
                }
            }
        }
    }
    out
}

pub(crate) fn list_cleaned_books() -> Vec<String> {
    let mut books = std::collections::HashSet::new();
    if let Ok(entries) = fs::read_dir(cleaned_dir()) {
        for e in entries.flatten() {
            let p = e.path();
            let ext = p.extension().map(|x| x.to_string_lossy().to_string());
            if matches!(ext.as_deref(), Some("txt") | Some("csv")) {
                if let Some(stem) = p.file_stem() {
                    books.insert(stem.to_string_lossy().into_owned());
                }
            }
        }
    }
    let mut v: Vec<String> = books.into_iter().collect();
    v.sort();
    v
}

// ── YouTube URL list ──────────────────────────────────────────────────

pub(crate) fn youtube_dir() -> PathBuf { PathBuf::from("youtube") }
pub(crate) fn youtube_urls_path() -> PathBuf { youtube_dir().join("urls.json") }

#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct YoutubeEntry {
    pub(crate) url: String,
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) channel_url: String,
}

pub(crate) fn load_youtube_entries() -> Vec<YoutubeEntry> {
    let _ = fs::create_dir_all(youtube_dir());
    if let Ok(s) = fs::read_to_string(youtube_urls_path()) {
        serde_json::from_str(&s).unwrap_or_default()
    } else { Vec::new() }
}

pub(crate) fn save_youtube_entries(entries: &[YoutubeEntry]) {
    let _ = fs::create_dir_all(youtube_dir());
    if let Ok(s) = serde_json::to_string_pretty(entries) {
        let _ = fs::write(youtube_urls_path(), s);
    }
}

/// Find yt-dlp executable — checks WinGet links dir if not on PATH.
pub(crate) fn ytdlp_exe() -> PathBuf {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let p = PathBuf::from(profile)
            .join("AppData\\Local\\Microsoft\\WinGet\\Links\\yt-dlp.exe");
        if p.exists() { return p; }
    }
    PathBuf::from("yt-dlp")
}

/// Download a YouTube video with yt-dlp (blocking).
/// Returns path to the downloaded video file.
pub(crate) fn download_youtube(url: &str) -> Result<PathBuf, String> {
    let _ = fs::create_dir_all(youtube_dir());
    let exe = ytdlp_exe();
    let ffmpeg = crate::media::ffmpeg_exe();
    let ffmpeg_dir = ffmpeg.parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let out_template = "youtube/%(id)s.%(ext)s";

    // First, get the video ID so we know exactly which file to expect
    let id_output = std::process::Command::new(&exe)
        .args(["--no-playlist", "--print", "%(id)s", url])
        .stderr(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("yt-dlp not found ({exe:?}): {e}"))?;
    let video_id = String::from_utf8_lossy(&id_output.stdout).trim().to_string();
    if video_id.is_empty() {
        return Err("could not determine video ID".to_string());
    }

    println!("[yt-dlp] downloading: {url} (id={video_id})");
    let status = std::process::Command::new(&exe)
        .args([
            "--no-playlist",
            "--ffmpeg-location", &ffmpeg_dir,
            "-f", "bv*[height<=480]+ba/b[height<=480]/best",
            "--merge-output-format", "mp4",
            "--write-sub",
            "--write-auto-sub",
            "--sub-lang", "en",
            "--convert-subs", "srt",
            "-o", out_template,
            url,
        ])
        .status()
        .map_err(|e| format!("yt-dlp not found ({exe:?}): {e}"))?;

    if !status.success() {
        return Err(format!("yt-dlp exited with {:?}", status.code()));
    }

    // Find the file by video ID — deterministic, not mtime-based
    let dir = youtube_dir();
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if matches!(p.extension().and_then(|x| x.to_str()), Some("mp4") | Some("mkv") | Some("webm")) {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    if stem == video_id {
                        return Ok(p);
                    }
                }
            }
        }
    }
    Err(format!("no video file found for id {video_id} after yt-dlp"))
}
