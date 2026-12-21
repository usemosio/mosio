//! The Kit document (`mosio.kit@1`): one Markdown file, `kit.md`, with a YAML front matter that holds the typed core
//! (what machines must read exactly: name, colours, fonts, voices, strict rules, variants) and a free Markdown body whose
//! `##` sections are recognised by name when present. Only `name` is required. The cloud stores, versions and approves
//! Kits; this module is the shared reader so the engine (offline render, `mosio kit`) and the cloud read a Kit the same way.
//!
//! Pure text work only: parse, validate, the typed core, per-section diff, a section-level three-way merge, the theme
//! stylesheet block, and writing a document back. No I/O.

use crate::tokens::{self, Brand};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[path = "kit_check.rs"]
mod check;
#[path = "kit_diff.rs"]
mod diff_merge;
pub use diff_merge::*;
#[path = "kit_extra.rs"]
mod extra;
pub use check::{COLOR_DELTA_MAX, CheckResult, RuleHit, RuleKind, SceneCheck, Severity, check_scene, color_delta, fold, visible_text};
use extra::validate_phase2_4;
pub use extra::*;

/// The format name and version this module reads and writes.
pub const FORMAT: &str = "mosio.kit@1";
/// The largest document accepted: agents read the whole document, so it stays small.
pub const MAX_BYTES: usize = 64 * 1024;
/// The key the body before the first `##` heading (the title and any intro) is stored under.
pub const PREAMBLE: &str = "_preamble";
/// The markers around the block `apply_css` owns in `shared/base.css`.
pub const CSS_START: &str = "/* mosio-kit:start";
pub const CSS_END: &str = "/* mosio-kit:end */";

/// One problem with a document, by place (`front.colors.primary`, `body`, `front`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Issue {
    pub path: String,
    pub code: &'static str,
    pub message: String,
}

impl Issue {
    fn new(path: impl Into<String>, code: &'static str, message: impl Into<String>) -> Issue {
        Issue { path: path.into(), code, message: message.into() }
    }
}

/// One `##` section of the body (or the preamble before the first one).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Section {
    /// The canonical key: a known section's id (`about`, `style`, `rules`, …), `variant:<name>`, or a slug of the heading.
    pub key: String,
    /// The heading as written, without `## `; empty for the preamble.
    pub heading: String,
    /// The section's whole text, heading line included, ending with a newline.
    pub text: String,
}

/// A parsed document.
#[derive(Clone, Debug, PartialEq)]
pub struct KitDoc {
    /// The front matter as JSON (YAML 1.2 is read into JSON values).
    pub front: Map<String, Value>,
    /// The body after the front matter, as written.
    pub body: String,
    /// The body split at `##` headings (outside code fences), in order.
    pub sections: Vec<Section>,
}

/// The well-known sections: canonical key and the headings (lowercase, Indonesian and English) that name it.
pub const KNOWN_SECTIONS: &[(&str, &[&str])] = &[
    ("about", &["tentang", "about", "tentang kami", "profil"]),
    ("audience", &["audiens", "audience", "penonton", "target"]),
    ("style", &["gaya", "style", "tampilan", "gaya visual"]),
    ("characters", &["karakter", "characters", "character", "tokoh"]),
    ("signature", &["ciri khas", "signature", "ciri-ciri khas"]),
    ("voice", &["suara", "voice", "voices"]),
    ("speaking", &["gaya bicara", "speaking style", "speaking", "cara bicara", "tone"]),
    ("rules", &["do & don't", "do and don't", "do dan don't", "do & dont", "aturan", "rules", "boleh & jangan"]),
    ("assets", &["aset", "assets"]),
    ("business", &["produk & kontak", "produk dan kontak", "produk", "products", "kontak", "contact", "bisnis", "business"]),
    ("examples", &["contoh", "examples", "contoh yang disukai"]),
    ("notes", &["catatan", "notes", "lain-lain"]),
];

