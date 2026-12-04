//! The core/plugin boundary: a tiny C ABI that carries JSON messages.
//!
//! A plugin is a `cdylib` exporting two symbols:
//! * `wprust_build_info() -> *const c_char`: static NUL-terminated JSON
//!   `{"abi":1,"rustc":"...","sdk":"..."}` checked against `build.lock`;
//! * `wprust_plugin_entry(host: *const HostApi) -> *mut PluginApi`.
//!
//! All calls in both directions are `call(method, payload_json) -> buffer_json`
//! where the answer is `{"ok": <value>}` or `{"err": "<message>"}`. Each side
//! frees only the buffers it allocated, through its own `free` function, so
//! the allocators never mix. JSON across the boundary keeps the interface
//! stable even if the internal Rust types of the core evolve.

use std::ffi::{c_char, c_void};

pub const ABI_VERSION: u32 = 1;
pub const ENTRY_SYMBOL: &[u8] = b"wprust_plugin_entry\0";
pub const BUILD_INFO_SYMBOL: &[u8] = b"wprust_build_info\0";

/// An owned byte buffer passed across the boundary.
#[repr(C)]
pub struct BsBuf {
    pub ptr: *mut u8,
    pub len: usize,
    pub cap: usize,
}

impl BsBuf {
    pub fn from_vec(v: Vec<u8>) -> BsBuf {
        let mut v = std::mem::ManuallyDrop::new(v);
        BsBuf { ptr: v.as_mut_ptr(), len: v.len(), cap: v.capacity() }
    }
    /// # Safety
    /// Must be called on the side that allocated the buffer, exactly once.
    pub unsafe fn into_vec(self) -> Vec<u8> {
        if self.ptr.is_null() {
            return Vec::new();
        }
        unsafe { Vec::from_raw_parts(self.ptr, self.len, self.cap) }
    }
    /// # Safety
    /// The buffer must be alive (not yet freed).
    pub unsafe fn as_slice(&self) -> &[u8] {
        if self.ptr.is_null() {
            return &[];
        }
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

pub type CallFn = unsafe extern "C" fn(
    this: *mut c_void,
    method: *const u8,
    method_len: usize,
    payload: *const u8,
    payload_len: usize,
) -> BsBuf;
pub type FreeFn = unsafe extern "C" fn(buf: BsBuf);

/// Services offered by the core to one plugin. `ctx` identifies the plugin.
#[repr(C)]
pub struct HostApi {
    pub abi_version: u32,
    pub ctx: *mut c_void,
    pub call: CallFn,
    pub free: FreeFn,
}

/// The plugin side of the boundary.
#[repr(C)]
pub struct PluginApi {
    pub abi_version: u32,
    pub state: *mut c_void,
    pub call: CallFn,
    pub free: FreeFn,
    pub drop: unsafe extern "C" fn(state: *mut c_void),
}

pub type EntryFn = unsafe extern "C" fn(host: *const HostApi) -> *mut PluginApi;
pub type BuildInfoFn = unsafe extern "C" fn() -> *const c_char;

/// Encodes a successful answer.
pub fn ok_json(v: &serde_json::Value) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "ok": v })).unwrap_or_else(|_| b"{\"err\":\"encode\"}".to_vec())
}
/// Encodes a failed answer.
pub fn err_json(msg: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "err": msg })).unwrap_or_else(|_| b"{\"err\":\"encode\"}".to_vec())
}
/// Decodes an answer envelope.
pub fn decode_answer(bytes: &[u8]) -> Result<serde_json::Value, String> {
    let v: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| format!("bad answer: {e}"))?;
    if let Some(e) = v.get("err") {
        return Err(e.as_str().unwrap_or("error").to_string());
    }
    Ok(v.get("ok").cloned().unwrap_or(serde_json::Value::Null))
}
