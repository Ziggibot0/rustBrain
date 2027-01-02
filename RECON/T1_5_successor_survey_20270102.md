# T1.5 Successor-Rank Survey — 2027-01-02

**Question:** does the weight structure know what followed this word?
The 01-01 smoke test found the true successor of a fed word ("truth" → "universally")
NOT among its 1,043 outgoing edges. This survey generalizes that to two arms with
identical pair extraction, using the read-only `/api/edges` readout (e811d1a).

**Harness:** `survey_successors.py` (copied here). POST /api/edges {word, target}
per unique (owner, successor) consecutive-word pair; pure read (endpoint creates and
modifies nothing; the physics thread answers next tick). Brain: caden_t15.exe on the
post-T1.4 December state (60,379 nodes), run_live/, PID 18476, port 7070.

**Arms:**
- **fed** — consecutive word pairs from sentences that WERE fed (books[0:8] per the
  12-31 feed logs, GreatExpectations truncated at its fed count 3,255), sampled with
  seed 20270102 until 300 unique pairs (first ~80 sampled sentences).
- **holdout** — consecutive word pairs from the SAME 75 baseline probe sentences
  (PROBE_RESULTS.jsonl, seed 20270101) that scored 0.0 on next-word. 1,175 unique pairs.

Eligibility: both sides ≥2 alphanumeric chars (endpoint trims punctuation itself).
Full per-pair records: `SURVEY_RESULTS.jsonl` (1,475 records, 0 query errors);
aggregates: `SURVEY_SUMMARY.json`.

## Results

| metric | fed (300 pairs) | holdout (1,175 pairs) |
|---|---|---|
| owner node exists | 100% | 100% |
| successor node exists | 100% | 99.6% |
| **successor EDGE found** | **31.3% (94)** | **51.1% (601)** |
| rank when found: median | 3,422 | 3,074 |
| rank p25 / p75 | 1,720 / 7,457 | 915 / 9,045 |
| rank ≤10 | **0.0%** | **0.3% (2)** |
| rank ≤100 | 4.3% | 4.2% |
| rank ≤1000 | 19.1% | 25.6% |
| owner n_edges: median / mean | 3,603 / 5,545 | 2,590 / 5,227 |
| owner max weight: median | **0.1194 (= fan-out)** | **0.1194 (= fan-out)** |
| successor weight: median (p25/p75) | 0.0369 (0.0168/0.0740) | 0.0501 (0.0276/0.0845) |
| successor weight ÷ owner max: median | 0.27 | 0.39 |
| successor edge AT initial weight 0.1194 | 3.2% | 2.7% |
| top-5: initial-weight fan-out fraction | **78.1%** | **76.8%** |
| top-5: punctuation fraction | 1.4% | 1.3% |
| top-1 is punctuation | 1.3% | 1.1% |

Examples (fed arm):
- `Raskolnikov` → `followed`: rank 658/2,481, w=0.0545; top-3 = sardonically /
  surprised / leaping, all 0.119 (semantic fan-out).
- `her` → `and`: rank 3,359/7,270, w=0.0322; top-3 = anguish 0.255 / adds 0.213 /
  doctoring 0.175 (STRENGTHENED associative edges — not sequential).
- `chuckled` → `over`: rank 21/97, w=0.0656.

Holdout found-edge successors are dominated by function words: the (32), to (14),
of (14), is (13), and (13), you (9), in (8), it (7), as (7), can (6).

## Verdict

1. **The flat next-word metric fails on the weight structure itself, not just the
   dynamic readout.** Successor edges exist for only 31% (fed) / 51% (holdout) of
   bigrams; when they exist they are WEAK (~⅓–⅖ of fan-out weight) and BURIED
   (median rank ~3,000+ of ~3,000; top-10 hits 0/94 fed, 2/601 holdout). The Part B
   zero is overdetermined: quiescence AND structure.
2. **Edge presence does not track fed-ness** (holdout 51% > fed 31%) → successor
   edges are NOT a sequential-learning signature; they reflect corpus-wide bigram
   frequency (function words dominate found edges) plus fan-out. If sequential
   learning had linked consecutive words, the fed arm would dominate — it does not.
3. **The weight structure is fan-out-dominated and weakly plastic at word level:**
   the median word node's STRONGEST edge is still the initial fan-out weight
   (0.1194 = tanh(INITIAL_WEIGHT=0.12)) — never strengthened; 78% of top-5 edges are
   initial-weight fan-out; the top of the list is semantic/associative neighbors,
   never what followed.
4. **Punctuation is NOT the main junk** (1.3–1.4% of top-5) — correcting the 01-01
   smoke-test emphasis on punctuation-glued tokens. The junk is initial-weight
   semantic fan-out at ingest.
5. **Successor edges are distinct from fan-out** (only ~3% sit at 0.1194) — they are
   separate weak edges (co-firing-formed), just never differentiated upward.

## What this means for the axes

- **C hover loop:** cannot fix next-word — it addresses access (quiescence), not
  structure. The survey shows structure is zero even for fed text. Keep C only as a
  sustained-activity/astability experiment (Sean's open-system framing), NOT as the
  next-word fix.
- **T1.6 diet (reading pile):** the word-level next-word canary stays ~0 for
  structural reasons — supply-side fixes cannot re-rank a fan-out-dominated
  structure. The trial's IDEA-LEVEL (concept-cluster) metric becomes the primary
  signal, now data-backed; the diet still addresses the quiescence half. Sean's
  "next-word is the wrong METRIC" pushback (01-02) is now structurally proven.
- **Newly surfaced mechanism question:** why does edge formation never create or
  strengthen sequential links? Candidates: ingest fan-out noise drowning the Hebbian
  signal; eligibility-trace timing vs the 2–4 s association lag; feed pacing.
  **Decisive cheap probe:** feed the same sentence repeatedly and measure the
  successor edge's weight/rank before vs after — does repetition strengthen it at
  all? (This is exactly T1.6's ~5-reads-per-book repetition lever.)

## Next

1. Repeated-sentence edge-formation probe (does repeated feeding strengthen the
   successor edge? — decides whether sequential links can form at all).
2. T1.6 diet-trial design with idea-level metric as primary (recorded 01-02
   decision: "design a trial").

Full per-pair data: `SURVEY_RESULTS.jsonl` (this folder) · aggregates:
`SURVEY_SUMMARY.json` · harness: `survey_successors.py`. Thread record:
PROJECT_THREAD.md decision log 2027-01-02.