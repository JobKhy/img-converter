use crate::codec::{check_size, fail, invalid, to_8bit};
use fast_image_resize::{ResizeOptions, Resizer};
use image::metadata::Orientation;
use image::DynamicImage;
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
      _ => Err(invalid(format!("fit must be 'cover', 'fill' or 'inside', got '{name}'"))),
    }
  }
}

#[derive(Clone, Copy, Debug)]
pub enum Op {
  Resize { width: Option<u32>, height: Option<u32>, fit: Fit, without_enlargement: bool },
  Extract { left: u32, top: u32, width: u32, height: u32 },
  /// Covers rotate, flip and flop.
  Orient(Orientation),
  Grayscale,
}

pub fn apply(mut img: DynamicImage, op: &Op) -> Result<DynamicImage> {
  match *op {
    Op::Resize { width, height, fit, without_enlargement } => {
      let (width, height) = target_size(&img, width, height, fit, without_enlargement);
      resize(img, width, height, fit)
    }
    Op::Extract { left, top, width, height } => {
      let fits = |start: u32, len: u32, max: u32| u64::from(start) + u64::from(len) <= u64::from(max);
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
  img: &DynamicImage,
  width: Option<u32>,
  height: Option<u32>,
  fit: Fit,
  without_enlargement: bool,
) -> (u32, u32) {
  let (from_w, from_h) = (f64::from(img.width()), f64::from(img.height()));
  let scaled = |scale: f64| ((from_w * scale).round().max(1.0) as u32, (from_h * scale).round().max(1.0) as u32);
  let (to_w, to_h) = match (width, height) {
    (Some(w), Some(h)) if fit == Fit::Inside => scaled((f64::from(w) / from_w).min(f64::from(h) / from_h)),
    (Some(w), Some(h)) => (w, h),
    (Some(w), None) => (w, scaled(f64::from(w) / from_w).1),
    (None, Some(h)) => (scaled(f64::from(h) / from_h).0, h),
    (None, None) => (img.width(), img.height()),
  };
  if without_enlargement {
    (to_w.min(img.width()), to_h.min(img.height()))
  } else {
    (to_w, to_h)
  }
}

fn resize(img: DynamicImage, width: u32, height: u32, fit: Fit) -> Result<DynamicImage> {
  if (width, height) == (img.width(), img.height()) {
    return Ok(img);
  }
  check_size(width, height)?;
  let mut out = DynamicImage::new(width, height, img.color());
  // The defaults are Lanczos3 with premultiplied alpha.
  let mut options = ResizeOptions::new();
  if fit == Fit::Cover {
    options = options.fit_into_destination(None);
  }
  Resizer::new().resize(&img, &mut out, &options).map_err(|e| fail(format!("Failed to resize image: {e}")))?;
  Ok(out)
}
