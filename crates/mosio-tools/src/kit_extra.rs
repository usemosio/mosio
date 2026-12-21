//! The Kit document, phases 2–4: voices by role, seasonal variants, characters and their snippet.

use super::*;

// ---------------------------------------------------------------------------------------------------------------------
// Phase 2-4: voices, seasonal variants, characters
// ---------------------------------------------------------------------------------------------------------------------

fn is_slug(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A recipe or preview path a project can hold: relative, no `..`, no scheme, no backslash.
fn is_kit_path(p: &str) -> bool {
    let p = p.trim();
    !p.is_empty()
        && p.len() <= 200
        && !p.starts_with('/')
        && !p.contains("://")
        && !p.contains('\\')
        && !p.split('/').any(|seg| seg == ".." || seg.is_empty())
}

fn voice_id_of(v: &Value, i: usize) -> String {
    ["id", "name"]
        .iter()
        .find_map(|k| v.get(*k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()))
        .map_or_else(|| format!("voice{}", i + 1), str::to_string)
}

/// The voice that speaks a role, with its style.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct VoicePick {
    /// The voice's `id` (its `name`, or `voiceN`, when it has none).
    pub id: String,
    pub name: Option<String>,
    pub provider: Option<String>,
    /// ElevenLabs voice id.
    pub voice_id: Option<String>,
    /// Gemini voice name.
    pub voice: Option<String>,
    pub roles: Vec<String>,
    /// The voice's own `style` merged over the Kit's `speaking` (the voice wins key by key).
    pub style: Map<String, Value>,
    /// How it was chosen: `role` (its roles include the role), `default` (the `default: true` voice) or `first`.
    pub why: &'static str,
    /// The voice as written in the document.
    pub raw: Value,
}

/// The voice for `role` (`narration`, `promo`, `dialogue`, `character:<slug>`, or free): the first voice whose roles include
/// it (case-insensitive), else the `default: true` voice, else the first voice, else `None`. Roles that a variant moved with
/// `voices_role` are already in place after [`resolve`].
pub fn voice_for(core: &Core, role: &str) -> Option<VoicePick> {
    let role = role.trim().to_lowercase();
    let voices: Vec<(usize, &Value)> = core.voices.iter().enumerate().filter(|(_, v)| v.is_object()).collect();
    let roles_of = |v: &Value| -> Vec<String> {
        v.get("roles").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(|r| r.trim().to_string()).collect()
    };
    let by_role = if role.is_empty() { None } else { voices.iter().find(|(_, v)| roles_of(v).iter().any(|r| r.to_lowercase() == role)) };
    let (picked, why) = if let Some(p) = by_role {
        (p, "role")
    } else if let Some(p) = voices.iter().find(|(_, v)| v.get("default").and_then(Value::as_bool) == Some(true)) {
        (p, "default")
    } else {
        (voices.first()?, "first")
    };
    let (i, v) = *picked;
    let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let mut style = core.speaking.clone();
    if let Some(own) = v.get("style").and_then(Value::as_object) {
        for (k, x) in own {
            style.insert(k.clone(), x.clone());
        }
    }
    Some(VoicePick {
        id: voice_id_of(v, i),
        name: text("name"),
        provider: text("provider"),
        voice_id: text("voice_id"),
        voice: text("voice"),
        roles: roles_of(v),
        style,
        why,
        raw: v.clone(),
    })
}

/// A Kit with its active seasonal variants applied.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Resolved {
    /// The effective core (variants applied; the `variants` list itself is kept).
    pub core: Core,
    /// The ids of the variants applied, in document order (a variant without an id is `variantN`, N from 1).
    pub active: Vec<String>,
}

fn variant_id_of(v: &Value, i: usize) -> String {
    v.get("id").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map_or_else(|| format!("variant{}", i + 1), str::to_string)
}

