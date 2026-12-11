//! Process listing, inspection, and signal-control CLI subcommands:
//! `ps`, `inspect`, `free`, `freeze`, and `resume`.

use super::PsSort;
use crate::collectors::{self, SystemCollector};
use crate::state::{
    format_gib, format_ports_compact, format_rate_short, format_signed_bytes_short, format_uptime,
};
use std::time::Duration;

pub(super) fn cmd_ps(
    dev_only: bool,
    ai_only: bool,
    vm_only: bool,
    orphans_only: bool,
    group_by_app: bool,
    min_mb: u64,
    sort: PsSort,
    limit: usize,
    as_json: bool,
    protected_names: &[String],
) {
    let mut collector = SystemCollector::with_protected(protected_names.to_vec());
    let total_ram = collector.ram.sample_ram().total_bytes.max(1) as f64;
    let _ = collector.ram.sample_processes_and_ports();
    std::thread::sleep(Duration::from_millis(300));
    let (mut procs, _) = collector.ram.sample_processes_and_ports();

    let min_bytes = min_mb * 1024 * 1024;
    procs.retain(|p| {
        p.phys_footprint >= min_bytes
            && (!dev_only || p.is_dev)
            && (!ai_only || p.is_ai)
            && (!vm_only || p.is_vm)
            && (!orphans_only || p.is_orphan)
    });

    if group_by_app && !as_json {
        use std::collections::HashMap;
        struct Agg {
            name: String,
            user: String,
            count: usize,
            ram: u64,
            cpu: f32,
            io_bps: f64,
            mem_delta: i64,
            ports: Vec<u16>,
            is_protected: bool,
            is_ai: bool,
            is_vm: bool,
            is_orphan: bool,
            is_dev: bool,
            is_frozen: bool,
        }
        let mut map: HashMap<String, Agg> = HashMap::new();
        for p in procs {
            let entry = map.entry(p.app_group.clone()).or_insert_with(|| Agg {
                name: p.app_group.clone(),
                user: p.user.clone(),
                count: 0,
                ram: 0,
                cpu: 0.0,
                io_bps: 0.0,
                mem_delta: 0,
                ports: Vec::new(),
                is_protected: p.is_protected,
                is_ai: false,
                is_vm: false,
                is_orphan: false,
                is_dev: false,
                is_frozen: false,
            });
            entry.count += 1;
            if !p.user.is_empty() && entry.user != p.user && !entry.user.ends_with('+') {
                entry.user.push('+');
            }
            entry.ram = entry.ram.saturating_add(p.phys_footprint);
            entry.cpu += p.cpu_pct;
            entry.io_bps += p.disk_read_bps + p.disk_write_bps;
            entry.mem_delta = entry.mem_delta.saturating_add(p.mem_delta_bytes);
            if !p.is_protected {
                entry.is_protected = false;
            }
            entry.is_ai |= p.is_ai;
            entry.is_vm |= p.is_vm;
            entry.is_orphan |= p.is_orphan;
            entry.is_dev |= p.is_dev;
            entry.is_frozen |= p.is_frozen;
            for port in p.ports {
                if !entry.ports.contains(&port) {
                    entry.ports.push(port);
                }
            }
        }
        let mut groups: Vec<Agg> = map.into_values().collect();
        match sort {
            PsSort::Mem => groups.sort_by(|a, b| b.ram.cmp(&a.ram)),
            PsSort::Cpu => groups.sort_by(|a, b| {
                b.cpu
                    .partial_cmp(&a.cpu)
                    .unwrap_or(std::cmp::Ordering::Equal)
            }),
            PsSort::Io => groups.sort_by(|a, b| {
                b.io_bps
                    .partial_cmp(&a.io_bps)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| b.ram.cmp(&a.ram))
            }),
            PsSort::Growth => groups.sort_by(|a, b| {
                b.mem_delta
                    .cmp(&a.mem_delta)
                    .then_with(|| b.ram.cmp(&a.ram))
            }),
        }
        groups.truncate(limit);
        if groups.is_empty() {
            println!("No matching process groups found.");
            return;
        }
        let extra_hdr = match sort {
            PsSort::Io => "I/O",
            PsSort::Growth => "ΔRES",
            _ => "CPU%",
        };
        println!(
            "{:>5}  {:<10}  {:>8}  {:>5}  {:>8}  {:<13}  {:<22}  {}",
            "TASKS", "USER", "RES", "MEM%", extra_hdr, "PORTS", "COMMAND", "TAGS"
        );
        for g in groups {
            let mut tags = Vec::new();
            if g.is_protected { tags.push("SYS"); }
            if g.is_frozen { tags.push("FROZEN"); }
            if g.is_ai { tags.push("AI"); }
            if g.is_vm { tags.push("VM"); }
            if g.is_orphan { tags.push("ORPHAN"); } else if g.is_dev && !g.is_ai && !g.is_vm { tags.push("DEV"); }
            let tag_s = if tags.is_empty() {
                String::new()
            } else {
                format!("[{}]", tags.join(","))
            };
            let name: String = g.name.chars().take(22).collect();
            let user: String = g.user.chars().take(10).collect();
            let ports = format_ports_compact(&g.ports);
            let mem_pct = (g.ram as f64 / total_ram) * 100.0;
            let extra_val = match sort {
                PsSort::Io => format!("{:>8}", format_rate_short(g.io_bps)),
                PsSort::Growth => format!("{:>8}", format_signed_bytes_short(g.mem_delta)),
                _ => format!("{:>7.1}%", g.cpu),
            };
            println!(
                "{:>4}p  {:<10}  {:>8}  {:>4.1}%  {}  {:<13}  {:<22}  {}",
                g.count,
                user,
                format_gib(g.ram),
                mem_pct,
                extra_val,
                ports,
                name,
                tag_s
            );
        }
        return;
    }

    match sort {
        PsSort::Mem => procs.sort_by(|a, b| b.phys_footprint.cmp(&a.phys_footprint)),
        PsSort::Cpu => procs.sort_by(|a, b| {
            b.cpu_pct
                .partial_cmp(&a.cpu_pct)
                .unwrap_or(std::cmp::Ordering::Equal)
        }),
        PsSort::Io => procs.sort_by(|a, b| {
            let io_a = a.disk_read_bps + a.disk_write_bps;
            let io_b = b.disk_read_bps + b.disk_write_bps;
            io_b.partial_cmp(&io_a)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.phys_footprint.cmp(&a.phys_footprint))
        }),
        PsSort::Growth => procs.sort_by(|a, b| {
            b.mem_delta_bytes
                .cmp(&a.mem_delta_bytes)
                .then_with(|| b.phys_footprint.cmp(&a.phys_footprint))
        }),
    }
    procs.truncate(limit);

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&procs).unwrap_or_else(|_| "[]".to_string())
        );
        return;
    }

    if procs.is_empty() {
        println!("No matching processes found.");
        return;
    }

    let extra_hdr = match sort {
        PsSort::Io => "I/O",
        PsSort::Growth => "ΔRES",
        _ => "CPU%",
    };
    println!(
        "{:>6}  {:<10}  {:>8}  {:>5}  {:>8}  {:<13}  {:<22}  {}",
        "PID", "USER", "RES", "MEM%", extra_hdr, "PORTS", "COMMAND", "TAGS"
    );
    for p in procs {
        let mut tags = Vec::new();
        if p.is_protected {
            tags.push("SYS");
        }
        if p.is_frozen {
            tags.push("FROZEN");
        }
        if p.is_ai {
            tags.push("AI");
        }
        if p.is_vm {
            tags.push("VM");
        }
        if p.is_orphan {
            tags.push("ORPHAN");
        } else if p.is_dev && !p.is_ai && !p.is_vm {
            tags.push("DEV");
        }
        let tag_s = if tags.is_empty() {
            String::new()
        } else {
            format!("[{}]", tags.join(","))
        };
        let user: String = p.user.chars().take(10).collect();
        let name: String = p.name.chars().take(22).collect();
        let ports = format_ports_compact(&p.ports);
        let mem_pct = (p.phys_footprint as f64 / total_ram) * 100.0;
        let extra_val = match sort {
            PsSort::Io => format!("{:>8}", format_rate_short(p.disk_read_bps + p.disk_write_bps)),
            PsSort::Growth => format!("{:>8}", format_signed_bytes_short(p.mem_delta_bytes)),
            _ => format!("{:>7.1}%", p.cpu_pct),
        };
        println!(
            "{:>6}  {:<10}  {:>8}  {:>4.1}%  {}  {:<13}  {:<22}  {}",
            p.pid,
            user,
            format_gib(p.phys_footprint),
            mem_pct,
            extra_val,
            ports,
            name,
            tag_s
        );
    }
}

