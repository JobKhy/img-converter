use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbImage};
use napi::{Error, Result, Status};
use qcms::{DataType, Intent, Profile, Transform};
use std::fmt::Display;
use std::io::Cursor;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::{DecoderOptions, JpegScale};
use zune_jpeg::JpegDecoder;

/// Same default as sharp: 0x3FFF * 0x3FFF.
const MAX_PIXELS: u64 = 268_402_689;
/// Enough for 8-bit RGBA at the pixel limit.
const MAX_DECODED_BYTES: u64 = MAX_PIXELS * 4;
const MAX_WEBP_SIDE: u32 = 16383;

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
    Self {
      quality: 80,
      lossless: false,
    }
  }
}

pub struct Info {
  pub width: u32,
  pub height: u32,
  pub format: Format,
  pub has_alpha: bool,
}

enum Decoder<'a> {
  /// Owns its input because the TIFF codec does too: one shared instantiation saves 350 kB.
  Jpeg(Box<JpegDecoder<ZCursor<Vec<u8>>>>),
  Other(Box<dyn ImageDecoder + 'a>),
}

struct Source<'a> {
  /// Dimensions are those of the upright image.
  info: Info,
  orientation: Orientation,
  profile: Option<Vec<u8>>,
  decoder: Decoder<'a>,
}

/// Reads the header and rejects oversized images before any pixels are allocated.
fn open(data: &[u8]) -> Result<Source<'_>> {
  let format = Format::detect(data)?;
  let mut source = if format == Format::Jpeg {
    open_jpeg(data)?
  } else {
    open_other(data, format)?
  };
  let info = &mut source.info;
  check_size(info.width, info.height)?;
  if matches!(
    source.orientation,
    Orientation::Rotate90
      | Orientation::Rotate270
      | Orientation::Rotate90FlipH
      | Orientation::Rotate270FlipH
  ) {
    std::mem::swap(&mut info.width, &mut info.height);
  }
  Ok(source)
}

fn open_jpeg(data: &[u8]) -> Result<Source<'static>> {
  let options = DecoderOptions::default()
    .set_strict_mode(false)
    .set_max_width(usize::MAX)
    .set_max_height(usize::MAX)
    .jpeg_set_out_colorspace(ColorSpace::RGB);
  let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data.to_vec()), options);
  decoder.decode_headers().map_err(decode_error)?;
  let (width, height) = decoder.dimensions().unwrap_or_default();
  if width == 0 || height == 0 {
    return Err(decode_error("the JPEG has no dimensions"));
  }
  Ok(Source {
    info: Info {
      width: width as u32,
      height: height as u32,
      format: Format::Jpeg,
      has_alpha: false,
    },
    // Broken EXIF must not make an otherwise readable photo fail.
    orientation: decoder
      .exif()
      .and_then(|exif| Orientation::from_exif_chunk(exif))
      .unwrap_or(Orientation::NoTransforms),
    profile: decoder.icc_profile(),
    decoder: Decoder::Jpeg(Box::new(decoder)),
  })
}

fn open_other(data: &[u8], format: Format) -> Result<Source<'_>> {
  let mut reader = ImageReader::with_format(Cursor::new(data), format.codec());
  let mut limits = Limits::default();
  limits.max_alloc = Some(MAX_DECODED_BYTES);
  reader.limits(limits);
  let mut decoder = reader.into_decoder().map_err(decode_error)?;
  let (width, height) = decoder.dimensions();
  check_size(width, height)?;
  if decoder.total_bytes() > MAX_DECODED_BYTES {
    return Err(fail(format!(
      "Image of {width}x{height} needs too much memory to decode"
    )));
  }
  Ok(Source {
    info: Info {
      width,
      height,
      format,
      has_alpha: decoder.color_type().has_alpha(),
    },
    orientation: decoder.orientation().unwrap_or(Orientation::NoTransforms),
    profile: decoder.icc_profile().ok().flatten(),
    decoder: Decoder::Other(Box::new(decoder)),
  })
}

pub fn check_size(width: u32, height: u32) -> Result<()> {
  if u64::from(width) * u64::from(height) > MAX_PIXELS {
    return Err(fail(format!(
      "Image of {width}x{height} exceeds pixel limit of {MAX_PIXELS}"
    )));
  }
  Ok(())
}

fn decode_error(e: impl Display) -> Error {
  fail(format!("Failed to decode image: {e}"))
}

pub fn info(data: &[u8]) -> Result<Info> {
  open(data).map(|source| source.info)
}

