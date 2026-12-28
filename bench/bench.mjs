// Usage: node bench/bench.mjs [binding path] [--save file.json]
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { resolve } from 'node:path'
import { bmp } from '../__test__/helpers.mjs'

const args = process.argv.slice(2)
const saveAt = args.indexOf('--save')
const saveTo = saveAt >= 0 ? args.splice(saveAt, 2)[1] : null
const { convertImageFile } = createRequire(import.meta.url)(resolve(args[0] ?? 'index.js'))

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

const cases = {
  'jpeg to png': () => convertImageFile(jpg, 'png'),
  'png to jpeg': () => convertImageFile(png, 'jpeg'),
  'png to webp': () => convertImageFile(png, 'webp'),
}

const results = {}
for (const [name, run] of Object.entries(cases)) {
  const times = []
  const output = await run() // warm-up
  const start = performance.now()
  while (times.length < 20 && (times.length < 5 || performance.now() - start < 6000)) {
    const t = performance.now()
    await run()
    times.push(performance.now() - t)
  }
  times.sort((a, b) => a - b)
  results[name] = { ms: Math.round(times[times.length >> 1]), runs: times.length, bytes: output.length }
}
console.table(results)
if (saveTo) writeFileSync(saveTo, `${JSON.stringify(results, null, 2)}\n`)
