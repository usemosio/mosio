//! glTF 2.0 / GLB static analysis (3D asset pipeline, docs/3d/ASSETS.md). No GPU, no decoding of mesh data:
//! the JSON part is enough for dependency hashing (external buffers and images), scene hierarchy, semantic
//! object IDs, world-space bounding boxes (accessor min/max through node transforms), materials, textures,
//! animation clips (duration = max of sampler input accessors) and required extensions.

use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Extensions the pinned three.js GLTFLoader decodes in Mosio (Draco/KTX2 need the decoder flags of
/// mosio-three's load.gltf; Meshopt is on by default).
pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "KHR_materials_clearcoat",
    "KHR_materials_dispersion",
    "KHR_materials_emissive_strength",
    "KHR_materials_ior",
    "KHR_materials_iridescence",
    "KHR_materials_sheen",
    "KHR_materials_specular",
    "KHR_materials_transmission",
    "KHR_materials_unlit",
    "KHR_materials_volume",
    "KHR_materials_anisotropy",
    "KHR_materials_bump",
    "KHR_texture_transform",
    "KHR_lights_punctual",
    "KHR_mesh_quantization",
    "KHR_animation_pointer",
    "KHR_draco_mesh_compression",
    "KHR_texture_basisu",
    "EXT_meshopt_compression",
    "EXT_texture_webp",
    "EXT_texture_avif",
    "EXT_mesh_gpu_instancing",
];

#[derive(Debug, Serialize, Clone)]
pub struct Diag {
    pub code: &'static str,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct Node3d {
    pub index: usize,
    pub name: Option<String>,
    /// semantic id: extras.mosioId, else "<prefix>/<name>" for named nodes
    pub id: Option<String>,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub mesh: Option<usize>,
    pub camera: Option<usize>,
    pub light: Option<usize>,
    pub translation: [f64; 3],
    pub rotation: [f64; 4],
    pub scale: [f64; 3],
    /// world-space AABB of this node's own mesh (None without mesh or accessor bounds)
    pub bbox: Option<[[f64; 3]; 2]>,
    /// world-space AABB including descendants
    pub bbox_tree: Option<[[f64; 3]; 2]>,
}

#[derive(Debug, Serialize)]
pub struct Clip {
    pub name: String,
    pub duration_s: f64,
    pub channels: usize,
    pub targets: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub file: String,
    pub container: &'static str,
    pub bytes: u64,
    pub generator: Option<String>,
    /// BLAKE3 over the file and every external file it references (sorted); the asset's identity
    pub asset_hash: String,
    pub dependencies: Vec<String>,
    pub extensions_used: Vec<String>,
    pub extensions_required: Vec<String>,
    pub scene_roots: Vec<usize>,
    pub nodes: Vec<Node3d>,
    pub meshes: usize,
    pub triangles: u64,
    pub materials: Vec<Value>,
    pub textures: Vec<Value>,
    pub clips: Vec<Clip>,
    pub cameras: usize,
    pub lights: usize,
    pub bbox: Option<[[f64; 3]; 2]>,
    pub semantic_ids: Vec<String>,
    pub errors: Vec<Diag>,
    pub warnings: Vec<Diag>,
}

/// BLAKE3 of a file, streamed (no whole-file read); refuses anything but a regular file.
fn hash_stream(p: &Path) -> Result<blake3::Hash> {
    let m = std::fs::metadata(p)?;
    if !m.is_file() {
        bail!("not a regular file");
    }
    let mut h = blake3::Hasher::new();
    std::io::copy(&mut std::fs::File::open(p)?, &mut h)?;
    Ok(h.finalize())
}

