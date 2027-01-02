use crate::collectors::iokit::{
    cf_dict_get_bytes, cf_dict_get_i64, cf_dict_get_string, cf_dict_get_subdict,
    for_each_service_entry, get_parent_service, io_registry_entry_t, read_entry_properties,
};
use crate::collectors::io_devices::read_nvme_smart_via_plugin;
use crate::state::{DevJunkEntry, DiskMetrics, VolumeInfo};
use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOObjectRelease(object: io_registry_entry_t) -> i32;
}

#[derive(Default, Clone)]
struct SsdHealth {
    temp_c: Option<f32>,
    health_pct: Option<u8>,
    tbw_tb: Option<f64>,
    smart_status: Option<String>,
    ext_temp_c: Option<f32>,
    ext_health_pct: Option<u8>,
}

pub struct DiskCollector {
    prev_int_read: Option<u64>,
    prev_int_write: Option<u64>,
    prev_ext_read: Option<u64>,
    prev_ext_write: Option<u64>,
    prev_time: Instant,
    volume_name: String,
    cached_health: SsdHealth,
    cached_volumes: Vec<VolumeInfo>,
    last_health_check: Option<Instant>,
}

impl DiskCollector {
    pub fn new() -> Self {
        let (ir, iw, er, ew) = read_split_disk_io_bytes();
        let volume_name = detect_root_volume_name();
        Self {
            prev_int_read: Some(ir),
            prev_int_write: Some(iw),
            prev_ext_read: Some(er),
            prev_ext_write: Some(ew),
            prev_time: Instant::now(),
            volume_name,
            cached_health: SsdHealth::default(),
            cached_volumes: Vec::new(),
            last_health_check: None,
        }
    }

    pub fn sample(
        &mut self,
        iohid_ssd_temp: Option<f32>,
        ssd_power_watts: Option<f32>,
    ) -> DiskMetrics {
        let (used_bytes, total_bytes) = read_disk_capacity();
        let (cur_ir, cur_iw, cur_er, cur_ew) = read_split_disk_io_bytes();
        let now = Instant::now();
        let elapsed = now.duration_since(self.prev_time).as_secs_f64().max(0.05);

        let int_read_bps = self
            .prev_int_read
            .map(|p| cur_ir.saturating_sub(p) as f64 / elapsed)
            .unwrap_or(0.0);
        let int_write_bps = self
            .prev_int_write
            .map(|p| cur_iw.saturating_sub(p) as f64 / elapsed)
            .unwrap_or(0.0);
        let ext_read_bps = self
            .prev_ext_read
            .map(|p| cur_er.saturating_sub(p) as f64 / elapsed)
            .unwrap_or(0.0);
        let ext_write_bps = self
            .prev_ext_write
            .map(|p| cur_ew.saturating_sub(p) as f64 / elapsed)
            .unwrap_or(0.0);

        self.prev_int_read = Some(cur_ir);
        self.prev_int_write = Some(cur_iw);
        self.prev_ext_read = Some(cur_er);
        self.prev_ext_write = Some(cur_ew);
        self.prev_time = now;

        // Refresh SSD temperature, SMART health & mounted volume list every 5 seconds
        let need_health = self
            .last_health_check
            .map(|t| t.elapsed() >= Duration::from_secs(5))
            .unwrap_or(true);
        if need_health {
            self.cached_health = read_ssd_health(iohid_ssd_temp);
            self.cached_volumes = enumerate_mounted_volumes(&self.volume_name);
            self.last_health_check = Some(now);
        } else if self.cached_health.temp_c.is_none() && iohid_ssd_temp.is_some() {
            self.cached_health.temp_c = iohid_ssd_temp;
        }

        DiskMetrics {
            volume_name: self.volume_name.clone(),
            used_bytes,
            total_bytes,
            read_bytes_per_sec: int_read_bps + ext_read_bps,
            write_bytes_per_sec: int_write_bps + ext_write_bps,
            internal_read_bytes_per_sec: int_read_bps,
            internal_write_bytes_per_sec: int_write_bps,
            external_read_bytes_per_sec: ext_read_bps,
            external_write_bytes_per_sec: ext_write_bps,
            ssd_temp_c: self.cached_health.temp_c,
            external_ssd_temp_c: self.cached_health.ext_temp_c,
            external_ssd_health_pct: self.cached_health.ext_health_pct,
            ssd_power_watts,
            ssd_health_pct: self.cached_health.health_pct,
            ssd_tbw_tb: self.cached_health.tbw_tb,
            smart_status: self.cached_health.smart_status.clone(),
            volumes: self.cached_volumes.clone(),
        }
    }
}

