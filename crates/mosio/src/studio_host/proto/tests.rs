//! Golden tests: every case in `testdata/proto/*.json` (made by `scripts/gen-proto-goldens.mjs` from the TypeScript
//! functions) must come out of the Rust port equal as `serde_json::Value`.

use super::host::*;
use super::*;
use serde_json::{Value, json};

macro_rules! golden {
    ($name:literal) => {{
        let s = include_str!(concat!("../testdata/proto/", $name, ".json"));
        serde_json::from_str::<Vec<Value>>(s).expect("golden json")
    }};
}

/// the expected output of a case: Ok(out) (missing = null) or Err(message)
fn expect(c: &Value) -> Result<Value, String> {
    match c.get("err") {
        Some(e) => Err(e.as_str().unwrap().to_string()),
        None => Ok(c.get("out").cloned().unwrap_or(Value::Null)),
    }
}

/// compare a result with the golden; a TypeScript runtime error (not an `E_...` code) only has to be an error
fn check(c: &Value, got: Result<Value, ProtoError>) {
    let ctx = format!("{} {}", c["fn"], c["args"]);
    match (expect(c), got) {
        (Ok(want), Ok(got)) => assert_eq!(got, want, "{ctx}"),
        (Err(want), Err(got)) => {
            if want.starts_with("E_") {
                assert_eq!(got.to_string(), want, "{ctx}");
            }
        }
        (want, got) => panic!("{ctx}: want {want:?}, got {got:?}"),
    }
}

fn a(c: &Value, i: usize) -> &Value {
    &c["args"][i]
}

#[test]
fn normalize_and_small_helpers() {
    for c in golden!("normalize") {
        match c["fn"].as_str().unwrap() {
            "normalizeManifest" => check(&c, normalize_manifest(a(&c, 0))),
            "assetPath" => check(&c, Ok(asset_path(a(&c, 0)).map(Value::from).unwrap_or(Value::Null))),
            "assetKind" => check(&c, Ok(json!(asset_kind(a(&c, 0).as_str().unwrap())))),
            "videoRate" => check(&c, Ok(video_rate(a(&c, 0)))),
            f => panic!("{f}"),
        }
    }
}

fn snapshot_of(norm: &Value, o: &Value) -> R<Value> {
    let suffix = o.get("assetUrlSuffix").and_then(Value::as_str).map(str::to_string);
    let f = move |p: &str| suffix.as_ref().filter(|s| p.ends_with(s.as_str())).map(|_| format!("http://h/{p}"));
    let opts = SnapshotOptions {
        project_id: o["projectId"].as_str().unwrap(),
        revision_id: o["revisionId"].as_str(),
        dirty: o.get("dirty").and_then(Value::as_bool),
        seq: o.get("seq").and_then(Value::as_u64).unwrap_or(0),
        asset_url: if o.get("assetUrlSuffix").is_some() { Some(&f) } else { None },
    };
    snapshot_from_manifest(norm, &opts)
}

#[test]
fn snapshot_and_timeline() {
    let cases = golden!("snapshot");
    assert!(cases.len() > 100);
    for c in cases {
        match c["fn"].as_str().unwrap() {
            "snapshotFromManifest" => check(&c, snapshot_of(a(&c, 0), a(&c, 1))),
            "deriveTimeline" => check(&c, Ok(derive_timeline(a(&c, 0)))),
            f => panic!("{f}"),
        }
    }
}

#[test]
fn revisions_changesets_findings() {
    for c in golden!("revisions") {
        check(&c, Ok(revisions_from_core_log(a(&c, 0), a(&c, 1).as_str())));
    }
    for c in golden!("changeset") {
        let reads: Option<Vec<(String, Vec<String>)>> = c["args"].get(2).map(|r| {
            r.as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect()))
                .collect()
        });
        check(&c, Ok(change_set_from_core_diff(a(&c, 0), a(&c, 1), reads.as_deref())));
    }
    for c in golden!("findings") {
        match c["fn"].as_str().unwrap() {
            "findingFromCore" => check(&c, Ok(finding_from_core(a(&c, 0)))),
            "boxFromCore" => check(&c, box_from_core(a(&c, 0))),
            f => panic!("{f}"),
        }
    }
}

