//! What an assistant reads before it writes a video: the composition rules, the sound kit for a brand's motion style,
//! and a recipe's plan, art direction, brand tokens and example, in the words of the previous API's
//! `get_composition_guide`. One source for every Mosio MCP server.
//!
//! Recipes are not kept here: they are items of the static recipe registry (`https://mosio.me/r/`, `registry.json`
//! plus `<name>.json`, the same files `mosio registry` reads). A server fetches them (with its own cache and timeout)
//! and hands the JSON to [`Recipe::from_registry`] and [`recipe_list`]; everything here is pure text work.

use crate::tokens::{self, Brand};
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::sync::LazyLock;

/// The composition rules, with `{brand}`, `{max}` (the plan's longest video, in seconds) and `{format}` (how a video is
/// laid out in the workspace) to fill in.
const COMPOSITION_GUIDE: &str = include_str!("../data/composition-guide.md");
/// The Mosio format: a video is several scene files listed in `mosio.json`.
const FORMAT_MOSIO: &str = include_str!("../data/format-mosio.md");
/// The HyperFrames format: a video is one HTML document on one timeline.
const FORMAT_HYPERFRAMES: &str = include_str!("../data/format-hyperframes.md");

/// How a workspace's videos are written: the Mosio format (several scenes, one HTML file and timeline each, listed in
/// `mosio.json`) where it is turned on, else one HyperFrames document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// one HTML file per scene, `mosio.json` listing them; `edit_composition` takes `scenes` and `files`
    Mosio,
    /// one HTML document with every beat on one timeline
    Hyperframes,
}

/// A video at least this long is several scenes in the Mosio format.
pub const MULTI_SCENE_SECONDS: f64 = 10.0;

/// The composition rules for a brand name, the longest video the plan allows and the workspace's format.
pub fn composition(brand: &str, max_seconds: u32, format: Format) -> String {
    let layout = match format {
        Format::Mosio => FORMAT_MOSIO,
        Format::Hyperframes => FORMAT_HYPERFRAMES,
    };
    for_format(COMPOSITION_GUIDE, format)
        .replace("{format}", layout.trim_end())
        .replace("{brand}", brand)
        .replace("{max}", &max_seconds.to_string())
}

/// The guide's words for one format: a clause written for one layout only is marked `⟦mosio⟧…⟦/mosio⟧` or
/// `⟦hf⟧…⟦/hf⟧`; the other format's clauses are left out, so an assistant on the Mosio format never reads the
/// one-document syntax (`<audio data-start>`, `vendor/gsap.min.js`) and mixes it into scene files.
fn for_format(text: &str, format: Format) -> String {
    let (keep, drop) = match format {
        Format::Mosio => ("mosio", "hf"),
        Format::Hyperframes => ("hf", "mosio"),
    };
    let (open, close) = (format!("⟦{drop}⟧"), format!("⟦/{drop}⟧"));
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(&open) {
        out.push_str(&rest[..start]);
        rest = &rest[start + open.len()..];
        match rest.find(&close) {
            Some(end) => rest = &rest[end + close.len()..],
            None => rest = "",
        }
    }
    out.push_str(rest);
    out.replace(&format!("⟦{keep}⟧"), "").replace(&format!("⟦/{keep}⟧"), "")
}

/// What a beat does in the story, in order.
pub const STORY_ROLES: [&str; 10] = ["hook", "problem", "fact", "step", "compare", "number", "proof", "offer", "cta", "payoff"];

/// A beat's length class; a recipe's tempo turns it into seconds.
pub const STORY_WEIGHTS: [&str; 3] = ["short", "medium", "long"];

/// The Indonesian label of a story role (as the dashboard shows it).
pub fn role_label(role: &str) -> &'static str {
    match role {
        "hook" => "pembuka",
        "problem" => "masalah",
        "fact" => "fakta",
        "step" => "langkah",
        "compare" => "bandingkan",
        "number" => "angka",
        "proof" => "bukti",
        "offer" => "penawaran",
        "cta" => "ajakan",
        "payoff" => "penutup",
        _ => "",
    }
}

/// The recipe tags in the order the recipe list groups by.
pub const RECIPE_TAGS: [&str; 12] =
    ["trending", "promo", "produk", "konten", "cerita", "edukasi", "data", "berita", "tipografi", "teknologi", "ilustrasi", "retro"];

