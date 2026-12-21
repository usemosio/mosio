use super::*;

#[test]
fn text_for_a_terminal_loses_control_and_direction_characters() {
    assert_eq!(plain("a\u{1b}[2Jb\rc\nd\u{7}\u{9b}e"), "a[2Jb c de");
    assert_eq!(plain("x\u{202e}gnp.exe"), "xgnp.exe");
    assert_eq!(plain_lines("a\u{1b}[31mb\nc"), "a[31mb\nc");
    assert_eq!(plain("plain \u{e9}"), "plain \u{e9}");
    assert_eq!(lineage_line(&json!({ "item": "@x/y\u{1b}[2J", "relation": "remix" })), "remix dari @x/y[2J");
}

#[test]
fn a_path_uses_only_safe_characters() {
    for good in ["a/b.md", "kit/run-tool", "a@2x.png", "c+d,e_f.txt"] {
        assert!(safe_path(good), "{good}");
    }
    for bad in [
        "a b.md",
        "a$b",
        "a;b",
        "a|b",
        "a`b`",
        "a'b",
        "a\"b",
        "a&b",
        "a(b)",
        "a*b",
        "a?b",
        "a#b",
        "\u{e9}.md",
        "a\nb",
        "a%20b",
        ".hidden",
        "a/../b",
    ] {
        assert!(!safe_path(bad), "{bad:?}");
    }
}

#[test]
fn a_hosted_file_must_come_from_the_registrys_own_host() {
    let ns = Ns { name: "@kao".into(), template: "https://mosio.me/r/@kao/{name}.json".into(), origin: "hosted", ..Default::default() };
    let sha = "a".repeat(64);
    assert!(face_url_ok(&ns, &format!("https://mosio.me/r/@kao/blobs/{sha}")).is_ok());
    for bad in [
        format!("https://evil.example/r/@kao/blobs/{sha}"),
        format!("https://mosio.me.evil.example/r/@kao/blobs/{sha}"),
        format!("https://evil.example@mosio.me/r/@kao/blobs/{sha}"),
        format!("https://mosio.me:8443/r/@kao/blobs/{sha}"),
        format!("https://mosio.me/r/@other/blobs/{sha}"),
    ] {
        assert!(face_url_ok(&ns, &bad).is_err(), "{bad}");
    }
    assert_eq!(authority_of("https://mosio.me/r/@kao/{name}.json").as_deref(), Some("mosio.me"));
    assert_eq!(authority_of("http://mosio.me/x"), None);
    assert_eq!(authority_of("https://user@mosio.me/x"), None);
}

fn item_doc(license: Option<&str>) -> Value {
    let files = vec![
        json!({ "path": "RECIPE.md", "role": "instructions", "content": "# Look" }),
        json!({ "path": "plan.md", "role": "beats", "content": "1. open" }),
    ];
    let mut v = json!({ "name": "blueprint", "type": "mosio:recipe", "version": "1.0.0", "sha256": item_sha256(&files), "files": files });
    if let Some(l) = license {
        v["license"] = json!(l);
    }
    v
}

#[test]
fn an_item_needs_a_license_a_known_type_safe_paths_and_its_hash() {
    assert!(validate_item(&item_doc(Some("MIT")), "blueprint").is_ok());
    let e = validate_item(&item_doc(None), "blueprint").unwrap_err().to_string();
    assert!(e.starts_with("E_REGISTRY_LICENSE"), "{e}");
    assert!(validate_item(&item_doc(Some(" ")), "blueprint").unwrap_err().to_string().starts_with("E_REGISTRY_LICENSE"));
    let mut t = item_doc(Some("MIT"));
    t["type"] = json!("mosio:magic");
    assert!(validate_item(&t, "blueprint").unwrap_err().to_string().starts_with("E_REGISTRY_TYPE"));
    let mut h = item_doc(Some("MIT"));
    h["files"][0]["content"] = json!("# changed");
    assert!(validate_item(&h, "blueprint").unwrap_err().to_string().starts_with("E_REGISTRY_HASH"));
    for bad in ["../x", "/x", "a/../b", ".hidden", "a\\b", "c:x", ""] {
        let mut p = item_doc(Some("MIT"));
        p["files"][0]["path"] = json!(bad);
        assert!(validate_item(&p, "blueprint").unwrap_err().to_string().starts_with("E_REGISTRY_PATH"), "{bad}");
    }
    assert!(validate_item(&item_doc(Some("MIT")), "other").is_err());
}

