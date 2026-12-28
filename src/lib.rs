#![deny(clippy::all)]

mod codec;

use codec::{EncodeOptions, Format};
use napi::bindgen_prelude::*;
use napi_derive::napi;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::Arc;

/// Converts an image synchronously. Prefer `Img` for anything large: it does not block.
#[napi]
pub fn convert_image_file(input_data: Buffer, format: String) -> Result<Buffer> {
  let format = Format::parse(&format)?;
  guard(|| {
    let (img, _) = codec::decode(&input_data)?;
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

enum Input {
  Bytes(Buffer),
  File(String),
}

impl Input {
  fn read<T>(&self, use_bytes: impl FnOnce(&[u8]) -> Result<T>) -> Result<T> {
    match self {
      Self::Bytes(bytes) => use_bytes(bytes),
      Self::File(path) => use_bytes(&std::fs::read(path).map_err(|e| codec::fail(format!("Cannot read {path}: {e}")))?),
    }
  }
}

/// Everything a worker thread needs; cloning it is cheap because the input is shared.
#[derive(Clone)]
struct Pipeline {
  input: Arc<Input>,
  format: Option<Format>,
  options: EncodeOptions,
}

impl Pipeline {
  fn run(&self, fallback: Option<Format>) -> Result<Vec<u8>> {
    guard(|| {
      let (img, source) = self.input.read(codec::decode)?;
      codec::encode(&img, self.format.or(fallback).unwrap_or(source), self.options)
    })
  }
}

/// A decoder bug must reject the promise, not take the whole Node process down.
fn guard<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
  catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err(codec::fail("Internal error while processing the image")))
}

/// An image pipeline. Nothing runs until `toBuffer()`, `toFile()` or `metadata()`.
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
    Self { pipeline: Pipeline { input, format: None, options: EncodeOptions::default() } }
  }

  /// Sets the output format. Without it, the format follows the output file extension or the input.
  #[napi]
  pub fn to_format(&mut self, format: String) -> Result<&Self> {
    self.pipeline.format = Some(Format::parse(&format)?);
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
    let extension = Path::new(path.as_str()).extension().and_then(|e| e.to_str()).unwrap_or_default();
    let fallback = if pipeline.format.is_none() { Some(Format::parse(extension)?) } else { None };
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
