//! Operational and diagnostics CLI subcommands:
//! `record`, `doctor`, `config`, and `completions`.

use super::{RecordFormat, ShellKind};
use crate::collectors::SystemCollector;
use crate::config::AppConfig;
use crate::state::{
    self, format_gb_decimal, format_gib, format_rate_short, format_uptime, MemoryPressure,
    ThermalState,
};
use std::io::Write;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default)]
struct SeriesStats {
    values: Vec<f64>,
}

impl SeriesStats {
    fn push(&mut self, v: f64) {
        if v.is_finite() {
            self.values.push(v);
        }
    }

    fn summary(&self) -> Option<(f64, f64, f64, f64)> {
        if self.values.is_empty() {
            return None;
        }
        let mut sorted = self.values.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let n = sorted.len();
        let min = sorted[0];
        let max = sorted[n - 1];
        let avg = sorted.iter().sum::<f64>() / n as f64;
        let p95_idx = ((n as f64 - 1.0) * 0.95).ceil() as usize;
        let p95 = sorted[p95_idx.min(n - 1)];
        Some((min, avg, p95, max))
    }
}

fn unix_epoch_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(super) fn cmd_record(duration_secs: u64, interval_ms: u64, format: RecordFormat, output: Option<&str>) {
    let step_ms = interval_ms.clamp(250, 60_000);
    let dur_secs = duration_secs.max(1);
    let total_dur = Duration::from_secs(dur_secs);

    let mut writer: Box<dyn Write> = match output {
        Some(path) => match std::fs::File::create(path) {
            Ok(f) => Box::new(std::io::BufWriter::new(f)),
            Err(e) => {
                eprintln!("Failed to open {}: {}", path, e);
                std::process::exit(1);
            }
        },
        None => Box::new(std::io::BufWriter::new(std::io::stdout())),
    };

    let mut collector = SystemCollector::new();
    // Warm up delta baseline
    std::thread::sleep(Duration::from_millis(200));

    if matches!(format, RecordFormat::Csv) {
        let _ = writeln!(
            writer,
            "timestamp,total_watts,cpu_pct,cpu_watts,cpu_temp_c,thermal_state,gpu_pct,gpu_watts,ssd_watts,ram_used_gb,ram_pressure,swap_gb,pageouts_s,disk_read_mbs,disk_write_mbs,net_down_mbs,net_up_mbs"
        );
    }

    let mut total_w_s = SeriesStats::default();
    let mut cpu_s = SeriesStats::default();
    let mut cpu_w_s = SeriesStats::default();
    let mut temp_s = SeriesStats::default();
    let mut gpu_s = SeriesStats::default();
    let mut gpu_w_s = SeriesStats::default();
    let mut ssd_w_s = SeriesStats::default();
    let mut ram_s = SeriesStats::default();
    let mut disk_s = SeriesStats::default();
    let mut net_s = SeriesStats::default();

    let start = Instant::now();
    let mut count = 0usize;
    let mut snap = collector.sample(false);

    loop {
        let tick_start = Instant::now();
        if count > 0 {
            collector.update_in_place(&mut snap, false);
        }
        let ts = unix_epoch_secs();
        let cpu_tot = (snap.cpu.user_pct + snap.cpu.system_pct) as f64;
        let ram_gb = snap.ram.used_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        let swap_gb = snap.ram.swap_used_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        let disk_r_mb = snap.disk.read_bytes_per_sec / (1024.0 * 1024.0);
        let disk_w_mb = snap.disk.write_bytes_per_sec / (1024.0 * 1024.0);
        let net_d_mb = snap.net.down_bytes_per_sec / (1024.0 * 1024.0);
        let net_u_mb = snap.net.up_bytes_per_sec / (1024.0 * 1024.0);

        let tot_w_opt = snap
            .system_power_watts
            .or_else(|| snap.battery.as_ref().and_then(|b| b.power_watts));
        if let Some(w) = tot_w_opt {
            total_w_s.push(w as f64);
        }
        cpu_s.push(cpu_tot);
        if let Some(w) = snap.cpu.power_watts {
            cpu_w_s.push(w as f64);
        }
        if let Some(t) = snap.cpu.temp_c {
            temp_s.push(t as f64);
        }
        gpu_s.push(snap.gpu.device_pct as f64);
        if let Some(w) = snap.gpu.power_watts {
            gpu_w_s.push(w as f64);
        }
        if let Some(w) = snap.disk.ssd_power_watts {
            ssd_w_s.push(w as f64);
        }
        ram_s.push(ram_gb);
        disk_s.push(disk_r_mb + disk_w_mb);
        net_s.push(net_d_mb + net_u_mb);

        match format {
            RecordFormat::Csv => {
                let tot_w_cell = tot_w_opt
                    .map(|w| format!("{:.2}", w))
                    .unwrap_or_default();
                let cpu_w_cell = snap
                    .cpu
                    .power_watts
                    .map(|w| format!("{:.2}", w))
                    .unwrap_or_default();
                let temp_cell = snap
                    .cpu
                    .temp_c
                    .map(|t| format!("{:.1}", t))
                    .unwrap_or_default();
                let gpu_w_cell = snap
                    .gpu
                    .power_watts
                    .map(|w| format!("{:.2}", w))
                    .unwrap_or_default();
                let ssd_w_cell = snap
                    .disk
                    .ssd_power_watts
                    .map(|w| format!("{:.2}", w))
                    .unwrap_or_default();
                let _ = writeln!(
                    writer,
                    "{},{},{:.1},{},{},{},{:.1},{},{},{:.2},{},{:.2},{:.1},{:.2},{:.2},{:.2},{:.2}",
                    ts,
                    tot_w_cell,
                    cpu_tot,
                    cpu_w_cell,
                    temp_cell,
                    snap.cpu.thermal_state.as_str(),
                    snap.gpu.device_pct,
                    gpu_w_cell,
                    ssd_w_cell,
                    ram_gb,
                    snap.ram.pressure.as_str(),
                    swap_gb,
                    snap.ram.pageouts_per_sec,
                    disk_r_mb,
                    disk_w_mb,
                    net_d_mb,
                    net_u_mb
                );
            }
            RecordFormat::Jsonl => {
                let line = format!(
                    "{{\"ts\":{},\"total_watts\":{},\"cpu_pct\":{:.1},\"cpu_watts\":{},\"cpu_temp_c\":{},\"thermal\":\"{}\",\"gpu_pct\":{:.1},\"gpu_watts\":{},\"ssd_watts\":{},\"ram_used_gb\":{:.2},\"ram_pressure\":\"{}\",\"swap_gb\":{:.2},\"pageouts_s\":{:.1},\"disk_read_mbs\":{:.2},\"disk_write_mbs\":{:.2},\"net_down_mbs\":{:.2},\"net_up_mbs\":{:.2}}}",
                    ts,
                    tot_w_opt
                        .map(|w| format!("{:.2}", w))
                        .unwrap_or_else(|| "null".to_string()),
                    cpu_tot,
                    snap.cpu
                        .power_watts
                        .map(|w| format!("{:.2}", w))
                        .unwrap_or_else(|| "null".to_string()),
                    snap.cpu
                        .temp_c
                        .map(|t| format!("{:.1}", t))
                        .unwrap_or_else(|| "null".to_string()),
                    snap.cpu.thermal_state.as_str(),
                    snap.gpu.device_pct,
                    snap.gpu
                        .power_watts
                        .map(|w| format!("{:.2}", w))
                        .unwrap_or_else(|| "null".to_string()),
                    snap.disk
                        .ssd_power_watts
                        .map(|w| format!("{:.2}", w))
                        .unwrap_or_else(|| "null".to_string()),
                    ram_gb,
                    snap.ram.pressure.as_str(),
                    swap_gb,
                    snap.ram.pageouts_per_sec,
                    disk_r_mb,
                    disk_w_mb,
                    net_d_mb,
                    net_u_mb
                );
                let _ = writeln!(writer, "{}", line);
            }
        }
        let _ = writer.flush();
        count += 1;

        if start.elapsed() >= total_dur {
            break;
        }
        let remain = total_dur.saturating_sub(start.elapsed());
        let wait = Duration::from_millis(step_ms)
            .saturating_sub(tick_start.elapsed())
            .min(remain);
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
    }

    let summary_dest = output.unwrap_or("stdout");
    eprintln!(
        "\n=== vitals record summary ({} samples over {:.1}s -> {}) ===",
        count,
        start.elapsed().as_secs_f64(),
        summary_dest
    );
    eprintln!(
        "{:<16} {:>9} {:>9} {:>9} {:>9}",
        "METRIC", "MIN", "AVG", "P95", "MAX"
    );
    let print_row = |label: &str, unit: &str, stats: &SeriesStats| {
        if let Some((mn, av, p95, mx)) = stats.summary() {
            eprintln!(
                "{:<16} {:>7.2}{} {:>7.2}{} {:>7.2}{} {:>7.2}{}",
                label, mn, unit, av, unit, p95, unit, mx, unit
            );
        }
    };
    print_row("Total Power", "W", &total_w_s);
    print_row("CPU Total", "%", &cpu_s);
    print_row("CPU Power", "W", &cpu_w_s);
    print_row("CPU Temp", "C", &temp_s);
    print_row("GPU Device", "%", &gpu_s);
    print_row("GPU Power", "W", &gpu_w_s);
    print_row("SSD Power", "W", &ssd_w_s);
    print_row("RAM Used", "G", &ram_s);
    print_row("Disk R+W", "M", &disk_s);
    print_row("Net D+U", "M", &net_s);
}

