#![deny(clippy::all)]

mod codec;
mod ops;

use codec::{EncodeOptions, Format};
use image::metadata::Orientation;
use napi::bindgen_prelude::*;
use napi_derive::napi;
use ops::{Fit, Op};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::Arc;

/// Converts an image synchronously. Prefer `Img` for anything large: it does not block.
#[napi]
pub fn convert_image_file(input_data: Buffer, format: String) -> Result<Buffer> {
  let format = Format::parse(&format)?;
  guard(|| {
    let (img, _) = codec::decode(&input_data, |_, _| 1.0)?;
    Ok(codec::encode(&img, format, EncodeOptions::default())?.into())
  })
}

#[napi(object)]
pub struct Metadata {
  pub width: u32,
  pub height: u32,
  #[napi(ts_type = "'png' | 'jpeg' | 'bmp' | 'gif' | 'tiff' | 'webp'")]
  pub format: String,
  pub has_alpha: bool,
}

#[napi(object)]
#[derive(Default)]
pub struct OutputOptions {
  /// 1-100, for JPEG and lossy WebP. Default: 80.
  pub quality: Option<f64>,
  /// WebP only. Default: false.
  pub lossless: Option<bool>,
}

#[napi(object)]
pub struct ResizeOptions {
  pub width: Option<f64>,
  pub height: Option<f64>,
  /// How to fit when both sides are given. Default: `cover`, which crops from the centre.
  #[napi(ts_type = "'cover' | 'fill' | 'inside'")]
  pub fit: Option<String>,
  /// Keep images that are already smaller than the target. Default: false.
  pub without_enlargement: Option<bool>,
}

#[napi(object)]
pub struct Region {
  pub left: f64,
  pub top: f64,
  pub width: f64,
  pub height: f64,
}

/// JS numbers arrive as f64, so that `-1` or `1.5` is an error rather than a wrapped integer.
fn integer(name: &str, value: f64, min: u32) -> Result<u32> {
  if value.fract() == 0.0 && value >= f64::from(min) && value <= f64::from(u32::MAX) {
    return Ok(value as u32);
  }
  let kind = if min == 0 {
    "zero or a positive integer"
  } else {
    "a positive integer"
  };
  Err(codec::invalid(format!(
    "{name} must be {kind}, got {value}"
  )))
}

enum Input {
  Bytes(Buffer),
  File(String),
}

impl Input {
  fn read<T>(&self, use_bytes: impl FnOnce(&[u8]) -> Result<T>) -> Result<T> {
    match self {
      Self::Bytes(bytes) => use_bytes(bytes),
      Self::File(path) => use_bytes(
        &std::fs::read(path).map_err(|e| codec::fail(format!("Cannot read {path}: {e}")))?,
      ),
    }
  }
}

/// Everything a worker thread needs; cloning it is cheap because the input is shared.
#[derive(Clone)]
struct Pipeline {
  input: Arc<Input>,
  ops: Vec<Op>,
  format: Option<Format>,
  options: EncodeOptions,
}

impl Pipeline {
  fn run(&self, fallback: Option<Format>) -> Result<Vec<u8>> {
    guard(|| {
      let mut ops = self.ops.clone();
      let (mut img, source) = self.input.read(|bytes| {
        codec::decode(bytes, |width, height| {
          ops::plan_shrink(&mut ops, width, height)
        })
      })?;
      for op in &ops {
        img = ops::apply(img, op)?;
      }
      codec::encode(
        &img,
        self.format.or(fallback).unwrap_or(source),
        self.options,
      )
    })
  }
}

/// A decoder bug must reject the promise, not take the whole Node process down.
fn guard<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
  catch_unwind(AssertUnwindSafe(work))
    .unwrap_or_else(|_| Err(codec::fail("Internal error while processing the image")))
}

/// An image pipeline. Operations apply in the order they are called.
/// Nothing runs until `toBuffer()`, `toFile()` or `metadata()`.
#[napi]
pub struct Img {
  pipeline: Pipeline,
}

#[napi]
impl Img {
  /// Takes the encoded image, or the path of a file holding it.
  #[napi(constructor)]
  pub fn new(input: Either<Buffer, String>) -> Self {
    let input = Arc::new(match input {
      Either::A(bytes) => Input::Bytes(bytes),
      Either::B(path) => Input::File(path),
    });
    Self {
      pipeline: Pipeline {
        input,
        ops: Vec::new(),
        format: None,
        options: EncodeOptions::default(),
      },
    }
  }

  /// Resizes with Lanczos3. With only one side given, the other follows the aspect ratio.
  #[napi]
  pub fn resize(&mut self, options: ResizeOptions) -> Result<&Self> {
    if options.width.is_none() && options.height.is_none() {
      return Err(codec::invalid("resize needs a width or height"));
    }
    self.pipeline.ops.push(Op::Resize {
      width: options.width.map(|v| integer("width", v, 1)).transpose()?,
      height: options
        .height
        .map(|v| integer("height", v, 1))
        .transpose()?,
      fit: options.fit.as_deref().map_or(Ok(Fit::Cover), Fit::parse)?,
      without_enlargement: options.without_enlargement.unwrap_or(false),
    });
    Ok(self)
  }

