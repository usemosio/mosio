//! The service on a random port: /healthz, a bad /render body, a refused project (422), a failing render (500) and /task.

use super::ctx::Ctx;
use super::server;
use serde_json::{Value, json};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

fn fake_mosio(dir: &std::path::Path, body: &str, code: i32) -> std::path::PathBuf {
    let path = dir.join("mosio");
    let mut f = std::fs::File::create(&path).unwrap();
    write!(f, "#!/bin/sh\ncat <<'EOF'\n{body}\nEOF\nexit {code}\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

async fn start(ctx: Ctx) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    tokio::spawn(server::serve(Arc::new(ctx), listener));
    url
}

fn call(method: &str, url: &str, body: Option<&str>) -> (u16, Value) {
    let agent: ureq::Agent = mosio_telemetry::net::agent_config().http_status_as_error(false).build().into();
    let mut resp = match (method, body) {
        ("POST", b) => agent.post(url).header("content-type", "application/json").send(b.unwrap_or("").as_bytes()).unwrap(),
        _ => agent.get(url).call().unwrap(),
    };
    let code = resp.status().as_u16();
    let bytes = resp.body_mut().read_to_vec().unwrap_or_default();
    (code, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test(flavor = "multi_thread")]
async fn serves_healthz_and_refuses_a_bad_render_body() {
    let base = start(Ctx::from_env()).await;
    let b = base.clone();
    let out = tokio::task::spawn_blocking(move || {
        let health = call("GET", &format!("{b}/healthz"), None);
        let missing = call("GET", &format!("{b}/nope"), None);
        let empty = call("POST", &format!("{b}/render"), Some(""));
        let junk = call("POST", &format!("{b}/render"), Some("not json"));
        let no_urls = call("POST", &format!("{b}/render"), Some("{}"));
        let local = call("POST", &format!("{b}/render"), Some(r#"{"project_url":"/etc/passwd","output_url":"gs://b/o.mp4"}"#));
        let flag = call("POST", &format!("{b}/render"), Some(r#"{"project_url":"gs://b/p","output_url":"gs://b/o","args":["-o","x"]}"#));
        (health, missing, empty, junk, no_urls, local, flag)
    })
    .await
    .unwrap();
    assert_eq!(out.0, (200, json!({"ok": true})));
    assert_eq!(out.1.0, 404);
    assert_eq!(out.2, (400, json!({"ok": false, "error": "JSON body required (max 64 KiB)"})));
    assert_eq!(out.3, (400, json!({"ok": false, "error": "invalid JSON"})));
    assert_eq!(out.4.1["error"], "project_url and output_url are required");
    assert_eq!(out.5.1["error"], "project_url and output_url must be gs:// or https://");
    assert_eq!(out.6.1["error"], "unsupported render argument");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_project_is_422_and_a_failed_render_is_500() {
    // a project served from a local file server is not possible over https here, so the allow-list refuses the download
    // first (500); a refused composition needs a project, so this checks the allow-list and the error shape
    let dir = tempfile::tempdir().unwrap();
    let mut ctx = Ctx::from_env();
    ctx.mosio = fake_mosio(dir.path(), "boom", 1);
    ctx.allowlist = vec!["gs://allowed/".into()];
    ctx.work_dir = dir.path().join("work");
    let base = start(ctx).await;
    let (code, body) = tokio::task::spawn_blocking(move || {
        call("POST", &format!("{base}/render"), Some(r#"{"project_url":"gs://other/p.tgz","output_url":"gs://allowed/o.mp4"}"#))
    })
    .await
    .unwrap();
    assert_eq!(code, 500);
    assert_eq!(body["ok"], false);
    assert!(body["error"].as_str().unwrap().contains("MOSIO_URL_ALLOWLIST"));
}

/// A fake Cloud Storage: serves `tar` for any download and records every upload as `(object name, bytes)`.
async fn fake_gcs(tar: Vec<u8>) -> (String, Arc<std::sync::Mutex<Vec<(String, usize)>>>) {
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    let uploads = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = uploads.clone();
    let app = axum::Router::new().fallback(move |req: Request<Body>| {
        let (tar, seen) = (tar.clone(), seen.clone());
        async move {
            if req.method() == "POST" {
                let name = req.uri().query().unwrap_or("").split('&').find_map(|p| p.strip_prefix("name=")).unwrap_or("").to_string();
                let n = to_bytes(req.into_body(), 1 << 26).await.map(|b| b.len()).unwrap_or(0);
                seen.lock().unwrap().push((name, n));
                axum::response::Response::new(Body::from("{}"))
            } else {
                axum::response::Response::new(Body::from(tar))
            }
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(listener, app).await });
    (url, uploads)
}

fn site_tar() -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    let mut h = tar::Header::new_gnu();
    h.set_size(6);
    h.set_mode(0o644);
    b.append_data(&mut h, "index.html", &b"<html>"[..]).unwrap();
    b.into_inner().unwrap()
}

fn service_ctx(dir: &std::path::Path, gcs: &str, mosio: std::path::PathBuf) -> Ctx {
    let mut ctx = Ctx::from_env();
    ctx.mosio = mosio;
    ctx.gcs_endpoint = gcs.into();
    ctx.gcs_token = Some("test-token".into());
    ctx.work_dir = dir.join("work");
    ctx
}

const REQ: &str = r#"{"project_url":"gs://b/site.tar","output_url":"gs://b/out.mp4","source":"hyperframes","args":["--workers","2"]}"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_composition_mosio_refuses_is_422_with_every_issue() {
    let report = r#"{"ok":false,"reports":[{"errors":[{"code":"E_REMOTE_URL","message":"remote https://x","fix":"download it"},{"code":"E_UNDECLARED_LIBRARY","message":"lib","fix":"list it"}]}]}"#;
    let dir = tempfile::tempdir().unwrap();
    let (gcs, _) = fake_gcs(site_tar()).await;
    let base = start(service_ctx(dir.path(), &gcs, fake_mosio(dir.path(), report, 1))).await;
    let (code, body) = tokio::task::spawn_blocking(move || call("POST", &format!("{base}/render"), Some(REQ))).await.unwrap();
    assert_eq!(code, 422);
    assert_eq!((body["ok"].clone(), body["code"].clone()), (json!(false), json!("check_failed")));
    let codes: Vec<&str> = body["issues"].as_array().unwrap().iter().map(|i| i["code"].as_str().unwrap()).collect();
    assert_eq!(codes, ["E_REMOTE_URL", "E_UNDECLARED_LIBRARY"]);
    assert!(body["error"].as_str().unwrap().contains("E_REMOTE_URL"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_render_downloads_runs_mosio_uploads_and_reports() {
    let dir = tempfile::tempdir().unwrap();
    // `mosio render PROJECT -o OUT ...` writes OUT; every other step succeeds with an empty document
    let script = dir.path().join("mosio");
    std::fs::write(
        &script,
        "#!/bin/sh\ncase \"$1\" in render) echo video > \"$4\"; echo \"{\\\"args\\\":\\\"$*\\\"}\";; *) echo '{}';; esac\n",
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (gcs, uploads) = fake_gcs(site_tar()).await;
    let base = start(service_ctx(dir.path(), &gcs, script)).await;
    let (code, body) = tokio::task::spawn_blocking(move || call("POST", &format!("{base}/render"), Some(REQ))).await.unwrap();
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["ok"], true);
    assert_eq!(body["bytes"], 6);
    assert_eq!(body["instance"]["render_n"], 1);
    assert_eq!(body["sha256"].as_str().unwrap().len(), 64);
    let args = body["result"]["args"].as_str().unwrap();
    assert!(args.contains("--workers 2") && args.contains("--no-cache"), "{args}");
    let names: Vec<String> = uploads.lock().unwrap().iter().map(|u| u.0.clone()).collect();
    assert!(names.contains(&"out.mp4".to_string()) && names.contains(&"out.mp4.json".to_string()), "{names:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn no_workers_flag_is_passed_unless_the_request_names_one() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("mosio");
    std::fs::write(
        &script,
        "#!/bin/sh\ncase \"$1\" in render) echo video > \"$4\"; echo \"{\\\"args\\\":\\\"$*\\\"}\";; *) echo '{}';; esac\n",
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (gcs, _) = fake_gcs(site_tar()).await;
    let base = start(service_ctx(dir.path(), &gcs, script)).await;
    let req = r#"{"project_url":"gs://b/site.tar","output_url":"gs://b/out.mp4","source":"hyperframes"}"#;
    let (code, body) = tokio::task::spawn_blocking(move || call("POST", &format!("{base}/render"), Some(req))).await.unwrap();
    assert_eq!(code, 200, "{body}");
    assert!(!body["result"]["args"].as_str().unwrap().contains("--workers"));
}

/// A `mosio` whose first render hangs (with a grandchild, like Chrome) and whose later renders succeed.
fn hanging_once_mosio(dir: &std::path::Path) -> std::path::PathBuf {
    let script = dir.join("mosio");
    let d = dir.display();
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\ncase \"$1\" in render)\n  if [ ! -e {d}/hung ]; then touch {d}/hung; sleep 300 & echo $! > {d}/pid; wait; fi\n  echo video > \"$4\"; echo '{{}}';;\n*) echo '{{}}';;\nesac\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

async fn start_with(ctx: Ctx, deadline: std::time::Duration) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let app = server::router_with(Arc::new(ctx), deadline, std::time::Duration::from_secs(60));
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

fn gone(pid_file: &std::path::Path) -> bool {
    let pid: i32 = std::fs::read_to_string(pid_file).unwrap().trim().parse().unwrap();
    // SAFETY: signal 0 only asks whether the process exists
    unsafe { libc::kill(pid, 0) != 0 }
}

/// The Dec 12 incident: a hung render kept its instance answering 429 long after its request ended. Now the render is
/// killed (Chrome-like grandchildren too) at its deadline or when its client goes away, and the next render runs.
#[tokio::test(flavor = "multi_thread")]
async fn a_hung_render_is_stopped_at_its_deadline_or_when_its_client_leaves_and_the_instance_is_free_again() {
    // the deadline: a 504 that names it, then the next render is served
    let dir = tempfile::tempdir().unwrap();
    let (gcs, _) = fake_gcs(site_tar()).await;
    let base = start_with(service_ctx(dir.path(), &gcs, hanging_once_mosio(dir.path())), std::time::Duration::from_secs(2)).await;
    let b = base.clone();
    let t = std::time::Instant::now();
    let (code, body) = tokio::task::spawn_blocking(move || call("POST", &format!("{b}/render"), Some(REQ))).await.unwrap();
    assert_eq!((code, body["code"].as_str()), (504, Some("render_deadline")), "{body}");
    assert!(body["error"].as_str().unwrap().contains("2 s deadline"), "{body}");
    assert!(t.elapsed() < std::time::Duration::from_secs(10), "stopped at the deadline, not after the hang");
    assert!(gone(&dir.path().join("pid")), "the render's own children are killed with it");
    let (code, body) = tokio::task::spawn_blocking(move || call("POST", &format!("{base}/render"), Some(REQ))).await.unwrap();
    assert_eq!(code, 200, "the instance is free again: {body}");

    // the client hangs up long before the deadline: the render is stopped and the instance takes the next one
    let dir = tempfile::tempdir().unwrap();
    let base = start_with(service_ctx(dir.path(), &gcs, hanging_once_mosio(dir.path())), std::time::Duration::from_secs(300)).await;
    let b = base.clone();
    tokio::task::spawn_blocking(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(2))).build().into();
        assert!(agent.post(format!("{b}/render")).header("content-type", "application/json").send(REQ.as_bytes()).is_err());
    })
    .await
    .unwrap();
    let pid = dir.path().join("pid");
    let mut code = 0;
    for _ in 0..50 {
        let b = base.clone();
        code = tokio::task::spawn_blocking(move || call("POST", &format!("{b}/render"), Some(REQ)).0).await.unwrap();
        if code != 429 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(code, 200, "the render whose client left no longer holds the instance");
    assert!(gone(&pid));
}

async fn start_tasks(ctx: Ctx, prefixes: Vec<String>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let app = server::router_tasks(Arc::new(ctx), std::time::Duration::from_secs(60), std::time::Duration::from_secs(60), prefixes);
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

const MANIFEST: &str = "https://storage.googleapis.com/tasks-b/tasks/u1/manifest.json?X-Goog-Signature=s";

#[tokio::test(flavor = "multi_thread")]
async fn a_task_runs_as_mosio_task_in_a_folder_of_its_own_and_reports_its_exit_code() {
    let dir = tempfile::tempdir().unwrap();
    let seen = dir.path().join("seen.txt");
    let script = dir.path().join("mosio");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nprintf '%s|%s|%s|%s|%s\\n' \"$1 $2\" \"$TASK\" \"$AT\" \"$TASK_MANIFEST\" \"$TMPDIR\" >> {}\n[ -d \"$TMPDIR\" ] || exit 9\nexit 3\n",
            seen.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut ctx = Ctx::from_env();
    ctx.mosio = script;
    let on = start_tasks(ctx, vec!["https://storage.googleapis.com/tasks-b/tasks/".into()]).await;
    let off = start(Ctx::from_env()).await;
    let body = format!(r#"{{"task":"inspect","manifest_url":"{MANIFEST}","env":{{"AT":"0.5,2"}},"timeout_s":30}}"#);
    let (ran, refused, closed) = tokio::task::spawn_blocking(move || {
        let ran = call("POST", &format!("{on}/task"), Some(&body));
        let refused = call("POST", &format!("{on}/task"), Some(&body.replace("\"AT\"", "\"LD_PRELOAD\"")));
        let closed = call("POST", &format!("{off}/task"), Some(&body));
        (ran, refused, closed)
    })
    .await
    .unwrap();
    assert_eq!(ran.0, 200, "{:?}", ran.1);
    assert_eq!((ran.1["ok"].clone(), ran.1["exit_code"].clone(), ran.1["task"].clone()), (json!(true), json!(3), json!("inspect")));
    let line = std::fs::read_to_string(&seen).unwrap();
    let parts: Vec<&str> = line.trim().split('|').collect();
    assert_eq!(&parts[..4], ["task inspect", "inspect", "0.5,2", MANIFEST]);
    assert!(parts[4].contains("mosio-task-"), "{line}");
    assert!(!std::path::Path::new(parts[4]).exists(), "the task's folder is removed afterwards");
    assert_eq!(refused.0, 400);
    assert_eq!(refused.1["error"], "variable not allowed: LD_PRELOAD");
    assert_eq!((closed.0, closed.1["code"].clone()), (404, json!("tasks_off")));
}