/// The canonical key of a section heading.
pub fn section_key(heading: &str) -> String {
    let h = heading.trim().to_lowercase().replace('’', "'");
    if let Some(rest) = h.strip_prefix("varian:").or_else(|| h.strip_prefix("variant:")) {
        return format!("variant:{}", slug(rest));
    }
    for (key, names) in KNOWN_SECTIONS {
        if names.contains(&h.as_str()) {
            return (*key).to_string();
        }
    }
    slug(&h)
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Splits a document into its front matter text and body. A document without `---` front matter is all body.
fn split(text: &str) -> (Option<&str>, &str) {
    let t = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Some(rest) = t.strip_prefix("---\n").or_else(|| t.strip_prefix("---\r\n")) else { return (None, t) };
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return (Some(&rest[..offset]), &rest[offset + line.len()..]);
        }
        offset += line.len();
    }
    (None, t)
}

/// The body's sections: a preamble (possibly empty) and one per `##` heading outside fenced code.
pub fn sections(body: &str) -> Vec<Section> {
    let mut out = vec![Section { key: PREAMBLE.into(), heading: String::new(), text: String::new() }];
    let mut fence: Option<&str> = None;
    for line in body.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if let Some(f) = fence {
            if trimmed.starts_with(f) {
                fence = None;
            }
        } else if trimmed.starts_with("```") {
            fence = Some("```");
        } else if trimmed.starts_with("~~~") {
            fence = Some("~~~");
        } else if let Some(h) = line.strip_prefix("## ") {
            let heading = h.trim().to_string();
            out.push(Section { key: section_key(&heading), heading, text: String::new() });
        }
        if let Some(last) = out.last_mut() {
            last.text.push_str(line);
        }
    }
    if let Some(last) = out.last_mut()
        && !last.text.is_empty()
        && !last.text.ends_with('\n')
    {
        last.text.push('\n');
    }
    // two sections with the same key: later ones get `#2`, `#3`, so diff and merge can still address them
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for s in &mut out {
        let n = seen.entry(s.key.clone()).or_insert(0);
        *n += 1;
        if *n > 1 {
            s.key = format!("{}#{}", s.key, n);
        }
    }
    out
}

fn yaml_to_json(y: &yaml_rust2::Yaml) -> Result<Value, String> {
    use yaml_rust2::Yaml;
    Ok(match y {
        Yaml::Real(s) => {
            s.parse::<f64>().ok().and_then(serde_json::Number::from_f64).map_or_else(|| Value::String(s.clone()), Value::Number)
        }
        Yaml::Integer(i) => json!(i),
        Yaml::String(s) => Value::String(s.clone()),
        Yaml::Boolean(b) => Value::Bool(*b),
        Yaml::Array(a) => Value::Array(a.iter().map(yaml_to_json).collect::<Result<_, _>>()?),
        Yaml::Hash(h) => {
            let mut m = Map::new();
            for (k, v) in h {
                let key = match k {
                    Yaml::String(s) => s.clone(),
                    Yaml::Integer(i) => i.to_string(),
                    Yaml::Boolean(b) => b.to_string(),
                    Yaml::Real(r) => r.clone(),
                    _ => return Err("a key must be text".into()),
                };
                m.insert(key, yaml_to_json(v)?);
            }
            Value::Object(m)
        }
        Yaml::Null => Value::Null,
        Yaml::Alias(_) | Yaml::BadValue => return Err("anchors and aliases are not supported".into()),
    })
}

/// Reads a document. Fails only when it cannot be read at all (too big, broken front matter); everything else is
/// reported by [`validate`].
pub fn parse(text: &str) -> Result<KitDoc, Issue> {
    if text.len() > MAX_BYTES {
        return Err(Issue::new("body", "kit_too_large", format!("Dokumen Kit maksimal {} KB.", MAX_BYTES / 1024)));
    }
    let (front_text, body) = split(text);
    let front = match front_text {
        None => Map::new(),
        Some(f) if f.trim().is_empty() => Map::new(),
        Some(f) => {
            let docs = yaml_rust2::YamlLoader::load_from_str(f)
                .map_err(|e| Issue::new("front", "kit_front_matter", format!("Bagian atas (YAML) tidak bisa dibaca: {e}")))?;
            match docs.first().map(yaml_to_json).transpose().map_err(|e| Issue::new("front", "kit_front_matter", e))? {
                Some(Value::Object(m)) => m,
                Some(Value::Null) | None => Map::new(),
                Some(_) => return Err(Issue::new("front", "kit_front_matter", "Bagian atas (YAML) harus berisi pasangan kunci: nilai.")),
            }
        }
    };
    Ok(KitDoc { front, body: body.to_string(), sections: sections(body) })
}