// ---- sound kit --------------------------------------------------------------------------------------------------

/// One sound of a kit: what plays for a role, its length, how early it starts, how loud, and the least gap.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
struct KitSound {
    file: String,
    seconds: f64,
    lead: f64,
    volume: f64,
    #[serde(default)]
    gap: Option<f64>,
}

type Kits = Vec<(String, Vec<(String, KitSound)>)>;

fn kits() -> &'static Kits {
    static KITS: LazyLock<Kits> = LazyLock::new(|| {
        let raw: serde_json::Map<String, Value> = serde_json::from_str(include_str!("../data/sfx-kits.json")).unwrap_or_default();
        raw.into_iter().map(|(k, v)| (k, serde_json::from_value(v).unwrap_or_default())).collect()
    });
    &KITS
}

/// What each kit role is for, in a composition's terms.
fn sfx_role(role: &str) -> &'static str {
    match role {
        "whoosh.short" => "a fast move: a slide, wipe, fly-in or scene change (its peak on the cut or the fastest frame)",
        "whoosh.long" => "a big, slower move or a large scene change",
        "riser" => "a build that ends on the big reveal (once or twice a video)",
        "swell" => "a reverse swell peaking just after a cut (at most once)",
        "pop" => "an element popping in: a badge, sticker, chip, price tag",
        "land" => "a heavy element landing: a headline slam, the product dropping in",
        "land.light" => "a light touch: a small element settling, a card placed",
        "tick" => "a step: a counter, a list item, a progress mark",
        "tick.crisp" => "a tiny UI detail",
        "tock" => "the lower partner of tick, for alternating steps (bars of a chart)",
        "hit" => "the reveal or the final lockup (logo, call to action): one per video",
        "drop" => "weight under the big reveal, with the hit",
        "key" => "one typed character (at most 12 a second)",
        "key.space" => "the space between typed words",
        "key.return" => "the end of a typed line",
        "click" => "a cursor press on a button, on the frame it presses",
        "click.confirm" => "a success: a check mark, a sent message, an order placed",
        "snap" => "a snap zoom, a whip cut, a photo taken",
        "bell" => "a notification, or a progress step as a note",
        "text" => "a word or text fragment resolving",
        _ => "",
    }
}

/// A number as JavaScript prints it in a template (`3`, not `3.0`).
fn js(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 { format!("{n:.0}") } else { n.to_string() }
}

/// The sound kit for a brand's motion style (`tenang`, `enerjik`, `playful`, `elegan`; calm without one), as a table
/// of roles with the file, length, lead and volume.
pub fn sfx_kit(motion_style: Option<&str>) -> String {
    let kit = match motion_style {
        Some("enerjik") => "crisp",
        Some("playful") => "launch",
        Some("elegan") => "minimal",
        _ => "calm",
    };
    let sounds = kits().iter().find(|(k, _)| k == kit).map(|(_, s)| s.as_slice()).unwrap_or_default();
    let mut out = vec![
        format!("## Sound kit: {kit}"),
        if motion_style.is_some() {
            "The brand's motion style picks this kit. Other kits and every sound: `skill_library` `mosio/video-composition/sfx.md`.".into()
        } else {
            "The default kit. For another mood (crisp: fast and punchy; minimal: few airy sounds; launch: rounded pops and mallet notes), and for every sound: `skill_library` `mosio/video-composition/sfx.md`.".into()
        },
        String::new(),
        "| role | for | file | seconds (data-duration) | lead s | volume | gap s |".into(),
        "| --- | --- | --- | --- | --- | --- | --- |".into(),
    ];
    out.extend(sounds.iter().map(|(role, s)| {
        format!(
            "| {role} | {} | `assets/sfx/{}.flac` | {} | {:.3} | {} | {} |",
            sfx_role(role),
            s.file,
            js(s.seconds),
            s.lead,
            js(s.volume),
            s.gap.map(js).unwrap_or_default()
        )
    }));
    out.push(String::new());
    out.join("\n")
}

// ---- recipes ----------------------------------------------------------------------------------------------------

/// A recipe's plan: seconds per beat weight, and its technique for each story role (English and Indonesian).
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// seconds for a short, medium and long beat
    pub tempo: [f64; 3],
    /// role, technique in English, technique in Indonesian
    pub roles: Vec<(String, String, String)>,
}

