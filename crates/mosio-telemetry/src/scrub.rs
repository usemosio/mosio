//! The privacy layer: everything that leaves the machine passes through [`event`] (installed as Sentry `before_send`-style hook).
//!
//! Rules, strictest first:
//! * **Dropped outright:** `server_name` (hostname), user, request (headers, body, cookies, URL), breadcrumbs, `extra`,
//!   transaction, culprit, logger, module list, debug images (they carry binary paths), thread names, every tag except the
//!   [`KEPT_TAGS`], and every context except `os` and `runtime`.
//! * **Paths:** the working directory becomes `<project>` and the home and `MOSIO_HOME` directories `<home>` (each
//!   together with the rest of that path); any other absolute path (Unix, `~/`, Windows) becomes `<path>`; a relative path
//!   with a directory or a file name with a known media/source extension becomes `<path>` / `<file>`. Stack frames keep
//!   only the source location of Mosio and its dependencies (`crates/...`, `<rustc>/library/...`, `<registry>/...`);
//!   anything else is `<path>`, and the binary path of a frame is dropped.
//! * **Secrets:** values of environment variables whose name looks secret (KEY, TOKEN, SECRET, PASSWORD, AUTH, ...),
//!   `Authorization`/`Bearer`/`Basic` values, `token=...`-style pairs, `NAME=value` environment assignments, API-key,
//!   JWT and GitHub/Slack/AWS-shaped strings, any long mixed letter-digit string (24+ chars, e.g. the Studio token), URL
//!   user-info and query strings (a URL keeps scheme and host only), and e-mail addresses.
//! * **Project content:** free text (an exception or message value) loses everything inside quotes (`"..."`, `'...'`),
//!   collapses to one line and is cut at [`MAX_TEXT`] characters, so scene HTML, file contents and user text that a panic
//!   message might embed do not leave. Command failures send no error text at all, only the code.

use regex::{Captures, Regex};
use sentry_types::protocol::v7::{Context, Event, Frame, Stacktrace};
use std::sync::LazyLock;

pub const MASK: &str = "<redacted>";
/// Longest free-text value kept.
pub const MAX_TEXT: usize = 240;
/// The only tags that survive.
pub const KEPT_TAGS: &[&str] = &["error_code", "command", "component", "mosio_version", "os", "arch"];

fn re(p: &str) -> Regex {
    Regex::new(p).expect("static regex")
}

