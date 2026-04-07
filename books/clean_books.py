"""
Book Cleaner & Sentence Splitter for Training Data
Processes .txt and .pdf files → clean one-sentence-per-line output.

Key principle: join line-wrapped paragraphs FIRST, then split on sentence
boundaries. Never treat a raw newline as a sentence boundary — only
blank lines (paragraph breaks) and sentence-ending punctuation matter.
"""

import os
import re
import sys
import json
import unicodedata
from pathlib import Path

try:
    from pypdf import PdfReader
except ImportError:
    PdfReader = None

# ── Abbreviations that don't end sentences ────────────────────────────
ABBREVIATIONS = {
    'mr', 'mrs', 'ms', 'dr', 'prof', 'sr', 'jr', 'vs', 'etc', 'inc',
    'ltd', 'st', 'ave', 'blvd', 'rd', 'ft', 'mt', 'vol', 'ch', 'pp',
    'pg', 'no', 'jan', 'feb', 'mar', 'apr', 'jun', 'jul', 'aug', 'sep',
    'oct', 'nov', 'dec', 'i.e', 'e.g', 'cf', 'al', 'viz', 'ca',
    'approx', 'ed', 'trans', 'ibid', 'op', 'cit', 'loc', 'ff', 'pt',
    'sec', 'fig', 'esp', 'rev', 'gen', 'col', 'gov', 'sgt', 'cpl',
    'pvt', 'capt', 'lt', 'cmdr', 'adm', 'dept', 'univ', 'assn',
}


# ── Text reading ──────────────────────────────────────────────────────

def read_input_text(path):
    """Read text from .txt or .pdf, trying multiple encodings."""
    suffix = path.suffix.lower()
    if suffix == '.pdf':
        if PdfReader is None:
            raise RuntimeError("PDF support requires pypdf: pip install pypdf")
        reader = PdfReader(str(path))
        return '\n'.join(p.extract_text() or '' for p in reader.pages)

    for enc in ('utf-8', 'utf-8-sig', 'latin-1', 'cp1252'):
        try:
            return path.read_text(encoding=enc)
        except (UnicodeDecodeError, UnicodeError):
            continue
    raise UnicodeDecodeError('unknown', b'', 0, 1,
                             f'Could not decode {path.name}')


# ── Unicode / mojibake normalization ──────────────────────────────────

