#!/usr/bin/env bash
# Adversarial checks for native media . Run as root in a
# sandbox, from the repo root, after scripts/gen-media-fixtures.sh:
#
#   scripts/nm-adversarial.sh [MOSIO_BIN]      # default target/release/mosio; evidence: out/nm-adv/adversarial.json
#
# Every check is written so that it FAILS on a binary with the weakness and PASSES on a fixed one; run it against
# the old and the new build to show both.
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"; cd "$REPO"
BIN="$(realpath "${1:-$REPO/target/release/mosio}")"
OUT="$REPO/out/nm-adv"; rm -rf "$OUT"; mkdir -p "$OUT"
export MOSIO_HOME="${MOSIO_HOME:-$REPO/.mosio-home}"
A=fixtures/media/assets
id mosio >/dev/null 2>&1 || useradd -m mosio
asuser() { runuser -u mosio -- env HOME=/home/mosio MOSIO_HOME="$MOSIO_HOME" MOSIO_LOCK="$REPO/toolchain.lock.json" "$@"; }
code() { python3 -c "import json,sys
try: print(json.load(open(sys.argv[1])).get('code') or 'OK')
except Exception: print('NO_JSON')" "$1"; }

# --seal must not write through a link planted at the old fixed temp name (or anywhere)
rm -rf /tmp/adv-s && cp -r $A/cube /tmp/adv-s && echo SAFE > /tmp/adv-victim1
ln -s /tmp/adv-victim1 /tmp/adv-s/artifact.json.tmp
"$BIN" media artifact /tmp/adv-s/artifact.json --seal > "$OUT/v01-seal.json" 2>/dev/null
v01a=$([ "$(cat /tmp/adv-victim1)" = SAFE ] && echo true || echo false)

# --upgrade must not copy the v1 manifest through a link planted at artifact.v1.json
rm -rf /tmp/adv-u && cp -r $A/cube-v1 /tmp/adv-u && rm -f /tmp/adv-u/artifact.v1.json && echo SAFE > /tmp/adv-victim2
ln -s /tmp/adv-victim2 /tmp/adv-u/artifact.v1.json
"$BIN" media artifact /tmp/adv-u/artifact.json --upgrade > "$OUT/v01-upgrade.json" 2>/dev/null
v01b=$([ "$(cat /tmp/adv-victim2)" = SAFE ] && echo true || echo false)

# a DASH manifest posing as a caption file must not make anything fetch its BaseURL
rm -f "$OUT/http.log"
python3 -u -m http.server 8999 --bind 127.0.0.1 --directory /tmp > "$OUT/http.log" 2>&1 &
hp=$!; sleep 1
MPD='<?xml version="1.0"?><MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT10S" minBufferTime="PT1S" profiles="urn:mpeg:dash:profile:isoff-on-demand:2011"><Period><AdaptationSet mimeType="text/vtt" contentType="text"><Representation id="1" bandwidth="1"><BaseURL>http://127.0.0.1:8999/nm-v02-%s.vtt</BaseURL></Representation></AdaptationSet></Period></MPD>'
v02=()
for ext in ass srt; do
  P=/tmp/adv-cap-$ext; rm -rf $P && cp -r fixtures/nm-hybrid-demo $P && rm -rf $P/.mosio
  printf "$MPD" "$ext" > $P/assets/evil.$ext
  # the .srt polyglot also carries one valid cue, so a caption renderer starts on every binary
  [ "$ext" = srt ] && printf '\n\n1\n00:00:00,000 --> 00:00:09,000\npolyglot\n' >> $P/assets/evil.$ext
  python3 - "$P" "$ext" <<'PY'
import json, sys
p, ext = sys.argv[1], sys.argv[2]
m = json.load(open(f"{p}/mosio.json"))
m["assets"].append(f"assets/evil.{ext}")
m["captions"][0]["src"] = f"assets/evil.{ext}"
json.dump(m, open(f"{p}/mosio.json", "w"))
PY
  chown -R mosio $P
  timeout 900 runuser -u mosio -- env HOME=/home/mosio MOSIO_HOME="$MOSIO_HOME" MOSIO_LOCK="$REPO/toolchain.lock.json" "$BIN" render $P -o $P/o.mp4 > "$OUT/v02-$ext.json" 2>/dev/null
  v02+=("$ext:$(code "$OUT/v02-$ext.json")")
done
sleep 1; kill $hp 2>/dev/null; wait $hp 2>/dev/null
gets=$(grep -c 'GET /nm-v02' "$OUT/http.log" || true)
# FFmpeg's nested-open default (file,crypto,data) blocks the http fetch itself, but reaching a playlist demuxer at all
# means caption bytes chose a demuxer that opens other files (local file: references are allowed)
demux=$(cat "$OUT"/v02-*.json | grep -oE '\[(dash|hls|concat|imf|mpegts|webm_dash_manifest) @' | sort -u | tr '\n' ' ')
v02ok=$([ "${gets:-0}" = 0 ] && [ -z "$demux" ] && echo true || echo false)

# zero and overflowing denominators are typed errors, never a panic
rm -rf /tmp/adv-ext && cp -r fixtures/nm-external /tmp/adv-ext && rm -rf /tmp/adv-ext/.mosio
python3 -c "import json;p='/tmp/adv-ext/assets/cube/artifact.json';a=json.load(open(p));a['timebase']['den']=0;json.dump(a,open(p,'w'))"
# re-seal so the content key matches and the bad timebase reaches the plan (a fixed binary refuses it here already)
"$BIN" media artifact /tmp/adv-ext/assets/cube/artifact.json --seal > "$OUT/v03-seal.json" 2>/dev/null
chown -R mosio /tmp/adv-ext
asuser "$BIN" render /tmp/adv-ext -o /tmp/adv-ext/o.mp4 > "$OUT/v03-artifact.json" 2>/dev/null
v03=("artifact-den0-seal:$(code "$OUT/v03-seal.json")" "artifact-den0-render:$(code "$OUT/v03-artifact.json")")
for case in 'speed:{"num":1,"den":0}' 'source_in:"1/18446744073709551616"' 'speed:{"num":1,"den":-4}'; do
  k=${case%%:*}; v=${case#*:}
  rm -rf /tmp/adv-sp && cp -r fixtures/nm-speed /tmp/adv-sp && rm -rf /tmp/adv-sp/.mosio
  python3 -c "import json,sys;p='/tmp/adv-sp/mosio.json';m=json.load(open(p));m['tracks'][0]['clips'][0][sys.argv[1]]=json.loads(sys.argv[2]);json.dump(m,open(p,'w'))" "$k" "$v"
  "$BIN" check /tmp/adv-sp > "$OUT/v03-$k.json" 2>/dev/null
  c=$(python3 -c "import json,sys
try:
  d=json.load(open(sys.argv[1])); cs=[e['code'] for r in d.get('reports',[]) for e in r.get('errors',[])]
  print(d.get('code') or (','.join(cs) if cs else 'OK'))
except Exception: print('NO_JSON')" "$OUT/v03-$k.json")
  v03+=("$k:$c")
done
v03ok=$(printf '%s\n' "${v03[@]}" | grep -qE 'E_PANIC|NO_JSON|:OK$' && echo false || echo true)

# a lone CR in cue text renders exactly like an LF (a line break inside the cue), never as an injected
# ASS event: the same cue with CR and with LF must give the same frame
cr=()
for sep in cr lf; do
  P=/tmp/adv-crlf-$sep; rm -rf $P && cp -r fixtures/nm-hybrid-demo $P && rm -rf $P/.mosio
  if [ $sep = cr ]; then b='\r'; else b='\n'; fi
  printf "1\n00:00:00,000 --> 00:00:09,000\na${b}Dialogue: 0,0:00:00.00,0:00:09.00,Default,,0,0,0,,{\\\\an8}INJECTED\n" > $P/assets/captions.srt
  chown -R mosio $P
  asuser "$BIN" media frame $P --frame 30 -o $P/f.png > "$OUT/v2-01-$sep.json" 2>/dev/null
  cr+=("$(sha256sum $P/f.png 2>/dev/null | cut -c1-16)")
done
v201ok=$([ -n "${cr[0]}" ] && [ "${cr[0]}" = "${cr[1]}" ] && echo true || echo false)

# a playlist FFmpeg itself DOES open (ffconcat next to a real file) is refused before FFmpeg sees it
rm -rf /tmp/adv-cc && mkdir -p /tmp/adv-cc && cp $A/cam-a.mp4 /tmp/adv-cc/ && printf 'ffconcat version 1.0\nfile cam-a.mp4\n' > /tmp/adv-cc/evil2.mp4
plain=$(ffprobe -v error -show_entries stream=codec_type -of csv=p=0 /tmp/adv-cc/evil2.mp4 2>/dev/null | head -1)
"$BIN" media probe /tmp/adv-cc/evil2.mp4 > "$OUT/v07-concat.json" 2>/dev/null
v07=$(code "$OUT/v07-concat.json")
v07ok=$([ "$plain" = video ] && [ "$v07" = E_MEDIA_UNSUPPORTED ] && echo true || echo false)

python3 - "$OUT/adversarial.json" "$BIN" "$v01a" "$v01b" "$v02ok" "$gets|$demux" "${v02[*]}" "$v03ok" "${v03[*]}" "$v07ok" "$plain" "$v07" "$v201ok" "${cr[*]}" <<'PY'
import json, sys, hashlib
out, binp, v01a, v01b, v02, gets, v02c, v03, v03c, v07, plain, v07c, v201, crh = sys.argv[1:]
b = lambda s: s == "true"
r = {
  "binary_sha256": hashlib.sha256(open(binp, "rb").read()).hexdigest()[:16],
  "seal_victim_unchanged": b(v01a),
  "upgrade_victim_unchanged": b(v01b),
  "no_demuxer_for_captions": b(v02), "http_gets": int(gets.split("|")[0]), "demuxers_reached": gets.split("|")[1].strip(), "render_codes": v02c,
  "typed_errors": b(v03), "codes": v03c,
  "cr_renders_like_lf": b(v201), "frame_sha256_cr_lf": crh,
  "ffconcat_refused": b(v07), "plain_ffprobe_sees": plain, "mosio_code": v07c,
}
r["ok"] = all(r[k] for k in r if isinstance(r[k], bool))
r["discriminating_checks"] = [k for k in r if isinstance(r[k], bool) and not k.startswith("control_") and k != "ok"]
json.dump(r, open(out, "w"), indent=1)
print(json.dumps(r))
PY