impl Plan {
    /// From a registry recipe's `plan.md`: the tempo line, then a `## <role>` section per role with `- en:` and `- id:`.
    pub fn parse(md: &str) -> Option<Plan> {
        let tempo_line = md.lines().find(|l| l.contains("Tempo per beat"))?;
        let num = |name: &str| -> Option<f64> {
            let at = tempo_line.find(&format!("{name} "))? + name.len() + 1;
            tempo_line[at..].split([',', ' ']).next()?.trim_end_matches('.').parse().ok()
        };
        let tempo = [num("short")?, num("medium")?, num("long")?];
        let mut roles = Vec::new();
        let mut current: Option<(String, String, String)> = None;
        for line in md.lines() {
            if let Some(role) = line.strip_prefix("## ") {
                roles.extend(current.take());
                current = Some((role.trim().to_string(), String::new(), String::new()));
            } else if let Some(c) = current.as_mut() {
                if let Some(en) = line.strip_prefix("- en:") {
                    c.1 = en.trim().to_string();
                } else if let Some(id) = line.strip_prefix("- id:") {
                    c.2 = id.trim().to_string();
                }
            }
        }
        roles.extend(current);
        Some(Plan { tempo, roles })
    }

    fn technique(&self, role: &str) -> Option<&(String, String, String)> {
        self.roles.iter().find(|r| r.0 == role)
    }

    /// Seconds of one beat: its weight's tempo, endings never under 2 s.
    pub fn beat_seconds(&self, role: &str, weight: &str) -> f64 {
        let s = match weight {
            "short" => self.tempo[0],
            "long" => self.tempo[2],
            _ => self.tempo[1],
        };
        if role == "cta" || role == "payoff" { s.max(2.0) } else { s }
    }

    /// The plan as text, as `get_composition_guide` gives it for a recipe.
    pub fn text(&self, id: &str) -> String {
        let mut out = vec![
            format!("## Recipe plan: `{id}`"),
            format!(
                "Tempo: short {} s, medium {} s, long {} s (endings at least 2 s).",
                js(self.tempo[0]),
                js(self.tempo[1]),
                js(self.tempo[2])
            ),
            "Each approved beat is one scene (in a HyperFrames document, one section of the timeline), as long as the tempo gives its weight. Translate each beat by its role:".into(),
        ];
        out.extend(STORY_ROLES.iter().map(|r| format!("- {r}: {}", self.technique(r).map_or("", |t| t.1.as_str()))));
        out.push(String::new());
        out.join("\n")
    }
}

/// One example composition of a recipe, in one size.
#[derive(Clone, Debug, PartialEq)]
pub struct Example {
    /// `9:16`, `16:9`, `1:1`, `4:5`, or `<w>:<h>`
    pub size: String,
    pub width: u32,
    pub height: u32,
    pub seconds: f64,
    pub html: String,
}

/// A recipe from the registry: its listing and its files.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub id: String,
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    /// art direction (`RECIPE.md`)
    pub instructions: String,
    pub plan: Option<Plan>,
    /// the default example first
    pub examples: Vec<Example>,
}

/// The size name of a width and height.
pub fn size_name(width: u32, height: u32) -> String {
    let gcd = |mut a: u32, mut b: u32| {
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a.max(1)
    };
    let g = gcd(width, height);
    format!("{}:{}", width / g, height / g)
}

/// The width and height a size name stands for (the long side 1920).
pub fn size_dimensions(size: &str) -> (u32, u32) {
    match size {
        "16:9" => (1920, 1080),
        "1:1" => (1080, 1080),
        "4:5" => (1080, 1350),
        _ => (1080, 1920),
    }
}

