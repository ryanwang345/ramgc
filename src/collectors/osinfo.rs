use crate::state::OsInfo;
use std::ffi::CStr;

/// Parse `/etc/os-release` into `(pretty_name, build_or_version_id)`.
#[allow(dead_code)]
pub fn parse_linux_os_release(raw: &str) -> (String, String) {
    let mut pretty = String::new();
    let mut name = String::new();
    let mut version_id = String::new();
    let mut id = String::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let val = v
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .to_string();
        match k.trim() {
            "PRETTY_NAME" => pretty = val,
            "NAME" => name = val,
            "VERSION_ID" => version_id = val,
            "ID" => id = val,
            _ => {}
        }
    }
    let os_name = if !pretty.is_empty() {
        pretty
    } else if !name.is_empty() && !version_id.is_empty() {
        format!("{} {}", name, version_id)
    } else if !name.is_empty() {
        name
    } else {
        "Linux".to_string()
    };
    let build = if !version_id.is_empty() {
        format!("{} {}", id, version_id).trim().to_string()
    } else if !id.is_empty() {
        id
    } else {
        "linux".to_string()
    };
    (os_name, build)
}

/// Collect static OS & host metadata once at startup (zero ongoing overhead).
pub fn collect_os_info(
    cpu_summary: String,
    total_ram_bytes: u64,
    uptime_secs: u64,
) -> OsInfo {
    let (sysname, release, machine, hostname) = read_uname();
    let kernel_version = format!("{} {}", sysname, release);

    #[cfg(target_os = "macos")]
    let (os_name, os_build, model) = collect_macos_os_fields(&machine);

    #[cfg(target_os = "linux")]
    let (os_name, os_build, model) = collect_linux_os_fields();

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let (os_name, os_build, model) = (
        std::env::consts::OS.to_string(),
        "-".to_string(),
        "-".to_string(),
    );

    let arch = match machine.as_str() {
        "arm64" if cfg!(target_os = "macos") => "arm64 (Apple Silicon)".to_string(),
        "aarch64" => "aarch64 (ARM64)".to_string(),
        "x86_64" => "x86_64 (64-bit)".to_string(),
        other => other.to_string(),
    };

    let username = read_username();
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "-".to_string());
    let terminal = read_terminal_env();
    let (boot_time_str, timezone) = format_boot_and_tz(uptime_secs);

    OsInfo {
        os_name,
        os_build,
        kernel_version,
        arch,
        hostname,
        model,
        username,
        shell,
        terminal,
        cpu_summary,
        total_ram_bytes,
        boot_time_str,
        timezone,
    }
}

fn read_uname() -> (String, String, String, String) {
    unsafe {
        let mut uts: libc::utsname = std::mem::zeroed();
        if libc::uname(&mut uts) == 0 {
            let sys = CStr::from_ptr(uts.sysname.as_ptr())
                .to_string_lossy()
                .into_owned();
            let rel = CStr::from_ptr(uts.release.as_ptr())
                .to_string_lossy()
                .into_owned();
            let mach = CStr::from_ptr(uts.machine.as_ptr())
                .to_string_lossy()
                .into_owned();
            let host = CStr::from_ptr(uts.nodename.as_ptr())
                .to_string_lossy()
                .into_owned();
            return (sys, rel, mach, host);
        }
    }
    (
        std::env::consts::OS.to_string(),
        "-".to_string(),
        std::env::consts::ARCH.to_string(),
        "localhost".to_string(),
    )
}

/// Resolve a Unix UID to its username using a stack buffer (`getpwuid_r`),
/// cached per-UID so scanning hundreds of processes does at most a handful of lookups.
pub fn resolve_uid_name(uid: u32, cache: &mut std::collections::HashMap<u32, String>) -> String {
    if let Some(name) = cache.get(&uid) {
        return name.clone();
    }
    let resolved = unsafe {
        let mut pwd: libc::passwd = std::mem::zeroed();
        let mut res: *mut libc::passwd = std::ptr::null_mut();
        let mut buf = [0u8; 512];
        let rc = libc::getpwuid_r(
            uid as libc::uid_t,
            &mut pwd,
            buf.as_mut_ptr() as *mut libc::c_char,
            buf.len(),
            &mut res,
        );
        if rc == 0 && !res.is_null() && !pwd.pw_name.is_null() {
            CStr::from_ptr(pwd.pw_name).to_string_lossy().into_owned()
        } else {
            uid.to_string()
        }
    };
    cache.insert(uid, resolved.clone());
    resolved
}

fn read_username() -> String {
    if let Ok(u) = std::env::var("USER") {
        if !u.trim().is_empty() {
            return u;
        }
    }
    unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if !pw.is_null() && !(*pw).pw_name.is_null() {
            return CStr::from_ptr((*pw).pw_name)
                .to_string_lossy()
                .into_owned();
        }
    }
    "-".to_string()
}

