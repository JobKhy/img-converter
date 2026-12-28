// Usage: node bench/bench.mjs [binding] [--old 1.x binding] [--sharp folder containing node_modules/sharp]
// Every round runs all contenders in turn, so background load hits them equally.
import { existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { resolve } from 'node:path'
import { parseArgs } from 'node:util'
import { bmp } from '../__test__/helpers.mjs'

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: { old: { type: 'string' }, sharp: { type: 'string' } },
})
const require = createRequire(import.meta.url)
const binding = resolve(positionals[0] ?? `img-converter.${process.platform}-${process.arch}-msvc.node`)
const { convertImageFile, Img } = require(binding)
const old = values.old && require(resolve(values.old))
const sharp = values.sharp && createRequire(resolve(values.sharp, 'package.json'))('sharp')
if (sharp) sharp.cache(false)

// Inputs are cached so every binding is timed on identical bytes.
const dir = new URL('./.inputs/', import.meta.url)
const file = (ext) => new URL(`photo.${ext}`, dir)
if (!existsSync(file('jpg')) || !existsSync(file('png'))) {
  mkdirSync(dir, { recursive: true })
  let seed = 1
  const noise = () => ((seed = (seed * 48271) % 2147483647) % 13) - 6
  const wave = (v) => Math.max(0, Math.min(255, 128 + 110 * Math.sin(v) + noise()))
  const photo = bmp(4000, 3000, (x, y) => [wave(x / 300), wave(y / 200), wave((x + y) / 400)])
  writeFileSync(file('png'), convertImageFile(photo, 'png'))
  writeFileSync(file('jpg'), convertImageFile(photo, 'jpeg'))
}
const jpg = readFileSync(file('jpg'))
const png = readFileSync(file('png'))

// 1.x could only write lossless WebP and could not resize.
const cases = {
  'jpeg to png': {
    old: () => old.convertImageFile(jpg, 'png'),
    new: () => convertImageFile(jpg, 'png'),
    sharp: () => sharp(jpg).png().toBuffer(),
  },
  'png to jpeg': {
    old: () => old.convertImageFile(png, 'jpeg'),
    new: () => convertImageFile(png, 'jpeg'),
    sharp: () => sharp(png).jpeg().toBuffer(),
  },
  'png to webp': {
    new: () => convertImageFile(png, 'webp'),
    sharp: () => sharp(png).webp().toBuffer(),
  },
  'png to lossless webp': {
    old: () => old.convertImageFile(png, 'webp'),
    new: () => new Img(png).webp({ lossless: true }).toBuffer(),
    sharp: () => sharp(png).webp({ lossless: true }).toBuffer(),
  },
  'jpeg to 800px jpeg': {
    new: () => new Img(jpg).resize({ width: 800 }).toBuffer(),
    sharp: () => sharp(jpg).resize({ width: 800 }).jpeg().toBuffer(),
  },
  'png to 800px webp': {
    new: () => new Img(png).resize({ width: 800 }).webp().toBuffer(),
    sharp: () => sharp(png).resize({ width: 800 }).webp().toBuffer(),
  },
}

const available = { old, new: true, sharp }
const table = {}
for (const [name, contenders] of Object.entries(cases)) {
  const runs = Object.entries(contenders).filter(([who]) => available[who])
  const times = Object.fromEntries(runs.map(([who]) => [who, []]))
  table[name] = {}
  const start = performance.now()
  // Round 0 is a warm-up.
  for (let round = 0; round <= 15 && (round <= 3 || performance.now() - start < 7000); round++) {
    for (const [who, run] of runs) {
      const t = performance.now()
      const { length } = await run()
      if (round > 0) times[who].push(performance.now() - t)
      table[name][`${who} kB`] = Math.round(length / 1000)
    }
  }
  for (const [who, list] of Object.entries(times)) {
    list.sort((a, b) => a - b)
    table[name][`${who} ms`] = Math.round(list[list.length >> 1])
  }
}
console.table(table, ['old ms', 'new ms', 'sharp ms', 'old kB', 'new kB', 'sharp kB'])
if (old) console.log(`old binary: ${statSync(resolve(values.old)).size} bytes`)
console.log(`new binary: ${statSync(binding).size} bytes`)
