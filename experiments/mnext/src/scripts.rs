//! The page's own scripts: finding them, running them, and the modules they import.
use crate::files::Files;
use crate::page::st;
use serde_json::Value;
use std::sync::Arc;

thread_local! {
    /// The modules loaded so far: (identity hash, path, module).
    static MODS: std::cell::RefCell<Vec<(i32, String, v8::Global<v8::Module>)>> = const { std::cell::RefCell::new(Vec::new()) };
    pub(crate) static MOD_FILES: std::cell::RefCell<Option<Arc<Files>>> = const { std::cell::RefCell::new(None) };
}
/// `spec` as imported from the file at `base`, as a path from the project root.
pub(crate) fn module_path(base: &str, spec: &str) -> String {
    let mut parts: Vec<&str> = if spec.starts_with('/') { vec![] } else { let mut p: Vec<&str> = base.split('/').filter(|x| !x.is_empty()).collect(); p.pop(); p };
    for x in spec.split('/') { match x { "" | "." => {}, ".." => { parts.pop(); }, x => parts.push(x) } }
    format!("/{}", parts.join("/"))
}
thread_local! { /// The page's import map: what a bare name, or a prefix ending in a slash, stands for.
    static IMPORTS: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(vec![]) }; }
fn mapped(spec: &str) -> String {
    IMPORTS.with(|m| { let m = m.borrow();
        if let Some(x) = m.iter().find(|x| x.0 == spec) { return x.1.clone(); }
        m.iter().filter(|x| x.0.ends_with('/') && spec.starts_with(&x.0)).max_by_key(|x| x.0.len()).map(|x| format!("{}{}", x.1, &spec[x.0.len()..])).unwrap_or(spec.to_string()) })
}

thread_local! { pub(crate) static MISSING_SCRIPTS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(vec![]) }; }
thread_local! { /// Promises rejected with nothing handling them: (the promise, what it was rejected with).
    pub(crate) static REJECTED: std::cell::RefCell<Vec<(i32, String)>> = const { std::cell::RefCell::new(vec![]) }; }
pub(crate) extern "C" fn on_reject(msg: v8::PromiseRejectMessage) {
    // SAFETY: called by V8 inside a context
    let scope = &mut unsafe { v8::CallbackScope::new(&msg) };
    let id = msg.get_promise().get_identity_hash().get();
    match msg.get_event() {
        v8::PromiseRejectEvent::PromiseRejectWithNoHandler => { let v = msg.get_value().map(|v| v.to_rust_string_lossy(scope)).unwrap_or_default(); REJECTED.with(|r| r.borrow_mut().push((id, v.chars().take(160).collect()))); }
        v8::PromiseRejectEvent::PromiseHandlerAddedAfterReject => REJECTED.with(|r| r.borrow_mut().retain(|x| x.0 != id)),
        _ => {}
    }
}
fn module<'s>(scope: &mut v8::HandleScope<'s>, path: &str, src: Option<&str>) -> Option<v8::Local<'s, v8::Module>> {
    if let Some(m) = MODS.with(|m| m.borrow().iter().find(|x| x.1 == path).map(|x| x.2.clone())) { return Some(v8::Local::new(scope, m)); }
    let text = match src { Some(s) => s.to_string(), None => MOD_FILES.with(|f| f.borrow().as_ref().unwrap().read(path)).ok().map(|b| String::from_utf8_lossy(&b).into_owned())? };
    let code = v8::String::new(scope, &text)?;
    let name = v8::String::new(scope, path)?;
    let origin = v8::ScriptOrigin::new(scope, name.into(), 0, 0, false, 0, None, false, false, true, None);
    let mut source = v8::script_compiler::Source::new(code, Some(&origin));
    let m = v8::script_compiler::compile_module(scope, &mut source)?;
    MODS.with(|x| x.borrow_mut().push((m.get_identity_hash().get(), path.to_string(), v8::Global::new(scope, m))));
    Some(m)
}
fn resolve<'a>(context: v8::Local<'a, v8::Context>, spec: v8::Local<'a, v8::String>, _attrs: v8::Local<'a, v8::FixedArray>, referrer: v8::Local<'a, v8::Module>) -> Option<v8::Local<'a, v8::Module>> {
    // SAFETY: called by V8 inside a context, as CallbackScope requires
    let scope = &mut unsafe { v8::CallbackScope::new(context) };
    let spec = spec.to_rust_string_lossy(scope);
    let h = referrer.get_identity_hash().get();
    let base = MODS.with(|m| m.borrow().iter().find(|x| x.0 == h).map(|x| x.1.clone())).unwrap_or_default();
    // an import map's targets are read against the page, not against the module that imports
    let to = mapped(&spec);
    let path = module_path(if to != spec { "/scenes/s.html" } else { &base }, &to);
    let m = module(scope, &path, None);
    if m.is_none() { eprintln!("[module {path}, imported by {base}: not found, or it does not compile]"); st().unsup.push(format!("script error: module {path} not found, or it does not compile")); }
    m
}
/// Runs a `<script type=module>`.
pub(crate) fn run_module(scope: &mut v8::HandleScope, src: &str, path: &str) {
    let tc = &mut v8::TryCatch::new(scope);
    let ok = module(tc, path, Some(src)).filter(|m| m.instantiate_module(tc, resolve) == Some(true)).map(|m| {
        let _ = m.evaluate(tc);
        tc.perform_microtask_checkpoint();
        if m.get_status() != v8::ModuleStatus::Errored { return true; }
        let e = m.get_exception();
        let key = v8::String::new(tc, "stack").unwrap();
        let stack = e.to_object(tc).and_then(|o| o.get(tc, key.into())).filter(|v| v.is_string()).unwrap_or(e).to_rust_string_lossy(tc);
        eprintln!("[script error in {path}] {stack}");
        st().unsup.push(format!("script error in {path}: {}", stack.lines().next().unwrap_or("").chars().take(160).collect::<String>()));
        false
    });
    if ok != Some(true) {
        if ok.is_none() { let e = tc.exception().map(|e| e.to_rust_string_lossy(tc)).unwrap_or_default(); eprintln!("[module {path}] {e}"); }
        st().unsup.push(format!("script error in {path}"));
    }
}

