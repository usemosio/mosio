#!/usr/bin/env bash
# End-to-end demo of the revision loop on the W3 promo (60 s, 6 scenes):
#   HTML/CSS/JS composition -> deterministic preview -> visual inspection -> localized edit -> incremental render
#   -> correctness verification against a clean render -> rollback -> MP4 export
# Run as root in a sandbox/container after scripts/bootstrap.sh + scripts/gen-assets.sh; Mosio runs as `mosio`.
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"; cd "$REPO"
W=/home/mosio/slice
cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
step() { printf '\n### %s\n' "$*"; }
u "rm -rf $W && mkdir -p $W && cp -r $REPO/fixtures/w3-promo $W/p"

step "1. composition: check (lint + dependency scan, no render)"
u "cd $W && mosio check p | jq -c '{ok, errors, deps: [.reports[0].deps[] | {scene, reads: (.reads|length), opaque}]}'"

step "2. deterministic preview: stills at each scene's beats + boxes + contact sheet"
u "cd $W && mosio preview p -o prev > prev.json && jq -c '{stills: (.stills|length), contact_sheet}' prev.json"
u "cd $W && mosio preview p --scene hook --frames 45 -o prevA > a.json && mosio preview p --scene hook --frames 45 -o prevB > b.json && cmp prevA/hook-00045.png prevB/hook-00045.png && echo 'same frame twice -> identical PNG bytes'"

step "3. visual inspection"
u "cd $W && mosio inspect p -o insp | jq -c '{ok, errors, warnings, codes: [.findings[].code] | group_by(.) | map({(.[0]): length}) | add}'"

step "4. first render (cold cache) -> MP4"
u "cd $W && mosio render p -m base -o out/base.mp4 | jq -c '{revision, frames_rendered, wall_s: (.profile.wall_ms/1000|floor), output}'"
BASE=$(u "cd $W && mosio log p | jq -r '.head'")

step "5. localized edit by semantic ID ('change the price to Rp 39k')"
u "cd $W && mosio edit p text hook/price 'Rp 39k' | jq -c .edited"
u "cd $W && mosio plan p | jq -c '{frames_to_render, total_frames, misses: [.units[] | select(.status==\"miss\") | {id, reason}]}'"

step "6. incremental render"
u "cd $W && mosio render p -m 'price 39k' -o out/edit.mp4 | jq -c '{revision, segments_rendered, segments_reused, frames_rendered, frames_reused, wall_s: (.profile.wall_ms/1000*10|floor/10)}'"
u "cd $W && mosio diff p | jq -c '.changes'"

step "7. verify against a clean render of the same revision (raw pre-encode frames + PCM, then decoded MP4)"
u "cd $W && mosio render p --no-cache -o out/clean.mp4 | jq -c '{clean_wall_s: (.profile.wall_ms/1000|floor)}'"
u "cd $W && mosio oracle compare out/edit.frames.json out/clean.frames.json | jq -c '{equal, frames_a, mismatched_frames, audio_equal}'"
u "cd $W && mosio oracle hash out/edit.mp4 -o d1.json >/dev/null && mosio oracle hash out/clean.mp4 -o d2.json >/dev/null && mosio oracle compare d1.json d2.json | jq -c '{decoded_equal: .equal}'"

step "8. rollback to the first revision -> every unit is a cache hit"
u "cd $W && mosio rollback p $BASE | jq -c '{restored}' && mosio plan p | jq -c '{frames_to_render}'"
u "cd $W && mosio render p -o out/rollback.mp4 | jq -c '{segments_rendered, segments_reused, wall_s: (.profile.wall_ms/1000*10|floor/10)}'"
u "cd $W && mosio oracle compare out/rollback.frames.json out/base.frames.json | jq -c '{rollback_equals_base: .equal}'"

step "9. MP4 export"
u "cd $W && mosio oracle probe out/rollback.mp4 --fps 30 --frames 1800 | jq -c '{ok, frames, video_duration_s, audio_duration_s}' && ffprobe -v error -show_entries stream=codec_name,width,height,pix_fmt,color_space -of compact out/rollback.mp4"
