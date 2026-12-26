use std::collections::HashSet;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// Result of attempting a native OS Copy-on-Write (CoW) clone (`clonefile(2)` on macOS APFS,
/// `ioctl(FICLONE)` on Linux Btrfs/XFS).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CowOutcome {
    /// Cloned via OS Copy-on-Write extents (0 extra data blocks allocated until written).
    Cloned,
    /// Underlying filesystem does not support CoW or source/destination span different volumes.
    Unsupported,
}

/// Returns `true` if `a` and `b` reside on the same mounted filesystem (`st_dev` match).
pub fn is_same_filesystem(a: &Path, b: &Path) -> bool {
    let dev_a = existing_ancestor_dev(a);
    let dev_b = existing_ancestor_dev(b);
    matches!((dev_a, dev_b), (Some(da), Some(db)) if da == db)
}

fn existing_ancestor_dev(path: &Path) -> Option<u64> {
    let mut cur = Some(path);
    while let Some(p) = cur {
        if let Ok(meta) = fs::symlink_metadata(p) {
            return Some(meta.dev());
        }
        cur = p.parent();
    }
    None
}

/// Returns `true` when `path` is a mounted filesystem boundary whose `st_dev` differs from its parent
/// (for example, a mounted APFS disk image volume created by `clove`).
pub fn is_mountpoint(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.is_dir() {
        return false;
    }
    let Some(parent) = path.parent() else {
        return false;
    };
    let Ok(parent_meta) = fs::symlink_metadata(parent) else {
        return false;
    };
    meta.dev() != parent_meta.dev()
}

/// Attempts a single-file native OS CoW clone from `src` to `dst`.
/// Callers must ensure `dst` does not already exist (or remove it first).
/// Returns `Ok(CowOutcome::Unsupported)` on `ENOTSUP`/`EOPNOTSUPP`/`EXDEV`/`ENOSYS`/`EINVAL`
/// so callers can decide whether to fall back to byte-copy (`worktree.copy`) or skip (`worktree.clone`).
pub fn cow_clone_file(src: &Path, dst: &Path) -> io::Result<CowOutcome> {
    if !is_same_filesystem(src, dst) {
        return Ok(CowOutcome::Unsupported);
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }

    #[cfg(target_os = "macos")]
    {
        macos_clonefile(src, dst)
    }

    #[cfg(target_os = "linux")]
    {
        linux_ficlone_file(src, dst)
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (src, dst);
        Ok(CowOutcome::Unsupported)
    }
}

