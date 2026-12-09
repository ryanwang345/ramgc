use crate::collectors::iokit::{
    cf_dict_get_i64, cf_dict_get_subdict, for_each_service_properties,
};
use crate::state::{DevJunkEntry, DiskMetrics};
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub struct DiskCollector {
    prev_read: Option<u64>,
    prev_write: Option<u64>,
    prev_time: Instant,
    volume_name: String,
}

impl DiskCollector {
    pub fn new() -> Self {
        let (r, w) = read_total_disk_io_bytes();
        let volume_name = detect_root_volume_name();
        Self {
            prev_read: Some(r),
            prev_write: Some(w),
            prev_time: Instant::now(),
            volume_name,
        }
    }

    pub fn sample(&mut self) -> DiskMetrics {
        let (used_bytes, total_bytes) = read_disk_capacity();
        let (cur_read, cur_write) = read_total_disk_io_bytes();
        let now = Instant::now();
        let elapsed = now.duration_since(self.prev_time).as_secs_f64().max(0.05);

        let read_bps = match self.prev_read {
            Some(pr) => cur_read.saturating_sub(pr) as f64 / elapsed,
            None => 0.0,
        };
        let write_bps = match self.prev_write {
            Some(pw) => cur_write.saturating_sub(pw) as f64 / elapsed,
            None => 0.0,
        };

        self.prev_read = Some(cur_read);
        self.prev_write = Some(cur_write);
        self.prev_time = now;

        DiskMetrics {
            volume_name: self.volume_name.clone(),
            used_bytes,
            total_bytes,
            read_bytes_per_sec: read_bps,
            write_bytes_per_sec: write_bps,
        }
    }
}

fn detect_root_volume_name() -> String {
    // Check /Volumes symlinks pointing to "/" to get real root volume name (e.g. "Macintosh HD")
    if let Ok(entries) = std::fs::read_dir("/Volumes") {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Ok(target) = std::fs::read_link(&p) {
                if target == Path::new("/") {
                    if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                        return name.to_string();
                    }
                }
            }
        }
    }
    "Macintosh HD".to_string()
}

fn read_disk_capacity() -> (u64, u64) {
    // Prefer /System/Volumes/Data on modern APFS macOS so used/total matches Disk Utility
    for path in ["/System/Volumes/Data", "/"] {
        let Ok(c_path) = CString::new(path) else {
            continue;
        };
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c_path.as_ptr(), &mut st) } == 0 {
            let block = st.f_frsize as u64;
            let total = st.f_blocks as u64 * block;
            let avail = st.f_bavail as u64 * block;
            let used = total.saturating_sub(avail);
            if total > 0 {
                return (used, total);
            }
        }
    }
    (0, 0)
}

fn read_total_disk_io_bytes() -> (u64, u64) {
    let mut total_read = 0u64;
    let mut total_write = 0u64;

    for_each_service_properties("IOBlockStorageDriver", |dict| {
        if let Some(stats) = cf_dict_get_subdict(dict, "Statistics") {
            if let Some(r) = cf_dict_get_i64(&stats, "Bytes (Read)") {
                total_read = total_read.saturating_add(r.max(0) as u64);
            }
            if let Some(w) = cf_dict_get_i64(&stats, "Bytes (Write)") {
                total_write = total_write.saturating_add(w.max(0) as u64);
            }
        }
    });

    (total_read, total_write)
}

/// Scan common developer directories for large cache/build folders (fast bounded traversal).
pub fn scan_dev_junk() -> Vec<DevJunkEntry> {
    let Ok(home) = std::env::var("HOME") else {
        return Vec::new();
    };
    let home_path = PathBuf::from(&home);
    let mut roots = vec![
        home_path.join("Downloads"),
        home_path.join("Projects"),
        home_path.join("Developer"),
        home_path.join("Desktop"),
        home_path.join("Documents"),
        home_path.join(".gemini/antigravity/scratch"),
    ];
    let xcode_dd = home_path.join("Library/Developer/Xcode/DerivedData");
    let mut results = Vec::new();

    if xcode_dd.exists() {
        let size = dir_size_bounded(&xcode_dd, 8);
        if size > 10 * 1024 * 1024 {
            results.push(DevJunkEntry {
                path: xcode_dd.to_string_lossy().to_string(),
                kind: "Xcode DerivedData".to_string(),
                size_bytes: size,
            });
        }
    }

    const JUNK_DIRS: &[(&str, &str)] = &[
        ("node_modules", "Node"),
        ("target", "Rust/Cargo"),
        (".venv", "Python venv"),
        ("__pycache__", "Python cache"),
        (".next", "Next.js"),
        ("build", "Build"),
    ];

    for root in roots.drain(..) {
        if !root.is_dir() {
            continue;
        }
        find_junk_recursive(&root, 0, 4, JUNK_DIRS, &mut results);
    }

    results.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    results.truncate(30);
    results
}

fn find_junk_recursive(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    junk_dirs: &[(&str, &str)],
    out: &mut Vec<DevJunkEntry>,
) {
    if depth > max_depth || out.len() >= 120 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_dir() || ft.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') && name_str != ".venv" && name_str != ".next" {
            continue;
        }
        let path = entry.path();
        if let Some(&(_, kind)) = junk_dirs.iter().find(|&&(k, _)| k == name_str) {
            // Confirm `target` is actually a Cargo/Maven/build dir (has CACHEDIR.TAG or debug/release)
            if name_str == "target"
                && !path.join("CACHEDIR.TAG").exists()
                && !path.join("debug").exists()
                && !path.join("release").exists()
            {
                continue;
            }
            let size = dir_size_bounded(&path, 8);
            if size >= 5 * 1024 * 1024 {
                out.push(DevJunkEntry {
                    path: path.to_string_lossy().to_string(),
                    kind: kind.to_string(),
                    size_bytes: size,
                });
            }
        } else {
            find_junk_recursive(&path, depth + 1, max_depth, junk_dirs, out);
        }
    }
}

fn dir_size_bounded(dir: &Path, max_depth: usize) -> u64 {
    if max_depth == 0 {
        return 0;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut sum = 0u64;
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_file() {
            if let Ok(meta) = entry.metadata() {
                sum = sum.saturating_add(meta.len());
            }
        } else if ft.is_dir() {
            sum = sum.saturating_add(dir_size_bounded(&entry.path(), max_depth - 1));
        }
    }
    sum
}
