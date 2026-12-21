#!/usr/bin/env python3
"""Build the pinned, hash-verified registry pack from a checkout of the platform repo.

  scripts/registry-pack.py --platform DIR --out DIR [--commit SHA] [--font-tgz FILE]... [--font-file FILE]...

Reads vendor/skills/blocks/components/<id>/{<id>.html,registry-item.json}, drops what the licence policy excludes and
writes `registry-pack-<commit8>.tar.gz` (catalogue.json, items/<id>.html, NOTICES/*) plus `registry-pack.lock.json`
(url placeholder, sha256, bytes, counts) for toolchain.lock.json. The archive is byte-reproducible: sorted members,
mtime 0, no owner, gzip without a timestamp. Python standard library only; run it on any machine with the checkout.
"""
import argparse, collections, gzip, hashlib, io, json, os, re, subprocess, sys, tarfile

ALLOWED = {"Apache-2.0", "MIT", "ISC", "BSD-2-Clause", "BSD-3-Clause", "CC0-1.0", "CC0"}
# 12 imitations of real platforms' trade dress (trademark, not copyright): never packed even if a copy appears here
BRAND = {"x-follow-card", "store-badge-lockup", "code-snippet-apple-terminal-pro", "yt-camera-move", "yt-circle-pointer",
         "yt-feather-highlight", "yt-screen-warp", "yt-comment-card", "yt-lcd-background", "yt-logo-intro",
         "yt-prism-title", "yt-vertical-fill"}
# sources whose rights rest on a site's blanket terms, not on the author's licence: unverifiable, excluded
UNVERIFIABLE_TAGS = {"codepen-port"}
# Font files used as they are (sha256 -> family, output file, CSS weight): the Google Fonts latin builds of Geist, which the
# items were designed against. SIL OFL 1.1, Copyright (c) 2023 Vercel, in collaboration with basement.studio.
RAW_FONTS = {
    "19f9c92546aa300c312235e3125af1b81394d8db9a4bc4a425cd5b641d2d54e1": ("Geist", "Geist-Variable.woff2", "100 900", "https://fonts.gstatic.com/s/geist/v5/gyByhwUxId8gMEwcGFU.woff2"),
    "684ad5b531f81d43c1e8c7038262d5db7cdc1f68006e04d6c7769efa8d33c8cc": ("Geist Mono", "GeistMono-Variable.woff2", "100 900", "https://fonts.gstatic.com/s/geistmono/v6/or3nQ6H-1_WfwkMZI_qYFrcdmg.woff2"),
}