/// Split a GLB into (json, bin). Plain .gltf returns (json, None).
pub fn parse_container(bytes: &[u8]) -> Result<(Value, Option<Vec<u8>>, &'static str)> {
    if bytes.len() >= 12 && &bytes[0..4] == b"glTF" {
        let ver = u32::from_le_bytes(bytes[4..8].try_into()?);
        let len = u32::from_le_bytes(bytes[8..12].try_into()?) as usize;
        if ver != 2 {
            bail!("E_GLTF_PARSE: GLB version {ver} (only 2 is supported)");
        }
        if len > bytes.len() {
            bail!("E_GLTF_PARSE: GLB header says {len} bytes, file has {} (truncated)", bytes.len());
        }
        let mut off = 12;
        let (mut json, mut bin) = (None, None);
        while off + 8 <= len {
            let clen = u32::from_le_bytes(bytes[off..off + 4].try_into()?) as usize;
            let ctype = &bytes[off + 4..off + 8];
            let start = off + 8;
            let end = start.checked_add(clen).filter(|&e| e <= len).context("E_GLTF_PARSE: chunk exceeds file")?;
            match ctype {
                b"JSON" => json = Some(serde_json::from_slice::<Value>(&bytes[start..end]).context("E_GLTF_PARSE: JSON chunk")?),
                b"BIN\0" => bin = Some(bytes[start..end].to_vec()),
                _ => {}
            }
            off = end + ((4 - (clen % 4)) % 4).min(len - end);
        }
        let json = json.context("E_GLTF_PARSE: GLB without JSON chunk")?;
        return Ok((json, bin, "glb"));
    }
    let json = serde_json::from_slice::<Value>(bytes).context("E_GLTF_PARSE: not GLB and not glTF JSON")?;
    Ok((json, None, "gltf"))
}

/// External files (relative to the asset) referenced by buffers and images; data: URIs are skipped.
pub fn external_uris(json: &Value) -> Vec<String> {
    let mut out = BTreeSet::new();
    for key in ["buffers", "images"] {
        for b in json[key].as_array().into_iter().flatten() {
            if let Some(u) = b["uri"].as_str()
                && !u.starts_with("data:")
            {
                out.insert(percent_decode(u));
            }
        }
    }
    out.into_iter().collect()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
        {
            o.push(v);
            i += 3;
            continue;
        }
        o.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&o).into_owned()
}

type M4 = [f64; 16]; // column-major like glTF

fn mul(a: &M4, b: &M4) -> M4 {
    let mut r = [0.0; 16];
    for c in 0..4 {
        for row in 0..4 {
            r[c * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[c * 4 + k]).sum();
        }
    }
    r
}

fn trs(t: [f64; 3], q: [f64; 4], s: [f64; 3]) -> M4 {
    let [x, y, z, w] = q;
    let (x2, y2, z2) = (x + x, y + y, z + z);
    let (xx, xy, xz, yy, yz, zz, wx, wy, wz) = (x * x2, x * y2, x * z2, y * y2, y * z2, z * z2, w * x2, w * y2, w * z2);
    [
        (1.0 - (yy + zz)) * s[0],
        (xy + wz) * s[0],
        (xz - wy) * s[0],
        0.0,
        (xy - wz) * s[1],
        (1.0 - (xx + zz)) * s[1],
        (yz + wx) * s[1],
        0.0,
        (xz + wy) * s[2],
        (yz - wx) * s[2],
        (1.0 - (xx + yy)) * s[2],
        0.0,
        t[0],
        t[1],
        t[2],
        1.0,
    ]
}

fn arr<const N: usize>(v: &Value, default: [f64; N]) -> [f64; N] {
    let mut o = default;
    if let Some(a) = v.as_array() {
        for (i, x) in a.iter().take(N).enumerate() {
            o[i] = x.as_f64().unwrap_or(o[i]);
        }
    }
    o
}

fn transform_box(m: &M4, min: [f64; 3], max: [f64; 3]) -> [[f64; 3]; 2] {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for i in 0..8 {
        let p =
            [if i & 1 == 0 { min[0] } else { max[0] }, if i & 2 == 0 { min[1] } else { max[1] }, if i & 4 == 0 { min[2] } else { max[2] }];
        for r in 0..3 {
            let v = m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r];
            lo[r] = lo[r].min(v);
            hi[r] = hi[r].max(v);
        }
    }
    [lo, hi]
}

