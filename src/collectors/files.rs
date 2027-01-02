//! Cross-platform filesystem manager: large-file scanner, system-file overview,
//! directory browser, metadata inspector, and safe trash/delete/rename/reveal actions.
//!
//! Safety guarantees:
//! - Strictly respects OS permissions and SIP — never attempts to bypass access controls.
//! - Blocks deletion/rename of critical OS roots (`/` , `/System`, `/usr`, `/bin`, `/sbin`,
//!   `/Library`, `/Users`, `$HOME`, volume mount roots, etc.).
//! - Uses bounded iterative directory traversal with entry caps so UI/background threads
//!   never stall or overflow the stack on huge trees or virtual filesystems.

use crate::state::{
    DirItemEntry, FileInspectInfo, FileSafety, LargeFileEntry, StorageCategoryData,
    StorageCategoryKind, StorageItemEntry, SystemFileEntry, SystemJunkEntry,
};
use std::io::Read;
#[cfg(target_os = "macos")]
use std::os::macos::fs::MetadataExt as MacMetadataExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_SCAN_ENTRIES: usize = 250_000;
const MAX_DIR_SIZE_ENTRIES: usize = 80_000;

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

fn system_time_to_secs(t: Result<SystemTime, std::io::Error>) -> Option<u64> {
    t.ok()
        .and_then(|st| st.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
}

/// Classify a filesystem path into Safe / Caution / SystemReadOnly.
pub fn classify_path_safety(path: &Path) -> FileSafety {
    let s = path.to_string_lossy();
    let trimmed = s.trim_end_matches('/');
    if trimmed.is_empty() {
        return FileSafety::SystemReadOnly;
    }

    // Exact critical root directories on macOS / Linux
    const EXACT_PROTECTED: &[&str] = &[
        "/System",
        "/System/Volumes",
        "/System/Volumes/Data",
        "/bin",
        "/sbin",
        "/usr",
        "/usr/bin",
        "/usr/sbin",
        "/usr/lib",
        "/usr/libexec",
        "/usr/share",
        "/usr/local",
        "/etc",
        "/private",
        "/private/etc",
        "/private/var",
        "/private/var/vm",
        "/var",
        "/var/vm",
        "/dev",
        "/proc",
        "/sys",
        "/boot",
        "/lib",
        "/lib64",
        "/Library",
        "/Applications",
        "/Users",
        "/Volumes",
        "/opt",
        "/cores",
        "/root",
        "/home",
        "/tmp",
        "/private/tmp",
    ];
    if EXACT_PROTECTED.contains(&trimmed) {
        return FileSafety::SystemReadOnly;
    }

    // Direct volume mount roots like `/Volumes/ExternalSSD`
    if let Some(rest) = trimmed.strip_prefix("/Volumes/") {
        if !rest.contains('/') {
            return FileSafety::SystemReadOnly;
        }
    }

    // Home directory & core home subdirectories
    if let Some(home) = home_dir() {
        let hs = home.to_string_lossy();
        let h = hs.trim_end_matches('/');
        if trimmed == h
            || trimmed == format!("{}/Library", h)
            || trimmed == format!("{}/Desktop", h)
            || trimmed == format!("{}/Documents", h)
            || trimmed == format!("{}/Downloads", h)
            || trimmed == format!("{}/Pictures", h)
            || trimmed == format!("{}/Movies", h)
            || trimmed == format!("{}/Music", h)
        {
            return FileSafety::SystemReadOnly;
        }
        // User-safe caches/logs/trash
        for safe_rel in [
            "Library/Caches/",
            "Library/Logs/",
            ".Trash/",
            ".cache/",
            "Library/Developer/Xcode/DerivedData/",
            ".npm/_cacache/",
        ] {
            let prefix = format!("{}/{}", h, safe_rel);
            let exact = prefix.trim_end_matches('/');
            if trimmed == exact || trimmed.starts_with(&prefix) {
                return FileSafety::Safe;
            }
        }
    }

    // Immutable OS / kernel prefixes
    for ro_prefix in [
        "/System/Library/",
        "/System/Applications/",
        "/System/iOSSupport/",
        "/System/Volumes/Preboot",
        "/System/Volumes/Recovery",
        "/System/Volumes/VM",
        "/System/Volumes/Update",
        "/bin/",
        "/sbin/",
        "/usr/bin/",
        "/usr/sbin/",
        "/usr/lib/",
        "/usr/libexec/",
        "/usr/share/",
        "/private/var/vm/",
        "/dev/",
        "/proc/",
        "/sys/",
        "/boot/",
        "/lib/",
        "/lib64/",
    ] {
        if trimmed.starts_with(ro_prefix) {
            return FileSafety::SystemReadOnly;
        }
    }

    // Safe system-wide cache/log/temp dirs
    for safe_prefix in [
        "/Library/Caches/",
        "/Library/Logs/",
        "/private/tmp/",
        "/private/var/tmp/",
        "/tmp/",
        "/var/cache/",
        "/var/tmp/",
    ] {
        let exact = safe_prefix.trim_end_matches('/');
        if trimmed == exact || trimmed.starts_with(safe_prefix) {
            return FileSafety::Safe;
        }
    }

    // Known regenerable dev cache directories anywhere inside user space
    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
        if matches!(
            name,
            "node_modules" | "__pycache__" | ".next" | ".nuxt" | ".turbo" | "DerivedData"
        ) {
            return FileSafety::Safe;
        }
    }

    FileSafety::Caution
}

/// True when `vitals` must refuse to delete or rename the path.
pub fn is_protected_delete_target(path: &Path) -> bool {
    if path.as_os_str().is_empty() {
        return true;
    }
    if path.parent().is_none() {
        return true;
    }
    classify_path_safety(path) == FileSafety::SystemReadOnly
}

pub fn categorize_file(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "mp4" | "mov" | "mkv" | "avi" | "webm" | "flv" | "m4v" => "Video",
        "jpg" | "jpeg" | "png" | "heic" | "raw" | "dng" | "cr2" | "psd" | "tiff" | "gif"
        | "webp" => "Image",
        "zip" | "tar" | "gz" | "xz" | "bz2" | "7z" | "rar" | "zst" => "Archive",
        "dmg" | "iso" | "img" | "pkg" | "ipsw" | "vmdk" | "qcow2" | "vhdx" => "DiskImg",
        "gguf" | "safetensors" | "bin" | "pt" | "pth" | "ckpt" | "onnx" | "mlmodel" => "AI/Model",
        "wav" | "flac" | "mp3" | "aac" | "m4a" | "ogg" => "Audio",
        "sqlite" | "sqlite3" | "db" | "parquet" | "csv" | "jsonl" | "ndjson" => "Data/DB",
        "pdf" | "epub" | "doc" | "docx" | "ppt" | "pptx" | "key" | "xls" | "xlsx" => "Doc",
        "log" | "crash" | "ips" | "diag" => "Log",
        "app" | "dylib" | "so" | "framework" | "exe" | "wasm" => "Binary",
        _ => "File",
    }
}

fn should_skip_descend(path: &Path) -> bool {
    let s = path.to_string_lossy();
    matches!(
        s.as_ref(),
        "/proc" | "/sys" | "/dev" | "/System/Volumes/Data" | "/System/Volumes/Preboot"
            | "/System/Volumes/Recovery" | "/System/Volumes/VM" | "/System/Volumes/Update"
    )
}

/// Real allocated on-disk bytes (`blocks * 512`), matching APFS / Finder / macOS Storage.
/// On macOS, iCloud evicted/dataless files (`SF_DATALESS`) occupy 0 bytes on disk — never
/// substitute their logical `meta.len()` or evicted cloud files inflate storage massively!
fn allocated_bytes(meta: &std::fs::Metadata) -> u64 {
    #[cfg(target_os = "macos")]
    {
        const SF_DATALESS: u32 = 0x4000_0000;
        if (MacMetadataExt::st_flags(meta) & SF_DATALESS) != 0 {
            return 0;
        }
        meta.blocks().saturating_mul(512)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let blk = meta.blocks().saturating_mul(512);
        if blk > 0 { blk } else { meta.len() }
    }
}

