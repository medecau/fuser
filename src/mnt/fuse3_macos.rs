//! macOS FSKit mount helper via libfuse3 (macFUSE 5.1+, libfuse3-macos path).
//!
//! Unlike the Linux libfuse3 path (`fuse3.rs`), this module does NOT return a
//! `DevFuse` fd.  The FSKit bridge routes I/O through XPC; there is no kernel fd
//! to read from.  `FskitSession` (in `fskit/session.rs`) calls `fuse_session_loop`
//! directly and receives requests via the `fuse_lowlevel_ops` callbacks.
//!
//! This module only handles the mount/unmount side.

use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use crate::SessionACL;
use crate::mnt::MountOption;
use crate::mnt::fuse3_lowlevel_sys::{
    fuse_lowlevel_ops, fuse_session_destroy, fuse_session_mount, fuse_session_new,
    fuse_session_t,
};
use crate::mnt::with_fuse_args;

fn ensure_last_os_error() -> io::Error {
    let err = io::Error::last_os_error();
    match err.raw_os_error() {
        Some(0) => io::Error::new(io::ErrorKind::Other, "Unspecified error"),
        _ => err,
    }
}

/// Mount the filesystem and return the opaque `fuse_session*`.
///
/// `userdata` is passed through to `fuse_session_new()` and will be
/// recoverable from any callback via `fuse_req_userdata(req)`.
///
/// # Safety
/// `ops` must remain valid for the lifetime of the returned session.
/// `userdata` must outlive the session.
pub(crate) unsafe fn mount(
    mountpoint: &Path,
    ops: &fuse_lowlevel_ops,
    userdata: *mut libc::c_void,
    options: &[MountOption],
    acl: SessionACL,
) -> io::Result<fuse_session_t> {
    let mountpoint_c = CString::new(mountpoint.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Mountpoint contains NUL byte"))?;

    with_fuse_args(options, acl, |args| {
        let se = unsafe {
            fuse_session_new(
                args,
                ops as *const _,
                std::mem::size_of::<fuse_lowlevel_ops>(),
                userdata,
            )
        };
        if se.is_null() {
            return Err(ensure_last_os_error());
        }
        let ret = unsafe { fuse_session_mount(se, mountpoint_c.as_ptr()) };
        if ret != 0 {
            unsafe { fuse_session_destroy(se) };
            return Err(ensure_last_os_error());
        }
        Ok(se)
    })
}

/// Unmount and destroy a previously mounted session.
///
/// # Safety
/// `se` must be a valid pointer returned by `mount()`.
pub(crate) unsafe fn umount(se: fuse_session_t) {
    use crate::mnt::fuse3_lowlevel_sys::fuse_session_unmount;
    unsafe {
        fuse_session_unmount(se);
        fuse_session_destroy(se);
    }
}
