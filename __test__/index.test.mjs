import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { test } from 'node:test'
import * as esm from '../index.js'
import { bmp } from './helpers.mjs'

const { convertImageFile } = esm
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