/// Strictly CoW-clones a file or directory tree from `src` to `dst` without ever falling back
/// to a multi-gigabyte byte-by-byte copy. On macOS APFS, clones the entire file or directory in
/// a single `clonefile(2)` kernel call; on Linux Btrfs/XFS, recursively clones files via `FICLONE`
/// and aborts/cleans up immediately on the first `EOPNOTSUPP`.
pub fn cow_clone_tree_strict(src: &Path, dst: &Path) -> io::Result<CowOutcome> {
    if !is_same_filesystem(src, dst) {
        return Ok(CowOutcome::Unsupported);
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }

    #[cfg(target_os = "macos")]
    {
        macos_clonefile(src, dst)
    }

    #[cfg(target_os = "linux")]
    {
        match linux_ficlone_tree(src, dst) {
            Ok(CowOutcome::Cloned) => Ok(CowOutcome::Cloned),
            Ok(CowOutcome::Unsupported) => {
                cleanup_partial_dst(dst);
                Ok(CowOutcome::Unsupported)
            }
            Err(e) => {
                cleanup_partial_dst(dst);
                Err(e)
            }
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (src, dst);
        Ok(CowOutcome::Unsupported)
    }
}

#[cfg(target_os = "macos")]
fn macos_clonefile(src: &Path, dst: &Path) -> io::Result<CowOutcome> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    // SAFETY: `clonefile` is a standard macOS libc symbol (`<sys/clonefile.h>`) matching
    // `int clonefile(const char *src, const char *dst, uint32_t flags)`.
    unsafe extern "C" {
        fn clonefile(
            src: *const nix::libc::c_char,
            dst: *const nix::libc::c_char,
            flags: u32,
        ) -> nix::libc::c_int;
    }

    let c_src = CString::new(src.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL byte in source path"))?;
    let c_dst = CString::new(dst.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL byte in dest path"))?;

    // Do not follow a top-level symlink at `src` (mirrors Linux `linux_ficlone_tree` and prevents
    // symlink-escape cloning on macOS APFS). Value matches `<sys/clonefile.h>` `CLONE_NOFOLLOW`.
    const CLONE_NOFOLLOW: u32 = 0x0001;

    // SAFETY: `c_src` and `c_dst` are valid NUL-terminated C strings for the duration of the syscall.
    let rc = unsafe { clonefile(c_src.as_ptr(), c_dst.as_ptr(), CLONE_NOFOLLOW) };
    if rc == 0 {
        return Ok(CowOutcome::Cloned);
    }
    let err = io::Error::last_os_error();
    match err.raw_os_error() {
        Some(code)
            if code == nix::libc::ENOTSUP
                || code == nix::libc::EXDEV
                || code == nix::libc::ENOSYS
                || code == nix::libc::EINVAL =>
        {
            Ok(CowOutcome::Unsupported)
        }
        _ => Err(err),
    }
}

#[cfg(target_os = "linux")]
fn cleanup_partial_dst(dst: &Path) {
    if let Ok(m) = fs::symlink_metadata(dst) {
        if m.is_dir() && !m.file_type().is_symlink() {
            let _ = fs::remove_dir_all(dst);
        } else {
            let _ = fs::remove_file(dst);
        }
    }
}

#[cfg(target_os = "linux")]
fn linux_ficlone_file(src: &Path, dst: &Path) -> io::Result<CowOutcome> {
    use std::os::unix::io::AsRawFd;

    // Linux `_IOW(0x94, 9, int)` = 0x4004_9409
    const FICLONE: nix::libc::Ioctl = 0x4004_9409u32 as nix::libc::Ioctl;

    // Avoid opening FIFOs (which block indefinitely) or non-regular special files (sockets/devices).
    let pre_meta = fs::metadata(src)?;
    if !pre_meta.is_file() {
        return Ok(CowOutcome::Unsupported);
    }

    let src_file = fs::File::open(src)?;
    let src_meta = src_file.metadata()?;
    if !src_meta.is_file() {
        return Ok(CowOutcome::Unsupported);
    }
    let dst_file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dst)?;

    // SAFETY: Both descriptors are valid open files; FICLONE takes src_fd as an integer arg.
    let rc = unsafe { nix::libc::ioctl(dst_file.as_raw_fd(), FICLONE, src_file.as_raw_fd()) };
    if rc == 0 {
        let _ = dst_file.set_permissions(src_meta.permissions());
        return Ok(CowOutcome::Cloned);
    }
    let err = io::Error::last_os_error();
    drop(dst_file);
    let _ = fs::remove_file(dst);
    match err.raw_os_error() {
        Some(code)
            if code == nix::libc::EOPNOTSUPP
                || code == nix::libc::EXDEV
                || code == nix::libc::ENOSYS
                || code == nix::libc::EINVAL
                || code == nix::libc::EPERM =>
        {
            Ok(CowOutcome::Unsupported)
        }
        _ => Err(err),
    }
}

#[cfg(target_os = "linux")]
fn linux_ficlone_tree(src: &Path, dst: &Path) -> io::Result<CowOutcome> {
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        let target = fs::read_link(src)?;
        std::os::unix::fs::symlink(&target, dst)?;
        return Ok(CowOutcome::Cloned);
    }
    if meta.is_dir() {
        fs::create_dir_all(dst)?;
        let _ = fs::set_permissions(dst, meta.permissions());
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let child_src = entry.path();
            let child_dst = dst.join(entry.file_name());
            if linux_ficlone_tree(&child_src, &child_dst)? == CowOutcome::Unsupported {
                return Ok(CowOutcome::Unsupported);
            }
        }
        return Ok(CowOutcome::Cloned);
    }
    if !meta.is_file() {
        // FIFOs block indefinitely on `File::open`, and sockets/devices cannot be FICLONE'd.
        return Ok(CowOutcome::Unsupported);
    }
    linux_ficlone_file(src, dst)
}

/// Walks `root` (without following symlinks) and returns `(apparent_bytes, allocated_bytes)`
/// using `st_blocks * 512`, deduplicating hardlinks by `(st_dev, st_ino)`.
pub fn disk_usage_bytes(root: &Path) -> (u64, u64) {
    let mut seen_inodes: HashSet<(u64, u64)> = HashSet::new();
    let mut apparent: u64 = 0;
    let mut allocated: u64 = 0;
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let Ok(meta) = fs::symlink_metadata(&dir) else {
            continue;
        };
        if !meta.is_dir() {
            if seen_inodes.insert((meta.dev(), meta.ino())) {
                apparent = apparent.saturating_add(meta.len());
                allocated = allocated.saturating_add(meta.blocks().saturating_mul(512));
            }
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(m) = fs::symlink_metadata(&path) else {
                continue;
            };
            if m.is_dir() && !m.file_type().is_symlink() {
                stack.push(path);
            } else if seen_inodes.insert((m.dev(), m.ino())) {
                apparent = apparent.saturating_add(m.len());
                allocated = allocated.saturating_add(m.blocks().saturating_mul(512));
            }
        }
    }

    (apparent, allocated)
}
