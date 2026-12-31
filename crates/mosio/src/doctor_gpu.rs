//! The graphics card checks of `mosio doctor`. Chromium and mnext choose their card separately, so each has its own
//! line, and each says whose it is.

use crate::gpu_pick::Selection;
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

/// Status and detail of a check.
type Line = (&'static str, String);

/// mnext starts, opens ANGLE and lists the cards. On Linux it tests the card first, for up to 5 seconds.
const LIMIT: Duration = Duration::from_secs(10);

/// `gpu.adapter`: the card Chromium's WebGL GPU profile would use.
pub(crate) fn chromium(s: &Selection) -> Line {
    let renderer = s.renderer.as_deref().unwrap_or("unknown");
    let what = match (&s.adapter, &s.warning) {
        (Some(a), None) => format!("{} ({} flags; WebGL renderer {renderer})", a.name, s.flag_set),
        (_, Some(w)) => format!("{w} (WebGL renderer {renderer})"),
        (None, None) => "no adapter chosen".into(),
    };
    let ok = s.warning.is_none() && s.adapter.is_some();
    (if ok { "ok" } else { "info" }, format!("Chromium with \"renderer\": {{ \"webgl\": \"gpu\" }}: {what}; for mnext see mnext.webgl"))
}

/// `mnext.webgl`: what mnext draws WebGL with. Never a failure: Chromium renders without mnext.
pub(crate) fn mnext() -> Line {
    match crate::cli::find_mnext() {
        Some(bin) => probe(&bin, LIMIT),
        None => ("info", "mnext is not installed; Chromium renders".into()),
    }
}

fn probe(bin: &Path, limit: Duration) -> Line {
    match crate::cli::mnext_gl_info(bin, limit) {
        Ok(v) => describe(&v),
        Err(why) => ("info", format!("not known: {why}")),
    }
}

fn describe(v: &Value) -> Line {
    let webgl = v["webgl"].as_str().unwrap_or("none");
    if webgl == "none" {
        return ("info", format!("mnext cannot draw WebGL: {}", v["error"].as_str().unwrap_or("no reason given")));
    }
    let mut detail = format!("mnext draws WebGL with {} ({webgl})", v["renderer"].as_str().unwrap_or("an unnamed renderer"));
    let cards: Vec<String> = v["adapters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| Some(format!("{}{}", a["name"].as_str()?, if a["chosen"] == true { " (chosen)" } else { "" })))
        .collect();
    if cards.len() > 1 {
        detail += &format!("; cards: {}; MNEXT_GL_ADAPTER chooses another", cards.join(", "));
    }
    // (Linux) why it is not a graphics card
    if v["probe"]["card"] == false
        && let Some(why) = v["probe"]["what"].as_str()
    {
        detail += &format!("; {why}");
    }
    ("ok", detail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_line_names_the_renderer_and_every_card_when_there_is_a_choice() {
        let two = json!({ "webgl": "gpu", "renderer": "ANGLE (Intel)", "adapters": [{ "name": "Iris Xe", "chosen": true }, { "name": "RTX 3060", "chosen": false }] });
        let want = "mnext draws WebGL with ANGLE (Intel) (gpu); cards: Iris Xe (chosen), RTX 3060; MNEXT_GL_ADAPTER chooses another";
        assert_eq!(describe(&two), ("ok", want.into()));
        let one = json!({ "webgl": "swiftshader", "renderer": "SwiftShader", "adapters": [] });
        assert_eq!(describe(&one), ("ok", "mnext draws WebGL with SwiftShader (swiftshader)".into()));
        let why = "NVIDIA card found, but no Vulkan driver file (ICD)";
        let probe = json!({ "card": false, "case": "no-icd", "what": why, "ms": 40.0 });
        let linux = json!({ "webgl": "swiftshader", "renderer": "SwiftShader", "adapters": [], "probe": probe });
        assert_eq!(describe(&linux), ("ok", format!("mnext draws WebGL with SwiftShader (swiftshader); {why}")));
        let card =
            json!({ "webgl": "gpu", "renderer": "ANGLE (NVIDIA)", "adapters": [], "probe": { "card": true, "what": "ANGLE (NVIDIA)" } });
        assert_eq!(describe(&card), ("ok", "mnext draws WebGL with ANGLE (NVIDIA) (gpu)".into()));
        assert_eq!(describe(&json!({ "webgl": "none", "error": "no ANGLE" })), ("info", "mnext cannot draw WebGL: no ANGLE".into()));
    }

    #[test]
    fn chromiums_line_says_it_is_chromiums() {
        let s = Selection {
            preference: "auto".into(),
            adapter: None,
            flag_set: "default".into(),
            flags: vec![],
            renderer: Some("ANGLE (Intel)".into()),
            tried: vec![],
            adapters: vec![],
            warning: None,
            note: None,
        };
        let (status, detail) = chromium(&s);
        assert_eq!(status, "info");
        assert!(detail.starts_with("Chromium with ") && detail.contains("mnext.webgl"), "{detail}");
    }

    #[cfg(unix)]
    #[test]
    fn an_mnext_that_does_not_answer_is_information() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let bin = d.path().join("mnext");
        let ask = |body: &str, limit| {
            std::fs::write(&bin, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            probe(&bin, limit)
        };
        let ok = ask(r#"[ "$*" = gl-info ] || exit 9; echo loading; echo '{"webgl": "gpu", "renderer": "Iris"}'"#, LIMIT);
        assert_eq!(ok, ("ok", "mnext draws WebGL with Iris (gpu)".into()));
        for (body, limit, why) in [
            ("exit 101", LIMIT, "stopped with"),
            ("echo hello", LIMIT, "gave no answer"),
            ("sleep 30", Duration::from_millis(200), "did not finish"),
        ] {
            let (status, detail) = ask(body, limit);
            assert!(status == "info" && detail.contains(why), "{body}: {status} {detail}");
        }
        assert_eq!(probe(&d.path().join("gone"), LIMIT).0, "info");
    }
}