fn accessed_or_modified_secs(meta: &std::fs::Metadata) -> Option<u64> {
    let atime = meta.atime();
    if atime > 0 {
        Some(atime as u64)
    } else {
        system_time_to_secs(meta.modified())
    }
}

/// Read Mach-O magic bytes to classify a macOS `.app` bundle as `Universal`, `Apple Silicon`,
/// `Intel`, or `Other` with zero external commands.
pub fn detect_app_kind(app_path: &Path) -> &'static str {
    let plist_path = app_path.join("Contents/Info.plist");
    let mut exec_name: Option<String> = None;
    if let Ok(content) = std::fs::read_to_string(&plist_path) {
        if let Some(pos) = content.find("<key>CFBundleExecutable</key>") {
            let rest = &content[pos + 29..];
            if let Some(s_start) = rest.find("<string>") {
                let after = &rest[s_start + 8..];
                if let Some(s_end) = after.find("</string>") {
                    let name = after[..s_end].trim();
                    if !name.is_empty() {
                        exec_name = Some(name.to_string());
                    }
                }
            }
        }
    }

    let macos_dir = app_path.join("Contents/MacOS");
    let bin_path = match exec_name {
        Some(name) => {
            let p = macos_dir.join(name);
            if p.is_file() { Some(p) } else { None }
        }
        None => None,
    }
    .or_else(|| {
        std::fs::read_dir(&macos_dir)
            .ok()
            .and_then(|rd| rd.flatten().find(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false)))
            .map(|e| e.path())
    });

    let Some(bin) = bin_path else {
        return "Other";
    };
    let Ok(mut f) = std::fs::File::open(bin) else {
        return "Other";
    };
    let mut hdr = [0u8; 8];
    if f.read(&mut hdr).unwrap_or(0) < 8 {
        return "Other";
    }
    let magic_be = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
    let magic_le = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
    match (magic_be, magic_le) {
        (0xCAFE_BABE, _) | (0xCAFE_BABF, _) => {
            let nfat = u32::from_be_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
            if nfat >= 2 { "Universal" } else { "Apple Silicon" }
        }
        (_, 0xFEED_FACF) => {
            let cputype = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
            match cputype {
                0x0100_000C => "Apple Silicon",
                0x0100_0007 => "Intel",
                _ => "Other",
            }
        }
        _ => "Other",
    }
}

/// Fast iterative APFS-aware directory size computation bounded by `max_entries`.
pub fn dir_size_fast(root: &Path, max_entries: usize) -> (u64, u64) {
    let mut stack = vec![root.to_path_buf()];
    let mut total_bytes = 0u64;
    let mut item_count = 0u64;
    let mut visited = 0usize;

    while let Some(dir) = stack.pop() {
        if visited >= max_entries {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            visited += 1;
            item_count += 1;
            if visited >= max_entries {
                break;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            if ft.is_dir() {
                if !should_skip_descend(&p) {
                    stack.push(p);
                }
            } else if ft.is_file() {
                if let Ok(meta) = entry.metadata() {
                    total_bytes = total_bytes.saturating_add(allocated_bytes(&meta));
                }
            }
        }
    }
    (total_bytes, item_count)
}

fn dir_entry_storage_item(path: &Path, kind: &str, max_entries: usize, safety: FileSafety) -> Option<StorageItemEntry> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    let is_dir = meta.file_type().is_dir();
    let size_bytes = if is_dir {
        dir_size_fast(path, max_entries).0
    } else {
        allocated_bytes(&meta)
    };
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.strip_suffix(".app").unwrap_or(s).to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string());
    Some(StorageItemEntry {
        path: path.to_string_lossy().to_string(),
        name,
        kind: kind.to_string(),
        size_bytes,
        accessed_secs: accessed_or_modified_secs(&meta),
        modified_secs: system_time_to_secs(meta.modified()),
        is_dir,
        safety,
    })
}

fn scan_dir_children_as_items(dir: &Path, max_per_child: usize, skip_hidden: bool) -> Vec<StorageItemEntry> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in rd.flatten() {
        let name_os = entry.file_name();
        let name = name_os.to_string_lossy();
        if skip_hidden && name.starts_with('.') {
            continue;
        }
        let p = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let is_dir = meta.file_type().is_dir();
        let size_bytes = if is_dir {
            dir_size_fast(&p, max_per_child).0
        } else {
            allocated_bytes(&meta)
        };
        let kind = if is_dir {
            "Folder"
        } else {
            categorize_file(&p)
        };
        items.push(StorageItemEntry {
            path: p.to_string_lossy().to_string(),
            name: name.into_owned(),
            kind: kind.to_string(),
            size_bytes,
            accessed_secs: accessed_or_modified_secs(&meta),
            modified_secs: system_time_to_secs(meta.modified()),
            is_dir,
            safety: classify_path_safety(&p),
        });
    }
    items.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    items
}

/// Read exact per-volume allocated space on macOS APFS via `getattrlist(ATTR_VOL_SPACEUSED)`.
/// Uses a raw packed byte buffer (`[0..4]` = u32 length, `[4..12]` = u64 space_used) because
/// Darwin `getattrlist()` omits C struct alignment padding between attributes.
#[cfg(target_os = "macos")]
fn apfs_volume_space_used(mount_path: &str) -> Option<u64> {
    use std::ffi::CString;
    #[repr(C)]
    struct AttrList {
        bitmapcount: u16,
        reserved: u16,
        commonattr: u32,
        volattr: u32,
        dirattr: u32,
        fileattr: u32,
        forkattr: u32,
    }
    extern "C" {
        fn getattrlist(
            path: *const libc::c_char,
            attr_list: *const AttrList,
            attr_buf: *mut libc::c_void,
            attr_buf_size: libc::size_t,
            options: libc::c_ulong,
        ) -> libc::c_int;
    }
    const ATTR_BIT_MAP_COUNT: u16 = 5;
    const ATTR_VOL_INFO: u32 = 0x8000_0000;
    const ATTR_VOL_SPACEUSED: u32 = 0x0080_0000;

    let c_path = CString::new(mount_path).ok()?;
    let al = AttrList {
        bitmapcount: ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: 0,
        volattr: ATTR_VOL_INFO | ATTR_VOL_SPACEUSED,
        dirattr: 0,
        fileattr: 0,
        forkattr: 0,
    };
    let mut raw = [0u8; 16];
    let rc = unsafe {
        getattrlist(
            c_path.as_ptr(),
            &al,
            raw.as_mut_ptr().cast::<libc::c_void>(),
            raw.len(),
            0,
        )
    };
    if rc == 0 {
        let len = u32::from_ne_bytes([raw[0], raw[1], raw[2], raw[3]]);
        if len >= 12 {
            let used = u64::from_ne_bytes([
                raw[4], raw[5], raw[6], raw[7], raw[8], raw[9], raw[10], raw[11],
            ]);
            return Some(used);
        }
    }
    None
}

/// Read exact macOS OS volume used bytes (`container_used - Data_volume_used` via `ATTR_VOL_SPACEUSED`).
fn read_macos_os_volume_bytes(disk_used_bytes: u64) -> u64 {
    #[cfg(target_os = "macos")]
    {
        if let Some(data_used) = apfs_volume_space_used("/System/Volumes/Data") {
            if disk_used_bytes > data_used {
                return disk_used_bytes - data_used;
            }
        }
        // Fallback: sum individual non-Data APFS volumes
        let mut sum = 0u64;
        for mnt in ["/", "/System/Volumes/Preboot", "/System/Volumes/VM", "/System/Volumes/Update"] {
            if let Some(u) = apfs_volume_space_used(mnt) {
                sum = sum.saturating_add(u);
            }
        }
        sum.min(disk_used_bytes)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = disk_used_bytes;
        let (usr_sz, _) = dir_size_fast(Path::new("/usr"), 50_000);
        usr_sz
    }
}

