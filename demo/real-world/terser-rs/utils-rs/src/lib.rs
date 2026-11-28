//! JS bindings for `lib/utils/`: generated from the signatures in `port.rs` by rust-anything.
//! Regenerate with `rust-anything refresh` after changing them.

use napi_derive::napi;

pub mod js;
pub mod port;
pub mod wire;

#[allow(unused_imports)]
use serde_json::Value;
pub mod utf16;

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".into())
}

#[allow(dead_code)]
fn run<T>(f: impl FnOnce() -> Result<T, String>) -> napi::Result<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(result) => result.map_err(napi::Error::from_reason),
        Err(payload) => Err(napi::Error::from_reason(format!(
            "Rust panic: {}",
            panic_message(&*payload)
        ))),
    }
}

/// `regexp_is_safe`.
#[napi(js_name = "regexp_is_safe")]
pub fn regexp_is_safe(source: String) -> napi::Result<String> {
    run(move || {
        let source = crate::js::from_json(&source)?;
        let out = port::regexp_is_safe(source)?;
        crate::js::to_json(&out)
    })
}

/// `characters`.
#[napi(js_name = "characters")]
pub fn characters(str: String) -> napi::Result<String> {
    run(move || {
        let str = crate::js::from_json(&str)?;
        let out = port::characters(str)?;
        crate::js::to_json(&out)
    })
}

/// `member`.
#[napi(js_name = "member")]
pub fn member(name: String, array: String) -> napi::Result<String> {
    run(move || {
        let name = crate::js::from_json(&name)?;
        let array = crate::js::from_json(&array)?;
        let out = port::member(name, array)?;
        crate::js::to_json(&out)
    })
}

/// `regexp_source_fix`.
#[napi(js_name = "regexp_source_fix")]
pub fn regexp_source_fix(source: String) -> napi::Result<String> {
    run(move || {
        let source = crate::js::from_json(&source)?;
        let out = port::regexp_source_fix(source)?;
        crate::js::to_json(&out)
    })
}

/// `sort_regexp_flags`.
#[napi(js_name = "sort_regexp_flags")]
pub fn sort_regexp_flags(flags: String) -> napi::Result<String> {
    run(move || {
        let flags = crate::js::from_json(&flags)?;
        let out = port::sort_regexp_flags(flags)?;
        crate::js::to_json(&out)
    })
}

/// `string_template`.
#[napi(js_name = "string_template")]
pub fn string_template(text: String, props: String) -> napi::Result<String> {
    run(move || {
        let text = crate::js::from_json(&text)?;
        let props = crate::js::from_json(&props)?;
        let out = port::string_template(text, props)?;
        crate::js::to_json(&out)
    })
}

// ---- the binary wire ------------------------------------------------------------------------

type WireBuffers = (
    napi::bindgen_prelude::Uint8Array,
    napi::bindgen_prelude::Uint8Array,
    napi::bindgen_prelude::Uint32Array,
);

thread_local! {
    static WIRE: std::cell::RefCell<Option<WireBuffers>> = const { std::cell::RefCell::new(None) };
    static PENDING: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    static SCRATCH: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Registers the argument, result and argument-length buffers `index.cjs` uses.
#[napi(js_name = "rustAnythingWireInit")]
pub fn rust_anything_wire_init(
    input: napi::bindgen_prelude::Uint8Array,
    output: napi::bindgen_prelude::Uint8Array,
    len: napi::bindgen_prelude::Uint32Array,
) {
    WIRE.with(|w| *w.borrow_mut() = Some((input, output, len)));
}

/// Copies a result that did not fit into the (now larger) result buffer.
#[napi(js_name = "rustAnythingWireFlush")]
pub fn rust_anything_wire_flush() -> f64 {
    let bytes = PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()));
    WIRE.with(|w| {
        let mut w = w.borrow_mut();
        let Some((_, output, _)) = w.as_mut() else {
            return -1.0;
        };
        // SAFETY: the call is synchronous; JS does not touch `output` until it returns.
        let out = unsafe { output.as_mut() };
        let n = bytes.len().min(out.len());
        out[..n].copy_from_slice(&bytes[..n]);
        n as f64
    })
}

