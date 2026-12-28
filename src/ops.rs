use crate::codec::{check_size, fail, invalid, to_8bit};
use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{PixelType, ResizeOptions, Resizer};
use image::metadata::Orientation;
use image::{DynamicImage, RgbaImage};
use napi::Result;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
  Cover,
  Fill,
  Inside,
}

impl Fit {
  pub fn parse(name: &str) -> Result<Self> {
    match name {
      "cover" => Ok(Self::Cover),
      "fill" => Ok(Self::Fill),
      "inside" => Ok(Self::Inside),
      _ => Err(invalid(format!(
        "fit must be 'cover', 'fill' or 'inside', got '{name}'"
      ))),
    }
  }
}

#[derive(Clone, Copy, Debug)]
pub enum Op {
  Resize {
    width: Option<u32>,
    height: Option<u32>,
    fit: Fit,
    without_enlargement: bool,
  },
  Extract {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
  },
  /// Covers rotate, flip and flop.
  Orient(Orientation),
  Grayscale,
}

/// Pins a leading resize to exact dimensions, worked out from the original size, and returns how far
/// the decoder may shrink the image on the way in.
pub fn plan_shrink(ops: &mut [Op], from_w: u32, from_h: u32) -> f64 {
  let Some(Op::Resize {
    width,
    height,
    fit,
    without_enlargement,
  }) = ops.first_mut()
  else {
    return 1.0;
  };
  let (to_w, to_h) = target_size(
    (from_w, from_h),
    *width,
    *height,
    *fit,
    *without_enlargement,
  );
  (*width, *height, *without_enlargement) = (Some(to_w), Some(to_h), false);
  if *fit == Fit::Inside {
    *fit = Fit::Fill; // the exact size already has the right proportions
  }
  (f64::from(from_w) / f64::from(to_w)).min(f64::from(from_h) / f64::from(to_h))
}

pub fn apply(mut img: DynamicImage, op: &Op) -> Result<DynamicImage> {
  match *op {
    Op::Resize {
      width,
      height,
      fit,
      without_enlargement,
    } => {
      let (width, height) = target_size(
        (img.width(), img.height()),
        width,
        height,
        fit,
        without_enlargement,
      );
      resize(img, width, height, fit)
    }
    Op::Extract {
      left,
      top,
      width,
      height,
    } => {
      let fits =
        |start: u32, len: u32, max: u32| u64::from(start) + u64::from(len) <= u64::from(max);
      if !fits(left, width, img.width()) || !fits(top, height, img.height()) {
        return Err(invalid(format!(
          "extract region {width}x{height} at {left},{top} is outside the image of {}x{}",
          img.width(),
          img.height()
        )));
      }
      Ok(img.crop_imm(left, top, width, height))
    }
    Op::Orient(orientation) => {
      img.apply_orientation(orientation);
      Ok(img)
    }
    Op::Grayscale => Ok(to_8bit(img.grayscale())),
  }
}

fn target_size(
  from: (u32, u32),
  width: Option<u32>,
  height: Option<u32>,
  fit: Fit,
  without_enlargement: bool,
) -> (u32, u32) {
  let (from_w, from_h) = (f64::from(from.0), f64::from(from.1));
  let scaled = |scale: f64| {
    (
      (from_w * scale).round().max(1.0) as u32,
      (from_h * scale).round().max(1.0) as u32,
    )
  };
  let (to_w, to_h) = match (width, height) {
    (Some(w), Some(h)) if fit == Fit::Inside => {
      scaled((f64::from(w) / from_w).min(f64::from(h) / from_h))
    }
    (Some(w), Some(h)) => (w, h),
    (Some(w), None) => (w, scaled(f64::from(w) / from_w).1),
    (None, Some(h)) => (scaled(f64::from(h) / from_h).0, h),
    (None, None) => from,
  };
  if without_enlargement {
    (to_w.min(from.0), to_h.min(from.1))
  } else {
    (to_w, to_h)
  }
}

fn resize(img: DynamicImage, width: u32, height: u32, fit: Fit) -> Result<DynamicImage> {
  if (width, height) == (img.width(), img.height()) {
    return Ok(img);
  }
  check_size(width, height)?;
  let failed = |e: &dyn std::fmt::Display| fail(format!("Failed to resize image: {e}"));
  // Always RGBA: the resizer is built for that layout alone, which keeps the binary small.
  let has_alpha = img.color().has_alpha();
  let rgba = img.into_rgba8();
  let source =
    ImageRef::new(rgba.width(), rgba.height(), &rgba, PixelType::U8x4).map_err(|e| failed(&e))?;
  let mut out = Image::new(width, height, PixelType::U8x4);
  // The default filter is Lanczos3.
  let mut options = ResizeOptions::new().use_alpha(has_alpha);
  if fit == Fit::Cover {
    options = options.fit_into_destination(None);
  }
  Resizer::new()
    .resize(&source, &mut out, &options)
    .map_err(|e| failed(&e))?;
  let out = RgbaImage::from_raw(width, height, out.into_vec())
    .ok_or_else(|| failed(&"unexpected output size"))?;
  let out = DynamicImage::ImageRgba8(out);
  Ok(if has_alpha {
    out
  } else {
    DynamicImage::ImageRgb8(out.into_rgb8())
  })
}
