//! Prompt and model per revision, refusal of credentials in revision and note text, and the AGENTS.md block of
//! `mosio init`. No browser or FFmpeg needed.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

fn mosio(args: &[&str]) -> (i32, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_mosio")).args(args).output().unwrap();
    let v =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("non-JSON output ({e}): {}", String::from_utf8_lossy(&out.stdout)));
    (out.status.code().unwrap(), v)
}

fn fresh(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mosio-intent-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn p(d: &Path) -> &str {
    d.to_str().unwrap()
}

fn change(d: &Path, n: u32) {
    std::fs::write(d.join("scenes/main.html"), format!("<html><body><h1 data-mosio-id=\"main/title\">v{n}</h1></body></html>")).unwrap();
}

#[test]
fn prompt_and_model_are_recorded_and_shown_by_log() {
    let d = fresh("log");
    assert_eq!(mosio(&["init", p(&d), "--no-agents-md"]).0, 0);
    change(&d, 1);
    let (code, v) = mosio(&[
        "commit",
        p(&d),
        "-m",
        "bigger title",
        "--prompt",
        "make the title bigger",
        "--prompt",
        "and keep it centred",
        "--model",
        "claude-sonnet-4-5",
    ]);
    assert_eq!(code, 0, "{v:#}");
    let (_, log) = mosio(&["log", p(&d)]);
    let revs = log["revisions"].as_array().unwrap();
    assert_eq!(revs.len(), 2);
    assert_eq!(revs[1]["prompt"], json!(["make the title bigger", "and keep it centred"]), "{log:#}");
    assert_eq!(revs[1]["model"], "claude-sonnet-4-5");
    // the revision without them has neither key
    assert!(revs[0].get("prompt").is_none() && revs[0].get("model").is_none(), "{log:#}");
    // the stored record carries them too, and the id does not depend on them
    let id = revs[1]["id"].as_str().unwrap();
    let rec: Value = serde_json::from_slice(&std::fs::read(d.join(format!(".mosio/revs/{id}.json"))).unwrap()).unwrap();
    assert_eq!(rec["prompt"][1], "and keep it centred");
    assert_eq!(rec["model"], "claude-sonnet-4-5");
    let (_, shown) = mosio(&["show", p(&d), id]);
    assert_eq!(shown["revision"]["model"], "claude-sonnet-4-5", "{shown:#}");
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn revisions_without_the_fields_still_load() {
    let d = fresh("old");
    assert_eq!(mosio(&["init", p(&d), "--no-agents-md"]).0, 0);
    change(&d, 1);
    let (_, v) = mosio(&["commit", p(&d), "-m", "plain"]);
    let id = v["revision"].as_str().unwrap().to_string();
    let rec: Value = serde_json::from_slice(&std::fs::read(d.join(format!(".mosio/revs/{id}.json"))).unwrap()).unwrap();
    assert!(rec.get("prompt").is_none() && rec.get("model").is_none(), "an absent field is not written: {rec:#}");
    for (code, v) in [mosio(&["show", p(&d), &id]), mosio(&["status", p(&d)]), mosio(&["rollback", p(&d), &id])] {
        assert_eq!(code, 0, "{v:#}");
    }
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn a_credential_in_a_message_or_prompt_is_refused_and_nothing_is_committed() {
    let d = fresh("secret");
    assert_eq!(mosio(&["init", p(&d), "--no-agents-md"]).0, 0);
    change(&d, 1);
    let key = "sk-ant-api03-AbCdEfGhIjKlMnOpQrStUv";
    for args in [
        vec!["commit", p(&d), "-m", key],
        vec!["commit", p(&d), "-m", "fine", "--prompt", "use token=abc12345xyz for the upload"],
        vec!["commit", p(&d), "-m", "fine", "--prompt", "Authorization: Bearer abc123def456ghi789"],
    ] {
        let (code, v) = mosio(&args);
        assert_ne!(code, 0, "{args:?}");
        assert_eq!(v["code"], "E_SECRET_IN_TEXT", "{v:#}");
        let text = v["error"].as_str().unwrap();
        assert!(
            text.contains("[REDACTED]") && !text.contains(key) && !text.contains("abc12345xyz"),
            "the value must not be echoed: {text}"
        );
    }
    assert_eq!(mosio(&["log", p(&d)]).1["revisions"].as_array().unwrap().len(), 1, "no revision was made");
    // a bad model id and too many prompts have their own codes
    assert_eq!(mosio(&["commit", p(&d), "-m", "x", "--model", "two words"]).1["code"], "E_MODEL");
    let many: Vec<String> = (0..21).flat_map(|i| ["--prompt".to_string(), format!("p{i}")]).collect();
    let mut args = vec!["commit".to_string(), p(&d).into(), "-m".into(), "x".into()];
    args.extend(many);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    assert_eq!(mosio(&args).1["code"], "E_PROMPT");
    // ordinary text and a commit id are fine
    let (code, v) = mosio(&[
        "commit",
        p(&d),
        "-m",
        "restore b7e1c3a9d4f2086517a3c9e0b2d4f6a8c1e3b5d7 and tighten the intro",
        "--prompt",
        "tighten the intro",
    ]);
    assert_eq!(code, 0, "{v:#}");
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn note_text_with_a_credential_is_refused() {
    let d = fresh("note");
    assert_eq!(mosio(&["init", p(&d), "--no-agents-md"]).0, 0);
    let (code, v) = mosio(&["notes", "add", p(&d), "--frame", "0", "--no-capture", "--text", "the key is AKIAIOSFODNN7EXAMPLE"]);
    assert_ne!(code, 0);
    assert_eq!(v["code"], "E_SECRET_IN_TEXT", "{v:#}");
    let (code, v) = mosio(&["notes", "add", p(&d), "--frame", "0", "--no-capture", "--text", "the title is too small"]);
    assert_eq!(code, 0, "{v:#}");
    let id = v["note"]["id"].as_str().or_else(|| v["id"].as_str()).unwrap_or("n1").to_string();
    let (code, v) = mosio(&["notes", "reply", p(&d), &id, "--text", "ghp_abcdefghijklmnopqrstuvwxyz0123456789"]);
    assert_ne!(code, 0);
    assert_eq!(v["code"], "E_SECRET_IN_TEXT", "{v:#}");
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn init_writes_the_agents_block_once_and_keeps_the_users_content() {
    let d = fresh("agents");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("AGENTS.md"), "# House rules\n\nBrand red is #c8102e.\n").unwrap();
    std::fs::write(d.join("CLAUDE.md"), "# Claude notes\nBe brief.\n").unwrap();
    let (code, v) = mosio(&["init", p(&d)]);
    assert_eq!(code, 0, "{v:#}");
    assert_eq!(v["agents"], json!({ "agents_md": "updated", "claude_md": "updated" }));
    let agents = std::fs::read_to_string(d.join("AGENTS.md")).unwrap();
    assert!(agents.starts_with("# House rules\n\nBrand red is #c8102e.\n"), "{agents}");
    assert_eq!(agents.matches("<!-- mosio:start -->").count(), 1);
    assert_eq!(agents.matches("<!-- mosio:end -->").count(), 1);
    assert!(agents.contains("--prompt") && agents.contains("mosio-engine"));
    let claude = std::fs::read_to_string(d.join("CLAUDE.md")).unwrap();
    assert!(claude.starts_with("# Claude notes\nBe brief.\n") && claude.lines().any(|l| l == "@AGENTS.md"), "{claude}");
    // the project starts clean: the instructions are part of the first revision
    assert_eq!(mosio(&["status", p(&d)]).1["changed"], json!([]));

    // the person edits around the block, and the block itself goes stale; a second run only replaces the block
    let stale = agents.replace("Reuse before you invent", "OLD TEXT") + "\n## Mine\nNever use Comic Sans.\n";
    std::fs::write(d.join("AGENTS.md"), &stale).unwrap();
    std::fs::remove_file(d.join("mosio.json")).unwrap();
    let (code, v) = mosio(&["init", p(&d)]);
    assert_eq!(code, 0, "{v:#}");
    let again = std::fs::read_to_string(d.join("AGENTS.md")).unwrap();
    assert!(again.contains("Reuse before you invent") && !again.contains("OLD TEXT"), "{again}");
    assert!(again.starts_with("# House rules") && again.ends_with("## Mine\nNever use Comic Sans.\n"), "{again}");
    assert_eq!(again.matches("<!-- mosio:start -->").count(), 1);
    assert_eq!(std::fs::read_to_string(d.join("CLAUDE.md")).unwrap(), claude, "the import line is not added twice");
    // the same again changes nothing at all
    std::fs::remove_file(d.join("mosio.json")).unwrap();
    let (_, v) = mosio(&["init", p(&d)]);
    assert_eq!(v["agents"], json!({ "agents_md": "unchanged", "claude_md": "unchanged" }), "{v:#}");
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn init_creates_both_files_and_can_skip_them() {
    let d = fresh("new");
    let (code, v) = mosio(&["init", p(&d)]);
    assert_eq!(code, 0, "{v:#}");
    assert_eq!(v["agents"], json!({ "agents_md": "created", "claude_md": "created" }));
    assert_eq!(std::fs::read_to_string(d.join("CLAUDE.md")).unwrap(), "@AGENTS.md\n");
    std::fs::remove_dir_all(&d).ok();

    let d = fresh("skip");
    let (code, v) = mosio(&["init", p(&d), "--no-agents-md"]);
    assert_eq!(code, 0, "{v:#}");
    assert!(v["agents"].is_null());
    assert!(!d.join("AGENTS.md").exists() && !d.join("CLAUDE.md").exists());
    std::fs::remove_dir_all(&d).ok();

    // markers that do not pair up refuse before anything is written
    let d = fresh("bad");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("AGENTS.md"), "<!-- mosio:start -->\nunfinished\n").unwrap();
    let (code, v) = mosio(&["init", p(&d)]);
    assert_ne!(code, 0);
    assert_eq!(v["code"], "E_AGENTS_MD", "{v:#}");
    assert!(!d.join("mosio.json").exists());
    std::fs::remove_dir_all(&d).ok();
}