/// Decodes to upright 8-bit sRGB, or RGBA when the source has alpha.
///
/// `shrink` gets the upright size and returns how many source pixels go into one output pixel.
/// JPEGs then decode at a half, quarter or eighth of the size, never below what is needed.
pub fn decode(data: &[u8], shrink: impl FnOnce(u32, u32) -> f64) -> Result<(DynamicImage, Format)> {
  let Source {
    info,
    orientation,
    profile,
    decoder,
  } = open(data)?;
  let mut img = match decoder {
    Decoder::Jpeg(decoder) => decode_jpeg(*decoder, shrink(info.width, info.height))?,
    Decoder::Other(decoder) => {
      shrink(info.width, info.height);
      to_8bit(DynamicImage::from_decoder(decoder).map_err(decode_error)?)
    }
  };
  if let Some(profile) = profile {
    img = to_srgb(img, &profile);
  }
  img.apply_orientation(orientation);
  Ok((img, info.format))
}

fn decode_jpeg(mut decoder: JpegDecoder<ZCursor<Vec<u8>>>, ratio: f64) -> Result<DynamicImage> {
  // Otherwise a cut-off file decodes "successfully", with grey where data is missing.
  decoder.set_incremental_mode(true);
  let (width, height) = decoder.dimensions().unwrap_or_default();
  // A side that does not divide evenly ends in a partial pixel, blended with hidden padding. That
  // pixel is cropped off below, so only shrink where this shifts the output by under 1/4 pixel.
  let negligible = |rest: usize| rest as f64 / ratio <= 0.25;
  let shrink = [
    (8, JpegScale::Eighth),
    (4, JpegScale::Quarter),
    (2, JpegScale::Half),
  ]
  .into_iter()
  .find(|&(by, scale)| {
    ratio >= by as f64
      && negligible(width % by)
      && negligible(height % by)
      // Some rare JPEG types cannot be scaled; those decode in full.
      && decoder.scaled_dimensions(scale).is_some()
  });
  if let Some((_, scale)) = shrink {
    let options = decoder.options().jpeg_set_scale(scale);
    decoder.set_options(options);
  }
  let pixels = decoder.decode().map_err(decode_error)?;
  let (out_w, out_h) = decoder.output_dimensions().unwrap_or_default();
  let img = RgbImage::from_raw(out_w as u32, out_h as u32, pixels)
    .map(DynamicImage::ImageRgb8)
    .ok_or_else(|| decode_error("unexpected JPEG pixel layout"))?;
  let by = shrink.map_or(1, |(by, _)| by);
  let whole = (width / by, height / by);
  Ok(if whole == (out_w, out_h) {
    img
  } else {
    img.crop_imm(0, 0, whole.0 as u32, whole.1 as u32)
  })
}

/// Output carries no colour profile, so wide-gamut pixels must become sRGB or they look washed out.
/// An unusable profile is ignored, as browsers do.
fn to_srgb(mut img: DynamicImage, icc: &[u8]) -> DynamicImage {
  // Bytes 16..20 hold the colour space; grey and CMYK profiles do not describe our RGB pixels.
  if icc.get(16..20) != Some(b"RGB ") {
    return img;
  }
  let Some(source) = Profile::new_from_slice(icc, false).filter(|p| !p.is_sRGB()) else {
    return img;
  };
  let mut srgb = Profile::new_sRGB();
  srgb.precache_output_transform();
  let (kind, pixels): (_, &mut [u8]) = match &mut img {
    DynamicImage::ImageRgb8(rgb) => (DataType::RGB8, rgb),
    DynamicImage::ImageRgba8(rgba) => (DataType::RGBA8, rgba),
    _ => return img,
  };
  if let Some(transform) = Transform::new(&source, &srgb, kind, Intent::Perceptual) {
    transform.apply(pixels);
  }
  img
}

pub fn to_8bit(img: DynamicImage) -> DynamicImage {
  if img.color().has_alpha() {
    DynamicImage::ImageRgba8(img.into_rgba8())
  } else {
    DynamicImage::ImageRgb8(img.into_rgb8())
  }
}