fn union(a: Option<[[f64; 3]; 2]>, b: Option<[[f64; 3]; 2]>) -> Option<[[f64; 3]; 2]> {
    match (a, b) {
        (Some(a), Some(b)) => Some([
            [a[0][0].min(b[0][0]), a[0][1].min(b[0][1]), a[0][2].min(b[0][2])],
            [a[1][0].max(b[1][0]), a[1][1].max(b[1][1]), a[1][2].max(b[1][2])],
        ]),
        (x, None) | (None, x) => x,
    }
}

fn round_box(b: Option<[[f64; 3]; 2]>) -> Option<[[f64; 3]; 2]> {
    b.map(|b| b.map(|p| p.map(|v| (v * 1e6).round() / 1e6)))
}

/// Analyse one glTF/GLB file. `rel` is the project-relative path (for dependency resolution), `prefix` the
/// semantic-id prefix for named nodes.
pub fn analyse(project_dir: &Path, rel: &str, prefix: &str) -> Result<Report> {
    let path = project_dir.join(rel);
    let bytes = std::fs::read(&path).with_context(|| format!("E_ASSET_MISSING: {rel}"))?;
    let (json, bin, container) = parse_container(&bytes)?;
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let base = Path::new(rel).parent().unwrap_or(Path::new(""));
    // dependencies + identity
    let mut deps = Vec::new();
    let mut hasher = blake3::Hasher::new();
    hasher.update(&bytes);
    for u in external_uris(&json) {
        // relative, inside the project only: an absolute or escaping URI is an error, never read
        let rel_u = Path::new(&u);
        if rel_u.is_absolute() || u.contains(':') || rel_u.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            errors.push(Diag {
                code: "E_GLTF_PATH",
                message: format!("{rel} references {u}: external URIs must be relative and stay inside the asset's directory"),
            });
            continue;
        }
        let dep = base.join(&u).to_string_lossy().replace('\\', "/");
        match hash_stream(&project_dir.join(&dep)) {
            Ok(hb) => {
                hasher.update(dep.as_bytes());
                hasher.update(hb.as_bytes());
            }
            Err(_) => errors.push(Diag { code: "E_ASSET_MISSING", message: format!("{rel} references {u} ({dep}), which does not exist") }),
        }
        deps.push(dep);
    }
    let strs = |v: &Value| -> Vec<String> { v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect() };
    let used = strs(&json["extensionsUsed"]);
    let required = strs(&json["extensionsRequired"]);
    for e in &required {
        if !SUPPORTED_EXTENSIONS.contains(&e.as_str()) {
            errors.push(Diag {
                code: "E_GLTF_EXTENSION_UNSUPPORTED",
                message: format!("required extension {e} is not supported by the pinned loader"),
            });
        }
    }
    for e in &used {
        if !SUPPORTED_EXTENSIONS.contains(&e.as_str()) && !required.contains(e) {
            warnings.push(Diag { code: "W_GLTF_EXTENSION_IGNORED", message: format!("optional extension {e} will be ignored") });
        }
        if e == "KHR_draco_mesh_compression" || e == "KHR_texture_basisu" {
            warnings.push(Diag {
                code: "W_GLTF_DECODER_FLAG",
                message: format!(
                    "{e} needs load.gltf(url, {{ {}: true }}) in mosio-three",
                    if e.starts_with("KHR_draco") { "draco" } else { "ktx2" }
                ),
            });
        }
    }
    let data_uris = ["buffers", "images"]
        .iter()
        .flat_map(|k| json[*k].as_array().into_iter().flatten())
        .filter(|b| b["uri"].as_str().is_some_and(|u| u.starts_with("data:")))
        .count();
    if data_uris > 0 {
        warnings.push(Diag {
            code: "W_GLTF_DATA_URI",
            message: format!("{data_uris} base64 data: URIs (33% larger, slower to parse); prefer GLB"),
        });
    }
    if bin.is_none() && container == "glb" && json["buffers"].as_array().is_some_and(|b| b.iter().any(|x| x.get("uri").is_none())) {
        errors.push(Diag { code: "E_GLTF_PARSE", message: "buffer without uri but no BIN chunk".into() });
    }

    // nodes and hierarchy
    let jn = json["nodes"].as_array().cloned().unwrap_or_default();
    let accessors = json["accessors"].as_array().cloned().unwrap_or_default();
    let meshes = json["meshes"].as_array().cloned().unwrap_or_default();
    let mut parent = vec![None; jn.len()];
    for (i, n) in jn.iter().enumerate() {
        for c in n["children"].as_array().into_iter().flatten().filter_map(Value::as_u64) {
            if let Some(p) = parent.get_mut(c as usize) {
                *p = Some(i);
            }
        }
    }
    let local: Vec<M4> = jn
        .iter()
        .map(|n| match n["matrix"].as_array() {
            Some(m) if m.len() == 16 => {
                let mut o = [0.0; 16];
                for (i, x) in m.iter().enumerate() {
                    o[i] = x.as_f64().unwrap_or(0.0);
                }
                o
            }
            _ => trs(arr(&n["translation"], [0.0; 3]), arr(&n["rotation"], [0.0, 0.0, 0.0, 1.0]), arr(&n["scale"], [1.0; 3])),
        })
        .collect();
    let mut world: Vec<Option<M4>> = vec![None; jn.len()];
    fn world_of(i: usize, parent: &[Option<usize>], local: &[M4], world: &mut Vec<Option<M4>>, depth: usize) -> M4 {
        if let Some(w) = world[i] {
            return w;
        }
        let w = match parent[i] {
            Some(p) if depth < 256 => mul(&world_of(p, parent, local, world, depth + 1), &local[i]),
            _ => local[i],
        };
        world[i] = Some(w);
        w
    }
    let mut triangles = 0u64;
    let mut mesh_bounds: Vec<Option<([f64; 3], [f64; 3])>> = Vec::new();
    for m in &meshes {
        let mut b: Option<([f64; 3], [f64; 3])> = None;
        for p in m["primitives"].as_array().into_iter().flatten() {
            if let Some(a) = p["attributes"]["POSITION"].as_u64().and_then(|i| accessors.get(i as usize)) {
                let (mn, mx) = (arr(&a["min"], [f64::NAN; 3]), arr(&a["max"], [f64::NAN; 3]));
                if mn.iter().chain(mx.iter()).all(|v| v.is_finite()) {
                    b = Some(match b {
                        Some((l, h)) => {
                            ([l[0].min(mn[0]), l[1].min(mn[1]), l[2].min(mn[2])], [h[0].max(mx[0]), h[1].max(mx[1]), h[2].max(mx[2])])
                        }
                        None => (mn, mx),
                    });
                }
                let count = p["indices"].as_u64().and_then(|i| accessors.get(i as usize)).unwrap_or(a)["count"].as_u64().unwrap_or(0);
                if p["mode"].as_u64().unwrap_or(4) == 4 {
                    triangles += count / 3;
                }
            }
        }
        mesh_bounds.push(b);
    }
    let mut nodes = Vec::new();
    let mut ids = BTreeMap::new();
    for (i, n) in jn.iter().enumerate() {
        let w = world_of(i, &parent, &local, &mut world, 0);
        let name = n["name"].as_str().map(String::from);
        let id = n["extras"]["mosioId"]
            .as_str()
            .or(n["extras"]["mosio_id"].as_str())
            .map(String::from)
            .or_else(|| name.as_ref().map(|nm| if prefix.is_empty() { nm.clone() } else { format!("{prefix}/{nm}") }));
        if let Some(id) = &id
            && let Some(prev) = ids.insert(id.clone(), i)
        {
            warnings.push(Diag { code: "W_DUPLICATE_ID", message: format!("semantic id {id} used by nodes {prev} and {i}") });
        }
        let mesh = n["mesh"].as_u64().map(|x| x as usize);
        let bbox = mesh.and_then(|m| mesh_bounds.get(m).copied().flatten()).map(|(mn, mx)| transform_box(&w, mn, mx));
        nodes.push(Node3d {
            index: i,
            name,
            id,
            parent: parent[i],
            children: n["children"].as_array().into_iter().flatten().filter_map(|c| c.as_u64().map(|x| x as usize)).collect(),
            mesh,
            camera: n["camera"].as_u64().map(|x| x as usize),
            light: n["extensions"]["KHR_lights_punctual"]["light"].as_u64().map(|x| x as usize),
            translation: arr(&n["translation"], [0.0; 3]),
            rotation: arr(&n["rotation"], [0.0, 0.0, 0.0, 1.0]),
            scale: arr(&n["scale"], [1.0; 3]),
            bbox: round_box(bbox),
            bbox_tree: None,
        });
    }
    // subtree boxes, children first (reverse topological by depth)
    let depth = |mut i: usize| {
        let mut d = 0;
        while let Some(p) = parent[i] {
            i = p;
            d += 1;
            if d > 256 {
                break;
            }
        }
        d
    };
    let mut order: Vec<usize> = (0..nodes.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(depth(i)));
    let mut tree: Vec<Option<[[f64; 3]; 2]>> = nodes.iter().map(|n| n.bbox).collect();
    for &i in &order {
        if let Some(p) = parent[i] {
            tree[p] = union(tree[p], tree[i]);
        }
    }
    for (n, b) in nodes.iter_mut().zip(tree.iter()) {
        n.bbox_tree = round_box(*b);
    }
    let unnamed = nodes.iter().filter(|n| n.mesh.is_some() && n.id.is_none()).count();
    if unnamed > 0 {
        warnings.push(Diag {
            code: "W_GLTF_NO_NAMES",
            message: format!("{unnamed} mesh nodes have no name or extras.mosioId (no semantic id)"),
        });
    }
    let scene_idx = json["scene"].as_u64().unwrap_or(0) as usize;
    let scene_roots: Vec<usize> =
        json["scenes"][scene_idx]["nodes"].as_array().into_iter().flatten().filter_map(|x| x.as_u64().map(|v| v as usize)).collect();
    let bbox = round_box(scene_roots.iter().fold(None, |acc, &r| union(acc, tree.get(r).copied().flatten())));

    // clips
    let mut clips = Vec::new();
    for (k, a) in json["animations"].as_array().into_iter().flatten().enumerate() {
        let samplers = a["samplers"].as_array().cloned().unwrap_or_default();
        let dur = samplers
            .iter()
            .filter_map(|s| s["input"].as_u64().and_then(|i| accessors.get(i as usize)))
            .filter_map(|acc| acc["max"].as_array().and_then(|m| m.first()).and_then(Value::as_f64))
            .fold(0.0f64, f64::max);
        let chans = a["channels"].as_array().cloned().unwrap_or_default();
        let targets: BTreeSet<String> = chans
            .iter()
            .filter_map(|c| c["target"]["node"].as_u64())
            .map(|n| nodes.get(n as usize).and_then(|x| x.id.clone()).unwrap_or_else(|| format!("#{n}")))
            .collect();
        clips.push(Clip {
            name: a["name"].as_str().map(String::from).unwrap_or_else(|| format!("animation_{k}")),
            duration_s: (dur * 1e6).round() / 1e6,
            channels: chans.len(),
            targets: targets.into_iter().collect(),
        });
    }
    let materials = json["materials"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| {
            let pbr = &m["pbrMetallicRoughness"];
            serde_json::json!({
                "name": m["name"], "baseColor": pbr["baseColorFactor"], "metallic": pbr["metallicFactor"], "roughness": pbr["roughnessFactor"],
                "baseColorTexture": pbr["baseColorTexture"]["index"], "normalTexture": m["normalTexture"]["index"],
                "emissive": m["emissiveFactor"], "alphaMode": m["alphaMode"].as_str().unwrap_or("OPAQUE"), "doubleSided": m["doubleSided"].as_bool().unwrap_or(false),
                "extensions": m["extensions"].as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default(),
            })
        })
        .collect();
    let images = json["images"].as_array().cloned().unwrap_or_default();
    let textures = json["textures"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| {
            let src = t["source"].as_u64().or(t["extensions"]["KHR_texture_basisu"]["source"].as_u64()).or(t["extensions"]["EXT_texture_webp"]["source"].as_u64());
            let img = src.and_then(|s| images.get(s as usize));
            let (w, h) = img.and_then(|i| image_size(i, &json, bin.as_deref(), project_dir, base)).unzip();
            serde_json::json!({ "source": src, "uri": img.and_then(|i| i["uri"].as_str().filter(|u| !u.starts_with("data:"))), "mimeType": img.and_then(|i| i["mimeType"].as_str()), "width": w, "height": h })
        })
        .collect::<Vec<_>>();
    for t in &textures {
        if let (Some(w), Some(h)) = (t["width"].as_u64(), t["height"].as_u64())
            && (w > 4096 || h > 4096)
        {
            warnings.push(Diag { code: "W_TEXTURE_SIZE", message: format!("texture {w}x{h} exceeds 4096 (memory, upload time)") });
        }
    }
    let semantic_ids = ids.keys().cloned().collect();
    Ok(Report {
        file: rel.to_string(),
        container,
        bytes: bytes.len() as u64,
        generator: json["asset"]["generator"].as_str().map(String::from),
        asset_hash: hasher.finalize().to_hex().to_string(),
        dependencies: deps,
        extensions_used: used,
        extensions_required: required,
        scene_roots,
        nodes,
        meshes: meshes.len(),
        triangles,
        materials,
        textures,
        clips,
        cameras: json["cameras"].as_array().map_or(0, Vec::len),
        lights: json["extensions"]["KHR_lights_punctual"]["lights"].as_array().map_or(0, Vec::len),
        bbox,
        semantic_ids,
        errors,
        warnings,
    })
}