  /// Cuts out a region.
  #[napi]
  pub fn extract(&mut self, region: Region) -> Result<&Self> {
    self.pipeline.ops.push(Op::Extract {
      left: integer("left", region.left, 0)?,
      top: integer("top", region.top, 0)?,
      width: integer("width", region.width, 1)?,
      height: integer("height", region.height, 1)?,
    });
    Ok(self)
  }

  /// Rotates clockwise. EXIF orientation is already applied when the image is read.
  #[napi]
  pub fn rotate(&mut self, #[napi(ts_arg_type = "90 | 180 | 270")] degrees: f64) -> Result<&Self> {
    self.pipeline.ops.push(Op::Orient(match degrees {
      90.0 => Orientation::Rotate90,
      180.0 => Orientation::Rotate180,
      270.0 => Orientation::Rotate270,
      _ => {
        return Err(codec::invalid(format!(
          "rotate takes 90, 180 or 270 degrees, got {degrees}"
        )))
      }
    }));
    Ok(self)
  }

  /// Mirrors top to bottom.
  #[napi]
  pub fn flip(&mut self) -> &Self {
    self
      .pipeline
      .ops
      .push(Op::Orient(Orientation::FlipVertical));
    self
  }

  /// Mirrors left to right.
  #[napi]
  pub fn flop(&mut self) -> &Self {
    self
      .pipeline
      .ops
      .push(Op::Orient(Orientation::FlipHorizontal));
    self
  }

  #[napi]
  pub fn grayscale(&mut self) -> &Self {
    self.pipeline.ops.push(Op::Grayscale);
    self
  }

  /// Sets the output format. Without it, the format follows the output file extension or the input.
  #[napi]
  pub fn to_format(&mut self, format: String, options: Option<OutputOptions>) -> Result<&Self> {
    self.output(Format::parse(&format)?, options)
  }

  #[napi]
  pub fn jpeg(
    &mut self,
    #[napi(ts_arg_type = "{ quality?: number }")] options: Option<OutputOptions>,
  ) -> Result<&Self> {
    self.output(Format::Jpeg, options)
  }

  #[napi]
  pub fn png(&mut self) -> Result<&Self> {
    self.output(Format::Png, None)
  }

  #[napi]
  pub fn webp(&mut self, options: Option<OutputOptions>) -> Result<&Self> {
    self.output(Format::WebP, options)
  }

  fn output(&mut self, format: Format, options: Option<OutputOptions>) -> Result<&Self> {
    let OutputOptions { quality, lossless } = options.unwrap_or_default();
    let mut encode = EncodeOptions {
      lossless: lossless.unwrap_or(false),
      ..Default::default()
    };
    if let Some(quality) = quality {
      if quality.fract() != 0.0 || !(1.0..=100.0).contains(&quality) {
        return Err(codec::invalid(format!(
          "quality must be 1-100, got {quality}"
        )));
      }
      encode.quality = quality as u8;
    }
    self.pipeline.format = Some(format);
    self.pipeline.options = encode;
    Ok(self)
  }

  #[napi(ts_return_type = "Promise<Buffer>")]
  pub fn to_buffer(&self) -> AsyncTask<ToBuffer> {
    AsyncTask::new(ToBuffer(self.pipeline.clone()))
  }

  #[napi(ts_return_type = "Promise<void>")]
  pub fn to_file(&self, path: String) -> AsyncTask<ToFile> {
    AsyncTask::new(ToFile(self.pipeline.clone(), path))
  }

  /// Reads the header only. Dimensions are those of the upright image.
  #[napi(ts_return_type = "Promise<Metadata>")]
  pub fn metadata(&self) -> AsyncTask<ReadMetadata> {
    AsyncTask::new(ReadMetadata(self.pipeline.input.clone()))
  }
}

pub struct ToBuffer(Pipeline);

impl Task for ToBuffer {
  type Output = Vec<u8>;
  type JsValue = Buffer;

  fn compute(&mut self) -> Result<Self::Output> {
    self.0.run(None)
  }

  fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
    Ok(output.into())
  }
}

pub struct ToFile(Pipeline, String);

impl Task for ToFile {
  type Output = ();
  type JsValue = ();

  fn compute(&mut self) -> Result<()> {
    let Self(pipeline, path) = self;
    let extension = Path::new(path.as_str())
      .extension()
      .and_then(|e| e.to_str())
      .unwrap_or_default();
    let fallback = if pipeline.format.is_none() {
      Some(Format::parse(extension)?)
    } else {
      None
    };
    let bytes = pipeline.run(fallback)?;
    std::fs::write(&*path, bytes).map_err(|e| codec::fail(format!("Cannot write {path}: {e}")))
  }

  fn resolve(&mut self, _env: Env, _output: ()) -> Result<()> {
    Ok(())
  }
}

pub struct ReadMetadata(Arc<Input>);

impl Task for ReadMetadata {
  type Output = codec::Info;
  type JsValue = Metadata;

  fn compute(&mut self) -> Result<Self::Output> {
    guard(|| self.0.read(codec::info))
  }

  fn resolve(&mut self, _env: Env, info: Self::Output) -> Result<Metadata> {
    Ok(Metadata {
      width: info.width,
      height: info.height,
      format: info.format.name().to_owned(),
      has_alpha: info.has_alpha,
    })
  }
}
