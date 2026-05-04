//! Session driver for the libfuse3 FSKit backend (macFUSE 5.1+, macOS 15.4+).
//!
//! Unlike the fd-based session loop (`session.rs`), `FskitSession` delegates
//! all I/O to `fuse_session_loop`, which blocks and dispatches through the
//! `fuse_lowlevel_ops` callbacks in `dispatch.rs`.

use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;

use log::info;
use log::warn;

use crate::Filesystem;
use crate::mnt::fuse3_lowlevel_sys::{
    fuse_remove_signal_handlers, fuse_session_loop, fuse_set_signal_handlers, fuse_session_t,
};
use crate::mnt::mount_options::Config;
use crate::notify::Notifier;
use crate::session::SessionACL;

use super::dispatch::{UserData, build_ops};

// ---------------------------------------------------------------------------
// FskitSession
// ---------------------------------------------------------------------------

/// An FSKit-backed session that owns the `Filesystem` and the libfuse3 session.
///
/// Lifetime contract:
///   1. `FskitSession::new()` boxes the `Filesystem` into a `UserData` and
///      converts it to a raw pointer for `fuse_session_new`.
///   2. `FskitSession::run()` calls `fuse_session_loop`, which drives callbacks
///      that alias the raw pointer for the lifetime of the loop.
///   3. `Drop` (or `umount()`) calls `fuse_session_unmount` + `fuse_session_destroy`
///      and then reconstructs the `Box<UserData>` to drop the `Filesystem`.
#[derive(Debug)]
pub(crate) struct FskitSession {
    /// Opaque libfuse3 session pointer.  NULL after `umount()`.
    session: Arc<Mutex<Option<fuse_session_t>>>,
    /// Raw pointer to the heap-allocated UserData.  Non-null until drop.
    ud_ptr: *mut UserData,
    /// Mountpoint for logging.
    mountpoint: CString,
}

// SAFETY: FskitSession owns the session pointer and the userdata pointer.
// fuse_session_loop is safe to call from any thread (libfuse3 is thread-safe).
unsafe impl Send for FskitSession {}

impl FskitSession {
    /// Mount and initialise the FSKit session.
    ///
    /// `filesystem` is moved into a heap-allocated `UserData` and its address
    /// is passed as `userdata` to `fuse_session_new`.
    pub(crate) fn new<FS: Filesystem + Send + 'static>(
        filesystem: FS,
        mountpoint: &Path,
        options: &Config,
    ) -> io::Result<Self> {
        let mountpoint_c = CString::new(mountpoint.as_os_str().as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "mountpoint contains NUL byte"))?;

        let ud = Box::new(UserData {
            fs: Box::new(filesystem),
        });
        let ud_ptr: *mut UserData = Box::into_raw(ud);

        let ops = build_ops();
        // SAFETY: ud_ptr is valid for the session lifetime (destroyed in drop).
        let se = unsafe {
            crate::mnt::fuse3_macos::mount(
                mountpoint,
                &ops,
                ud_ptr as *mut libc::c_void,
                &options.mount_options,
                options.acl,
            )
        };
        let se = match se {
            Ok(se) => se,
            Err(e) => {
                // Reconstruct the Box so the Filesystem is properly dropped.
                drop(unsafe { Box::from_raw(ud_ptr) });
                return Err(e);
            }
        };

        info!("Mounted at {} (FSKit backend)", mountpoint.display());

        Ok(FskitSession {
            session: Arc::new(Mutex::new(Some(se))),
            ud_ptr,
            mountpoint: mountpoint_c,
        })
    }

    /// Block in `fuse_session_loop` until the filesystem is unmounted or a
    /// signal interrupts it.  Returns after `fuse_session_unmount` is called
    /// (either by the OS or by `umount()`).
    pub(crate) fn run(self) -> io::Result<()> {
        let se = {
            let guard = self.session.lock().unwrap();
            match *guard {
                Some(se) => se,
                None => return Ok(()),
            }
        };
        // Signal handlers are optional; ignore errors so the session still
        // works if the process is not the group leader.
        unsafe { fuse_set_signal_handlers(se) };
        let ret = unsafe { fuse_session_loop(se) };
        unsafe { fuse_remove_signal_handlers(se) };
        if ret != 0 {
            Err(io::Error::other("fuse_session_loop returned error"))
        } else {
            Ok(())
        }
    }

    /// Unmount the filesystem; safe to call from a different thread.
    pub(crate) fn umount(&self) -> io::Result<()> {
        if let Some(se) = self.session.lock().unwrap().take() {
            info!("Unmounting {} (FSKit backend)", self.mountpoint.to_string_lossy());
            unsafe { crate::mnt::fuse3_macos::umount(se) };
        }
        Ok(())
    }

    /// Returns an `Arc` clone of the session guard for use in `SessionUnmounter`.
    pub(crate) fn session_arc(&self) -> Arc<Mutex<Option<fuse_session_t>>> {
        self.session.clone()
    }

    /// Returns a `Notifier` that always returns an error (FSKit bridge does not
    /// support the FUSE notify API).
    pub(crate) fn notifier(&self) -> Notifier {
        Notifier::new_fskit_unsupported()
    }
}

impl Drop for FskitSession {
    fn drop(&mut self) {
        // Unmount if not already done.
        if let Some(se) = self.session.lock().unwrap().take() {
            warn!("FskitSession dropped without explicit umount; unmounting now");
            unsafe { crate::mnt::fuse3_macos::umount(se) };
        }
        // Reconstruct the Box so the Filesystem is properly dropped.
        // SAFETY: ud_ptr was created via Box::into_raw and is not yet freed.
        drop(unsafe { Box::from_raw(self.ud_ptr) });
    }
}