fn is_hex(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s.bytes().skip(1).all(|b| b.is_ascii_hexdigit())
}

/// The colour roles the typed core knows.
pub const COLOR_ROLES: [&str; 6] = ["background", "primary", "accent", "surface", "text", "muted"];
/// The motion feels the theme understands.
pub const MOTIONS: [&str; 4] = ["tenang", "enerjik", "playful", "elegan"];
/// The kinds of Kit.
pub const KINDS: [&str; 3] = ["creator", "brand", "personal"];

/// Every problem with a parsed document (empty when it is valid).
pub fn validate(doc: &KitDoc) -> Vec<Issue> {
    let mut out = Vec::new();
    let f = &doc.front;
    match f.get("name").and_then(Value::as_str).map(str::trim) {
        Some(n) if !n.is_empty() && n.chars().count() <= 80 => {}
        Some(n) if !n.is_empty() => out.push(Issue::new("front.name", "kit_name", "Nama maksimal 80 karakter.")),
        _ => out.push(Issue::new("front.name", "kit_name", "Kit perlu nama (`name:` di bagian atas).")),
    }
    if let Some(v) = f.get("mosio_kit")
        && v.as_i64() != Some(1)
    {
        out.push(Issue::new("front.mosio_kit", "kit_format", "Versi format yang dikenal: mosio_kit: 1."));
    }
    if let Some(k) = f.get("kind")
        && !k.as_str().is_some_and(|k| KINDS.contains(&k))
    {
        out.push(Issue::new("front.kind", "kit_kind", "kind: creator, brand atau personal."));
    }
    match f.get("colors") {
        None | Some(Value::Null) => {}
        Some(Value::Object(c)) => {
            for (role, v) in c {
                if !COLOR_ROLES.contains(&role.as_str()) {
                    out.push(Issue::new(
                        format!("front.colors.{role}"),
                        "kit_color_role",
                        format!("Peran warna yang dikenal: {}.", COLOR_ROLES.join(", ")),
                    ));
                } else if !v.is_null() && !v.as_str().is_some_and(is_hex) {
                    out.push(Issue::new(format!("front.colors.{role}"), "kit_color", "Warna harus berformat #RRGGBB."));
                }
            }
        }
        Some(_) => out.push(Issue::new("front.colors", "kit_color", "colors: berisi background, primary, accent, …")),
    }
    match f.get("fonts") {
        None | Some(Value::Null) => {}
        Some(Value::Object(m)) => {
            for (role, v) in m {
                if !["heading", "body", "mono"].contains(&role.as_str()) {
                    out.push(Issue::new(format!("front.fonts.{role}"), "kit_font_role", "Peran font yang dikenal: heading, body, mono."));
                } else if !v.is_null() && !v.as_str().is_some_and(is_font_name) {
                    out.push(Issue::new(
                        format!("front.fonts.{role}"),
                        "kit_font",
                        "Nama font: huruf dan angka saja, seperti di fonts.google.com.",
                    ));
                }
            }
        }
        Some(_) => out.push(Issue::new("front.fonts", "kit_font", "fonts: berisi heading, body, mono.")),
    }
    if let Some(m) = f.get("motion")
        && !m.is_null()
        && !m.as_str().is_some_and(|m| MOTIONS.contains(&m))
    {
        out.push(Issue::new("front.motion", "kit_motion", format!("motion: {}.", MOTIONS.join(", "))));
    }
    for (key, kind) in [("voices", "voice"), ("characters", "character"), ("variants", "variant")] {
        match f.get(key) {
            None | Some(Value::Null) => {}
            Some(Value::Array(items)) => {
                for (i, it) in items.iter().enumerate() {
                    if !it.is_object() {
                        out.push(Issue::new(
                            format!("front.{key}[{i}]"),
                            "kit_list",
                            format!("Setiap {kind} berupa pasangan kunci: nilai."),
                        ));
                    }
                }
            }
            Some(_) => out.push(Issue::new(format!("front.{key}"), "kit_list", format!("{key}: berupa daftar."))),
        }
    }
    if let Some(Value::Array(vs)) = f.get("voices") {
        let defaults = vs.iter().filter(|v| v.get("default").and_then(Value::as_bool) == Some(true)).count();
        if defaults > 1 {
            out.push(Issue::new("front.voices", "kit_voice_default", "Hanya satu suara yang boleh default: true."));
        }
        for (i, v) in vs.iter().enumerate() {
            if !v.get("voice_id").or_else(|| v.get("voice")).is_some_and(|x| x.as_str().is_some_and(|s| !s.is_empty())) {
                out.push(Issue::new(
                    format!("front.voices[{i}]"),
                    "kit_voice",
                    "Setiap suara perlu voice_id (ElevenLabs) atau voice (Gemini).",
                ));
            }
        }
    }
    if let Some(Value::Array(vs)) = f.get("variants") {
        for (i, v) in vs.iter().enumerate() {
            for k in ["from", "to"] {
                if let Some(d) = v.get(k)
                    && !d.as_str().is_some_and(is_date)
                {
                    out.push(Issue::new(format!("front.variants[{i}].{k}"), "kit_variant_date", "Tanggal berformat YYYY-MM-DD."));
                }
            }
        }
    }
    if let Some(r) = f.get("rules")
        && !r.is_null()
    {
        match r.get("strict") {
            None | Some(Value::Null) => {}
            Some(Value::Array(items)) => {
                for (i, it) in items.iter().enumerate() {
                    if !it.get("text").and_then(Value::as_str).is_some_and(|t| !t.trim().is_empty()) {
                        out.push(Issue::new(format!("front.rules.strict[{i}]"), "kit_rule", "Setiap aturan wajib perlu text."));
                    }
                }
            }
            Some(_) => out.push(Issue::new("front.rules.strict", "kit_rule", "rules.strict: berupa daftar.")),
        }
    }
    validate_phase2_4(f, &mut out);
    out
}

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10 && b[4] == b'-' && b[7] == b'-' && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

