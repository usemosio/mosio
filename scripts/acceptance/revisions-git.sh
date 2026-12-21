#!/usr/bin/env bash
# Git bridge acceptance (`mosio git export` / `mosio git import`), through real CLI processes. Run as root in the sandbox.
#   revisions-40 export: the repository passes `git fsck --strict`, has the takes as branches, the tags, one commit per revision, trailers,
#                the same commit ids on a second export (deterministic) and no change on re-export (idempotent)
#   revisions-41 round trip: export then import into a fresh directory gives identical revision ids and tree ids, the same tips and tags,
#                and `mosio fsck` is clean (lfs and inline)
#   revisions-42 lfs: pointer format and object layout (`.git/lfs/objects/aa/bb/<sha256>`) always; with git-lfs installed, `git lfs fsck`
#                and a push to a local LFS server (a python batch API) land every object
#   revisions-43 re-import after one new git commit adds exactly one revision; importing again adds none
#   revisions-44 exclude: .gitignore block and media.manifest.json; an import into an empty project leaves placeholders that `mosio check`
#                flags (E_MEDIA_PLACEHOLDER) and the project's own store restores the media
#   revisions-45 a build without the git-bridge feature still builds and runs the core; the git commands say E_GIT_DISABLED
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
W=/home/mosio/acc-revisions-git; F="$REPO/fixtures"
cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
declare -A R
GC='git -c user.name=Acc -c user.email=acc@example.org'
u "rm -rf $W && mkdir -p $W && cp -r $F/w3-promo $W/p && cd $W && mosio commit p -m base --prompt 'make it pop' --model model-a --author agent:acc/1 > /dev/null"
# media (two different pictures) and a second revision, a tag, a take with its own revision
u "cd $W && mkdir -p p/assets && head -c 3000 /dev/urandom > p/assets/pic.png && mosio commit p -m 'add picture' > /dev/null && mosio tag add p v1 > /dev/null"
u "cd $W && mosio take new p alt --switch > /dev/null && mosio edit p text hook/title 'alt title' > /dev/null && head -c 4000 /dev/urandom > p/assets/pic.png && mosio commit p -m 'alt picture' > /dev/null"
u "cd $W && mosio log p > p-log.json && mosio take list p > p-takes.json && mosio tag list p > p-tags.json"
nrev=$(jq '.revisions | length' $W/p-log.json)
ids() { jq -c '[.revisions[] | {id, tree, message}]' "$1"; }

# R40: export
u "cd $W && mosio git export p r1 --json > e1.json && mosio git export p r2 --json > e2.json && mosio git export p r1 --json > e1b.json"
fsck_rc=$(u "cd $W/r1 && git fsck --strict --no-dangling > /dev/null 2>&1; echo \$?")
heads1=$(u "cd $W/r1 && git rev-parse alt main v1 | tr '\n' ' '"); heads2=$(u "cd $W/r2 && git rev-parse alt main v1 | tr '\n' ' '")
count=$(u "cd $W/r1 && git rev-list --count alt")
tip=$(u "cd $W/r1 && git log -1 --format=%B alt")
if [ "$fsck_rc" = 0 ] && [ "$heads1" = "$heads2" ] && [ "$count" = "$nrev" ] && jq -e '.new_commits == 0' $W/e1b.json >/dev/null \
   && [ "$(u "cd $W/r1 && git branch --format='%(refname:short)' | tr '\n' ' '")" = "alt main " ] && [ "$(u "cd $W/r1 && git tag")" = v1 ] \
   && echo "$tip" | grep -q '^Mosio-Revision: [0-9a-f]\{16\}$'; then R[revisions-40]=PASS; else R[revisions-40]=FAIL; fi
echo "  R40: fsck_rc=$fsck_rc commits=$count/$nrev same_ids=$([ "$heads1" = "$heads2" ] && echo yes || echo NO) re-export_new=$(jq -r .new_commits $W/e1b.json)"

# R41: round trip, lfs (default) and inline
ok41=1
for m in lfs inline; do
  u "cd $W && mosio git export p rt-$m --media $m --inline-cap 4000000000 > /dev/null && mosio git import q-$m rt-$m --json > imp-$m.json && mosio log q-$m > q-$m-log.json && mosio take list q-$m > q-$m-takes.json && mosio tag list q-$m > q-$m-tags.json && mosio fsck q-$m --json > q-$m-fsck.json; echo \$? > q-$m-fsck.rc"
  [ "$(ids $W/p-log.json)" = "$(ids $W/q-$m-log.json)" ] || ok41=0
  [ "$(jq -c '[.takes[] | {name, tip}]' $W/p-takes.json)" = "$(jq -c '[.takes[] | {name, tip}]' $W/q-$m-takes.json)" ] || ok41=0
  [ "$(jq -c . $W/p-tags.json)" = "$(jq -c . $W/q-$m-tags.json)" ] || ok41=0
  [ "$(cat $W/q-$m-fsck.rc)" = 0 ] || ok41=0
  jq -e '.placeholders == 0' $W/imp-$m.json >/dev/null || ok41=0
