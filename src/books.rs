// ── Book helpers ───────────────────────────────────────────────────────

use std::fs;
use std::path::PathBuf;

pub(crate) fn books_dir() -> PathBuf { PathBuf::from("books") }
pub(crate) fn cleaned_dir() -> PathBuf { books_dir().join("cleaned_books") }
pub(crate) fn raw_dir() -> PathBuf { books_dir().join("raw_books") }

pub(crate) fn read_book_sentences(name: &str) -> Vec<String> {
    let dir = cleaned_dir();
    let txt_path = dir.join(format!("{name}.txt"));
    if txt_path.exists() {
        if let Ok(content) = fs::read_to_string(&txt_path) {
            return content
                .lines()
                .map(|line| line.trim().to_string())
                .filter(|line| !line.is_empty())
                .collect();
        }
    }

    let csv_path = dir.join(format!("{name}.csv"));
    let mut out = Vec::new();
    if let Ok(mut rdr) = csv::ReaderBuilder::new().has_headers(false).from_path(&csv_path) {
        for result in rdr.records() {
            if let Ok(rec) = result {
                if let Some(sentence) = rec.get(0) {
                    let sentence = sentence.trim();
                    if !sentence.is_empty() {
                        out.push(sentence.to_string());
                    }
                }
            }
        }
    }
    out
}

pub(crate) fn list_cleaned_books() -> Vec<String> {
    let mut books = std::collections::HashSet::new();
    if let Ok(entries) = fs::read_dir(cleaned_dir()) {
        for entry in entries.flatten() {
            let path = entry.path();
            let ext = path.extension().map(|value| value.to_string_lossy().to_string());
            if matches!(ext.as_deref(), Some("txt") | Some("csv")) {
                if let Some(stem) = path.file_stem() {
                    books.insert(stem.to_string_lossy().into_owned());
                }
            }
        }
    }

    let mut listed: Vec<String> = books.into_iter().collect();
    listed.sort();
    listed
}