/// Progressive Apple Storage Settings scanner.
/// Emits each [`StorageCategoryData`] through `on_category` as soon as it resolves so the UI
/// animates the multi-color segmented bar and rows live with zero waiting.
pub fn scan_storage_categories_streaming(
    disk_used_bytes: u64,
    mut on_category: impl FnMut(StorageCategoryData),
) {
    let home = home_dir();
    let mut accounted_user_bytes = 0u64;

    // 1. Applications (/Applications, ~/Applications, Steam games!)
    {
        let mut items = Vec::new();
        let mut app_roots = vec![PathBuf::from("/Applications")];
        if let Some(ref h) = home {
            app_roots.push(h.join("Applications"));
        }
        for root in app_roots {
            let Ok(rd) = std::fs::read_dir(&root) else {
                continue;
            };
            for entry in rd.flatten() {
                let p = entry.path();
                let name_s = entry.file_name().to_string_lossy().to_string();
                if name_s.starts_with('.') {
                    continue;
                }
                if name_s.ends_with(".app") {
                    let kind = detect_app_kind(&p);
                    if let Some(it) = dir_entry_storage_item(&p, kind, 250_000, FileSafety::Caution) {
                        items.push(it);
                    }
                }
            }
        }
        // Include Steam games just like macOS System Settings > Storage > Applications!
        if let Some(ref h) = home {
            let steam_common = h.join("Library/Application Support/Steam/steamapps/common");
            if steam_common.is_dir() {
                if let Ok(rd) = std::fs::read_dir(&steam_common) {
                    for entry in rd.flatten() {
                        let p = entry.path();
                        if !p.is_dir() {
                            continue;
                        }
                        if let Some(it) = dir_entry_storage_item(&p, "Other", 400_000, FileSafety::Caution) {
                            items.push(it);
                        }
                    }
                }
            }
        }
        items.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
        let total: u64 = items.iter().map(|i| i.size_bytes).sum();
        accounted_user_bytes = accounted_user_bytes.saturating_add(total);
        on_category(StorageCategoryData {
            kind: StorageCategoryKind::Applications,
            size_bytes: total,
            ready: true,
            items,
            root_dir: Some("/Applications".to_string()),
        });
    }

    // 2. Developer (strictly ~/Library/Developer to match macOS Storage Settings!)
    {
        let mut items = Vec::new();
        if let Some(ref h) = home {
            for (rel, label, safety) in [
                ("Library/Developer/Xcode/DerivedData", "Xcode", FileSafety::Safe),
                ("Library/Developer/Xcode/Archives", "Archive", FileSafety::Caution),
                ("Library/Developer/CoreSimulator", "Simulator", FileSafety::Caution),
                ("Library/Developer/Xcode/iOS DeviceSupport", "DeviceSupport", FileSafety::Safe),
                ("Library/Developer/CommandLineTools", "CLT", FileSafety::Caution),
            ] {
                let p = h.join(rel);
                if p.exists() {
                    if let Some(it) = dir_entry_storage_item(&p, label, 200_000, safety) {
                        if it.size_bytes > 0 {
                            items.push(it);
                        }
                    }
                }
            }
        }
        items.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
        let total: u64 = items.iter().map(|i| i.size_bytes).sum();
        accounted_user_bytes = accounted_user_bytes.saturating_add(total);
        on_category(StorageCategoryData {
            kind: StorageCategoryKind::Developer,
            size_bytes: total,
            ready: true,
            items,
            root_dir: home.as_ref().map(|h| h.join("Library/Developer").to_string_lossy().to_string()),
        });
    }

    // 3. Trash
    {
        let trash_dir = home.as_ref().map(|h| {
            #[cfg(target_os = "macos")]
            { h.join(".Trash") }
            #[cfg(not(target_os = "macos"))]
            { h.join(".local/share/Trash/files") }
        });
        let (items, root_dir) = match trash_dir {
            Some(ref d) if d.is_dir() => (
                scan_dir_children_as_items(d, 30_000, false),
                Some(d.to_string_lossy().to_string()),
            ),
            _ => (Vec::new(), None),
        };
        let total: u64 = items.iter().map(|i| i.size_bytes).sum();
        accounted_user_bytes = accounted_user_bytes.saturating_add(total);
        on_category(StorageCategoryData {
            kind: StorageCategoryKind::Trash,
            size_bytes: total,
            ready: true,
            items,
            root_dir,
        });
    }

    // 4. iCloud Drive / Mail / Messages / Music Creation / Photos
    for (kind, rel_paths) in [
        (
            StorageCategoryKind::ICloudDrive,
            &["Library/Mobile Documents"][..],
        ),
        (StorageCategoryKind::Mail, &["Library/Mail"][..]),
        (StorageCategoryKind::Messages, &["Library/Messages"][..]),
        (
            StorageCategoryKind::MusicCreation,
            &["Music", "Library/Audio"][..],
        ),
        (StorageCategoryKind::Photos, &["Pictures"][..]),
    ] {
        let mut items = Vec::new();
        let mut root_dir = None;
        if let Some(ref h) = home {
            for rel in rel_paths {
                let p = h.join(rel);
                if p.is_dir() {
                    if root_dir.is_none() {
                        root_dir = Some(p.to_string_lossy().to_string());
                    }
                    let mut sub = scan_dir_children_as_items(&p, 30_000, true);
                    items.append(&mut sub);
                }
            }
        }
        items.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
        let total: u64 = items.iter().map(|i| i.size_bytes).sum();
        accounted_user_bytes = accounted_user_bytes.saturating_add(total);
        on_category(StorageCategoryData {
            kind,
            size_bytes: total,
            ready: true,
            items,
            root_dir,
        });
    }

    // 5. Documents (Documents + Desktop + Downloads + Movies)
    {
        let mut items = Vec::new();
        if let Some(ref h) = home {
            for rel in ["Documents", "Desktop", "Downloads", "Movies"] {
                let p = h.join(rel);
                if p.is_dir() {
                    let mut sub = scan_dir_children_as_items(&p, 200_000, true);
                    items.append(&mut sub);
                }
            }
        }
        items.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
        let total: u64 = items.iter().map(|i| i.size_bytes).sum();
        accounted_user_bytes = accounted_user_bytes.saturating_add(total);
        on_category(StorageCategoryData {
            kind: StorageCategoryKind::Documents,
            size_bytes: total,
            ready: true,
            items,
            root_dir: home.as_ref().map(|h| h.join("Documents").to_string_lossy().to_string()),
        });
    }

    // 6. macOS core system volume (exact APFS volume math)
    let os_bytes = read_macos_os_volume_bytes(disk_used_bytes);
    {
        let mut items = Vec::new();
        for (p, label) in [
            ("/System", "System Core"),
            ("/usr", "Unix System"),
            ("/bin", "Core Binaries"),
            ("/sbin", "Admin Binaries"),
            ("/private/var/vm", "VM / Swap"),
        ] {
            let path = Path::new(p);
            if path.exists() {
                if let Some(it) = dir_entry_storage_item(path, label, 15_000, FileSafety::SystemReadOnly) {
                    items.push(it);
                }
            }
        }
        items.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
        on_category(StorageCategoryData {
            kind: StorageCategoryKind::MacOs,
            size_bytes: os_bytes,
            ready: true,
            items,
            root_dir: Some("/System".to_string()),
        });
    }

    // 7. System Data (caches, logs, containers, App Support, /private/var, reconciled to disk used!)
    {
        let mut items = Vec::new();
        if let Some(ref h) = home {
            for (rel, label, safety) in [
                ("Library/Caches", "Cache", FileSafety::Safe),
                ("Library/Logs", "Log", FileSafety::Safe),
                ("Library/Containers", "Container", FileSafety::Caution),
                ("Library/Group Containers", "Group", FileSafety::Caution),
                ("Library/Application Support", "App Support", FileSafety::Caution),
                (".cache", "CLI/AI Cache", FileSafety::Safe),
                (".rustup", "Rust Toolchain", FileSafety::Caution),
                (".cargo", "Cargo Cache", FileSafety::Caution),
                (".npm", "npm Cache", FileSafety::Safe),
                (".gradle", "Gradle Cache", FileSafety::Caution),
                (".ollama/models", "AI Models", FileSafety::Caution),
            ] {
                let p = h.join(rel);
                if p.exists() {
                    if let Some(it) = dir_entry_storage_item(&p, label, 150_000, safety) {
                        if it.size_bytes > 0 {
                            items.push(it);
                        }
                    }
                }
            }
        }
        for (p, label, safety) in [
            ("/Library/Caches", "Sys Cache", FileSafety::Safe),
            ("/Library/Logs", "Sys Log", FileSafety::Safe),
            ("/Library/Application Support", "Sys Support", FileSafety::Caution),
            ("/private/var/log", "Var Log", FileSafety::Caution),
            ("/private/var/folders", "Var Cache", FileSafety::Caution),
            ("/private/tmp", "Temp", FileSafety::Safe),
            ("/opt", "Third-Party", FileSafety::Caution),
            ("/usr/local", "Local Tools", FileSafety::Caution),
        ] {
            let path = Path::new(p);
            if path.exists() {
                if let Some(it) = dir_entry_storage_item(path, label, 30_000, safety) {
                    items.push(it);
                }
            }
        }
        items.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
        // Strict mathematical invariant: OS + User Categories + System Data == disk_used_bytes.
        // Never allow System Data to inflate past actual container used space or hide Free space.
        let display_total = if disk_used_bytes > 0 {
            disk_used_bytes.saturating_sub(os_bytes.saturating_add(accounted_user_bytes))
        } else {
            items.iter().map(|i| i.size_bytes).sum()
        };
        on_category(StorageCategoryData {
            kind: StorageCategoryKind::SystemData,
            size_bytes: display_total,
            ready: true,
            items,
            root_dir: home.as_ref().map(|h| h.join("Library").to_string_lossy().to_string()),
        });
    }
}