def normalize_text(text):
    """Fix mojibake, normalize unicode, standardize whitespace."""
    # Common mojibake from UTF-8-as-Latin-1
    mojibake = [
        ('\u00e2\u0080\u0099', "'"), ('\u00e2\u0080\u0098', "'"),
        ('\u00e2\u0080\u009c', '"'), ('\u00e2\u0080\u009d', '"'),
        ('\u00e2\u0080\u0094', '--'), ('\u00e2\u0080\u0093', '-'),
        ('\u00e2\u0080\u00a6', '...'),
    ]
    for bad, good in mojibake:
        text = text.replace(bad, good)
    text = re.sub(r'\u00e2\u0080[^\w\s]?', '"', text)

    # Normalize unicode (fancy quotes, ligatures, etc.)
    text = unicodedata.normalize('NFKC', text)

    # Standardize quotes and dashes
    for old, new in [('\u201c', '"'), ('\u201d', '"'), ('\u2018', "'"),
                     ('\u2019', "'"), ('\u2014', '--'), ('\u2013', '-'),
                     ('\u2026', '...'), ('\u00a0', ' '), ('\ufeff', ''),
                     ('\u200b', ''), ('\u200c', ''), ('\u200d', '')]:
        text = text.replace(old, new)

    # Fix spaced contractions: don ' t -> don't
    text = re.sub(r"(\w) ['\u2018\u2019] (\w)", r"\1'\2", text)
    text = re.sub(r"(\w) ['\u2018\u2019] (\w)", r"\1'\2", text)

    # Normalize line endings
    text = text.replace('\r\n', '\n').replace('\r', '\n')

    # ── Strip Wikipedia / academic citation artifacts ──────────────────

    # Numbered refs: [1], [23], [145]
    text = re.sub(r'\[\d+\]', '', text)

    # Lettered footnote refs: [a], [b], [c], [aa], etc.
    text = re.sub(r'\[[a-z]{1,2}\]', '', text)

    # Editorial tags: [citation needed], [clarification needed], [who?],
    # [when?], [where?], [dubious], [verify], [failed verification],
    # [page needed], [note 1], [emphasis in original], etc.
    text = re.sub(
        r'\[(?:citation needed|clarification needed|note\s*\d+'
        r'|who\??|when\??|where\??|dubious[^\]]*'
        r'|verify[^\]]*|failed[^\]]*|page needed'
        r'|emphasis[^\]]*|original research[^\]]*'
        r'|unreliable source[^\]]*|better source[^\]]*'
        r'|self-published[^\]]*)\]',
        '', text, flags=re.IGNORECASE)

    # Bracket-inserted letters in quotes: "[e]mpathy" → "empathy"
    text = re.sub(r'\[([a-zA-Z])\]', r'\1', text)

    # Parenthetical academic citations:
    #   (Smith, 2020)  (Smith & Jones, 2019, p. 45)  (Smith et al., 2020)
    #   (cf. section ...)  (ibid.)  (op. cit.)
    text = re.sub(
        r'\(\s*(?:cf\.|ibid\.?|op\.\s*cit\.?)[^)]*\)', '', text,
        flags=re.IGNORECASE)
    text = re.sub(
        r'\(\s*[A-Z][a-z]+(?:\s+(?:&|and)\s+[A-Z][a-z]+)*'
        r'(?:\s+et\s+al\.?)?,?\s*\d{4}[a-z]?(?:,\s*(?:pp?\.\s*\d[\d\-,\s]*|'
        r'ch\.\s*\d+|vol\.\s*\d+))*\s*\)', '', text)

    # Inline "et al." with year: "Jiang et al. (2005)" → "Jiang"
    text = re.sub(r'\s+et\s+al\.?\s*\(\d{4}[a-z]?\)', '', text)
    # Parenthesized "(et al.)" or "(et al.,"
    text = re.sub(r'\(et\s+al\.?\)?[,)]?', '', text, flags=re.IGNORECASE)
    # Standalone "et al." at end of names: "Jiang et al." → "Jiang"
    text = re.sub(r'\s+et\s+al\.', '', text)

    # Academic identifiers: doi:, PMID, ISSN, ISBN, arXiv:
    text = re.sub(
        r'(?:doi:\s*\S+|PMID\s*\d+|ISSN\s*[\d\-]+|ISBN\s*[\d\-Xx]+'
        r'|arXiv:\s*\S+)', '', text, flags=re.IGNORECASE)

    # Clean up double/triple spaces left by removals
    text = re.sub(r'  +', ' ', text)

    # Remove control characters (keep newlines and tabs)
    text = ''.join(c if c in '\n\t' or (32 <= ord(c) < 127) or ord(c) > 127
                   else ' ' for c in text)

    return text


# ── Front/back matter stripping ───────────────────────────────────────

def strip_gutenberg(text):
    """Remove Project Gutenberg header/footer/license."""
    # Find start of content
    start_markers = [
        r'\*\*\*\s*START OF (?:THE |THIS )?PROJECT GUTENBERG.*?\*\*\*',
        r'\*\*\*\s*START OF (?:THE |THIS )?EBOOK.*?\*\*\*',
    ]
    for pat in start_markers:
        m = re.search(pat, text, re.IGNORECASE)
        if m:
            text = text[m.end():]
            break

    # Find end of content
    end_markers = [
        r'\*\*\*\s*END OF (?:THE |THIS )?PROJECT GUTENBERG.*?\*\*\*',
        r'\*\*\*\s*END OF (?:THE |THIS )?EBOOK.*?\*\*\*',
        r'End of (?:the )?Project Gutenberg',
    ]
    for pat in end_markers:
        m = re.search(pat, text, re.IGNORECASE)
        if m:
            text = text[:m.start()]
            break

    # --- Post-header cleanup (content between START marker and actual text) ---

    # Remove "Produced by..." production credit blocks
    text = re.sub(
        r'^\s*Produced\s+by\b[^\n]*(?:\n(?!\s*\n)[^\n]*)*',
        '', text, flags=re.IGNORECASE)

    # Remove transcriber notes blocks: [ Transcriber's Note(s)... ]
    text = re.sub(r'\[\s*Transcriber.*?\]', '', text,
                  flags=re.IGNORECASE | re.DOTALL)

    # Remove "BY THE SAME AUTHOR" advertisement blocks
    text = re.sub(r'BY THE SAME AUTHOR\b.*?(?=\n\s*\n\s*\n)',
                  '', text, flags=re.IGNORECASE | re.DOTALL)

    # Remove Gutenberg ebook listing metadata
    text = re.sub(
        r'Various characteristics of each ebook[^\n]*(?:\n(?!\s*\n)[^\n]*)*',
        '', text, flags=re.IGNORECASE)
    text = re.sub(
        r'Click on any of the filenumbers[^\n]*(?:\n(?!\s*\n)[^\n]*)*',
        '', text, flags=re.IGNORECASE)

    return text