#[test]
fn errors_and_registry() {
    for c in golden!("errors") {
        let want = expect(&c).unwrap();
        let got = match c["fn"].as_str().unwrap() {
            "MosioError.toJSON" => {
                let o = &c["args"][2];
                mosio_error(
                    a(&c, 0).as_str().unwrap(),
                    a(&c, 1).as_str().unwrap(),
                    o["fix"].as_str(),
                    o["retryable"].as_bool().unwrap_or(false),
                    o.get("details").cloned(),
                )
            }
            "MosioError.from(object)" => error_from_value(a(&c, 0)),
            "MosioError.from(message)" => error_from_message(a(&c, 0).as_str().unwrap()),
            "isRetryable" => json!(is_retryable(a(&c, 0).as_str().unwrap())),
            "protocolVersion" => json!({"v": PROTOCOL_VERSION, "min": PROTOCOL_MIN_VERSION}),
            "negotiate" => {
                let g = |i: usize, k: &str| a(&c, i)[k].as_u64().unwrap() as u32;
                json!(negotiate(g(0, "min"), g(0, "max"), g(1, "min"), g(1, "max")))
            }
            f => panic!("{f}"),
        };
        assert_eq!(got, want, "{}", c["args"]);
    }
    // rpc_error_json = toJSON of the same fields
    let e = super::super::iface::RpcError {
        code: "E_BUSY".into(),
        message: "busy".into(),
        retryable: true,
        fix: Some("wait".into()),
        details: Some(json!({"a": 1})),
    };
    assert_eq!(rpc_error_json(&e), json!({"code": "E_BUSY", "message": "busy", "fix": "wait", "retryable": true, "details": {"a": 1}}));

    for c in golden!("methods") {
        match c["fn"].as_str().unwrap() {
            "METHODS" => {
                let rows: Vec<Value> = METHODS
                    .iter()
                    .map(|m| {
                        let f = match m.feature {
                            FeatureRule::None => Value::Null,
                            FeatureRule::Fixed(f) => json!(f),
                            FeatureRule::By(by, map) => json!({"by": by, "map": map.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<serde_json::Map<_, _>>()}),
                        };
                        json!({"name": m.name, "mutating": m.mutating, "cancellable": m.cancellable, "feature": f})
                    })
                    .collect();
                assert_eq!(Value::Array(rows), c["out"]);
            }
            "featureOf" => {
                let got = feature_of(a(&c, 0).as_str().unwrap(), a(&c, 1));
                // (TypeScript returns a function for inherited names like "toString": serialised away)
                assert_eq!(
                    got.map(Value::from).unwrap_or(Value::Null),
                    c.get("out").cloned().unwrap_or(Value::Null),
                    "{} {}",
                    c["args"][0],
                    c["args"][1]
                );
            }
            "FEATURES" => assert_eq!(json!(methods::FEATURES), c["out"]),
            f => panic!("{f}"),
        }
    }
}