# Bundled fonts, all SIL OFL 1.1, from npm packages pinned by tarball hash. A family is bundled when 5 or more items ask
# for it. Each row: family, output file, member in the tarball, CSS weight (a range for a variable font). Latin subset
# for the fontsource packages; Geist is the full file.
FONT_PKGS = {
    # Geist's licence text only: the font files are the Google Fonts builds below (the npm build is about 3% wider, so
    # text set in it wraps and lays out differently from the item as designed)
    "11debd7a72d040f4d751ec490e9a73f35958a8a078baf9d55c1b293b6adfbf00": ("geist 1.5.1 (licence text)", "package/LICENSE.TXT", [], "Geist"),
    "d26710dd38e7217484a1d47ee76c024977ec550548876f26d06ed1844af09a14": ("@fontsource-variable/inter 5.3.0", "package/LICENSE", [
        ("Inter", "Inter-Variable.woff2", "package/files/inter-latin-wght-normal.woff2", "100 900")]),
    "5d9a6609ccc3c3bcba68c5b66981cce7d731bf5bb6e64a2ca6045ab05e527788": ("@fontsource-variable/playfair-display 5.3.0", "package/LICENSE", [
        ("Playfair Display", "PlayfairDisplay-Variable.woff2", "package/files/playfair-display-latin-wght-normal.woff2", "400 900")]),
    "47d1b51d64ed541b7e74f38e9e682a8ff1bbfd1b68bfd7fff74ac9175058e73c": ("@fontsource-variable/space-grotesk 5.3.0", "package/LICENSE", [
        ("Space Grotesk", "SpaceGrotesk-Variable.woff2", "package/files/space-grotesk-latin-wght-normal.woff2", "300 700")]),
    "2f50d55732648330ec8dcb4eef79666ef1131a57e7f0441975657a4b2ff20ba9": ("@fontsource-variable/caveat 5.3.0", "package/LICENSE", [
        ("Caveat", "Caveat-Variable.woff2", "package/files/caveat-latin-wght-normal.woff2", "400 700")]),
    "996fe6368a480c9ce15d4de22a2682b7c40b403718fee2b15e7272f244fd993f": ("@fontsource-variable/jetbrains-mono 5.3.0", "package/LICENSE", [
        ("JetBrains Mono", "JetBrainsMono-Variable.woff2", "package/files/jetbrains-mono-latin-wght-normal.woff2", "100 800")]),
    "9629a2474e2bd73944d83392c856e268193d42c3954455bd6adb3d1ea74aa27a": ("@fontsource-variable/manrope 5.3.0", "package/LICENSE", [
        ("Manrope", "Manrope-Variable.woff2", "package/files/manrope-latin-wght-normal.woff2", "200 800")]),
    "f4779bb12acaaa07dc7dd8da82ab0f61515fea2f30664535f7a249eeb0dd5bcf": ("@fontsource/poppins 5.3.0", "package/LICENSE", [
        ("Poppins", "Poppins-%d.woff2" % w, "package/files/poppins-latin-%d-normal.woff2" % w, str(w)) for w in (400, 500, 600, 700, 800)]),
    "57928e0ee30b9e8a99033cdd5dc74ad06761007b4ad8fc32173e5d9072ba91fa": ("@fontsource/bebas-neue 5.3.0", "package/LICENSE", [
        ("Bebas Neue", "BebasNeue-400.woff2", "package/files/bebas-neue-latin-400-normal.woff2", "400")]),
    "e0cd78cb7aa93e772905297d8d5ad2a3d9eea7a6a12f281a3940a28ec01c19eb": ("@fontsource/space-mono 5.3.0", "package/LICENSE", [
        ("Space Mono", "SpaceMono-%d.woff2" % w, "package/files/space-mono-latin-%d-normal.woff2" % w, str(w)) for w in (400, 700)]),
}
ID = re.compile(r"^[a-z0-9][a-z0-9-]{0,63}$")


# a CSS colour or gradient from a demo page: no quotes, braces, semicolons, url() or angle brackets
BG_OK = re.compile(r"^(?:#[0-9a-fA-F]{3,8}|transparent|(?:rgba?|hsla?|(?:radial|linear|conic)-gradient)\([#a-zA-Z0-9(),.%\s-]{1,200}\))$")


def html_unescape(t):
    return t.replace("&#39;", "'").replace("&quot;", '"').replace("&amp;", "&")