/// The effective core on `today` (`YYYY-MM-DD`, in the workspace's timezone): every variant with `from <= today <= to`
/// (and not `enabled: false`) applied in document order, later ones over earlier ones. A variant overrides `colors` and
/// `fonts` per key, `shape` per key, `motion`, `tagline`, and `voices_role` (role -> voice id: that voice gets the role and
/// the others lose it, so [`voice_for`] answers with it). Invalid values are ignored, as in [`KitDoc::core`]. Variants whose
/// id is in `opt_out` are skipped; `"*"` skips all.
pub fn resolve(core: &Core, today: &str, opt_out: &[String]) -> Resolved {
    let mut out = core.clone();
    let mut active = Vec::new();
    if opt_out.iter().any(|o| o == "*") {
        return Resolved { core: out, active };
    }
    for (i, v) in core.variants.iter().enumerate() {
        let id = variant_id_of(v, i);
        let from = v.get("from").and_then(Value::as_str).unwrap_or("0000-00-00");
        let to = v.get("to").and_then(Value::as_str).unwrap_or("9999-99-99");
        if v.get("enabled").and_then(Value::as_bool) == Some(false) || !(from <= today && today <= to) || opt_out.contains(&id) {
            continue;
        }
        active.push(id);
        for (key, map, valid) in [("colors", &mut out.colors, is_hex as fn(&str) -> bool), ("fonts", &mut out.fonts, is_font_name)] {
            for (k, x) in v.get(key).and_then(Value::as_object).into_iter().flatten() {
                if let Some(x) = x.as_str().filter(|x| valid(x)) {
                    map.insert(k.clone(), x.to_string());
                }
            }
        }
        if let Some(m) = v.get("motion").and_then(Value::as_str).filter(|m| MOTIONS.contains(m)) {
            out.motion = Some(m.to_string());
        }
        if let Some(t) = v.get("tagline").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()) {
            out.tagline = Some(t.to_string());
        }
        for (k, x) in v.get("shape").and_then(Value::as_object).into_iter().flatten() {
            out.shape.insert(k.clone(), x.clone());
        }
        for (role, vid) in v.get("voices_role").and_then(Value::as_object).into_iter().flatten() {
            let Some(vid) = vid.as_str() else { continue };
            if !out.voices.iter().enumerate().any(|(j, x)| x.is_object() && voice_id_of(x, j) == vid) {
                continue;
            }
            let role_lc = role.trim().to_lowercase();
            for (j, x) in out.voices.iter_mut().enumerate() {
                let is_target = voice_id_of(x, j) == vid;
                let Some(m) = x.as_object_mut() else { continue };
                let mut roles: Vec<Value> = m.get("roles").and_then(Value::as_array).cloned().unwrap_or_default();
                roles.retain(|r| r.as_str().is_none_or(|r| r.trim().to_lowercase() != role_lc));
                if is_target {
                    roles.push(Value::String(role.trim().to_string()));
                }
                m.insert("roles".into(), Value::Array(roles));
            }
        }
    }
    Resolved { core: out, active }
}

/// One character slot of the Kit.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct CharacterSlot {
    pub slug: String,
    pub name: String,
    pub role: Option<String>,
    /// The id of one of the Kit's voices.
    pub voice: Option<String>,
    /// The rigo recipe path (`kit/characters/sari.json`).
    pub recipe: Option<String>,
    /// The recipe's version (`rigo.version`).
    pub version: Option<u64>,
    /// The preview image path (`kit/characters/sari.png`).
    pub preview: Option<String>,
    pub notes: Option<String>,
}

