//! Ranking for `mosio registry search` over namespace items: a BM25-style score across weighted fields, with light
//! English/Indonesian stemming and a small built-in synonym map, so a topic ("how a bicycle gear works", "cara kerja
//! mesin") finds the item whose job fits, not only the one whose words are the same. Pure and deterministic: the
//! same items and query give the same order and the same scores on every machine (ties break on the id).

use serde_json::{Value, json};

/// What the ranker reads of one item.
#[derive(Debug, Clone, Default)]
pub struct Cand {
    pub id: String,
    pub name: String,
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    /// the "use when" / "good for" lines (RECIPE.md of a cached item, else the description's "Good for ..." sentence)
    pub use_when: String,
    /// the item's one-paragraph summary (the quote block that opens RECIPE.md), when the item is cached
    pub job: String,
    /// font items: the family name, category (serif, handwritten...), subsets (latin-ext...) and whether it is variable
    pub family: String,
    pub category: String,
    pub subsets: Vec<String>,
    pub variable: bool,
}

/// One ranked item: its position in the input, the score and how each query word matched.
#[derive(Debug, Clone)]
pub struct Ranked {
    pub idx: usize,
    pub score: f64,
    pub matched: Vec<Value>,
}

const STOP: &[&str] = &[
    "a",
    "an",
    "the",
    "of",
    "and",
    "or",
    "to",
    "in",
    "on",
    "at",
    "for",
    "with",
    "from",
    "by",
    "is",
    "are",
    "was",
    "were",
    "be",
    "it",
    "its",
    "this",
    "that",
    "these",
    "those",
    "how",
    "what",
    "why",
    "when",
    "which",
    "who",
    "do",
    "does",
    "did",
    "can",
    "you",
    "we",
    "they",
    "my",
    "your",
    "our",
    "me",
    "as",
    "about",
    "into",
    "like",
    "just",
    "so",
    "yang",
    "di",
    "ke",
    "dari",
    "dan",
    "atau",
    "apa",
    "itu",
    "ini",
    "untuk",
    "dengan",
    "pada",
    "adalah",
    "bisa",
    "cara",
    "bagaimana",
    "kenapa",
    "mengapa",
    "saya",
    "kamu",
    "kita",
    "ada",
    "ya",
    "tidak",
    "look",
    "looks",
    "inside",
];

/// Words that mean the same topic in English and Indonesian (and near neighbours). A query word matches any word of its
/// group at 0.7 of the weight of an exact match. Words are stemmed like the text.
const GROUPS: &[&str] = &[
    "work works working kerja bekerja mechanism mekanisme",
    "machine machines mesin engine gear gigi roda mechanical mekanik product produk device alat teknologi technology engineering engineer bicycle bike sepeda vehicle motor mobil",
    "cell sel biology biologi microscope mikroskop mikroskopis organism bakteri bacteria specimen lab science sains tissue jaringan",
    "history histories sejarah arsip archive origin asal invent invention discover discovery timeline kronologi",
    "story stories cerita kisah tale dongeng narrative narasi fiction fiksi kids anak",
    "data chart grafik statistic statistik number angka graph report laporan",
    "paint painting lukis lukisan ink tinta art seni",
    "handwritten handwriting script cursive tulisan",
    "mono monospace code coding kode",
    "class classes kelas school sekolah lesson pelajaran edukasi education belajar learn teach ajar",
];

const FIELDS: &[(&str, f64)] = &[
    ("name", 3.0),
    ("title", 3.0),
    ("tags", 2.5),
    ("description", 1.5),
    ("use_when", 1.5),
    ("job", 1.0),
    ("family", 3.0),
    ("category", 2.5),
    ("subsets", 2.0),
    ("variable", 1.0),
];
const K1: f64 = 1.2;
const B: f64 = 0.3;
/// Below this many items (after the type, ratio and namespace filters) every item is returned, matched or not.
pub const RETURN_ALL_UNDER: usize = 20;

fn fold_char(c: char) -> Option<char> {
    let c = c.to_lowercase().next()?;
    Some(match c {
        'a'..='z' | '0'..='9' => c,
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ý' | 'ÿ' => 'y',
        _ => return None,
    })
}

/// Light stemming for English and Indonesian: one suffix, then one prefix, never leaving fewer than 4 letters.
fn stem(w: &str) -> String {
    let mut w = w.to_string();
    if w.len() <= 3 || w.bytes().all(|b| b.is_ascii_digit()) {
        return w;
    }
    for (suf, rep) in
        [("ies", "y"), ("ing", ""), ("ed", ""), ("es", ""), ("s", ""), ("nya", ""), ("lah", ""), ("kah", ""), ("kan", ""), ("an", "")]
    {
        let es_ok = suf != "es" || ["ses", "xes", "zes", "ches", "shes"].iter().any(|e| w.ends_with(e));
        if es_ok && w.ends_with(suf) && w.len() - suf.len() + rep.len() >= 4 && !(suf == "s" && w.ends_with("ss")) {
            w.truncate(w.len() - suf.len());
            w.push_str(rep);
            break;
        }
    }
    for pre in ["meng", "mem", "men", "ber", "per", "pen", "ter", "di", "ke", "se"] {
        if w.starts_with(pre) && w.len() - pre.len() >= 4 {
            w.drain(..pre.len());
            break;
        }
    }
    w
}

