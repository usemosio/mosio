use super::*;

/// A JSON Schema subset validator (the keywords schemas/mosio.project-1.schema.json uses); `Err` names the path.
fn validate(schema: &serde_json::Value, root: &serde_json::Value, v: &serde_json::Value, at: &str) -> Result<(), String> {
    use serde_json::Value as V;
    if let Some(r) = schema.get("$ref").and_then(V::as_str) {
        let name = r.strip_prefix("#/$defs/").unwrap();
        return validate(&root["$defs"][name], root, v, at);
    }
    let fail = |why: String| Err(format!("{at}: {why}"));
    if let Some(c) = schema.get("const")
        && c != v
    {
        return fail(format!("{v} is not {c}"));
    }
    if let Some(e) = schema.get("enum").and_then(V::as_array)
        && !e.contains(v)
    {
        return fail(format!("{v} is not one of {e:?}"));
    }
    if let Some(alts) = schema.get("oneOf").and_then(V::as_array) {
        let n = alts.iter().filter(|s| validate(s, root, v, at).is_ok()).count();
        if n != 1 {
            return fail(format!("{v} matches {n} alternatives"));
        }
    }
    if let Some(t) = schema.get("type").and_then(V::as_str) {
        let ok = match t {
            "object" => v.is_object(),
            "array" => v.is_array(),
            "string" => v.is_string(),
            "integer" => v.is_i64() || v.is_u64(),
            "number" => v.is_number(),
            "boolean" => v.is_boolean(),
            _ => true,
        };
        if !ok {
            return fail(format!("{v} is not {t}"));
        }
    }
    if let (Some(x), Some(m)) = (v.as_f64(), schema.get("minimum").and_then(V::as_f64))
        && x < m
    {
        return fail(format!("{x} < {m}"));
    }
    if let (Some(x), Some(m)) = (v.as_f64(), schema.get("maximum").and_then(V::as_f64))
        && x > m
    {
        return fail(format!("{x} > {m}"));
    }
    if let (Some(t), Some(pat)) = (v.as_str(), schema.get("pattern").and_then(V::as_str))
        && !regex::Regex::new(pat).unwrap().is_match(t)
    {
        return fail(format!("{t:?} does not match {pat}"));
    }
    if let Some(o) = v.as_object() {
        for r in schema.get("required").and_then(V::as_array).into_iter().flatten() {
            if !o.contains_key(r.as_str().unwrap()) {
                return fail(format!("missing {r}"));
            }
        }
        let props = schema.get("properties").and_then(V::as_object);
        for (k, x) in o {
            if let Some(pat) = schema["propertyNames"]["pattern"].as_str()
                && !regex::Regex::new(pat).unwrap().is_match(k)
            {
                return fail(format!("key {k:?} does not match {pat}"));
            }
            match props.and_then(|p| p.get(k)) {
                Some(ps) => validate(ps, root, x, &format!("{at}/{k}"))?,
                None => match schema.get("additionalProperties") {
                    Some(V::Bool(false)) => return fail(format!("unknown key {k}")),
                    Some(ap @ V::Object(_)) => validate(ap, root, x, &format!("{at}/{k}"))?,
                    _ => {}
                },
            }
        }
    }
    if let (Some(a), Some(items)) = (v.as_array(), schema.get("items")) {
        for (i, x) in a.iter().enumerate() {
            validate(items, root, x, &format!("{at}/{i}"))?;
        }
    }
    Ok(())
}

/// The field names serde reads for a struct (all of them, also those skipped when empty on write).
fn serde_fields<T: for<'de> Deserialize<'de>>() -> BTreeSet<String> {
    #[derive(Debug)]
    struct Found(Vec<&'static str>);
    impl std::fmt::Display for Found {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "{:?}", self.0)
        }
    }
    impl std::error::Error for Found {}
    impl serde::de::Error for Found {
        fn custom<M: std::fmt::Display>(_: M) -> Found {
            Found(Vec::new())
        }
    }
    struct Probe;
    impl<'de> serde::Deserializer<'de> for Probe {
        type Error = Found;
        fn deserialize_any<V: serde::de::Visitor<'de>>(self, _: V) -> Result<V::Value, Found> {
            Err(Found(Vec::new()))
        }
        fn deserialize_struct<V: serde::de::Visitor<'de>>(
            self,
            _: &'static str,
            fields: &'static [&'static str],
            _: V,
        ) -> Result<V::Value, Found> {
            Err(Found(fields.to_vec()))
        }
        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf option unit unit_struct
            newtype_struct seq tuple tuple_struct map enum identifier ignored_any
        }
    }
    match T::deserialize(Probe) {
        Err(Found(f)) => f.iter().map(|s| s.to_string()).collect(),
        Ok(_) => unreachable!(),
    }
}

