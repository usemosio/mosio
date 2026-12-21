#!/usr/bin/env python3
"""Keep docs/ERROR-CODES.md in step with the E_ codes the source emits.

  scripts/check-error-codes.py          fail if the docs and the source drift
  scripts/check-error-codes.py --write  regenerate the table in docs/ERROR-CODES.md

Rust sources are tokenised (comments dropped, `#[cfg(test)]` modules skipped, string literals and identifiers
both counted, so `AgentError::new(E_X, ..)` constants are seen). TypeScript, JavaScript and Python sources outside
tests are scanned by pattern. Every other E_ code named in docs/ or README.md must be emitted, or listed in
RESERVED below with a reason.
"""
import glob, os, re, subprocess, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DOC = os.path.join(ROOT, "docs", "ERROR-CODES.md")
CODE = re.compile(r"\bE_[A-Z0-9]+(?:_[A-Z0-9]+)*\b")
# Named in docs but not emitted by any source file in this repository.
RESERVED = {
    "E_CODE": "placeholder in an error-handling comparison, not a real code",
    "E_CLIP_STATE": "thrown by the t3-clip-tweak fixture scene (fixtures/3d) to fail a frame that depends on earlier frames; not emitted by the engine",
    "E_HUB_CONFLICT": "proposed in docs/design/HUB.md; the Hub is not implemented yet",
    "E_HUB_DEVICE_EXPIRED": "proposed in docs/design/HUB.md; the Hub is not implemented yet",
    "E_HUB_EXISTS": "proposed in docs/design/HUB.md; the Hub is not implemented yet",
    "E_HUB_PROTECTED": "proposed in docs/design/HUB.md; the Hub is not implemented yet",
    "E_HUB_STATE": "proposed in docs/design/HUB.md; the Hub is not implemented yet",
    "E_HUB_UNAVAILABLE": "proposed in docs/design/HUB.md; the Hub is not implemented yet",
    "E_REGISTRY_PUBLISH_VERSION_EXISTS": "returned by the cloud registry when a version is published twice; the CLI passes the server's code through",
    "E_RENDER_QUEUE_TIMEOUT": "proposed in docs/design/HUB.md; the Hub is not implemented yet",
}
BEGIN, END = "<!-- codes:begin -->", "<!-- codes:end -->"


def _publish_excluded():
    """Paths scripts/publish-fresh.sh leaves out of the public tree: skipped here, so the table is the same in both trees."""
    try:
        lines = open(os.path.join(ROOT, "scripts", "publish-exclude.txt"), encoding="utf-8").read().split("\n")
    except FileNotFoundError:
        return ()
    return tuple(l.strip() for l in lines if l.strip() and not l.lstrip().startswith("#"))


EXCLUDED = _publish_excluded()


def excluded(rel):
    rel = rel.replace(os.sep, "/")
    return any(rel == e or (e.endswith("/") and rel.startswith(e)) for e in EXCLUDED)


def rust_tokens(src):
    """Yield (kind, text, pos) for comments, strings, braces and identifiers."""
    i, n = 0, len(src)
    raw = re.compile(r'b?r(#*)"')
    while i < n:
        if src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            yield "comment", src[i:j], i
            i = j
        elif src.startswith("/*", i):
            d, j = 1, i + 2
            while j < n and d:
                if src.startswith("/*", j):
                    d, j = d + 1, j + 2
                elif src.startswith("*/", j):
                    d, j = d - 1, j + 2
                else:
                    j += 1
            yield "comment", src[i:j], i
            i = j
        elif (m := raw.match(src, i)) and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")):
            end = '"' + m.group(1)
            j = src.find(end, m.end())
            j = n if j < 0 else j
            yield "string", src[m.end():j], i
            i = j + len(end)
        elif src[i] == '"':
            j = i + 1
            while j < n and src[j] != '"':
                j += 2 if src[j] == "\\" else 1
            yield "string", src[i + 1:j], i
            i = j + 1
        elif src[i] == "'":
            m = re.compile(r"'(\\.[^']*|[^\\'])'").match(src, i)
            i = m.end() if m else i + 1  # char literal, else a lifetime
        elif src[i] in "{}":
            yield "brace", src[i], i
            i += 1
        elif src[i].isalpha() or src[i] == "_":
            m = re.compile(r"[A-Za-z_][A-Za-z0-9_]*").match(src, i)
            yield "ident", m.group(0), i
            i = m.end()
        else:
            i += 1