pub(crate) fn run(scope: &mut v8::HandleScope, src: &str, name: &str) -> String {
    let code = v8::String::new(scope, src).unwrap();
    let tc = &mut v8::TryCatch::new(scope);
    let r = v8::Script::compile(tc, code, None).and_then(|s| s.run(tc));
    match r {
        Some(v) => v.to_rust_string_lossy(tc),
        None => {
            let e = tc.exception().unwrap();
            let stack = tc.stack_trace().map(|s| s.to_rust_string_lossy(tc)).unwrap_or_else(|| e.to_rust_string_lossy(tc));
            eprintln!("[script error in {name}] {stack}");
            st().unsup.push(format!("script error in {name}: {}", e.to_rust_string_lossy(tc).lines().next().unwrap_or("").chars().take(160).collect::<String>()));
            String::new()
        }
    }
}

/// The page's scripts in the order they run (modules after the others): (name, source, is a module).
pub(crate) fn scripts(html: &str, files: &Files) -> Vec<(String, String, bool)> {
    let mut out = vec![];
    let mut rest = html;
    while let Some(i) = rest.find("<script") {
        let open_end = i + rest[i..].find('>').unwrap();
        let tag = &rest[i..open_end];
        let close = open_end + rest[open_end..].find("</script>").unwrap();
        let attr = |k: &str| tag.find(&format!("{k}=\"")).map(|p| tag[p + k.len() + 2..].split('"').next().unwrap().to_string());
        let ty = attr("type").unwrap_or_default();
        if ty == "importmap" {
            if let Ok(j) = serde_json::from_str::<Value>(&rest[open_end + 1..close]) {
                for (k, v) in j["imports"].as_object().into_iter().flatten() { if let Some(v) = v.as_str() { IMPORTS.with(|m| m.borrow_mut().push((k.clone(), v.to_string()))); } }
            }
        }
        if ty.is_empty() || ty == "text/javascript" || ty == "module" {
            let m = ty == "module";
            match attr("src") {
                Some(src) => match files.read(&module_path("/scenes/s.html", &src)).map(|b| String::from_utf8_lossy(&b).into_owned()) { Ok(s) => out.push((if m { module_path("/scenes/s.html", &src) } else { src }, s, m)), Err(e) => { eprintln!("script {src}: {e}"); MISSING_SCRIPTS.with(|m| m.borrow_mut().push(format!("missing file: {src}"))); } },
                None => out.push((if m { format!("/scenes/s.html#{}", out.len()) } else { "inline".into() }, rest[open_end + 1..close].to_string(), m)),
            }
        }
        rest = &rest[close + 9..];
    }
    out.sort_by_key(|s| s.2);
    out
}

/// Whether a script names a CSS property that begins with `word`. A longer name that only ends so is another thing:
/// GSAP's own `_animationCycle` is in every copy of it a page brings along.
pub(crate) fn names(script: &str, word: &str) -> bool {
    script.match_indices(word).any(|(i, _)| !script[..i].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$'))
}