#[test]
fn the_legacy_pack_is_merged_by_name_and_a_namespace_item_wins() {
    let pack = crate::registry::Pack {
        dir: PathBuf::new(),
        plugins: PathBuf::new(),
        cat: json!({ "items": [
            { "id": "glitch-text", "name": "Glitch Text", "category": "typography", "tags": ["glitch"], "description": "d" },
            { "id": "fade-card", "name": "Fade Card", "category": "ui", "tags": [], "description": "d" } ] }),
    };
    let mut cands = vec![crate::regrank::Cand { id: "@mosio/glitch-text".into(), name: "glitch-text".into(), ..Default::default() }];
    let mut metas = vec![json!({ "id": "@mosio/glitch-text", "ns": "@mosio" })];
    assert_eq!(merge_legacy(&mut cands, &mut metas, &pack), 1);
    assert_eq!(cands.len(), 2);
    assert_eq!(
        (metas[1]["id"].as_str(), metas[1]["type"].as_str(), metas[1]["legacy"].clone()),
        (Some("fade-card"), Some("mosio:scene"), json!(true))
    );
}

#[test]
fn a_project_cannot_aim_a_registry_inward_or_shadow_a_user_namespace() {
    for bad in [
        "https://127.0.0.1/",
        "https://localhost:8080/x",
        "https://[::1]/",
        "https://10.0.0.5/r",
        "https://169.254.169.254/latest",
        "https://192.168.1.1/",
        "https://2130706433/",
        "https://0x7f.1/",
        "https://user@example.com/",
        "https://x.internal/",
        "https://[::ffff:127.0.0.1]/",
    ] {
        assert!(internal_host(bad), "{bad}");
        let mut v = Vec::new();
        assert!(parse_entries(&json!({ "@a": bad }), true, &mut v).is_err(), "{bad}");
    }
    for ok in ["https://raw.githubusercontent.com/o/r/HEAD/", "https://registry.example.com:8443/x", "https://cafe.example/"] {
        assert!(!internal_host(ok), "{ok}");
    }
    // the user's own config (not a project) may name anything, and a project cannot take over its names
    let mut v = Vec::new();
    parse_entries(&json!({ "@a": "https://10.0.0.5/r/" }), false, &mut v).unwrap();
    assert!(parse_entries(&json!({ "@a": "https://evil.example/" }), true, &mut v).is_err());
    parse_entries(&json!({ "@b": "https://ok.example/" }), true, &mut v).unwrap();
    // dependency ids go through `resolve`, so a project namespace pointing inward is refused there too
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("mosio.json"), r#"{"registries":{"@evil":"https://127.0.0.1/r/"}}"#).unwrap();
    assert!(resolve("@evil/some-font", Some(dir.path())).is_err());
}

#[test]
fn urls_expand_and_ids_resolve() {
    assert_eq!(template_of("https://x/r/"), "https://x/r/{name}.json");
    // The built-in namespaces read from mosio.me/r/, a folder with registry.json and <name>.json; the env vars override.
    assert_eq!(template_of(MOSIO_DEFAULT_URL), "https://mosio.me/r/{name}.json");
    assert_eq!(template_of(GFONTS_DEFAULT_URL), "https://mosio.me/r/gfonts/{name}.json");
    assert!(MOSIO_DEFAULT_URL.starts_with("https://") && GFONTS_DEFAULT_URL.starts_with("https://"));
    assert_eq!(template_of("https://x/r/{name}.json"), "https://x/r/{name}.json");
    let (n, name) = resolve("acme/packs/neon", None).unwrap();
    assert_eq!((n.name.as_str(), name.as_str()), ("acme/packs", "neon"));
    assert!(n.template.starts_with("https://raw.githubusercontent.com/acme/packs/HEAD/"));
    for bad in ["blueprint", "@x", "@x/Bad", "a/b", "../a/b/c"] {
        assert!(resolve(bad, None).is_err(), "{bad}");
    }
}