#[test]
fn serde_and_schema_field_sets_are_equal() {
    let schema: serde_json::Value = serde_json::from_str(include_str!("../../../../../schemas/mosio.project-1.schema.json")).unwrap();
    let keys = |v: &serde_json::Value| v.as_object().unwrap().keys().cloned().collect::<BTreeSet<String>>();
    let def = |name: &str| keys(&schema["$defs"][name]["properties"]);
    assert_eq!(serde_fields::<Project>(), keys(&schema["properties"]));
    assert_eq!(serde_fields::<Project>(), TOP_LEVEL_FIELDS.iter().map(|s| s.to_string()).collect());
    assert_eq!(serde_fields::<Scene>(), def("scene"));
    assert_eq!(serde_fields::<Reads>(), def("reads"));
    assert_eq!(serde_fields::<Transition>(), def("transition"));
    assert_eq!(serde_fields::<AssetObject>(), keys(&schema["$defs"]["asset"]["oneOf"][1]["properties"]));
    assert_eq!(serde_fields::<AssetProxy>(), def("assetProxy"));
    assert_eq!(serde_fields::<Params>(), def("params"));
    assert_eq!(serde_fields::<ParamSpec>(), def("paramSpec"));
    assert_eq!(serde_fields::<TimeSpec>(), def("time"));
    assert_eq!(serde_fields::<AudioTrack>(), def("audioTrack"));
    // the output allow-lists of check() and the schema
    let set = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<BTreeSet<String>>();
    assert_eq!(set(OUTPUT_AUDIO_KEYS), def("outputAudio"));
    assert_eq!(set(LOUDNESS_KEYS), keys(&schema["$defs"]["outputAudio"]["properties"]["loudness"]["properties"]));
    assert_eq!(OUTPUT_COLOR.iter().map(|(k, _)| k.to_string()).collect::<BTreeSet<_>>(), def("outputColor"));
    for (k, v) in OUTPUT_COLOR {
        assert_eq!(schema["$defs"]["outputColor"]["properties"][k]["const"].to_string().trim_matches('"'), *v);
    }
    assert_eq!(
        schema["$defs"]["outputAudio"]["properties"]["loudness"]["properties"]["mode"]["enum"],
        serde_json::json!(["measure", "normalize"])
    );
    // one extension-key rule
    let pat = regex::Regex::new(schema["properties"]["extensions"]["propertyNames"]["pattern"].as_str().unwrap()).unwrap();
    for k in ["studio.layout", "a.b.c", "a", "a.", ".a", "a..b"] {
        let p = Project::parse(&format!(r#"{{"mosio":1,"name":"t","width":2,"height":2,"fps":30,"scenes":[],"extensions":{{"{k}":1}}}}"#))
            .unwrap();
        let engine_ok = !p.check(Path::new("."), false).errors.iter().any(|e| e.code == "E_EXTENSION_NAME");
        assert_eq!(engine_ok, pat.is_match(k), "{k}");
    }
    // a bitrate on PCM output is refused, not ignored
    let mov = Project::parse(r#"{"mosio":1,"name":"t","width":2,"height":2,"fps":30,"scenes":[],"output":{"default":{"codec":"prores_ks","audio":{"bitrate_kbps":192}}}}"#).unwrap();
    assert!(mov.check(Path::new("."), false).errors.iter().any(|e| e.code == "E_AUDIO_UNSUPPORTED"));
}

#[test]
fn json_schema_parity() {
    let schema: serde_json::Value = serde_json::from_str(include_str!("../../../../../schemas/mosio.project-1.schema.json")).unwrap();
    let keys = |v: &serde_json::Value| v.as_object().unwrap().keys().cloned().collect::<BTreeSet<String>>();
    let def = |name: &str| keys(&schema["$defs"][name]["properties"]);
    // top level: the schema and the engine know the same fields
    assert_eq!(keys(&schema["properties"]), TOP_LEVEL_FIELDS.iter().map(|s| s.to_string()).collect());
    // format-1 structures: every serde field is in the schema and the reverse (maximal instances)
    let full = r##"{"mosio":1,"name":"t","width":2,"height":2,"fps":{"num":30000,"den":1001},"time":{"mode":"cfr","audio_rate":48000},
        "assets":[{"path":"a.png","sha256":"0000000000000000000000000000000000000000000000000000000000000000","role":"logo","proxy":{"path":"a.s.png","sha256":"0000000000000000000000000000000000000000000000000000000000000000"}}],
        "scenes":[{"id":"a","src":"a.html","frames":3,"replay":"canonical","reads":{"params":["p"],"files":["a.png"]},"primary":true,"seek":"direct"},{"id":"b","src":"b.html","frames":3}],
        "transitions":[{"from":"a","to":"b","kind":"mosio.crossfade","frames":1,"params":{"x":1},"easing":"linear"}],
        "audio":[{"id":"m","src":"m.wav","start_frame":1,"gain_db":-3}],
        "output":{"default":{"codec":"h264","audio":{"codec":"aac","bitrate_kbps":192,"sample_rate":48000,"channels":2,"loudness":{"standard":"ebu-r128","mode":"normalize","target_lufs":-14,"true_peak_dbtp":-1,"lra_max":11}},"color":{"primaries":"bt709","transfer":"bt709","range":"tv","bit_depth":8}}},
        "replay":"canonical","requires":["engine>=1","videos>=1"],"extensions":{"studio.layout":{}},
        "videos":{"primary":{"id":"wide","name":"16:9"},"default":"wide","more":[{"id":"tall","name":"9:16","width":2,"height":4,"fps":24,"background":"#000000",
            "scenes":[{"scene":"a","frames":2}],"transitions":[{"from":"a","to":"b","kind":"crossfade","frames":1}],"audio":[{"id":"m","src":"m.wav"}],
            "params":{"values":{"p":1}},"output":{"default":{"codec":"h264"}},"extensions":{"studio.layout":{}}}]},
        "params":{"schema":{"p":{"type":"number","default":1,"description":"d","min":0,"max":2,"step":1,"options":["x"]}},"values":{"p":2}}}"##;
    let p = Project::parse(full).unwrap();
    let v = serde_json::to_value(&p).unwrap();
    assert_eq!(keys(&v["scenes"][0]), def("scene"));
    assert_eq!(keys(&v["scenes"][0]["reads"]), def("reads"));
    assert_eq!(keys(&v["transitions"][0]), def("transition"));
    assert_eq!(keys(&v["assets"][0]), keys(&schema["$defs"]["asset"]["oneOf"][1]["properties"]));
    assert_eq!(keys(&v["assets"][0]["proxy"]), def("assetProxy"));
    assert_eq!(keys(&v["params"]), def("params"));
    assert_eq!(keys(&v["params"]["schema"]["p"]), def("paramSpec"));
    assert_eq!(keys(&v["time"]), def("time"));
    assert_eq!(keys(&v["audio"][0]), def("audioTrack"));
    assert_eq!(serde_fields::<Video>(), def("video"));
    assert_eq!(keys(&v["videos"]), def("videos"));
    assert_eq!(keys(&v["videos"]["primary"]), keys(&schema["$defs"]["videos"]["properties"]["primary"]["properties"]));
    assert_eq!(keys(&v["videos"]["more"][0]), def("video"));
    assert_eq!(keys(&v["videos"]["more"][0]["scenes"][0]), keys(&schema["$defs"]["video"]["properties"]["scenes"]["items"]["properties"]));
    assert_eq!(keys(&v["videos"]["more"][0]["params"]), keys(&schema["$defs"]["video"]["properties"]["params"]["properties"]));
    let types: Vec<&str> =
        schema["$defs"]["paramSpec"]["properties"]["type"]["enum"].as_array().unwrap().iter().map(|t| t.as_str().unwrap()).collect();
    assert_eq!(types, PARAM_TYPES);
    // what the engine writes validates, and so does what an author wrote
    validate(&schema, &schema, &v, "").unwrap();
    validate(&schema, &schema, &serde_json::from_str(full).unwrap(), "").unwrap();
    // every shipped project that checks clean validates, as written and migrated to format 1
    let repo = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut n = 0;
    for top in ["fixtures", "showcase", "tests"] {
        for dir in find_projects(&repo.join(top)).unwrap() {
            let text = std::fs::read_to_string(dir.join("mosio.json")).unwrap();
            let Ok(proj) = Project::parse(&text) else { continue };
            if !proj.check(&dir, false).errors.is_empty() {
                continue; // fault fixtures
            }
            for t in [Some(text.clone()), migrate_text(&text).unwrap()].into_iter().flatten() {
                let raw: serde_json::Value = serde_json::from_str(&t).unwrap();
                validate(&schema, &schema, &raw, "").unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
                validate(&schema, &schema, &serde_json::to_value(Project::parse(&t).unwrap()).unwrap(), "")
                    .unwrap_or_else(|e| panic!("{} (written back): {e}", dir.display()));
            }
            n += 1;
        }
    }
    assert!(n >= 25, "only {n} projects validated");
    // and the schema refuses what the engine refuses
    for bad in [r#"{"fps":29.97}"#, r#"{"replay":"sometimes"}"#, r#"{"assets":[{"path":"a","x":1}]}"#] {
        let mut doc: serde_json::Value = serde_json::from_str(full).unwrap();
        for (k, x) in serde_json::from_str::<serde_json::Value>(bad).unwrap().as_object().unwrap() {
            doc[k] = x.clone();
        }
        assert!(validate(&schema, &schema, &doc, "").is_err(), "{bad}");
    }
}

#[test]
fn unknown_fields_are_rejected() {
    let r: Result<Project, _> = serde_json::from_str(r#"{"mosio":0,"name":"t","width":2,"height":2,"fps":30,"scenes":[],"fsp":3}"#);
    assert!(r.is_err());
}
