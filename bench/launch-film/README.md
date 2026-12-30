# Launch film benchmark: Mosio and Hyperframes

The 60 second launch film of Mosio, made once and rendered by two tools: [Mosio](https://github.com/usemosio/mosio) and
[Hyperframes](https://github.com/heygen-com/hyperframes). Same page, same motion, same encoder settings, same machine.

**[Read the report](REPORT.md)** for the results, the picture check and what this does not show. Every time, size and
score in it comes from [`results.json`](results.json), which `run.sh` writes.

Mosio is in preview. The people who made this benchmark make Mosio, so please check it: everything you need is in this folder.

## Run it yourself

You need Linux or macOS, Node 20 or later, Python 3.9 or later and ffmpeg. Take a machine that does nothing else for about 80 minutes.

Install both tools, in the versions of the report:

```bash
npm i -g @usemosio/cli@0.2.1 hyperframes@0.10.82
```

Get the browser that Hyperframes renders fastest with. Without this step it uses the Chrome of the system, if there is one:

```bash
npx -y @puppeteer/browsers install chrome-headless-shell@158.0.8127.107 --path "$HOME/.cache/puppeteer"
```

```bash
export HYPERFRAMES_BROWSER_PATH="$(find "$HOME/.cache/puppeteer/chrome-headless-shell" -type f -name chrome-headless-shell | head -1)"
```

Run everything. A stopped run goes on where it was, `--fresh` starts over:

```bash
./run.sh --fresh
```

Or only a part of it, for example the full render and the re-render after an edit:

```bash
./run.sh setup tune full edit
```

If your machine was busy during a test, measure that test again. The earlier runs stay in the file, under `earlier`:

```bash
./run.sh --again=scene. scenes
```

The results go into `results.json` under the name of your machine, beside the ones that are there. Results of two machines never share a
table. The videos go into `out/`.

Write the report and the film with the measured numbers. The film shows the first machine in `results.json`; add the name of yours to the
command to see your own:

```bash
python3 tools/report.py
```

```bash
node tools/build.mjs --numbers src/numbers.measured.json --out work/final
```

```bash
mosio render work/final/mosio -o out/launch-film.mp4
```

## Render one project by hand

The film is built already, for both tools:

```bash
mosio render projects/mosio -o out/film-mosio.mp4
```

```bash
cd projects/hyperframes && hyperframes render . -o ../../out/film-hyperframes.mp4 --quality high --crf 18 --fps 30
```

Mosio's answer has to say `"engine": "mnext"`. That is its own engine, without a browser. `run.sh` stops when a run says anything else.

## What is in here

| Path | What it is |
|---|---|
| `src/` | The film, written once: `film.css`, `film.js` (all motion, one GSAP timeline per scene), one HTML file per scene, `film.json` (lengths) |
| `src/hard/` | The hard case: five seconds of full-screen blur and `backdrop-filter` |
| `src/numbers.json` | Placeholder figures, 88.8. The film was timed with these |
| `src/numbers.measured.json` | The figures of the final cut, written by `tools/report.py` from `results.json` |
| `tools/build.mjs` | Wraps the film into a Mosio project and a Hyperframes project |
| `tools/bench.py` | The runs. `run.sh` calls it |
| `tools/example.mjs` | Converts the Hyperframes example, and applies the changes by hand that it needed |
| `tools/music.py`, `tools/sfx.py` | Made the music and placed the sounds. You do not need them to run the benchmark |
| `projects/mosio`, `projects/hyperframes` | The film for each tool |
| `projects/hard` | The hard case for each tool |
| `projects/example` | `hyperframes`: the original, made to work offline. `imported`: straight out of `mosio import-hyperframes`. `mosio`: after the changes by hand |
| `report/side-by-side/` | Three moments of every scene, Mosio left, Hyperframes right |

After a change in `src/`, build both projects again:

```bash
node tools/build.mjs && node tools/build.mjs --hard
```

## Where the two projects differ

`film.css`, `film.js`, fonts, sounds and the markup of every scene are the same files in both. Only the wrapping differs, because each
tool wants its own:

- Mosio has one HTML file per scene, and `mosio.json` for lengths, transitions and sound.
- Hyperframes has one `index.html` that mounts one composition per scene. `src/hf-host.js` does the cross-fades there and hands the
  film the current time.
- Particles are a part of Mosio and not of Hyperframes. The Hyperframes project loads the same particle script and draws on a plain
  canvas, so both show the same particles.

## Licences

The film and the scripts have the licence of this repository. The fonts are under the SIL Open Font License (`assets/fonts/OFL-*.txt`),
the sounds under the terms in `assets/audio/LICENSE.txt`, GSAP under its own standard licence. The converted example is from the
Hyperframes repository, Apache-2.0, see `projects/example/hyperframes/LICENSE`.
