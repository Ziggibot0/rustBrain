"""
Bulk Wikipedia ingestor for diverse training text.

What it does:
1) Crawls broad topic categories (history, science, geography, nature, biology, english)
2) Downloads plain-text Wikipedia extracts for many pages
3) Saves raw text to books/raw_books/
4) Cleans into sentence-per-line files in books/cleaned_books/ using clean_books.py

Usage examples:
  python books/fetch_wikipedia.py --target-pages 600 --depth 1
  python books/fetch_wikipedia.py --target-pages 1200 --depth 2 --min-chars 3000
"""

import argparse
import hashlib
import json
import random
import re
import time
import urllib.parse
import urllib.request
from pathlib import Path

from clean_books import process_file

WIKI_API = "https://en.wikipedia.org/w/api.php"
USER_AGENT = "rustBrainWikipediaIngestor/1.0 (local dataset builder)"

DOMAIN_CATEGORIES = {
    "history": [
        "Category:World history",
        "Category:Ancient history",
        "Category:Medieval history",
        "Category:Modern history",
        "Category:History of science",
        "Category:Military history",
        "Category:Cultural history",
    ],
    "science": [
        "Category:Science",
        "Category:Physics",
        "Category:Chemistry",
        "Category:Astronomy",
        "Category:Earth sciences",
        "Category:Mathematics",
        "Category:Computer science",
    ],
    "geography": [
        "Category:Geography",
        "Category:Physical geography",
        "Category:Human geography",
        "Category:Cartography",
        "Category:Countries",
        "Category:Cities",
    ],
    "nature": [
        "Category:Nature",
        "Category:Ecology",
        "Category:Environmental science",
        "Category:Geology",
        "Category:Meteorology",
        "Category:Oceanography",
        "Category:Climate",
    ],
    "biology": [
        "Category:Biology",
        "Category:Genetics",
        "Category:Evolutionary biology",
        "Category:Cell biology",
        "Category:Zoology",
        "Category:Botany",
        "Category:Microbiology",
    ],
    "english": [
        "Category:English language",
        "Category:Linguistics",
        "Category:English literature",
        "Category:Grammar",
        "Category:Rhetoric",
        "Category:Poetry",
        "Category:Writing",
    ],
    "philosophy": [
        "Category:Philosophy",
        "Category:Ethics",
        "Category:Epistemology",
        "Category:Philosophy of mind",
        "Category:Philosophy of science",
        "Category:Metaphysics",
        "Category:Logic",
        "Category:Stoicism",
    ],
    "wisdom": [
        "Category:Virtue",
        "Category:Altruism",
        "Category:Empathy",
        "Category:Philosophical movements",
        "Category:Humanism",
        "Category:Human rights",
        "Category:Peace",
        "Category:Social philosophy",
    ],
    "wonder": [
        "Category:Cosmology",
        "Category:Astrophysics",
        "Category:Deep sea",
        "Category:Biomes",
        "Category:Forests",
        "Category:Coral reefs",
        "Category:Symbiosis",
        "Category:Animal cognition",
    ],
    "physical_laws": [
        "Category:Fundamental physics concepts",
        "Category:Conservation laws",
        "Category:Electromagnetism",
        "Category:Gravitation",
        "Category:Optics",
        "Category:Particle physics",
        "Category:Cosmological theories",
    ],
}