#[test]
fn project_registries_cannot_carry_headers_and_env_is_expanded_without_leaking() {
    let mut v = Vec::new();
    let bad = json!({ "@a": { "url": "https://x/{name}.json", "headers": { "Authorization": "Bearer ${HOME}" } } });
    assert!(parse_entries(&bad, true, &mut v).unwrap_err().to_string().contains("E_REGISTRY_CONFIG"));
    assert!(parse_entries(&json!({ "@mosio": "https://x/" }), false, &mut v).is_err());
    assert!(parse_entries(&json!({ "@a": "http://x/" }), false, &mut v).is_err());
    let e = expand("Bearer ${MOSIO_TEST_SURELY_UNSET_VAR}", "@a").unwrap_err().to_string();
    assert!(e.starts_with("E_REGISTRY_ENV") && !e.contains("Bearer"), "{e}");
    parse_entries(&json!({ "@a": { "url": "https://x/", "headers": { "X-Key": "${HOME}" } } }), false, &mut v).unwrap();
    assert_eq!(v[0].headers[0].0, "X-Key");
}

#[test]
fn weights_parse_and_a_range_covers_the_weights_inside_it() {
    assert_eq!(parse_weights(&["400,700".into(), "900".into()]).unwrap(), [400, 700, 900]);
    assert!(parse_weights(&["bold".into()]).is_err() && parse_weights(&["0".into()]).is_err());
    assert!(weight_covers("100 900", 400) && weight_covers("100 900", 900) && !weight_covers("100 500", 700));
    assert!(weight_covers("400", 400) && !weight_covers("400", 700));
}

#[test]
fn a_font_block_is_replaced_not_repeated() {
    let faces = vec![("Caveat".to_string(), "c.woff2".to_string(), "400 700".to_string(), "normal".to_string())];
    let b = font_block("@mosio/font-caveat", "1.0.0", &faces);
    let once = with_font_block("body { margin: 0 }", "@mosio/font-caveat", &b);
    assert_eq!(with_font_block(&once, "@mosio/font-caveat", &b), once);
    assert_eq!(once.matches("@font-face").count(), 1);
    let other = with_font_block(&once, "@mosio/font-x", &font_block("@mosio/font-x", "1.0.0", &faces));
    assert_eq!(other.matches("@font-face").count(), 2);
    assert!(other.starts_with("body { margin: 0 }"));
}

#[test]
fn the_pin_is_recorded_once_per_recipe() {
    let m = r#"{"mosio":1,"name":"t","width":2,"height":2,"fps":30,"scenes":[{"id":"a","src":"a.html","frames":3}]}"#;
    let v = item_doc(Some("MIT"));
    let once = with_entry(m, "@mosio/blueprint", &v).unwrap();
    let twice = with_entry(&once, "@mosio/blueprint", &v).unwrap();
    let j: Value = serde_json::from_str(&twice).unwrap();
    let list = &j["extensions"]["mosio.registry"]["@recipes"];
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!((list[0]["recipe"].as_str(), list[0]["version"].as_str()), (Some("@mosio/blueprint"), Some("1.0.0")));
    assert_eq!(list[0]["sha256"], v["sha256"]);
}

fn gf_ns(strict: bool, file: bool) -> Ns {
    Ns { name: "@gfonts".into(), template: "x".into(), allow_file: file, google_fonts_only: strict, ..Default::default() }
}