static SECRET_SHAPES: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    // the vendor shapes are shared with the revision store's refusal (see `secrets`); these two are masked here only,
    // because as a refusal rule they would catch ordinary prose ("basic setup", "authorization: fix ...")
    crate::secrets::VENDOR_SHAPES
        .iter()
        .map(|(_, p)| *p)
        .chain([r"(?i)\b(?:bearer|basic)\s+[A-Za-z0-9+/=._\-]{8,}", r"(?i)authorization\s*[:=][^\n]*"])
        .map(re)
        .collect()
});
/// `token=abc`, `"password": "abc"`, `api_key: abc`
static SECRET_PAIR: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r#"(?i)((?:token|secret|passw(?:or)?d|api[_-]?key|access[_-]?key|private[_-]?key|credential|dsn|cookie|session)[A-Za-z0-9_\-]*["']?)\s*[=:]\s*["']?[^\s,;&'"}]+"#,
    )
});
static ENV_ASSIGN: LazyLock<Regex> = LazyLock::new(|| re(r"\b([A-Z][A-Z0-9_]{2,})=[^\s]*"));
static URL: LazyLock<Regex> = LazyLock::new(|| re(r#"\b(https?|wss?)://(?:[^\s/@'"]*@)?([^\s/?#'"]+)[^\s'"]*"#));
static EMAIL: LazyLock<Regex> = LazyLock::new(|| re(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}"));
static WIN_PATH: LazyLock<Regex> = LazyLock::new(|| re(r#"\b[A-Za-z]:\\[^\s'"<>|]*"#));
static UNIX_PATH: LazyLock<Regex> = LazyLock::new(|| re(r#"(^|[^A-Za-z0-9_<>.~/\-])(~?/[^\s/'"`<>()\[\]{},;|][^\s'"`<>()\[\]{},;|]*)"#));
static REL_PATH: LazyLock<Regex> = LazyLock::new(|| re(r"[A-Za-z0-9_.\-]+(?:/[A-Za-z0-9_.\- ]+)+\.[A-Za-z0-9]{1,5}\b"));
static FILE_NAME: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)\b[\w.\-]+\.(?:html?|css|jsx?|tsx?|json|png|jpe?g|webp|gif|mp4|mov|webm|mkv|mp3|wav|ogg|m4a|svg|woff2?|ttf|otf|gltf|glb|srt|vtt|txt|md|toml|ya?ml)\b",
    )
});
static LONG_TOKEN: LazyLock<Regex> = LazyLock::new(|| re(r"[A-Za-z0-9_\-+/=]{24,}"));
static DQUOTED: LazyLock<Regex> = LazyLock::new(|| re(r#""[^"]*""#));
static SQUOTED: LazyLock<Regex> = LazyLock::new(|| re(r"'[^']*'"));

fn is_secret_env(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD", "CREDENTIAL", "AUTH", "DSN", "COOKIE", "SESSION"].iter().any(|k| n.contains(k))
}

/// What this process knows that must not leave it: its directories and its secret values.
#[derive(Debug, Clone, Default)]
pub struct Scrubber {
    /// (directory, placeholder), longest first, each with the pattern that also consumes the rest of the path.
    dirs: Vec<(Regex, &'static str)>,
    secrets: Vec<String>,
}

impl Scrubber {
    pub fn new(project_dir: Option<&str>, home_dirs: &[&str], secrets: &[&str]) -> Scrubber {
        let mut dirs: Vec<(String, &'static str)> = Vec::new();
        if let Some(p) = project_dir {
            dirs.push((p.to_string(), "<project>"));
        }
        dirs.extend(home_dirs.iter().map(|h| (h.to_string(), "<home>")));
        dirs.retain(|(d, _)| d.trim_end_matches('/').len() > 1);
        dirs.sort_by_key(|(d, _)| std::cmp::Reverse(d.len()));
        dirs.dedup_by(|a, b| a.0 == b.0);
        let dirs = dirs.into_iter().map(|(d, ph)| (re(&format!(r#"{}[^\n'"`]*"#, regex::escape(d.trim_end_matches('/')))), ph)).collect();
        let mut secrets: Vec<String> = secrets.iter().filter(|s| s.len() >= 6).map(|s| s.to_string()).collect();
        secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        secrets.dedup();
        Scrubber { dirs, secrets }
    }

    /// From the running process: the working directory, `$HOME` / `$USERPROFILE` / `$MOSIO_HOME`, and the value of every
    /// environment variable whose name looks secret.
    pub fn from_env() -> Scrubber {
        let cwd = std::env::current_dir().ok().map(|p| p.to_string_lossy().into_owned());
        let homes: Vec<String> = ["HOME", "USERPROFILE", "MOSIO_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME"]
            .iter()
            .filter_map(|k| std::env::var(k).ok())
            .collect();
        let secret_values: Vec<String> = std::env::vars().filter(|(k, _)| is_secret_env(k)).map(|(_, v)| v).collect();
        Scrubber::new(
            cwd.as_deref(),
            &homes.iter().map(String::as_str).collect::<Vec<_>>(),
            &secret_values.iter().map(String::as_str).collect::<Vec<_>>(),
        )
    }

    fn secrets(&self, s: &str) -> String {
        let mut out = s.to_string();
        for v in &self.secrets {
            if out.contains(v.as_str()) {
                out = out.replace(v.as_str(), MASK);
            }
        }
        for r in SECRET_SHAPES.iter() {
            out = r.replace_all(&out, MASK).into_owned();
        }
        SECRET_PAIR.replace_all(&out, |c: &Captures| format!("{}={MASK}", &c[1])).into_owned()
    }

    /// Secrets only: for identifiers that are code (function and module names), where paths and entropy rules would
    /// damage meaning.
    pub fn code(&self, s: &str) -> String {
        self.secrets(s)
    }

    /// Everything: secrets, directories, paths, URLs, e-mail addresses and token-shaped strings.
    pub fn text(&self, s: &str) -> String {
        let mut out = self.secrets(s);
        for (r, ph) in &self.dirs {
            out = r.replace_all(&out, *ph).into_owned();
        }
        out = URL.replace_all(&out, "$1://$2").into_owned();
        out = ENV_ASSIGN.replace_all(&out, |c: &Captures| format!("{}={MASK}", &c[1])).into_owned();
        out = EMAIL.replace_all(&out, "<email>").into_owned();
        out = WIN_PATH.replace_all(&out, "<path>").into_owned();
        out = UNIX_PATH.replace_all(&out, "${1}<path>").into_owned();
        out = REL_PATH.replace_all(&out, "<path>").into_owned();
        out = FILE_NAME.replace_all(&out, "<file>").into_owned();
        LONG_TOKEN
            .replace_all(&out, |c: &Captures| {
                let t = &c[0];
                if t.bytes().any(|b| b.is_ascii_digit()) && t.bytes().any(|b| b.is_ascii_alphabetic()) {
                    MASK.to_string()
                } else {
                    t.to_string()
                }
            })
            .into_owned()
    }

    /// Free text that may embed user content (a panic message): [`Scrubber::text`], then quoted spans removed, one line,
    /// at most [`MAX_TEXT`] characters.
    pub fn free_text(&self, s: &str) -> String {
        // quotes first: a quoted span can hold anything, including text that would otherwise be half-recognised
        let s = DQUOTED.replace_all(s, "\"<str>\"");
        let s = SQUOTED.replace_all(&s, "'<str>'");
        let one_line = self.text(&s).split_whitespace().collect::<Vec<_>>().join(" ");
        match one_line.char_indices().nth(MAX_TEXT) {
            Some((i, _)) => format!("{}...", &one_line[..i]),
            None => one_line,
        }
    }

    /// The path of a stack frame: Mosio's and its dependencies' source locations survive, nothing else does.
    pub fn frame_path(&self, p: &str) -> String {
        if let Some(i) = p.find("/rustc/") {
            // /rustc/<commit>/library/core/src/...
            let rest = &p[i + "/rustc/".len()..];
            return format!("<rustc>/{}", rest.split_once('/').map(|x| x.1).unwrap_or(""));
        }
        if let Some(i) = p.find("/registry/src/") {
            // ~/.cargo/registry/src/<index>/<crate-version>/src/...
            let rest = &p[i + "/registry/src/".len()..];
            return format!("<registry>/{}", rest.split_once('/').map(|x| x.1).unwrap_or(""));
        }
        if let Some(i) = p.find("crates/") {
            let rest = &p[i..];
            let mut it = rest.split('/');
            if let (Some(_), Some(_), Some("src")) = (it.next(), it.next(), it.next()) {
                return self.code(rest);
            }
        }
        if !p.starts_with('/')
            && !p.starts_with('~')
            && !p.contains(":\\")
            && !p.contains("..")
            && (p.starts_with("src/") || p.starts_with("library/"))
        {
            return self.code(p);
        }
        "<path>".to_string()
    }

    fn frame(&self, f: &mut Frame) {
        let loc = f.filename.take().or_else(|| f.abs_path.clone());
        f.filename = loc.map(|p| self.frame_path(&p));
        f.abs_path = None;
        f.package = None;
        f.pre_context.clear();
        f.post_context.clear();
        f.context_line = None;
        f.vars.clear();
        f.function = f.function.take().map(|s| self.code(&s));
        f.symbol = f.symbol.take().map(|s| self.code(&s));
        f.module = f.module.take().map(|s| self.code(&s));
    }

    fn stacktrace(&self, st: &mut Stacktrace) {
        st.frames.iter_mut().for_each(|f| self.frame(f));
        st.registers.clear();
    }
}

/// Sentry `before_send`-style hook: returns the event with everything private removed or masked.
pub fn event(s: &Scrubber, mut e: Event<'static>) -> Option<Event<'static>> {
    e.server_name = None;
    e.user = None;
    e.request = None;
    e.breadcrumbs.values.clear();
    e.extra.clear();
    e.transaction = None;
    e.culprit = None;
    e.logger = None;
    e.modules.clear();
    e.template = None;
    e.dist = None;
    e.debug_meta = Default::default();
    e.contexts.retain(|_, c| matches!(c, Context::Os(_) | Context::Runtime(_)));
    for c in e.contexts.values_mut() {
        if let Context::Os(o) = c {
            o.other.clear();
        }
    }
    e.tags.retain(|k, _| KEPT_TAGS.contains(&k.as_str()));
    e.tags.values_mut().for_each(|v| *v = s.text(v));
    e.message = e.message.take().map(|m| s.free_text(&m));
    e.logentry = None;
    if let Some(st) = e.stacktrace.as_mut() {
        s.stacktrace(st);
    }
    for ex in e.exception.values.iter_mut() {
        ex.ty = s.code(&ex.ty);
        ex.value = ex.value.take().map(|v| s.free_text(&v));
        ex.module = ex.module.take().map(|m| s.code(&m));
        for st in [ex.stacktrace.as_mut(), ex.raw_stacktrace.as_mut()].into_iter().flatten() {
            s.stacktrace(st);
        }
        if let Some(m) = ex.mechanism.as_mut() {
            m.description = None;
            m.help_link = None;
            m.data.clear();
            m.meta = Default::default();
        }
    }
    for t in e.threads.values.iter_mut() {
        t.name = None;
        for st in [t.stacktrace.as_mut(), t.raw_stacktrace.as_mut()].into_iter().flatten() {
            s.stacktrace(st);
        }
    }
    Some(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sentry_types::protocol::v7::{Exception, Mechanism, OsContext, Request, User, Values};

    fn scrubber() -> Scrubber {
        Scrubber::new(Some("/home/ana/videos/acme promo"), &["/home/ana"], &["hunter2hunter2", "short"])
    }

    #[test]
    fn project_and_home_paths_become_placeholders_with_their_tails() {
        let s = scrubber();
        assert_eq!(s.text("cannot read /home/ana/videos/acme promo/scenes/intro.html"), "cannot read <project>");
        assert_eq!(s.text("cache at /home/ana/.cache/mosio/x"), "cache at <home>");
        assert!(!s.text("see /home/ana/videos/acme promo/My Secret Scene.html now").contains("Secret"));
    }

    #[test]
    fn other_absolute_relative_and_windows_paths_are_masked() {
        let s = scrubber();
        assert_eq!(s.text("open /srv/clients/bravo/p/mosio.json failed"), "open <path> failed");
        assert_eq!(s.text("open ~/work/client/p failed"), "open <path> failed");
        assert_eq!(s.text(r"open C:\Users\Bob\proj\a.mp4 failed"), "open <path> failed");
        assert_eq!(s.text("read scenes/intro.html"), "read <path>");
        assert_eq!(s.text("decode broken.png"), "decode <file>");
        assert_eq!(s.text("1/2 and a/b are fine"), "1/2 and a/b are fine");
    }

    #[test]
    fn tokens_and_authorization_are_masked() {
        let s = scrubber();
        for raw in [
            "Authorization: Bearer abcdefghijklmnop12345",
            "authorization=Basic dXNlcjpwYXNzd29yZA==",
            "token=abc123",
            "api_key: sk-ant-abcdefghijklmnopqrstuv",
            "ghp_abcdefghijklmnopqrstuvwxyz0123456789",
            "xoxb-1234567890-abcdef",
            "AKIAABCDEFGHIJKLMNOP",
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U",
            "MOSIO_STUDIO_TOKEN=whatever",
            "the studio token is 9f8a7b6c5d4e3f2a1b0c9d8e7f6a5b4c3d2e1f0a",
            "password: hunter2hunter2",
        ] {
            let out = s.text(raw);
            assert!(out.contains("<redacted>"), "{raw} -> {out}");
            for leak in
                ["abcdefghijklmnop12345", "dXNlcjpw", "abc123", "sk-ant", "ghp_", "xoxb", "AKIA", "eyJ", "whatever", "9f8a7b6c", "hunter2"]
            {
                assert!(!out.contains(leak), "{raw} -> {out}");
            }
        }
    }

    #[test]
    fn known_secret_values_are_masked_anywhere() {
        let s = scrubber();
        assert_eq!(s.text("x hunter2hunter2 y"), "x <redacted> y");
        // values under 6 chars are not registered (too many false hits)
        assert_eq!(s.text("a short b"), "a short b");
    }

    #[test]
    fn urls_keep_scheme_and_host_only_and_emails_go() {
        let s = scrubber();
        assert_eq!(s.text("GET https://user:pw@api.example.com/v1/p/secret?key=abc&x=1 failed"), "GET https://api.example.com failed");
        assert_eq!(s.text("mail bob@example.com"), "mail <email>");
        assert_eq!(s.text("listening on http://127.0.0.1:4400/"), "listening on http://127.0.0.1:4400");
    }

    #[test]
    fn env_values_are_masked() {
        let s = scrubber();
        assert_eq!(s.text("spawn failed with PATH=/usr/bin:/x HOME=/root"), "spawn failed with PATH=<redacted> HOME=<redacted>");
    }

    #[test]
    fn free_text_drops_quoted_project_content_and_is_one_bounded_line() {
        let s = scrubber();
        let out = s.free_text("called `Result::unwrap()` on an `Err` value: Parse(\"<h1>Welcome to ACME</h1>\")\nin scene 'launch day'");
        assert!(!out.contains("ACME") && !out.contains("launch"), "{out}");
        assert!(out.contains("Result::unwrap()") && !out.contains('\n'));
        let long = s.free_text(&"word ".repeat(500));
        assert!(long.chars().count() <= MAX_TEXT + 3 && long.ends_with("..."));
    }

    #[test]
    fn frame_paths_keep_only_source_locations() {
        let s = scrubber();
        assert_eq!(s.frame_path("/rustc/0123abcd/library/core/src/option.rs"), "<rustc>/library/core/src/option.rs");
        assert_eq!(
            s.frame_path("/home/ana/.cargo/registry/src/index.crates.io-1949/regex-1.11.0/src/lib.rs"),
            "<registry>/regex-1.11.0/src/lib.rs"
        );
        assert_eq!(s.frame_path("/build/checkout/crates/mosio/src/render.rs"), "crates/mosio/src/render.rs");
        assert_eq!(s.frame_path("crates/mosio/src/render.rs"), "crates/mosio/src/render.rs");
        assert_eq!(s.frame_path("library/std/src/rt.rs"), "library/std/src/rt.rs");
        assert_eq!(s.frame_path("/home/ana/videos/acme promo/x.rs"), "<path>");
    }

    fn dirty_event() -> Event<'static> {
        let mut e = Event {
            message: Some("render failed in /home/ana/videos/acme promo".into()),
            server_name: Some("ana-laptop".into()),
            user: Some(User { email: Some("ana@example.com".into()), ip_address: None, ..Default::default() }),
            request: Some(Request {
                url: None,
                method: Some("POST".into()),
                data: Some("<html>scene</html>".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        e.extra.insert("scene_html".into(), "<h1>Hi</h1>".into());
        e.transaction = Some("/home/ana/p".into());
        for (k, v) in [("error_code", "E_INTERNAL"), ("command", "render"), ("project", "acme"), ("os", "linux"), ("user", "ana")] {
            e.tags.insert(k.into(), v.into());
        }
        e.contexts.insert(
            "device".into(),
            Context::Device(Box::new(sentry_types::protocol::v7::DeviceContext { name: Some("ana-laptop".into()), ..Default::default() })),
        );
        e.contexts.insert("os".into(), Context::Os(Box::new(OsContext { name: Some("Linux".into()), ..Default::default() })));
        e.breadcrumbs
            .values
            .push(sentry_types::protocol::v7::Breadcrumb { message: Some("opened /home/ana/x".into()), ..Default::default() });
        e.exception = Values::from(vec![Exception {
            ty: "panic".into(),
            value: Some("index out of bounds in /home/ana/videos/acme promo/a.html: \"secret text\" Bearer abcdefghijklmnopqrst".into()),
            stacktrace: Some(Stacktrace {
                frames: vec![Frame {
                    filename: Some("/home/ana/videos/acme promo/x.rs".into()),
                    abs_path: Some("/home/ana/.cargo/registry/src/i-1/foo-1.0.0/src/a.rs".into()),
                    function: Some("mosio::render::frame".into()),
                    context_line: Some("let secret = 1;".into()),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            mechanism: Some(Mechanism { ty: "panic".into(), description: Some("/home/ana/d".into()), ..Default::default() }),
            ..Default::default()
        }]);
        e
    }

    #[test]
    fn event_is_scrubbed_end_to_end() {
        let out = event(&scrubber(), dirty_event()).expect("kept");
        assert!(out.server_name.is_none() && out.user.is_none() && out.request.is_none());
        assert!(out.extra.is_empty() && out.breadcrumbs.values.is_empty() && out.transaction.is_none());
        assert_eq!(out.tags.keys().map(String::as_str).collect::<Vec<_>>(), ["command", "error_code", "os"]);
        assert_eq!(out.contexts.keys().map(String::as_str).collect::<Vec<_>>(), ["os"]);
        let json = serde_json_string(&out);
        for leak in ["ana", "acme", "scene", "secret", "abcdefghijklmnopqrst", "Hi", "laptop", "example.com"] {
            assert!(!json.contains(leak), "leaked {leak}: {json}");
        }
        let f = &out.exception.values[0].stacktrace.as_ref().unwrap().frames[0];
        assert_eq!(f.filename.as_deref(), Some("<path>"));
        assert!(f.abs_path.is_none() && f.context_line.is_none());
        assert_eq!(f.function.as_deref(), Some("mosio::render::frame"));
    }

    fn serde_json_string(e: &Event<'static>) -> String {
        serde_json::to_string(e).expect("event serialises")
    }
}
