# Image Converter

Fast image conversion and resizing for Node.js, written in Rust with [napi-rs](https://napi.rs). One 3.5 MB native binary, no runtime dependencies.

- Reads and writes **PNG, JPEG, WebP, GIF, BMP and TIFF**
- Resizes, crops, rotates, mirrors and converts to grayscale
- Runs on worker threads, so it does not block your server
- Turns phone photos upright and converts wide-gamut colours to sRGB automatically

## Installation

```sh
npm i @jobkhy/img-converter
```

Needs Node.js 20 or later. Prebuilt for Windows, macOS and Linux (glibc and musl), on x64 and arm64.

## Usage

```js
import { Img } from '@jobkhy/img-converter'
// or: const { Img } = require('@jobkhy/img-converter')

// Files: the output format follows the extension
await new Img('photo.jpg').resize({ width: 800 }).toFile('photo.webp')

// Buffers
const thumbnail = await new Img(buffer)
  .resize({ width: 200, height: 200 })
  .webp({ quality: 75 })
  .toBuffer()

const { width, height, format, hasAlpha } = await new Img('photo.jpg').metadata()
```

## API

`new Img(input)` takes a `Buffer` or a file path. Operations run in the order you call them, and nothing runs until you ask for output.

### Operations

| Method | What it does |
| --- | --- |
| `resize({ width, height, fit, withoutEnlargement })` | Resizes with Lanczos3. Give one side to keep the proportions. |
| `extract({ left, top, width, height })` | Cuts out a region. |
| `rotate(90 \| 180 \| 270)` | Rotates clockwise. |
| `flip()` / `flop()` | Mirrors top to bottom / left to right. |
| `grayscale()` | Removes colour. |

`fit` applies when you give both sides: `cover` (default) crops from the centre, `inside` fits within the box, and `fill` stretches.

### Output

| Method | What it does |
| --- | --- |
| `jpeg({ quality })` | JPEG, quality 1-100, default 80. Transparent areas become white. |
| `webp({ quality, lossless })` | WebP, quality 1-100, default 80. At most 16383 pixels per side. |
| `png()` | PNG. |
| `toFormat(format, options)` | Any format: `png`, `jpg`, `jpeg`, `webp`, `gif`, `bmp`, `tiff`. |
| `toBuffer()` | Resolves to a `Buffer`. Keeps the input format unless you set one. |
| `toFile(path)` | Writes a file. |
| `metadata()` | Resolves to `{ width, height, format, hasAlpha }` without decoding the pixels. |

### `convertImageFile(buffer, format)`

Converts a buffer and returns the result synchronously. It blocks the event loop, so prefer `Img` in servers.

## Good to know

- Only the first frame of animated GIF and WebP images is read.
- Output is 8 bits per channel, and metadata such as EXIF and GPS position is removed.
- Cut-off or damaged files are rejected where the damage can be detected.
- CMYK JPEGs are converted without their colour profile, so colours can shift. TIFFs with YCbCr JPEG compression are not supported.
- Images over 268 megapixels, or that need more than 1 GB to decode, are rejected.

## Benchmarks

A generated 12-megapixel photo (4000x3000) on Windows x64, median time in milliseconds. Lower is better.

| | 1.x | 2.0 | sharp 0.35 |
| --- | --- | --- | --- |
| JPEG to PNG | 129 | 141 | 396 |
| PNG to JPEG | 322 | 166 | 186 |
| PNG to WebP | - | 361 | 945 |
| PNG to lossless WebP | 228 | 198 | 5165 |
| JPEG to 800px JPEG | - | 34 | 33 |
| PNG to 800px WebP | - | 132 | 202 |

sharp's native packages took 30 MB installed, against 3.5 MB here. sharp makes smaller JPEG files and supports far more formats and operations: choose it if you need AVIF, animation, compositing or text.

Run it yourself with `yarn build && node bench/bench.mjs --sharp <folder with sharp installed>`.

## Upgrading from 1.x

- `convertImageFile` has the same signature, but WebP output is now lossy at quality 80, which is far smaller. Use `new Img(buffer).webp({ lossless: true })` for lossless output.
- Photos are now turned upright using their EXIF data and converted to sRGB. If you rotated them yourself, stop doing so.
- Only the six formats above can be read. 1.x builds could also read some others, such as ICO and QOI.
- 32-bit systems, Android, FreeBSD and RISC-V are no longer supported.
- `convertImage` was documented but never existed. Use `await new Img(input).toFile(output)`.

## License

MIT