pub fn encode(img: &DynamicImage, format: Format, options: EncodeOptions) -> Result<Vec<u8>> {
  if format == Format::WebP && img.width().max(img.height()) > MAX_WEBP_SIDE {
    return Err(fail(format!(
      "WebP supports at most {MAX_WEBP_SIDE} pixels per side"
    )));
  }
  let mut out = Vec::new();
  match format {
    Format::Jpeg => encode_jpeg(img, options.quality, &mut out)?,
    // Lossless goes to `image`: libwebp packs about 15% tighter but takes 30 times as long.
    Format::WebP if !options.lossless => return encode_webp(img, options.quality),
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
    DynamicImage::ImageRgb8(rgb) => {
      encoder.encode(rgb, width, height, jpeg_encoder::ColorType::Rgb)
    }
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

fn encode_webp(img: &DynamicImage, quality: u8) -> Result<Vec<u8>> {
  let (width, height) = (img.width(), img.height());
  let mut config =
    webp::WebPConfig::new().map_err(|()| fail("Failed to set up the WebP encoder"))?;
  config.quality = f32::from(quality);
  // Over twice as fast as libwebp's default of 4, for files about 2% larger.
  config.method = 2;
  let encoder = match img {
    DynamicImage::ImageRgba8(rgba) => webp::Encoder::from_rgba(rgba, width, height),
    DynamicImage::ImageRgb8(rgb) => webp::Encoder::from_rgb(rgb, width, height),
    _ => return encode_webp(&to_8bit(img.clone()), quality),
  };
  encoder
    .encode_advanced(&config)
    .map(|bytes| bytes.to_vec())
    .map_err(|e| fail(format!("Failed to encode image: {e:?}")))
}

#[cfg(test)]
mod tests {
  use super::*;
  use image::Rgb;
  use moxcms::ColorProfile; // only to build test profiles

  fn red() -> DynamicImage {
    DynamicImage::ImageRgb8(RgbImage::from_pixel(3, 2, Rgb([200, 40, 30])))
  }

  #[test]
  fn display_p3_is_converted_to_srgb() {
    let p3 = ColorProfile::new_display_p3().encode().unwrap();
    let out = to_srgb(red(), &p3).into_rgb8();
    // The same P3 numbers describe a more saturated red, so sRGB needs more red and less green.
    let pixel = out.get_pixel(2, 1);
    assert!(pixel[0] > 205 && pixel[1] < 35, "{pixel:?}");
  }

  #[test]
  fn alpha_survives_colour_conversion() {
    let p3 = ColorProfile::new_display_p3().encode().unwrap();
    let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
      2,
      2,
      image::Rgba([200, 40, 30, 77]),
    ));
    assert_eq!(to_srgb(img, &p3).into_rgba8().get_pixel(1, 1)[3], 77);
  }

  #[test]
  fn invalid_profile_leaves_pixels_alone() {
    assert_eq!(to_srgb(red(), b"not a profile"), red());
  }

  #[test]
  fn decode_applies_the_embedded_profile() {
    let p3 = ColorProfile::new_display_p3().encode().unwrap();
    let mut png = Vec::new();
    let mut encoder = image::codecs::png::PngEncoder::new(&mut png);
    image::ImageEncoder::set_icc_profile(&mut encoder, p3).unwrap();
    red().write_with_encoder(encoder).unwrap();
    assert!(
      decode(&png, |_, _| 1.0)
        .unwrap()
        .0
        .into_rgb8()
        .get_pixel(0, 0)[0]
        > 205
    );
  }

  fn jpeg(pixels: &[u8], width: u16, height: u16, color: jpeg_encoder::ColorType) -> Vec<u8> {
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 100)
      .encode(pixels, width, height, color)
      .unwrap();
    out
  }

  #[test]
  fn jpeg_shrinks_while_decoding() {
    let shrunk = |width: u16, height: u16, ratio: f64| {
      let pixels = vec![90; usize::from(width) * usize::from(height) * 3];
      let data = jpeg(&pixels, width, height, jpeg_encoder::ColorType::Rgb);
      let (img, _) = decode(&data, |_, _| ratio).unwrap();
      (img.width(), img.height())
    };
    assert_eq!(shrunk(200, 104, 1.9), (200, 104));
    assert_eq!(shrunk(200, 104, 2.0), (100, 52));
    assert_eq!(shrunk(200, 104, 7.9), (50, 26));
    assert_eq!(shrunk(200, 104, 50.0), (25, 13));
    // An eighth would cut 7 of 807 pixels, nearly a whole output pixel, so settle for a half.
    assert_eq!(shrunk(807, 600, 8.0), (403, 300));
  }

  #[test]
  fn truncated_progressive_jpeg_is_an_error() {
    let pixels: Vec<u8> = (0..200 * 200 * 3).map(|i| (i * 7 % 251) as u8).collect();
    let mut data = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut data, 90);
    encoder.set_progressive(true);
    encoder
      .encode(&pixels, 200, 200, jpeg_encoder::ColorType::Rgb)
      .unwrap();
    for ratio in [1.0, 8.0] {
      assert!(decode(&data, |_, _| ratio).is_ok());
      assert!(decode(&data[..data.len() / 2], |_, _| ratio).is_err());
    }
  }

  #[test]
  fn grey_and_cmyk_jpegs_become_rgb() {
    let grey = decode(
      &jpeg(&[90; 64], 8, 8, jpeg_encoder::ColorType::Luma),
      |_, _| 1.0,
    )
    .unwrap()
    .0;
    let pixel = grey.as_rgb8().expect("RGB").get_pixel(4, 4).0;
    assert!(pixel.iter().all(|v| v.abs_diff(90) <= 2), "{pixel:?}");

    // No ink at all is white.
    let cmyk = decode(
      &jpeg(&[0; 256], 8, 8, jpeg_encoder::ColorType::Cmyk),
      |_, _| 1.0,
    )
    .unwrap()
    .0;
    let pixel = cmyk.as_rgb8().expect("RGB").get_pixel(4, 4).0;
    assert!(pixel.iter().all(|v| *v >= 250), "{pixel:?}");
  }
}