def sha256(b):
    return hashlib.sha256(b).hexdigest()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--platform", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--commit", help="pin (default: HEAD of the checkout)")
    ap.add_argument("--font-file", action="append", default=[], help="a woff2 listed in RAW_FONTS (repeatable)")
    ap.add_argument("--font-tgz", action="append", default=[], help="an npm tarball listed in FONT_PKGS (repeatable; omit: no bundled fonts)")
    a = ap.parse_args()
    commit = a.commit or subprocess.check_output(["git", "-C", a.platform, "rev-parse", "HEAD"], text=True).strip()
    base = os.path.join(a.platform, "vendor/skills/blocks")
    comps = os.path.join(base, "components")
    items, files, excluded = [], {}, collections.Counter()
    for d in sorted(os.listdir(comps)):
        r = json.load(open(os.path.join(comps, d, "registry-item.json")))
        html = open(os.path.join(comps, d, d + ".html"), "rb").read()
        why = None
        if not ID.match(d): why = "bad id"
        elif d in BRAND: why = "brand imitation"
        elif r.get("license") not in ALLOWED: why = "licence " + str(r.get("license"))
        elif UNVERIFIABLE_TAGS & set(r.get("tags", [])): why = "unverifiable source (codepen)"
        elif b"<template>" not in html: why = "not a sub-composition"
        if why:
            excluded[why] += 1
            continue
        demo = open(os.path.join(comps, d, "demo.html"), encoding="utf8").read()
        bgm = re.search(r"#root\s*\{[^}]*?background:\s*([^;]+);", demo)
        vm = re.search(r"data-variable-values='([^']*)'", demo)
        try: dvals = json.loads(html_unescape(vm.group(1))) if vm else {}
        except ValueError: dvals = {}
        dbg = bgm.group(1).strip() if bgm else "#ffffff"
        if not BG_OK.match(dbg): dbg = "#ffffff"
        src = r.get("source", {})
        items.append({
            "id": d, "name": r.get("title", d), "category": r.get("category", "other"), "tags": r.get("tags", []),
            "description": r.get("description", ""), "use_when": r.get("useWhen", []), "avoid_when": r.get("avoidWhen", []),
            "duration": r.get("duration"), "webgl": bool(r.get("webgl")),
            "license": r["license"], "author": r.get("author"), "author_url": r.get("authorUrl"),
            "source": {k: src[k] for k in ("repo", "path", "commit", "url", "technique") if k in src} or {"original": True},
            "variables": [{k: v[k] for k in ("id", "type", "role", "label", "default", "min", "max") if k in v} for v in r.get("variables", [])],
            "demo_background": dbg, "demo_values": dvals,
            "sha256": sha256(html), "bytes": len(html),
        })
        files["items/%s.html" % d] = html
    cats = collections.Counter(i["category"] for i in items)
    fonts = []
    for path in a.font_tgz:
        raw = open(path, "rb").read()
        if sha256(raw) not in FONT_PKGS: sys.exit("%s is not a pinned font package" % path)
        label, lic, rows, *nn = FONT_PKGS[sha256(raw)]
        with tarfile.open(fileobj=io.BytesIO(raw), mode="r:gz") as t:
            for fam, name, member, weight in rows:
                b = t.extractfile(member).read()
                files["fonts/" + name] = b
                fonts.append({"family": fam, "file": name, "weight": weight, "style": "normal", "sha256": sha256(b), "bytes": len(b), "license": "OFL-1.1", "package": label})
            files["NOTICES/OFL-%s.txt" % (nn[0] if nn else rows[0][0]).replace(" ", "")] = t.extractfile(lic).read()
    for path in a.font_file:
        raw = open(path, "rb").read()
        if sha256(raw) not in RAW_FONTS: sys.exit("%s is not a pinned font file" % path)
        fam, name, weight, url = RAW_FONTS[sha256(raw)]
        files["fonts/" + name] = raw
        fonts.append({"family": fam, "file": name, "weight": weight, "style": "normal", "sha256": sha256(raw), "bytes": len(raw), "license": "OFL-1.1", "package": url})
    fonts.sort(key=lambda f: (f["family"], f["file"]))
    cat = {"schema": 1, "fonts": fonts, "platform_commit": commit, "count": len(items), "categories": dict(sorted(cats.items())), "items": items}
    files["catalogue.json"] = (json.dumps(cat, indent=1, ensure_ascii=False) + "\n").encode()
    for name, p in (("NOTICES/THIRD_PARTY.md", "THIRD_PARTY.md"), ("NOTICES/LICENSE", "LICENSE")):
        files[name] = open(os.path.join(base, p), "rb").read()
    os.makedirs(a.out, exist_ok=True)
    out = os.path.join(a.out, "registry-pack-%s.tar.gz" % commit[:8])
    buf = io.BytesIO()
    with gzip.GzipFile(fileobj=buf, mode="wb", mtime=0, compresslevel=9) as gz:
        with tarfile.open(fileobj=gz, mode="w", format=tarfile.PAX_FORMAT) as t:
            for n in sorted(files):
                ti = tarfile.TarInfo(n); ti.size = len(files[n]); ti.mtime = 0; ti.mode = 0o644; ti.uname = ti.gname = ""
                t.addfile(ti, io.BytesIO(files[n]))
    open(out, "wb").write(buf.getvalue())
    lock = {"platform_commit": commit, "file": os.path.basename(out), "sha256": sha256(buf.getvalue()), "bytes": len(buf.getvalue()),
            "items": len(items), "categories": len(cats), "excluded": dict(excluded)}
    json.dump(lock, open(os.path.join(a.out, "registry-pack.lock.json"), "w"), indent=1)
    srcs = collections.Counter((i["source"].get("repo") or "mosio original", i["license"]) for i in items)
    print(json.dumps(lock, indent=1))
    for (r, l), n in sorted(srcs.items(), key=lambda x: -x[1]): print("| %s | %s | %d |" % (r, l, n), file=sys.stderr)


if __name__ == "__main__":
    main()
