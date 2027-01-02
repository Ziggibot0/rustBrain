#!/usr/bin/env python3
"""
survey_successors.py — T1.5 successor-rank survey (measurement-first, 2027-01-02).

Question: does the weight structure know what followed this word?
The 01-01 smoke test found the true successor of a fed word ("truth" ->
"universally") NOT among its 1,043 outgoing edges, with the top edges being
duplicate initial-weight fan-out to junk tokens. This survey generalizes that
to two arms with identical pair extraction:

  fed     — consecutive word pairs from sentences that WERE fed (books[0:8]
            per the 12-31 feed logs, GreatExpectations truncated at its fed
            count 3255), sampled with seed 20270102 until >=300 unique pairs.
  holdout — consecutive word pairs from the SAME 75 baseline probe sentences
            (PROBE_RESULTS.jsonl, seed 20270101) that scored 0.0 on next-word.

Per unique (owner, successor) pair: POST /api/edges {word, target} (pure read,
the endpoint creates/modifies nothing) and record:
  owner_found, n_edges, stats; successor: node exists? edge exists? rank
  among outgoing edges by weight desc; weight; top-5 composition (punctuation
  fraction + initial-weight fan-out fraction, fingerprint |w| ~ 0.1194 =
  tanh(INITIAL_WEIGHT=0.12)).

Read-only against the arena. Output: SURVEY_RESULTS.jsonl (one record per
unique pair, flushed) + SURVEY_SUMMARY.json + printed summary. Stdlib only.
"""
import json
import os
import random
import time
import urllib.request
import urllib.parse

HERE = os.path.dirname(os.path.abspath(__file__))
BASE = os.environ.get("BRAIN_BASE", "http://127.0.0.1:7070")

FED_BOOK_COUNT = 8          # books[0:8] walked by the 12-31 feeds
GE_FED_COUNT = 3255         # GreatExpectations sentences fed before the cutoff
GE_BOOK = "GreatExpectations"
INIT_W_SAT = 0.1194         # saturate_weight(0.12) — ingest fan-out fingerprint
INIT_W_TOL = 0.002
FED_TARGET_PAIRS = 300      # stop sampling fed arm at this many unique pairs
FED_MAX_SENTENCES = 80

def log(msg):
    print(f"[{time.strftime('%H:%M:%S')}] {msg}", flush=True)

def get(path, timeout=30):
    with urllib.request.urlopen(BASE + path, timeout=timeout) as r:
        return json.loads(r.read().decode())

def post_edges(word, target, tries=4):
    data = json.dumps({"word": word, "target": target}).encode("utf-8")
    req = urllib.request.Request(BASE + "/api/edges", data=data,
                                 headers={"Content-Type": "application/json"})
    last = None
    for a in range(tries):
        try:
            with urllib.request.urlopen(req, timeout=15) as r:
                resp = json.loads(r.read().decode())
            if resp.get("status") == "ok":
                return resp
            last = resp.get("message", "non-ok")
        except Exception as e:
            last = str(e)
        time.sleep(0.1 * (a + 1))
    return {"status": "error", "message": last}

def soft(w):
    return "".join(c for c in w.lower() if c.isalnum())

def eligible(w):
    return len(soft(w)) >= 2

def is_punct_text(t):
    """Top-edge target text with no alphanumerics = punctuation/junk token."""
    return len(soft(t or "")) == 0

def pairs_from(sentence):
    """Consecutive word pairs; both sides must be eligible (>=2 alnum chars)."""
    words = sentence.split()
    out = []
    for i in range(len(words) - 1):
        if eligible(words[i]) and eligible(words[i + 1]):
            out.append((words[i], words[i + 1]))
    return out