CORE_TITLES = {
    "history": [
        "History",
        "Ancient history",
        "Middle Ages",
        "Early modern period",
        "Industrial Revolution",
        "French Revolution",
        "World War I",
        "World War II",
        "Roman Empire",
        "History of China",
        "History of India",
        "History of Africa",
        "History of science",
        "History of medicine",
        "Economic history",
        "Age of Enlightenment",
        "Renaissance",
        "Abolition of slavery",
        "Civil rights movement",
        "History of human rights",
        "Ancient Greek philosophy",
    ],
    "science": [
        "Science",
        "Scientific method",
        "Physics",
        "Chemistry",
        "Astronomy",
        "Mathematics",
        "Earth science",
        "Climate science",
        "Quantum mechanics",
        "Theory of relativity",
        "Thermodynamics",
        "Periodic table",
        "Computer science",
        "Artificial intelligence",
        "Neuroscience",
        "Laws of thermodynamics",
        "Speed of light",
        "Conservation of energy",
        "Entropy",
        "Standard Model",
        "Electromagnetism",
        "Newton's laws of motion",
        "Gravity",
        "Wave",
        "Light",
    ],
    "geography": [
        "Geography",
        "Physical geography",
        "Human geography",
        "Geopolitics",
        "Cartography",
        "Map projection",
        "Plate tectonics",
        "Hydrology",
        "Urban geography",
        "Globalization",
        "Demographics",
        "Migration",
        "Sustainable development",
        "United Nations",
        "World population",
    ],
    "nature": [
        "Nature",
        "Ecology",
        "Ecosystem",
        "Biodiversity",
        "Conservation biology",
        "Natural environment",
        "Geology",
        "Oceanography",
        "Meteorology",
        "Water cycle",
        "Biogeochemical cycle",
        "Natural disaster",
        "Renewable energy",
        "Sustainability",
        "Environmental science",
        "Old-growth forest",
        "Coral reef",
        "Rainforest",
        "Photosynthesis",
        "Pollination",
        "Symbiosis",
        "Migration (ecology)",
        "Deep sea",
        "Tundra",
        "Savanna",
        "Mycorrhiza",
        "Carbon cycle",
        "Nitrogen cycle",
        "River ecosystem",
        "Keystone species",
    ],
    "biology": [
        "Biology",
        "Cell biology",
        "Genetics",
        "DNA",
        "Evolution",
        "Natural selection",
        "Molecular biology",
        "Microbiology",
        "Botany",
        "Zoology",
        "Human body",
        "Immune system",
        "Neurobiology",
        "Developmental biology",
        "Taxonomy (biology)",
        "Consciousness",
        "Animal cognition",
        "Circadian rhythm",
        "Homeostasis",
        "Epigenetics",
        "Biosphere",
        "Tree of life (biology)",
        "Endosymbiont",
        "Nervous system",
        "Plant",
        "Mutualism (biology)",
        "Embryology",
        "Biomechanics",
    ],
    "english": [
        "English language",
        "History of English",
        "English grammar",
        "Phonology",
        "Semantics",
        "Pragmatics",
        "Linguistics",
        "Syntax",
        "Etymology",
        "Rhetoric",
        "Poetry",
        "Narrative",
        "English literature",
        "Shakespeare",
        "Writing",
        "Metaphor",
        "Allegory",
        "Essay",
        "Literary criticism",
    ],
    "philosophy": [
        "Philosophy",
        "Epistemology",
        "Metaphysics",
        "Ethics",
        "Logic",
        "Aesthetics",
        "Stoicism",
        "Existentialism",
        "Socrates",
        "Plato",
        "Aristotle",
        "Immanuel Kant",
        "Marcus Aurelius",
        "Epicurus",
        "Baruch Spinoza",
        "Philosophy of mind",
        "Philosophy of science",
        "Virtue ethics",
        "Categorical imperative",
        "Eudaimonia",
        "Moral philosophy",
        "Free will",
        "Determinism",
        "Empiricism",
        "Rationalism",
    ],
    "wisdom": [
        "Golden Rule",
        "Empathy",
        "Compassion",
        "Altruism",
        "Kindness",
        "Forgiveness",
        "Gratitude",
        "Humility",
        "Patience",
        "Courage",
        "Wisdom",
        "Virtue",
        "Human dignity",
        "Universal Declaration of Human Rights",
        "Nonviolence",
        "Civil disobedience",
        "Mahatma Gandhi",
        "Martin Luther King Jr.",
        "Nelson Mandela",
        "Desmond Tutu",
        "Humanism",
        "Ubuntu philosophy",
        "Emotional intelligence",
        "Mindfulness",
        "Introspection",
    ],
    "wonder": [
        "Observable universe",
        "Cosmic microwave background",
        "Hubble Deep Field",
        "Pale Blue Dot",
        "Solar System",
        "Milky Way",
        "Black hole",
        "Neutron star",
        "Nebula",
        "Exoplanet",
        "Abiogenesis",
        "Origin of life",
        "Great Barrier Reef",
        "Amazon rainforest",
        "Mariana Trench",
        "Aurora (astronomy)",
        "Bioluminescence",
        "Migration",
        "Whale",
        "Octopus",
        "Cephalopod intelligence",
        "Elephant cognition",
        "Crow intelligence",
        "Mycorrhizal network",
        "Tardigrade",
    ],
    "physical_laws": [
        "Physical law",
        "Conservation law",
        "Conservation of energy",
        "Conservation of momentum",
        "Newton's laws of motion",
        "Laws of thermodynamics",
        "Maxwell's equations",
        "Planck constant",
        "Boltzmann constant",
        "Speed of light",
        "Uncertainty principle",
        "Wave-particle duality",
        "General relativity",
        "Special relativity",
        "Entropy",
        "Noether's theorem",
        "Fundamental interaction",
        "Standard Model",
        "Cosmological constant",
        "Fine-tuned universe",
    ],
}

