//! Linux child subreaper support (`PR_SET_CHILD_SUBREAPER`) and process-group
//! signaling helpers used by ephemeral CI runs.

use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::Pid;

/// Enables `PR_SET_CHILD_SUBREAPER` on Linux when `RUNTREE_SUBREAPER=1` is set
/// in the daemon's environment so orphaned grandchildren of managed services
/// are reparented to this daemon and reaped cleanly on teardown.
///
/// On non-Linux platforms this is a no-op.
pub fn enable_if_requested() {
    #[cfg(target_os = "linux")]
    {
        if std::env::var("RUNTREE_SUBREAPER").as_deref() == Ok("1") {
            // SAFETY: `PR_SET_CHILD_SUBREAPER` accepts an integer boolean flag (`1`)
            // and ignores the remaining arguments. Casting all four variadic arguments
            // to `c_ulong` matches the variadic `prctl(int, ...)` ABI on both musl and
            // glibc targets, and there are no pointer or memory safety preconditions.
            let _ = unsafe {
                nix::libc::prctl(
                    nix::libc::PR_SET_CHILD_SUBREAPER,
                    1 as nix::libc::c_ulong,
                    0 as nix::libc::c_ulong,
                    0 as nix::libc::c_ulong,
                    0 as nix::libc::c_ulong,
                )
            };
        }
    }
}

/// Non-blockingly reaps any orphaned child processes reparented to this daemon
/// on Linux when `RUNTREE_SUBREAPER=1` is set.
///
/// First terminates any surviving escaped direct/descendant children of this
/// daemon with `SIGKILL` (for example, `setsid()` grandchildren reparented via
/// `PR_SET_CHILD_SUBREAPER`), then reaps zombies with `waitpid(-1, WNOHANG)`.
/// Caps the number of reap iterations so a pathological child tree cannot spin
/// indefinitely during daemon shutdown. On non-Linux platforms this is a no-op.
pub fn reap_orphaned_children() {
    #[cfg(target_os = "linux")]
    {
        use nix::errno::Errno;
        use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};

        if std::env::var("RUNTREE_SUBREAPER").as_deref() != Ok("1") {
            return;
        }
        let my_pid = std::process::id();
        for desc_pid in
            runtree_core::process_probe::SystemProcessSnapshot::capture_descendants(&[my_pid])
        {
            if desc_pid != my_pid {
                signal_pid_kill(desc_pid);
            }
        }
        const MAX_REAP_ITERATIONS: usize = 1024;
        for _ in 0..MAX_REAP_ITERATIONS {
            match waitpid(Pid::from_raw(-1), Some(WaitPidFlag::WNOHANG)) {
                Ok(WaitStatus::StillAlive) | Err(Errno::ECHILD) => break,
                Ok(_) => continue,
                Err(Errno::EINTR) => continue,
                Err(_) => break,
            }
        }
    }
}

/// Sends `SIGTERM` to the Unix process group `pgid`, ignoring invalid/self IDs.
pub fn signal_process_group_term(pgid: u32) {
    signal_process_group(pgid, Signal::SIGTERM);
}

/// Sends `SIGKILL` to the Unix process group `pgid`, ignoring invalid/self IDs.
pub fn signal_process_group_kill(pgid: u32) {
    signal_process_group(pgid, Signal::SIGKILL);
}

/// Sends `SIGKILL` to a single process `pid`, ignoring invalid/self IDs.
pub fn signal_pid_kill(pid: u32) {
    if pid <= 1 || pid == std::process::id() {
        return;
    }
    let Ok(raw) = i32::try_from(pid) else {
        return;
    };
    let _ = kill(Pid::from_raw(raw), Signal::SIGKILL);
}

/// Returns `true` when `pid` still exists according to `kill(pid, 0)`.
pub fn pid_is_alive(pid: u32) -> bool {
    if pid <= 1 {
        return false;
    }
    let Ok(raw) = i32::try_from(pid) else {
        return false;
    };
    matches!(
        kill(Pid::from_raw(raw), None),
        Ok(()) | Err(nix::errno::Errno::EPERM)
    )
}

fn signal_process_group(pgid: u32, sig: Signal) {
    let my_pid = std::process::id();
    let my_pgid = nix::unistd::getpgrp().as_raw().max(0) as u32;
    if pgid <= 1 || pgid == my_pid || pgid == my_pgid {
        return;
    }
    let Ok(raw) = i32::try_from(pgid) else {
        return;
    };
    let _ = killpg(Pid::from_raw(raw), sig);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subreaper_hooks_are_safe_when_unset() {
        // Without RUNTREE_SUBREAPER=1 set, both hooks must be harmless no-ops.
        enable_if_requested();
        reap_orphaned_children();
    }

    #[test]
    fn pid_liveness_checks_self_and_rejects_invalid_ids() {
        assert!(!pid_is_alive(0));
        assert!(!pid_is_alive(1));
        assert!(!pid_is_alive(u32::MAX));
        assert!(!pid_is_alive((i32::MAX as u32) + 1));
        assert!(pid_is_alive(std::process::id()));
    }

    #[test]
    fn signal_helpers_reject_overflowing_ids_safely() {
        // Must NOT wrap `u32::MAX` to `-1` (which would send SIGKILL to all user processes).
        signal_pid_kill(u32::MAX);
        signal_pid_kill((i32::MAX as u32) + 1);
        signal_process_group_term(u32::MAX);
        signal_process_group_kill(u32::MAX);
        assert!(pid_is_alive(std::process::id()));
    }
}