pub(super) fn cmd_inspect(pid: i32) {
    let info = collectors::ram::inspect_process(pid);
    let up = info
        .uptime_secs
        .map(format_uptime)
        .unwrap_or_else(|| "-".to_string());
    let thr = info
        .thread_count
        .map(|n| n.to_string())
        .unwrap_or_else(|| "-".to_string());
    let fds = info
        .open_fds
        .map(|n| n.to_string())
        .unwrap_or_else(|| "-".to_string());
    println!("PID      : {}", pid);
    println!("Uptime   : {}", up);
    println!("Threads  : {}  |  Open FDs: {}", thr, fds);
    println!(
        "Disk I/O : Read {} / Write {}  |  Wired RAM: {}",
        format_gib(info.disk_read_bytes),
        format_gib(info.disk_write_bytes),
        format_gib(info.wired_bytes)
    );
    println!("CWD      : {}", info.cwd);
    println!("EXE      : {}", info.exe_path);
    println!("CMD      : {}", info.cmdline);
}

pub(super) fn cmd_free(pids: &[i32], force: bool, protected_names: &[String]) {
    let mut collector = SystemCollector::with_protected(protected_names.to_vec());
    let before_ram = collector.ram.sample_ram().used_bytes;
    let sig = if force { libc::SIGKILL } else { libc::SIGTERM };
    let sig_name = if force { "SIGKILL" } else { "SIGTERM" };

    let mut ok = 0usize;
    for &pid in pids {
        match collector.ram.send_signal(pid, sig) {
            Ok(()) => {
                println!("  Sent {} to PID {}", sig_name, pid);
                ok += 1;
            }
            Err(e) => eprintln!("  Skipped PID {}: {}", pid, e),
        }
    }
    if ok > 0 {
        std::thread::sleep(Duration::from_millis(200));
        let after_ram = collector.ram.sample_ram().used_bytes;
        let reclaimed = before_ram.saturating_sub(after_ram);
        println!(
            "Memory Free Up Complete: {}/{} signaled · Reclaimed {} ({} -> {})",
            ok,
            pids.len(),
            format_gib(reclaimed),
            format_gib(before_ram),
            format_gib(after_ram)
        );
    }
}

pub(super) fn cmd_freeze(pid: i32, protected_names: &[String]) {
    let mut collector = SystemCollector::with_protected(protected_names.to_vec());
    match collector.ram.send_signal(pid, libc::SIGSTOP) {
        Ok(()) => println!("Frozen PID {} (SIGSTOP). Run `vitals resume {}` to restore.", pid, pid),
        Err(e) => {
            eprintln!("Failed to freeze PID {}: {}", pid, e);
            std::process::exit(1);
        }
    }
}

pub(super) fn cmd_resume(pid: Option<i32>, all: bool, protected_names: &[String]) {
    let mut collector = SystemCollector::with_protected(protected_names.to_vec());
    if all {
        let n = collector.ram.resume_all_frozen();
        println!("Resumed {} stopped process(es) (SIGCONT).", n);
        return;
    }
    let Some(target) = pid else {
        eprintln!("Usage: vitals resume <PID>  or  vitals resume --all");
        std::process::exit(2);
    };
    match collector.ram.send_signal(target, libc::SIGCONT) {
        Ok(()) => println!("Resumed PID {} (SIGCONT).", target),
        Err(e) => {
            eprintln!("Failed to resume PID {}: {}", target, e);
            std::process::exit(1);
        }
    }
}