TITLE_BLOCKLIST = [
    r"^List of ",
    r"^Timeline of ",
    r"^Index of ",
    r"^Outline of ",
    r"^Glossary of ",
    r"\(disambiguation\)$",
]
TITLE_BLOCK_RE = [re.compile(p, re.IGNORECASE) for p in TITLE_BLOCKLIST]


def wiki_api(params):
    """Call Wikipedia API and return JSON."""
    payload = {
        "format": "json",
        "formatversion": 2,
        **params,
    }
    url = WIKI_API + "?" + urllib.parse.urlencode(payload)
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(req, timeout=30) as resp:
        return json.loads(resp.read().decode("utf-8"))


def looks_useful_title(title):
    if ":" in title:
        return False
    for pat in TITLE_BLOCK_RE:
        if pat.search(title):
            return False
    return True


def get_category_members(category, member_type, max_items):
    """Fetch category members with continuation support."""
    out = []
    cont = None

    while len(out) < max_items:
        params = {
            "action": "query",
            "list": "categorymembers",
            "cmtitle": category,
            "cmtype": member_type,
            "cmlimit": min(500, max_items - len(out)),
        }
        if cont:
            params["cmcontinue"] = cont

        data = wiki_api(params)
        members = data.get("query", {}).get("categorymembers", [])
        out.extend(members)

        cont = data.get("continue", {}).get("cmcontinue")
        if not cont:
            break

    return out


def collect_titles_for_domain(seed_categories, depth, page_budget, rng):
    """Collect page titles from seed categories and subcategories."""
    found = set()
    seen_categories = set()
    queue = [(cat, 0) for cat in seed_categories]

    while queue and len(found) < page_budget * 3:
        category, d = queue.pop(0)
        if category in seen_categories:
            continue
        seen_categories.add(category)

        try:
            pages = get_category_members(category, "page", 400)
        except Exception as exc:
            print(f"  WARN: failed category pages for {category}: {exc}")
            continue

        for p in pages:
            title = p.get("title", "").strip()
            if title and looks_useful_title(title):
                found.add(title)

        if d < depth:
            try:
                subs = get_category_members(category, "subcat", 200)
                for s in subs:
                    sub_title = s.get("title", "").strip()
                    if sub_title.startswith("Category:"):
                        queue.append((sub_title, d + 1))
            except Exception as exc:
                print(f"  WARN: failed subcategories for {category}: {exc}")

    titles = list(found)
    rng.shuffle(titles)
    return titles[:page_budget]


def build_domain_selection(domain, depth, page_budget, rng):
    """Use high-value core pages first, then backfill with diverse category pages."""
    selected = []
    seen = set()

    for title in CORE_TITLES.get(domain, []):
        if looks_useful_title(title) and title not in seen:
            selected.append(title)
            seen.add(title)
            if len(selected) >= page_budget:
                return selected

    needed = max(0, page_budget - len(selected))
    if needed == 0:
        return selected

    candidates = collect_titles_for_domain(
        DOMAIN_CATEGORIES[domain],
        depth=depth,
        page_budget=needed * 3,
        rng=rng,
    )
    for title in candidates:
        if title not in seen:
            selected.append(title)
            seen.add(title)
            if len(selected) >= page_budget:
                break

    return selected


