#!/usr/bin/env python3
"""Publish the fonts the legacy registry pack bundles as `mosio:font` items, and make the scene items that ask for one
depend on it, so `mosio registry add @mosio/<scene>` installs the same files and @font-face as the bare-id add.

  scripts/registry-font-items.py --pack DIR --registry DIR

--pack      the unpacked legacy pack (catalogue.json, fonts/*.woff2, NOTICES/OFL-*.txt)
--registry  the registry folder (registry.json and <name>.json), e.g. registry/mosio/

Writes font-<family>.json per bundled family (woff2 files base64 in the item, licence text beside them; the item hash is
over the base64 text as written, see docs/REGISTRY.md), merges them into registry.json by name, and sets
registryDependencies on each scene item whose HTML requests a bundled family from a font service (the same links the
importer reads). Deterministic and idempotent; it never touches another item's fields.
"""
import argparse, base64, hashlib, json, os, re, sys
from urllib.parse import unquote_plus

LINK = re.compile(r"<link\b[^>]*(?:fonts\.googleapis\.com|fonts\.gstatic\.com)[^>]*>", re.S)
FAMILY = re.compile(r'family=([^&:;"]+)')
# licence text file per family (pack NOTICES/)
LICENCE_FILE = {"Geist": "OFL-Geist.txt", "Geist Mono": "OFL-Geist.txt"}


def item_sha(files):
    h = hashlib.sha256()
    for f in sorted(files, key=lambda f: f["path"].encode()):
        h.update(f["path"].encode()); h.update(b"\0"); h.update(f["content"].encode()); h.update(b"\0")
    return h.hexdigest()


def slug(family):
    return "font-" + re.sub(r"[^a-z0-9]+", "-", family.lower()).strip("-")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--pack", required=True)
    ap.add_argument("--registry", required=True)
    a = ap.parse_args()
    cat = json.load(open(os.path.join(a.pack, "catalogue.json")))
    fams = {}
    for f in cat["fonts"]:
        fams.setdefault(f["family"], []).append(f)
    notices = os.path.join(a.pack, "NOTICES")
    new_index = []
    for fam, faces in sorted(fams.items()):
        name = slug(fam)
        files, fdefs = [], []
        compact = fam.replace(" ", "")
        lic = LICENCE_FILE.get(fam, "OFL-%s.txt" % compact)
        lp = os.path.join(notices, lic)
        if not os.path.isfile(lp):
            sys.exit("no licence text %s for %s" % (lic, fam))
        files.append({"path": "LICENSE.txt", "role": "license", "content": open(lp, encoding="utf8").read()})
        for f in sorted(faces, key=lambda f: f["file"]):
            raw = open(os.path.join(a.pack, "fonts", f["file"]), "rb").read()
            if hashlib.sha256(raw).hexdigest() != f["sha256"]:
                sys.exit("%s does not match the catalogue" % f["file"])
            files.append({"path": "fonts/" + f["file"], "role": "font", "encoding": "base64", "content": base64.b64encode(raw).decode()})
            fdefs.append({"path": "fonts/" + f["file"], "weight": f["weight"], "style": f.get("style", "normal")})
        doc = {"name": name, "type": "mosio:font", "version": "1.0.0", "license": faces[0]["license"], "author": "The %s Project Authors" % fam,
               "source": {"package": faces[0]["package"]}, "family": fam, "faces": fdefs, "files": files, "sha256": item_sha(files)}
        with open(os.path.join(a.registry, name + ".json"), "w", encoding="utf8") as o:
            json.dump(doc, o, ensure_ascii=False, indent=1); o.write("\n")
        new_index.append({"name": name, "type": "mosio:font", "title": fam, "description": "%s, bundled as woff2 (%d file%s, %s). Scenes that need it list it in registryDependencies." % (
            fam, len(faces), "s" if len(faces) > 1 else "", faces[0]["license"]), "tags": ["font"], "version": "1.0.0", "license": faces[0]["license"]})
    # scene items: registryDependencies from the families their HTML requests
    reg_path = os.path.join(a.registry, "registry.json")
    reg = json.load(open(reg_path))
    bundled = {f: slug(f) for f in fams}
    touched = 0
    for it in reg["items"]:
        if it["type"] != "mosio:scene":
            continue
        p = os.path.join(a.registry, it["name"] + ".json")
        d = json.load(open(p))
        html = "".join(f["content"] for f in d["files"] if f["role"] in ("source", "scene"))
        # the importer reads the links inside the <template> only
        a_, b_ = html.find("<template"), html.rfind("</template>")
        html = html[a_:b_] if 0 <= a_ < b_ else html
        want = set()
        for link in LINK.findall(html):
            for m in FAMILY.findall(link.replace("&amp;", "&")):
                fam = unquote_plus(m)
                if fam in bundled:
                    want.add("@mosio/" + bundled[fam])
        deps = sorted(want)
        if deps != d.get("registryDependencies", []) and (deps or "registryDependencies" in d):
            if deps: d["registryDependencies"] = deps
            else: del d["registryDependencies"]
            with open(p, "w", encoding="utf8") as o:
                json.dump(d, o, ensure_ascii=False, indent=1); o.write("\n")
            touched += 1
    reg["items"] = [i for i in reg["items"] if i["type"] != "mosio:font"] + sorted(new_index, key=lambda i: i["name"])
    with open(reg_path, "w", encoding="utf8") as o:
        json.dump(reg, o, ensure_ascii=False, indent=2); o.write("\n")
    print("%d font items, %d scene items now list a font dependency" % (len(new_index), touched))


if __name__ == "__main__":
    main()