/// The Kit's character slots that have a slug (invalid ones are reported by [`validate`]), in document order.
pub fn characters(core: &Core) -> Vec<CharacterSlot> {
    core.characters
        .iter()
        .filter_map(|c| {
            let text = |k: &str| c.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
            let slug = text("slug")?;
            Some(CharacterSlot {
                name: text("name").unwrap_or_else(|| slug.clone()),
                slug,
                role: text("role"),
                voice: text("voice"),
                recipe: c
                    .get("rigo")
                    .and_then(|r| r.get("recipe"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                version: c.get("rigo").and_then(|r| r.get("version")).and_then(Value::as_u64),
                preview: text("preview"),
                notes: text("notes"),
            })
        })
        .collect()
}

fn html_attr(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The script half of the snippet. `__SLUG__` is replaced by the slug as a JSON string.
const CHARACTER_JS: &str = r#"(function(){
var slug=__SLUG__,el=document.querySelector('.mosio-character[data-character="'+slug+'"]');if(!el)return;
var url=el.getAttribute('data-recipe'),fps=+el.getAttribute('data-fps')||30,dur=+el.getAttribute('data-duration')||1;
var reg=window.__mosioCharacters=window.__mosioCharacters||{},R=window.__mosioRigo;
if(!url||!R||typeof R.mount!=='function'){reg[slug]={placeholder:true,seek:function(){},play:function(){},say:function(){}};return;}
var h=R.mount(el,url,{transparent:true,fps:fps}),b=el.querySelector('.mosio-character-badge'),p=el.querySelector('.mosio-character-preview');
if(b)b.remove();if(p)p.style.visibility='hidden';
var c=reg[slug]={placeholder:false,handle:h,seek:function(f){h.seek(f,fps)},play:function(t){if(h.play)h.play(t)},say:function(v){if(h.say)h.say(v)}};
if(window.gsap&&window.__timelines){var tl=window.gsap.timeline({paused:true});
tl.to({},{duration:dur,ease:'none',onUpdate:function(){c.seek(Math.round(tl.time()*fps))}});
window.__timelines['mosio-character-'+slug]=tl;}
})();"#;

/// The HTML a scene embeds for a character: a `<div class="mosio-character" data-character data-recipe>` with the preview
/// `<img>` (when the slot has one) and a small badge, then an inline script. The script mounts the live character when
/// `window.__mosioRigo.mount` exists and leaves the preview and badge otherwise; either way it registers
/// `window.__mosioCharacters[slug] = {placeholder, seek(frame), play(track), say(visemes)}` so the scene's timeline can drive it.
/// With GSAP and `window.__timelines` present it also adds a paused follower timeline `mosio-character-<slug>` of
/// `data-duration` seconds (default 1, set it to the scene's length) that seeks the character on every update.
/// `asset_base` is where the Kit files sit in the project (`assets/kit`): the recipe is `<base>/characters/<slug>.json`, the
/// preview `<base>/characters/<file name of the slot's preview>`. Deterministic text, no network.
pub fn character_snippet(slot: &CharacterSlot, asset_base: &str) -> String {
    let base = asset_base.trim().trim_end_matches('/');
    let join = |tail: &str| if base.is_empty() { tail.to_string() } else { format!("{base}/{tail}") };
    let recipe = slot.recipe.as_ref().map(|_| join(&format!("characters/{}.json", slot.slug)));
    let mut html = format!(
        "<div class=\"mosio-character\" data-character=\"{}\" data-recipe=\"{}\" data-fps=\"30\" style=\"position:relative;display:inline-block\">",
        html_attr(&slot.slug),
        html_attr(recipe.as_deref().unwrap_or(""))
    );
    if let Some(p) = &slot.preview {
        let file = p.rsplit('/').next().unwrap_or(p);
        html.push_str(&format!(
            "<img class=\"mosio-character-preview\" src=\"{}\" alt=\"{}\" style=\"display:block;max-width:100%\">",
            html_attr(&join(&format!("characters/{file}"))),
            html_attr(&slot.name)
        ));
    }
    html.push_str(
        "<span class=\"mosio-character-badge\" style=\"position:absolute;right:4px;bottom:4px;font:600 10px/1 sans-serif;padding:3px 5px;border-radius:4px;background:rgba(0,0,0,.55);color:#fff\">rigo</span></div>\n",
    );
    // a JSON string, and no `</script` inside it
    let slug_json = serde_json::to_string(&slot.slug).unwrap_or_else(|_| "\"\"".into()).replace("</", "<\\/");
    html.push_str("<script>");
    html.push_str(&CHARACTER_JS.replace("__SLUG__", &slug_json));
    html.push_str("</script>\n");
    html
}

/// Problems of the voices, variants and characters (called by [`validate`]).
pub(super) fn validate_phase2_4(f: &Map<String, Value>, out: &mut Vec<Issue>) {
    let loose_style = |style: &Value, path: String, out: &mut Vec<Issue>| match style {
        Value::Null => {}
        Value::Object(m) => {
            for k in ["pace", "energy", "address", "language"] {
                if m.get(k).is_some_and(|v| !v.is_null() && !v.as_str().is_some_and(|s| !s.trim().is_empty() && s.len() <= 40)) {
                    out.push(Issue::new(
                        format!("{path}.{k}"),
                        "kit_voice_style",
                        format!("{k}: satu kata atau frasa pendek (misalnya sedang, tinggi, kamu)."),
                    ));
                }
            }
        }
        _ => out.push(Issue::new(path, "kit_voice_style", "style: berisi pace, energy, address, language.")),
    };
    if let Some(sp) = f.get("speaking") {
        loose_style(sp, "front.speaking".into(), out);
    }
    let mut voice_ids: Vec<String> = Vec::new();
    if let Some(Value::Array(vs)) = f.get("voices") {
        for (i, v) in vs.iter().enumerate().filter(|(_, v)| v.is_object()) {
            let id = voice_id_of(v, i);
            if voice_ids.contains(&id) {
                out.push(Issue::new(format!("front.voices[{i}].id"), "kit_voice_id", format!("Id suara \"{id}\" dipakai dua kali.")));
            }
            voice_ids.push(id);
            if let Some(style) = v.get("style") {
                loose_style(style, format!("front.voices[{i}].style"), out);
            }
            match v.get("roles") {
                None | Some(Value::Null) => {}
                Some(Value::Array(rs)) => {
                    for r in rs {
                        match r.as_str().map(str::trim) {
                            Some(r) if !r.is_empty() => {
                                if let Some(slug) = r.strip_prefix("character:")
                                    && !is_slug(slug)
                                {
                                    out.push(Issue::new(
                                        format!("front.voices[{i}].roles"),
                                        "kit_voice_role",
                                        "character:<slug> memakai huruf kecil, angka dan tanda hubung.",
                                    ));
                                }
                            }
                            _ => out.push(Issue::new(format!("front.voices[{i}].roles"), "kit_voice_role", "roles: daftar teks.")),
                        }
                    }
                }
                Some(_) => out.push(Issue::new(format!("front.voices[{i}].roles"), "kit_voice_role", "roles: daftar teks.")),
            }
        }
    }
    if let Some(Value::Array(vs)) = f.get("variants") {
        let mut seen: Vec<String> = Vec::new();
        for (i, v) in vs.iter().enumerate().filter(|(_, v)| v.is_object()) {
            match v.get("id").and_then(Value::as_str).map(str::trim) {
                Some(id) if is_slug(id) => {
                    if seen.iter().any(|s| s == id) {
                        out.push(Issue::new(
                            format!("front.variants[{i}].id"),
                            "kit_variant_id",
                            format!("Id varian \"{id}\" dipakai dua kali."),
                        ));
                    }
                    seen.push(id.to_string());
                }
                _ => out.push(Issue::new(
                    format!("front.variants[{i}].id"),
                    "kit_variant_id",
                    "Setiap varian perlu id (huruf kecil, angka, tanda hubung), seperti ramadan-2027.",
                )),
            }
            if let (Some(from), Some(to)) = (v.get("from").and_then(Value::as_str), v.get("to").and_then(Value::as_str))
                && is_date(from)
                && is_date(to)
                && from > to
            {
                out.push(Issue::new(
                    format!("front.variants[{i}].to"),
                    "kit_variant_range",
                    "Tanggal akhir (to) tidak boleh sebelum tanggal mulai (from).",
                ));
            }
            for (key, ok, what) in [("colors", is_hex as fn(&str) -> bool, "#RRGGBB"), ("fonts", is_font_name, "nama font")] {
                for (k, x) in v.get(key).and_then(Value::as_object).into_iter().flatten() {
                    if !x.is_null() && !x.as_str().is_some_and(ok) {
                        out.push(Issue::new(format!("front.variants[{i}].{key}.{k}"), "kit_variant", format!("Nilai varian: {what}.")));
                    }
                }
            }
            if let Some(m) = v.get("motion")
                && !m.is_null()
                && !m.as_str().is_some_and(|m| MOTIONS.contains(&m))
            {
                out.push(Issue::new(format!("front.variants[{i}].motion"), "kit_variant", format!("motion: {}.", MOTIONS.join(", "))));
            }
            if let Some(vr) = v.get("voices_role")
                && !vr.is_null()
                && !vr.as_object().is_some_and(|m| m.values().all(Value::is_string))
            {
                out.push(Issue::new(format!("front.variants[{i}].voices_role"), "kit_variant", "voices_role: peran: id suara."));
            }
        }
    }
    if let Some(Value::Array(cs)) = f.get("characters") {
        let mut seen: Vec<&str> = Vec::new();
        for (i, c) in cs.iter().enumerate().filter(|(_, c)| c.is_object()) {
            let path = format!("front.characters[{i}]");
            match c.get("slug").and_then(Value::as_str).map(str::trim) {
                Some(slug) if is_slug(slug) => {
                    if seen.contains(&slug) {
                        out.push(Issue::new(
                            format!("{path}.slug"),
                            "kit_character",
                            format!("Slug karakter \"{slug}\" dipakai dua kali."),
                        ));
                    }
                    seen.push(slug);
                }
                _ => out.push(Issue::new(
                    format!("{path}.slug"),
                    "kit_character",
                    "Setiap karakter perlu slug (huruf kecil, angka, tanda hubung), seperti sari.",
                )),
            }
            if !c.get("name").and_then(Value::as_str).is_some_and(|n| !n.trim().is_empty() && n.chars().count() <= 80) {
                out.push(Issue::new(format!("{path}.name"), "kit_character", "Setiap karakter perlu nama (maksimal 80 karakter)."));
            }
            match c.get("rigo") {
                None | Some(Value::Null) => {}
                Some(Value::Object(r)) => {
                    if let Some(recipe) = r.get("recipe")
                        && !recipe.is_null()
                        && !recipe.as_str().is_some_and(is_kit_path)
                    {
                        out.push(Issue::new(
                            format!("{path}.rigo.recipe"),
                            "kit_character",
                            "rigo.recipe: path relatif, misalnya kit/characters/sari.json (tanpa .., tanpa alamat web).",
                        ));
                    }
                    if r.get("version").is_some_and(|v| !v.is_null() && v.as_u64().is_none()) {
                        out.push(Issue::new(format!("{path}.rigo.version"), "kit_character", "rigo.version: angka bulat."));
                    }
                }
                Some(_) => out.push(Issue::new(format!("{path}.rigo"), "kit_character", "rigo: berisi recipe dan version.")),
            }
            if let Some(p) = c.get("preview")
                && !p.is_null()
                && !p.as_str().is_some_and(is_kit_path)
            {
                out.push(Issue::new(
                    format!("{path}.preview"),
                    "kit_character",
                    "preview: path relatif ke gambar, misalnya kit/characters/sari.png.",
                ));
            }
            if let Some(v) = c.get("voice")
                && !v.is_null()
                && !v.as_str().is_some_and(|v| voice_ids.iter().any(|id| id == v.trim()))
            {
                out.push(Issue::new(format!("{path}.voice"), "kit_character_voice", "voice: harus id salah satu suara di voices."));
            }
        }
    }
}
