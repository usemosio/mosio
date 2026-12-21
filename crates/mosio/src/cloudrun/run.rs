//! Running `mosio` as a child process: one step of a render, a check or an import.

use super::ctx::{CrError, CrResult, Ctx, Issue, log};
use serde_json::Value;
use std::cell::RefCell;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// Environment for the child steps of one request, beyond the instance's own.
pub type Env = Vec<(String, String)>;

pub fn tail(s: &str, n: usize) -> String {
    let t = s.trim();
    let chars: Vec<char> = t.chars().collect();
    chars[chars.len().saturating_sub(n)..].iter().collect()
}

/// `{code, message, fix}` for every error in a `mosio check` report (`reports[].errors[]`), or a flat `errors` list.
pub fn issues_of(report: &Value) -> Vec<Issue> {
    let reports: Vec<&Value> = match report.get("reports").and_then(Value::as_array) {
        Some(r) => r.iter().collect(),
        None => vec![report],
    };
    let text = |e: &Value, k: &str| e.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    reports
        .iter()
        .filter_map(|r| r.get("errors").and_then(Value::as_array))
        .flatten()
        .filter(|e| e.get("code").is_some_and(|c| !c.is_null() && c.as_str() != Some("")))
        .map(|e| Issue { code: text(e, "code"), message: text(e, "message"), fix: text(e, "fix") })
        .collect()
}

/// Split a command line like a POSIX shell does (quotes and backslashes), for `MOSIO_RENDER_ARGS`.
pub fn split_args(s: &str) -> Result<Vec<String>, String> {
    let (mut out, mut cur, mut has) = (Vec::new(), String::new(), false);
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match c {
            c if c.is_whitespace() => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            '\'' => {
                has = true;
                loop {
                    match it.next() {
                        Some('\'') => break,
                        Some(c) => cur.push(c),
                        None => return Err("no closing quotation".into()),
                    }
                }
            }
            '"' => {
                has = true;
                loop {
                    match it.next() {
                        Some('"') => break,
                        Some('\\') => match it.next() {
                            Some(n @ ('"' | '\\' | '$' | '`')) => cur.push(n),
                            Some(n) => {
                                cur.push('\\');
                                cur.push(n);
                            }
                            None => return Err("no closing quotation".into()),
                        },
                        Some(c) => cur.push(c),
                        None => return Err("no closing quotation".into()),
                    }
                }
            }
            '\\' => {
                has = true;
                cur.push(it.next().ok_or("no escaped character")?);
            }
            c => {
                has = true;
                cur.push(c);
            }
        }
    }
    if has {
        out.push(cur);
    }
    Ok(out)
}

/// How long one request's work may run, and a flag its server raises when the client went away. Every child `mosio` the
/// work starts is killed (its whole process group: Chrome included) when either passes, so a hung render frees its
/// instance instead of keeping it busy for good.
#[derive(Clone, Debug)]
pub struct Limit {
    pub deadline: Instant,
    /// The same deadline on the wall clock: Cloud Run and the worker time a request by the wall, and a guest's monotonic
    /// clock can run slow under load (measured ~11% on WSL2 while rendering); whichever passes first stops the work.
    wall_deadline: SystemTime,
    pub budget: Duration,
    pub cancel: Arc<AtomicBool>,
}

impl Limit {
    pub fn new(budget: Duration) -> Limit {
        Limit {
            deadline: Instant::now() + budget,
            wall_deadline: SystemTime::now() + budget,
            budget,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    fn past(&self) -> bool {
        Instant::now() >= self.deadline || SystemTime::now() >= self.wall_deadline
    }

    /// Why the work must stop now, if it must.
    fn stop(&self) -> Option<CrError> {
        if self.cancel.load(Ordering::SeqCst) {
            return Some(CrError::Stopped {
                code: "client_gone",
                message: "the request was closed by its client; the render was stopped".into(),
            });
        }
        self.past().then(|| CrError::Stopped {
            code: "render_deadline",
            message: format!(
                "the render ran past its {} s deadline and was stopped: the video is too heavy to render in that time (long, or many or slowed-down video clips), or a scene never finishes (a script stuck in a loop, a file that never loads)",
                self.budget.as_secs()
            ),
        })
    }
}

thread_local! {
    static LIMIT: RefCell<Option<Limit>> = const { RefCell::new(None) };
}

/// Run `f` with every `mosio` child it starts on this thread bound by `limit`.
pub fn with_limit<T>(limit: Limit, f: impl FnOnce() -> T) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            LIMIT.with(|l| *l.borrow_mut() = None);
        }
    }
    LIMIT.with(|l| *l.borrow_mut() = Some(limit));
    let _reset = Reset;
    f()
}

fn current_limit() -> Option<Limit> {
    LIMIT.with(|l| l.borrow().clone())
}

/// Kill `child` and everything in its process group (the renderer's Chrome), then reap it.
fn kill_group(child: &mut Child) {
    let pid = child.id() as i32;
    // SAFETY: kill(2) on our own child's process group; no memory is touched
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn drain(pipe: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = pipe {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    })
}

const HEARTBEAT: Duration = Duration::from_secs(60);

