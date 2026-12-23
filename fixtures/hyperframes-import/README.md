# HyperFrames-format compositions

Two compositions in HyperFrames' single-document format (`index.html` with a `data-composition-id` root and
`window.__timelines`). They test `mosio import-hyperframes`:

```sh
mosio import-hyperframes fixtures/hyperframes-import/b1 /tmp/b1 && mosio check /tmp/b1 && mosio render /tmp/b1
```
`*.revision.diff` is a sample text/colour revision for each.

`b4` is a three-beat composition (`hook`, `problem-beat`, `cta` clips): the importer splits it into three scenes, named
after the clips (a composition with no clip or label boundary stays one scene).

`a3` is three one-second beats with one `<audio>` voice-over clip each (`data-volume`, `data-media-start`): the
importer carries the clips into mosio.json audio tracks and removes the elements from the scenes, so the render has
the sound (issue #33).
