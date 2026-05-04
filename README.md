# FUSE (Filesystem in Userspace) for Rust

![CI](https://github.com/cberner/fuser/actions/workflows/ci.yml/badge.svg)
[![Crates.io](https://img.shields.io/crates/v/fuser.svg)](https://crates.io/crates/fuser)
[![Documentation](https://docs.rs/fuser/badge.svg)](https://docs.rs/fuser)
[![MIT License](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/cberner/fuser/blob/master/LICENSE.md)
[![dependency status](https://deps.rs/repo/github/cberner/fuser/status.svg)](https://deps.rs/repo/github/cberner/fuser)

## About

**FUSE-Rust** is a [Rust] library crate for easy implementation of [FUSE filesystems][FUSE for Linux] in userspace.

FUSE-Rust does not just provide bindings, it is a rewrite of the original FUSE C library to fully take advantage of Rust's architecture.

This library was originally forked from the [`fuse` crate](https://github.com/zargony/fuse-rs) with the intention
of continuing development. In particular adding features from ABIs after 7.19

## Documentation

[FUSE-Rust reference][Documentation]

## Details

A working FUSE filesystem consists of three parts:

1. The **kernel driver** that registers as a filesystem and forwards operations into a communication channel to a userspace process that handles them.
1. The **userspace library** (libfuse) that helps the userspace process to establish and run communication with the kernel driver.
1. The **userspace implementation** that actually processes the filesystem operations.

The kernel driver is provided by the FUSE project, the userspace implementation needs to be provided by the developer. FUSE-Rust provides a replacement for the libfuse userspace library between these two. This way, a developer can fully take advantage of the Rust type interface and runtime features when building a FUSE filesystem in Rust.

Except for a single setup (mount) function call and a final teardown (umount) function call to libfuse, everything runs in Rust, and on Linux these calls to libfuse are optional. They can be removed by building without the "libfuse" feature flag.

## Dependencies

FUSE must be installed to build or run programs that use FUSE-Rust (i.e. kernel driver and libraries. Some platforms may also require userland utils like `fusermount`). A default installation of FUSE is usually sufficient.

To build FUSE-Rust or any program that depends on it, `pkg-config` needs to be installed as well.

### Linux

[FUSE for Linux] is available in most Linux distributions and usually called `fuse` or `fuse3` (this crate is compatible with both). To install on a Debian based system:

```sh
sudo apt-get install fuse3 libfuse3-dev
```

Install on CentOS:

```sh
sudo yum install fuse
```

To build, FUSE libraries and headers are required. The package is usually called `libfuse-dev` or `fuse-devel`. Also `pkg-config` is required for locating libraries and headers.

```sh
sudo apt-get install libfuse-dev pkg-config
```

```sh
sudo yum install fuse-devel pkgconfig
```

### macOS — kext backend (default)

Install [FUSE for macOS] (macFUSE), which can be obtained from their website or installed using
the Homebrew or Nix package managers. macOS version 10.9 or later is required. If you are using a
Mac with Apple Silicon, you must also [enable support for third party kernel extensions][enable kext].

#### To install using Homebrew

```sh
brew install --cask macfuse   # installs macFUSE 5.x (includes FSKit bridge)
brew install pkgconf
```

#### To install using Nix

``` sh
nix-env -iA nixos.macfuse-stubs nixos.pkg-config
```

When using `nix` it is required that you specify `PKG_CONFIG_PATH` environment variable to point at where `macfuse` is installed:

``` sh
export PKG_CONFIG_PATH=${HOME}/.nix-profile/lib/pkgconfig
```

### macOS — FSKit backend (kext-free, macOS 15.4+)

macFUSE 5.1+ ships an [FSKit] bridge inside `libfuse3` that lets user-space filesystems run
without loading the kernel extension. This avoids the Apple Silicon security-policy requirement to
lower System Integrity Protection for third-party kexts.

**Requirements:**
- macOS 15.4+ (Sequoia) for local volumes; macOS 26+ for non-local/network volumes
- macFUSE ≥ 5.1 (`brew install --cask macfuse` — same cask, updated package)
- Xcode 16.0+ (for the FSKit SDK, used at compile time by macFUSE)
- A **code-signed** binary. For distribution, the binary must be notarised.
- After first run: *System Settings → General → Login Items & Extensions → File System Extensions* → enable your extension.

**Known limitations of the FSKit bridge (per macFUSE wiki):**
- Mount points must be under `/Volumes`.
- Files can only be opened read-write (no read-only or write-only open modes).
- The FUSE notification API (`Notifier::*`) is unavailable — all methods return `io::ErrorKind::Unsupported`.
- `fuse_context_t` is inaccessible inside callbacks.
- Most traditional kernel mount options are ignored.
- I/O performance is lower than the kext backend.

**Build:**

```sh
cargo build --features=fskit
```

**Mount with FSKit backend:**

```rust
use fuser::{Backend, Config, MountOption};

let config = Config {
    mount_options: vec![MountOption::Backend(Backend::Fskit)],
    ..Config::default()
};
fuser::mount2(my_fs, "/Volumes/MyFS", &config)?;
```

Or using the string form (works without the `fskit` feature for experimentation):

```rust
use fuser::{Config, MountOption};

let config = Config {
    mount_options: vec![MountOption::CUSTOM("backend=fskit".into())],
    ..Config::default()
};
```

[FSKit]: https://developer.apple.com/documentation/fskit/

### FreeBSD

Install packages `fusefs-libs` and `pkgconf`.

```sh
pkg install fusefs-libs pkgconf
```

## Usage

```sh
cargo add fuser
```

or put this in your `Cargo.toml`:

```toml
[dependencies]
fuser = "0.15"
```

To create a new filesystem, implement the trait `fuser::Filesystem`. See the [documentation] for details or the `examples` directory for some basic examples.

## To Do

Most features of libfuse up to 3.10.3 are implemented. Feel free to contribute. See the [list of issues][issues] on GitHub and search the source files for comments containing "`TODO`" or "`FIXME`" to see what's still missing.

## Compatibility

Developed and tested on Linux. Tested under [Linux][FUSE for Linux] and [FreeBSD][FUSE for FreeBSD] using stable [Rust] (see CI for details).

## License

Licensed under [MIT License](LICENSE.md), except for those files in `examples/` that explicitly contain a different license.

## Contribution

Fork, hack, submit pull request. Make sure to make it useful for the target audience, keep the project's philosophy and Rust coding standards in mind. For larger or essential changes, you may want to open an issue for discussion first. Also remember to update the [Changelog] if your changes are relevant to the users.

[Rust]: https://rust-lang.org
[Homebrew]: https://brew.sh
[Changelog]: https://keepachangelog.com/en/1.0.0/

[FUSE-Rust]: https://github.com/cberner/fuser
[issues]: https://github.com/cberner/fuser/issues
[Documentation]: https://docs.rs/fuser

[FUSE for Linux]: https://github.com/libfuse/libfuse/
[FUSE for macOS]: https://macfuse.github.io
[enable kext]: https://github.com/macfuse/macfuse/wiki/Getting-Started#enabling-support-for-third-party-kernel-extensions-apple-silicon-macs
[FUSE for FreeBSD]: https://wiki.freebsd.org/FUSEFS