def strip_front_matter(text):
    """Remove title pages, copyright, TOC, dedications, etc."""
    lines = text.split('\n')

    # Strategy: find where the real prose starts by looking for the first
    # paragraph (3+ consecutive non-empty lines of prose-like text).
    # Everything before that is front matter.

    def is_prose_line(line):
        """A line that looks like body text, not metadata."""
        s = line.strip()
        if not s:
            return False
        if len(s) < 20:
            return False
        # Must be mostly letters
        alpha = sum(1 for c in s if c.isalpha())
        if len(s) > 0 and alpha / len(s) < 0.6:
            return False
        # Not all-caps
        if s.isupper():
            return False
        # Not a chapter header
        if re.match(r'^(CHAPTER|Chapter|PART|Part|BOOK|Book)\s+[IVXLCDM\d]', s):
            return False
        # Formatting/production notes
        if re.match(r'^(?:Words|Letters|Phrases|Small capitals|Italic text|Bold text)',
                     s, re.IGNORECASE):
            return False
        # Dedication lines
        if re.match(r'^_?To_?\s+[A-Z]', s) and len(s) < 100:
            return False
        # Newspaper testimonial attributions (ending with --_Name_)
        if re.search(r'--\s*_[^_]+_\s*[,.]?\s*$', s):
            return False
        # TOC entries (text followed by whitespace + page number at end)
        if re.search(r'\s{2,}\d{1,3}\s*$', s) and len(s) < 120:
            return False
        # Publisher/address lines
        if re.match(r'^\s*\d+\s+\w+\s+Avenue', s):
            return False
        # Book format/price descriptions
        if re.search(r'\d+mo\.\s*,?\s*cloth', s):
            return False
        return True

    # Find first run of 3+ consecutive prose lines
    best_start = 0
    consecutive = 0
    for i, line in enumerate(lines):
        if is_prose_line(line):
            consecutive += 1
            if consecutive >= 3:
                best_start = i - 2  # back up to start of the run
                break
        else:
            consecutive = 0

    # Don't strip more than the first 20% of the document
    max_strip = len(lines) // 5
    if best_start > max_strip:
        best_start = 0

    return '\n'.join(lines[best_start:])


def strip_back_matter(text):
    """Remove appendices, indexes, glossaries at the end."""
    # Look for common back-matter headers near the end
    back_headers = [
        r'\n\s*(APPENDIX|GLOSSARY|INDEX|NOTES|BIBLIOGRAPHY|REFERENCES)\s*\n',
        r'\n\s*THE END\.?\s*\n',
        r'\n\s*FINIS\.?\s*\n',
    ]
    # Only strip if found in the last 30% of the text
    cutoff = int(len(text) * 0.7)
    for pat in back_headers:
        m = re.search(pat, text[cutoff:], re.IGNORECASE)
        if m:
            text = text[:cutoff + m.start()]
            break
    return text


def strip_reference_sections(text):
    """Trim reference-heavy trailing sections (common in Wikipedia pages)."""
    headers = [
        r'\n\s*(See also|Notes|References|Further reading|Bibliography|External links)\s*\n',
    ]
    for pat in headers:
        m = re.search(pat, text, re.IGNORECASE)
        if m:
            text = text[:m.start()]
            break
    return text


# ── Paragraph assembly ────────────────────────────────────────────────

