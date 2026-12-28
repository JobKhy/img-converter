use image::{DynamicImage, ImageFormat};
use napi::{Error, Result, Status};
use std::fmt::Display;
use std::io::Cursor;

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

/// Decodes to 8-bit RGB, or RGBA when the source has alpha.
pub fn decode(data: &[u8]) -> Result<(DynamicImage, Format)> {
  let format = Format::detect(data)?;
  let img = image::load_from_memory_with_format(data, format.codec())
    .map_err(|e| fail(format!("Failed to decode image: {e}")))?;
  Ok((to_8bit(img), format))
}

fn to_8bit(img: DynamicImage) -> DynamicImage {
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
    _ => encoder.encode(&img.to_rgb8(), width, height, jpeg_encoder::ColorType::Rgb),
  };
  result.map_err(|e| fail(format!("Failed to encode image: {e}")))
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