done
if [ "$ok41" = 1 ]; then R[revisions-41]=PASS; else R[revisions-41]=FAIL; fi
echo "  R41: lfs ids_equal=$([ "$(ids $W/p-log.json)" = "$(ids $W/q-lfs-log.json)" ] && echo yes || echo NO) inline ids_equal=$([ "$(ids $W/p-log.json)" = "$(ids $W/q-inline-log.json)" ] && echo yes || echo NO)"

# R42: lfs pointers, objects, and (when git-lfs is available) a real push
ptr=$(u "cd $W/rt-lfs && cat assets/pic.png")
oid=$(echo "$ptr" | sed -n 's/^oid sha256://p'); sz=$(echo "$ptr" | sed -n 's/^size //p')
objfile="$W/rt-lfs/.git/lfs/objects/${oid:0:2}/${oid:2:2}/$oid"
layout=0
if [ "$(echo "$ptr" | head -1)" = "version https://git-lfs.github.com/spec/v1" ] && [ -f "$objfile" ] && [ "$(sha256sum < $objfile | cut -d' ' -f1)" = "$oid" ] && [ "$(stat -c %s $objfile)" = "$sz" ] \
   && grep -q '^\*\.png filter=lfs' $W/rt-lfs/.gitattributes; then layout=1; fi
lfs_note="git-lfs not available: pointer format and object layout checked only"
lfs_ok=1
if ! command -v git-lfs >/dev/null 2>&1; then apt-get install -y git-lfs >/dev/null 2>&1 || true; fi
if ! command -v git-lfs >/dev/null 2>&1 && [ -n "${CI:-}" ]; then
  # CI must never skip the real push: a missing git-lfs is a failure, not a note
  lfs_ok=0; lfs_note="git-lfs MISSING in CI (CI=$CI): the push check cannot be skipped"
fi
if command -v git-lfs >/dev/null 2>&1; then
  lfs_note="git-lfs $(git lfs version | cut -d' ' -f1)"
  cat > $W/lfs-server.py <<'PY'
import hashlib, http.server, json, os, sys
store, port = sys.argv[1], int(sys.argv[2])
os.makedirs(store, exist_ok=True)
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def _json(self, code, obj):
        b = json.dumps(obj).encode()
        self.send_response(code); self.send_header("Content-Type", "application/vnd.git-lfs+json"); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_POST(self):
        n = int(self.headers.get("Content-Length", 0)); req = json.loads(self.rfile.read(n) or b"{}")
        objs = []
        for o in req.get("objects", []):
            href = "http://127.0.0.1:%d/o/%s" % (port, o["oid"])
            if req.get("operation") == "upload":
                objs.append({"oid": o["oid"], "size": o["size"], "actions": {} if os.path.exists(os.path.join(store, o["oid"])) else {"upload": {"href": href}}})
            else:
                objs.append({"oid": o["oid"], "size": o["size"], "actions": {"download": {"href": href}}})
        self._json(200, {"transfer": "basic", "objects": objs})
    def do_PUT(self):
        oid = self.path.rsplit("/", 1)[1]; n = int(self.headers.get("Content-Length", 0)); data = self.rfile.read(n)
        if hashlib.sha256(data).hexdigest() != oid:
            self.send_response(422); self.end_headers(); return
        open(os.path.join(store, oid), "wb").write(data); self.send_response(200); self.send_header("Content-Length", "0"); self.end_headers()
    def do_GET(self):
        p = os.path.join(store, self.path.rsplit("/", 1)[1])
        if not os.path.exists(p): self.send_response(404); self.end_headers(); return
        d = open(p, "rb").read(); self.send_response(200); self.send_header("Content-Length", str(len(d))); self.end_headers(); self.wfile.write(d)
http.server.HTTPServer(("127.0.0.1", port), H).serve_forever()
PY
  chmod o+r $W/lfs-server.py
  u "cd $W && (python3 lfs-server.py $W/lfs-store 8765 > lfs-server.log 2>&1 &) ; sleep 1; rm -rf remote.git; git init -q --bare remote.git"
  u "cd $W/rt-lfs && git lfs install --local > /dev/null 2>&1; git config lfs.url http://127.0.0.1:8765/ && git remote add origin $W/remote.git && git lfs fsck > $W/lfs-fsck.log 2>&1; echo \$? > $W/lfs-fsck.rc; git lfs push --all origin > $W/lfs-push.log 2>&1; echo \$? > $W/lfs-push.rc"
  want=$(cd $W/rt-lfs/.git/lfs/objects && find . -type f | wc -l); got=$(ls $W/lfs-store 2>/dev/null | wc -l)
  [ "$(cat $W/lfs-fsck.rc)" = 0 ] && [ "$(cat $W/lfs-push.rc)" = 0 ] && [ "$want" -ge 2 ] && [ "$want" = "$got" ] || lfs_ok=0
  pkill -f "lfs-server.py $W/lfs-store" 2>/dev/null || true
  lfs_note="$lfs_note fsck_rc=$(cat $W/lfs-fsck.rc) push_rc=$(cat $W/lfs-push.rc) objects=$want pushed=$got"
