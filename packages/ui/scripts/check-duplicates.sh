#!/usr/bin/env bash
# CI check: no UI primitive, token set, icon set or class merger may be defined outside @mosio/ui.
# Scans apps/* and packages/* (sources and CSS), excluding packages/ui itself, dependencies and build output.
# Exit 1 with the offending lines when anything is found.
set -uo pipefail
cd "$(dirname "$0")/../../.."
ALLOW="$(sed -e 's/#.*//' -e 's/[[:space:]]*$//' packages/ui/duplicates-allowlist.txt | grep -v '^$' || true)"
files() { find apps packages -type f \( -name '*.ts' -o -name '*.tsx' -o -name '*.css' \) \
  -not -path '*/node_modules/*' -not -path '*/dist/*' -not -path '*/dist-host/*' -not -path 'packages/ui/*' -print \
  | grep -vxF -f <(printf '%s\n' "$ALLOW") | tr '\n' '\0'; }
fail=0
check() { # check <label> <extended regex> [file glob filter]
  local label="$1" re="$2" hits
  hits="$(files | xargs -0 grep -nE "$re" 2>/dev/null || true)"
  if [ -n "$hits" ]; then
    printf 'DUPLICATE %s (must come from @mosio/ui):\n%s\n\n' "$label" "$hits"
    fail=1
  fi
}
PRIMS='Button|IconButton|Tip|Tooltip|TooltipProvider|Menu|SelectMenu|ContextMenu|Tabs|TabPanel|PanelHeader|Toolbar|Card|CardHeader|CardActions|CardBody|Tag|StatusTag|Dot|CountBadge|Progress|Callout|Dialog|Toast|ToastViewport|CommandPalette|SegmentedGroup|SegmentedItem|Segmented|FactTable|FactRow|LockedField|TextField|XYField|Kbd'
check "primitive component definition" "^\s*(export\s+)?(default\s+)?(function|const|class)\s+($PRIMS)\b\s*[(=<:]"
check "Base UI primitive import" "from ['\"]@base-ui/react/(button|menu|tooltip|toggle|toggle-group|tabs|dialog|toast|popover|select|progress|context-menu)['\"]"
check "class merger (cn / clsx / tailwind-merge / cva)" "from ['\"](clsx|tailwind-merge|class-variance-authority)['\"]|^\s*(export\s+)?const\s+cn\s*="
check "icon set (inline 24-unit SVG or innerHTML icons)" "viewBox=['\"]0 0 24 24['\"]|dangerouslySetInnerHTML"
check "design token set (Wonder colours outside the generated tokens)" "^\s*--(color-)?(surface|border|text|accent|status|scene|effect)-[a-z-]+\s*:|@theme\b"
check "cmdk command palette" "from ['\"]cmdk['\"]"
while IFS= read -r f; do [ -n "$f" ] && [ -e "$f" ] && echo "PENDING MIGRATION (allowlisted): $f"; done <<< "$ALLOW"
if [ "$fail" = 0 ]; then echo "check:ui-duplicates ok: no primitive, token set, icon set or class merger outside packages/ui"; fi
exit "$fail"
