use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbImage};
use napi::{Error, Result, Status};
use std::fmt::Display;
use std::io::Cursor;

/// Same default as sharp: 0x3FFF * 0x3FFF.
const MAX_PIXELS: u64 = 268_402_689;

pub fn fail(message: impl Display) -> Error {
  Error::from_reason(message.to_string())
}

pub fn invalid(message: impl Display) -> Error {
  Error::new(Status::InvalidArg, message.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
  Png,
  Jpeg,
  Bmp,
  Gif,
  Tiff,
  WebP,
}

impl Format {
  pub fn parse(name: &str) -> Result<Self> {
    Ok(match name.to_ascii_lowercase().as_str() {
      "png" => Self::Png,
      "jpg" | "jpeg" => Self::Jpeg,
      "bmp" => Self::Bmp,
      "gif" => Self::Gif,
      "tif" | "tiff" => Self::Tiff,
      "webp" => Self::WebP,
      _ => return Err(invalid(format!("Unsupported format: {name}"))),
    })
  }

  fn detect(data: &[u8]) -> Result<Self> {
    match image::guess_format(data) {
      Ok(ImageFormat::Png) => Ok(Self::Png),
      Ok(ImageFormat::Jpeg) => Ok(Self::Jpeg),
      Ok(ImageFormat::Bmp) => Ok(Self::Bmp),
      Ok(ImageFormat::Gif) => Ok(Self::Gif),
      Ok(ImageFormat::Tiff) => Ok(Self::Tiff),
      Ok(ImageFormat::WebP) => Ok(Self::WebP),
      _ => Err(fail("Input is not a supported image")),
    }
  }

  pub fn name(self) -> &'static str {
    match self {
      Self::Png => "png",
      Self::Jpeg => "jpeg",
      Self::Bmp => "bmp",
      Self::Gif => "gif",
      Self::Tiff => "tiff",
      Self::WebP => "webp",
    }
  }

  fn codec(self) -> ImageFormat {
    match self {
      Self::Png => ImageFormat::Png,
      Self::Jpeg => ImageFormat::Jpeg,
      Self::Bmp => ImageFormat::Bmp,
      Self::Gif => ImageFormat::Gif,
      Self::Tiff => ImageFormat::Tiff,
      Self::WebP => ImageFormat::WebP,
    }
  }
}

#[derive(Clone, Copy, Debug)]
pub struct EncodeOptions {
  pub quality: u8,
  pub lossless: bool,
}

impl Default for EncodeOptions {
  fn default() -> Self {
    Self { quality: 80, lossless: false }
  }
}

pub struct Info {
  pub width: u32,
  pub height: u32,
  pub format: Format,
  pub has_alpha: bool,
}

/// Reads the header and rejects oversized images before any pixels are allocated.
fn open(data: &[u8]) -> Result<(impl ImageDecoder + '_, Format)> {
  let format = Format::detect(data)?;
  let mut reader = ImageReader::with_format(Cursor::new(data), format.codec());
  let mut limits = Limits::default();
  limits.max_alloc = Some(MAX_PIXELS * 8);
  reader.limits(limits);
  let decoder = reader.into_decoder().map_err(decode_error)?;
  let (width, height) = decoder.dimensions();
  check_size(width, height)?;
  Ok((decoder, format))
}

pub fn check_size(width: u32, height: u32) -> Result<()> {
  if u64::from(width) * u64::from(height) > MAX_PIXELS {
    return Err(fail(format!("Image of {width}x{height} exceeds pixel limit of {MAX_PIXELS}")));
  }
  Ok(())
}

fn decode_error(e: image::ImageError) -> Error {
  fail(format!("Failed to decode image: {e}"))
}

pub fn info(data: &[u8]) -> Result<Info> {
  let (mut decoder, format) = open(data)?;
  let (mut width, mut height) = decoder.dimensions();
  if matches!(
    decoder.orientation(),
    Ok(Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Rotate90FlipH | Orientation::Rotate270FlipH)
  ) {
    std::mem::swap(&mut width, &mut height);
  }
  Ok(Info { width, height, format, has_alpha: decoder.color_type().has_alpha() })
}

/// Decodes to upright 8-bit RGB, or RGBA when the source has alpha.
pub fn decode(data: &[u8]) -> Result<(DynamicImage, Format)> {
  let (mut decoder, format) = open(data)?;
  // Broken EXIF must not make an otherwise readable photo fail.
  let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
  let mut img = to_8bit(DynamicImage::from_decoder(decoder).map_err(decode_error)?);
  img.apply_orientation(orientation);
  Ok((img, format))
}

pub fn to_8bit(img: DynamicImage) -> DynamicImage {
  if img.color().has_alpha() {
    DynamicImage::ImageRgba8(img.into_rgba8())
  } else {
    DynamicImage::ImageRgb8(img.into_rgb8())
  }
}

pub fn encode(img: &DynamicImage, format: Format, options: EncodeOptions) -> Result<Vec<u8>> {
  let mut out = Vec::new();
  match format {
    Format::Jpeg => encode_jpeg(img, options.quality, &mut out)?,
    Format::WebP => return encode_webp(img, options),
    _ => img
      .write_to(&mut Cursor::new(&mut out), format.codec())
      .map_err(|e| fail(format!("Failed to encode image: {e}")))?,
  }
  Ok(out)
}

fn encode_jpeg(img: &DynamicImage, quality: u8, out: &mut Vec<u8>) -> Result<()> {
  let (Ok(width), Ok(height)) = (u16::try_from(img.width()), u16::try_from(img.height())) else {
    return Err(fail("JPEG supports at most 65535 pixels per side"));
  };
  let encoder = jpeg_encoder::Encoder::new(out, quality);
  let result = match img {
    DynamicImage::ImageRgb8(rgb) => encoder.encode(rgb, width, height, jpeg_encoder::ColorType::Rgb),
    _ => encoder.encode(&flatten(img), width, height, jpeg_encoder::ColorType::Rgb),
  };
  result.map_err(|e| fail(format!("Failed to encode image: {e}")))
}

/// JPEG has no alpha, so blend onto white.
fn flatten(img: &DynamicImage) -> RgbImage {
  let rgba = img.to_rgba8();
  let mut out = RgbImage::new(rgba.width(), rgba.height());
  for (to, from) in out.pixels_mut().zip(rgba.pixels()) {
    let alpha = u32::from(from[3]);
    for channel in 0..3 {
      to[channel] = ((u32::from(from[channel]) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
    }
  }
  out
}

fn encode_webp(img: &DynamicImage, options: EncodeOptions) -> Result<Vec<u8>> {
  let (width, height) = (img.width(), img.height());
  let encoder = match img {
    DynamicImage::ImageRgba8(rgba) => webp::Encoder::from_rgba(rgba, width, height),
    DynamicImage::ImageRgb8(rgb) => webp::Encoder::from_rgb(rgb, width, height),
    _ => return encode_webp(&to_8bit(img.clone()), options),
  };
  encoder
    .encode_simple(options.lossless, f32::from(options.quality))
    .map(|bytes| bytes.to_vec())
    .map_err(|e| fail(format!("Failed to encode image: {e:?}")))
}
