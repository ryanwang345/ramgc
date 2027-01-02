//! Process list filtering, app-family grouping, batch signal execution,
//! threshold alerts, macOS notifications, and background dev-cache scanning.

use crate::collectors::bluetooth::scan_bluetooth;
use crate::collectors::disk::scan_dev_junk;
use crate::collectors::files::{
    calc_dir_sizes, scan_large_files, scan_storage_categories_streaming, scan_system_files,
    scan_system_junk,
};
use crate::collectors::io_devices::scan_io_devices;
use crate::collectors::topology::scan_home_network_topology;
use crate::collectors::wifi::{probe_network_quality, scan_wifi_and_devices_streaming};
use crate::collectors::SystemCollector;
use crate::state::{
    format_gib, BluetoothSnapshot, DevJunkEntry, DirItemEntry, HomeNetworkTopology,
    IoDevicesSnapshot, LanDevice, LargeFileEntry, NetProbeSample, ProcessGroup,
    StorageCategoryData, StorageItemEntry, SystemFileEntry, SystemJunkEntry, SystemSnapshot,
    WifiStatus,
};
use crate::ui::actions::{FileSortMode, ProcFilterPreset, SortMode};
use crate::ui::cards::ToastKind;
use crate::ui::i18n::Lang;
use crate::ui::modals::{FreeUpBanner, RamInspectTarget};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub(super) fn toggle_check_at(
    snap: &SystemSnapshot,
    proc_indices: &[usize],
    vis_idx: usize,
    checked_pids: &mut HashSet<i32>,
    ram_banner: &mut Option<FreeUpBanner>,
) {
    let Some(&real_idx) = proc_indices.get(vis_idx) else {
        return;
    };
    let p = &snap.top_processes[real_idx];
    if !p.is_protected {
        if !checked_pids.remove(&p.pid) {
            checked_pids.insert(p.pid);
        }
    } else {
        *ram_banner = Some(FreeUpBanner {
            title: "PROTECTED [SYS]".to_string(),
            detail: format!(
                "{} (PID {}) is a protected system/terminal process",
                p.name, p.pid
            ),
            kind: ToastKind::Warn,
        });
    }
}

