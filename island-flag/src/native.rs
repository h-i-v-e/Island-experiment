//! Length-delimited C interface. Each result belongs to exactly one caller.
use std::{panic::catch_unwind, ptr, slice};

use crate::{FlagError, MAX_BUNDLE, Result, run_command};

const OK: i32 = 0;
const INVALID: i32 = 1;
const BAD_OUTPUT: i32 = 2;
const INTERNAL: i32 = 3;

#[repr(C)]
#[derive(Default)]
pub struct MotuFlagBytes {
    pub data: *const u8,
    pub len: usize,
}

impl MotuFlagBytes {
    fn owned(bytes: Vec<u8>) -> Self {
        if bytes.is_empty() {
            return Self::default();
        }
        // Box the slice so deallocation only needs the length, not Vec capacity.
        let raw = Box::into_raw(bytes.into_boxed_slice());
        Self {
            data: raw.cast(),
            len: raw.len(),
        }
    }

    /// # Safety
    /// A non-null buffer within the limit must be readable for the returned borrow.
    unsafe fn input(&self, name: &str) -> Result<&[u8]> {
        if self.len > MAX_BUNDLE {
            return Err(FlagError::Invalid(format!(
                "{name} exceeds {MAX_BUNDLE} bytes"
            )));
        }
        if self.len == 0 {
            return Ok(&[]);
        }
        if self.data.is_null() {
            return Err(FlagError::Invalid(format!("Missing {name} bytes")));
        }
        // SAFETY: The caller provides readable storage; the limit fits isize.
        Ok(unsafe { slice::from_raw_parts(self.data, self.len) })
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn GetMotuFlagApiVersion() -> u32 {
    1
}

#[derive(serde::Serialize)]
struct Diagnostic<'a> {
    error: &'a str,
}

fn failure(status: i32, message: &str) -> (i32, Vec<u8>) {
    let error = &message[..message.floor_char_boundary(4096)];
    let bytes = serde_json::to_vec(&Diagnostic { error })
        .unwrap_or_else(|_| br#"{"error":"Flag command failed"}"#.to_vec());
    (status, bytes)
}

/// Runs one command. All nonempty results, including errors, must be released.
///
/// # Safety
/// Each non-null input within its length limit must refer to readable bytes in
/// one allocation, unchanged for this call. A non-null `out` must be writable,
/// distinct from the inputs, exclusively accessed and free of live results.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn RunMotuFlag(
    request: MotuFlagBytes,
    payload: MotuFlagBytes,
    out: *mut MotuFlagBytes,
) -> i32 {
    if out.is_null() || !out.is_aligned() {
        return BAD_OUTPUT;
    }

    let (status, bytes) = catch_unwind(|| {
        // SAFETY: Input borrows are confined to this synchronous command.
        let result = unsafe {
            request
                .input("request")
                .and_then(|command| run_command(command, payload.input("payload")?))
        };
        match result {
            Ok(bytes) => (OK, bytes),
            Err(error) => failure(INVALID, &error.to_string()),
        }
    })
    .unwrap_or_else(|_| failure(INTERNAL, "Internal flag library error"));

    // SAFETY: Caller provides exclusive storage; its initial contents can be uninitialised.
    unsafe { out.write(MotuFlagBytes::owned(bytes)) };
    status
}

/// Releases a result and empties the original descriptor.
///
/// # Safety
/// Pass null, an empty descriptor or an unchanged, exclusively owned result
/// from this library. No borrowed views of the bytes may remain in use.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn FreeMotuFlagBytes(out: *mut MotuFlagBytes) {
    if out.is_null() || !out.is_aligned() {
        return;
    }
    // SAFETY: The caller grants exclusive access to an initialised descriptor.
    let bytes = unsafe { out.replace(MotuFlagBytes::default()) };
    if !bytes.data.is_null() {
        let raw = ptr::slice_from_raw_parts_mut(bytes.data.cast_mut(), bytes.len);
        // SAFETY: This reconstructs exactly the slice transferred by owned().
        unsafe { drop(Box::from_raw(raw)) };
    }
}