#[test]
fn files_merge_hostapi() {
    for c in golden!("files") {
        let want = c.get("out").cloned().unwrap_or(Value::Null);
        let got = match c["fn"].as_str().unwrap() {
            "pathProblem" => json!(path_problem(a(&c, 0).as_str().unwrap())),
            "ignoredByCore" => json!(ignored_by_core(a(&c, 0).as_str().unwrap())),
            "fileRole" => {
                let l = |i: usize| a(&c, i).as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect::<Vec<_>>();
                json!(file_role(a(&c, 0).as_str().unwrap(), &l(1), &l(2)))
            }
            "consts" => {
                json!({"PARAMS_FILE": PARAMS_FILE, "FILE_MAX_BYTES": FILE_MAX_BYTES, "EDITABLE_EXTENSIONS": EDITABLE_EXTENSIONS, "EDITABLE_DIRS": EDITABLE_DIRS})
            }
            f => panic!("{f}"),
        };
        assert_eq!(got, want, "{} {}", c["fn"], c["args"]);
    }
    for c in golden!("merge") {
        let want = c.get("out").cloned().unwrap_or(Value::Null);
        let got = match c["fn"].as_str().unwrap() {
            "MERGE_TARGET_RE" => json!(is_merge_target(a(&c, 0).as_str().unwrap())),
            "checkResolution" => json!(check_resolution(a(&c, 0))),
            "resolveArg" => json!(resolve_arg(a(&c, 0).as_str().unwrap(), a(&c, 1))),
            "consts" => json!({"MAX_RESOLUTIONS": MAX_RESOLUTIONS, "MAX_RESOLUTION_JSON": MAX_RESOLUTION_JSON}),
            f => panic!("{f}"),
        };
        assert_eq!(got, want, "{} {}", c["fn"], c["args"]);
    }
    for c in golden!("hostapi") {
        let want = c.get("out").cloned().unwrap_or(Value::Null);
        let got = match c["fn"].as_str().unwrap() {
            "PROJECT_NAME_RE" => json!(is_project_name(a(&c, 0).as_str().unwrap())),
            "PRESET_RE" => json!(is_preset(a(&c, 0).as_str().unwrap())),
            "validAgentHostUrl" => json!(valid_agent_host_url(a(&c, 0).as_str().unwrap())),
            "consts" => {
                let sizes: serde_json::Map<String, Value> = RATIOS
                    .iter()
                    .map(|r| {
                        let (w, h) = blank_size(r).unwrap();
                        (r.to_string(), json!({"width": w, "height": h}))
                    })
                    .collect();
                json!({"DEFAULT_SETTINGS": default_settings(), "RATIOS": RATIOS, "BLANK_SIZES": sizes, "BLANK_FPS": BLANK_FPS,
                    "BLANK_DURATION": {"min": BLANK_DURATION_MIN, "default": BLANK_DURATION_DEFAULT, "max": BLANK_DURATION_MAX}})
            }
            f => panic!("{f}"),
        };
        assert_eq!(got, want, "{} {}", c["fn"], c["args"]);
    }
}

#[test]
fn focus_and_agents() {
    use super::focus::*;
    for c in golden!("focus") {
        match c["fn"].as_str().unwrap() {
            "FocusUpdate" => {
                let want = &c["out"];
                match validate_focus_update(a(&c, 0)) {
                    Ok(d) => {
                        assert_eq!(want["ok"], true, "{}", c["args"]);
                        assert_eq!(&d, &want["data"], "{}", c["args"]);
                    }
                    Err(e) => {
                        assert_eq!(want["ok"], false, "{e}: {}", c["args"]);
                        let path = e.split(": ").next().unwrap();
                        let wp = want["path"].as_str().unwrap();
                        assert_eq!(path, if wp.is_empty() { "body" } else { wp }, "{}", c["args"]);
                    }
                }
            }
            "focusConsts" => assert_eq!(
                json!({"FOCUS_SCHEMA": FOCUS_SCHEMA, "FOCUS_MAX_BYTES": FOCUS_MAX_BYTES, "FOCUS_STALE_AFTER_S": FOCUS_STALE_AFTER_S, "FOCUS_DEBOUNCE_MS": FOCUS_DEBOUNCE_MS, "AGENT_SCHEMA": AGENT_SCHEMA, "AGENT_STALE_AFTER_S": AGENT_STALE_AFTER_S, "AGENT_POLL_MS": AGENT_POLL_MS}),
                c["out"]
            ),
            f => panic!("{f}"),
        }
    }
    for c in golden!("agent") {
        let stale = a(&c, 2).as_i64().unwrap_or(AGENT_STALE_AFTER_S);
        let got = evaluate_agents(a(&c, 0).as_array().unwrap(), a(&c, 1).as_i64().unwrap(), stale);
        assert_eq!(got, c["out"], "{}", c["args"]);
    }
    assert_eq!(iso8601_ms(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(iso8601_ms(1_781_000_123_456), "2026-06-09T10:15:23.456Z");
}