/// Reads the argument bytes (`wLen[0]` of them), runs `f`, and writes its result; a negative
/// return is the size of a result that did not fit, kept for `rustAnythingWireFlush`.
fn wire_io(
    f: impl FnOnce(&mut wire::Reader, &mut wire::Writer) -> Result<(), String>,
) -> napi::Result<f64> {
    WIRE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some((input, output, len)) = guard.as_mut() else {
            return Err(napi::Error::from_reason(
                "rust-anything: the wire buffers are not registered",
            ));
        };
        let len = (len.first().copied().unwrap_or(0) as usize).min(input.len());
        let mut w = wire::Writer(SCRATCH.with(|s| std::mem::take(&mut *s.borrow_mut())));
        w.0.clear();
        let result = run(|| f(&mut wire::Reader::new(&input[..len]), &mut w));
        let keep = |w: wire::Writer| SCRATCH.with(|s| *s.borrow_mut() = w.0);
        match result {
            // A result of another shape than the TS type: JS runs the call through JSON.
            Err(e) if e.reason.starts_with(wire::MISMATCH) => {
                keep(w);
                return Ok(f64::NAN);
            }
            Err(e) => {
                keep(w);
                let mut m = wire::Writer::default();
                m.string16(&e.reason);
                // SAFETY: the call is synchronous; JS does not touch `output` until it returns.
                let out = unsafe { output.as_mut() };
                if m.0.len() > out.len() {
                    return Err(e);
                }
                out[..m.0.len()].copy_from_slice(&m.0);
                return Ok(f64::INFINITY);
            }
            Ok(()) => {}
        }
        // SAFETY: the call is synchronous; JS does not touch `output` until it returns.
        let out = unsafe { output.as_mut() };
        let n = w.0.len();
        if n > out.len() {
            PENDING.with(|p| *p.borrow_mut() = w.0);
            return Ok(-(n as f64));
        }
        out[..n].copy_from_slice(&w.0);
        keep(w);
        Ok(n as f64)
    })
}

static S_REGEXP_IS_SAFE_0: wire::Schema = wire::Schema::Dyn;
static S_REGEXP_IS_SAFE_OUT: wire::Schema = wire::Schema::Dyn;

/// `regexp_is_safe` over the binary wire.
#[napi(js_name = "regexp_is_safeWire")]
pub fn regexp_is_safe_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let source: serde_json::Value = wire::read_value(r, &S_REGEXP_IS_SAFE_0)?;
        let out = &port::regexp_is_safe(source)?;
        wire::write_value(w, out, &S_REGEXP_IS_SAFE_OUT)?;
        Ok(())
    })
}

static S_CHARACTERS_0: wire::Schema = wire::Schema::Dyn;
static S_CHARACTERS_OUT: wire::Schema = wire::Schema::Dyn;

/// `characters` over the binary wire.
#[napi(js_name = "charactersWire")]
pub fn characters_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let str: serde_json::Value = wire::read_value(r, &S_CHARACTERS_0)?;
        let out = &port::characters(str)?;
        wire::write_value(w, out, &S_CHARACTERS_OUT)?;
        Ok(())
    })
}

static S_MEMBER_0: wire::Schema = wire::Schema::Dyn;
static S_MEMBER_1: wire::Schema = wire::Schema::Dyn;
static S_MEMBER_OUT: wire::Schema = wire::Schema::Dyn;

/// `member` over the binary wire.
#[napi(js_name = "memberWire")]
pub fn member_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let name: serde_json::Value = wire::read_value(r, &S_MEMBER_0)?;
        let array: serde_json::Value = wire::read_value(r, &S_MEMBER_1)?;
        let out = &port::member(name, array)?;
        wire::write_value(w, out, &S_MEMBER_OUT)?;
        Ok(())
    })
}

static S_REGEXP_SOURCE_FIX_0: wire::Schema = wire::Schema::Dyn;
static S_REGEXP_SOURCE_FIX_OUT: wire::Schema = wire::Schema::Dyn;

/// `regexp_source_fix` over the binary wire.
#[napi(js_name = "regexp_source_fixWire")]
pub fn regexp_source_fix_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let source: serde_json::Value = wire::read_value(r, &S_REGEXP_SOURCE_FIX_0)?;
        let out = &port::regexp_source_fix(source)?;
        wire::write_value(w, out, &S_REGEXP_SOURCE_FIX_OUT)?;
        Ok(())
    })
}

static S_SORT_REGEXP_FLAGS_0: wire::Schema = wire::Schema::Dyn;
static S_SORT_REGEXP_FLAGS_OUT: wire::Schema = wire::Schema::Dyn;

/// `sort_regexp_flags` over the binary wire.
#[napi(js_name = "sort_regexp_flagsWire")]
pub fn sort_regexp_flags_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let flags: serde_json::Value = wire::read_value(r, &S_SORT_REGEXP_FLAGS_0)?;
        let out = &port::sort_regexp_flags(flags)?;
        wire::write_value(w, out, &S_SORT_REGEXP_FLAGS_OUT)?;
        Ok(())
    })
}

static S_STRING_TEMPLATE_0: wire::Schema = wire::Schema::Dyn;
static S_STRING_TEMPLATE_1: wire::Schema = wire::Schema::Dyn;
static S_STRING_TEMPLATE_OUT: wire::Schema = wire::Schema::Dyn;

/// `string_template` over the binary wire.
#[napi(js_name = "string_templateWire")]
pub fn string_template_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let text: serde_json::Value = wire::read_value(r, &S_STRING_TEMPLATE_0)?;
        let props: serde_json::Value = wire::read_value(r, &S_STRING_TEMPLATE_1)?;
        let out = &port::string_template(text, props)?;
        wire::write_value(w, out, &S_STRING_TEMPLATE_OUT)?;
        Ok(())
    })
}