/// Letters and digits, up to six words, single spaces (as Google Fonts names them).
pub fn is_font_name(s: &str) -> bool {
    let words: Vec<&str> = s.split(' ').collect();
    !s.is_empty()
        && s.len() <= 60
        && words.len() <= 6
        && words.iter().all(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// The typed core as tools read it, with what is missing left empty.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Core {
    pub name: String,
    pub kind: String,
    pub handle: Option<String>,
    pub language: Option<String>,
    pub category: Option<String>,
    pub tagline: Option<String>,
    pub colors: BTreeMap<String, String>,
    pub fonts: BTreeMap<String, String>,
    pub motion: Option<String>,
    pub shape: Map<String, Value>,
    pub logo: Option<String>,
    pub voices: Vec<Value>,
    pub speaking: Map<String, Value>,
    pub characters: Vec<Value>,
    pub strict_rules: Vec<Value>,
    pub variants: Vec<Value>,
}

fn s(f: &Map<String, Value>, k: &str) -> Option<String> {
    f.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string)
}

fn arr(f: &Map<String, Value>, k: &str) -> Vec<Value> {
    f.get(k).and_then(Value::as_array).cloned().unwrap_or_default()
}

fn obj(f: &Map<String, Value>, k: &str) -> Map<String, Value> {
    f.get(k).and_then(Value::as_object).cloned().unwrap_or_default()
}

fn str_map(f: &Map<String, Value>, k: &str, valid: fn(&str) -> bool) -> BTreeMap<String, String> {
    obj(f, k).into_iter().filter_map(|(k, v)| v.as_str().filter(|v| valid(v)).map(|v| (k, v.to_string()))).collect()
}

impl KitDoc {
    /// The typed core (invalid values are dropped, never guessed).
    pub fn core(&self) -> Core {
        let f = &self.front;
        Core {
            name: s(f, "name").unwrap_or_default(),
            kind: s(f, "kind").filter(|k| KINDS.contains(&k.as_str())).unwrap_or_else(|| "brand".into()),
            handle: s(f, "handle"),
            language: s(f, "language"),
            category: s(f, "category"),
            tagline: s(f, "tagline"),
            colors: str_map(f, "colors", is_hex),
            fonts: str_map(f, "fonts", is_font_name),
            motion: s(f, "motion").filter(|m| MOTIONS.contains(&m.as_str())),
            shape: obj(f, "shape"),
            logo: s(f, "logo"),
            voices: arr(f, "voices"),
            speaking: obj(f, "speaking"),
            characters: arr(f, "characters"),
            strict_rules: f.get("rules").and_then(|r| r.get("strict")).and_then(Value::as_array).cloned().unwrap_or_default(),
            variants: arr(f, "variants"),
        }
    }

