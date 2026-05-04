//! FFI bindings for the libfuse3 low-level API, macOS FSKit path.
//!
//! Contains the additional libfuse3 symbols needed beyond `fuse3_sys.rs`:
//! request helpers, reply functions, and the blocking session loop.
//! The session lifecycle functions (`fuse_session_new` etc.) and the
//! `fuse_lowlevel_ops` struct are re-exported from `fuse3_sys`.

#![allow(non_camel_case_types, missing_docs, missing_debug_implementations)]

use libc::c_char;
use libc::c_double;
use libc::c_int;
use libc::c_ulong;
use libc::gid_t;
use libc::mode_t;
use libc::off_t;
use libc::pid_t;
use libc::size_t;
use libc::uid_t;

// Re-export shared types from sibling modules.
pub(crate) use super::fuse2_sys::fuse_args;
pub(crate) use super::fuse3_sys::{
    fuse_file_info, fuse_ino_t, fuse_lowlevel_ops, fuse_session_destroy, fuse_session_mount,
    fuse_session_new, fuse_session_unmount,
};

/// Opaque libfuse3 session/request pointer.
pub(crate) type fuse_session_t = *mut libc::c_void;
pub(crate) type fuse_req_t = *mut libc::c_void;

/// Caller context returned by `fuse_req_ctx()`.
#[repr(C)]
pub(crate) struct fuse_ctx {
    pub(crate) uid: uid_t,
    pub(crate) gid: gid_t,
    pub(crate) pid: pid_t,
    pub(crate) umask: mode_t,
}

/// Entry parameters used by `fuse_reply_entry()`.
#[repr(C)]
pub(crate) struct fuse_entry_param {
    pub(crate) ino: fuse_ino_t,
    pub(crate) generation: c_ulong,
    pub(crate) attr: libc::stat,
    pub(crate) attr_timeout: c_double,
    pub(crate) entry_timeout: c_double,
}

unsafe extern "C" {
    // --- Blocking event loop (the FSKit bridge intercepts this) ---
    pub(crate) fn fuse_session_loop(se: fuse_session_t) -> c_int;

    // --- Signal handlers ---
    pub(crate) fn fuse_set_signal_handlers(se: fuse_session_t) -> c_int;
    pub(crate) fn fuse_remove_signal_handlers(se: fuse_session_t);

    // --- Per-request helpers ---
    pub(crate) fn fuse_req_userdata(req: fuse_req_t) -> *mut libc::c_void;
    pub(crate) fn fuse_req_ctx(req: fuse_req_t) -> *const fuse_ctx;

    // --- Reply functions for the MVP op set ---
    pub(crate) fn fuse_reply_err(req: fuse_req_t, err: c_int) -> c_int;
    pub(crate) fn fuse_reply_none(req: fuse_req_t);
    pub(crate) fn fuse_reply_entry(req: fuse_req_t, e: *const fuse_entry_param) -> c_int;
    pub(crate) fn fuse_reply_attr(
        req: fuse_req_t,
        attr: *const libc::stat,
        attr_timeout: c_double,
    ) -> c_int;
    pub(crate) fn fuse_reply_open(req: fuse_req_t, fi: *const fuse_file_info) -> c_int;
    pub(crate) fn fuse_reply_buf(req: fuse_req_t, buf: *const c_char, size: size_t) -> c_int;
    pub(crate) fn fuse_reply_statfs(req: fuse_req_t, stbuf: *const libc::statvfs) -> c_int;

    // --- Directory listing helper ---
    pub(crate) fn fuse_add_direntry(
        req: fuse_req_t,
        buf: *mut c_char,
        bufsize: size_t,
        name: *const c_char,
        stbuf: *const libc::stat,
        off: off_t,
    ) -> size_t;
}

// ---- Conversion helpers -------------------------------------------------------

use crate::ll::reply::mode_from_kind_and_perm;
use crate::time::time_from_system_time;

/// Build a `libc::stat` from a fuser `FileAttr`.
pub(crate) fn stat_from_attr(attr: &crate::FileAttr) -> libc::stat {
    let (atime_sec, atime_nsec) = time_from_system_time(&attr.atime);
    let (mtime_sec, mtime_nsec) = time_from_system_time(&attr.mtime);
    let (ctime_sec, ctime_nsec) = time_from_system_time(&attr.ctime);
    // libfuse3-macos is macOS-only; crtime is always available.
    let (crtime_sec, crtime_nsec) = time_from_system_time(&attr.crtime);

    // SAFETY: libc::stat is a C struct; zero-initialisation is valid.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    st.st_ino = u64::from(attr.ino);
    st.st_mode = mode_from_kind_and_perm(attr.kind, attr.perm) as libc::mode_t;
    st.st_nlink = attr.nlink as libc::nlink_t;
    st.st_uid = attr.uid as libc::uid_t;
    st.st_gid = attr.gid as libc::gid_t;
    st.st_rdev = attr.rdev as libc::dev_t;
    st.st_size = attr.size as libc::off_t;
    st.st_blksize = attr.blksize as libc::blksize_t;
    st.st_blocks = attr.blocks as libc::blkcnt_t;
    // libfuse3-macos is only compiled on macOS; libc::stat uses flat sec/nsec fields.
    st.st_atime = atime_sec;
    st.st_atime_nsec = atime_nsec as libc::c_long;
    st.st_mtime = mtime_sec;
    st.st_mtime_nsec = mtime_nsec as libc::c_long;
    st.st_ctime = ctime_sec;
    st.st_ctime_nsec = ctime_nsec as libc::c_long;
    st.st_birthtime = crtime_sec;
    st.st_birthtime_nsec = crtime_nsec as libc::c_long;
    st.st_flags = attr.flags;
    st
}

/// Build a `fuse_entry_param` from fuser types.
pub(crate) fn entry_param(
    attr: &crate::FileAttr,
    generation: crate::ll::Generation,
    attr_timeout: std::time::Duration,
    entry_timeout: std::time::Duration,
) -> fuse_entry_param {
    fuse_entry_param {
        ino: u64::from(attr.ino),
        generation: generation.0 as c_ulong,
        attr: stat_from_attr(attr),
        attr_timeout: attr_timeout.as_secs_f64(),
        entry_timeout: entry_timeout.as_secs_f64(),
    }
}

/// Build a `libc::statvfs` from the flat values that `Filesystem::statfs()` provides.
pub(crate) fn statvfs(
    blocks: u64,
    bfree: u64,
    bavail: u64,
    files: u64,
    ffree: u64,
    bsize: u32,
    namelen: u32,
    frsize: u32,
) -> libc::statvfs {
    // SAFETY: libc::statvfs is a C struct; zero-initialisation is valid.
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    st.f_bsize = bsize as libc::c_ulong;
    st.f_frsize = frsize as libc::c_ulong;
    st.f_blocks = blocks as libc::fsblkcnt_t;
    st.f_bfree = bfree as libc::fsblkcnt_t;
    st.f_bavail = bavail as libc::fsblkcnt_t;
    st.f_files = files as libc::fsfilcnt_t;
    st.f_ffree = ffree as libc::fsfilcnt_t;
    st.f_favail = ffree as libc::fsfilcnt_t;
    st.f_namemax = namelen as libc::c_ulong;
    st
}