/// Wait for `child` like `wait_with_output`, but within `limit`: past it the process group is killed and the reason is
/// the error. A line is logged every minute while it runs, so a hang leaves a trace.
fn supervise(mut child: Child, limit: Option<&Limit>, sub: &str) -> CrResult<std::process::Output> {
    let out = drain(child.stdout.take());
    let err = drain(child.stderr.take());
    let started = Instant::now();
    let mut beat = started + HEARTBEAT;
    let status = loop {
        if let Some(st) = child.try_wait().map_err(|e| CrError::fail(format!("waiting for mosio {sub}: {e}")))? {
            break st;
        }
        if let Some(why) = limit.and_then(Limit::stop) {
            log(&format!("stopping mosio {sub} after {:.0} s: {why}", started.elapsed().as_secs_f64()));
            let t = Instant::now();
            kill_group(&mut child);
            log(&format!("stopped mosio {sub} in {} ms", t.elapsed().as_millis()));
            return Err(why);
        }
        if Instant::now() >= beat {
            log(&format!("still running: mosio {sub} ({:.0} s)", started.elapsed().as_secs_f64()));
            beat += HEARTBEAT;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    Ok(std::process::Output { status, stdout: out.join().unwrap_or_default(), stderr: err.join().unwrap_or_default() })
}

fn command(ctx: &Ctx, args: &[String], env: &Env) -> Command {
    let mut c = Command::new(&ctx.mosio);
    c.args(args);
    // this entrypoint renders other people's HTML: the Chromium sandbox is ON here (mosio leaves it off by default)
    if std::env::var_os("MOSIO_SANDBOX").is_none() {
        c.env("MOSIO_SANDBOX", "1");
    }
    c.envs(env.iter().map(|(k, v)| (k, v)));
    c
}

/// Run `mosio ARGS`; its stdout is one JSON document. `progress`: stderr goes to ours (the JSONL progress stream).
pub fn run_json(ctx: &Ctx, args: &[String], env: &Env, progress: bool) -> CrResult<Value> {
    log(&format!("run: mosio {}", args.join(" ")));
    let limit = current_limit();
    if let Some(why) = limit.as_ref().and_then(Limit::stop) {
        return Err(why);
    }
    let sub = args.first().map(String::as_str).unwrap_or("");
    let mut cmd = command(ctx, args, env);
    if limit.is_some() {
        // its own process group, so a stop kills Chrome with it
        cmd.process_group(0);
    }
    let child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(if progress { Stdio::inherit() } else { Stdio::piped() })
        .spawn()
        .map_err(|e| CrError::fail(format!("cannot start {}: {e}", ctx.mosio.display())))?;
    let out = supervise(child, limit.as_ref(), sub)?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if !out.status.success() {
        let code = out.status.code().unwrap_or(-1);
        let said = match tail(&stdout, 2000) {
            t if t.is_empty() => tail(&stderr, 2000),
            t => t,
        };
        if sub == "check" || sub == "import-hyperframes" {
            let mut issues = serde_json::from_str::<Value>(&stdout).map(|r| issues_of(&r)).unwrap_or_default();
            if issues.is_empty() {
                // not a report (an import that stopped early): the text is the one issue
                let message = if said.is_empty() { format!("{sub} exited {code}") } else { said };
                issues = vec![Issue { code: format!("E_{}", sub.to_uppercase().replace('-', "_")), message, fix: String::new() }];
            }
            let list: Vec<String> = issues.iter().map(|i| format!("[{}] {}", i.code, i.message)).collect();
            return Err(CrError::CheckFailed { message: format!("{sub} refused the project: {}", list.join("; ")), issues });
        }
        return Err(CrError::fail(format!("mosio {sub} exited {code}: {said}")));
    }
    Ok(serde_json::from_str(&stdout).unwrap_or_else(|_| serde_json::json!({"raw": tail(&stdout, 2000)})))
}

/// Run `mosio ARGS` for its exit code (`mosio task`): its output goes to this instance's log, never into a reply.
pub fn run_code(ctx: &Ctx, args: &[String], env: &Env) -> CrResult<i32> {
    log(&format!("run: mosio {}", args.join(" ")));
    let limit = current_limit();
    if let Some(why) = limit.as_ref().and_then(Limit::stop) {
        return Err(why);
    }
    let sub = args.first().map(String::as_str).unwrap_or("");
    let mut cmd = command(ctx, args, env);
    if limit.is_some() {
        cmd.process_group(0);
    }
    let child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| CrError::fail(format!("cannot start {}: {e}", ctx.mosio.display())))?;
    let out = supervise(child, limit.as_ref(), sub)?;
    Ok(out.status.code().unwrap_or(-1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn issues_are_read_from_reports_and_flat_lists() {
        let rep = json!({"reports": [{"errors": [{"code": "E_A", "message": "m", "fix": "f"}, {"message": "no code"}]}]});
        assert_eq!(issues_of(&rep), vec![Issue { code: "E_A".into(), message: "m".into(), fix: "f".into() }]);
        let flat = json!({"errors": [{"code": "E_B"}]});
        assert_eq!(issues_of(&flat)[0].code, "E_B");
    }

    #[test]
    fn split_args_follows_shell_quoting() {
        assert_eq!(split_args(r#"--preset draft "a b" 'c d' e\ f"#).unwrap(), ["--preset", "draft", "a b", "c d", "e f"]);
        assert!(split_args("'open").is_err());
        assert!(split_args("").unwrap().is_empty());
    }
}
