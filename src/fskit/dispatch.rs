//! libfuse3 low-level callback implementations for the FSKit session.
//!
//! Each `extern "C" fn` here is installed in `fuse_lowlevel_ops` by
//! `build_ops()`.  The callbacks recover the `Filesystem` trait object from
//! the request's userdata, synthesise a `Request` from the `fuse_req_ctx`,
//! build the appropriate `Reply*` type, and dispatch to the user's trait
//! method.
//!
//! **MVP coverage** (enough to mount, list, and read a read-only FS):
//!   destroy, lookup, forget, getattr, setattr,
//!   opendir, readdir, releasedir, open, read, release, statfs.
//! All other ops remain `None` in the ops table; libfuse returns ENOSYS.
//!
//! Note: `Filesystem::init()` is not called on the FSKit path because
//! `KernelConfig` cannot be constructed without a FUSE wire-protocol
//! handshake.  Filesystem implementations that rely on `init()` to set up
//! state should use a different mechanism (e.g. `Filesystem::new()`).

use std::ffi::CStr;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

use libc::c_char;
use libc::c_int;
use libc::c_void;
use libc::off_t;
use libc::size_t;

use crate::Filesystem;
use crate::TimeOrNow;
use crate::ll;
use crate::ll::INodeNo;
use crate::ll::fuse_abi::fuse_in_header;
use crate::mnt::fuse3_lowlevel_sys::{
    self as ll3, fuse_ctx, fuse_file_info, fuse_ino_t, fuse_lowlevel_ops, fuse_req_ctx,
    fuse_req_userdata, fuse_req_t,
};
use crate::open_flags::OpenFlags;
use crate::reply::{
    Reply, ReplyAttr, ReplyDirectory, ReplyEmpty, ReplyEntry, ReplyOpen, ReplyRaw, ReplyStatfs,
    ReplySender,
};
use crate::request_param::Request;
use crate::time::system_time_from_time;

// ---------------------------------------------------------------------------
// UserData — owns the Filesystem on the heap, stable across callbacks
// ---------------------------------------------------------------------------

pub(crate) struct UserData {
    pub(crate) fs: Box<dyn Filesystem + Send + 'static>,
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Recover the `UserData` pointer from the request's userdata field.
///
/// # Safety
/// The pointer was set by `fuse_session_new` from a `Box<UserData>`.
/// It is valid for the lifetime of the fuse session.
unsafe fn userdata(req: fuse_req_t) -> &'static mut UserData {
    unsafe { &mut *(fuse_req_userdata(req) as *mut UserData) }
}

/// Synthesise a `fuse_in_header` from a `fuse_ctx` so that `Request::ref_cast`
/// can provide uid/gid/pid to Filesystem methods.
unsafe fn make_header(req: fuse_req_t, nodeid: u64) -> fuse_in_header {
    let ctx: &fuse_ctx = unsafe { &*fuse_req_ctx(req) };
    fuse_in_header {
        len: 0,
        opcode: 0,
        unique: 0,
        nodeid,
        uid: ctx.uid,
        gid: ctx.gid,
        pid: ctx.pid as u32,
        padding: 0,
    }
}

/// Build a `Reply*` that sends via `fuse_reply_*` rather than the channel.
fn make_reply<R: Reply>(req: fuse_req_t) -> R {
    R::new(ll::RequestId(0), ReplySender::LibfuseReq(req))
}

/// Build a `ReplyDirectory` (needs size for buffer limit).
fn make_reply_dir(req: fuse_req_t, size: usize) -> ReplyDirectory {
    ReplyDirectory::new(ll::RequestId(0), ReplySender::LibfuseReq(req), size)
}

/// Extract `OpenFlags` from a `fuse_file_info` pointer (null-safe).
fn fi_flags(fi: *mut fuse_file_info) -> OpenFlags {
    if fi.is_null() {
        OpenFlags(0)
    } else {
        OpenFlags((unsafe { (*fi).flags }) as i32)
    }
}

/// Extract file handle from a `fuse_file_info` pointer (null-safe).
fn fi_fh(fi: *mut fuse_file_info) -> ll::FileHandle {
    if fi.is_null() {
        ll::FileHandle(0)
    } else {
        ll::FileHandle(unsafe { (*fi).fh })
    }
}

// ---------------------------------------------------------------------------
// Callbacks
// ---------------------------------------------------------------------------

