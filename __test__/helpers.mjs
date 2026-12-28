import { deflateSync } from 'node:zlib'

/** Builds a 24-bit BMP. `pixel(x, y)` returns [r, g, b]. */
export function bmp(width, height, pixel) {
  const stride = (width * 3 + 3) & ~3
  const buf = Buffer.alloc(54 + stride * height)
  buf.write('BM')
  buf.writeUInt32LE(buf.length, 2)
  buf.writeUInt32LE(54, 10)
  buf.writeUInt32LE(40, 14)
  buf.writeInt32LE(width, 18)
  buf.writeInt32LE(height, 22)
  buf.writeUInt16LE(1, 26)
  buf.writeUInt16LE(24, 28)
  for (let y = 0; y < height; y++) {
    let at = 54 + stride * (height - 1 - y) // rows are stored bottom-up
    for (let x = 0; x < width; x++) {
      const [r, g, b] = pixel(x, y)
      buf[at++] = b
      buf[at++] = g
      buf[at++] = r
    }
  }
  return buf
}

/** Pixel reader for 24/32-bit BMP output: returns { width, height, at(x, y) -> [r, g, b] }. */
export function readBmp(buf) {
  const start = buf.readUInt32LE(10)
  const width = buf.readInt32LE(18)
  const rawHeight = buf.readInt32LE(22)
  const height = Math.abs(rawHeight)
  const bytes = buf.readUInt16LE(28) / 8
  const stride = (width * bytes + 3) & ~3
  const at = (x, y) => {
    const row = rawHeight > 0 ? height - 1 - y : y
    const i = start + row * stride + x * bytes
    return [buf[i + 2], buf[i + 1], buf[i]]
  }
  return { width, height, at }
}

/** Inserts an EXIF segment holding only an orientation tag right after a JPEG's SOI marker. */
export function withOrientation(jpeg, orientation) {
  const exif = Buffer.from(
    'ffe10022' + '457869660000' + '49492a0008000000' + '0100' + '1201030001000000' + '00000000' + '00000000',
    'hex',
  )
  exif[28] = orientation
  return Buffer.concat([jpeg.subarray(0, 2), exif, jpeg.subarray(2)])
}

const crcTable = Array.from({ length: 256 }, (_, n) => {
  for (let k = 0; k < 8; k++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1
  return n >>> 0
})
const crc = (buf) => (buf.reduce((c, b) => crcTable[(c ^ b) & 255] ^ (c >>> 8), 0xffffffff) ^ 0xffffffff) >>> 0

/** Builds one PNG chunk with a valid checksum. */
export function chunk(type, data) {
  const body = Buffer.concat([Buffer.from(type), data])
  const out = Buffer.alloc(body.length + 8)
  out.writeUInt32BE(data.length, 0)
  body.copy(out, 4)
  out.writeUInt32BE(crc(body), body.length + 4)
  return out
}

/** Builds an RGBA PNG. `pixel(x, y)` returns [r, g, b, a]. */
export function png(width, height, pixel) {
  const header = Buffer.alloc(13)
  header.writeUInt32BE(width, 0)
  header.writeUInt32BE(height, 4)
  header.set([8, 6], 8)
  const rows = []
  for (let y = 0; y < height; y++) {
    rows.push(0)
    for (let x = 0; x < width; x++) rows.push(...pixel(x, y))
  }
  return Buffer.concat([
    Buffer.from('89504e470d0a1a0a', 'hex'),
    chunk('IHDR', header),
    chunk('IDAT', deflateSync(Buffer.from(rows))),
    chunk('IEND', Buffer.alloc(0)),
  ])
}