/// Empty the user's Trash / Recycle Bin safely.
pub fn empty_trash() -> Result<(usize, u64), String> {
    let trash_dir = home_dir()
        .map(|h| {
            #[cfg(target_os = "macos")]
            { h.join(".Trash") }
            #[cfg(not(target_os = "macos"))]
            { h.join(".local/share/Trash/files") }
        })
        .ok_or_else(|| "HOME not set".to_string())?;
    if !trash_dir.is_dir() {
        return Ok((0, 0));
    }
    let rd = std::fs::read_dir(&trash_dir).map_err(|e| format!("Cannot read Trash: {}", e))?;
    let mut removed = 0usize;
    let mut freed = 0u64;
    let mut last_err = None;
    for entry in rd.flatten() {
        let p = entry.path();
        let sz = if p.is_dir() {
            dir_size_fast(&p, MAX_DIR_SIZE_ENTRIES).0
        } else {
            std::fs::symlink_metadata(&p)
                .map(|m| allocated_bytes(&m))
                .unwrap_or(0)
        };
        let res = if p.is_dir() && !p.is_symlink() {
            std::fs::remove_dir_all(&p)
        } else {
            std::fs::remove_file(&p)
        };
        match res {
            Ok(()) => {
                removed += 1;
                freed = freed.saturating_add(sz);
            }
            Err(e) => last_err = Some(e.to_string()),
        }
    }
    if removed == 0 {
        if let Some(err) = last_err {
            return Err(err);
        }
    }
    Ok((removed, freed))
}

/// Calculate recursive sizes for a batch of directory paths (run on a worker thread).
pub fn calc_dir_sizes(paths: Vec<String>) -> Vec<(String, u64)> {
    paths
        .into_iter()
        .map(|p| {
            let (sz, _) = dir_size_fast(Path::new(&p), MAX_DIR_SIZE_ENTRIES);
            (p, sz)
        })
        .collect()
}

