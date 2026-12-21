use super::*;

// ---------------------------------------------------------------------------------------------------------------
// Tweens and timelines

#[derive(Debug, Clone)]
pub(super) struct Tween {
    /// (script index, offset): source order
    pub(super) order: (usize, usize),
    pub(super) file: usize,
    pub(super) line: usize,
    /// receiver: a timeline variable, or "gsap" for a standalone tween
    pub(super) tl: String,
    pub(super) method: String,
    pub(super) selector: Option<String>,
    pub(super) els: Option<Vec<usize>>,
    /// start values (from: vars, fromTo: fromVars)
    pub(super) from: Obj,
    /// end values (to/set: vars, fromTo: toVars)
    pub(super) to: Obj,
    /// the object carrying duration/ease/stagger/... (vars, or toVars for fromTo)
    pub(super) settings: Obj,
    pub(super) start: Option<f64>,
    /// duration of one element
    pub(super) dur: f64,
    /// total length including stagger and repeats; None = endless
    pub(super) len: Option<f64>,
    pub(super) stagger: bool,
    pub(super) ease: Option<String>,
    pub(super) repeat: i64,
    pub(super) in_async: bool,
}

impl Tween {
    pub(super) fn props(&self) -> BTreeSet<&str> {
        self.from.keys().chain(self.to.keys()).map(String::as_str).filter(|k| !is_setting(k)).collect()
    }
    pub(super) fn motion_props(&self) -> Vec<&str> {
        self.props().into_iter().filter(|p| MOTION_PROPS.contains(p)).collect()
    }
    pub(super) fn entrance(&self) -> bool {
        self.method == "from" || self.method == "fromTo"
    }
    pub(super) fn exit(&self) -> bool {
        (self.method == "to" || self.method == "fromTo")
            && ["opacity", "autoAlpha"].iter().any(|k| self.to.get(*k).and_then(|v| num(v)) == Some(0.0))
    }
    /// A slow push or drift on something already on screen (a camera push 1.00 -> 1.06, a 14 px pan): a `fromTo`
    /// that starts visible, changes scale by at most [`DRIFT_SCALE`] and travels at most [`DRIFT_PX`], over at least
    /// [`DRIFT_MIN_S`]. Linear is the right ease for it, so it is not judged as an entrance.
    pub(super) fn drift(&self) -> bool {
        let get = |o: &Obj, k: &str, dflt: f64| o.get(k).map_or(Some(dflt), |v| num(v));
        let delta = |k: &str, dflt: f64| match (get(&self.from, k, dflt), get(&self.to, k, dflt)) {
            (Some(a), Some(b)) => Some((a - b).abs()),
            _ => None,
        };
        let hidden = ["opacity", "autoAlpha"].iter().any(|k| self.from.get(*k).is_some_and(|v| num(v).is_none_or(|o| o < 1.0)));
        self.method == "fromTo"
            && !hidden
            && self.dur >= DRIFT_MIN_S
            && delta("scale", 1.0).is_some_and(|d| d <= DRIFT_SCALE)
            && ["x", "y", "xPercent", "yPercent"].iter().all(|k| delta(k, 0.0).is_some_and(|d| d <= DRIFT_PX))
    }
    pub(super) fn end(&self) -> Option<f64> {
        Some(self.start? + self.len?)
    }
    pub(super) fn label(&self) -> String {
        self.selector.clone().map_or_else(|| "(computed target)".into(), |s| format!("'{s}'"))
    }
    pub(super) fn count(&self) -> usize {
        self.els.as_ref().map_or(1, |e| e.len().max(1))
    }
    /// Same elements (when both resolve) or the same selector text.
    pub(super) fn same_target(&self, o: &Tween) -> bool {
        match (&self.els, &o.els) {
            (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => a.iter().any(|x| b.contains(x)),
            _ => self.selector.is_some() && self.selector == o.selector,
        }
    }
}

#[derive(Debug, Default, Clone)]
pub(super) struct Timeline {
    pub(super) defaults: Obj,
    pub(super) vars: Obj,
    pub(super) line: usize,
    pub(super) file: usize,
    pub(super) registered: bool,
    pub(super) reg_async: bool,
}

pub(super) static TL_DECL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*=\s*gsap\s*\.\s*timeline\s*\(").unwrap());
pub(super) static TL_ASSIGN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[^\w$.])([A-Za-z_$][\w$]*)\s*=\s*gsap\s*\.\s*timeline\s*\(").unwrap());
pub(super) static CALL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\.\s*(to|from|fromTo|set)\s*\(").unwrap());
pub(super) static REGISTER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"__mosio\s*\.\s*timeline\s*\(\s*([A-Za-z_$][\w$]*)\s*\)").unwrap());
pub(super) static REGISTER_HF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"__timelines\s*\[[^\]]*\]\s*=\s*([A-Za-z_$][\w$]*)").unwrap());
pub(super) static ASYNC_CALL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:\.\s*then|\bsetTimeout|\bsetInterval|\brequestAnimationFrame)\s*\(").unwrap());
pub(super) static AWAIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bawait\b").unwrap());
pub(super) static RANDOM_CALL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"gsap\s*\.\s*utils\s*\.\s*random\s*\(").unwrap());

