# @mosio/ui

The one implementation of each Mosio Studio primitive, the design tokens generated from Wonder, and the Feather
icon subset. Component packages (`player-react`, later `media-react`, `agent-react`, `ui-3d`) keep only their
production components and import primitives from here.

## Tokens: Wonder → code

| File | Role |
|---|---|
| `wonder/export.json` | Committed snapshot of the Wonder export (file "Penguin", branch `main`): the 90 design tokens and 54 library icons exactly as the Wonder MCP tools return them. |
| `src/tokens/generate.ts` | Pure generator (unit-tested in `test/generate.test.ts`). |
| `src/generated/tokens.css` | `:root { --surface-card: #1a1a24; … }` with **Wonder's cssVar names**, so code exported from Wonder (`[background-color:var(--surface-card)]`) resolves unchanged. |
| `src/generated/theme.css` | Tailwind 4 `@theme inline` mapping onto those variables: `bg-surface-card`, `text-text-secondary`, `font-sans` (= `--font-body`). |
| `src/generated/tokens.json` | Canonical tokens with the CSS value each resolves to. |
| `src/generated/icons.tsx` | One React component per Wonder icon (`ArrowsChevronDown`, …) plus a small Feather supplement (`MediaPause`, `MediaVolumeX`, …) for glyphs the Wonder library lacks. Geometry only, no `innerHTML`. |

Commands (run in a sandbox, never on a developer host):

```sh
npm run ui:tokens          # regenerate src/generated/* from wonder/export.json
npm run ui:tokens:check    # CI drift check: committed generated files == generate(wonder/export.json)
node --experimental-strip-types packages/ui/scripts/tokens.ts --diff fresh-export.json   # fresh Wonder export vs snapshot
```

CI cannot call Wonder (its tools need an authenticated agent session), so the snapshot is the CI reference. To
refresh it, an agent reads Wonder **read-only** (`get_design_context` → `designTokens`, `get_icons` with every
icon name), writes the records verbatim into the snapshot shape, reviews `--diff`, then runs `ui:tokens`.

Code-side rules (Wonder has no type for them): font tokens get a fallback stack per role; `tracking/*` numbers are
px; `opacity/*` numbers are percent; three shadow composites (`--shadow-overlay`, `--shadow-glow`,
`--shadow-selection`) are built from Wonder's shadow parts. Dark mode only (Wonder has no variable modes yet).

Use control heights and other dimension tokens through Tailwind's variable shorthand, e.g. `h-(--control-sm)`,
`shadow-(--shadow-overlay)`.

## Primitives

Button, IconButton, SegmentedGroup/SegmentedItem, Tip/TooltipProvider, Menu/SelectMenu, Tabs/TabPanel,
PanelHeader/Toolbar, Card/CardHeader/CardBody/CardActions, Dot/Tag/CountBadge/Progress/Callout,
Section/TextField/XYField/SelectField/FactTable/FactRow/LockedField, Dialog, ToastQueue/ToastViewport,
CommandPalette, Kbd. Each follows its Wonder main (Components page); hover, focus and disabled states are
code-side because Wonder draws none. Built on Base UI 1.9.0 (+ cmdk for palette filtering).

`npm run check:ui-duplicates` fails CI when a primitive, a token set, an icon set or a class merger is defined
outside this package.