def rust_codes(path, src):
    """code -> message hint, for emitted codes outside `#[cfg(test)]` modules."""
    out = {}
    toks = list(rust_tokens(src))
    skip_until, depth, pending, stack = -1, 0, False, []
    cfg_test = re.compile(r"#\[cfg\(test\)\]\s*(?:pub(?:\([a-z]+\))?\s+)?mod\s+\w+\s*$")
    for k, (kind, text, pos) in enumerate(toks):
        if kind == "brace":
            if text == "{":
                if not stack and cfg_test.search(src[max(0, pos - 80):pos]) is not None:
                    pending = True
                stack.append(pending and not stack)
                pending = False
                if stack[-1]:
                    skip_until = len(stack)
            else:
                if stack and stack.pop() and skip_until == len(stack) + 1:
                    skip_until = -1
            continue
        if skip_until != -1 or kind == "comment":
            continue
        for c in CODE.findall(text):
            if kind == "string":
                m = re.search(re.escape(c) + r":\s*([^\"{\\]*)", text)
                hint = m.group(1).strip() if m else ""
            else:
                hint = ""
            if c not in out or (hint and not out[c]):
                out[c] = hint
    return out


def collect():
    """code -> (language, file, hint)."""
    emitted = {}
    try:
        files = subprocess.run(["git", "ls-files"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.split("\n")
    except (subprocess.CalledProcessError, FileNotFoundError):  # a source export without .git
        files = [os.path.relpath(os.path.join(d, n), ROOT) for d, ds, ns in os.walk(ROOT) for n in ns
                 if not {"target", "node_modules", ".git"} & set(d.split(os.sep))]
    for f in sorted(files):
        if not f or "node_modules" in f or "fixtures/" in f or f.endswith("check-error-codes.py") or excluded(f):
            continue
        p = os.path.join(ROOT, f)
        if f.startswith("crates/") and f.endswith(".rs") and "/src/" in f and not f.endswith("_tests.rs") and not f.endswith("/tests.rs"):
            for c, h in rust_codes(f, open(p).read()).items():
                emitted.setdefault(c, ("Rust", f, h))
                if h and not emitted[c][2]:
                    emitted[c] = ("Rust", emitted[c][1], h)
        elif re.search(r"\.(ts|tsx|js|mjs|py)$", f) and not re.search(r"(\.test\.|\.spec\.|(^|/)(tests?|testdata|e2e)/|[-_.]tests?\.|(^|/)tests?[-_.]|e2e)", f):
            if f.startswith(("docs/", "skills/", "showcase/")):
                continue
            for c in set(CODE.findall(open(p).read())):
                emitted.setdefault(c, ("TypeScript" if not f.endswith(".py") else "Python", f, ""))
    return {c: v for c, v in emitted.items() if not c.endswith("_")}


def doc_mentions():
    out = {}
    for f in glob.glob(os.path.join(ROOT, "docs", "**", "*.md"), recursive=True) + [os.path.join(ROOT, "README.md")]:
        if f == DOC or excluded(os.path.relpath(f, ROOT)):
            continue
        for c in CODE.findall(open(f).read()):
            out.setdefault(c, os.path.relpath(f, ROOT))
    return out


def render(emitted):
    rows = ["| Code | Raised by | Message |", "|---|---|---|"]
    for c in sorted(emitted):
        lang, f, hint = emitted[c]
        hint = hint.replace("|", "\\|")[:90]
        rows.append(f"| `{c}` | `{f}` | {hint} |")
    return "\n".join(rows)


def main():
    emitted = collect()
    if "--write" in sys.argv:
        text = open(DOC).read()
        a, b = text.index(BEGIN) + len(BEGIN), text.index(END)
        open(DOC, "w").write(text[:a] + "\n" + render(emitted) + "\n" + text[b:])
        print(f"wrote {len(emitted)} codes")
        return 0
    text = open(DOC).read()
    a, b = text.index(BEGIN) + len(BEGIN), text.index(END)
    documented = set(CODE.findall(text[a:b]))
    errs = []
    for c in sorted(set(emitted) - documented):
        errs.append(f"{c} is emitted ({emitted[c][1]}) but missing from docs/ERROR-CODES.md; run scripts/check-error-codes.py --write")
    for c in sorted(documented - set(emitted)):
        errs.append(f"{c} is listed in docs/ERROR-CODES.md but no source emits it; run --write")
    for c, f in sorted(doc_mentions().items()):
        if c not in emitted and c not in RESERVED:
            errs.append(f"{c} is named in {f} but no source emits it; fix the doc or add it to RESERVED with a reason")
    for c in sorted(set(RESERVED) & set(emitted)):
        errs.append(f"{c} is in RESERVED but is now emitted; remove it from RESERVED")
    for e in errs:
        print("error-codes:", e)
    if not errs:
        print(f"error-codes: ok ({len(emitted)} codes)")
    return 1 if errs else 0


if __name__ == "__main__":
    sys.exit(main())