fn read_ssd_health(iohid_ssd_temp: Option<f32>) -> SsdHealth {
    let mut h = SsdHealth::default();

    // 1. Check NVMe / BlockStorageDevice registry properties + official NVMeSMARTLib plugin
    //    separately for internal and external drives.
    for class_name in ["IOBlockStorageDevice", "IONVMeBlockStorageDevice", "AppleANS3NVMeController"]
    {
        for_each_service_entry(class_name, |entry, dict| {
            let mut is_ext = false;
            if let Some(stats) = cf_dict_get_subdict(dict, "Protocol Characteristics") {
                if let Some(loc) = cf_dict_get_string(&stats, "Physical Interconnect Location") {
                    is_ext = loc.eq_ignore_ascii_case("External");
                }
                if h.smart_status.is_none() && !is_ext {
                    if let Some(s) = cf_dict_get_string(&stats, "Physical Interconnect") {
                        if s.contains("Apple Fabric") || s.contains("PCI") {
                            h.smart_status = Some(format!("{} NVMe", s));
                        }
                    }
                }
            } else {
                is_ext = is_external_block_driver(entry);
            }

            if h.smart_status.is_none() && !is_ext {
                if let Some(s) = cf_dict_get_string(dict, "SMART Status") {
                    h.smart_status = Some(s);
                } else if cf_dict_get_i64(dict, "NVMe SMART Capable").is_some() {
                    h.smart_status = Some("Verified".to_string());
                }
            }

            let need_this = if is_ext {
                h.ext_temp_c.is_none() || h.ext_health_pct.is_none()
            } else {
                h.health_pct.is_none() || h.temp_c.is_none()
            };
            if need_this {
                let mut found_t: Option<f32> = None;
                let mut found_hp: Option<u8> = None;
                let mut found_tbw: Option<f64> = None;
                if let Some(blob) = cf_dict_get_bytes(dict, "NVMeSMARTData") {
                    if blob.len() >= 64 {
                        let temp_k = u16::from_le_bytes([blob[1], blob[2]]);
                        if temp_k > 273 && temp_k < 400 {
                            found_t = Some((temp_k as f32) - 273.15);
                        }
                        found_hp = Some(100u8.saturating_sub(blob[5]));
                        let mut raw_16 = [0u8; 16];
                        raw_16.copy_from_slice(&blob[48..64]);
                        let units = u128::from_le_bytes(raw_16);
                        if units > 0 {
                            found_tbw = Some((units as f64) * 512_000.0 / 1_000_000_000_000.0);
                        }
                    }
                } else if cf_dict_get_subdict(dict, "IOCFPlugInTypes").is_some() {
                    if let Some(smart) = read_nvme_smart_via_plugin(entry) {
                        found_t = smart.temp_c;
                        found_hp = smart.health_pct;
                        found_tbw = smart.written_tb;
                    }
                }
                if is_ext {
                    if h.ext_temp_c.is_none() {
                        h.ext_temp_c = found_t;
                    }
                    if h.ext_health_pct.is_none() {
                        h.ext_health_pct = found_hp;
                    }
                } else {
                    if h.temp_c.is_none() {
                        h.temp_c = found_t;
                    }
                    if h.health_pct.is_none() {
                        h.health_pct = found_hp;
                    }
                    if h.tbw_tb.is_none() {
                        h.tbw_tb = found_tbw;
                    }
                }
            }
        });
    }

    // 2. Fallback to unified IOHID NAND thermal sensor reading for internal SSD only
    if h.temp_c.is_none() {
        h.temp_c = iohid_ssd_temp;
    }

    h
}