/// Scan `root` iteratively for files >= `min_bytes`, returning largest first.
pub fn scan_large_files(
    root: &Path,
    min_bytes: u64,
    include_hidden: bool,
    max_results: usize,
) -> Vec<LargeFileEntry> {
    if !root.is_dir() {
        return Vec::new();
    }
    let mut stack = vec![root.to_path_buf()];
    let mut found = Vec::new();
    let mut visited = 0usize;

    while let Some(dir) = stack.pop() {
        if visited >= MAX_SCAN_ENTRIES {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            visited += 1;
            if visited >= MAX_SCAN_ENTRIES {
                break;
            }
            let name_os = entry.file_name();
            let name = name_os.to_string_lossy();
            if !include_hidden && name.starts_with('.') {
                continue;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            if ft.is_dir() {
                if !should_skip_descend(&p) {
                    stack.push(p);
                }
            } else if ft.is_file() {
                if let Ok(meta) = entry.metadata() {
                    let len = meta.len();
                    if len >= min_bytes {
                        let safety = classify_path_safety(&p);
                        found.push(LargeFileEntry {
                            path: p.to_string_lossy().to_string(),
                            name: name.into_owned(),
                            category: categorize_file(&p).to_string(),
                            size_bytes: len,
                            modified_secs: system_time_to_secs(meta.modified()),
                            safety,
                        });
                    }
                }
            }
        }
    }

    found.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    found.truncate(max_results);
    found
}

/// Curated system & user-system file locations with safety tiers and computed sizes.
pub fn scan_system_files() -> Vec<SystemFileEntry> {
    let mut specs: Vec<(PathBuf, &'static str, &'static str, &'static str, FileSafety)> =
        Vec::new();

    if let Some(home) = home_dir() {
        #[cfg(target_os = "macos")]
        {
            specs.push((home.join("Library/Caches"), "User App Caches", "用户应用缓存", "USER", FileSafety::Safe));
            specs.push((home.join("Library/Logs"), "User Logs", "用户日志", "USER", FileSafety::Safe));
            specs.push((home.join(".Trash"), "Trash", "废纸篓", "USER", FileSafety::Safe));
            specs.push((home.join(".cache"), "CLI / Tool Cache", "命令行/工具缓存", "USER", FileSafety::Safe));
            specs.push((home.join("Library/Developer/Xcode/DerivedData"), "Xcode DerivedData", "Xcode 编译缓存", "USER", FileSafety::Safe));
            specs.push((home.join("Library/Developer/CoreSimulator"), "iOS Simulators", "iOS 模拟器数据", "USER", FileSafety::Caution));
            specs.push((home.join("Library/Developer/Xcode/Archives"), "Xcode Archives", "Xcode 归档包", "USER", FileSafety::Caution));
            specs.push((home.join("Library/Application Support"), "User App Support", "用户应用支持数据", "USER", FileSafety::Caution));
            specs.push((home.join("Library/Containers"), "App Containers", "沙盒应用容器", "USER", FileSafety::Caution));
            specs.push((home.join("Library/Group Containers"), "Group Containers", "应用共享容器", "USER", FileSafety::Caution));
            specs.push((home.join("Library/Mail"), "Mail Data", "邮件存储数据", "USER", FileSafety::Caution));
            specs.push((home.join("Library/Messages"), "Messages Data", "信息附件与缓存", "USER", FileSafety::Caution));
            specs.push((home.join("Library/Application Support/MobileSync/Backup"), "iOS Device Backups", "iOS/iPad 本地备份", "USER", FileSafety::Caution));
            specs.push((home.join("Library/Containers/com.docker.docker"), "Docker VM Disk", "Docker 虚拟磁盘", "USER", FileSafety::Caution));
            specs.push((home.join(".ollama/models"), "Ollama AI Models", "Ollama 本地模型", "USER", FileSafety::Caution));
            specs.push((home.join(".huggingface"), "HuggingFace Cache", "HuggingFace 缓存", "USER", FileSafety::Caution));
            specs.push((home.join(".npm"), "npm Cache", "npm 包缓存", "USER", FileSafety::Safe));
            specs.push((home.join(".cargo"), "Cargo Cache", "Rust Cargo 缓存", "USER", FileSafety::Caution));
            specs.push((home.join(".gradle"), "Gradle Cache", "Gradle 构建缓存", "USER", FileSafety::Caution));
        }
        #[cfg(target_os = "linux")]
        {
            specs.push((home.join(".cache"), "User Cache", "用户缓存", "USER", FileSafety::Safe));
            specs.push((home.join(".local/share/Trash"), "Trash", "回收站", "USER", FileSafety::Safe));
            specs.push((home.join(".local/share"), "User App Data", "用户应用数据", "USER", FileSafety::Caution));
            specs.push((home.join(".config"), "User Config", "用户配置", "USER", FileSafety::Caution));
            specs.push((home.join(".npm"), "npm Cache", "npm 包缓存", "USER", FileSafety::Safe));
            specs.push((home.join(".cargo"), "Cargo Cache", "Rust Cargo 缓存", "USER", FileSafety::Caution));
            specs.push((home.join(".ollama/models"), "Ollama AI Models", "Ollama 本地模型", "USER", FileSafety::Caution));
            specs.push((home.join(".docker"), "Docker Data", "Docker 数据", "USER", FileSafety::Caution));
        }
    }

    #[cfg(target_os = "macos")]
    {
        specs.push((PathBuf::from("/Library/Caches"), "System Caches", "系统级缓存", "SYS", FileSafety::Safe));
        specs.push((PathBuf::from("/Library/Logs"), "System Logs", "系统级日志", "SYS", FileSafety::Safe));
        specs.push((PathBuf::from("/private/tmp"), "Temp Files (/tmp)", "临时文件 (/tmp)", "SYS", FileSafety::Safe));
        specs.push((PathBuf::from("/private/var/tmp"), "Var Temp", "可变临时文件", "SYS", FileSafety::Safe));
        specs.push((PathBuf::from("/private/var/log"), "System Var Logs", "内核与服务日志", "SYS", FileSafety::Caution));
        specs.push((PathBuf::from("/private/var/folders"), "System Temp Folders", "系统临时目录池", "SYS", FileSafety::Caution));
        specs.push((PathBuf::from("/private/var/vm"), "Swap / Sleep VM", "虚拟内存镜像", "SYS", FileSafety::SystemReadOnly));
        specs.push((PathBuf::from("/Library/Application Support"), "Shared App Support", "全局应用数据", "SYS", FileSafety::Caution));
        specs.push((PathBuf::from("/Applications"), "Applications", "应用程序目录", "SYS", FileSafety::Caution));
        specs.push((PathBuf::from("/opt"), "Third-Party (/opt)", "Homebrew/第三方软件", "SYS", FileSafety::Caution));
        specs.push((PathBuf::from("/usr/local"), "Local Tools (/usr/local)", "本地命令行工具", "SYS", FileSafety::Caution));
        specs.push((PathBuf::from("/System"), "macOS System", "macOS 系统核心", "SYS", FileSafety::SystemReadOnly));
        specs.push((PathBuf::from("/usr"), "Unix System (/usr)", "系统基础组件", "SYS", FileSafety::SystemReadOnly));
        specs.push((PathBuf::from("/bin"), "Core Binaries (/bin)", "核心命令行工具", "SYS", FileSafety::SystemReadOnly));
        specs.push((PathBuf::from("/sbin"), "Admin Binaries (/sbin)", "系统管理命令", "SYS", FileSafety::SystemReadOnly));
    }
    #[cfg(target_os = "linux")]
    {
        specs.push((PathBuf::from("/var/cache"), "System Cache", "系统缓存", "SYS", FileSafety::Safe));
        specs.push((PathBuf::from("/tmp"), "Temp Files (/tmp)", "临时文件 (/tmp)", "SYS", FileSafety::Safe));
        specs.push((PathBuf::from("/var/tmp"), "Var Temp", "可变临时文件", "SYS", FileSafety::Safe));
        specs.push((PathBuf::from("/var/log"), "System Logs", "系统日志", "SYS", FileSafety::Caution));
        specs.push((PathBuf::from("/var/lib"), "System Var Lib", "服务与容器数据", "SYS", FileSafety::Caution));
        specs.push((PathBuf::from("/opt"), "Optional (/opt)", "第三方软件目录", "SYS", FileSafety::Caution));
        specs.push((PathBuf::from("/usr/local"), "Local (/usr/local)", "本地安装工具", "SYS", FileSafety::Caution));
        specs.push((PathBuf::from("/usr"), "Unix System (/usr)", "系统基础组件", "SYS", FileSafety::SystemReadOnly));
        specs.push((PathBuf::from("/etc"), "System Config (/etc)", "系统配置目录", "SYS", FileSafety::SystemReadOnly));
        specs.push((PathBuf::from("/boot"), "Boot (/boot)", "启动内核文件", "SYS", FileSafety::SystemReadOnly));
    }

    let mut out = Vec::with_capacity(specs.len());
    for (path, label, label_zh, scope, safety) in specs {
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let is_dir = meta.is_dir();
        let (size_bytes, size_known) = if is_dir {
            // Keep /System and /usr fast (cap smaller since SIP protects them)
            let cap = if safety == FileSafety::SystemReadOnly {
                12_000
            } else {
                MAX_DIR_SIZE_ENTRIES
            };
            let (sz, _) = dir_size_fast(&path, cap);
            (sz, true)
        } else {
            (meta.len(), true)
        };
        out.push(SystemFileEntry {
            path: path.to_string_lossy().to_string(),
            label: label.to_string(),
            label_zh: label_zh.to_string(),
            scope: scope.to_string(),
            size_bytes,
            size_known,
            safety,
            exists: true,
            is_dir,
        });
    }

    out.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    out
}

/// Safe, regenerable junk root definitions: `(path, category_en, category_zh, require_uid, is_trash)`.
fn system_junk_roots() -> Vec<(PathBuf, &'static str, &'static str, bool, bool)> {
    let mut roots = Vec::new();
    if let Some(home) = home_dir() {
        #[cfg(target_os = "macos")]
        {
            roots.push((home.join("Library/Caches"), "App Cache", "应用缓存", false, false));
            roots.push((home.join("Library/Logs"), "User Logs", "用户日志", false, false));
            roots.push((home.join(".cache"), "CLI Cache", "工具缓存", false, false));
            roots.push((home.join(".npm/_cacache"), "npm Cache", "npm 缓存", false, false));
            roots.push((home.join("Library/Developer/Xcode/DerivedData"), "Xcode Cache", "Xcode 缓存", false, false));
            roots.push((home.join(".cargo/registry/cache"), "Cargo Cache", "Cargo 缓存", false, false));
            roots.push((home.join(".gradle/caches"), "Gradle Cache", "Gradle 缓存", false, false));
            roots.push((home.join(".Trash"), "Trash", "废纸篓", false, true));
        }
        #[cfg(target_os = "linux")]
        {
            roots.push((home.join(".cache"), "User Cache", "用户缓存", false, false));
            roots.push((home.join(".npm/_cacache"), "npm Cache", "npm 缓存", false, false));
            roots.push((home.join(".cargo/registry/cache"), "Cargo Cache", "Cargo 缓存", false, false));
            roots.push((home.join(".gradle/caches"), "Gradle Cache", "Gradle 缓存", false, false));
            roots.push((home.join(".local/share/Trash/files"), "Trash", "回收站", false, true));
        }
    }
    #[cfg(target_os = "macos")]
    {
        roots.push((PathBuf::from("/private/tmp"), "Temp Files", "临时文件", true, false));
        roots.push((PathBuf::from("/private/var/tmp"), "Temp Files", "临时文件", true, false));
    }
    #[cfg(target_os = "linux")]
    {
        roots.push((PathBuf::from("/tmp"), "Temp Files", "临时文件", true, false));
        roots.push((PathBuf::from("/var/tmp"), "Temp Files", "临时文件", true, false));
    }
    roots
}

fn normalize_junk_path(path: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        let s = path.to_string_lossy();
        if let Some(rest) = s.strip_prefix("/tmp/") {
            return PathBuf::from(format!("/private/tmp/{}", rest));
        }
        if let Some(rest) = s.strip_prefix("/var/tmp/") {
            return PathBuf::from(format!("/private/var/tmp/{}", rest));
        }
    }
    path.to_path_buf()
}

fn is_sensitive_apple_cache(name_lower: &str) -> bool {
    matches!(
        name_lower,
        "cloudkit" | "familycircle" | "com.apple.akd" | "com.apple.tcc" | "com.apple.homekit"
    ) || name_lower.starts_with("com.apple.icloud.")
}

fn classify_junk_entry(
    path: &Path,
    default_cat: &'static str,
    default_cat_zh: &'static str,
) -> (&'static str, &'static str) {
    if default_cat != "App Cache" {
        return (default_cat, default_cat_zh);
    }
    let name_lower = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if [
        "homebrew", "pip", "cocoapods", "yarn", "pnpm", "poetry", "uv", "go-build", "bun",
    ]
    .iter()
    .any(|k| name_lower.contains(k))
    {
        ("Package Cache", "包管理缓存")
    } else if [
        "chrome", "safari", "firefox", "edge", "brave", "arc", "opera", "vivaldi",
    ]
    .iter()
    .any(|k| name_lower.contains(k))
    {
        ("Browser Cache", "浏览器缓存")
    } else {
        (default_cat, default_cat_zh)
    }
}

/// Defense-in-depth check: only allow deleting strict descendants of safe junk roots,
/// never parent roots, never protected paths, and only current-UID items in shared tmp dirs.
pub fn is_safe_junk_cleanup_path(path: &Path) -> bool {
    let norm = normalize_junk_path(path);
    if is_protected_delete_target(&norm) {
        return false;
    }
    let Ok(meta) = std::fs::symlink_metadata(&norm) else {
        return false;
    };
    let ft = meta.file_type();
    if ft.is_symlink() || (!ft.is_file() && !ft.is_dir()) {
        return false;
    }
    let euid = unsafe { libc::geteuid() };
    for (root, cat, _, require_uid, _) in system_junk_roots() {
        if norm == root || !norm.starts_with(&root) {
            continue;
        }
        if norm.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            return false;
        }
        if require_uid && meta.uid() != euid {
            return false;
        }
        if cat == "App Cache" {
            let name_lower = norm
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if is_sensitive_apple_cache(&name_lower) {
                return false;
            }
        }
        return true;
    }
    false
}

