use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::mem::DropGuard;
use std::num::NonZeroUsize;
use std::os::windows::io::AsRawHandle;
use std::ptr::{self, NonNull};

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, FlushViewOfFile, MEMORY_MAPPED_VIEW_ADDRESS,
    MapViewOfFile, PAGE_READONLY, PAGE_READWRITE, UnmapViewOfFile,
};

use crate::Access;

pub(crate) fn map_file(
    file: &File,
    len: NonZeroUsize,
    access: Access,
) -> io::Result<NonNull<c_void>> {
    let (protection, view_access) = match access {
        Access::ReadOnly => (PAGE_READONLY, FILE_MAP_READ),
        Access::ReadWrite => (PAGE_READWRITE, FILE_MAP_WRITE),
    };
    // SAFETY: The file handle is live with the requested access. Null
    // security attributes and name request an unnamed mapping.
    let handle = unsafe {
        CreateFileMappingW(
            file.as_raw_handle(),
            ptr::null(),
            protection,
            0,
            0,
            ptr::null(),
        )
    };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let handle = DropGuard::new(handle, |handle| {
        // SAFETY: The guard owns the successful CreateFileMappingW handle.
        unsafe { CloseHandle(handle) };
    });

    // SAFETY: The guard keeps the mapping handle live. The view begins at
    // file offset zero and uses the nonzero length checked by the caller.
    let view = unsafe { MapViewOfFile(*handle, view_access, 0, 0, len.get()) };
    // Capture the last OS error before the guard closes the mapping handle.
    NonNull::new(view.Value).ok_or_else(io::Error::last_os_error)
}

/// # Safety
/// The base and complete range must refer to a live writable view.
pub(crate) unsafe fn flush(base: *mut u8, offset: usize, len: NonZeroUsize) -> io::Result<()> {
    // SAFETY: The caller guarantees that the full range lies in the view.
    if unsafe { FlushViewOfFile(base.add(offset).cast(), len.get()) } != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// # Safety
/// The base must be the start of a live view that is no longer in use.
pub(crate) unsafe fn unmap(base: *mut c_void, _len: usize) -> io::Result<()> {
    // SAFETY: The caller passes the exact address returned by MapViewOfFile.
    if unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: base }) } != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