fn detect_root_volume_name() -> String {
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

/// Enumerate all mounted physical/APFS/external volumes via `getfsstat(MNT_NOWAIT)`.
fn enumerate_mounted_volumes(root_name: &str) -> Vec<VolumeInfo> {
    let mut out = Vec::new();
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    if count <= 0 {
        return out;
    }
    let cap = (count as usize) + 8;
    let mut stats: Vec<libc::statfs> = vec![unsafe { std::mem::zeroed() }; cap];
    let bytes = (cap * std::mem::size_of::<libc::statfs>()) as libc::c_int;
    let n = unsafe { libc::getfsstat(stats.as_mut_ptr(), bytes, libc::MNT_NOWAIT) };
    if n <= 0 {
        return out;
    }

    let mut seen_mounts = std::collections::HashSet::new();
    for st in &stats[..(n as usize).min(stats.len())] {
        let mnt = unsafe { CStr::from_ptr(st.f_mntonname.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        let fs_type = unsafe { CStr::from_ptr(st.f_fstypename.as_ptr()) }
            .to_string_lossy()
            .into_owned();

        // Filter out system pseudo/helper mounts
        if matches!(
            fs_type.as_str(),
            "devfs" | "autofs" | "nullfs" | "fdesc" | "volfs"
        ) {
            continue;
        }
        let is_root_data = mnt == "/System/Volumes/Data";
        let is_user_vol = mnt.starts_with("/Volumes/");
        if !is_root_data && !is_user_vol {
            continue;
        }
        // Skip hidden macOS system volumes (e.g. /Volumes/Recovery, Preboot, VM) marked MNT_DONTBROWSE
        if is_user_vol && (st.f_flags & (libc::MNT_DONTBROWSE as u32)) != 0 {
            continue;
        }
        if is_user_vol
            && matches!(
                mnt.as_str(),
                "/Volumes/Recovery" | "/Volumes/Preboot" | "/Volumes/VM" | "/Volumes/Update"
            )
        {
            continue;
        }
        if !seen_mounts.insert(mnt.clone()) {
            continue;
        }

        let block = st.f_bsize as u64;
        let total = st.f_blocks * block;
        let avail = st.f_bavail * block;
        let used = total.saturating_sub(avail);
        if total < 64 * 1024 * 1024 {
            continue;
        }

        let name = if is_root_data {
            root_name.to_string()
        } else {
            mnt.rsplit('/').next().unwrap_or(&mnt).to_string()
        };
        let is_internal = is_root_data || (st.f_flags & (libc::MNT_LOCAL as u32) != 0 && !mnt.starts_with("/Volumes/"));

        out.push(VolumeInfo {
            name,
            mount_point: if is_root_data { "/".to_string() } else { mnt },
            fs_type,
            used_bytes: used,
            total_bytes: total,
            is_internal,
        });
    }

    out.sort_by(|a, b| b.is_internal.cmp(&a.is_internal).then_with(|| a.name.cmp(&b.name)));
    out
}

fn read_disk_capacity() -> (u64, u64) {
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

fn is_external_block_driver(entry: io_registry_entry_t) -> bool {
    let mut cur = get_parent_service(entry);
    let mut depth = 0usize;
    let mut external = false;
    while let Some(node) = cur {
        if let Some(pd) = read_entry_properties(node) {
            if let Some(pc) = cf_dict_get_subdict(&pd, "Protocol Characteristics") {
                if let Some(loc) = cf_dict_get_string(&pc, "Physical Interconnect Location") {
                    if loc.eq_ignore_ascii_case("External") {
                        external = true;
                        unsafe { IOObjectRelease(node) };
                        break;
                    }
                    if loc.eq_ignore_ascii_case("Internal") {
                        unsafe { IOObjectRelease(node) };
                        break;
                    }
                }
            }
        }
        depth += 1;
        let next = if depth < 6 {
            get_parent_service(node)
        } else {
            None
        };
        unsafe { IOObjectRelease(node) };
        cur = next;
    }
    external
}

fn read_split_disk_io_bytes() -> (u64, u64, u64, u64) {
    let mut int_read = 0u64;
    let mut int_write = 0u64;
    let mut ext_read = 0u64;
    let mut ext_write = 0u64;

    for_each_service_entry("IOBlockStorageDriver", |entry, dict| {
        if let Some(stats) = cf_dict_get_subdict(dict, "Statistics") {
            let r = cf_dict_get_i64(&stats, "Bytes (Read)").unwrap_or(0).max(0) as u64;
            let w = cf_dict_get_i64(&stats, "Bytes (Write)").unwrap_or(0).max(0) as u64;
            if r == 0 && w == 0 {
                return;
            }
            if is_external_block_driver(entry) {
                ext_read = ext_read.saturating_add(r);
                ext_write = ext_write.saturating_add(w);
            } else {
                int_read = int_read.saturating_add(r);
                int_write = int_write.saturating_add(w);
            }
        }
    });

    (int_read, int_write, ext_read, ext_write)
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