/// PNG/JPEG dimensions from header bytes (embedded bufferView or external file).
fn image_size(img: &Value, json: &Value, bin: Option<&[u8]>, dir: &Path, base: &Path) -> Option<(u64, u64)> {
    let bytes: Vec<u8> = if let Some(bv) = img["bufferView"].as_u64() {
        let v = &json["bufferViews"][bv as usize];
        let off = v["byteOffset"].as_u64().unwrap_or(0) as usize;
        let len = v["byteLength"].as_u64()? as usize;
        bin?.get(off..off + len.min(65536))?.to_vec()
    } else {
        let u = img["uri"].as_str().filter(|u| !u.starts_with("data:"))?;
        let mut f = std::fs::File::open(dir.join(base).join(percent_decode(u))).ok()?;
        let mut b = vec![0; 65536];
        let n = std::io::Read::read(&mut f, &mut b).ok()?;
        b.truncate(n);
        b
    };
    if bytes.len() > 24 && bytes.starts_with(b"\x89PNG") {
        return Some((
            u32::from_be_bytes(bytes[16..20].try_into().ok()?) as u64,
            u32::from_be_bytes(bytes[20..24].try_into().ok()?) as u64,
        ));
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let mut i = 2;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = bytes[i + 1];
            let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
            if (0xC0..=0xCF).contains(&marker) && marker != 0xC4 && marker != 0xC8 && marker != 0xCC {
                let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u64;
                let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u64;
                return Some((w, h));
            }
            i += 2 + len;
        }
    }
    None
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    /// Build a GLB from a JSON value and a BIN chunk (test helper, also used by compile tests).
    pub fn glb(j: &Value, bin: &[u8]) -> Vec<u8> {
        let mut js = serde_json::to_vec(j).unwrap();
        while !js.len().is_multiple_of(4) {
            js.push(b' ');
        }
        let mut b = bin.to_vec();
        while !b.len().is_multiple_of(4) {
            b.push(0);
        }
        let total = 12 + 8 + js.len() + if b.is_empty() { 0 } else { 8 + b.len() };
        let mut o = Vec::new();
        o.extend_from_slice(b"glTF");
        o.extend_from_slice(&2u32.to_le_bytes());
        o.extend_from_slice(&(total as u32).to_le_bytes());
        o.extend_from_slice(&(js.len() as u32).to_le_bytes());
        o.extend_from_slice(b"JSON");
        o.extend_from_slice(&js);
        if !b.is_empty() {
            o.extend_from_slice(&(b.len() as u32).to_le_bytes());
            o.extend_from_slice(b"BIN\0");
            o.extend_from_slice(&b);
        }
        o
    }

    fn sample() -> Value {
        json!({
            "asset": {"version": "2.0", "generator": "test"},
            "scene": 0, "scenes": [{"nodes": [0]}],
            "nodes": [
                {"name": "body", "children": [1], "translation": [1, 0, 0], "mesh": 0},
                {"name": "lid", "translation": [0, 2, 0], "scale": [2, 2, 2], "mesh": 0, "extras": {"mosioId": "box/lid"}},
                {"mesh": 0}
            ],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
            "accessors": [
                {"count": 8, "type": "VEC3", "componentType": 5126, "min": [-1, -1, -1], "max": [1, 1, 1]},
                {"count": 36, "type": "SCALAR", "componentType": 5123},
                {"count": 3, "type": "SCALAR", "componentType": 5126, "min": [0], "max": [2.5]}
            ],
            "animations": [{"name": "open", "samplers": [{"input": 2, "output": 0}], "channels": [{"sampler": 0, "target": {"node": 1, "path": "translation"}}]}],
            "buffers": [{"byteLength": 4}, {"uri": "tex/missing.bin", "byteLength": 4}],
            "extensionsUsed": ["KHR_draco_mesh_compression", "EXT_foo"],
            "extensionsRequired": ["EXT_foo"]
        })
    }

    #[test]
    fn glb_round_trip_and_analysis() {
        let dir = std::env::temp_dir().join(format!("mosio-gltf-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("assets/m.glb"), glb(&sample(), &[1, 2, 3, 4])).unwrap();
        let r = analyse(&dir, "assets/m.glb", "prod").unwrap();
        assert_eq!(r.container, "glb");
        assert_eq!(r.dependencies, vec!["assets/tex/missing.bin"]);
        assert!(r.errors.iter().any(|e| e.code == "E_ASSET_MISSING"));
        assert!(r.errors.iter().any(|e| e.code == "E_GLTF_EXTENSION_UNSUPPORTED"));
        assert!(r.warnings.iter().any(|e| e.code == "W_GLTF_NO_NAMES"));
        assert_eq!(r.semantic_ids, vec!["box/lid", "prod/body"]);
        // lid: world = T(1,0,0) * T(0,2,0) S(2) -> box [-1,0,-2]..[3,4,2]
        assert_eq!(r.nodes[1].bbox, Some([[-1.0, 0.0, -2.0], [3.0, 4.0, 2.0]]));
        // body subtree contains its own box [0,-1,-1]..[2,1,1] and the lid
        assert_eq!(r.nodes[0].bbox_tree, Some([[-1.0, -1.0, -2.0], [3.0, 4.0, 2.0]]));
        assert_eq!(r.clips[0].duration_s, 2.5);
        assert_eq!(r.clips[0].targets, vec!["box/lid"]);
        assert_eq!(r.triangles, 12); // per mesh (36 indices), not per instance
        // identity changes when a dependency appears
        let h1 = r.asset_hash;
        std::fs::create_dir_all(dir.join("assets/tex")).unwrap();
        std::fs::write(dir.join("assets/tex/missing.bin"), b"abcd").unwrap();
        let r2 = analyse(&dir, "assets/m.glb", "prod").unwrap();
        assert_ne!(h1, r2.asset_hash);
        assert!(!r2.errors.iter().any(|e| e.code == "E_ASSET_MISSING"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn truncated_glb_is_a_parse_error() {
        let b = glb(&sample(), &[1, 2, 3, 4]);
        let e = parse_container(&b[..b.len() - 10]).unwrap_err();
        assert!(format!("{e:#}").contains("E_GLTF_PARSE"));
    }
}