fi
if [ "$layout" = 1 ] && [ "$lfs_ok" = 1 ]; then R[revisions-42]=PASS; else R[revisions-42]=FAIL; fi
echo "  R42: layout=$layout $lfs_note"

# R43: one new git commit is one new revision
before=$(ls $W/q-lfs/.mosio/revs/*.json | wc -l)
u "cd $W/rt-lfs && printf '\n<!-- from git -->\n' >> scenes/01-hook.html && git add -A && $GC commit -q -m 'edit in git' && cd $W && mosio git import q-lfs rt-lfs --json > imp43.json && mosio git import q-lfs rt-lfs --json > imp43b.json"
after=$(ls $W/q-lfs/.mosio/revs/*.json | wc -l)
if jq -e '.new_commits == 1 and .new_revisions == 1' $W/imp43.json >/dev/null && jq -e '.new_commits == 0 and .new_revisions == 0' $W/imp43b.json >/dev/null && [ "$after" = $((before + 1)) ]; then R[revisions-43]=PASS; else R[revisions-43]=FAIL; fi
echo "  R43: first=$(jq -c '{new_commits,new_revisions}' $W/imp43.json) again=$(jq -c '{new_commits,new_revisions}' $W/imp43b.json) records $before -> $after"

# R44: exclude
u "cd $W && mosio git export p rx --media exclude > /dev/null && mosio git import qx rx --json > impx.json; mosio git import p rx --json > impx2.json"
fsck_x=$(u "cd $W/rx && git fsck --strict --no-dangling > /dev/null 2>&1; echo \$?")
# a placeholder only shows in a working tree: check out the imported take main
u "cd $W && mosio take switch qx main --discard > /dev/null 2>&1; mosio check qx > checkx2.json; echo \$? > checkx2.rc"
if [ "$fsck_x" = 0 ] && [ ! -e $W/rx/assets/pic.png ] && grep -q 'assets/pic.png' $W/rx/media.manifest.json && grep -q '^/assets/pic.png' $W/rx/.gitignore \
   && jq -e '.placeholders >= 1' $W/impx.json >/dev/null && jq -e '[.reports[].errors[]? | select(.code == "E_MEDIA_PLACEHOLDER")] | length >= 1' $W/checkx2.json >/dev/null \
   && jq -e '.placeholders == 0' $W/impx2.json >/dev/null; then R[revisions-44]=PASS; else R[revisions-44]=FAIL; fi
echo "  R44: fsck_rc=$fsck_x placeholders=$(jq -r .placeholders $W/impx.json) check_flags=$(jq '[.reports[].errors[]? | select(.code == "E_MEDIA_PLACEHOLDER")] | length' $W/checkx2.json) own_store_placeholders=$(jq -r .placeholders $W/impx2.json)"

# R45: feature off still builds the core
cargo build --locked --no-default-features --target-dir target/nogit 2>&1 | tail -1
u "cd $W && $REPO/target/nogit/debug/mosio git export p rnog > nog.json 2>&1; mosio status p > /dev/null; $REPO/target/nogit/debug/mosio status p > nog-status.json 2>&1; echo \$? > nog-status.rc"
if jq -e '.code == "E_GIT_DISABLED"' $W/nog.json >/dev/null && [ "$(cat $W/nog-status.rc)" = 0 ]; then R[revisions-45]=PASS; else R[revisions-45]=FAIL; fi
echo "  R45: git export on a build without the feature: $(jq -r .code $W/nog.json), status rc=$(cat $W/nog-status.rc)"

for k in revisions-40 revisions-41 revisions-42 revisions-43 revisions-44 revisions-45; do echo "== $k ${R[$k]}"; done
jq -n '$ARGS.named' --arg R40 "${R[revisions-40]}" --arg R41 "${R[revisions-41]}" --arg R42 "${R[revisions-42]}" --arg R43 "${R[revisions-43]}" \
  --arg R44 "${R[revisions-44]}" --arg R45 "${R[revisions-45]}" > /tmp/acc-revisions-git.json
cp /tmp/acc-revisions-git.json $W/summary.json
! grep -q FAIL $W/summary.json
