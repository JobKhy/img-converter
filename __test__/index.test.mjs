import assert from 'node:assert/strict'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import * as esm from '../index.js'
import { bmp, chunk, png, readBmp, withOrientation } from './helpers.mjs'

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

test('rejects deep images that need too much memory', async () => {
  // 12000x12000 is under the pixel limit, but 16-bit RGBA needs 1.15 GB.
  const small = png(1, 1, () => RED.concat(255))
  const header = Buffer.from(small.subarray(16, 29))
  header.writeUInt32BE(12000, 0)
  header.writeUInt32BE(12000, 4)
  header[8] = 16
  const deep = Buffer.concat([small.subarray(0, 8), chunk('IHDR', header), small.subarray(33)])
  await assert.rejects(new Img(deep).toBuffer(), /needs too much memory/)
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

const RED = [255, 0, 0]
const BLUE = [0, 0, 255]
const render = async (img) => readBmp(await img.toFormat('bmp').toBuffer())
const size = ({ width, height }) => [width, height]
const photo = () => new Img(bmp(80, 60, (x, y) => [x * 3, y * 4, 100]))
// One red pixel in the top-left corner of a blue 4x2 image.
const corner = () => new Img(bmp(4, 2, (x, y) => (x + y === 0 ? RED : BLUE)))

for (const [name, options, expected] of [
  ['one side keeps the aspect ratio', { width: 40 }, [40, 30]],
  ['height alone works too', { height: 30 }, [40, 30]],
  ['cover fills the box by default', { width: 40, height: 40 }, [40, 40]],
  ['fill stretches to the box', { width: 40, height: 40, fit: 'fill' }, [40, 40]],
  ['inside fits within the box', { width: 40, height: 40, fit: 'inside' }, [40, 30]],
  ['enlarges by default', { width: 160 }, [160, 120]],
  ['withoutEnlargement keeps small images', { width: 160, withoutEnlargement: true }, [80, 60]],
]) {
  test(`resize: ${name}`, async () => {
    assert.deepEqual(size(await render(photo().resize(options))), expected)
  })
}

test('resize never produces a zero dimension', async () => {
  const line = new Img(bmp(80, 1, () => RED))
  assert.deepEqual(size(await render(line.resize({ width: 1 }))), [1, 1])
})

test('resize cover crops from the centre and fill does not', async () => {
  // Red | blue | red, with the outer thirds outside a centred square.
  const bands = () => new Img(bmp(60, 20, (x) => (x < 20 || x >= 40 ? RED : BLUE)))
  const cover = await render(bands().resize({ width: 10, height: 10 }))
  assert.ok(cover.at(1, 5)[2] > 200, 'cover shows only the blue centre')
  const fill = await render(bands().resize({ width: 10, height: 10, fit: 'fill' }))
  assert.ok(fill.at(0, 5)[0] > 200, 'fill still shows the red edge')
})

test('resize does not bleed colour out of transparent pixels', async () => {
  // Opaque white next to transparent black must stay white at the edge, not turn grey.
  const edge = new Img(png(40, 40, (x) => (x < 21 ? [255, 255, 255, 255] : [0, 0, 0, 0])))
  const out = await render(new Img(await edge.resize({ width: 10 }).toFormat('jpeg').toBuffer()))
  for (let x = 0; x < 10; x++) assert.ok(Math.min(...out.at(x, 5)) >= 250, `pixel ${x}`)
})

test('resize rejects bad options', () => {
  assert.throws(() => photo().resize({}), /width or height/)
  assert.throws(() => photo().resize({ width: 0 }), /width must be a positive integer/)
  assert.throws(() => photo().resize({ width: -5 }), /width must be a positive integer/)
  assert.throws(() => photo().resize({ height: 1.5 }), /height must be a positive integer/)
  assert.throws(() => photo().resize({ width: 10, fit: 'squash' }), /fit must be/)
})

test('resize rejects oversized output', async () => {
  await assert.rejects(render(photo().resize({ width: 60000 })), /exceeds pixel limit/)
})

test('extract cuts out a region', async () => {
  const out = await render(corner().extract({ left: 0, top: 0, width: 2, height: 1 }))
  assert.deepEqual([size(out), out.at(0, 0), out.at(1, 0)], [[2, 1], RED, BLUE])
})

test('extract rejects regions outside the image', async () => {
  const outside = { left: 70, top: 0, width: 20, height: 10 }
  await assert.rejects(render(photo().extract(outside)), /outside the image/)
  assert.throws(() => photo().extract({ ...outside, left: -1 }), /left must be/)
})

test('rotate turns clockwise', async () => {
  const quarter = await render(corner().rotate(90))
  assert.deepEqual([size(quarter), quarter.at(1, 0)], [[2, 4], RED])
  const half = await render(corner().rotate(180))
  assert.deepEqual([size(half), half.at(3, 1)], [[4, 2], RED])
  const threeQuarters = await render(corner().rotate(270))
  assert.deepEqual([size(threeQuarters), threeQuarters.at(0, 3)], [[2, 4], RED])
  assert.throws(() => corner().rotate(45), /90, 180 or 270/)
})

test('flip mirrors vertically and flop horizontally', async () => {
  assert.deepEqual((await render(corner().flip())).at(0, 1), RED)
  assert.deepEqual((await render(corner().flop())).at(3, 0), RED)
})

test('operations run in call order', async () => {
  const region = { left: 0, top: 0, width: 20, height: 20 }
  const cropFirst = await render(photo().extract(region).resize({ width: 40 }))
  const resizeFirst = await render(photo().resize({ width: 40 }).extract(region))
  assert.deepEqual([size(cropFirst), size(resizeFirst)], [[40, 40], [20, 20]])
})

test('grayscale removes colour and keeps transparency', async () => {
  const [r, g, b] = (await render(photo().grayscale())).at(70, 10)
  assert.ok(r === g && g === b)
  const clear = await new Img(png(4, 4, () => [9, 9, 9, 0])).grayscale().toBuffer()
  assert.equal((await new Img(clear).metadata()).hasAlpha, true)
})

const detailed = () => new Img(bmp(64, 64, (x, y) => [(x * 37) & 255, (y * 59) & 255, (x * y) & 255]))

for (const format of ['jpeg', 'webp']) {
  test(`${format} quality controls the size`, async () => {
    const low = await detailed()[format]({ quality: 30 }).toBuffer()
    const high = await detailed()[format]({ quality: 90 }).toBuffer()
    assert.ok(low.length < high.length, `${low.length} < ${high.length}`)
    assert.deepEqual(await detailed().toFormat(format, { quality: 30 }).toBuffer(), low)
    const standard = await detailed()[format]({ quality: 80 }).toBuffer()
    assert.deepEqual(await detailed()[format]().toBuffer(), standard, 'default is 80')
  })
}

test('png() selects PNG', async () => {
  assert.equal(await formatOf(await detailed().png().toBuffer()), 'png')
})

test('lossless WebP keeps every pixel', async () => {
  const webp = await detailed().webp({ lossless: true }).toBuffer()
  const pixels = (img) => img.toFormat('bmp').toBuffer()
  assert.deepEqual(await pixels(new Img(webp)), await pixels(detailed()))
})

test('rejects quality outside 1-100', () => {
  for (const quality of [0, 101, -1, 50.5, NaN]) {
    assert.throws(() => detailed().jpeg({ quality }), /quality must be 1-100/)
  }
})

test('WebP rejects sides over 16383', async () => {
  const wide = new Img(bmp(16384, 1, () => RED))
  await assert.rejects(wide.webp().toBuffer(), /WebP supports at most 16383/)
})

// Smooth, so that JPEG loss stays small and only real misplacement shows up.
const smooth = (w, h) => bmp(w, h, (x, y) => [(x * 255) / w, (y * 255) / h, 128])

test('shrinking a JPEG matches shrinking the same pixels from BMP', async () => {
  const jpeg = await new Img(smooth(801, 603)).jpeg({ quality: 100 }).toBuffer()
  for (const options of [
    { width: 100 },
    { width: 90, height: 90 },
    { width: 90, height: 90, fit: 'inside' },
    { width: 60, height: 150, fit: 'fill' },
    { width: 399, withoutEnlargement: true },
  ]) {
    const a = await render(new Img(jpeg).resize(options))
    const b = await render(new Img(smooth(801, 603)).resize(options))
    assert.deepEqual(size(a), size(b), JSON.stringify(options))
    for (const [x, y] of [[1, 1], [a.width - 2, 1], [a.width >> 1, a.height >> 1], [2, a.height - 2]]) {
      a.at(x, y).forEach((v, i) => assert.ok(Math.abs(v - b.at(x, y)[i]) <= 6, `${JSON.stringify(options)} at ${x},${y}: ${a.at(x, y)} vs ${b.at(x, y)}`))
    }
  }
})

test('shrinking a rotated JPEG uses its upright size', async () => {
  const jpeg = withOrientation(await new Img(smooth(800, 400)).jpeg().toBuffer(), 6)
  const out = await render(new Img(jpeg).resize({ width: 50 }))
  assert.deepEqual(size(out), [50, 100])
  assert.ok(out.at(25, 2)[0] < 20 && out.at(25, 97)[0] > 235, 'red still grows along the original width')
})

test('rejects truncated JPEGs instead of filling in grey', async () => {
  const jpeg = await new Img(smooth(800, 600)).jpeg().toBuffer()
  for (const keep of [0.95, 0.5, 0.1]) {
    const cut = jpeg.subarray(0, Math.floor(jpeg.length * keep))
    await assert.rejects(new Img(cut).toFormat('png').toBuffer(), /Failed to decode/, `kept ${keep}`)
    await assert.rejects(new Img(cut).resize({ width: 80 }).toBuffer(), /Failed to decode/, `kept ${keep}, resized`)
  }
})

test('shrinking a JPEG ignores hidden pixels past its edge', async () => {
  // Losslessly cropped photos keep whole 8x8 blocks: here black columns 801-807 lie outside the image.
  const jpeg = await new Img(bmp(808, 600, (x) => (x > 800 ? [0, 0, 0] : [255, 255, 255]))).jpeg({ quality: 100 }).toBuffer()
  const frame = jpeg.indexOf(Buffer.from([0xff, 0xc0]))
  assert.equal(jpeg.readUInt16BE(frame + 7), 808)
  jpeg.writeUInt16BE(801, frame + 7)
  for (const width of [50, 100, 200]) {
    const out = await render(new Img(jpeg).resize({ width }))
    assert.ok(out.at(width - 1, 10)[0] >= 250, `width ${width}: ${out.at(width - 1, 10)}`)
  }
})

test('shrinking an odd-sized JPEG does not shift the picture', async () => {
  const wave = (v) => 128 + 120 * Math.sin(v)
  const meanError = async (w, h) => {
    const source = bmp(w, h, (x, y) => [wave(x / 6), wave(y / 6), wave((x + y) / 8)])
    const jpeg = await new Img(source).jpeg({ quality: 100 }).toBuffer()
    const a = await render(new Img(jpeg).resize({ width: 100 }))
    const b = await render(new Img(source).resize({ width: 100 }))
    let error = 0
    for (let y = 0; y < a.height; y++) for (let x = 0; x < 100; x++) a.at(x, y).forEach((v, i) => (error += Math.abs(v - b.at(x, y)[i])))
    return error / (a.height * 300)
  }
  // Even sizes show how much the two shrinking methods differ anyway. Drift gave 6 times that.
  const normal = await meanError(800, 600)
  for (const [w, h] of [[801, 603], [807, 605]]) {
    const error = await meanError(w, h)
    assert.ok(error < normal * 1.5, `${w}x${h}: mean error ${error.toFixed(1)}, normally ${normal.toFixed(1)}`)
  }
})
