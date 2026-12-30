// The converted Hyperframes example: import it, keep the untouched result, then make the changes the import guide asks for.
//   projects/example/hyperframes  the registry example "product-promo", made offline (local GSAP and Inter)
//   projects/example/imported     what `mosio import-hyperframes` wrote, untouched
//   projects/example/mosio        the same after the manual changes below
import { execFileSync } from 'node:child_process'
import { cpSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
const dir = join(dirname(fileURLToPath(import.meta.url)), '..', 'projects', 'example')
for (const d of ['imported', 'mosio']) rmSync(join(dir, d), { recursive: true, force: true })
execFileSync('mosio', ['import-hyperframes', join(dir, 'hyperframes'), join(dir, 'imported')], { stdio: ['ignore', 'ignore', 'inherit'] })
cpSync(join(dir, 'imported'), join(dir, 'mosio'), { recursive: true })
const count = { mounted: 0, offsets: 0 }
for (const file of readdirSync(join(dir, 'mosio', 'scenes'))) {
  const path = join(dir, 'mosio', 'scenes', file)
  let html = readFileSync(path, 'utf8')
  // 1. The importer leaves `data-composition-src` mounts empty: put the composition's own markup, style and script in the mount.
  html = html.replace(/(<div[^>]*?)\s+data-composition-src="\/([^"]+)"([^>]*>)\s*<\/div>/g, (_, a, src, b) => {
    const part = readFileSync(join(dir, 'hyperframes', src), 'utf8')
    const inner = part.replace(/^\s*<template[^>]*>\s*<div[^>]*>/, '').replace(/<\/div>\s*<\/template>\s*$/, '')
      .replace(/\s*<script src="[^"]*gsap[^"]*"><\/script>/, '').replace(/(src|href)="assets\//g, '$1="/assets/')
    count.mounted++
    return `${a}${b}${inner}</div>`
  })
  // 2. The importer moves every timeline by the scene's start. Only "main" runs on film time; a composition's own timeline starts at 0.
  html = html.replace('Object.keys(s).forEach(function(k){', () => { count.offsets++; return 'Object.keys(s).forEach(function(k){if(k!=="main")return;' })
  writeFileSync(path, html)
}
console.log(JSON.stringify(count))