def assemble_paragraphs(text):
    """Join line-wrapped text into paragraphs. Blank lines = paragraph breaks.

    This is THE critical function. Raw book text wraps at ~70-80 chars.
    A newline in the middle of a paragraph is NOT a sentence boundary.
    Only blank lines (or double newlines) separate paragraphs.
    """
    # Remove decorative separators
    text = re.sub(r'\n[\s_\-\*=~]{3,}\n', '\n\n', text)

    # Rejoin drop caps (single capital letter alone on a line, next line starts lowercase)
    text = re.sub(r'\n\s*([A-Z])\s*\n(?=\s*[a-z])', r'\n\1', text)

    # Remove page numbers (standalone number on its own line)
    text = re.sub(r'\n\s*\d{1,4}\s*\n', '\n', text)

    # Remove [Pg 35] markers
    text = re.sub(r'\[Pg\s*\d+\]', '', text, flags=re.IGNORECASE)

    # Remove [Illustration...] markers
    text = re.sub(r'\[Illustration[^\]]*\]', '', text, flags=re.IGNORECASE)

    # Remove footnote markers
    text = re.sub(r'\[\d+\]', '', text)

    # Remove chapter/part headers (standalone lines)
    text = re.sub(
        r'\n\s*(CHAPTER|Chapter|PART|Part|BOOK|Book|SECTION|Section)'
        r'\s+[IVXLCDM\d]+\.?\s*\n', '\n\n', text)

    # Split on blank lines → paragraphs
    raw_paragraphs = re.split(r'\n\s*\n', text)

    paragraphs = []
    for para in raw_paragraphs:
        # Join wrapped lines within the paragraph
        lines = para.split('\n')
        joined = ' '.join(line.strip() for line in lines if line.strip())
        # Collapse multiple spaces
        joined = re.sub(r'  +', ' ', joined).strip()
        if joined:
            paragraphs.append(joined)

    return paragraphs


# ── Sentence splitting ────────────────────────────────────────────────

def split_into_sentences(paragraph):
    """Split a paragraph into sentences, respecting abbreviations."""
    text = paragraph.strip()
    if not text:
        return []

    # Protect abbreviations
    protected = text
    for abbr in ABBREVIATIONS:
        pat = r'\b(' + re.escape(abbr) + r')\.'
        protected = re.sub(pat, r'\1<DOT>', protected, flags=re.IGNORECASE)

    # Protect decimal numbers: 3.14
    protected = re.sub(r'(\d)\.(\d)', r'\1<DOT>\2', protected)

    # Protect ellipsis
    protected = re.sub(r'\.\.\.', '<ELLIPSIS>', protected)

    # Protect initials: J. K. Rowling
    protected = re.sub(r'\b([A-Z])\.\s*(?=[A-Z])', r'\1<DOT> ', protected)
    # Trailing initial: J.
    protected = re.sub(r'\b([A-Z])\.(?=\s|$)', r'\1<DOT>', protected)

    # Split on sentence-ending punctuation followed by space+uppercase or end
    # Also split on ? and ! followed by space (even lowercase — questions/exclamations)
    parts = re.split(r'([.!?])\s+(?=[A-Z"\'])|([.!?])\s*$', protected)

    sentences = []
    current = ""
    for part in parts:
        if part is None:
            continue
        if part in '.!?':
            current += part
            restored = current.replace('<DOT>', '.').replace('<ELLIPSIS>', '...').strip()
            if restored and len(restored) > 5:
                sentences.append(restored)
            current = ""
        else:
            current += part

    # Leftover (no terminal punctuation)
    if current.strip():
        restored = current.replace('<DOT>', '.').replace('<ELLIPSIS>', '...').strip()
        if restored and len(restored) > 5:
            sentences.append(restored)

    return sentences


# ── Sentence validation ───────────────────────────────────────────────