fn read_terminal_env() -> String {
    let base = std::env::var("TERM_PROGRAM")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("TERM").ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "unknown".to_string());
    let mut tags = Vec::new();
    if std::env::var_os("SSH_CONNECTION").is_some() || std::env::var_os("SSH_TTY").is_some() {
        tags.push("SSH");
    }
    if std::env::var_os("TMUX").is_some() {
        tags.push("tmux");
    }
    if tags.is_empty() {
        base
    } else {
        format!("{} ({})", base, tags.join("+"))
    }
}

fn format_boot_and_tz(uptime_secs: u64) -> (String, String) {
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut now_tm: libc::tm = std::mem::zeroed();
        let tz = if !libc::localtime_r(&now, &mut now_tm).is_null() {
            let abbr = if !now_tm.tm_zone.is_null() {
                CStr::from_ptr(now_tm.tm_zone)
                    .to_string_lossy()
                    .into_owned()
            } else {
                "Local".to_string()
            };
            let off_secs = now_tm.tm_gmtoff;
            let sign = if off_secs >= 0 { '+' } else { '-' };
            let abs = off_secs.unsigned_abs();
            let h = abs / 3600;
            let m = (abs % 3600) / 60;
            format!("{} (UTC{}{:02}:{:02})", abbr, sign, h, m)
        } else {
            "UTC".to_string()
        };

        let boot_ts = now.saturating_sub(uptime_secs as libc::time_t);
        let mut boot_tm: libc::tm = std::mem::zeroed();
        let boot_str = if !libc::localtime_r(&boot_ts, &mut boot_tm).is_null() {
            format!(
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                boot_tm.tm_year + 1900,
                boot_tm.tm_mon + 1,
                boot_tm.tm_mday,
                boot_tm.tm_hour,
                boot_tm.tm_min,
                boot_tm.tm_sec
            )
        } else {
            "-".to_string()
        };
        (boot_str, tz)
    }
}

#[cfg(target_os = "macos")]
fn sysctl_str(name: &str) -> Option<String> {
    let c_name = std::ffi::CString::new(name).ok()?;
    let mut len: libc::size_t = 0;
    unsafe {
        if libc::sysctlbyname(
            c_name.as_ptr(),
            std::ptr::null_mut(),
            &mut len,
            std::ptr::null_mut(),
            0,
        ) != 0
            || len == 0
        {
            return None;
        }
        let mut buf = vec![0u8; len];
        if libc::sysctlbyname(
            c_name.as_ptr(),
            buf.as_mut_ptr() as *mut libc::c_void,
            &mut len,
            std::ptr::null_mut(),
            0,
        ) != 0
        {
            return None;
        }
        while buf.last() == Some(&0) {
            buf.pop();
        }
        String::from_utf8(buf).ok().filter(|s| !s.is_empty())
    }
}

#[cfg(target_os = "macos")]
fn collect_macos_os_fields(_machine: &str) -> (String, String, String) {
    let prod_ver = sysctl_str("kern.osproductversion").unwrap_or_default();
    let build = sysctl_str("kern.osversion").unwrap_or_else(|| "-".to_string());
    let model = sysctl_str("hw.model").unwrap_or_else(|| "Mac".to_string());
    let os_name = if prod_ver.is_empty() {
        "macOS".to_string()
    } else {
        format!("macOS {}", prod_ver)
    };
    (os_name, format!("Build {}", build), model)
}

#[cfg(target_os = "linux")]
fn collect_linux_os_fields() -> (String, String, String) {
    let (os_name, os_build) = std::fs::read_to_string("/etc/os-release")
        .map(|s| parse_linux_os_release(&s))
        .unwrap_or_else(|_| ("Linux".to_string(), "linux".to_string()));

    let vendor = std::fs::read_to_string("/sys/devices/virtual/dmi/id/sys_vendor")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != "None");
    let prod = std::fs::read_to_string("/sys/devices/virtual/dmi/id/product_name")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != "None")
        .or_else(|| {
            std::fs::read_to_string("/proc/device-tree/model")
                .ok()
                .map(|s| s.trim_end_matches('\0').trim().to_string())
                .filter(|s| !s.is_empty())
        });
    let model = match (vendor, prod) {
        (Some(v), Some(p)) if !p.contains(&v) => format!("{} {}", v, p),
        (_, Some(p)) => p,
        (Some(v), None) => v,
        (None, None) => {
            if std::path::Path::new("/.dockerenv").exists() {
                "Linux Container (Docker)".to_string()
            } else {
                "Linux Server / VM".to_string()
            }
        }
    };
    (os_name, os_build, model)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_linux_os_release() {
        let raw = "NAME=\"Ubuntu\"\nVERSION_ID=\"24.04\"\nID=ubuntu\nPRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\n";
        let (name, build) = parse_linux_os_release(raw);
        assert_eq!(name, "Ubuntu 24.04.1 LTS");
        assert_eq!(build, "ubuntu 24.04");
    }

    #[test]
    fn test_collect_os_info_populates_fields() {
        let info = collect_os_info("Test CPU (8 cores)".to_string(), 16 * 1024 * 1024 * 1024, 3600);
        assert!(!info.os_name.is_empty());
        assert!(!info.kernel_version.is_empty());
        assert!(!info.hostname.is_empty());
        assert!(!info.boot_time_str.is_empty());
        assert!(!info.timezone.is_empty());
    }
}
