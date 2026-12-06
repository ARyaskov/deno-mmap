use std::ffi::{CStr, c_void};
use std::fs::{File, OpenOptions};
use std::io;
use std::ptr;

const INVALID_ARGUMENT: i32 = -1;
const INVALID_LENGTH: i32 = -2;
const NOT_REGULAR_FILE: i32 = -3;
const OS_ERROR: i32 = -4;
const DEFAULT_SIZE: u64 = 1024 * 1024;

fn status(error: io::Error) -> i32 {
    error
        .raw_os_error()
        .filter(|&code| code > 0)
        .unwrap_or(OS_ERROR)
}

/// Opens a mapping and returns zero on success or an error code.
///
/// # Safety
/// The path must be a valid NUL-terminated UTF-8 string and both outputs
/// must point to writable storage of the declared types.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mmap_v3_open(
    path: *const std::ffi::c_char,
    writable: u8,
    minimum: u64,
    base_out: *mut *mut c_void,
    len_out: *mut usize,
) -> i32 {
    if path.is_null() || base_out.is_null() || len_out.is_null() || writable > 1 {
        return INVALID_ARGUMENT;
    }
    let Ok(path) = (unsafe { CStr::from_ptr(path) }).to_str() else {
        return INVALID_ARGUMENT;
    };
    match open_mapping(path, writable == 1, minimum) {
        Ok((base, len)) => {
            unsafe {
                base_out.write(base);
                len_out.write(len);
            }
            0
        }
        Err(code) => code,
    }
}

fn open_mapping(path: &str, writable: bool, minimum: u64) -> Result<(*mut c_void, usize), i32> {
    // Check before opening so invalid sizes cannot create a file.
    if minimum > isize::MAX as u64 {
        return Err(INVALID_LENGTH);
    }
    let mut options = OpenOptions::new();
    options.read(true).write(writable).create(writable);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o644).custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(status)?;
    if !file.metadata().map_err(status)?.is_file() {
        return Err(NOT_REGULAR_FILE);
    }

    // Serialize size decisions made by library writers. The lock is released
    // when the file handle is dropped after mapping.
    if writable {
        file.lock().map_err(status)?;
    }
    let current = file.metadata().map_err(status)?.len();
    let mut target = current.max(minimum);
    if writable && target == 0 {
        target = DEFAULT_SIZE;
    }
    if target == 0 || target > isize::MAX as u64 {
        return Err(INVALID_LENGTH);
    }
    if target > current {
        file.set_len(target).map_err(status)?;
    }
    let len = target as usize;
    map_file(&file, len, writable).map(|base| (base, len))
}

#[cfg(unix)]
fn map_file(file: &File, len: usize, writable: bool) -> Result<*mut c_void, i32> {
    use std::os::fd::AsRawFd;
    let (protection, flags) = if writable {
        (libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED)
    } else {
        (libc::PROT_READ, libc::MAP_PRIVATE)
    };
    let base = unsafe { libc::mmap(ptr::null_mut(), len, protection, flags, file.as_raw_fd(), 0) };
    if base == libc::MAP_FAILED {
        return Err(status(io::Error::last_os_error()));
    }
    if base.is_null() {
        unsafe { libc::munmap(base, len) };
        return Err(OS_ERROR);
    }
    Ok(base)
}

#[cfg(windows)]
fn map_file(file: &File, len: usize, writable: bool) -> Result<*mut c_void, i32> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Memory::{
        CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MapViewOfFile, PAGE_READONLY,
        PAGE_READWRITE,
    };

    let (protection, access) = if writable {
        (PAGE_READWRITE, FILE_MAP_WRITE)
    } else {
        (PAGE_READONLY, FILE_MAP_READ)
    };
    let map = unsafe {
        CreateFileMappingW(
            file.as_raw_handle(),
            ptr::null(),
            protection,
            0,
            0,
            ptr::null(),
        )
    };
    if map.is_null() {
        return Err(status(io::Error::last_os_error()));
    }
    let view = unsafe { MapViewOfFile(map, access, 0, 0, len) };
    let result = if view.Value.is_null() {
        Err(status(io::Error::last_os_error()))
    } else {
        Ok(view.Value)
    };
    unsafe { CloseHandle(map) };
    result
}

/// # Safety
/// The range in the live mapping and the buffer must be valid for `len`
/// bytes and must not overlap. Writes require a writable mapping.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mmap_v3_copy(
    base: *mut u8,
    offset: usize,
    buffer: *mut u8,
    len: usize,
    write: u8,
) {
    let mapped = unsafe { base.add(offset) };
    if write == 1 {
        unsafe { ptr::copy_nonoverlapping(buffer, mapped, len) };
    } else {
        unsafe { ptr::copy_nonoverlapping(mapped, buffer, len) };
    }
}

/// # Safety
/// `base` must identify a writable view and the range must lie within it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mmap_v3_flush(base: *mut u8, offset: usize, len: usize) -> i32 {
    #[cfg(unix)]
    let success = {
        let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if page_size <= 0 {
            return status(io::Error::last_os_error());
        }
        let prefix = offset % page_size as usize;
        let start = unsafe { base.add(offset - prefix) };
        unsafe { libc::msync(start.cast(), len + prefix, libc::MS_SYNC) == 0 }
    };
    #[cfg(windows)]
    let success = unsafe {
        windows_sys::Win32::System::Memory::FlushViewOfFile(base.add(offset).cast(), len) != 0
    };
    if success {
        0
    } else {
        status(io::Error::last_os_error())
    }
}

/// # Safety
/// The view must be live and `len` must be its original length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mmap_v3_close(base: *mut c_void, _len: usize) -> i32 {
    #[cfg(unix)]
    let success = unsafe { libc::munmap(base, _len) == 0 };
    #[cfg(windows)]
    let success = {
        use windows_sys::Win32::System::Memory::{MEMORY_MAPPED_VIEW_ADDRESS, UnmapViewOfFile};
        unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: base }) != 0 }
    };
    if success {
        0
    } else {
        status(io::Error::last_os_error())
    }
}