/// Scan individual cleanable system junk items (caches, logs, user-owned temp files, Trash)
/// without ever targeting parent directories or protected system data.
pub fn scan_system_junk() -> Vec<SystemJunkEntry> {
    const MIN_JUNK_BYTES: u64 = 100 * 1024;
    const MAX_ITEMS: usize = 200;
    let euid = unsafe { libc::geteuid() };
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for (root, default_cat, default_cat_zh, require_uid, is_trash) in system_junk_roots() {
        let Ok(rd) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if !seen.insert(path.clone()) {
                continue;
            }
            if is_protected_delete_target(&path) {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            let ft = meta.file_type();
            if ft.is_symlink() || (!ft.is_file() && !ft.is_dir()) {
                continue;
            }
            if require_uid && meta.uid() != euid {
                continue;
            }
            if default_cat == "App Cache" {
                let name_lower = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if is_sensitive_apple_cache(&name_lower) {
                    continue;
                }
            }
            let is_dir = ft.is_dir();
            let size_bytes = if is_dir {
                dir_size_fast(&path, 25_000).0
            } else {
                allocated_bytes(&meta)
            };
            if size_bytes < MIN_JUNK_BYTES {
                continue;
            }
            let (cat, cat_zh) = classify_junk_entry(&path, default_cat, default_cat_zh);
            out.push(SystemJunkEntry {
                path: path.to_string_lossy().to_string(),
                category: cat.to_string(),
                category_zh: cat_zh.to_string(),
                size_bytes,
                is_dir,
                is_trash,
                is_snapshot: false,
            });
        }
    }

    out.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    out.truncate(MAX_ITEMS);

    // Append macOS Time Machine local snapshots (always unchecked by default; require admin prompt)
    #[cfg(target_os = "macos")]
    out.extend(scan_time_machine_snapshots());

    out
}

/// Strictly validate and extract `YYYY-MM-DD-HHMMSS` from a Time Machine snapshot name
/// (e.g. `com.apple.TimeMachine.2026-12-24-130852.local` -> `Some("2026-12-24-130852")`).
pub fn parse_tm_snapshot_stamp(name: &str) -> Option<String> {
    let trimmed = name.trim();
    let core = trimmed
        .strip_prefix("com.apple.TimeMachine.")
        .unwrap_or(trimmed);
    let stamp = core.strip_suffix(".local").unwrap_or(core);
    let bytes = stamp.as_bytes();
    if bytes.len() != 17 {
        return None;
    }
    let is_valid = bytes.iter().enumerate().all(|(i, &b)| match i {
        4 | 7 | 10 => b == b'-',
        _ => b.is_ascii_digit(),
    });
    is_valid.then(|| stamp.to_string())
}

/// Parse stdout of `tmutil listlocalsnapshots /` into `SystemJunkEntry` rows.
pub fn parse_tm_list_output(raw: &str) -> Vec<SystemJunkEntry> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("com.apple.TimeMachine.") {
            continue;
        }
        if parse_tm_snapshot_stamp(trimmed).is_none() {
            continue;
        }
        out.push(SystemJunkEntry {
            path: trimmed.to_string(),
            category: "TM Snapshot".to_string(),
            category_zh: "TM 快照".to_string(),
            size_bytes: 0,
            is_dir: false,
            is_trash: false,
            is_snapshot: true,
        });
    }
    out
}

/// Enumerate Time Machine local snapshots on `/` without needing sudo.
#[cfg(target_os = "macos")]
pub fn scan_time_machine_snapshots() -> Vec<SystemJunkEntry> {
    let Ok(output) = std::process::Command::new("/usr/bin/tmutil")
        .args(["listlocalsnapshots", "/"])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_tm_list_output(&text)
}

/// Delete validated Time Machine local snapshots via the official macOS admin/Touch ID prompt.
/// Returns `(removed_names, last_error)`.
#[cfg(target_os = "macos")]
pub fn delete_time_machine_snapshots(names: &[String]) -> (Vec<String>, Option<String>) {
    let mut valid: Vec<(String, String)> = Vec::new();
    for n in names {
        if let Some(stamp) = parse_tm_snapshot_stamp(n) {
            valid.push((n.clone(), stamp));
        }
    }
    if valid.is_empty() {
        return (Vec::new(), Some("No valid Time Machine snapshot timestamps".to_string()));
    }
    // Every stamp is strictly verified as YYYY-MM-DD-HHMMSS (digits + hyphens only).
    let shell_cmd = valid
        .iter()
        .map(|(_, stamp)| format!("/usr/bin/tmutil deletelocalsnapshots {}", stamp))
        .collect::<Vec<_>>()
        .join(" && ");
    let script = format!("do shell script \"{}\" with administrator privileges", shell_cmd);
    let output = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .output();
    match output {
        Ok(out) if out.status.success() => (valid.into_iter().map(|(n, _)| n).collect(), None),
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            (
                Vec::new(),
                Some(if err.is_empty() {
                    "Time Machine snapshot deletion cancelled or failed".to_string()
                } else {
                    err
                }),
            )
        }
        Err(e) => (Vec::new(), Some(format!("Failed to launch osascript: {}", e))),
    }
}

#[cfg(not(target_os = "macos"))]
pub fn delete_time_machine_snapshots(_names: &[String]) -> (Vec<String>, Option<String>) {
    (Vec::new(), Some("Time Machine snapshots are macOS-only".to_string()))
}

/// Safely remove selected system junk entries, skipping busy/protected entries.
/// Time Machine local snapshots are batched into a single macOS admin prompt.
/// Returns `(removed_paths, freed_bytes, skipped_count, last_error)`.
pub fn clean_system_junk_paths(paths: &[String]) -> (Vec<String>, u64, usize, Option<String>) {
    let mut removed = Vec::new();
    let mut freed = 0u64;
    let mut skipped = 0usize;
    let mut last_err = None;
    let mut tm_names = Vec::new();

    for raw in paths {
        if raw.starts_with("com.apple.TimeMachine.") && parse_tm_snapshot_stamp(raw).is_some() {
            tm_names.push(raw.clone());
            continue;
        }
        let p = Path::new(raw);
        if !is_safe_junk_cleanup_path(p) {
            skipped += 1;
            continue;
        }
        let norm = normalize_junk_path(p);
        let Ok(meta) = std::fs::symlink_metadata(&norm) else {
            skipped += 1;
            continue;
        };
        let sz = if meta.is_dir() {
            dir_size_fast(&norm, MAX_DIR_SIZE_ENTRIES).0
        } else {
            allocated_bytes(&meta)
        };
        let res = if meta.is_dir() {
            std::fs::remove_dir_all(&norm)
        } else {
            std::fs::remove_file(&norm)
        };
        match res {
            Ok(()) => {
                removed.push(raw.clone());
                freed = freed.saturating_add(sz);
            }
            Err(e) => {
                skipped += 1;
                last_err = Some(e.to_string());
            }
        }
    }

    if !tm_names.is_empty() {
        let (tm_ok, tm_err) = delete_time_machine_snapshots(&tm_names);
        if tm_ok.is_empty() {
            skipped += tm_names.len();
        } else {
            skipped += tm_names.len().saturating_sub(tm_ok.len());
            removed.extend(tm_ok);
        }
        if tm_err.is_some() {
            last_err = tm_err;
        }
    }

    (removed, freed, skipped, last_err)
}