#[test]
fn a_face_url_is_https_raw_github_and_for_gfonts_pinned_under_google_fonts() {
    let sha = "5026800714d07231937d92eb4cceabf06e05d74e";
    let ok = format!("https://raw.githubusercontent.com/google/fonts/{sha}/ofl/caveat/Caveat%5Bwght%5D.ttf");
    assert!(face_url_ok(&gf_ns(true, false), &ok).is_ok());
    assert!(face_url_ok(&gf_ns(false, false), "https://raw.githubusercontent.com/o/r/main/a.ttf").is_ok());
    let bad = [
        "http://raw.githubusercontent.com/google/fonts/x.ttf".to_string(),
        "https://evil.example/google/fonts/x.ttf".to_string(),
        "https://raw.githubusercontent.com.evil.example/google/fonts/x.ttf".to_string(),
        "https://raw.githubusercontent.com:8443/google/fonts/x.ttf".to_string(),
        "https://user@raw.githubusercontent.com/google/fonts/x.ttf".to_string(),
        format!("https://raw.githubusercontent.com/google/fonts/{sha}/../../../evil/x.ttf"),
        format!("https://raw.githubusercontent.com/google/fonts/{sha}/ofl/%2e%2e/x.ttf"),
        format!("https://raw.githubusercontent.com/google/fonts/{sha}/a.ttf?x=1"),
        "https://127.0.0.1/google/fonts/a.ttf".to_string(),
        "file:///etc/passwd".to_string(),
    ];
    for u in &bad {
        assert!(face_url_ok(&gf_ns(false, false), u).unwrap_err().to_string().starts_with("E_REGISTRY_FETCH"), "{u}");
    }
    // @gfonts: another repository, a branch name or a short sha is not enough
    for u in [
        "https://raw.githubusercontent.com/evil/fonts/main/a.ttf".to_string(),
        "https://raw.githubusercontent.com/google/fonts/main/ofl/a.ttf".to_string(),
        "https://raw.githubusercontent.com/google/fonts/5026800/ofl/a.ttf".to_string(),
        format!("https://raw.githubusercontent.com/google/fonts/{}/ofl/a.ttf", sha.to_uppercase()),
        format!("https://raw.githubusercontent.com/google/fonts/{sha}/"),
    ] {
        assert!(face_url_ok(&gf_ns(true, false), &u).is_err(), "{u}");
    }
    // file:// only for a namespace the owner pointed at a local copy
    assert!(face_url_ok(&gf_ns(true, true), "file:///tmp/x.ttf").is_ok());
}

#[test]
fn the_item_hash_covers_the_url_and_sha256_of_a_url_file() {
    let lic = json!({ "path": "OFL.txt", "content": "licence" });
    let face = |url: &str, sha: &str| json!({ "path": "fonts/A.ttf", "url": url, "sha256": sha, "size": 3 });
    let a = item_sha256(&[lic.clone(), face("https://raw.githubusercontent.com/google/fonts/x/A.ttf", &"a".repeat(64))]);
    // path order, not array order; and the documented byte layout
    assert_eq!(a, item_sha256(&[face("https://raw.githubusercontent.com/google/fonts/x/A.ttf", &"a".repeat(64)), lic.clone()]));
    let mut h = Sha256::new();
    h.update(b"OFL.txt\0licence\0");
    h.update(b"fonts/A.ttf\0https://raw.githubusercontent.com/google/fonts/x/A.ttf\0");
    h.update(format!("{}\0", "a".repeat(64)));
    let want: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(a, want);
    assert_ne!(a, item_sha256(&[lic.clone(), face("https://raw.githubusercontent.com/google/fonts/y/A.ttf", &"a".repeat(64))]));
    assert_ne!(a, item_sha256(&[lic, face("https://raw.githubusercontent.com/google/fonts/x/A.ttf", &"b".repeat(64))]));
}

fn serve_once(reply: Vec<u8>) -> String {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/f.ttf", l.local_addr().unwrap());
    std::thread::spawn(move || {
        if let Ok((mut c, _)) = l.accept() {
            let mut buf = [0u8; 2048];
            let _ = c.read(&mut buf);
            let _ = c.write_all(&reply);
        }
    });
    url
}

