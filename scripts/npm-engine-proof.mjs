#!/usr/bin/env node
// Prove which renderer an installed package draws with: a plain page and a WebGL page with mnext, asked for and by
// default, and the plain page with Chromium. The clean-install proofs of macOS and Windows run it from the installed
// package (the macOS one has no checkout).
//
//   node scripts/npm-engine-proof.mjs <folder with FFmpeg's programs> [<mosio command>]
//
// Works in the current folder. For every render it checks the engine the result names, that the file has every frame,
// and for the WebGL page the colour a shader gave the picture, so that a page drawn without WebGL does not pass.
import { execFileSync, execSync } from "node:child_process";
import { readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [tools, mosio = "mosio"] = process.argv.slice(2);
if (!tools) throw new Error("usage: npm-engine-proof.mjs <folder with FFmpeg's programs> [<mosio command>]");
// a shell: on Windows npm installs `mosio` as a .cmd file
const run = (args) => execSync(`"${mosio}" ${args}`, { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"], maxBuffer: 1 << 26 });
const tool = (name, args) => execFileSync(join(tools, name), args, { stdio: ["ignore", "pipe", "inherit"], maxBuffer: 1 << 26 });

// one triangle over the whole picture, its colour (0, 1, 0.5) from a fragment shader
const WEBGL = `<canvas id="gl" width="640" height="360" style="position:absolute;left:0;top:0;width:100%;height:100%"></canvas>
<script>{
  const g = document.getElementById("gl").getContext("webgl"), p = g.createProgram();
  for (const [type, text] of [[g.VERTEX_SHADER, "attribute vec2 at; void main() { gl_Position = vec4(at, 0, 1); }"],
    [g.FRAGMENT_SHADER, "precision mediump float; void main() { gl_FragColor = vec4(0, 1, 0.5, 1); }"]]) {
    const s = g.createShader(type);
    g.shaderSource(s, text); g.compileShader(s); g.attachShader(p, s);
  }
  g.linkProgram(p); g.useProgram(p);
  g.bindBuffer(g.ARRAY_BUFFER, g.createBuffer());
  g.bufferData(g.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), g.STATIC_DRAW);
  g.enableVertexAttribArray(0); g.vertexAttribPointer(0, 2, g.FLOAT, false, 0, 0);
  g.drawArrays(g.TRIANGLES, 0, 3);
}</script>
</body>`;

rmSync("plain", { recursive: true, force: true });
rmSync("webgl", { recursive: true, force: true });
run("init ./plain");
run("init ./webgl");
const page = join("webgl", "scenes", "main.html");
writeFileSync(page, readFileSync(page, "utf8").replace("</body>", () => WEBGL));

let failed = 0;
for (const [dir, flag, engine] of [
  ["plain", "--engine mnext", "mnext"],
  ["plain", "", "mnext"],
  ["webgl", "--engine mnext", "mnext"],
  ["webgl", "", "mnext"],
  ["plain", "--engine chromium", "chromium"],
]) {
  const name = `${dir}, ${flag || "no --engine"}`;
  const file = `${dir}-${flag.split(" ")[1] ?? "default"}.mp4`;
  try {
    rmSync(file, { force: true });
    const r = JSON.parse(run(`render ./${dir} ${flag} -o ${file}`));
    const frames = Number(String(tool("ffprobe", ["-v", "error", "-count_packets", "-select_streams", "v:0", "-show_entries", "stream=nb_read_packets", "-of", "csv=p=0", file])).replace(/[^0-9]/g, ""));
    // the middle frame as one pixel
    const rgb = [...tool("ffmpeg", ["-v", "error", "-nostdin", "-i", file, "-vf", `select=eq(n\\,${Math.floor(frames / 2)}),scale=1:1:flags=area`, "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])];
    const why = [];
    if (r.engine !== engine) why.push(`engine ${r.engine}, not ${engine}: ${JSON.stringify(r.warnings ?? [])}`);
    if (!(frames > 0) || frames !== r.total_frames) why.push(`${frames} frames in the file, ${r.total_frames} in the result`);
    const green = rgb[0] < 60 && rgb[1] > 200 && rgb[2] > 80 && rgb[2] < 180;
    if (green !== (dir === "webgl")) why.push(dir === "webgl" ? "the shader's colour is not there" : "a plain page in the WebGL page's colour");
    console.log(`${why.length ? "FAIL" : "PASS"} ${name}: engine ${r.engine}, ${frames} frames, ${statSync(file).size} bytes, ${Math.round(r.profile?.wall_ms ?? 0)} ms, middle frame rgb(${rgb})${why.length ? ` -- ${why.join("; ")}` : ""}`);
    failed += why.length ? 1 : 0;
  } catch (e) {
    console.log(`FAIL ${name}: ${e.message}`);
    failed += 1;
  }
}
process.exit(failed ? 1 : 0);
