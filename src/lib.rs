#![deny(clippy::all)]

mod codec;

use napi::bindgen_prelude::*;
use napi_derive::napi;

/// Converts an image synchronously. Prefer `Img` for anything large: it does not block.
#[napi(catch_unwind)]
pub fn convert_image_file(input_data: Buffer, format: String) -> Result<Buffer> {
  let format = codec::Format::parse(&format)?;
  let (img, _) = codec::decode(&input_data)?;
  Ok(codec::encode(&img, format, Default::default())?.into())
}
