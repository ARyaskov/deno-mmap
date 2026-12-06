#![deny(unsafe_op_in_unsafe_fn)]

use std::ffi::{CStr, c_char, c_void};
use std::fs::OpenOptions;
use std::io;
use std::num::NonZeroUsize;
use std::ptr::{self, NonNull};

#[cfg(unix)]
#[path = "unix.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;

const DEFAULT_SIZE: u64 = 1024 * 1024;

#[derive(Clone, Copy)]
enum Access {
    ReadOnly,
    ReadWrite,
}

impl Access {
    fn is_writable(self) -> bool {
        matches!(self, Self::ReadWrite)
    }
}

enum OpenError {
    InvalidLength,
    NotRegularFile,
    Io(io::Error),
}

impl From<io::Error> for OpenError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl OpenError {
    fn status(self) -> i32 {
        match self {
            Self::InvalidLength => -2,
            Self::NotRegularFile => -3,
            Self::Io(error) => io_status(error),
        }
    }
}

fn io_status(error: io::Error) -> i32 {
    error.raw_os_error().filter(|&code| code > 0).unwrap_or(-4)
}

struct Mapping {
    base: NonNull<c_void>,
    len: NonZeroUsize,
}

fn open_mapping(path: &str, access: Access, minimum: u64) -> Result<Mapping, OpenError> {
    // Reject unsupported sizes before opening or creating the file.
    if minimum > isize::MAX as u64 {
        return Err(OpenError::InvalidLength);
    }
    let writable = access.is_writable();
    let mut options = OpenOptions::new();
    options.read(true).write(writable).create(writable);
    #[cfg(unix)]
    platform::configure_open(&mut options);
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(OpenError::NotRegularFile);
    }

    let current = if writable {
        // Dropping the file after mapping releases the writer lock.
        file.lock()?;
        file.metadata()?.len()
    } else {
        metadata.len()
    };

    let target = match current.max(minimum) {
        0 if writable => DEFAULT_SIZE,
        len => len,
    };
    if target > isize::MAX as u64 {
        return Err(OpenError::InvalidLength);
    }
    let len = NonZeroUsize::new(target as usize).ok_or(OpenError::InvalidLength)?;
    if target > current {
        file.set_len(target)?;
    }
    let base = platform::map_file(&file, len, access)?;
    Ok(Mapping { base, len })
}

/// Opens a mapping and returns zero on success or an error code.
///
/// # Safety
/// The path must point to a readable NUL-terminated string for the duration of
/// this call. Both outputs must be writable, aligned, and disjoint.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mmap_v3_open(
    path: *const c_char,
    writable: u8,
    minimum: u64,
    base_out: *mut *mut c_void,
    len_out: *mut usize,
) -> i32 {
    const INVALID_ARGUMENT: i32 = -1;

    let access = match writable {
        0 => Access::ReadOnly,
        1 => Access::ReadWrite,
        _ => return INVALID_ARGUMENT,
    };
    if path.is_null() || base_out.is_null() || len_out.is_null() {
        return INVALID_ARGUMENT;
    }
    // SAFETY: The caller guarantees the path is readable and NUL-terminated.
    let Ok(path) = (unsafe { CStr::from_ptr(path) }).to_str() else {
        return INVALID_ARGUMENT;
    };
    let Mapping { base, len } = match open_mapping(path, access, minimum) {
        Ok(mapping) => mapping,
        Err(error) => return error.status(),
    };
    // SAFETY: The caller provides aligned and disjoint storage for both outputs.
    unsafe {
        base_out.write(base.as_ptr());
        len_out.write(len.get());
    }
    0
}

/// Copies bytes between a live mapping and a caller-owned buffer.
///
/// # Safety
/// For a nonempty copy, the mapping must be live and the range and buffer
/// must be valid for `len` bytes and disjoint. For a write the mapping must
/// be writable and the buffer readable. For a read the buffer must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mmap_v3_copy(
    base: *mut u8,
    offset: usize,
    buffer: *mut u8,
    len: usize,
    write: u8,
) {
    if len == 0 {
        return;
    }
    // SAFETY: The caller guarantees the mapped range and buffer are valid
    // and disjoint, with access appropriate for the selected direction.
    unsafe {
        let mapped = base.add(offset);
        if write == 1 {
            ptr::copy_nonoverlapping(buffer, mapped, len);
        } else {
            ptr::copy_nonoverlapping(mapped, buffer, len);
        }
    }
}

/// Flushes a byte range from a writable mapping.
///
/// # Safety
/// For a nonempty range, `base` must identify a live writable view and
/// the complete range must lie within it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mmap_v3_flush(base: *mut u8, offset: usize, len: usize) -> i32 {
    let Some(len) = NonZeroUsize::new(len) else {
        return 0;
    };
    // SAFETY: The caller guarantees a live writable view containing the range.
    unsafe { platform::flush(base, offset, len) }.map_or_else(io_status, |()| 0)
}

/// Closes a mapping previously returned by `mmap_v3_open`.
///
/// # Safety
/// The view must be live, unused by other callers, and paired with its
/// original length. After a successful close the pointer must not be used.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mmap_v3_close(base: *mut c_void, len: usize) -> i32 {
    // SAFETY: The caller owns the original live view and is done accessing it.
    unsafe { platform::unmap(base, len) }.map_or_else(io_status, |()| 0)
}