/// Lowercase, accents and punctuation removed, split into words, stop words dropped, stemmed.
pub fn tokens(s: &str) -> Vec<String> {
    let folded: String = s.chars().map(|c| fold_char(c).unwrap_or(' ')).collect();
    folded.split_whitespace().filter(|t| t.len() > 1 && !STOP.contains(t)).map(stem).collect()
}

fn group_of(t: &str) -> impl Iterator<Item = String> + '_ {
    GROUPS.iter().filter(move |g| g.split(' ').any(|w| stem(w) == t)).flat_map(|g| g.split(' ').map(stem))
}

fn field_text(c: &Cand, f: &str) -> String {
    match f {
        "name" => c.name.clone(),
        "title" => c.title.clone(),
        "tags" => c.tags.join(" "),
        "description" => c.description.clone(),
        "use_when" => c.use_when.clone(),
        "family" => c.family.clone(),
        "category" => c.category.clone(),
        "subsets" => c.subsets.join(" "),
        "variable" => {
            if c.variable {
                "variable".into()
            } else {
                String::new()
            }
        }
        _ => c.job.clone(),
    }
}

/// Scores every candidate against the query, best first (ties by id). Candidates that match nothing are included with
/// score 0 and no `matched` entries; the caller decides whether to keep them.
pub fn rank(items: &[Cand], query: &str) -> Vec<Ranked> {
    let mut qs: Vec<String> = Vec::new();
    for t in tokens(query) {
        if !qs.contains(&t) {
            qs.push(t);
        }
    }
    let docs: Vec<Vec<(&str, f64, Vec<String>)>> =
        items.iter().map(|c| FIELDS.iter().map(|(f, w)| (*f, *w, tokens(&field_text(c, f)))).collect()).collect();
    let lens: Vec<f64> = docs.iter().map(|d| d.iter().map(|f| f.2.len()).sum::<usize>() as f64).collect();
    let avg = (lens.iter().sum::<f64>() / items.len().max(1) as f64).max(1.0);
    let n = items.len() as f64;
    let mut out: Vec<Ranked> = (0..items.len()).map(|idx| Ranked { idx, score: 0.0, matched: Vec::new() }).collect();
    for q in &qs {
        let mut ex: Vec<(String, f64)> = vec![(q.clone(), 1.0)];
        for g in group_of(q) {
            if !ex.iter().any(|e| e.0 == g) {
                ex.push((g, 0.7));
            }
        }
        let weight = |t: &String| ex.iter().find(|e| &e.0 == t).map(|e| e.1);
        let per_doc: Vec<(f64, Vec<&str>)> = docs
            .iter()
            .map(|d| {
                let (mut wtf, mut fields) = (0.0, Vec::new());
                for (f, w, ts) in d {
                    let hit: f64 = ts.iter().filter_map(weight).sum();
                    if hit > 0.0 {
                        wtf += w * hit;
                        fields.push(*f);
                    }
                }
                (wtf, fields)
            })
            .collect();
        let df = per_doc.iter().filter(|p| p.0 > 0.0).count() as f64;
        let idf = (1.0 + (n - df + 0.5) / (df + 0.5)).ln();
        for (i, (wtf, fields)) in per_doc.into_iter().enumerate() {
            if wtf > 0.0 {
                out[i].score += idf * wtf * (K1 + 1.0) / (wtf + K1 * (1.0 - B + B * lens[i] / avg));
                out[i].matched.push(json!({ "word": q, "in": fields }));
            }
        }
    }
    for r in &mut out {
        r.score = (r.score * 1e4).round() / 1e4;
    }
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| items[a.idx].id.cmp(&items[b.idx].id)));
    out
}

/// The "use when" lines of a recipe: lines of RECIPE.md that say when to use it, else the description's "Good for ..."
/// sentence. At most 300 characters.
pub fn use_when(description: &str, recipe_md: Option<&str>) -> String {
    let mut found: Vec<String> = Vec::new();
    for l in recipe_md.unwrap_or("").lines() {
        let low = l.to_lowercase();
        if ["use when", "use it when", "good for", "best for", "when to use"].iter().any(|k| low.contains(k)) {
            found.push(l.trim().trim_start_matches(['-', '*', '>', ' ']).to_string());
            if found.len() == 3 {
                break;
            }
        }
    }
    if found.is_empty()
        && let Some(i) = description.find("Good for")
    {
        let rest = &description[i..];
        found.push(rest.split_inclusive('.').next().unwrap_or(rest).trim().to_string());
    }
    found.join(" ").chars().take(300).collect()
}