def build_fed_pool():
    """Sentences that WERE fed: books[0:8], GE truncated at GE_FED_COUNT."""
    books = get("/api/books")
    log(f"corpus lists {len(books)} books")
    try:
        ge_idx = books.index(GE_BOOK)
        log(f"{GE_BOOK} at book index {ge_idx} (expect {FED_BOOK_COUNT - 1})")
    except ValueError:
        ge_idx = -1
        log(f"WARN: {GE_BOOK} not in book list — fed pool = books[0:8] only")
    pool = []
    for i, name in enumerate(books[:FED_BOOK_COUNT]):
        try:
            sentences = get("/api/book/" + urllib.parse.quote(name))
        except Exception as e:
            log(f"  skip '{name}': {e}")
            continue
        if name == GE_BOOK:
            sentences = sentences[:GE_FED_COUNT]
        for s in sentences:
            s = s.strip()
            if s:
                pool.append((name, s))
    return pool

def build_holdout_sentences():
    """The exact 75 baseline probe sentences (PROBE_RESULTS.jsonl)."""
    path = os.path.join(HERE, "PROBE_RESULTS.jsonl")
    sents = []
    with open(path, encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            try:
                rec = json.loads(line)
            except json.JSONDecodeError:
                continue
            s = rec.get("sentence")
            if s:
                sents.append(s)
    return sents

def collect_pairs(pairs_iter, target_n):
    """Dedupe on (soft owner, soft successor); keep occurrence counts."""
    seen = {}
    for owner, succ in pairs_iter:
        k = (soft(owner), soft(succ))
        if k in seen:
            seen[k]["occurrences"] += 1
        else:
            seen[k] = {"owner": owner, "successor": succ, "occurrences": 1}
        if len(seen) >= target_n:
            break
    return list(seen.values())

def survey_pair(arm, pair):
    owner, succ = pair["owner"], pair["successor"]
    resp = post_edges(owner, succ)
    rec = {"arm": arm, "owner": owner, "successor": succ,
           "occurrences": pair["occurrences"], "ts": time.strftime("%H:%M:%S")}
    if resp.get("status") != "ok":
        rec["error"] = resp.get("message", "?")
        return rec
    rec["owner_found"] = resp.get("found", False)
    rec["n_edges"] = resp.get("n_edges", 0)
    rec["stats"] = resp.get("stats")
    top = resp.get("top", [])[:5]
    rec["top5"] = [{"target": t.get("target"), "weight": t.get("weight")}
                   for t in top]
    rec["top1_punct"] = is_punct_text(top[0].get("target")) if top else None
    rec["n_init_w_top5"] = sum(
        1 for t in top if t.get("weight") is not None
        and abs(t["weight"]) >= INIT_W_SAT - INIT_W_TOL
        and abs(t["weight"]) <= INIT_W_SAT + INIT_W_TOL)
    tgt = resp.get("target")
    if tgt is None:
        rec["successor_node_exists"] = False   # word not in arena at all
    else:
        rec["successor_node_exists"] = True
        rec["target_found"] = tgt.get("found", False)   # edge from owner?
        rec["target_rank"] = tgt.get("rank")
        rec["target_weight"] = tgt.get("weight")
    return rec

def summarize(name, recs):
    ok = [r for r in recs if "error" not in r]
    errs = len(recs) - len(ok)
    n = len(ok)
    if n == 0:
        return {"arm": name, "n": 0, "errors": errs}
    owner_found = [r for r in ok if r.get("owner_found")]
    node_exists = [r for r in owner_found if r.get("successor_node_exists")]
    edge_found = [r for r in node_exists if r.get("target_found")]
    ranks = sorted(r["target_rank"] for r in edge_found)
    n_edges = sorted(r["n_edges"] for r in owner_found)

    def q(xs, p):
        return xs[min(int(p * len(xs)), len(xs) - 1)] if xs else None

    def frac_le(xs, k):
        return sum(1 for x in xs if x <= k) / len(xs) if xs else None

    punct_fracs = [sum(1 for t in r["top5"] if is_punct_text(t["target"])) / len(r["top5"])
                   for r in owner_found if r.get("top5")]
    init_fracs = [r["n_init_w_top5"] / len(r["top5"])
                  for r in owner_found if r.get("top5")]
    tgt_weight_ratio = [
        (r["target_weight"] / r["stats"]["max"])
        for r in edge_found
        if r.get("stats") and r["stats"].get("max", 0) > 0 and r.get("target_weight")
    ]
    return {
        "arm": name,
        "unique_pairs": n,
        "total_occurrences": sum(r["occurrences"] for r in ok),
        "query_errors": errs,
        "owner_node_found_rate": len(owner_found) / n,
        "successor_node_exists_rate": len(node_exists) / n,
        "successor_edge_found_rate": len(edge_found) / n,
        "of_owner_found": {
            "successor_edge_found_rate": (len(edge_found) / len(owner_found))
                                         if owner_found else None,
        },
        "rank_when_found": {
            "n": len(ranks),
            "median": q(ranks, 0.5), "p25": q(ranks, 0.25), "p75": q(ranks, 0.75),
            "frac_le_10": frac_le(ranks, 10), "frac_le_100": frac_le(ranks, 100),
            "frac_le_1000": frac_le(ranks, 1000),
        },
        "owner_n_edges": {
            "median": q(n_edges, 0.5),
            "mean": (sum(n_edges) / len(n_edges)) if n_edges else None,
        },
        "top5_composition": {
            "mean_punct_fraction": (sum(punct_fracs) / len(punct_fracs))
                                   if punct_fracs else None,
            "mean_initial_weight_fraction": (sum(init_fracs) / len(init_fracs))
                                            if init_fracs else None,
            "top1_punct_rate": (sum(1 for r in owner_found if r.get("top1_punct"))
                                / len(owner_found)) if owner_found else None,
        },
        "target_weight_vs_owner_max": {
            "median_ratio": q(sorted(tgt_weight_ratio), 0.5) if tgt_weight_ratio else None,
            "frac_ge_half": (sum(1 for x in tgt_weight_ratio if x >= 0.5)
                             / len(tgt_weight_ratio)) if tgt_weight_ratio else None,
        },
    }

def main():
    # --- build pair sets ---
    fed_pool = build_fed_pool()
    log(f"fed pool: {len(fed_pool)} sentences (books[0:8], GE<={GE_FED_COUNT})")
    rng = random.Random(20270102)
    rng.shuffle(fed_pool)
    fed_iter = (p for _, s in fed_pool[:FED_MAX_SENTENCES] for p in pairs_from(s))
    fed_pairs = collect_pairs(fed_iter, FED_TARGET_PAIRS)
    log(f"fed arm: {len(fed_pairs)} unique pairs (from first {min(FED_MAX_SENTENCES, len(fed_pool))} sampled sentences)")

    holdout_sents = build_holdout_sentences()
    log(f"holdout arm: {len(holdout_sents)} baseline probe sentences")
    hold_iter = (p for s in holdout_sents for p in pairs_from(s))
    hold_pairs = collect_pairs(hold_iter, 10**9)
    log(f"holdout arm: {len(hold_pairs)} unique pairs")

    out = open(os.path.join(HERE, "SURVEY_RESULTS.jsonl"), "w", encoding="utf-8")
    summaries = []
    for arm, pairs in (("fed", fed_pairs), ("holdout", hold_pairs)):
        log(f"--- surveying {arm} arm ({len(pairs)} pairs) ---")
        recs = []
        for i, pair in enumerate(pairs):
            rec = survey_pair(arm, pair)
            recs.append(rec)
            out.write(json.dumps(rec, ensure_ascii=False) + "\n")
            if (i + 1) % 50 == 0 or i + 1 == len(pairs):
                out.flush()
                found = sum(1 for r in recs if r.get("target_found"))
                log(f"  {i+1}/{len(pairs)} (edges found so far: {found})")
            time.sleep(0.02)
        summaries.append(summarize(arm, recs))
    out.close()

    with open(os.path.join(HERE, "SURVEY_SUMMARY.json"), "w", encoding="utf-8") as f:
        json.dump({"seed_fed": 20270102, "holdout_source": "PROBE_RESULTS.jsonl (seed 20270101)",
                   "arms": summaries}, f, ensure_ascii=False, indent=2)
    log("SUMMARY " + json.dumps(summaries, ensure_ascii=False))

if __name__ == "__main__":
    main()