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