pub(super) struct Scan {
    pub(super) files: Vec<(String, String)>,
    /// byte offset of every line start, per file
    pub(super) lines: Vec<Vec<usize>>,
    pub(super) scripts: Vec<Js>,
    pub(super) dom: Dom,
    pub(super) tls: BTreeMap<String, Timeline>,
    pub(super) tweens: Vec<Tween>,
    pub(super) uses_delay_frame: bool,
    /// why the scene is too large or complex to analyse
    pub(super) skipped: Option<String>,
}

pub(super) fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0).chain(text.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i + 1)).collect()
}

impl Scan {
    /// 1-based line of byte `abs` of file `file`.
    pub(super) fn line_at(&self, file: usize, abs: usize) -> usize {
        self.lines[file].partition_point(|&s| s <= abs)
    }
    /// 1-based line of byte `off` of script `js`.
    pub(super) fn line(&self, js: usize, off: usize) -> usize {
        let s = &self.scripts[js];
        self.line_at(s.file, s.base + off)
    }
}

pub(super) fn scripts_of(files: &[(String, String)]) -> Vec<Js> {
    let mut out = Vec::new();
    for (fi, (name, text)) in files.iter().enumerate() {
        let bodies: Vec<(usize, &str)> = if name.ends_with(".html") || name.ends_with(".htm") {
            RAW_BLOCK
                .captures_iter(text)
                .filter(|c| {
                    let attrs = c[2].to_ascii_lowercase();
                    c[1].eq_ignore_ascii_case("script")
                        && !attrs.contains("src=")
                        && !attrs.contains("json")
                        && !attrs.contains("importmap")
                })
                .map(|c| {
                    let m = c.get(3).unwrap();
                    (m.start(), m.as_str())
                })
                .collect()
        } else {
            vec![(0, text.as_str())]
        };
        for (base, src) in bodies {
            out.push(Js::new(fi, base, src));
        }
    }
    out
}

/// Which bytes of `js` run after an asynchronous step, so possibly after the first frame was taken: the arguments
/// of `.then(` / timers, and everything from an `await` to the end of its enclosing block. Linear in the script.
pub(super) fn late_code(js: &Js) -> Vec<bool> {
    let sk = js.skel.as_bytes();
    let n = sk.len();
    let mut delta = vec![0i32; n + 1];
    for m in ASYNC_CALL.find_iter(&js.skel) {
        if let Some(c) = close_of(js, m.end() - 1) {
            delta[m.end()] += 1;
            delta[c] -= 1;
        }
    }
    let awaits: Vec<usize> = AWAIT.find_iter(&js.skel).map(|m| m.start()).collect();
    if !awaits.is_empty() {
        // the innermost open bracket around each await (one pass with a stack)
        let mut stack: Vec<usize> = Vec::new();
        let mut next = 0;
        for (i, &c) in sk.iter().enumerate() {
            while next < awaits.len() && awaits[next] == i {
                let end = stack.last().and_then(|&o| close_of(js, o)).unwrap_or(n);
                delta[i] += 1;
                delta[end] -= 1;
                next += 1;
            }
            match c {
                b'(' | b'[' | b'{' if js.pairs[i] != NONE => stack.push(i),
                b')' | b']' | b'}' if js.pairs[i] != NONE => {
                    stack.pop();
                }
                _ => {}
            }
        }
    }
    let mut level = 0i32;
    (0..n)
        .map(|i| {
            level += delta[i];
            level > 0
        })
        .collect()
}