#[test]
fn a_download_refuses_redirects_errors_and_files_over_the_cap() {
    let ok = serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nabcd".to_vec());
    assert_eq!(curl_get(&ok, "=http", 100).unwrap(), b"abcd");
    let redirect =
        serve_once(b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec());
    let e = curl_get(&redirect, "=http", 100).unwrap_err().to_string();
    assert!(e.starts_with("E_REGISTRY_FETCH") && e.contains("redirects are not followed"), "{e}");
    let missing = serve_once(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec());
    assert!(curl_get(&missing, "=http", 100).unwrap_err().to_string().starts_with("E_REGISTRY_FETCH"));
    let mut big = b"HTTP/1.1 200 OK\r\nContent-Length: 64\r\nConnection: close\r\n\r\n".to_vec();
    big.extend([7u8; 64]);
    let e = curl_get(&serve_once(big), "=http", 10).unwrap_err().to_string();
    assert!(e.starts_with("E_REGISTRY_FETCH") && e.contains("larger than 10 bytes"), "{e}");
    // a chunked body that never declares its length is cut off by the cap too
    let mut chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n40\r\n".to_vec();
    chunked.extend([7u8; 64]);
    chunked.extend(b"\r\n0\r\n\r\n");
    assert!(curl_get(&serve_once(chunked), "=http", 10).is_err());
    // https only: the same server over http is refused when the protocol is =https
    assert!(curl_get(&serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".to_vec()), "=https", 10).is_err());
}

#[test]
fn family_names_match_exactly_or_closely_and_topics_do_not() {
    assert_eq!(family_closeness("Open Sans", "Open Sans"), 2);
    assert_eq!(family_closeness("open-sans", "Open Sans"), 2);
    assert_eq!(family_closeness("Lobstr", "Lobster"), 1);
    assert_eq!(family_closeness("roboto", "Roboto Mono"), 1);
    assert_eq!(family_closeness("use Caveat for the notes", "Caveat"), 1);
    assert_eq!(family_closeness("mono", "Monoton"), 0);
    assert_eq!(family_closeness("handwritten", "Handlee"), 0);
}

#[test]
fn a_name_that_resolves_to_a_non_public_address_is_refused_and_a_public_one_is_pinned() {
    use std::net::IpAddr;
    let r = |ips: &'static [&'static str]| move |_: &str, _: u16| Ok(ips.iter().map(|i| i.parse::<IpAddr>().unwrap()).collect::<Vec<_>>());
    for bad in [
        &["127.0.0.1"][..],
        &["10.1.2.3"],
        &["192.168.0.9"],
        &["172.16.0.1"],
        &["169.254.169.254"],
        &["100.64.0.1"],
        &["0.0.0.0"],
        &["::1"],
        &["fe80::1"],
        &["fd00::1"],
        &["::ffff:10.0.0.1"],
        &["93.184.216.34", "10.0.0.5"], // ANY non-public address refuses the name
        &["198.18.0.1"],
    ] {
        let e = pin_with("https://rebind.example.com/r/", &r(bad)).unwrap_err().to_string();
        assert!(e.starts_with("E_REGISTRY_CONFIG") && e.contains("resolves to"), "{bad:?}: {e}");
    }
    assert_eq!(
        pin_with("https://registry.example.com:8443/r/", &r(&["93.184.216.34", "2606:2800:220:1::1"])).unwrap(),
        ["--resolve", "registry.example.com:8443:93.184.216.34,[2606:2800:220:1::1]"]
    );
    assert_eq!(pin_with("https://registry.example.com/r/", &r(&["93.184.216.34"])).unwrap()[1], "registry.example.com:443:93.184.216.34");
    // a literal IP is checked without resolving; a literal private one is refused
    assert!(pin_with("https://93.184.216.34/r/", &|_, _| panic!("not resolved")).unwrap().is_empty());
    assert!(pin_with("https://10.0.0.1/r/", &r(&[])).is_err());
    // resolver failure and an empty answer are errors, never a fall-through to curl's own lookup
    assert!(pin_with("https://x.example.com/", &|_, _| Err(std::io::Error::other("nxdomain"))).is_err());
    assert!(pin_with("https://x.example.com/", &r(&[])).is_err());
}

#[test]
fn a_proxied_host_is_not_resolved_locally_unless_no_proxy_excludes_it() {
    let env =
        |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
    assert!(!net::proxied("registry.example.com", &env(&[])));
    assert!(net::proxied("registry.example.com", &env(&[("HTTPS_PROXY", "http://proxy:8080")])));
    assert!(!net::proxied("registry.example.com", &env(&[("https_proxy", "http://p:1"), ("NO_PROXY", ".example.com")])));
    assert!(!net::proxied("registry.example.com", &env(&[("ALL_PROXY", "http://p:1"), ("no_proxy", "*")])));
    assert!(net::proxied("registry.example.org", &env(&[("https_proxy", "http://p:1"), ("no_proxy", "example.com")])));
}

#[test]
fn a_project_namespace_is_vetted_at_fetch_time() {
    let n = |vet| Ns {
        name: "@x".into(),
        template: "https://localhost.invalid/{name}".into(),
        headers: vec![],
        allow_file: false,
        google_fonts_only: false,
        vet_dns: vet,
        ..Default::default()
    };
    assert!(n(true).vet_dns && !n(false).vet_dns);
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("mosio.json"), r#"{"registries":{"@p":"https://registry.example.com/r/"}}"#).unwrap();
    let ns = namespaces(Some(d.path())).unwrap();
    assert!(ns.iter().find(|n| n.name == "@p").unwrap().vet_dns);
    assert!(!ns.iter().find(|n| n.name == "@mosio").unwrap().vet_dns);
}
#[test]
fn a_short_name_is_tried_as_mosio_then_the_pack_then_gfonts_and_an_explicit_one_only_as_written() {
    assert_eq!(candidates("blueprint"), ["@mosio/blueprint", "blueprint"]);
    assert_eq!(candidates("font-caveat"), ["@mosio/font-caveat", "font-caveat", "@gfonts/font-caveat"]);
    assert_eq!(candidates("@mosio/font-caveat"), ["@mosio/font-caveat"]);
    assert_eq!(candidates("o/r/name"), ["o/r/name"]);
    let nf = |c: &str| anyhow::anyhow!("E_REGISTRY_NOT_FOUND: {c} could not be read");
    // the first that exists answers, later ones are not asked
    let mut seen = Vec::new();
    let (id, v) = resolve_short("font-x", &mut |c| {
        seen.push(c.to_string());
        if c == "font-x" { Ok(7) } else { Err(nf(c)) }
    })
    .unwrap();
    assert_eq!((id.as_str(), v, seen.as_slice()), ("font-x", 7, &["@mosio/font-x".to_string(), "font-x".to_string()][..]));
    // @gfonts is the last resort
    let (id, _) = resolve_short("font-x", &mut |c| if c.starts_with("@gfonts") { Ok(()) } else { Err(nf(c)) }).unwrap();
    assert_eq!(id, "@gfonts/font-x");
    // nothing found: one NOT_FOUND naming what was tried
    let e = resolve_short("zzz", &mut |c| Err::<(), _>(nf(c))).unwrap_err().to_string();
    assert!(e.starts_with("E_REGISTRY_NOT_FOUND") && e.contains("@mosio/zzz, zzz") && !e.contains("@gfonts"), "{e}");
    // any other error stops the search: a found item that cannot be added is not replaced by another
    let mut n = 0;
    let e = resolve_short("blueprint", &mut |_| {
        n += 1;
        Err::<(), _>(anyhow::anyhow!("E_REGISTRY_HASH: bad"))
    })
    .unwrap_err()
    .to_string();
    assert_eq!((n, e.starts_with("E_REGISTRY_HASH")), (1, true));
}

#[test]
fn the_project_is_the_nearest_mosio_json_at_or_above_the_directory() {
    let d = tempfile::tempdir().unwrap();
    let (outer, inner) = (d.path().join("a"), d.path().join("a/b/c"));
    std::fs::create_dir_all(&inner).unwrap();
    let e = project_from(&inner).unwrap_err().to_string();
    assert!(e.starts_with("E_REGISTRY_NOT_A_PROJECT") && e.contains("mosio init"), "{e}");
    std::fs::write(outer.join("mosio.json"), "{}").unwrap();
    assert_eq!(find_project(&inner), Some(outer.clone()));
    assert_eq!(project_from(&outer).unwrap(), outer);
    // a nearer project wins
    std::fs::write(d.path().join("a/b/mosio.json"), "{}").unwrap();
    assert_eq!(find_project(&inner), Some(d.path().join("a/b")));
}