pub(crate) extern "C" fn op_destroy(userdata_ptr: *mut c_void) {
    let ud = unsafe { &mut *(userdata_ptr as *mut UserData) };
    ud.fs.destroy();
}

pub(crate) extern "C" fn op_lookup(
    req: fuse_req_t,
    parent: fuse_ino_t,
    name: *const c_char,
) {
    let ud = unsafe { userdata(req) };
    let header = unsafe { make_header(req, parent) };
    let rq = Request::ref_cast(&header);
    let name_os = OsStr::from_bytes(unsafe { CStr::from_ptr(name) }.to_bytes());
    let reply: ReplyEntry = make_reply(req);
    ud.fs.lookup(rq, INodeNo(parent), name_os, reply);
}

pub(crate) extern "C" fn op_forget(
    req: fuse_req_t,
    ino: fuse_ino_t,
    nlookup: u64,
) {
    let ud = unsafe { userdata(req) };
    let header = unsafe { make_header(req, ino) };
    let rq = Request::ref_cast(&header);
    ud.fs.forget(rq, INodeNo(ino), nlookup);
    unsafe { ll3::fuse_reply_none(req) };
}

pub(crate) extern "C" fn op_getattr(
    req: fuse_req_t,
    ino: fuse_ino_t,
    fi: *mut fuse_file_info,
) {
    let ud = unsafe { userdata(req) };
    let header = unsafe { make_header(req, ino) };
    let rq = Request::ref_cast(&header);
    let fh = if fi.is_null() {
        None
    } else {
        Some(ll::FileHandle(unsafe { (*fi).fh }))
    };
    let reply: ReplyAttr = make_reply(req);
    ud.fs.getattr(rq, INodeNo(ino), fh, reply);
}

pub(crate) extern "C" fn op_setattr(
    req: fuse_req_t,
    ino: fuse_ino_t,
    attr: *mut libc::stat,
    to_set: c_int,
    fi: *mut fuse_file_info,
) {
    const FUSE_SET_ATTR_MODE:      c_int = 1 << 0;
    const FUSE_SET_ATTR_UID:       c_int = 1 << 1;
    const FUSE_SET_ATTR_GID:       c_int = 1 << 2;
    const FUSE_SET_ATTR_SIZE:      c_int = 1 << 3;
    const FUSE_SET_ATTR_ATIME:     c_int = 1 << 4;
    const FUSE_SET_ATTR_MTIME:     c_int = 1 << 5;
    const FUSE_SET_ATTR_ATIME_NOW: c_int = 1 << 7;
    const FUSE_SET_ATTR_MTIME_NOW: c_int = 1 << 8;

    let ud = unsafe { userdata(req) };
    let header = unsafe { make_header(req, ino) };
    let rq = Request::ref_cast(&header);
    let a = unsafe { &*attr };
    let fh = if fi.is_null() { None } else { Some(ll::FileHandle(unsafe { (*fi).fh })) };

    // libfuse3-macos is macOS-only; libc::stat uses flat st_atime/st_atime_nsec fields.
    let atime = if to_set & FUSE_SET_ATTR_ATIME != 0 {
        Some(TimeOrNow::SpecificTime(system_time_from_time(a.st_atime, a.st_atime_nsec as u32)))
    } else if to_set & FUSE_SET_ATTR_ATIME_NOW != 0 {
        Some(TimeOrNow::Now)
    } else {
        None
    };
    let mtime = if to_set & FUSE_SET_ATTR_MTIME != 0 {
        Some(TimeOrNow::SpecificTime(system_time_from_time(a.st_mtime, a.st_mtime_nsec as u32)))
    } else if to_set & FUSE_SET_ATTR_MTIME_NOW != 0 {
        Some(TimeOrNow::Now)
    } else {
        None
    };

    let reply: ReplyAttr = make_reply(req);
    ud.fs.setattr(
        rq,
        INodeNo(ino),
        if to_set & FUSE_SET_ATTR_MODE != 0 { Some(a.st_mode as u32) } else { None },
        if to_set & FUSE_SET_ATTR_UID != 0 { Some(a.st_uid) } else { None },
        if to_set & FUSE_SET_ATTR_GID != 0 { Some(a.st_gid) } else { None },
        if to_set & FUSE_SET_ATTR_SIZE != 0 { Some(a.st_size as u64) } else { None },
        atime,
        mtime,
        None,
        fh,
        None,
        None,
        None,
        None,
        reply,
    );
}