impl Recipe {
    /// From its entry in `registry.json` and its item (`<name>.json`). `Err` says what is missing.
    pub fn from_registry(entry: &Value, item: &Value) -> Result<Recipe, String> {
        let id = item["name"].as_str().or_else(|| entry["name"].as_str()).ok_or("the item has no name")?.to_string();
        if item["type"] != "mosio:recipe" {
            return Err(format!("{id} is not a recipe"));
        }
        let files = item["files"].as_array().ok_or_else(|| format!("{id} has no files"))?;
        let file = |path: &str| files.iter().find(|f| f["path"] == path).and_then(|f| f["content"].as_str());
        let mut examples: Vec<(bool, Example)> = Vec::new();
        for f in files {
            let Some(path) = f["path"].as_str() else { continue };
            let Some(dir) = path.strip_suffix("/mosio.json") else { continue };
            if !dir.starts_with("example") {
                continue;
            }
            let Some(project) = f["content"].as_str().and_then(|c| serde_json::from_str::<Value>(c).ok()) else { continue };
            let Some(scene) = project["scenes"].as_array().and_then(|s| s.first()) else { continue };
            let Some(html) = scene["src"].as_str().and_then(|src| file(&format!("{dir}/{src}"))) else { continue };
            let dim = |k: &str| project[k].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
            let (width, height) = (dim("width"), dim("height"));
            let fps = project["fps"].as_f64().filter(|f| *f > 0.0).unwrap_or(30.0);
            let frames: f64 = project["scenes"].as_array().map_or(0.0, |s| s.iter().filter_map(|x| x["frames"].as_f64()).sum());
            let seconds = (frames / fps * 10.0).round() / 10.0;
            examples.push((dir == "example", Example { size: size_name(width, height), width, height, seconds, html: html.to_string() }));
        }
        // the default example (`example/`) first
        examples.sort_by_key(|(default, _)| !*default);
        let text = |k: &str| entry[k].as_str().or_else(|| item[k].as_str()).unwrap_or_default().to_string();
        Ok(Recipe {
            title: Some(text("title")).filter(|t| !t.is_empty()).unwrap_or_else(|| id.clone()),
            description: text("description"),
            tags: entry["tags"].as_array().map(|t| t.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
            instructions: file("RECIPE.md").unwrap_or_default().to_string(),
            plan: file("plan.md").and_then(Plan::parse),
            examples: examples.into_iter().map(|(_, e)| e).collect(),
            id,
        })
    }

    /// The example for `size`, else the default one.
    pub fn sample(&self, size: Option<&str>) -> Option<&Example> {
        size.and_then(|s| self.examples.iter().find(|e| e.size == s)).or_else(|| self.examples.first())
    }

    /// A recipe without example code: art direction only (a library look).
    pub fn is_library(&self) -> bool {
        self.examples.is_empty()
    }
}

/// The brand's tokens as `get_composition_guide` gives them: for a recipe, fitted to its default example's own
/// tokens; without one, the plain contract.
pub fn brand_token_section(brand: &Brand, recipe: Option<&Recipe>) -> String {
    let example = recipe.and_then(|r| r.examples.first()).map_or("", |e| e.html.as_str());
    let tokens = tokens::brand_tokens(brand, &tokens::root_tokens(example), true);
    let css = tokens::brand_token_css(&tokens, brand, example);
    let mut out = vec![
        "## Brand tokens".to_string(),
        if recipe.is_some_and(|r| !r.is_library()) {
            "The brand's values for the example's token contract. Put this block after the example's own `:root` (or replace those values with it), and keep drawing every colour and font through the tokens, so the whole video takes the brand:".into()
        } else {
            "The brand's values for the recipe token contract (see Recipe and brand). Declare these on `:root` and draw every colour and font through them:".into()
        },
        "```css".into(),
        css,
        "```".into(),
    ];
    if tokens::contrast(&brand.warna_utama, &brand.warna_latar) < 3.0 {
        out.push("The main colour barely stands out on the background (contrast under 3:1), so `--utama-di-latar` is the text colour: keep `--utama` for fills, shapes and the `--teks-di-utama` surfaces.".into());
    }
    out.push(String::new());
    out.join("\n")
}

const REWRITE: &str = "Rewrite the text, scenes, rhythm and shapes; never render it as is. Its subject, characters, props, setting and words belong to the example's own topic, not to the recipe: replace every one of them with things from the approved storyboard (never keep the example's creatures or objects unless the story is about them), and keep only the look: materials, colour roles, type, layout grammar, camera and moves.";

/// What `get_composition_guide` adds for a recipe: its plan, the recipe and its sizes, its art direction, the brand's
/// tokens, and its example (the code with `example`, else how to start a video from it in the workspace's `format`).
pub fn recipe_section(recipe: &Recipe, brand: Option<&Brand>, size: Option<&str>, example: bool, format: Format) -> String {
    let id = recipe.id.as_str();
    let plan = recipe.plan.as_ref().map(|p| p.text(id)).unwrap_or_default();
    let tokens = brand.map(|b| brand_token_section(b, Some(recipe))).unwrap_or_default();
    let Some(sample) = recipe.sample(size) else {
        return format!(
            "{plan}## Library recipe `{id}`: {}\n{} No example code yet: write the composition from its art direction.\n\n{}\n\n{tokens}",
            recipe.title,
            recipe.description,
            recipe.instructions.trim()
        );
    };
    let other = recipe.examples.iter().find(|e| e.size != sample.size);
    let mut head =
        format!("{} {}×{} ({}), {} s in the example.", recipe.description, sample.width, sample.height, sample.size, js(sample.seconds));
    if let Some(o) = other {
        let _ = write!(head, " It also has a {} sample ({}×{}): call again with `size: \"{}\"` for it.", o.size, o.width, o.height, o.size);
    } else if let Some(s) = size.filter(|s| *s != sample.size) {
        let _ = write!(
            head,
            " It has no {s} sample yet: re-lay this one out for {s} (same scenes and timing, positions rethought, never scaled)."
        );
    }
    let mut out = vec![
        plan,
        format!("## Recipe `{id}`: {}", recipe.title),
        head,
        String::new(),
        recipe.instructions.trim().to_string(),
        String::new(),
        tokens,
    ];
    out.push(format!("## Example: recipe `{id}`"));
    let rest = &REWRITE[REWRITE.find("Its subject").unwrap_or(0)..];
    if example {
        let split = match format {
            Format::Mosio => {
                " In the Mosio format each `data-role` section becomes one scene file of your video (see Format), its times shifted so the scene starts at 0."
            }
            Format::Hyperframes => "",
        };
        out.push(format!("A working composition in this look, its beats marked with their story role (`data-role`).{split} Rewrite it for the approved storyboard and the brand: change the text, scenes, rhythm and shapes; never send it as is. {rest}"));
        out.push(String::new());
        out.push("```html".into());
        out.push(sample.html.trim().to_string());
        out.push("```".into());
    } else if format == Format::Mosio {
        out.push(format!(
            "A working composition in this look ({}k characters), its beats marked with their story role (`data-role`). In this workspace's Mosio format each `data-role` section becomes its own scene: declare the scenes from the approved storyboard with `edit_composition` `scenes` and `size`, then bring each section's markup, styles and tweens into its scene, its times shifted so the scene starts at 0 (`example: true` here prints the example to read). `start: {{ recipe: \"{id}\" }}` turns the example into one single scene: only for a video under 10 s. {REWRITE}",
            (f64::from(u32::try_from(sample.html.encode_utf16().count()).unwrap_or(u32::MAX)) / 1000.0).round()
        ));
    } else {
        let sized = if size.is_some() { format!(", size: \"{}\"", sample.size) } else { String::new() };
        out.push(format!(
            "A working composition in this look ({}k characters), its scenes marked with their story role (`data-role`). Start the video from it: `edit_composition` with `start: {{ recipe: \"{id}\"{sized} }}` makes a new video from the example in the brand's colours and returns its source and `project_id`; then change it for the approved storyboard with `edits` (find and replace), so only the changed lines travel. {REWRITE} (`example: true` here prints it instead.)",
            (f64::from(u32::try_from(sample.html.encode_utf16().count()).unwrap_or(u32::MAX)) / 1000.0).round()
        ));
    }
    out.push(String::new());
    out.join("\n")
}

/// A new video's first source: the recipe's example for `size` in the brand's colours and fonts, its root naming the
/// recipe (`data-recipe`). `None` for a recipe without example code.
pub fn start_html(recipe: &Recipe, brand: Option<&Brand>, size: Option<&str>) -> Option<String> {
    let example = recipe.sample(size)?;
    let marked = example.html.replacen("data-composition-id=\"", &format!("data-recipe=\"{}\" data-composition-id=\"", recipe.id), 1);
    Some(match brand {
        Some(b) => tokens::apply_brand_tokens(&marked, b, true),
        None => marked,
    })
}

/// Every recipe of a registry index (`registry.json`) by its main tag, compact: the ids `recipe` takes.
pub fn recipe_list(index: &Value) -> String {
    let recipes: Vec<&Value> =
        index["items"].as_array().map(|a| a.iter().filter(|i| i["type"] == "mosio:recipe").collect()).unwrap_or_default();
    let main = |r: &Value| r["tags"][0].as_str().unwrap_or("lainnya").to_string();
    let mut tags: Vec<String> = RECIPE_TAGS.iter().map(|t| (*t).to_string()).collect();
    for r in &recipes {
        let t = main(r);
        if !tags.contains(&t) {
            tags.push(t);
        }
    }
    let mut out = String::from(
        "## Recipes (`recipe` ids)\nBy main tag; each is an item of the recipe registry with its plan, art direction and example code.\n",
    );
    for tag in tags {
        let ids: Vec<String> =
            recipes.iter().filter(|r| main(r) == tag).filter_map(|r| r["name"].as_str().map(|n| format!("`{n}`"))).collect();
        if !ids.is_empty() {
            let _ = writeln!(out, "- {tag}: {}", ids.join(", "));
        }
    }
    out
}

// ---- storyboard -------------------------------------------------------------------------------------------------

/// A recipe as a storyboard plays in it: each beat's start, end and technique, by the recipe's tempo.
pub fn storyboard_recipe(beats: &[(String, String)], recipe: &Recipe) -> Value {
    let plan = recipe.plan.clone().unwrap_or(Plan { tempo: [2.0, 3.0, 4.0], roles: Vec::new() });
    let mut at = 0.0_f64;
    let steps: Vec<Value> = beats
        .iter()
        .map(|(role, weight)| {
            let start = at;
            at = ((at + plan.beat_seconds(role, weight)) * 10.0).round() / 10.0;
            let (en, id) = plan.technique(role).map_or((String::new(), String::new()), |t| (t.1.clone(), t.2.clone()));
            json!({ "role": role, "start": num(start), "end": num(at), "technique": en, "technique_id": id })
        })
        .collect();
    let (width, height) = recipe.examples.first().map_or((1080, 1920), |e| (e.width, e.height));
    json!({ "id": recipe.id, "title": recipe.title, "description": recipe.description, "width": width, "height": height,
        "library": recipe.is_library(), "total_seconds": num(at), "plan": steps })
}

/// A number as JSON gives it in JavaScript: integral values without a fraction.
fn num(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9.0e15 {
        // integral and in range, so exact
        #[expect(clippy::cast_possible_truncation, reason = "integral and within i64")]
        let i = n as i64;
        json!(i)
    } else {
        json!(n)
    }
}

/// A recipe in a list to pick from (`more` of the storyboard), from its registry entry: no description, its size from
/// its first ratio.
pub fn recipe_card(entry: &Value) -> Value {
    let size = entry["ratios"][0].as_str().unwrap_or("9:16");
    let (width, height) = size_dimensions(size);
    let tags: Vec<&str> = entry["tags"]
        .as_array()
        .map(|t| t.iter().filter_map(Value::as_str).filter(|t| RECIPE_TAGS.contains(t)).collect())
        .unwrap_or_default();
    json!({ "id": entry["name"], "title": entry["title"], "tags": tags, "width": width, "height": height, "library": false })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rules_take_the_brand_and_the_longest_video() {
        for format in [Format::Mosio, Format::Hyperframes] {
            let g = composition("Acme", 60, format);
            assert!(g.starts_with("# Acme video composition"));
            assert!(!g.contains("{brand}") && !g.contains("{max}") && !g.contains("{format}"), "{format:?}");
            assert!(g.contains("at most 60 seconds"));
        }
    }

    #[test]
    fn the_mosio_rules_lead_with_scenes_and_never_ask_for_one_document() {
        let g = composition("Acme", 60, Format::Mosio);
        let at = |s: &str| g.find(s).unwrap_or_else(|| panic!("missing {s}"));
        // the format comes before the flow and the technical rules, so it is read first
        assert!(at("## Format: Mosio scenes") < at("## Flow"));
        assert!(at("## Format: Mosio scenes") < at("## Technical rules"));
        for must in [
            "One storyboard beat is one scene",
            "10 s or more has at least three scenes",
            "`scenes: [{id, seconds}, ...]`",
            "`transitions: [{from, to, kind, frames}]`",
            "window.__mosio.timeline(tl)",
            "W_SINGLE_SCENE",
            "A scene file holds only its own scene",
            "never copy the whole original page and timeline into every scene",
            "\"frames\": 96",
            "A transition shortens the video by its frames",
            "= 10.4 s, not 12 s",
            "pins it by SHA-256",
            "Video-wide style lives in `shared/base.css`",
            "edit `shared/base.css`",
            "`--latar`, `--latar-2`, `--utama`",
        ] {
            assert!(g.contains(must), "missing {must}");
        }
        // the single-document rules of HyperFrames are not in a Mosio workspace's guide
        for never in [
            "One HTML document",
            "window.__timelines[\"main\"]",
            "All motion lives on one paused",
            "this workspace only",
            "--main",
            "--font-head",
        ] {
            assert!(!g.contains(never), "{never}");
        }
    }

    /// Launch eval 2026-12-17: English prompts came out with Indonesian text and narration, and an agent answered
    /// E_FONT_FALLBACK ("Arial" drawn in DejaVu Sans) by naming DejaVu, so the video kept the fallback font.
    #[test]
    fn the_rules_follow_the_users_language_and_rule_out_system_fonts() {
        for format in [Format::Mosio, Format::Hyperframes] {
            let g = composition("Acme", 60, format);
            assert!(g.contains("follow the language the user writes in") && !g.contains("Indonesian by default for Indonesian businesses"));
            assert!(g.contains("Never name a system font") && g.contains("never by switching to DejaVu"));
            assert!(!g.contains("in milliseconds"), "data-start is in seconds");
        }
    }

    /// Gemini CLI feedback 2026-12-20: the Mosio guide still taught the one-document syntax (`<audio data-start>`,
    /// `vendor/gsap.min.js`), and agents mixed it into scene files.
    #[test]
    fn each_format_reads_only_its_own_syntax() {
        let mosio = composition("Acme", 60, Format::Mosio);
        for never in [
            "HyperFrames document",
            "vendor/gsap.min.js",
            "<audio id=\"sfx-3\"",
            "data-track-index=\"21\"",
            "<audio id=\"voice\"",
            "data-volume",
            "⟦",
        ] {
            assert!(!mosio.contains(never), "Mosio guide has {never}");
        }
        for must in [
            "/_lib/gsap@3.15.1/gsap.min.js",
            "\"start_frame\": 71",
            "an `audio` entry's `start_frame`",
            "`gain_db` is 20 × log10(volume)",
            "Keep `gain_db` at 0 or below",
        ] {
            assert!(mosio.contains(must), "Mosio guide misses {must}");
        }
        let hf = composition("Acme", 60, Format::Hyperframes);
        for must in ["vendor/gsap.min.js", "<audio id=\"sfx-3\"", "set `data-start` to `t − lead`", "Keep `data-volume` at 1 or below"] {
            assert!(hf.contains(must), "HyperFrames guide misses {must}");
        }
        assert!(!hf.contains("⟦") && !hf.contains("/_lib/gsap@3.15.1"), "{hf}");
    }

    #[test]
    fn the_hyperframes_rules_say_they_are_for_hyperframes_only() {
        let g = composition("Acme", 60, Format::Hyperframes);
        assert!(g.contains("## Format: one HyperFrames document (this workspace only)"));
        assert!(g.contains("window.__timelines[\"main\"] = tl;"));
        assert!(!g.contains("## Format: Mosio scenes"));
    }

    #[test]
    fn a_plan_is_read_from_its_markdown() {
        let p = Plan::parse("# X: beat plan\n\nDefault length 15 s. Tempo per beat (seconds): short 2.4, medium 3, long 4.2.\n\n## hook\n\n- en: the machine\n- id: mesinnya\n\n## cta\n\n- en: the logo\n- id: logonya\n").expect("a plan");
        assert_eq!(p.tempo, [2.4, 3.0, 4.2]);
        assert_eq!(p.roles[1], ("cta".into(), "the logo".into(), "logonya".into()));
        assert!((p.beat_seconds("cta", "short") - 2.4).abs() < 1e-9);
        assert!(p.text("x").contains("Tempo: short 2.4 s, medium 3 s, long 4.2 s"));
    }

    #[test]
    fn sizes_are_named_by_their_ratio() {
        assert_eq!(size_name(1920, 1080), "16:9");
        assert_eq!(size_name(1080, 1920), "9:16");
        assert_eq!(size_name(1080, 1350), "4:5");
        assert_eq!(size_dimensions("16:9"), (1920, 1080));
    }

    #[test]
    fn every_kit_has_its_sounds() {
        for style in [None, Some("tenang"), Some("enerjik"), Some("playful"), Some("elegan")] {
            let k = sfx_kit(style);
            assert!(k.lines().filter(|l| l.contains("`assets/sfx/")).count() >= 17, "{style:?}");
        }
    }
}
