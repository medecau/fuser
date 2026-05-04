//! FSKit session and dispatch — macFUSE 5.1+ libfuse3 backend.
//!
//! This module is only compiled when `fuser_mount_impl = "libfuse3-macos"`.

pub(crate) mod dispatch;
pub(crate) mod session;