pub(super) fn toggle_check_group_at(
    groups: &[ProcessGroup],
    vis_idx: usize,
    checked_pids: &mut HashSet<i32>,
    ram_banner: &mut Option<FreeUpBanner>,
) {
    let Some(g) = groups.get(vis_idx) else {
        return;
    };
    if g.is_protected || g.killable_pids.is_empty() {
        *ram_banner = Some(FreeUpBanner {
            title: "PROTECTED [SYS]".to_string(),
            detail: format!(
                "Group {} contains only protected system/terminal processes",
                g.name
            ),
            kind: ToastKind::Warn,
        });
        return;
    }
    let all_checked = g
        .killable_pids
        .iter()
        .all(|pid| checked_pids.contains(pid));
    if all_checked {
        for pid in &g.killable_pids {
            checked_pids.remove(pid);
        }
    } else {
        for pid in &g.killable_pids {
            checked_pids.insert(*pid);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_ram_signal_targets(
    snapshot: &SystemSnapshot,
    proc_indices: &[usize],
    proc_groups: &[ProcessGroup],
    group_mode: bool,
    selected_proc: usize,
    checked_pids: &HashSet<i32>,
    inspect: Option<&RamInspectTarget>,
    lang: Lang,
) -> (Vec<(i32, u64)>, String) {
    let zh = lang.is_zh();
    if let Some(target) = inspect {
        return match target {
            RamInspectTarget::Process { pid, .. } => snapshot
                .top_processes
                .iter()
                .find(|p| p.pid == *pid)
                .map(|p| (vec![(p.pid, p.phys_footprint)], format!("{} (PID {})", p.name, p.pid)))
                .unwrap_or_default(),
            RamInspectTarget::Group { group_name, .. } => proc_groups
                .iter()
                .find(|g| g.name == *group_name)
                .map(|g| {
                    let list: Vec<(i32, u64)> = g
                        .member_indices
                        .iter()
                        .filter_map(|&idx| snapshot.top_processes.get(idx))
                        .filter(|p| !p.is_protected)
                        .map(|p| (p.pid, p.phys_footprint))
                        .collect();
                    let label = if zh {
                        format!("{}（{} 个进程）", g.name, list.len())
                    } else {
                        format!("{} ({} procs)", g.name, list.len())
                    };
                    (list, label)
                })
                .unwrap_or_default(),
        };
    }

    if !checked_pids.is_empty() {
        let list: Vec<(i32, u64)> = snapshot
            .top_processes
            .iter()
            .filter(|p| checked_pids.contains(&p.pid))
            .map(|p| (p.pid, p.phys_footprint))
            .collect();
        let label = if zh {
            format!("已勾选的 {} 个进程", list.len())
        } else {
            format!("{} selected process(es)", list.len())
        };
        return (list, label);
    }

    if group_mode {
        if let Some(g) = proc_groups.get(selected_proc) {
            let killable: Vec<(i32, u64)> = g
                .member_indices
                .iter()
                .filter_map(|&idx| snapshot.top_processes.get(idx))
                .filter(|p| !p.is_protected)
                .map(|p| (p.pid, p.phys_footprint))
                .collect();
            if !killable.is_empty() {
                let label = if zh {
                    format!("{}（{} 个进程）", g.name, killable.len())
                } else {
                    format!("{} ({} procs)", g.name, killable.len())
                };
                return (killable, label);
            }
            if let Some(&idx) = g.member_indices.first() {
                let p = &snapshot.top_processes[idx];
                return (vec![(p.pid, p.phys_footprint)], g.name.clone());
            }
        }
        return (Vec::new(), String::new());
    }

    if let Some(&idx) = proc_indices.get(selected_proc) {
        let p = &snapshot.top_processes[idx];
        (
            vec![(p.pid, p.phys_footprint)],
            format!("{} (PID {})", p.name, p.pid),
        )
    } else {
        (Vec::new(), String::new())
    }
}

pub fn evaluate_alert(
    snap: &SystemSnapshot,
    alert_ram_gb: Option<f64>,
    alert_temp_c: Option<f32>,
) -> Option<String> {
    let mut alerts = Vec::new();
    if let Some(lim_gb) = alert_ram_gb {
        let used_gb = snap.ram.used_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        if used_gb >= lim_gb {
            alerts.push(format!("RAM {:.1}G >= {:.1}G", used_gb, lim_gb));
        }
    }
    if let Some(lim_c) = alert_temp_c {
        if let Some(cur_c) = snap.cpu.temp_c {
            if cur_c >= lim_c {
                alerts.push(format!("CPU {:.1}°C >= {:.1}°C", cur_c, lim_c));
            }
        }
    }
    if alerts.is_empty() {
        None
    } else {
        Some(alerts.join(" · "))
    }
}

pub fn send_macos_notification(title: &str, body: &str) {
    #[cfg(target_os = "macos")]
    {
        let safe_title = title.replace('"', "'");
        let safe_body = body.replace('"', "'");
        let script = format!(
            "display notification \"{}\" with title \"{}\"",
            safe_body, safe_title
        );
        std::thread::spawn(move || {
            let _ = std::process::Command::new("osascript")
                .arg("-e")
                .arg(script)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        });
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
            let t = title.to_string();
            let b = body.to_string();
            std::thread::spawn(move || {
                let _ = std::process::Command::new("notify-send")
                    .arg(&t)
                    .arg(&b)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
            });
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (title, body);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_batch_signal(
    collector: &mut SystemCollector,
    snapshot: &mut SystemSnapshot,
    targets: Vec<(i32, u64)>,
    checked_pids: &mut HashSet<i32>,
    sig: i32,
    action_label: &str,
    lang: Lang,
    session_freed_bytes: &mut u64,
    ram_banner: &mut Option<FreeUpBanner>,
    toast: &mut Option<(String, ToastKind, Instant)>,
) {
    if targets.is_empty() {
        return;
    }

    let zh = lang.is_zh();
    let before_ram = snapshot.ram.used_bytes;
    let mut ok_count = 0usize;
    let mut est_bytes = 0u64;
    let mut last_err: Option<String> = None;

    for (pid, footprint) in targets {
        match collector.ram.send_signal(pid, sig) {
            Ok(()) => {
                ok_count += 1;
                est_bytes = est_bytes.saturating_add(footprint);
            }
            Err(e) => last_err = Some(e),
        }
    }
    checked_pids.clear();

    if ok_count > 0 {
        if sig == libc::SIGTERM || sig == libc::SIGKILL {
            std::thread::sleep(Duration::from_millis(200));
        }
        collector.update_in_place(snapshot, true);
        let after_ram = snapshot.ram.used_bytes;
        let actual_drop = before_ram.saturating_sub(after_ram);

        let (title, detail) = match sig {
            libc::SIGTERM | libc::SIGKILL => {
                *session_freed_bytes =
                    session_freed_bytes.saturating_add(actual_drop.max(est_bytes));
                if zh {
                    let delta_str = if actual_drop >= 5 * 1024 * 1024 {
                        format!("已释放 {}", format_gib(actual_drop))
                    } else {
                        format!("预计释放 ~{}", format_gib(est_bytes))
                    };
                    (
                        "✓ 内存清理完成".to_string(),
                        format!(
                            "{} · 已关闭 {} 个进程 · 内存 {} → {}",
                            delta_str,
                            ok_count,
                            format_gib(before_ram),
                            format_gib(after_ram)
                        ),
                    )
                } else {
                    let delta_str = if actual_drop >= 5 * 1024 * 1024 {
                        format!("Reclaimed {} now", format_gib(actual_drop))
                    } else {
                        format!("Targeted ~{}", format_gib(est_bytes))
                    };
                    (
                        "✓ MEMORY FREE UP COMPLETE".to_string(),
                        format!(
                            "{} · {} sent to {} proc(s) · RAM {} → {}",
                            delta_str,
                            action_label,
                            ok_count,
                            format_gib(before_ram),
                            format_gib(after_ram)
                        ),
                    )
                }
            }
            libc::SIGSTOP => {
                *session_freed_bytes = session_freed_bytes.saturating_add(est_bytes);
                if zh {
                    (
                        "✓ 已暂时休眠".to_string(),
                        format!(
                            "已暂停 {} 个进程 (~{}) · 随时按 [R] 可恢复运行",
                            ok_count,
                            format_gib(est_bytes)
                        ),
                    )
                } else {
                    (
                        "✓ PROCESSES FROZEN".to_string(),
                        format!(
                            "Paused {} proc(s) (~{}) · macOS will compress cold pages · Press [R] to resume",
                            ok_count,
                            format_gib(est_bytes)
                        ),
                    )
                }
            }
            _ => {
                if zh {
                    (
                        "✓ 已恢复运行".to_string(),
                        format!("已恢复 {} 个休眠进程", ok_count),
                    )
                } else {
                    (
                        "✓ RESUME COMPLETE".to_string(),
                        format!("Restored {} process(es) via SIGCONT", ok_count),
                    )
                }
            }
        };

        *ram_banner = Some(FreeUpBanner {
            title: title.clone(),
            detail: detail.clone(),
            kind: ToastKind::Success,
        });
        *toast = Some((
            format!("{} · {}", title, detail),
            ToastKind::Success,
            Instant::now(),
        ));
    } else if let Some(err) = last_err {
        *ram_banner = Some(FreeUpBanner {
            title: if zh {
                "操作已拦截".to_string()
            } else {
                "ACTION BLOCKED".to_string()
            },
            detail: err.clone(),
            kind: ToastKind::Warn,
        });
        *toast = Some((
            format!("Blocked/Failed: {}", err),
            ToastKind::Warn,
            Instant::now(),
        ));
    }
}

/// Zero-clone index view into `snap.top_processes` (reuses caller's `out` Vec).
pub(super) fn fill_visible_proc_indices(
    snap: &SystemSnapshot,
    preset: ProcFilterPreset,
    sort_mode: SortMode,
    sort_asc: bool,
    filter: &str,
    out: &mut Vec<usize>,
) {
    out.clear();
    let q = filter.trim_start_matches(':').to_ascii_lowercase();
    for (idx, p) in snap.top_processes.iter().enumerate() {
        if !preset.matches(p) {
            continue;
        }
        if q.is_empty()
            || p.name.to_ascii_lowercase().contains(&q)
            || p.app_group.to_ascii_lowercase().contains(&q)
            || p.user.to_ascii_lowercase().contains(&q)
            || p.pid.to_string().contains(&q)
            || p.ports.iter().any(|port| port.to_string().contains(&q))
        {
            out.push(idx);
        }
    }

    out.sort_by(|&a, &b| {
        let pa = &snap.top_processes[a];
        let pb = &snap.top_processes[b];
        let ord = match sort_mode {
            SortMode::Memory => pa.phys_footprint.cmp(&pb.phys_footprint),
            SortMode::Cpu => pa
                .cpu_pct
                .partial_cmp(&pb.cpu_pct)
                .unwrap_or(std::cmp::Ordering::Equal),
            SortMode::DiskIo => {
                let io_a = pa.disk_read_bps + pa.disk_write_bps;
                let io_b = pb.disk_read_bps + pb.disk_write_bps;
                io_a.partial_cmp(&io_b).unwrap_or(std::cmp::Ordering::Equal)
            }
            SortMode::Growth => pa.mem_delta_bytes.cmp(&pb.mem_delta_bytes),
            SortMode::PidOrTasks => pa.pid.cmp(&pb.pid),
            SortMode::User => pa
                .user
                .to_ascii_lowercase()
                .cmp(&pb.user.to_ascii_lowercase()),
            SortMode::Command => pa
                .name
                .to_ascii_lowercase()
                .cmp(&pb.name.to_ascii_lowercase()),
            SortMode::Ports => {
                let port_a = pa.ports.first().copied().unwrap_or(u16::MAX);
                let port_b = pb.ports.first().copied().unwrap_or(u16::MAX);
                port_a.cmp(&port_b)
            }
        };
        let directed = if sort_asc { ord } else { ord.reverse() };
        directed.then_with(|| pb.phys_footprint.cmp(&pa.phys_footprint))
    });
}

/// Aggregate visible processes into macOS App Family groups (e.g. Chrome + all Renderer/GPU helpers).
pub fn build_process_groups(
    snap: &SystemSnapshot,
    proc_indices: &[usize],
    sort_mode: SortMode,
    sort_asc: bool,
    out: &mut Vec<ProcessGroup>,
) {
    out.clear();
    let mut map: HashMap<&str, usize> = HashMap::with_capacity(32);

    for &idx in proc_indices {
        let p = &snap.top_processes[idx];
        let key = p.app_group.as_str();
        let proc_io = p.disk_read_bps + p.disk_write_bps;
        if let Some(&gi) = map.get(key) {
            let g = &mut out[gi];
            g.member_indices.push(idx);
            g.pids.push(p.pid);
            if !p.user.is_empty() && g.user != p.user && !g.user.ends_with('+') {
                if g.user.is_empty() {
                    g.user = p.user.clone();
                } else {
                    g.user.push('+');
                }
            }
            if !p.is_protected {
                g.killable_pids.push(p.pid);
                g.is_protected = false;
            }
            g.total_footprint = g.total_footprint.saturating_add(p.phys_footprint);
            g.total_cpu_pct += p.cpu_pct;
            g.total_disk_io_bps += proc_io;
            g.total_mem_delta_bytes = g.total_mem_delta_bytes.saturating_add(p.mem_delta_bytes);
            for &port in &p.ports {
                if !g.ports.contains(&port) {
                    g.ports.push(port);
                }
            }
            g.is_dev |= p.is_dev;
            g.is_ai |= p.is_ai;
            g.is_vm |= p.is_vm;
            g.is_orphan |= p.is_orphan;
            g.is_frozen |= p.is_frozen;
        } else {
            let gi = out.len();
            map.insert(key, gi);
            out.push(ProcessGroup {
                name: p.app_group.clone(),
                user: p.user.clone(),
                member_indices: vec![idx],
                pids: vec![p.pid],
                killable_pids: if p.is_protected {
                    Vec::new()
                } else {
                    vec![p.pid]
                },
                total_footprint: p.phys_footprint,
                total_cpu_pct: p.cpu_pct,
                total_disk_io_bps: proc_io,
                total_mem_delta_bytes: p.mem_delta_bytes,
                ports: p.ports.clone(),
                is_dev: p.is_dev,
                is_ai: p.is_ai,
                is_vm: p.is_vm,
                is_orphan: p.is_orphan,
                is_frozen: p.is_frozen,
                is_protected: p.is_protected,
            });
        }
    }

    out.sort_by(|a, b| {
        let ord = match sort_mode {
            SortMode::Memory => a.total_footprint.cmp(&b.total_footprint),
            SortMode::Cpu => a
                .total_cpu_pct
                .partial_cmp(&b.total_cpu_pct)
                .unwrap_or(std::cmp::Ordering::Equal),
            SortMode::DiskIo => a
                .total_disk_io_bps
                .partial_cmp(&b.total_disk_io_bps)
                .unwrap_or(std::cmp::Ordering::Equal),
            SortMode::Growth => a.total_mem_delta_bytes.cmp(&b.total_mem_delta_bytes),
            SortMode::PidOrTasks => a.pids.len().cmp(&b.pids.len()),
            SortMode::User => a
                .user
                .to_ascii_lowercase()
                .cmp(&b.user.to_ascii_lowercase()),
            SortMode::Command => a
                .name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase()),
            SortMode::Ports => {
                let port_a = a.ports.first().copied().unwrap_or(u16::MAX);
                let port_b = b.ports.first().copied().unwrap_or(u16::MAX);
                port_a.cmp(&port_b)
            }
        };
        let directed = if sort_asc { ord } else { ord.reverse() };
        directed.then_with(|| b.total_footprint.cmp(&a.total_footprint))
    });
}

pub(super) type WifiScanResult = (Option<WifiStatus>, Vec<LanDevice>, bool);
pub(super) type NetProbeResult = (NetProbeSample, String);

pub(super) fn start_net_probe(
    tx: &mpsc::Sender<NetProbeResult>,
    probing: &mut bool,
    local_ip: String,
    primary_iface: String,
    gateway_ip: Option<String>,
    dns_servers: Vec<String>,
) {
    *probing = true;
    let tx_clone = tx.clone();
    std::thread::spawn(move || {
        let res = probe_network_quality(
            &local_ip,
            &primary_iface,
            gateway_ip.as_deref(),
            &dns_servers,
        );
        let _ = tx_clone.send(res);
    });
}

pub(super) fn start_wifi_scan(
    tx: &mpsc::Sender<WifiScanResult>,
    scanning: &mut bool,
    local_ip: String,
    primary_iface: String,
    cached_ssid: Option<String>,
    cached_mcs: Option<u8>,
    active_sweep: bool,
) {
    *scanning = true;
    let tx_clone = tx.clone();
    std::thread::spawn(move || {
        scan_wifi_and_devices_streaming(
            &local_ip,
            &primary_iface,
            cached_ssid.as_deref(),
            cached_mcs,
            active_sweep,
            |wifi, devs, done| {
                let _ = tx_clone.send((wifi, devs, done));
            },
        );
    });
}

pub(super) fn start_bluetooth_scan(
    tx: &mpsc::Sender<Option<BluetoothSnapshot>>,
    scanning: &mut bool,
) {
    *scanning = true;
    let tx_clone = tx.clone();
    std::thread::spawn(move || {
        let _ = tx_clone.send(scan_bluetooth());
    });
}

pub(super) fn start_io_scan(tx: &mpsc::Sender<IoDevicesSnapshot>, scanning: &mut bool) {
    *scanning = true;
    let tx_clone = tx.clone();
    std::thread::spawn(move || {
        let _ = tx_clone.send(scan_io_devices());
    });
}

pub(super) fn start_topology_scan(
    tx: &mpsc::Sender<HomeNetworkTopology>,
    scanning: &mut bool,
    local_ip: String,
    primary_iface: String,
) {
    *scanning = true;
    let tx_clone = tx.clone();
    std::thread::spawn(move || {
        let topo = scan_home_network_topology(&local_ip, &primary_iface);
        let _ = tx_clone.send(topo);
    });
}

pub(super) enum DiskScanMsg {
    StorageCategory(StorageCategoryData),
    StorageDone,
    DevJunk(Vec<DevJunkEntry>),
    LargeFiles(Vec<LargeFileEntry>),
    SystemFiles(Vec<SystemFileEntry>),
    SystemJunk(Vec<SystemJunkEntry>),
    DirSizes(String, Vec<(String, u64)>),
}

pub(super) fn start_storage_scan(tx: &mpsc::Sender<DiskScanMsg>, scanning: &mut bool, disk_used_bytes: u64) {
    *scanning = true;
    let tx_clone = tx.clone();
    std::thread::spawn(move || {
        scan_storage_categories_streaming(disk_used_bytes, |cat| {
            let _ = tx_clone.send(DiskScanMsg::StorageCategory(cat));
        });
        let _ = tx_clone.send(DiskScanMsg::StorageDone);
    });
}

pub(super) fn fill_storage_item_indices(
    items: &[StorageItemEntry],
    filter: &str,
    sort_mode: FileSortMode,
    sort_asc: bool,
    out: &mut Vec<usize>,
) {
    out.clear();
    let q = filter.trim().to_ascii_lowercase();
    for (idx, it) in items.iter().enumerate() {
        if q.is_empty()
            || it.name.to_ascii_lowercase().contains(&q)
            || it.kind.to_ascii_lowercase().contains(&q)
            || it.path.to_ascii_lowercase().contains(&q)
        {
            out.push(idx);
        }
    }
    out.sort_by(|&a, &b| {
        let ia = &items[a];
        let ib = &items[b];
        let ord = match sort_mode {
            FileSortMode::Size => ia.size_bytes.cmp(&ib.size_bytes),
            FileSortMode::Name => ia.name.to_ascii_lowercase().cmp(&ib.name.to_ascii_lowercase()),
            FileSortMode::Modified => ia
                .accessed_secs
                .or(ia.modified_secs)
                .unwrap_or(0)
                .cmp(&ib.accessed_secs.or(ib.modified_secs).unwrap_or(0)),
            FileSortMode::Kind => ia.kind.to_ascii_lowercase().cmp(&ib.kind.to_ascii_lowercase()),
        };
        let d = if sort_asc { ord } else { ord.reverse() };
        d.then_with(|| ib.size_bytes.cmp(&ia.size_bytes))
    });
}

pub(super) fn start_junk_scan(tx: &mpsc::Sender<DiskScanMsg>, scanning: &mut bool) {
    *scanning = true;
    let tx_clone = tx.clone();
    std::thread::spawn(move || {
        let found = scan_dev_junk();
        let _ = tx_clone.send(DiskScanMsg::DevJunk(found));
    });
}

pub(super) fn start_large_scan(
    tx: &mpsc::Sender<DiskScanMsg>,
    scanning: &mut bool,
    root: std::path::PathBuf,
    min_bytes: u64,
    include_hidden: bool,
) {
    *scanning = true;
    let tx_clone = tx.clone();
    std::thread::spawn(move || {
        let found = scan_large_files(&root, min_bytes, include_hidden, 150);
        let _ = tx_clone.send(DiskScanMsg::LargeFiles(found));
    });
}

pub(super) fn start_system_scan(tx: &mpsc::Sender<DiskScanMsg>, scanning: &mut bool) {
    *scanning = true;
    let tx_clone = tx.clone();
    std::thread::spawn(move || {
        let found = scan_system_files();
        let _ = tx_clone.send(DiskScanMsg::SystemFiles(found));
    });
}

pub(super) fn start_system_junk_scan(tx: &mpsc::Sender<DiskScanMsg>, scanning: &mut bool) {
    *scanning = true;
    let tx_clone = tx.clone();
    std::thread::spawn(move || {
        let found = scan_system_junk();
        let _ = tx_clone.send(DiskScanMsg::SystemJunk(found));
    });
}

pub(super) fn fill_sys_junk_indices(
    items: &[SystemJunkEntry],
    filter: &str,
    sort_mode: FileSortMode,
    sort_asc: bool,
    out: &mut Vec<usize>,
) {
    out.clear();
    let q = filter.trim().to_ascii_lowercase();
    for (idx, it) in items.iter().enumerate() {
        if q.is_empty()
            || it.path.to_ascii_lowercase().contains(&q)
            || it.category.to_ascii_lowercase().contains(&q)
            || it.category_zh.to_ascii_lowercase().contains(&q)
        {
            out.push(idx);
        }
    }
    out.sort_by(|&a, &b| {
        let ia = &items[a];
        let ib = &items[b];
        let ord = match sort_mode {
            FileSortMode::Size | FileSortMode::Modified => ia.size_bytes.cmp(&ib.size_bytes),
            FileSortMode::Name => ia
                .path
                .to_ascii_lowercase()
                .cmp(&ib.path.to_ascii_lowercase()),
            FileSortMode::Kind => ia.category.cmp(&ib.category),
        };
        let d = if sort_asc { ord } else { ord.reverse() };
        d.then_with(|| ib.size_bytes.cmp(&ia.size_bytes))
    });
}

pub(super) fn start_dir_size_calc(
    tx: &mpsc::Sender<DiskScanMsg>,
    busy: &mut bool,
    browse_dir: String,
    dir_paths: Vec<String>,
) {
    if dir_paths.is_empty() {
        return;
    }
    *busy = true;
    let tx_clone = tx.clone();
    std::thread::spawn(move || {
        let sizes = calc_dir_sizes(dir_paths);
        let _ = tx_clone.send(DiskScanMsg::DirSizes(browse_dir, sizes));
    });
}

pub(super) fn fill_junk_indices(
    items: &[DevJunkEntry],
    filter: &str,
    sort_mode: FileSortMode,
    sort_asc: bool,
    out: &mut Vec<usize>,
) {
    out.clear();
    let q = filter.trim().to_ascii_lowercase();
    for (idx, it) in items.iter().enumerate() {
        if q.is_empty()
            || it.path.to_ascii_lowercase().contains(&q)
            || it.kind.to_ascii_lowercase().contains(&q)
        {
            out.push(idx);
        }
    }
    out.sort_by(|&a, &b| {
        let ia = &items[a];
        let ib = &items[b];
        let ord = match sort_mode {
            FileSortMode::Size | FileSortMode::Modified => ia.size_bytes.cmp(&ib.size_bytes),
            FileSortMode::Name => ia
                .path
                .to_ascii_lowercase()
                .cmp(&ib.path.to_ascii_lowercase()),
            FileSortMode::Kind => ia
                .kind
                .to_ascii_lowercase()
                .cmp(&ib.kind.to_ascii_lowercase()),
        };
        if sort_asc { ord } else { ord.reverse() }
    });
}

pub(super) fn fill_large_indices(
    items: &[LargeFileEntry],
    filter: &str,
    sort_mode: FileSortMode,
    sort_asc: bool,
    out: &mut Vec<usize>,
) {
    out.clear();
    let q = filter.trim().to_ascii_lowercase();
    for (idx, it) in items.iter().enumerate() {
        if q.is_empty()
            || it.name.to_ascii_lowercase().contains(&q)
            || it.path.to_ascii_lowercase().contains(&q)
            || it.category.to_ascii_lowercase().contains(&q)
        {
            out.push(idx);
        }
    }
    out.sort_by(|&a, &b| {
        let ia = &items[a];
        let ib = &items[b];
        let ord = match sort_mode {
            FileSortMode::Size => ia.size_bytes.cmp(&ib.size_bytes),
            FileSortMode::Name => ia
                .name
                .to_ascii_lowercase()
                .cmp(&ib.name.to_ascii_lowercase()),
            FileSortMode::Modified => ia
                .modified_secs
                .unwrap_or(0)
                .cmp(&ib.modified_secs.unwrap_or(0)),
            FileSortMode::Kind => ia
                .category
                .to_ascii_lowercase()
                .cmp(&ib.category.to_ascii_lowercase()),
        };
        let d = if sort_asc { ord } else { ord.reverse() };
        d.then_with(|| ib.size_bytes.cmp(&ia.size_bytes))
    });
}

pub(super) fn fill_sys_indices(
    items: &[SystemFileEntry],
    filter: &str,
    sort_mode: FileSortMode,
    sort_asc: bool,
    out: &mut Vec<usize>,
) {
    out.clear();
    let q = filter.trim().to_ascii_lowercase();
    for (idx, it) in items.iter().enumerate() {
        if q.is_empty()
            || it.path.to_ascii_lowercase().contains(&q)
            || it.label.to_ascii_lowercase().contains(&q)
            || it.label_zh.to_ascii_lowercase().contains(&q)
            || it.scope.to_ascii_lowercase().contains(&q)
        {
            out.push(idx);
        }
    }
    out.sort_by(|&a, &b| {
        let ia = &items[a];
        let ib = &items[b];
        let ord = match sort_mode {
            FileSortMode::Size | FileSortMode::Modified => ia.size_bytes.cmp(&ib.size_bytes),
            FileSortMode::Name => ia
                .label
                .to_ascii_lowercase()
                .cmp(&ib.label.to_ascii_lowercase()),
            FileSortMode::Kind => ia.scope.cmp(&ib.scope),
        };
        let d = if sort_asc { ord } else { ord.reverse() };
        d.then_with(|| ib.size_bytes.cmp(&ia.size_bytes))
    });
}

pub(super) fn fill_browse_indices(
    items: &[DirItemEntry],
    filter: &str,
    sort_mode: FileSortMode,
    sort_asc: bool,
    out: &mut Vec<usize>,
) {
    out.clear();
    let q = filter.trim().to_ascii_lowercase();
    for (idx, it) in items.iter().enumerate() {
        if q.is_empty() || it.name.to_ascii_lowercase().contains(&q) {
            out.push(idx);
        }
    }
    out.sort_by(|&a, &b| {
        let ia = &items[a];
        let ib = &items[b];
        // Keep folders grouped ahead of files when sorting by Name/Kind
        let ord = match sort_mode {
            FileSortMode::Size => ia.size_bytes.cmp(&ib.size_bytes),
            FileSortMode::Name => ib
                .is_dir
                .cmp(&ia.is_dir)
                .then_with(|| ia.name.to_ascii_lowercase().cmp(&ib.name.to_ascii_lowercase())),
            FileSortMode::Modified => ia
                .modified_secs
                .unwrap_or(0)
                .cmp(&ib.modified_secs.unwrap_or(0)),
            FileSortMode::Kind => ib
                .is_dir
                .cmp(&ia.is_dir)
                .then_with(|| ia.is_symlink.cmp(&ib.is_symlink))
                .then_with(|| ia.name.to_ascii_lowercase().cmp(&ib.name.to_ascii_lowercase())),
        };
        let d = if sort_asc { ord } else { ord.reverse() };
        d.then_with(|| ia.name.to_ascii_lowercase().cmp(&ib.name.to_ascii_lowercase()))
    });
}


