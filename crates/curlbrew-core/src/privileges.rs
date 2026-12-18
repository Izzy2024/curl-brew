//! Effective-privilege detection for the providers that elevate through `sudo`.
//!
//! Every crate keeps `#![forbid(unsafe_code)]`, so the answer comes from `nix` instead of a
//! hand-written `libc` call: [`is_effective_root`] is the single place that asks the OS who we
//! are, and the provider crates depend on it rather than on a `libc`/`unsafe` shim of their own.

/// True when this process already runs as root (the *effective* uid, not the real one).
///
/// Providers use it to decide whether a command needs a `sudo -n` prefix: when it returns `true`
/// the tool is invoked directly, so a session started as root never depends on `sudo` being
/// installed.
pub fn is_effective_root() -> bool {
    nix::unistd::Uid::effective().is_root()
}
