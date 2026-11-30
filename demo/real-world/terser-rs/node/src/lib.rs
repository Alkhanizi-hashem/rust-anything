//! `terser-rs` as a Node addon. Two functions, both taking and returning JSON text (the wrapper in
//! `package/index.js` encodes the options and decodes the result, and builds Terser's `Error` objects):
//!
//! - `minifySync(files, options)`: runs `minify` and returns the result's JSON text;
//! - `minifyAsync(files, options)`: the same on the libuv thread pool, as a Promise of the text.
//!
//! The work happens in [`engine::run`], on a thread with a 512 MB stack.
use napi::bindgen_prelude::AsyncTask;
use napi::{Env, Task};
use napi_derive::napi;

pub mod engine;

/// `minify` on JSON text, on the calling thread (which waits for the minifier's own thread).
#[napi]
pub fn minify_sync(files: String, options: String) -> String {
    engine::run(&files, &options)
}

pub struct MinifyTask {
    files: String,
    options: String,
}

impl Task for MinifyTask {
    type Output = String;
    type JsValue = String;

    fn compute(&mut self) -> napi::Result<String> {
        Ok(engine::run(&self.files, &self.options))
    }

    fn resolve(&mut self, _env: Env, output: String) -> napi::Result<String> {
        Ok(output)
    }
}

/// `minify` on JSON text, off the main thread: a Promise of the result's JSON text.
#[napi]
pub fn minify_async(files: String, options: String) -> AsyncTask<MinifyTask> {
    AsyncTask::new(MinifyTask { files, options })
}