/// Fast single-level directory listing (zero recursion, shows any file including hidden/system).
pub fn list_directory(dir: &Path, include_hidden: bool) -> Result<Vec<DirItemEntry>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("{}: {}", dir.display(), e))?;
    let mut items = Vec::new();
    for entry in rd.flatten() {
        let name_os = entry.file_name();
        let name = name_os.to_string_lossy().into_owned();
        let is_hidden = name.starts_with('.');
        if !include_hidden && is_hidden {
            continue;
        }
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path).ok();
        let (is_dir, is_symlink, size_bytes, size_known, modified_secs, mode) = match meta {
            Some(m) => {
                let sym = m.file_type().is_symlink();
                let d = m.file_type().is_dir();
                let sz = if d { 0 } else { m.len() };
                (d, sym, sz, !d, system_time_to_secs(m.modified()), m.mode())
            }
            None => (false, false, 0, false, None, 0),
        };
        let safety = classify_path_safety(&path);
        items.push(DirItemEntry {
            path: path.to_string_lossy().to_string(),
            name,
            is_dir,
            is_symlink,
            is_hidden,
            size_bytes,
            size_known,
            modified_secs,
            mode,
            safety,
        });
    }
    Ok(items)
}

/// Inspect full metadata for a single file or directory.
pub fn inspect_file(path: &Path) -> Result<FileInspectInfo, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| format!("{}: {}", path.display(), e))?;
    let is_symlink = meta.file_type().is_symlink();
    let is_dir = meta.file_type().is_dir();
    let symlink_target = if is_symlink {
        std::fs::read_link(path)
            .ok()
            .map(|p| p.to_string_lossy().to_string())
    } else {
        None
    };
    let (size_bytes, item_count) = if is_dir {
        let (sz, cnt) = dir_size_fast(path, MAX_DIR_SIZE_ENTRIES);
        (sz, Some(cnt))
    } else {
        (meta.len(), None)
    };
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string());
    let safety = classify_path_safety(path);
    let is_readonly = meta.permissions().readonly() || safety == FileSafety::SystemReadOnly;

    Ok(FileInspectInfo {
        path: path.to_string_lossy().to_string(),
        name,
        is_dir,
        is_symlink,
        symlink_target,
        size_bytes,
        item_count,
        modified_secs: system_time_to_secs(meta.modified()),
        created_secs: system_time_to_secs(meta.created()),
        mode: meta.mode(),
        uid: meta.uid(),
        gid: meta.gid(),
        safety,
        is_readonly,
    })
}

/// Generate a collision-free destination path inside `trash_dir`.
fn unique_trash_dest(trash_dir: &Path, name: &str) -> PathBuf {
    let candidate = trash_dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let p = Path::new(name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let ext = p.extension().and_then(|s| s.to_str());
    for i in 1..1000 {
        let fname = match ext {
            Some(e) => format!("{}_{}_{}.{}", stem, ts, i, e),
            None => format!("{}_{}_{}", stem, ts, i),
        };
        let next = trash_dir.join(fname);
        if !next.exists() {
            return next;
        }
    }
    trash_dir.join(format!("{}_{}", name, ts))
}

/// Move a file or folder safely to the OS Trash / Recycle Bin.
pub fn move_to_trash(path: &Path) -> Result<String, String> {
    if is_protected_delete_target(path) {
        return Err(format!("Protected system path: {}", path.display()));
    }
    if !path.exists() && std::fs::symlink_metadata(path).is_err() {
        return Err(format!("Path does not exist: {}", path.display()));
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("item");

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = home_dir() {
            let trash = home.join(".Trash");
            if trash.is_dir() {
                let dest = unique_trash_dest(&trash, name);
                if std::fs::rename(path, &dest).is_ok() {
                    return Ok(dest.to_string_lossy().to_string());
                }
            }
        }
        // Fallback for cross-volume moves (e.g. external SSD): ask Finder to trash it.
        let escaped = path
            .to_string_lossy()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        let script = format!(
            "tell application \"Finder\" to delete POSIX file \"{}\"",
            escaped
        );
        let status = std::process::Command::new("osascript")
            .arg("-e")
            .arg(script)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .output()
            .map_err(|e| format!("Failed to invoke Finder Trash: {}", e))?;
        if status.status.success() {
            Ok("Trash".to_string())
        } else {
            let stderr = String::from_utf8_lossy(&status.stderr).trim().to_string();
            Err(if stderr.is_empty() {
                format!("Could not move {} to Trash", path.display())
            } else {
                stderr
            })
        }
    }

    #[cfg(target_os = "linux")]
    {
        let trash_base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| home_dir().map(|h| h.join(".local/share")))
            .ok_or_else(|| "HOME/XDG_DATA_HOME not set".to_string())?
            .join("Trash");
        let files_dir = trash_base.join("files");
        std::fs::create_dir_all(&files_dir)
            .map_err(|e| format!("Cannot create Trash dir: {}", e))?;
        let dest = unique_trash_dest(&files_dir, name);
        std::fs::rename(path, &dest)
            .map_err(|e| format!("Failed to move {} to Trash: {}", path.display(), e))?;
        Ok(dest.to_string_lossy().to_string())
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (path, name);
        Err("Trash not supported on this platform".to_string())
    }
}

/// Permanently delete a file, symlink, or directory (blocked for protected system paths).
pub fn delete_permanently(path: &Path) -> Result<(), String> {
    if is_protected_delete_target(path) {
        return Err(format!("Protected system path: {}", path.display()));
    }
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("Cannot access {}: {}", path.display(), e))?;
    if meta.file_type().is_dir() && !meta.file_type().is_symlink() {
        std::fs::remove_dir_all(path)
            .map_err(|e| format!("Failed to delete folder {}: {}", path.display(), e))
    } else {
        std::fs::remove_file(path)
            .map_err(|e| format!("Failed to delete file {}: {}", path.display(), e))
    }
}

/// Rename a file or folder in place (blocked for protected paths or invalid names).
pub fn rename_entry(path: &Path, new_name: &str) -> Result<PathBuf, String> {
    if is_protected_delete_target(path) {
        return Err(format!("Protected system path: {}", path.display()));
    }
    let trimmed = new_name.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return Err("Invalid file name".to_string());
    }
    if trimmed.contains('/') || trimmed.contains('\0') {
        return Err("Name cannot contain '/'".to_string());
    }
    let parent = path
        .parent()
        .ok_or_else(|| "Cannot rename root path".to_string())?;
    let dest = parent.join(trimmed);
    if dest == path {
        return Ok(dest);
    }
    if dest.exists() || std::fs::symlink_metadata(&dest).is_ok() {
        return Err(format!("Already exists: {}", trimmed));
    }
    std::fs::rename(path, &dest).map_err(|e| format!("Rename failed: {}", e))?;
    Ok(dest)
}

/// Reveal a file or folder in macOS Finder or Linux file manager.
pub fn reveal_in_file_manager(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let status = std::process::Command::new("open")
            .arg("-R")
            .arg(path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map_err(|e| format!("open failed: {}", e))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("Could not reveal {}", path.display()))
        }
    }
    #[cfg(target_os = "linux")]
    {
        let target = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        let status = std::process::Command::new("xdg-open")
            .arg(target)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map_err(|e| format!("xdg-open failed: {}", e))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("Could not open {}", target.display()))
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = path;
        Err("Not supported on this platform".to_string())
    }
}