/// The job line of a recipe: the quote block that opens RECIPE.md, at most 400 characters.
pub fn job(recipe_md: &str) -> String {
    let q: Vec<&str> = recipe_md.lines().filter(|l| l.starts_with('>')).map(|l| l.trim_start_matches(['>', ' '])).collect();
    q.join(" ").chars().take(400).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const REGISTRY: &str = include_str!("../tests/fixtures/registry-pilot/registry.json");
    const RECIPES: &[(&str, &str)] = &[
        ("blueprint", include_str!("../tests/fixtures/registry-pilot/blueprint.RECIPE.md")),
        ("paper-popup", include_str!("../tests/fixtures/registry-pilot/paper-popup.RECIPE.md")),
        ("kolase-arsip", include_str!("../tests/fixtures/registry-pilot/kolase-arsip.RECIPE.md")),
        ("microscope", include_str!("../tests/fixtures/registry-pilot/microscope.RECIPE.md")),
        ("dataviz", include_str!("../tests/fixtures/registry-pilot/dataviz.RECIPE.md")),
        ("ink-wash", include_str!("../tests/fixtures/registry-pilot/ink-wash.RECIPE.md")),
    ];

    fn pilot(with_recipe: bool) -> Vec<Cand> {
        let idx: Value = serde_json::from_str(REGISTRY).unwrap();
        idx["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| {
                let name = i["name"].as_str().unwrap();
                let md = RECIPES.iter().find(|r| r.0 == name).map(|r| r.1).filter(|_| with_recipe);
                let d = i["description"].as_str().unwrap();
                Cand {
                    id: format!("@mosio/{name}"),
                    name: name.into(),
                    title: i["title"].as_str().unwrap().into(),
                    description: d.into(),
                    tags: i["tags"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().into()).collect(),
                    use_when: use_when(d, md),
                    job: md.map(job).unwrap_or_default(),
                    ..Default::default()
                }
            })
            .collect()
    }

    fn top(items: &[Cand], q: &str, n: usize) -> Vec<String> {
        rank(items, q).iter().take(n).map(|r| items[r.idx].name.clone()).collect()
    }

    #[test]
    fn pilot_topics_find_the_obvious_recipe() {
        for with_recipe in [false, true] {
            let items = pilot(with_recipe);
            assert_eq!(items.len(), 6);
            assert_eq!(top(&items, "how a bicycle gear works", 1), ["blueprint"], "{with_recipe}");
            assert_eq!(top(&items, "gear bicycle", 1), ["blueprint"]);
            assert_eq!(top(&items, "cara kerja mesin", 1), ["blueprint"]);
            assert_eq!(top(&items, "what a cell looks like inside", 1), ["microscope"]);
            let t2 = top(&items, "story of how paper was invented", 2);
            assert!(t2.iter().any(|n| n == "paper-popup" || n == "kolase-arsip"), "{t2:?}");
            assert_eq!(top(&items, "sejarah kertas", 1), ["kolase-arsip"]);
        }
    }

    #[test]
    fn a_query_that_matches_nothing_still_ranks_every_item_in_a_stable_order() {
        let items = pilot(true);
        let r = rank(&items, "x");
        assert_eq!(r.len(), 6);
        assert!(r.iter().all(|x| x.score == 0.0 && x.matched.is_empty()));
        let ids: Vec<&str> = r.iter().map(|x| items[x.idx].id.as_str()).collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        assert_eq!(ids, sorted);
        assert_eq!(rank(&items, "x").iter().map(|x| x.idx).collect::<Vec<_>>(), r.iter().map(|x| x.idx).collect::<Vec<_>>());
    }

    #[test]
    fn tokens_fold_accents_and_stem_lightly() {
        assert_eq!(tokens("Café, Stories!"), ["cafe", "story"]);
        assert_eq!(tokens("the Machines"), ["machine"]);
        assert_eq!(tokens("Bekerja"), ["bekerja"]);
        assert_eq!(stem("sejarah"), "jarah");
        assert!(group_of(&stem("sejarah")).any(|w| w == "history"));
    }

    #[test]
    fn the_matches_say_which_field_and_scores_repeat() {
        let items = pilot(true);
        let a = rank(&items, "cell");
        let b = rank(&items, "cell");
        assert_eq!(a[0].score.to_bits(), b[0].score.to_bits());
        assert_eq!(items[a[0].idx].name, "microscope");
        assert!(a[0].matched[0]["in"].as_array().unwrap().iter().any(|f| f == "description"));
    }

    #[test]
    fn use_when_comes_from_the_description_or_the_recipe() {
        assert_eq!(use_when("Pretty. Good for kids' stories, classes and places.", None), "Good for kids' stories, classes and places.");
        assert_eq!(use_when("x", Some("# T\n- Use when the topic is a mechanism\n")), "Use when the topic is a mechanism");
        assert_eq!(use_when("x", None), "");
    }
}
