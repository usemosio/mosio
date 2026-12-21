## Format: one HyperFrames document (this workspace only)
This workspace does not have the Mosio scene format turned on (`edit_composition` refuses `scenes` and `files` here), so a video is **one HTML document, a HyperFrames composition**, and every beat is a section of that page on one shared timeline. This single-document layout is HyperFrames only: where the Mosio format is on, a video is several scene files instead.

- Root element: `<div id="root" data-composition-id="main" data-start="0" data-duration="15" data-width="1080" data-height="1920" data-fps="30">`. `html` and `body` are `data-width` × `data-height` (e.g. 1080×1920 px), and so is `<meta name="viewport">`; `#root` is `width: 100%; height: 100%; overflow: hidden` (the canvas size comes from `data-width`/`data-height`; do not hard-code it on `#root`).
- All motion lives on one paused, registered GSAP timeline; the renderer plays it frame by frame:
  ```js
  const tl = gsap.timeline({ paused: true });
  // ... tweens at explicit times: tl.from("#title", {...}, 0.4)
  window.__timelines = window.__timelines || {};
  window.__timelines["main"] = tl;
  ```
- Each storyboard beat is one section of the page (`<section data-role="hook">`), placed at its start time on the timeline and lasting the recipe's seconds for its weight; sections still change with a transition (see Motion language). The timeline's length equals `data-duration`.
- GSAP is `<script src="vendor/gsap.min.js"></script>` and its plugins `vendor/<Name>.min.js` (see Technical rules).
- Start from a recipe with `edit_composition` `start: { recipe, size }`, or send your own full composition once as `html`; every change after that is `edit_composition` with `project_id`, `base_version` and `edits` (find and replace, no `path`).
- Sound effects are `<audio>` elements inside `#root` (see Sound effects).
