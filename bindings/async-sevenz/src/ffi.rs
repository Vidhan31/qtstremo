#![allow(
    clippy::module_inception,
    clippy::undocumented_unsafe_blocks,
    clippy::multiple_unsafe_ops_per_block,
    reason = "Generated autocxx FFI bindings"
)]

use autocxx::prelude::*;
use std::ffi::c_void;
use std::sync::mpsc as std_mpsc;
use tokio::sync::mpsc;

include_cpp! {
    #include "cpp/wrappers_api.h"

    // Safety policy
    safety!(unsafe)

    // Allow types
    generate!("SevenZArchive")
    generate!("OpenArchive")
    generate!("GetLastOpenArchiveError")
    generate!("CloseArchive")
    generate!("ExtractEntry")
    generate!("GetArchiveItemCount")
    generate!("GetArchiveItemName")
    generate!("FreeString")
    generate!("IsArchiveItemFolder")
    generate!("GetArchiveItemSize")
    generate!("GetArchiveItemIndex")
}

// Re-export generated items so they are directly in crate::ffi
pub use ffi::*;

pub enum ReaderRequest {
    Read(u32),
    Seek(i64, u32),
}

pub enum ReaderResponse {
    Read(Vec<u8>),
    Seek(u64),
    /// Sanitized driver-side failure summary (io kind/os-error only;
    /// never paths, which the underlying reader's errors may contain).
    Error(String),
}

#[repr(C)]
pub struct RustReaderContext {
    // Channel to send requests to the async driver
    pub tx: mpsc::UnboundedSender<(ReaderRequest, std_mpsc::Sender<ReaderResponse>)>,
}

/// Reads up to `size` bytes from the async reader behind `ctx`.
///
/// # Safety
///
/// `ctx` must point to a live [`RustReaderContext`], `buf` must be
/// writable for `size` bytes, and a non-null `processed` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_read_cb(
    ctx: *mut c_void,
    buf: *mut c_void,
    size: u32,
    processed: *mut u32,
) -> i32 {
    if ctx.is_null() || buf.is_null() {
        return -1; // E_FAIL
    }
    // SAFETY: caller contract requires a live RustReaderContext.
    let ctx = unsafe { &*ctx.cast::<RustReaderContext>() };
    let (resp_tx, resp_rx) = std_mpsc::channel();

    if ctx.tx.send((ReaderRequest::Read(size), resp_tx)).is_err() {
        return -1; // E_FAIL
    }

    match resp_rx.recv() {
        Ok(ReaderResponse::Read(data)) => {
            let bytes_to_copy =
                std::cmp::min(usize::try_from(size).unwrap_or(usize::MAX), data.len());
            // SAFETY: caller contract requires buf writable for `size`
            // bytes and bytes_to_copy <= size; data is `bytes_to_copy`
            // bytes long by construction.
            unsafe {
                std::ptr::copy_nonoverlapping(data.as_ptr(), buf.cast::<u8>(), bytes_to_copy);
            }
            if !processed.is_null() {
                // SAFETY: caller contract requires non-null `processed`
                // to be writable.
                unsafe {
                    *processed = u32::try_from(bytes_to_copy).unwrap_or(u32::MAX);
                }
            }
            0 // S_OK
        }
        Ok(ReaderResponse::Error(summary)) => {
            tracing::debug!(error = %summary, "7z reader read failed");
            -1 // E_FAIL
        }
        _ => -1, // Error
    }
}

/// Seeks the async reader behind `ctx` and reports the new position.
///
/// # Safety
///
/// `ctx` must point to a live [`RustReaderContext`] and a non-null
/// `new_pos` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_seek_cb(
    ctx: *mut c_void,
    offset: i64,
    origin: u32,
    new_pos: *mut u64,
) -> i32 {
    if ctx.is_null() || new_pos.is_null() {
        return -1; // E_FAIL
    }
    // SAFETY: caller contract requires a live RustReaderContext.
    let ctx = unsafe { &*ctx.cast::<RustReaderContext>() };
    let (resp_tx, resp_rx) = std_mpsc::channel();

    if ctx
        .tx
        .send((ReaderRequest::Seek(offset, origin), resp_tx))
        .is_err()
    {
        return -1;
    }

    match resp_rx.recv() {
        Ok(ReaderResponse::Seek(pos)) => {
            // SAFETY: non-null checked above; caller contract requires
            // `new_pos` to be writable.
            unsafe {
                *new_pos = pos;
            }
            0
        }
        Ok(ReaderResponse::Error(summary)) => {
            tracing::debug!(error = %summary, "7z reader seek failed");
            -1
        }
        _ => -1,
    }
}
