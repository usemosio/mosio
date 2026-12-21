# Dependency and licence audit

Source: `package-lock.json` (npm 11.21.2, lockfile v3), 148 entries including the 6 workspace packages. Versions are
pinned exactly. Every third-party version chosen was published at least two weeks before 2026-11-24, checked against
the npm registry `time` field. Collected with a script over the lockfile in the sandbox (2026-11-24).

## Licence distribution (all scopes)
MIT 98 · Apache-2.0 27 · MPL-2.0 12 · BSD-2-Clause 1 · BSD-3-Clause 1 · ISC 1 · 0BSD 1 · BlueOak-1.0.0 1 ·
`MIT OR Apache-2.0` (our own workspace packages; the project licence was decided after this audit).

## Shipped with the Player (runtime dependencies)
| Package | Version | Licence | Used by | Notes |
|---|---|---|---|---|
| zod | 4.6.7 | MIT | protocol | validation + JSON Schema emission |
| react, react-dom, scheduler | 19.3.1 / 0.28.0 | MIT | player-react (peer), playground | |
| @base-ui/react (+ @base-ui/utils, @floating-ui/*, reselect, use-sync-external-store, @babel/runtime) | 1.9.0 | MIT | player-react | shadcn/ui "base" primitives |
| class-variance-authority | 0.7.1 | Apache-2.0 | player-react | keep the licence notice when bundling |
| clsx | 2.1.1 | MIT | player-react | |
| tailwind-merge | 3.7.0 | MIT | player-react | |
| Feather icon paths (inlined) | n/a | MIT | player-react `icons.tsx` | attribution in the file header |

`@mosio/player` (core) has **one** runtime dependency, `@mosio/protocol`, which brings zod.

## Development and build only (not shipped)
| Package | Version | Licence | Note |
|---|---|---|---|
| typescript | 7.0.2 | Apache-2.0 | native compiler |
| vite | 8.3.7 | MIT | playground build |
| @vitejs/plugin-react | 6.3.0 | MIT | |
| tailwindcss, @tailwindcss/vite | 4.3.5 | MIT | |
| lightningcss (+ 11 platform binaries) | 1.33.0 | **MPL-2.0** | pulled in by Tailwind 4 at build time; used unmodified; produces our CSS but is not distributed in the output |
| vitest | 5.1.0 | MIT | |
| @playwright/test | 1.65.0 | Apache-2.0 | downloads its own Chromium headless shell (BSD-3 + notices) into the sandbox only |

## Evaluated, not adopted
- **lucide-react** (ISC). Dropped in favour of the design's inlined Feather paths: one fewer dependency.
- **zustand** (MIT). Not needed. The Player's 60-line per-instance store covers selectors and `useSyncExternalStore`.
  The Studio may still use zustand for its own app state.

## External binaries used for testing (not distributed)
- Core's pinned `chrome-headless-shell` 158.0.8127.88 and FFmpeg 7.1.5 (Debian), as recorded in
  `toolchain.lock.json`. They were used by the Core and as the Playwright browser for real-Core tests.
- Playwright's Chromium headless shell 158.0.8127.18 (v1254), used for mock-runtime browser tests.

## Media fixture
`scripts/sdk-gen-media.sh` generates `barcode-30fps.{mp4,webm}` with the pinned FFmpeg (libx264 + AAC; libvpx-vp9 +
Opus). The files are generated, not committed (`*.mp4`, `*.webm` are gitignored). SHA-256 values from the sandbox run:
mp4 `d021c500…c337a1`, webm `f4cbb70c…f176bf`. Exact bit-identical output across FFmpeg builds is not guaranteed;
tests decode the barcode rather than compare hashes.

## Open items before any distribution
- ~~Decide the Mosio licence~~ done: `MIT OR Apache-2.0`.
- Generate THIRD_PARTY_NOTICES/SBOM from the lockfile for the shipped set above (Apache-2.0 notice for
  class-variance-authority; MIT notices).
- Fonts: the design names Inter, JetBrains Mono and Space Grotesk (all OFL-1.1). None are bundled today.
