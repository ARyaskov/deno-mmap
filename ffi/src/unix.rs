use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io;
use std::num::NonZeroUsize;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::ptr::{self, NonNull};

use crate::Access;

pub(crate) fn configure_open(options: &mut OpenOptions) {
    options.mode(0o644).custom_flags(libc::O_NONBLOCK);
}

pub(crate) fn map_file(
    file: &File,
    len: NonZeroUsize,
    access: Access,
) -> io::Result<NonNull<c_void>> {
    let (protection, flags) = match access {
        Access::ReadOnly => (libc::PROT_READ, libc::MAP_PRIVATE),
        Access::ReadWrite => (libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED),
    };
    // SAFETY: The file descriptor is live, the length is nonzero, and the OS
    // chooses the address for the view starting at file offset zero.
    let base = unsafe {
        libc::mmap(
            ptr::null_mut(),
            len.get(),
            protection,
            flags,
            file.as_raw_fd(),
            0,
        )
    };
    if base == libc::MAP_FAILED {
        return Err(io::Error::last_os_error());
    }
    let Some(base) = NonNull::new(base) else {
        // SAFETY: mmap succeeded at address zero with this length. The view
        // cannot be represented as a non-null pointer at the FFI boundary.
        unsafe { libc::munmap(base, len.get()) };
        return Err(io::Error::other("mapping starts at address zero"));
    };
    Ok(base)
}

/// # Safety
/// The base and complete range must refer to a live writable view.
pub(crate) unsafe fn flush(base: *mut u8, offset: usize, len: NonZeroUsize) -> io::Result<()> {
    // SAFETY: sysconf with this selector returns the process page size.
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if page_size <= 0 {
        return Err(io::Error::last_os_error());
    }
    let prefix = offset % page_size as usize;
    // SAFETY: Rounding the range start down stays inside the page-aligned
    // view. Adding the prefix to the length preserves the original end.
    let result = unsafe {
        libc::msync(
            base.add(offset - prefix).cast(),
            len.get() + prefix,
            libc::MS_SYNC,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// # Safety
/// The base and length must describe a live view that is no longer in use.
pub(crate) unsafe fn unmap(base: *mut c_void, len: usize) -> io::Result<()> {
    // SAFETY: The caller passes the mapping base and original length.
    if unsafe { libc::munmap(base, len) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