pub(super) fn cmd_doctor(protected_names: &[String]) {
    let mut collector = SystemCollector::with_protected(protected_names.to_vec());
    let _ = collector.sample(true);
    std::thread::sleep(Duration::from_millis(450));
    let snap = collector.sample(true);

    let mut warnings = 0usize;
    let mut criticals = 0usize;

    println!(
        "=== vitals SRE System Health Audit ({} · Up {}) ===",
        snap.cpu.chip_name,
        format_uptime(snap.cpu.uptime_secs)
    );

    // 1. Thermals & CPU saturation
    let cpu_tot = snap.cpu.user_pct + snap.cpu.system_pct;
    let load_ratio = snap.cpu.load_avg[0] / snap.cpu.core_count.max(1) as f64;
    let (therm_tag, therm_note) = match snap.cpu.thermal_state {
        ThermalState::Nominal => ("[OK]  ", "Thermals nominal"),
        ThermalState::Fair => {
            warnings += 1;
            ("[WARN]", "Elevated temperature (Fair)")
        }
        ThermalState::Serious => {
            warnings += 1;
            ("[WARN]", "Thermal throttling likely (Serious)")
        }
        ThermalState::Critical => {
            criticals += 1;
            ("[CRIT]", "Critical thermal pressure!")
        }
    };
    let cpu_temp = snap
        .cpu
        .temp_c
        .map(|t| format!("{:.1}°C", t))
        .unwrap_or_else(|| "N/A".to_string());
    let gpu_temp = snap
        .gpu
        .temp_c
        .map(|t| format!("{:.1}°C", t))
        .unwrap_or_else(|| "N/A".to_string());
    println!(
        "{} Thermals & CPU : {} | CPU {:.0}% ({}) | GPU {:.0}% ({}) | Load {:.2}/{:.2}/{:.2}",
        therm_tag,
        therm_note,
        cpu_tot,
        cpu_temp,
        snap.gpu.device_pct,
        gpu_temp,
        snap.cpu.load_avg[0],
        snap.cpu.load_avg[1],
        snap.cpu.load_avg[2]
    );
    if load_ratio > 1.25 {
        warnings += 1;
        println!(
            "[WARN] CPU Saturation : 1m load ({:.2}) exceeds {} logical cores ({:.0}%)",
            snap.cpu.load_avg[0],
            snap.cpu.core_count,
            load_ratio * 100.0
        );
    }

    // 2. Memory & Swap Pressure
    let ram_pct = if snap.ram.total_bytes > 0 {
        snap.ram.used_bytes as f64 / snap.ram.total_bytes as f64 * 100.0
    } else {
        0.0
    };
    let (ram_tag, ram_msg) = match snap.ram.pressure {
        MemoryPressure::Critical => {
            criticals += 1;
            ("[CRIT]", "Kernel VM pressure CRITICAL")
        }
        MemoryPressure::Warn => {
            warnings += 1;
            ("[WARN]", "Kernel VM pressure elevated")
        }
        MemoryPressure::Normal if snap.ram.pageouts_per_sec >= 5.0 => {
            warnings += 1;
            ("[WARN]", "Active swapping detected (PageOut/s >= 5)")
        }
        MemoryPressure::Normal => ("[OK]  ", "Memory pressure healthy"),
    };
    println!(
        "{} Memory & Swap  : {} | {}/{} ({:.0}%) | Swap {} | PageOut {:.1}/s | Decomp {:.1}/s",
        ram_tag,
        ram_msg,
        format_gib(snap.ram.used_bytes),
        format_gib(snap.ram.total_bytes),
        ram_pct,
        format_gib(snap.ram.swap_used_bytes),
        snap.ram.pageouts_per_sec,
        snap.ram.decompressions_per_sec
    );

    // 3. Storage & Mounted Volumes
    if let Some(h) = snap.disk.ssd_health_pct {
        let tag = if h < 20 {
            criticals += 1;
            "[CRIT]"
        } else if h < 50 {
            warnings += 1;
            "[WARN]"
        } else {
            "[OK]  "
        };
        println!(
            "{} NVMe SMART     : Health {}% | TBW {} | SSD Temp {} | Status {}",
            tag,
            h,
            snap.disk
                .ssd_tbw_tb
                .map(|v| format!("{:.2} TB", v))
                .unwrap_or_else(|| "N/A".to_string()),
            snap.disk
                .ssd_temp_c
                .map(|t| format!("{:.1}°C", t))
                .unwrap_or_else(|| "N/A".to_string()),
            snap.disk.smart_status.as_deref().unwrap_or("Verified")
        );
    }
    for v in &snap.disk.volumes {
        let pct = if v.total_bytes > 0 {
            v.used_bytes as f64 / v.total_bytes as f64 * 100.0
        } else {
            0.0
        };
        let tag = if pct >= 95.0 {
            criticals += 1;
            "[CRIT]"
        } else if pct >= 85.0 {
            warnings += 1;
            "[WARN]"
        } else {
            "[OK]  "
        };
        println!(
            "{} Volume         : {} [{}] | {} / {} ({:.0}% used, {})",
            tag,
            v.name,
            if v.is_internal { "INT" } else { "EXT" },
            format_gb_decimal(v.used_bytes),
            format_gb_decimal(v.total_bytes),
            pct,
            v.fs_type
        );
    }

    // 4. Listening Ports & LAN Exposure Audit
    let lan_ports: Vec<&state::ListeningPort> = snap
        .listening_ports
        .iter()
        .filter(|lp| lp.bind_addr == "0.0.0.0" || lp.bind_addr == "::" || lp.bind_addr == "*")
        .collect();
    if lan_ports.is_empty() {
        println!(
            "[OK]   Network Ports  : {} listening TCP port(s), all bound locally (no 0.0.0.0 / :: exposure)",
            snap.listening_ports.len()
        );
    } else {
        let preview: Vec<String> = lan_ports
            .iter()
            .take(6)
            .map(|lp| format!(":{} ({}, PID {})", lp.port, lp.process_name, lp.pid))
            .collect();
        println!(
            "[INFO] Network Ports  : {} total listening, {} LAN-exposed (0.0.0.0/::): {}",
            snap.listening_ports.len(),
            lan_ports.len(),
            preview.join(", ")
        );
    }

    // 5. Resource Hotspots (read-only diagnostics; user decides all actions)
    println!("\nHotspots (read-only; use `vitals inspect <PID>` or `vitals free <PID>` to act):");
    let mut by_ram = snap.top_processes.clone();
    by_ram.sort_by(|a, b| b.phys_footprint.cmp(&a.phys_footprint));
    print!("  Top RAM : ");
    let ram_top: Vec<String> = by_ram
        .iter()
        .take(3)
        .map(|p| format!("{} (PID {}, {})", p.name, p.pid, format_gib(p.phys_footprint)))
        .collect();
    println!("{}", if ram_top.is_empty() { "-".to_string() } else { ram_top.join(" | ") });

    let mut by_cpu = snap.top_processes.clone();
    by_cpu.sort_by(|a, b| {
        b.cpu_pct
            .partial_cmp(&a.cpu_pct)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    print!("  Top CPU : ");
    let cpu_top: Vec<String> = by_cpu
        .iter()
        .take(3)
        .map(|p| format!("{} (PID {}, {:.1}%)", p.name, p.pid, p.cpu_pct))
        .collect();
    println!("{}", if cpu_top.is_empty() { "-".to_string() } else { cpu_top.join(" | ") });

    let mut by_io = snap.top_processes.clone();
    by_io.sort_by(|a, b| {
        (b.disk_read_bps + b.disk_write_bps)
            .partial_cmp(&(a.disk_read_bps + a.disk_write_bps))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let io_top: Vec<String> = by_io
        .iter()
        .take(3)
        .filter(|p| p.disk_read_bps + p.disk_write_bps >= 1024.0)
        .map(|p| {
            format!(
                "{} (PID {}, {}/s)",
                p.name,
                p.pid,
                format_rate_short(p.disk_read_bps + p.disk_write_bps)
            )
        })
        .collect();
    println!(
        "  Top I/O : {}",
        if io_top.is_empty() {
            "Idle (<1 KB/s)".to_string()
        } else {
            io_top.join(" | ")
        }
    );

    println!(
        "\nAudit Result: {} critical, {} warning(s).",
        criticals, warnings
    );
}

pub(super) fn cmd_config(init: bool, force: bool, cfg: &AppConfig) {
    let path_str = AppConfig::config_path()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "~/.config/vitals/config.toml".to_string());

    if init {
        if let Some(p) = AppConfig::config_path() {
            if p.exists() && !force {
                println!(
                    "Config already exists at {} (use `vitals config --init --force` to overwrite).",
                    p.display()
                );
                return;
            }
        }
        match cfg.save() {
            Ok(p) => println!("Wrote configuration to {}", p.display()),
            Err(e) => {
                eprintln!("Failed to write config: {}", e);
                std::process::exit(1);
            }
        }
        return;
    }

    let exists = AppConfig::config_path().map(|p| p.exists()).unwrap_or(false);
    println!(
        "# Path: {} ({})",
        path_str,
        if exists { "loaded" } else { "using defaults; run `vitals config --init` to create" }
    );
    print!("{}", cfg.to_toml_string());
}

pub(super) fn cmd_completions(shell: ShellKind) {
    match shell {
        ShellKind::Zsh => print!(
            r#"#compdef vitals
_vitals() {{
    local -a commands
    commands=(
        'top:Launch interactive terminal dashboard'
        'info:Show OS, kernel, architecture, host & hardware overview'
        'gpu:Apple Silicon GPU pipeline & topology telemetry'
        'ports:List current-user listening TCP ports'
        'ps:List processes by physical footprint, CPU, I/O, or RAM growth'
        'inspect:Inspect PID threads, FDs, Disk I/O, cwd, exe & cmdline'
        'free:Explicitly terminate user-specified PIDs'
        'freeze:Freeze (SIGSTOP) a PID to reclaim cold RAM'
        'resume:Resume (SIGCONT) a PID or --all frozen processes'
        'record:Record time-series telemetry (CSV/JSONL) with P95 summary'
        'doctor:Run SRE system health & LAN port audit'
        'config:Inspect or initialize ~/.config/vitals/config.toml'
        'completions:Generate shell completion script'
        'guide:Print complete parameter glossary'
    )
    _arguments \
        '--once[Print one-shot system summary]' \
        '--json[Output full snapshot as JSON]' \
        '--status-bar[Output single-line status bar summary]' \
        '(-i --interval)'{{-i,--interval}}'[Refresh interval in ms]:ms:' \
        '--theme[Color theme]:theme:(glass dark tokyo nord)' \
        '--lang[UI language]:lang:(zh en)' \
        '(-c --compact)'{{-c,--compact}}'[Start in compact HUD mode]' \
        '--alert-ram[RAM threshold in GB]:gb:' \
        '--alert-temp[CPU temp threshold in C]:c:' \
        '1:command:->cmds' \
        '*::arg:->args'
    case $state in
        cmds) _describe -t commands 'vitals command' commands ;;
    esac
}}
compdef _vitals vitals
"#
        ),
        ShellKind::Bash => print!(
            r#"_vitals_completions() {{
    local cur prev cmds
    COMPREPLY=()
    cur="${{COMP_WORDS[COMP_CWORD]}}"
    prev="${{COMP_WORDS[COMP_CWORD-1]}}"
    cmds="top info gpu ports ps inspect free freeze resume record doctor config completions guide"
    if [[ ${{COMP_CWORD}} -eq 1 ]]; then
        COMPREPLY=( $(compgen -W "$cmds --once --json --status-bar --interval --theme --lang --compact --alert-ram --alert-temp --help --version" -- "$cur") )
        return 0
    fi
    case "$prev" in
        --theme) COMPREPLY=( $(compgen -W "glass dark tokyo nord" -- "$cur") ) ;;
        --lang) COMPREPLY=( $(compgen -W "zh en" -- "$cur") ) ;;
        --sort) COMPREPLY=( $(compgen -W "mem cpu io growth" -- "$cur") ) ;;
        --format) COMPREPLY=( $(compgen -W "csv jsonl" -- "$cur") ) ;;
        completions) COMPREPLY=( $(compgen -W "zsh bash fish" -- "$cur") ) ;;
    esac
}}
complete -F _vitals_completions vitals
"#
        ),
        ShellKind::Fish => print!(
            r#"complete -c vitals -f
complete -c vitals -n "__fish_use_subcommand" -a top -d "Launch interactive terminal dashboard"
complete -c vitals -n "__fish_use_subcommand" -a info -d "Show OS, kernel, arch & hardware overview"
complete -c vitals -n "__fish_use_subcommand" -a gpu -d "Apple Silicon GPU telemetry"
complete -c vitals -n "__fish_use_subcommand" -a ports -d "List listening TCP ports"
complete -c vitals -n "__fish_use_subcommand" -a ps -d "List processes by RAM/CPU/IO/Growth"
complete -c vitals -n "__fish_use_subcommand" -a inspect -d "Deep inspect PID (threads, FDs, I/O, cmd)"
complete -c vitals -n "__fish_use_subcommand" -a free -d "Terminate user-specified PID(s)"
complete -c vitals -n "__fish_use_subcommand" -a freeze -d "Freeze PID with SIGSTOP"
complete -c vitals -n "__fish_use_subcommand" -a resume -d "Resume frozen PID(s)"
complete -c vitals -n "__fish_use_subcommand" -a record -d "Record CSV/JSONL telemetry with P95 summary"
complete -c vitals -n "__fish_use_subcommand" -a doctor -d "Run SRE health & security audit"
complete -c vitals -n "__fish_use_subcommand" -a config -d "Inspect or init config.toml"
complete -c vitals -n "__fish_use_subcommand" -a completions -d "Print shell completions"
complete -c vitals -n "__fish_use_subcommand" -a guide -d "Print parameter glossary"
complete -c vitals -n "__fish_seen_subcommand_from ps" -l sort -xa "mem cpu io growth"
complete -c vitals -n "__fish_seen_subcommand_from record" -l format -xa "csv jsonl"
complete -c vitals -n "__fish_seen_subcommand_from completions" -xa "zsh bash fish"
"#
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_record_stats_percentiles() {
        let mut s = SeriesStats::default();
        for i in 1..=100 {
            s.push(i as f64);
        }
        let (min, avg, p95, max) = s.summary().unwrap();
        assert_eq!(min, 1.0);
        assert_eq!(max, 100.0);
        assert!((avg - 50.5).abs() < 1e-6);
        assert_eq!(p95, 96.0);
    }
}