    /// The text of the section with this canonical key, without its heading line.
    pub fn section(&self, key: &str) -> Option<String> {
        self.sections.iter().find(|s| s.key == key).map(|s| match s.text.split_once('\n') {
            Some((_, rest)) if !s.heading.is_empty() => rest.trim().to_string(),
            _ => s.text.trim().to_string(),
        })
    }
}

impl Core {
    /// What the brand token contract reads from this Kit (`tokens::brand_tokens`), when it has the two colours it needs.
    pub fn brand(&self) -> Option<Brand> {
        Some(Brand {
            warna_utama: self.colors.get("primary")?.clone(),
            warna_latar: self.colors.get("background")?.clone(),
            warna_aksen: self.colors.get("accent").cloned(),
            font_judul: self.fonts.get("heading").cloned(),
            font_isi: self.fonts.get("body").cloned(),
            font_files: Vec::new(),
        })
    }

    /// The variants whose dates include `today` (`YYYY-MM-DD`), in document order.
    pub fn active_variants(&self, today: &str) -> Vec<&Value> {
        self.variants
            .iter()
            .filter(|v| {
                let from = v.get("from").and_then(Value::as_str).unwrap_or("0000-00-00");
                let to = v.get("to").and_then(Value::as_str).unwrap_or("9999-99-99");
                v.get("enabled").and_then(Value::as_bool) != Some(false) && from <= today && today <= to
            })
            .collect()
    }
}

/// Writes a front matter value as YAML. Values are written in flow style, which is JSON (valid YAML 1.2), so any value
/// round-trips; top-level keys keep their order.
pub fn write_front(front: &Map<String, Value>) -> String {
    let mut out = String::new();
    for (k, v) in front {
        let key = if k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') { k.clone() } else { json!(k).to_string() };
        out.push_str(&key);
        out.push_str(": ");
        out.push_str(&match v {
            Value::String(s) if plain_ok(s) => s.clone(),
            other => other.to_string(),
        });
        out.push('\n');
    }
    out
}

/// A string YAML reads back unchanged without quotes.
fn plain_ok(s: &str) -> bool {
    let reserved = ["true", "false", "null", "yes", "no", "on", "off", "~", ""];
    !reserved.contains(&s.to_lowercase().as_str())
        && s.parse::<f64>().is_err()
        && !s.starts_with(|c: char| " -?:,[]{}#&*!|>'\"%@`".contains(c))
        && !s.ends_with(' ')
        && !s.contains(": ")
        && !s.contains(" #")
        && !s.contains('\n')
        && !is_date(s)
}

/// The whole document from a front matter and a body.
pub fn write(front: &Map<String, Value>, body: &str) -> String {
    let mut out = String::from("---\n");
    out.push_str(&write_front(front));
    out.push_str("---\n");
    if !body.is_empty() && !body.starts_with('\n') {
        out.push('\n');
    }
    out.push_str(body);
    out
}

/// The body from sections (their texts in order).
pub fn join_sections(sections: &[Section]) -> String {
    sections.iter().map(|s| s.text.as_str()).collect()
}

/// Every font family of the Kit's theme (heading, body, mono), in order, once each.
pub fn theme_fonts(core: &Core) -> Vec<String> {
    let Some(brand) = core.brand() else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    for fam in [&brand.font_judul, &brand.font_isi].into_iter().flatten().chain(core.fonts.get("mono")) {
        if !out.contains(fam) {
            out.push(fam.clone());
        }
    }
    out
}

/// The font families of the Kit's theme that Mosio Cloud does not bundle (they come from Google Fonts), in order, once
/// each.
pub fn external_fonts(core: &Core) -> Vec<String> {
    theme_fonts(core).into_iter().filter(|f| !tokens::is_vendor_font(f)).collect()
}

/// The theme block for `shared/base.css`: the brand token contract from the Kit's colours and fonts, plus the Kit's own
/// shape, density, motion and mono variables. `None` when the Kit has no background and primary colour. A font Mosio
/// does not bundle is imported from Google Fonts; see [`theme_css_with`] for fonts held in the project.
pub fn theme_css(core: &Core, revision: Option<u64>) -> Option<String> {
    theme_css_with(core, revision, &BTreeMap::new())
}

