# Engine fixes

What mnext changes in the engine crates it takes from crates.io, one patch per crate. The aim of nearly all of it is
to draw a page the way the pinned Chromium does. In the code most changes are marked with `mnext:`.

`scripts/vendor.sh` downloads the crates at the versions pinned in it, applies the patches and copies the hyphenation
dictionaries from `engine-data/hyb` (they are binary, so they cannot be in a patch).

**`vendor/` is generated and never committed.** A change to an engine crate is committed as a change to its patch here.

## Changing a crate

1. Run `scripts/vendor.sh`. It deletes `vendor/` and starts again, so do this before editing, not after.
2. Edit the files in `vendor/<crate>/`.
3. Run `scripts/vendor-diff.sh`. It downloads the original crates, writes the patches here again, and first checks that
   they give exactly the `vendor/` you have.
4. Commit the patches.

Do not edit a patch by hand. The patches have no dates in them, so only real changes show up in a commit.
A hunk that does not fit exactly where it says stops `vendor.sh`; nothing is applied by guessing. To move to a new version
of a crate, change it in `vendor.sh`, sort out the hunks that no longer fit, then run `vendor-diff.sh`.
Both scripts need GNU patch and GNU diff.

## What each patch is for

**blitz-dom** (document, styles to layout, text layout)
- Layout: blocks inside inline elements, the widths of table columns, collapsed borders, floats inside lines, natural sizes of pictures and inline SVG,
  rounding to pixels.
- Text: `text-wrap: balance` and `pretty`, line breaks around punctuation, right-to-left text, `::first-letter`, vertical text and boxes.
- Counters, list markers and their numbers, and Chromium's default styles for tables, buttons and the like.
- Transforms: 4x4 matrices for 3D, `offset-path`, the order things are painted in.
- Pictures and fonts: `srcset` and `<picture>`, JPEG and AVIF decoding, which font a generic family stands for.
- Inline SVG that uses other parts of the page, and reports of CSS that the parser did not take.

**blitz-paint** (what is drawn, from the laid out page)
- The order of CSS: the backgrounds of all blocks, then floats, then what is in lines.
- What is placed in a group (opacity, a blend mode, a mask) is drawn in it, outside the `overflow` clips it is not in.
- 3D layers: flat pictures at the scale Chromium takes, perspective, `preserve-3d` with planes that cut each other, layers that Chromium composites on their own.
- Backgrounds: blend modes, gradient colour spaces, small tiles recorded once and repeated.
- Borders: `inset` and `outset` colours, dashes and dots round corners, border images, collapsed tables. The reflection of a box. What is
  measured in pixels is measured in those of the video, also when it is smaller than the page.
- Pictures: fitted into the box as it is laid out, then rounded to pixels.
- Filters and clips that name an SVG `<filter>` or `<clipPath>` of the page.
- Text: underlines that skip ink, dotted, dashed and wavy lines, text strokes, `background-clip: text`.
- `<button>`, `<progress>` and `<meter>` as Chromium draws them.

**anyrender_skia** (drawing with Skia)
- Shadows and blurs: a faster blur, wide shadows made small and enlarged, no work on what the box covers.
- Layers: only as large as what is in them, and filtered ones kept between frames while they stay the same.
- Filters: a blur made steep by a colour matrix (drops that run together) uses the faster blur, and a graph that uses one
  blur several times works it out once. Every other chain is Skia's.
- Repeating gradients of hard stripes: which colour a pixel exactly on an edge takes.
- Pictures sampled as Chromium's older sampler does it; projections for 3D layers.

**anyrender_svg** (drawing SVG)
- Strokes that keep their width (`vector-effect: non-scaling-stroke`).
- `url()` filters and filter functions in one list.
- Pictures in an SVG decoded once and kept.

**parley** (text shaping and lines)
- Hyphenation with Chromium's dictionaries, soft hyphens and the hyphen at the end of a line.
- Text measuring: line heights and spacing in Chromium's layout units; the emoji font first for emoji.

**stylo** (CSS)
- Animations: exact timing and easing, `animation-composition`, reversed runs as in Chromium.
- More properties, values and `-webkit-` names that Chromium takes, and errors for the ones it does not.
- Font sizes kept as computed, not snapped.

**stylo_taffy** (CSS values to layout values)
- The borders of collapsed table cells, and which grid axes are a `subgrid`.

**taffy** (block, flex and grid layout)
- `subgrid`.
- Heights that come from `aspect-ratio` count as definite, so percentages inside resolve against them.