/// The identifier that ends right before `end` (whitespace skipped), and where it starts.
pub(super) fn ident_before(sk: &[u8], end: usize) -> Option<(usize, &str)> {
    let mut e = end;
    while e > 0 && sk[e - 1].is_ascii_whitespace() {
        e -= 1;
    }
    let mut b = e;
    while b > 0 && (sk[b - 1].is_ascii_alphanumeric() || sk[b - 1] == b'_' || sk[b - 1] == b'$') {
        b -= 1;
    }
    if b == e || sk[b].is_ascii_digit() {
        return None;
    }
    Some((b, std::str::from_utf8(&sk[b..e]).ok()?))
}

pub(super) enum Link {
    /// the chain starts at this identifier (`tl`, `gsap`)
    Root(String),
    /// the call before this one in the chain has its `.` here
    Prev(usize),
    /// not a chain this lint follows
    Stop,
}

/// One step back from the call whose `.` is at `dot`.
pub(super) fn chain_link(js: &Js, dot: usize) -> Link {
    let sk = js.skel.as_bytes();
    let mut i = dot;
    while i > 0 && sk[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    if i == 0 {
        return Link::Stop;
    }
    if sk[i - 1] != b')' {
        return ident_before(sk, i).map_or(Link::Stop, |(_, id)| Link::Root(id.to_string()));
    }
    let Some(open) = open_of(js, i - 1) else { return Link::Stop };
    let Some((name_start, name)) = ident_before(sk, open) else { return Link::Stop };
    if !matches!(name, "to" | "from" | "fromTo" | "set" | "add" | "addLabel" | "call" | "play" | "pause") {
        return Link::Stop;
    }
    let mut k = name_start;
    while k > 0 && sk[k - 1].is_ascii_whitespace() {
        k -= 1;
    }
    if k == 0 || sk[k - 1] != b'.' { Link::Stop } else { Link::Prev(k - 1) }
}

/// The receiver of the call whose `.` is at `dot`, following a method chain back to its start. Chains longer than
/// `MAX_CHAIN` links are not analysed. `memo` holds `(receiver, links)` per call already resolved in this script, so
/// a long chain costs one step per call.
pub(super) fn receiver(js: &Js, dot: usize, memo: &mut std::collections::HashMap<usize, Option<(String, usize)>>) -> Option<String> {
    let mut path = Vec::new();
    let mut cur = dot;
    let mut acc = loop {
        if let Some(m) = memo.get(&cur) {
            break m.clone();
        }
        if path.len() >= MAX_CHAIN {
            return None;
        }
        match chain_link(js, cur) {
            Link::Root(name) => {
                memo.insert(cur, Some((name.clone(), 1)));
                break Some((name, 1));
            }
            Link::Prev(prev) => {
                path.push(cur);
                cur = prev;
            }
            Link::Stop => {
                memo.insert(cur, None);
                break None;
            }
        }
    };
    for d in path.into_iter().rev() {
        acc = acc.and_then(|(n, k)| (k < MAX_CHAIN).then_some((n, k + 1)));
        memo.insert(d, acc.clone());
    }
    acc.map(|(n, _)| n)
}

pub(super) fn scan(files: &[(String, String)]) -> Scan {
    let html = files.first().map(|f| f.1.as_str()).unwrap_or("");
    let mut sc = Scan {
        files: files.to_vec(),
        scripts: scripts_of(files),
        dom: Dom::parse(html),
        tls: BTreeMap::new(),
        tweens: Vec::new(),
        uses_delay_frame: false,
        lines: files.iter().map(|(_, t)| line_starts(t)).collect(),
        skipped: None,
    };
    if sc.dom.els.len() > MAX_ELEMENTS {
        sc.skipped = Some(format!("the scene has more than {MAX_ELEMENTS} elements"));
        return sc;
    }
    if let Some(why) = sc.dom.too_complex.clone() {
        sc.skipped = Some(why);
        return sc;
    }
    for (ji, js) in sc.scripts.iter().enumerate() {
        sc.uses_delay_frame |= js.skel.contains("delayFrame(");
        let sk = js.skel.as_bytes();
        for c in TL_DECL.captures_iter(&js.skel).chain(TL_ASSIGN.captures_iter(&js.skel)) {
            let name = c[1].to_string();
            let open = c.get(0).unwrap().end() - 1;
            let vars =
                close_of(js, open).and_then(|cl| split_top(sk, open, cl).first().and_then(|a| parse_obj(js, *a))).unwrap_or_default();
            let defaults = vars.get("defaults").and_then(|d| parse_obj_raw(d)).unwrap_or_default();
            let line = sc.line_at(js.file, js.base + c.get(0).unwrap().start());
            sc.tls.entry(name).or_insert(Timeline { defaults, vars, line, file: ji, ..Default::default() });
        }
    }
    let mut regs = Vec::new();
    for js in &sc.scripts {
        for m in REGISTER.captures_iter(&js.skel).chain(REGISTER_HF.captures_iter(&js.skel)) {
            let at = m.get(0).unwrap().start();
            regs.push((m[1].to_string(), js.late[at]));
        }
    }
    for (name, is_async) in regs {
        if let Some(t) = sc.tls.get_mut(&name) {
            t.registered = true;
            t.reg_async |= is_async;
        }
    }
    let mut tweens = Vec::new();
    let mut selected: BTreeMap<String, Option<Vec<usize>>> = BTreeMap::new();
    for (ji, js) in sc.scripts.iter().enumerate() {
        let sk = js.skel.as_bytes();
        let mut memo = std::collections::HashMap::new();
        for m in CALL.captures_iter(&js.skel) {
            let whole = m.get(0).unwrap();
            let open = whole.end() - 1;
            if js.depth[open] > MAX_CALL_DEPTH {
                continue;
            }
            let Some(tl) = receiver(js, whole.start(), &mut memo) else { continue };
            if tl != "gsap" && !sc.tls.contains_key(&tl) {
                continue;
            }
            if tweens.len() >= MAX_TWEENS {
                sc.skipped = Some(format!("the scene has more than {MAX_TWEENS} tweens"));
                return sc;
            }
            let Some(close) = close_of(js, open) else { continue };
            let args = split_top(sk, open, close);
            let method = m[1].to_string();
            let arg = |i: usize| args.get(i).map(|s| trim_span(sk, *s));
            let Some(t0) = arg(0) else { continue };
            let selector = string_lit(&js.plain[t0.0..t0.1]);
            let (from, to, settings, pos) = match method.as_str() {
                "fromTo" => {
                    let f = arg(1).and_then(|s| parse_obj(js, s)).unwrap_or_default();
                    let t = arg(2).and_then(|s| parse_obj(js, s)).unwrap_or_default();
                    (f, t.clone(), t, arg(3))
                }
                "from" => {
                    let v = arg(1).and_then(|s| parse_obj(js, s)).unwrap_or_default();
                    (v.clone(), Obj::new(), v, arg(2))
                }
                _ => {
                    let v = arg(1).and_then(|s| parse_obj(js, s)).unwrap_or_default();
                    (Obj::new(), v.clone(), v, arg(2))
                }
            };
            let pos = pos.map(|(a, b)| js.plain[a..b].trim().to_string());
            let els = selector.as_deref().and_then(|s| selected.entry(s.to_string()).or_insert_with(|| sc.dom.select(s)).clone());
            let defaults = sc.tls.get(&tl).map(|t| t.defaults.clone()).unwrap_or_default();
            let dur = if method == "set" {
                0.0
            } else {
                settings.get("duration").or(defaults.get("duration")).and_then(|v| num(v)).unwrap_or(GSAP_DEFAULT_DURATION)
            };
            let ease = settings.get("ease").or(defaults.get("ease")).cloned();
            let repeat = settings.get("repeat").and_then(|v| num(v)).map_or(0, |v| v as i64);
            let line = sc.line_at(js.file, js.base + whole.start());
            let mut t = Tween {
                order: (ji, whole.start()),
                file: js.file,
                line,
                tl,
                method,
                selector,
                els,
                from,
                to,
                settings,
                start: None,
                dur,
                len: None,
                stagger: false,
                ease,
                repeat,
                in_async: js.late[whole.start()],
            };
            let n = t.count() as f64;
            let stagger_total = match t.settings.get("stagger") {
                None => 0.0,
                Some(v) => {
                    t.stagger = true;
                    if let Some(each) = num(v) {
                        each * (n - 1.0)
                    } else if let Some(o) = parse_obj_raw(v) {
                        if let Some(a) = o.get("amount").and_then(|x| num(x)) {
                            a
                        } else {
                            o.get("each").and_then(|x| num(x)).unwrap_or(0.0) * (n - 1.0)
                        }
                    } else {
                        0.0
                    }
                }
            };
            let one = t.dur + stagger_total;
            let rd = t.settings.get("repeatDelay").and_then(|v| num(v)).unwrap_or(0.0);
            t.len = match t.repeat {
                r if r < 0 => None,
                r => Some(one * (r as f64 + 1.0) + rd * r as f64),
            };
            tweens.push((t, pos));
        }
    }
    tweens.sort_by_key(|(t, _)| t.order);
    // place every tween on its timeline (GSAP position parameter semantics)
    let mut state: BTreeMap<String, Cursor> = BTreeMap::new();
    for (t, pos) in &mut tweens {
        let delay = t.settings.get("delay").and_then(|v| num(v)).unwrap_or(0.0);
        if t.tl == "gsap" {
            t.start = Some(delay);
            continue;
        }
        let st = state.entry(t.tl.clone()).or_insert(Cursor { end: Some(0.0), prev_start: Some(0.0), prev_end: Some(0.0) });
        let start = match pos.as_deref() {
            None => st.end,
            Some(p) => position(p, st.end, st.prev_start, st.prev_end),
        };
        t.start = start.map(|s| s + delay);
        let e = t.end();
        st.end = match (st.end, e) {
            (Some(a), Some(b)) => Some(a.max(b)),
            _ => None,
        };
        st.prev_start = t.start;
        st.prev_end = e;
    }
    sc.tweens = tweens.into_iter().map(|(t, _)| t).collect();
    sc
}

/// Where the next tween of a timeline goes: the timeline's end and the previous tween's start and end
/// (`None` once they depend on a label or an endless repeat).
pub(super) struct Cursor {
    pub(super) end: Option<f64>,
    pub(super) prev_start: Option<f64>,
    pub(super) prev_end: Option<f64>,
}

/// Parse an object literal given as raw text.
pub(super) fn parse_obj_raw(raw: &str) -> Option<Obj> {
    let js = Js::new(0, 0, raw);
    parse_obj(&js, (0, js.src.len()))
}

/// GSAP position parameter → absolute start (None when it depends on a label or an unknown time).
pub(super) fn position(p: &str, end: Option<f64>, prev_start: Option<f64>, prev_end: Option<f64>) -> Option<f64> {
    if let Some(v) = num(p) {
        // a number literal (a quoted number is a label in GSAP, but nobody names labels "1.2")
        return (!p.trim().starts_with(['"', '\''])).then_some(v);
    }
    let s = string_lit(p)?;
    let s = s.trim();
    let rel = |base: Option<f64>, rest: &str| -> Option<f64> {
        let rest = rest.trim();
        if rest.is_empty() {
            return base;
        }
        let off = if let Some(r) = rest.strip_prefix("+=") {
            num(r)?
        } else if let Some(r) = rest.strip_prefix("-=") {
            -num(r)?
        } else {
            num(rest)?
        };
        Some(base? + off)
    };
    if let Some(r) = s.strip_prefix('<') {
        rel(prev_start, r)
    } else if let Some(r) = s.strip_prefix('>') {
        rel(prev_end, r)
    } else if s.starts_with("+=") || s.starts_with("-=") {
        rel(end, s)
    } else {
        None
    }
}