/// Quick root shortcuts for the file browser breadcrumb bar.
pub fn quick_roots() -> Vec<(&'static str, PathBuf)> {
    let mut roots = Vec::new();
    if let Some(home) = home_dir() {
        roots.push(("~", home.clone()));
        #[cfg(target_os = "macos")]
        roots.push(("~/Lib", home.join("Library")));
        roots.push(("~/Dl", home.join("Downloads")));
    }
    roots.push(("/", PathBuf::from("/")));
    #[cfg(target_os = "macos")]
    {
        roots.push(("/Lib", PathBuf::from("/Library")));
        roots.push(("/Apps", PathBuf::from("/Applications")));
        roots.push(("/Vol", PathBuf::from("/Volumes")));
    }
    #[cfg(target_os = "linux")]
    {
        roots.push(("/var", PathBuf::from("/var")));
        roots.push(("/opt", PathBuf::from("/opt")));
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_paths_are_blocked() {
        assert!(is_protected_delete_target(Path::new("/")));
        assert!(is_protected_delete_target(Path::new("/System")));
        assert!(is_protected_delete_target(Path::new("/System/Library/CoreServices")));
        assert!(is_protected_delete_target(Path::new("/usr/bin/ls")));
        assert!(is_protected_delete_target(Path::new("/Library")));
        assert!(is_protected_delete_target(Path::new("/Applications")));
        assert!(is_protected_delete_target(Path::new("/Volumes/ExternalDrive")));
        assert_eq!(
            classify_path_safety(Path::new("/Library/Caches/com.example")),
            FileSafety::Safe
        );
        assert_eq!(
            classify_path_safety(Path::new("/Volumes/ExternalDrive/movies/big.mkv")),
            FileSafety::Caution
        );
    }

    #[test]
    fn scan_list_rename_delete_roundtrip() {
        let base = std::env::temp_dir().join(format!(
            "vitals_files_test_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let big_file = base.join("sample.mp4");
        let small_file = base.join("tiny.txt");
        let hidden_file = base.join(".secret.bin");
        std::fs::write(&big_file, vec![0u8; 4096]).unwrap();
        std::fs::write(&small_file, b"hi").unwrap();
        std::fs::write(&hidden_file, vec![1u8; 4096]).unwrap();

        // Large scan without hidden
        let found = scan_large_files(&base, 2048, false, 10);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "sample.mp4");
        assert_eq!(found[0].category, "Video");

        // Large scan with hidden
        let found_h = scan_large_files(&base, 2048, true, 10);
        assert_eq!(found_h.len(), 2);

        // List directory with/without hidden
        let items_no_h = list_directory(&base, false).unwrap();
        assert_eq!(items_no_h.len(), 2);
        let items_h = list_directory(&base, true).unwrap();
        assert_eq!(items_h.len(), 3);

        // Inspect metadata
        let info = inspect_file(&big_file).unwrap();
        assert_eq!(info.size_bytes, 4096);
        assert!(!info.is_dir);

        // Rename
        let renamed = rename_entry(&small_file, "renamed.txt").unwrap();
        assert!(renamed.exists());
        assert!(!small_file.exists());
        assert!(rename_entry(&renamed, "a/b").is_err());

        // Delete permanently
        delete_permanently(&renamed).unwrap();
        assert!(!renamed.exists());

        // Protect root delete
        assert!(delete_permanently(Path::new("/System")).is_err());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn detect_app_kind_reads_macho_headers() {
        let base = std::env::temp_dir().join(format!(
            "vitals_macho_test_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&base);

        // Universal fat binary (CAFEBABE, 2 slices)
        let univ_app = base.join("Univ.app");
        std::fs::create_dir_all(univ_app.join("Contents/MacOS")).unwrap();
        std::fs::write(univ_app.join("Contents/MacOS/Univ"), [0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 2]).unwrap();
        assert_eq!(detect_app_kind(&univ_app), "Universal");

        // Apple Silicon arm64 Mach-O 64-bit
        let arm_app = base.join("Arm.app");
        std::fs::create_dir_all(arm_app.join("Contents/MacOS")).unwrap();
        std::fs::write(arm_app.join("Contents/MacOS/Arm"), [0xCF, 0xFA, 0xED, 0xFE, 0x0C, 0x00, 0x00, 0x01]).unwrap();
        assert_eq!(detect_app_kind(&arm_app), "Apple Silicon");

        // Intel x86_64 Mach-O 64-bit
        let intel_app = base.join("Intel.app");
        std::fs::create_dir_all(intel_app.join("Contents/MacOS")).unwrap();
        std::fs::write(intel_app.join("Contents/MacOS/Intel"), [0xCF, 0xFA, 0xED, 0xFE, 0x07, 0x00, 0x00, 0x01]).unwrap();
        assert_eq!(detect_app_kind(&intel_app), "Intel");

        assert_eq!(crate::state::format_storage_size(86_710_000_000), "86.71 GB");
        assert_eq!(crate::state::format_storage_size(999_000_000), "999 MB");
        assert_eq!(crate::state::format_storage_size(985_100_000), "985.1 MB");
        assert_eq!(crate::state::format_storage_size(0), "Zero KB");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn apfs_volume_space_used_reads_packed_buffer() {
        let root = apfs_volume_space_used("/").expect("root SPACEUSED");
        let data = apfs_volume_space_used("/System/Volumes/Data").expect("data SPACEUSED");
        assert!(root > 1_000_000_000 && root < 100_000_000_000, "unexpected root bytes: {}", root);
        assert!(data > root, "expected Data volume ({}) > root OS volume ({})", data, root);
    }

    #[test]
    fn system_junk_guard_blocks_roots_and_cleans_user_tmp() {
        assert!(!is_safe_junk_cleanup_path(Path::new("/System")));
        assert!(!is_safe_junk_cleanup_path(Path::new("/private/tmp")));
        assert!(!is_safe_junk_cleanup_path(Path::new("/tmp")));
        if let Some(h) = home_dir() {
            assert!(!is_safe_junk_cleanup_path(&h.join("Library/Caches")));
            assert!(!is_safe_junk_cleanup_path(&h.join("Library/Caches/CloudKit")));
            assert!(!is_safe_junk_cleanup_path(&h.join("Documents")));
            assert!(!is_safe_junk_cleanup_path(&h.join(".Trash")));
        }

        #[cfg(target_os = "macos")]
        let base_tmp = PathBuf::from("/private/tmp");
        #[cfg(not(target_os = "macos"))]
        let base_tmp = PathBuf::from("/tmp");
        let tmp_dir = base_tmp.join(format!(
            "vitals_junk_test_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let junk_file = tmp_dir.join("cache.bin");
        std::fs::write(&junk_file, vec![0xABu8; 160 * 1024]).unwrap();

        let tmp_str = tmp_dir.to_string_lossy().to_string();
        assert!(is_safe_junk_cleanup_path(&tmp_dir));
        let (removed, freed, skipped, err) = clean_system_junk_paths(&[tmp_str.clone()]);
        assert_eq!(removed, vec![tmp_str]);
        assert!(freed >= 128 * 1024, "expected freed bytes >= 128KB, got {}", freed);
        assert_eq!(skipped, 0);
        assert!(err.is_none());
        assert!(!tmp_dir.exists());
    }

    #[test]
    fn parses_time_machine_snapshots_and_rejects_injection() {
        assert_eq!(
            parse_tm_snapshot_stamp("com.apple.TimeMachine.2026-12-24-130852.local").as_deref(),
            Some("2026-12-24-130852")
        );
        assert_eq!(parse_tm_snapshot_stamp("2026-12-28-201850").as_deref(), Some("2026-12-28-201850"));
        assert!(parse_tm_snapshot_stamp("com.apple.TimeMachine.2026-12-24;rm -rf /.local").is_none());
        assert!(parse_tm_snapshot_stamp("not-a-snapshot").is_none());

        let raw = "\
Snapshots for disk /:
com.apple.TimeMachine.2026-12-24-130852.local
com.apple.TimeMachine.2026-12-28-201850.local
com.apple.TimeMachine.bad;cmd.local
";
        let entries = parse_tm_list_output(raw);
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|e| e.is_snapshot));
        assert_eq!(entries[0].category_zh, "TM 快照");
        assert_eq!(entries[1].path, "com.apple.TimeMachine.2026-12-28-201850.local");
    }
}
