import assert from 'node:assert/strict'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import * as esm from '../index.js'
import { bmp, png, readBmp, withOrientation } from './helpers.mjs'

const { convertImageFile, Img } = esm
const gradient = (w, h) => bmp(w, h, (x, y) => [x * 20, y * 20, 100])

const MAGIC = {
  png: /^\x89PNG/,
  jpg: /^\xff\xd8\xff/,
  jpeg: /^\xff\xd8\xff/,
  bmp: /^BM/,
  gif: /^GIF8/,
  tiff: /^(II\*\0|MM\0\*)/,
  webp: /^RIFF[^]{4}WEBP/,
}

for (const [format, magic] of Object.entries(MAGIC)) {
  test(`convertImageFile converts to ${format}`, () => {
    const out = convertImageFile(gradient(8, 6), format)
    assert.match(out.toString('latin1', 0, 16), magic)
  })
}

test('convertImageFile rejects unknown format', () => {
  assert.throws(() => convertImageFile(gradient(8, 6), 'xyz'), /Unsupported format/)
})

test('loads from ESM and CommonJS', () => {
  const cjs = createRequire(import.meta.url)('../index.js')
  assert.equal(typeof esm.convertImageFile, 'function')
  assert.equal(typeof cjs.convertImageFile, 'function')
})

const formatOf = async (buf) => (await new Img(buf).metadata()).format

test('toBuffer keeps input format', async () => {
  assert.equal(await formatOf(await new Img(png(4, 4, () => [1, 2, 3, 255])).toBuffer()), 'png')
})

test('toFormat changes the output format', async () => {
  assert.equal(await formatOf(await new Img(gradient(8, 6)).toFormat('webp').toBuffer()), 'webp')
  assert.throws(() => new Img(gradient(8, 6)).toFormat('xyz'), /Unsupported format/)
})

test('same Img can be used twice', async () => {
  const img = new Img(gradient(8, 6)).toFormat('png')
  const [a, b] = await Promise.all([img.toBuffer(), img.toBuffer()])
  assert.deepEqual(a, b)
})

test('reads and writes files', async (t) => {
  const dir = mkdtempSync(join(tmpdir(), 'img-converter-'))
  t.after(() => rmSync(dir, { recursive: true }))
  const input = join(dir, 'in.bmp')
  writeFileSync(input, gradient(8, 6))

  await new Img(input).toFile(join(dir, 'out.png'))
  assert.equal(await formatOf(readFileSync(join(dir, 'out.png'))), 'png')

  await new Img(input).toFormat('gif').toFile(join(dir, 'explicit.png'))
  assert.equal(await formatOf(readFileSync(join(dir, 'explicit.png'))), 'gif')

  await assert.rejects(new Img(input).toFile(join(dir, 'out.xyz')), /Unsupported format/)
  await assert.rejects(new Img(join(dir, 'missing.png')).toBuffer(), /missing\.png/)
})

test('metadata describes the image', async () => {
  assert.deepEqual(await new Img(gradient(8, 6)).metadata(), { width: 8, height: 6, format: 'bmp', hasAlpha: false })
  const alpha = await new Img(png(3, 2, () => [0, 0, 0, 0])).metadata()
  assert.deepEqual(alpha, { width: 3, height: 2, format: 'png', hasAlpha: true })
})

test('applies EXIF orientation', async () => {
  // Left half red, right half blue; orientation 6 means "turn 90 degrees clockwise to view".
  const source = convertImageFile(bmp(32, 16, (x) => (x < 16 ? [255, 0, 0] : [0, 0, 255])), 'jpeg')
  const rotated = withOrientation(source, 6)
  const { width, height } = await new Img(rotated).metadata()
  assert.deepEqual([width, height], [16, 32])

  const out = readBmp(await new Img(rotated).toFormat('bmp').toBuffer())
  assert.deepEqual([out.width, out.height], [16, 32])
  assert.ok(out.at(8, 2)[0] > 200, 'top is red')
  assert.ok(out.at(8, 29)[2] > 200, 'bottom is blue')
})

test('rejects oversized images before decoding', async () => {
  const huge = gradient(8, 6)
  huge.writeInt32LE(30000, 18)
  huge.writeInt32LE(30000, 22)
  await assert.rejects(new Img(huge).toFormat('png').toBuffer(), /exceeds pixel limit/)
  assert.throws(() => convertImageFile(huge, 'png'), /exceeds pixel limit/)
})

test('flattens alpha onto white for JPEG', async () => {
  const clear = png(16, 16, () => [0, 0, 0, 0])
  const jpeg = await new Img(clear).toFormat('jpeg').toBuffer()
  const out = readBmp(await new Img(jpeg).toFormat('bmp').toBuffer())
  assert.ok(Math.min(...out.at(8, 8)) >= 250)
})

test('survives bad input', async () => {
  const good = png(64, 64, (x, y) => [x * 4, y * 4, (x * y) & 255, 255])
  const random = Buffer.from(Array.from({ length: 500 }, (_, i) => (i * 73) & 255))
  for (const bad of [Buffer.alloc(0), random, good.subarray(0, good.length >> 1)]) {
    await assert.rejects(new Img(bad).toFormat('png').toBuffer())
  }
  assert.equal(await formatOf(await new Img(good).toFormat('jpeg').toBuffer()), 'jpeg')
})

test('does not block the event loop', async () => {
  let settled = false
  const work = new Img(gradient(1500, 1500)).toFormat('png').toBuffer()
  work.then(() => (settled = true))
  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(settled, false)
  await work
})