pub(crate) extern "C" fn op_opendir(
    req: fuse_req_t,
    ino: fuse_ino_t,
    fi: *mut fuse_file_info,
) {
    let ud = unsafe { userdata(req) };
    let header = unsafe { make_header(req, ino) };
    let rq = Request::ref_cast(&header);
    let reply: ReplyOpen = make_reply(req);
    ud.fs.opendir(rq, INodeNo(ino), fi_flags(fi), reply);
}

pub(crate) extern "C" fn op_readdir(
    req: fuse_req_t,
    ino: fuse_ino_t,
    size: size_t,
    off: off_t,
    fi: *mut fuse_file_info,
) {
    let ud = unsafe { userdata(req) };
    let header = unsafe { make_header(req, ino) };
    let rq = Request::ref_cast(&header);
    let fh = fi_fh(fi);
    let reply = make_reply_dir(req, size);
    ud.fs.readdir(rq, INodeNo(ino), fh, off as u64, reply);
}

pub(crate) extern "C" fn op_releasedir(
    req: fuse_req_t,
    ino: fuse_ino_t,
    fi: *mut fuse_file_info,
) {
    let ud = unsafe { userdata(req) };
    let header = unsafe { make_header(req, ino) };
    let rq = Request::ref_cast(&header);
    let reply: ReplyEmpty = make_reply(req);
    ud.fs.releasedir(rq, INodeNo(ino), fi_fh(fi), fi_flags(fi), reply);
}

pub(crate) extern "C" fn op_open(
    req: fuse_req_t,
    ino: fuse_ino_t,
    fi: *mut fuse_file_info,
) {
    let ud = unsafe { userdata(req) };
    let header = unsafe { make_header(req, ino) };
    let rq = Request::ref_cast(&header);
    let reply: ReplyOpen = make_reply(req);
    ud.fs.open(rq, INodeNo(ino), fi_flags(fi), reply);
}

pub(crate) extern "C" fn op_read(
    req: fuse_req_t,
    ino: fuse_ino_t,
    size: size_t,
    off: off_t,
    fi: *mut fuse_file_info,
) {
    let ud = unsafe { userdata(req) };
    let header = unsafe { make_header(req, ino) };
    let rq = Request::ref_cast(&header);
    let fh = fi_fh(fi);
    let flags = fi_flags(fi);
    let reply: crate::reply::ReplyData = make_reply(req);
    ud.fs.read(rq, INodeNo(ino), fh, off as u64, size as u32, flags, None, reply);
}

pub(crate) extern "C" fn op_release(
    req: fuse_req_t,
    ino: fuse_ino_t,
    fi: *mut fuse_file_info,
) {
    let ud = unsafe { userdata(req) };
    let header = unsafe { make_header(req, ino) };
    let rq = Request::ref_cast(&header);
    let reply: ReplyEmpty = make_reply(req);
    ud.fs.release(rq, INodeNo(ino), fi_fh(fi), fi_flags(fi), None, false, reply);
}

pub(crate) extern "C" fn op_statfs(req: fuse_req_t, _ino: fuse_ino_t) {
    let ud = unsafe { userdata(req) };
    let header = unsafe { make_header(req, 1) };
    let rq = Request::ref_cast(&header);
    let reply: ReplyStatfs = make_reply(req);
    ud.fs.statfs(rq, INodeNo(1), reply);
}

// ---------------------------------------------------------------------------
// Ops table builder
// ---------------------------------------------------------------------------

/// Construct the `fuse_lowlevel_ops` table wired to the callbacks above.
pub(crate) fn build_ops() -> fuse_lowlevel_ops {
    let mut ops = fuse_lowlevel_ops::default();
    // init: not registered — Filesystem::init() cannot be called without a
    // KernelConfig, which requires a FUSE wire-protocol handshake.
    ops.destroy    = Some(op_destroy);
    ops.lookup     = Some(op_lookup);
    ops.forget     = Some(op_forget);
    ops.getattr    = Some(op_getattr);
    ops.setattr    = Some(op_setattr);
    ops.opendir    = Some(op_opendir);
    ops.readdir    = Some(op_readdir);
    ops.releasedir = Some(op_releasedir);
    ops.open       = Some(op_open);
    ops.read       = Some(op_read);
    ops.release    = Some(op_release);
    ops.statfs     = Some(op_statfs);
    ops
}
