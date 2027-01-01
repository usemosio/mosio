#!/bin/bash
# tests/gpu-bundle.sh <mnext> <gl dir> <lib dir> <out.tar.gz>
# All that tests/gpu.sh and tests/measure.sh need on another machine, in one file: the program, ANGLE's libraries, the page
# libraries their cases use, the cases with their files, and the scripts. There, with FFmpeg installed:
#   tar xzf out.tar.gz && mnext-gpu/run.sh       (is the card used, and does it draw the same?)
#   QUICK=1 mnext-gpu/measure.sh                 (times by number of workers; without QUICK=1 all pages)
set -euo pipefail
[ $# = 4 ] || { echo "usage: tests/gpu-bundle.sh <mnext> <gl dir> <lib dir> <out.tar.gz>" >&2; exit 64; }
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
to=$work/mnext-gpu
mkdir -p "$to/gl" "$to/lib" "$to/tests/cases" "$to/tests/blobs"
cp "$1" "$to/mnext"; chmod +x "$to/mnext"
cp -L "$2"/* "$to/gl/"
cp "$here/gpu.sh" "$here/measure.sh" "$to/tests/"
for c in $("$here/gpu.sh" --cases); do
  mkdir -p "$to/tests/cases/$c"
  cp -r "$here/cases/$c/." "$to/tests/cases/$c/"
  cut -f2 "$here/cases/$c/assets.tsv" | while read -r blob; do cp "$here/blobs/$blob" "$to/tests/blobs/"; done
done
# the libraries the pages name, as `name@version`
for l in $(grep -rhoE '/_lib/[^/"]+' "$to/tests/cases" | sort -u); do
  l=${l#/_lib/}
  if [ -d "$3/$l/build" ]; then
    mkdir -p "$to/lib/$l/examples"
    cp -r "$3/$l/build" "$to/lib/$l/"
    [ ! -d "$3/$l/examples/jsm" ] || cp -r "$3/$l/examples/jsm" "$to/lib/$l/examples/"
  else cp -r "$3/$l" "$to/lib/"; fi
done
for s in run:gpu measure:measure; do
  cat > "$to/${s%:*}.sh" <<R
#!/bin/bash
here=\$(cd "\$(dirname "\$0")" && pwd)
exec "\$here/tests/${s#*:}.sh" "\$here/mnext" "\$here/gl" "\$here/lib" "\$@"
R
  chmod +x "$to/${s%:*}.sh"
done
tar czf "$4" -C "$work" mnext-gpu
ls -lh "$4"