# Patterns that indicate non-prose junk
JUNK_PATTERNS = [
    r'^\s*\d+\s*$',                          # Just a number
    r'^[IVXLCDM]+$',                          # Roman numerals only
    r'^\s*[\*\-_=~]+\s*$',                    # Decorative
    r'^(THE END|FINIS|CONTENTS|INDEX|PREFACE|FOREWORD)\.?$',
    r'Project Gutenberg',
    r'www\.gutenberg',
    r'^\s*Copyright',
    r'All [Rr]ights [Rr]eserved',
    r'^\s*Printed in',
    r'^\s*Published by',
    r'^\s*First (printing|edition|published)',
    r'No part of this publication',
    r'without the prior written consent',
    r'information storage and retrieval',
    r'ISBN\s*[\d\-]',
    r'Library of Congress',
    r'^\s*by\s+[A-Z][a-z]+\s+[A-Z]',         # "by Author Name"
    r'Transcriber.?s\s+Note',
    r'^\s*Sign up for',
    r'^\s*Check out my',
    r'newsletter',
    r'^\s*Series by',
    r'^\s*About\s+[A-Z]',                     # "About Mac Flynn"
    r'When.?s the Next Book',
    r'Sneak Peek',
    r'General Terms of Use',
    r'LIMITED WARRANTY',
    r'DISCLAIMER',
    r'MERCHANTABILITY',
    r'AS-IS',
    r'royalty fee',
    r'gross profits',
    r'^\s*Table of Contents',
    r'^\s*CONTENTS\s*$',
    r'op\.\s*cit',
    r'loc\.\s*cit',
    r'\[Pg\s*\d+\]',
    r'Epoca\s+[IVXLCDM]',
    r'^\s*Translat(or|ion)',
    r'^\s*Edit(or|ion)',
    r'^\s*Original publication',
    r'FAC-SIMILE',
    r'COMPREHENSIVE INDEX',
    # URLs
    r'www\.\w+\.\w+',
    r'https?://',
    # Academic identifiers / metadata that survived normalize_text
    r'\bdoi:\s*\S',
    r'\bPMID\s*\d',
    r'\bISSN\s',
    r'\bISBN\s',
    r'\barXiv:',
    r'^\s*Research journals\b',
    # Book listings/advertisements
    r'BY THE SAME AUTHOR',
    r'^\s*Praise for ',
    r'What Leading Newspapers Say',
    r'^\s*Books by \w+ \w+',
    # Formatting/transcription notes
    r'printed in (?:boldface|italics)',
    r'Small capitals have been',
    r'Italic text has been marked',
    r'Bold text has been marked',
    r'transcribed (?:between|as\b)',
    r'stands? for a superscript',
    r'represent\w* side notes',
    # Publisher info
    r'^\s*\d+\s+\w+\s+Avenue',
    r'\d+mo\.\s*,?\s*cloth',
    r'PRESBREY SYNDICATE',
    # Gutenberg artifacts
    r'Various characteristics of each ebook',
    r'Click on any of the filenumbers',
    # Newspaper/review testimonial attributions
    r'--\s*_[A-Z][^_]{3,80}_',
    r"['\'\u2019]\s*-\s*(?:Guardian|Times|Telegraph|Express|Independent|Sunday\s+Times|Sunday\s+Express)",
    r"['\'\u2019]\s*-\s*\w+\s+\w+,\s*(?:author|The\s+Times)",
    # Author bios
    r'is the (?:creator|author|writer) of the (?:award|best)',
    r'lives in .{3,30} with (?:his|her) (?:wife|husband|family|partner|children)',
    # Author/publisher metadata
    r"AUTHOR.?S\s+NOTE\s+Dear",
    r'^\s*Edited and Arranged by',
    r'^\s*Fully Indexed\b',
    r'^_To_\s+[A-Z]',
    # Publisher names/info
    r'DUTTON\s*&\s*COMPANY',
    r'\d+\s+(?:Fifth|Fourth|Third|Second|First|Madison|Park)\s+Avenue',
    # Review/testimonial patterns
    r'^\s*_New York',
    r'^\s*Produced\s+by\b',
    # Miscellaneous non-content
    r'^\s*rumour has it that',
    r'visit:\s*www\.',
    r'to learn more about',
    # Legal disclaimers
    r'This is a work of fiction',
    r'Any similarity to real persons',
    r'purely coincidental',
    r'products of the author.?s (?:or artist.?s )?imagination',
    r'excerpts or the cover image',
    r'portrayed in this novel',
    # TOC entries (Roman numerals + page numbers)
    r'[IVXLCDM]+\.\s.*\d+\s+[IVXLCDM]+\.',
    r'\b\d{1,3}\s+[IVXLCDM]+\.',
    r'^\s*PAGE\s+[IVXLCDM]',
    # Review quotes with attributions
    r"^'[^']+['\'\u2019]\s*-\s*\S",
]
JUNK_RE = [re.compile(p, re.IGNORECASE) for p in JUNK_PATTERNS]


def is_good_sentence(s):
    """Return True if s is real prose worth training on."""
    s = s.strip()

    # Length check: too short = fragment, too long = OCR garbage
    if len(s) < 20 or len(s) > 2000:
        return False

    # Must have at least 3 words
    words = s.split()
    if len(words) < 3:
        return False

    # Letter ratio: must be mostly alphabetic
    alpha = sum(1 for c in s if c.isalpha())
    if alpha / max(len(s), 1) < 0.55:
        return False

    # All caps lines (headers)
    if s.isupper():
        return False

    # Mostly-uppercase lines (mixed-case headers like "WONDERS OF NATURE and the...")
    upper = sum(1 for c in s if c.isupper())
    lower = sum(1 for c in s if c.islower())
    if upper + lower > 0 and upper / (upper + lower) > 0.6 and len(s) < 200:
        return False

    # Junk pattern matching
    for pat in JUNK_RE:
        if pat.search(s):
            return False

    # Lines with too many dashes (table of contents style)
    if s.count('--') >= 3:
        return False

    # Lines that are mostly numbers + punctuation
    digits = sum(1 for c in s if c.isdigit())
    if digits > len(s) * 0.3:
        return False

    return True