def fetch_page_extract(title):
    """Fetch full plain-text extract for one page title."""
    params = {
        "action": "query",
        "prop": "extracts",
        "redirects": 1,
        "titles": title,
        "explaintext": 1,
        "exsectionformat": "plain",
    }
    data = wiki_api(params)
    pages = data.get("query", {}).get("pages", [])
    if not pages:
        return ""
    return (pages[0].get("extract") or "").strip()


def slugify(title):
    slug = re.sub(r"[^a-zA-Z0-9]+", "_", title).strip("_").lower()
    return slug[:120] if slug else "untitled"


def save_raw_article(raw_dir, domain, title, text):
    slug = slugify(title)
    base = f"wiki_{domain}_{slug}"
    path = raw_dir / f"{base}.txt"

    if path.exists():
        digest = hashlib.md5(title.encode("utf-8")).hexdigest()[:8]
        path = raw_dir / f"{base}_{digest}.txt"

    header = (
        f"Title: {title}\n"
        f"Domain: {domain}\n"
        f"Source: Wikipedia\n\n"
    )
    path.write_text(header + text + "\n", encoding="utf-8")
    return path


def ingest(args):
    script_dir = Path(__file__).parent
    raw_dir = script_dir / "raw_books"
    clean_dir = script_dir / "cleaned_books"
    raw_dir.mkdir(parents=True, exist_ok=True)
    clean_dir.mkdir(parents=True, exist_ok=True)

    rng = random.Random(args.seed)

    domains = list(DOMAIN_CATEGORIES.keys())
    per_domain = max(1, args.target_pages // len(domains))

    print("Collecting candidate titles by domain...")
    selected = {}
    for domain in domains:
        print(f"- {domain}: collecting up to {per_domain} titles")
        titles = build_domain_selection(
            domain,
            depth=args.depth,
            page_budget=per_domain,
            rng=rng,
        )
        selected[domain] = titles
        print(f"  selected {len(titles)} titles")

    total_titles = sum(len(v) for v in selected.values())
    print(f"\nTotal selected titles: {total_titles}")

    downloaded = 0
    cleaned = 0
    for domain in domains:
        for title in selected[domain]:
            try:
                text = fetch_page_extract(title)
            except Exception as exc:
                print(f"  WARN: fetch failed for '{title}': {exc}")
                continue

            if len(text) < args.min_chars:
                continue

            raw_path = save_raw_article(raw_dir, domain, title, text)
            downloaded += 1

            sentences = process_file(raw_path)
            if sentences:
                out_path = clean_dir / f"{raw_path.stem}.txt"
                out_path.write_text("\n".join(sentences) + "\n", encoding="utf-8")
                cleaned += 1

            if args.sleep_ms > 0:
                time.sleep(args.sleep_ms / 1000.0)

            if downloaded % 25 == 0:
                print(f"  Progress: downloaded {downloaded}, cleaned {cleaned}")

    print("\nIngest complete")
    print(f"Downloaded raw pages: {downloaded}")
    print(f"Cleaned output files:  {cleaned}")
    print(f"Raw dir:    {raw_dir}")
    print(f"Clean dir:  {clean_dir}")


def parse_args():
    parser = argparse.ArgumentParser(description="Bulk ingest diverse Wikipedia pages")
    parser.add_argument("--target-pages", type=int, default=600,
                        help="Total pages to target across domains")
    parser.add_argument("--depth", type=int, default=1,
                        help="Category crawl depth (0-2 is usually enough)")
    parser.add_argument("--min-chars", type=int, default=2500,
                        help="Minimum extract length to keep a page")
    parser.add_argument("--seed", type=int, default=42,
                        help="Random seed for deterministic page sampling")
    parser.add_argument("--sleep-ms", type=int, default=75,
                        help="Delay between API requests in milliseconds")
    return parser.parse_args()


if __name__ == "__main__":
    ingest(parse_args())