/// [`theme_css`], with `local_fonts` (family to the root-relative stylesheet in the project, such as
/// `/assets/kit/fonts/lora.css`): such a family is imported from the project, so a render needs no network. A family
/// Mosio Cloud bundles is imported only from the project (the cloud adds its own copy).
pub fn theme_css_with(core: &Core, revision: Option<u64>, local_fonts: &BTreeMap<String, String>) -> Option<String> {
    let brand = core.brand()?;
    let toks = tokens::brand_tokens(&brand, &BTreeMap::new(), true);
    let mut css = String::new();
    css.push_str(&format!("{CSS_START} {}{} */\n", core.name.replace("*/", ""), revision.map(|r| format!(" r{r}")).unwrap_or_default()));
    for fam in theme_fonts(core) {
        let url = match local_fonts.get(&fam) {
            Some(p) => p.replace(['"', '\\', '\n'], ""),
            None if tokens::is_vendor_font(&fam) => continue,
            None => tokens::google_font_stylesheet(&fam),
        };
        css.push_str(&format!("@import url(\"{url}\");\n"));
    }
    css.push_str(":root {\n");
    for (k, v) in &toks {
        css.push_str(&format!("  {k}: {v};\n"));
    }
    let radius = match core.shape.get("radius").and_then(Value::as_str) {
        Some("none") => "0px",
        Some("round") => "18px",
        Some("pill") => "999px",
        _ => "8px",
    };
    let space = match core.shape.get("density").and_then(Value::as_str) {
        Some("tight") => "12px",
        Some("airy") => "24px",
        _ => "16px",
    };
    let tempo = match core.motion.as_deref() {
        Some("tenang") | Some("elegan") => "1.25",
        Some("enerjik") => "0.8",
        Some("playful") => "0.9",
        _ => "1",
    };
    css.push_str(&format!("  --sudut: {radius};\n  --jarak: {space};\n  --tempo: {tempo};\n"));
    let mono =
        core.fonts.get("mono").map_or_else(|| "ui-monospace, monospace".to_string(), |m| format!("\"{m}\", ui-monospace, monospace"));
    css.push_str(&format!("  --font-mono: {mono};\n}}\n"));
    css.push_str(CSS_END);
    css.push('\n');
    Some(css)
}

/// `shared/base.css` with the Kit's theme block: the marked block is replaced, or put first when there is none. Rules
/// outside the block are the project's own and are never touched.
pub fn apply_css(base_css: &str, block: &str) -> String {
    if let Some(start) = base_css.find(CSS_START)
        && let Some(end_rel) = base_css[start..].find(CSS_END)
    {
        let end = start + end_rel + CSS_END.len();
        let rest = base_css[end..].strip_prefix('\n').unwrap_or(&base_css[end..]);
        return format!("{}{}{}", &base_css[..start], block, rest);
    }
    // keep @charset first, then @import lines must stay before other rules: put the block right after them
    let mut head_end = 0;
    for line in base_css.split_inclusive('\n') {
        let t = line.trim_start();
        if t.starts_with("@charset") || t.starts_with("@import") || t.is_empty() {
            head_end += line.len();
        } else {
            break;
        }
    }
    format!("{}{}{}{}", &base_css[..head_end], block, if head_end < base_css.len() { "\n" } else { "" }, &base_css[head_end..])
}

/// `shared/base.css` without the Kit's theme block (what [`apply_css`] undoes): the block, and the blank line
/// `apply_css` puts after it, are removed; everything else stays as written. A stylesheet without the block is returned
/// as it is.
pub fn remove_css(base_css: &str) -> String {
    let Some(start) = base_css.find(CSS_START) else { return base_css.to_string() };
    let Some(end_rel) = base_css[start..].find(CSS_END) else { return base_css.to_string() };
    let end = start + end_rel + CSS_END.len();
    let rest = base_css[end..].strip_prefix('\n').unwrap_or(&base_css[end..]);
    let rest = rest.strip_prefix('\n').unwrap_or(rest);
    format!("{}{}", &base_css[..start], rest)
}

#[cfg(test)]
#[path = "kit_tests.rs"]
mod tests;