# ── Dialogue format (special case) ────────────────────────────────────

def process_dialogue_format(text):
    """Handle __eou__ delimited dialogue files."""
    utterances = []
    for line in text.split('\n'):
        line = line.strip()
        if not line:
            continue
        for part in line.split('__eou__'):
            part = part.strip()
            if not part:
                continue
            # Fix spaced contractions
            part = re.sub(r"(\w) ' (\w)", r"\1'\2", part)
            part = re.sub(r'\s+([,\.;:!\?])', r'\1', part)
            part = re.sub(r'\s+', ' ', part).strip()
            # Remove gloss markers like (= Of course .)
            part = re.sub(r'\(\s*=\s*[^)]+\)', '', part).strip()
            if len(part) >= 15:
                utterances.append(part)
    return utterances


# ── Main processing pipeline ──────────────────────────────────────────

def process_file(path):
    """Process a single file → list of clean sentences."""
    print(f"  Processing: {path.name}")

    try:
        text = read_input_text(path)
    except (UnicodeDecodeError, RuntimeError) as e:
        print(f"    ERROR: {e}")
        return []

    # Detect dialogue format
    if '__eou__' in text[:2000]:
        sentences = process_dialogue_format(text)
        print(f"    Dialogue format: {len(sentences)} utterances")
        return sentences

    # Standard pipeline
    text = normalize_text(text)
    text = strip_gutenberg(text)
    text = strip_front_matter(text)
    text = strip_back_matter(text)
    text = strip_reference_sections(text)

    paragraphs = assemble_paragraphs(text)
    sentences = []
    for para in paragraphs:
        for s in split_into_sentences(para):
            # Light cleanup
            s = re.sub(r'\s+', ' ', s).strip()
            s = re.sub(r'\s+([,\.;:!\?])', r'\1', s)
            # Remove leading punctuation artifacts
            s = re.sub(r'^[\s,\.;:]+', '', s).strip()
            if is_good_sentence(s):
                sentences.append(s)

    print(f"    {len(paragraphs)} paragraphs -> {len(sentences)} sentences")
    return sentences


def main():
    script_dir = Path(__file__).parent
    raw_dir = script_dir / "raw_books"
    output_dir = script_dir / "cleaned_books"

    # Support being called with args: clean_books.py <input_file> <output_dir>
    # (used by the brain's /api/upload endpoint)
    if len(sys.argv) >= 3:
        input_path = Path(sys.argv[1])
        output_dir = Path(sys.argv[2])
        output_dir.mkdir(parents=True, exist_ok=True)
        sentences = process_file(input_path)
        if sentences:
            out_path = output_dir / f"{input_path.stem}.txt"
            out_path.write_text('\n'.join(sentences) + '\n', encoding='utf-8')
            print(json.dumps({
                "status": "ok",
                "name": input_path.stem,
                "sentences": len(sentences),
            }))
        else:
            print(json.dumps({
                "status": "error",
                "message": f"No sentences extracted from {input_path.name}",
            }))
        return

    # Batch mode: process all raw_books
    if not raw_dir.is_dir():
        print(f"ERROR: raw_books/ not found at {raw_dir}")
        return

    output_dir.mkdir(exist_ok=True)

    input_files = sorted(
        f for f in raw_dir.iterdir()
        if f.is_file() and f.suffix.lower() in {'.txt', '.pdf'}
    )

    print(f"Found {len(input_files)} book files in raw_books/\n")
    print("=" * 60)

    total = 0
    for path in input_files:
        sentences = process_file(path)
        if sentences:
            out_path = output_dir / f"{path.stem}.txt"
            out_path.write_text('\n'.join(sentences) + '\n', encoding='utf-8')
            total += len(sentences)

    print("=" * 60)
    print(f"\nDone! {total} total sentences from {len(input_files)} files")
    print(f"Output: {output_dir}")


if __name__ == "__main__":
    main()
