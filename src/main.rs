mod collectors;
mod state;
mod ui;

use clap::{Parser, Subcommand, ValueEnum};
use collectors::SystemCollector;
use state::{
    format_gb_decimal, format_gib, format_gib_short, format_minutes, format_ports_compact,
    format_rate, format_rate_short, format_uptime, SystemSnapshot,
};
use std::time::Duration;
use ui::theme::ThemeKind;
use ui::{evaluate_alert, send_macos_notification, TuiOptions};

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliTheme {
    Glass,
    Dark,
    Tokyo,
    Nord,
}

impl From<CliTheme> for ThemeKind {
    fn from(value: CliTheme) -> Self {
        match value {
            CliTheme::Glass => ThemeKind::Glass,
            CliTheme::Dark => ThemeKind::MacDark,
            CliTheme::Tokyo => ThemeKind::TokyoNight,
            CliTheme::Nord => ThemeKind::Nord,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum PsSort {
    Mem,
    Cpu,
}

#[derive(Parser, Debug)]
#[command(
    name = "ramgc",
    version,
    about = "Lightweight macOS terminal system monitor & developer RAM garbage manager"
)]
struct Cli {
    /// Print a one-shot hardware, battery, SSD, ports & RAM summary and exit
    #[arg(long)]
    once: bool,

    /// Output full telemetry snapshot as JSON and exit
    #[arg(long)]
    json: bool,

    /// Output ultra-compact single-line summary for tmux / SketchyBar / Starship
    #[arg(long)]
    status_bar: bool,

    /// Refresh interval in milliseconds for TUI mode (default: 1000)
    #[arg(short, long, default_value_t = 1000)]
    interval: u64,

    /// Initial color theme for TUI mode
    #[arg(long, value_enum, default_value_t = CliTheme::Glass)]
    theme: CliTheme,

    /// Start TUI directly in compact single-column HUD mode
    #[arg(short, long)]
    compact: bool,

    /// Trigger visual alert + macOS notification when used RAM reaches this many GB
    #[arg(long, value_name = "GB")]
    alert_ram: Option<f64>,

    /// Trigger visual alert + macOS notification when CPU temperature reaches this °C
    #[arg(long, value_name = "C")]
    alert_temp: Option<f32>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Launch the interactive 2x3 terminal dashboard (default)
    Top,

    /// Show detailed Apple Silicon GPU pipeline, unified memory, mGPU topology & parameter guide
    Gpu {
        /// Output GPU telemetry as JSON
        #[arg(long)]
        json: bool,
    },

    /// List all listening TCP ports owned by the current user (native libproc, no lsof)
    Ports {
        /// Output listening ports as JSON
        #[arg(long)]
        json: bool,
    },

    /// List current-user processes by real physical footprint (ri_phys_footprint)
    Ps {
        /// Show only developer-related processes
        #[arg(long)]
        dev: bool,

        /// Show only orphan developer processes (PPID == 1)
        #[arg(long)]
        orphans: bool,

        /// Minimum physical memory footprint in MB
        #[arg(long, default_value_t = 0)]
        min_mb: u64,

        /// Sort order
        #[arg(long, value_enum, default_value_t = PsSort::Mem)]
        sort: PsSort,

        /// Maximum rows to display
        #[arg(short, long, default_value_t = 25)]
        limit: usize,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Explicitly free RAM by terminating user-specified PID(s) (never auto-selects processes)
    Free {
        /// One or more PIDs chosen explicitly by the user
        #[arg(required = true)]
        pids: Vec<i32>,

        /// Use SIGKILL instead of graceful SIGTERM
        #[arg(long)]
        force: bool,
    },

    /// Freeze (SIGSTOP) a process so macOS can compress/reclaim its cold RAM pages
    Freeze {
        /// PID of the target process
        pid: i32,
    },

    /// Resume (SIGCONT) a frozen process or all stopped current-user processes
    Resume {
        /// PID of the target process (omit when using --all)
        pid: Option<i32>,

        /// Resume every stopped (SSTOP) current-user process
        #[arg(long)]
        all: bool,
    },

    /// Print complete English parameter annotations for all metrics (CPU, GPU, RAM, Disk, Fan, Net)
    Guide,
}

fn main() {
    let cli = Cli::parse();

    if let Some(ref cmd) = cli.command {
        match cmd {
            Commands::Top => run_tui_from_cli(&cli),
            Commands::Gpu { json } => cmd_gpu(*json),
            Commands::Ports { json } => cmd_ports(*json),
            Commands::Ps {
                dev,
                orphans,
                min_mb,
                sort,
                limit,
                json,
            } => cmd_ps(*dev, *orphans, *min_mb, *sort, *limit, *json),
            Commands::Free { pids, force } => cmd_free(pids, *force),
            Commands::Freeze { pid } => cmd_freeze(*pid),
            Commands::Resume { pid, all } => cmd_resume(*pid, *all),
            Commands::Guide => cmd_guide(),
        }
        return;
    }

    if cli.json || cli.once || cli.status_bar {
        let mut collector = SystemCollector::new();
        // Wait 250ms so CPU / Disk IO / Network / VM paging deltas are real
        std::thread::sleep(Duration::from_millis(250));
        let need_procs = cli.json || cli.once;
        let snap = collector.sample(need_procs);

        if let Some(alert) = evaluate_alert(&snap, cli.alert_ram, cli.alert_temp) {
            eprintln!("ALERT: {}", alert);
            send_macos_notification("ramgc Alert", &alert);
            std::thread::sleep(Duration::from_millis(80));
        }

        if cli.json {
            match serde_json::to_string_pretty(&snap) {
                Ok(s) => println!("{}", s),
                Err(e) => {
                    eprintln!("Failed to serialize JSON: {}", e);
                    std::process::exit(1);
                }
            }
        } else if cli.status_bar {
            print_status_bar(&snap);
        } else {
            print_once(&snap);
        }
        return;
    }

    run_tui_from_cli(&cli);
}

fn run_tui_from_cli(cli: &Cli) {
    let opts = TuiOptions {
        interval_ms: cli.interval,
        theme: cli.theme.into(),
        compact: cli.compact,
        alert_ram_gb: cli.alert_ram,
        alert_temp_c: cli.alert_temp,
    };
    if let Err(e) = ui::run_tui(opts) {
        eprintln!("TUI error: {}", e);
        std::process::exit(1);
    }
}

fn cmd_guide() {
    println!("=== ramgc · Complete Parameter Guide (English) ===");
    println!("\n[CPU & System]");
    println!("  User / Sys / Idle  : App code % / XNU kernel syscall % / unused CPU % (host_processor_info)");
    println!("  P / E Cores        : Performance cores (heavy bursts) vs Efficiency cores (low-power background)");
    println!("  Load Avg (1/5/15m) : Average runnable tasks over 1, 5, 15 min (above core count = saturation)");
    println!("  Uptime             : Elapsed time since last macOS boot (kern.boottime)");
    println!("  CPU Temp           : Average SoC die thermal sensor temperature via IOHID/SMC");

    println!("\n[GPU (Apple Silicon Metal / IOAccelerator)]");
    println!("  Device %           : Overall GPU busy ratio across all hardware execution pipelines");
    println!("  Renderer %         : Fragment shaders & Metal Compute workload (AI/LLM inference, video)");
    println!("  Tiler %            : Vertex/geometry transform & Tile-Based Deferred Rendering (TBDR) binning");
    println!("  mGPU & Core Mask   : Homogeneous SIMD core clusters (Apple GPUs have no P/E core split)");
    println!("  GPU Mem (In-Use/Alloc): Active GPU memory vs driver allocated unified memory pool");
    println!("  PB Size            : Tiler Parameter Buffer size for geometry data");
    println!("  SplitScene         : Count of scenes split due to PB overflow (0 is optimal)");
    println!("  Recovery           : Count of GPU hang/reset recoveries (healthy should remain 0)");
    println!("  Last Submit        : Most recent PID submitting GPU command buffers");

    println!("\n[RAM & Process Governance]");
    println!("  Used / Total       : App + Wired + Compressed memory vs installed physical RAM");
    println!("  App Memory         : Private application pages (internal - purgeable)");
    println!("  Wired Memory       : Non-swappable memory locked by macOS kernel & drivers");
    println!("  Compressed Memory  : Inactive pages compressed in RAM to avoid disk swap");
    println!("  Swap & PageOut/s   : Disk swap usage & page-out rate (PO/s > 0 signals active swapping)");
    println!("  Decomp/s           : Pages decompressed per second (high spikes indicate memory pressure)");
    println!("  Pressure           : Kernel VM pressure level (Normal / Warn / Critical)");
    println!("  Footprint (RAM)    : True per-process physical footprint (ri_phys_footprint)");
    println!("  Tags               : [SYS] protected · [DEV] dev runtime · [ORPHAN] PPID=1 dev · [FROZEN] SIGSTOP");

    println!("\n[Disk & SMART]");
    println!("  U / T              : Used / Total capacity on APFS Data volume (/System/Volumes/Data)");
    println!("  R / W              : Live block storage read/write throughput (IOBlockStorageDriver)");
    println!("  SSD Temp           : NAND flash thermal sensor reading (IOHID / NVMe SMART)");
    println!("  Health / TBW       : Remaining NVMe endurance % & cumulative Terabytes Written");

    println!("\n[Fan, Battery & Network]");
    println!("  Fan RPM            : Real-time AppleSMC fan speed (displays 'No fan' on fanless Macs)");
    println!("  Battery & Power(W) : Charge %, system load wattage, adapter W, battery health %, cycle count");
    println!("  ↓ / ↑ & RX / TX    : Live active en* download/upload rates & cumulative bytes since boot");
    println!("  Listening Ports    : Active TCP LISTEN sockets via native libproc (127.0.0.1=local, 0.0.0.0=LAN)");
}

fn cmd_gpu(as_json: bool) {
    let mut collector = SystemCollector::new();
    std::thread::sleep(Duration::from_millis(150));
    let snap = collector.sample(true);
    let g = &snap.gpu;

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(g).unwrap_or_else(|_| "{}".to_string())
        );
        return;
    }

    let arch = match (&g.metal_plugin, g.gpu_gen) {
        (Some(p), Some(gen)) => format!("{} (Gen {})", p, gen),
        (Some(p), None) => p.clone(),
        (None, Some(gen)) => format!("Apple GPU Gen {}", gen),
        (None, None) => "Apple GPU".to_string(),
    };
    let cores = match (g.core_count, g.mgpu_count, g.die_core_slots, g.gp_count) {
        (Some(c), Some(m), Some(s), Some(gp)) => {
            format!("{} active cores ({} mGPU / {} die slots · {} GP)", c, m, s, gp)
        }
        (Some(c), _, _, _) => format!("{} cores", c),
        _ => "Unknown".to_string(),
    };
    let temp = g
        .temp_c
        .map(|t| format!("{:.1}°C", t))
        .unwrap_or_else(|| "N/A".to_string());
    let submit = match g.last_submit_pid {
        Some(pid) => {
            if let Some(p) = snap.top_processes.iter().find(|p| p.pid == pid) {
                format!("{} (PID {})", p.name, pid)
            } else {
                format!("PID {}", pid)
            }
        }
        None => "-".to_string(),
    };

    println!(
        "=== ramgc GPU Telemetry (Up {} | Load {:.2} {:.2} {:.2}) ===",
        format_uptime(snap.cpu.uptime_secs),
        snap.cpu.load_avg[0],
        snap.cpu.load_avg[1],
        snap.cpu.load_avg[2]
    );
    println!("Chip      : {} · {}", g.chip_name, arch);
    println!("Topology  : {} (Homogeneous SIMD, no P/E split)", cores);
    if !g.core_masks.is_empty() {
        let slots_per_mgpu = g
            .die_core_slots
            .map(|s| (s as usize / g.core_masks.len().max(1)).max(1))
            .unwrap_or(10)
            .min(32);
        for (i, &mask) in g.core_masks.iter().enumerate() {
            let mut bits = String::new();
            let mut active = 0usize;
            for bit in 0..slots_per_mgpu {
                if ((mask >> bit) & 1) != 0 {
                    active += 1;
                    bits.push_str("■ ");
                } else {
                    bits.push_str("□ ");
                }
            }
            println!(
                "  mGPU {:<2} : {}({}/{} active, mask 0x{:X})",
                i, bits, active, slots_per_mgpu, mask
            );
        }
    }
    println!(
        "Pipelines : Device {:.0}% | Renderer {:.0}% | Tiler {:.0}% | Temp {}",
        g.device_pct, g.render_pct, g.tiler_pct, temp
    );
    println!(
        "GPU Mem   : In-Use {} / Alloc {} | PB {} | TiledScene {}",
        format_gib(g.in_use_mem_bytes),
        format_gib(g.alloc_mem_bytes),
        format_gib(g.pb_size_bytes),
        format_gib(g.tiled_scene_bytes)
    );
    println!(
        "Health    : SplitScene {} | Recovery {} | Last Submit: {}",
        g.split_scene_count, g.recovery_count, submit
    );
    println!("\nKey Parameters Guide:");
    println!("  Device    - Overall GPU busy ratio across all hardware units");
    println!("  Renderer  - Fragment shader & Metal Compute (AI/LLM/Video) execution pipeline");
    println!("  Tiler     - Vertex/Geometry transform & Tile-Based Deferred Rendering (TBDR) binning");
    println!("  GPU Mem   - In-Use active GPU memory vs driver Allocated unified memory pool");
    println!("  PB/Split  - Tiler Parameter Buffer; SplitScene > 0 means complex scene overflowed PB");
    println!("  Recovery  - GPU hang/reset counter (healthy should remain 0)");
}

fn cmd_ports(as_json: bool) {
    let mut collector = SystemCollector::new();
    let (_, ports) = collector.ram.sample_processes_and_ports();

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&ports).unwrap_or_else(|_| "[]".to_string())
        );
        return;
    }

    if ports.is_empty() {
        println!("No listening TCP ports found for current user.");
        return;
    }

    println!(
        "{:<8}  {:<18}  {:>6}  {:<26}  {:>8}  {}",
        "PORT", "BIND", "PID", "PROCESS", "RAM", "TAG"
    );
    for lp in ports {
        let tag = if lp.is_protected {
            "[SYS]"
        } else if lp.is_dev {
            "[DEV]"
        } else {
            ""
        };
        let pname: String = lp.process_name.chars().take(26).collect();
        println!(
            ":{:<7}  {:<18}  {:>6}  {:<26}  {:>8}  {}",
            lp.port,
            lp.bind_addr,
            lp.pid,
            pname,
            format_gib(lp.phys_footprint),
            tag
        );
    }
}

fn cmd_ps(
    dev_only: bool,
    orphans_only: bool,
    min_mb: u64,
    sort: PsSort,
    limit: usize,
    as_json: bool,
) {
    let mut collector = SystemCollector::new();
    let _ = collector.ram.sample_processes_and_ports();
    std::thread::sleep(Duration::from_millis(200));
    let (mut procs, _) = collector.ram.sample_processes_and_ports();

    let min_bytes = min_mb * 1024 * 1024;
    procs.retain(|p| {
        p.phys_footprint >= min_bytes
            && (!dev_only || p.is_dev)
            && (!orphans_only || p.is_orphan)
    });

    match sort {
        PsSort::Mem => procs.sort_by(|a, b| b.phys_footprint.cmp(&a.phys_footprint)),
        PsSort::Cpu => procs.sort_by(|a, b| {
            b.cpu_pct
                .partial_cmp(&a.cpu_pct)
                .unwrap_or(std::cmp::Ordering::Equal)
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

    println!(
        "{:>6}  {:<24}  {:<14}  {:>8}  {:>6}  {}",
        "PID", "PROCESS", "PORTS", "RAM", "CPU%", "TAGS"
    );
    for p in procs {
        let mut tags = Vec::new();
        if p.is_protected {
            tags.push("SYS");
        }
        if p.is_frozen {
            tags.push("FROZEN");
        }
        if p.is_orphan {
            tags.push("ORPHAN");
        } else if p.is_dev {
            tags.push("DEV");
        }
        let tag_s = if tags.is_empty() {
            String::new()
        } else {
            format!("[{}]", tags.join(","))
        };
        let name: String = p.name.chars().take(24).collect();
        let ports = format_ports_compact(&p.ports);
        println!(
            "{:>6}  {:<24}  {:<14}  {:>8}  {:>5.1}%  {}",
            p.pid,
            name,
            ports,
            format_gib(p.phys_footprint),
            p.cpu_pct,
            tag_s
        );
    }
}

fn cmd_free(pids: &[i32], force: bool) {
    let mut collector = SystemCollector::new();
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

fn cmd_freeze(pid: i32) {
    let mut collector = SystemCollector::new();
    match collector.ram.send_signal(pid, libc::SIGSTOP) {
        Ok(()) => println!("Frozen PID {} (SIGSTOP). Run `ramgc resume {}` to restore.", pid, pid),
        Err(e) => {
            eprintln!("Failed to freeze PID {}: {}", pid, e);
            std::process::exit(1);
        }
    }
}

fn cmd_resume(pid: Option<i32>, all: bool) {
    let mut collector = SystemCollector::new();
    if all {
        let n = collector.ram.resume_all_frozen();
        println!("Resumed {} stopped process(es) (SIGCONT).", n);
        return;
    }
    let Some(target) = pid else {
        eprintln!("Usage: ramgc resume <PID>  or  ramgc resume --all");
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

fn print_status_bar(snap: &SystemSnapshot) {
    let cpu_total = snap.cpu.user_pct + snap.cpu.system_pct;
    let temp = snap
        .cpu
        .temp_c
        .map(|t| format!(" {:.0}°C", t))
        .unwrap_or_default();
    let bat = snap
        .battery
        .as_ref()
        .map(|b| {
            let w = b
                .power_watts
                .map(|v| format!(" {:.1}W", v))
                .unwrap_or_default();
            format!(" | BAT {:.0}%{}", b.charge_pct, w)
        })
        .unwrap_or_default();
    println!(
        "CPU {:.0}%{} | GPU {:.0}% | RAM {}/{}{} | ↓{} ↑{}",
        cpu_total,
        temp,
        snap.gpu.device_pct,
        format_gib_short(snap.ram.used_bytes),
        format_gib_short(snap.ram.total_bytes),
        bat,
        format_rate_short(snap.net.down_bytes_per_sec),
        format_rate_short(snap.net.up_bytes_per_sec)
    );
}

fn print_once(snap: &SystemSnapshot) {
    let temp = snap
        .cpu
        .temp_c
        .map(|t| format!("{:.1}°C", t))
        .unwrap_or_else(|| "N/A".to_string());
    let pe = match (snap.cpu.p_core_count, snap.cpu.e_core_count) {
        (Some(p), Some(e)) => format!("{} cores: {}P+{}E", snap.cpu.core_count, p, e),
        _ => format!("{} cores", snap.cpu.core_count),
    };
    let gpu_cores = snap
        .gpu
        .core_count
        .map(|c| format!("{} Core", c))
        .unwrap_or_else(|| "Apple GPU".to_string());

    println!(
        "=== ramgc macOS System Monitor (Up {} | Load {:.2} {:.2} {:.2}) ===",
        format_uptime(snap.cpu.uptime_secs),
        snap.cpu.load_avg[0],
        snap.cpu.load_avg[1],
        snap.cpu.load_avg[2]
    );
    println!(
        "CPU  : {} ({}) | Temp: {} | User {:.0}% | Sys {:.0}% | Idle {:.0}%",
        snap.cpu.chip_name,
        pe,
        temp,
        snap.cpu.user_pct,
        snap.cpu.system_pct,
        snap.cpu.idle_pct
    );
    let gpu_temp = snap
        .gpu
        .temp_c
        .map(|t| format!(" | Temp {:.1}°C", t))
        .unwrap_or_default();
    let gpu_mem = if snap.gpu.alloc_mem_bytes > 0 {
        format!(
            " | Mem {}/{}",
            format_gib_short(snap.gpu.in_use_mem_bytes),
            format_gib_short(snap.gpu.alloc_mem_bytes)
        )
    } else {
        String::new()
    };
    println!(
        "GPU  : {} ({}) | Device {:.0}% | Render {:.0}% | Tiler {:.0}%{}{}",
        snap.gpu.chip_name,
        gpu_cores,
        snap.gpu.device_pct,
        snap.gpu.render_pct,
        snap.gpu.tiler_pct,
        gpu_mem,
        gpu_temp
    );

    let mut ssd_extra = String::new();
    if let Some(t) = snap.disk.ssd_temp_c {
        ssd_extra.push_str(&format!(" | SSD {:.1}°C", t));
    }
    if let Some(h) = snap.disk.ssd_health_pct {
        ssd_extra.push_str(&format!(" | Health {}%", h));
    }
    if let Some(tbw) = snap.disk.ssd_tbw_tb {
        ssd_extra.push_str(&format!(" | TBW {:.2} TB", tbw));
    }
    if let Some(s) = &snap.disk.smart_status {
        ssd_extra.push_str(&format!(" | SMART {}", s));
    }
    println!(
        "DISK : {} | U: {} / T: {} | R: {}  W: {}{}",
        snap.disk.volume_name,
        format_gb_decimal(snap.disk.used_bytes),
        format_gb_decimal(snap.disk.total_bytes),
        format_rate(snap.disk.read_bytes_per_sec),
        format_rate(snap.disk.write_bytes_per_sec),
        ssd_extra
    );
    println!(
        "RAM  : U: {} / T: {} | App {} | Wired {} | Comp {} | Swap {} | PO {:.0}/s | Pressure: {}",
        format_gib(snap.ram.used_bytes),
        format_gib(snap.ram.total_bytes),
        format_gib(snap.ram.app_bytes),
        format_gib(snap.ram.wired_bytes),
        format_gib(snap.ram.compressed_bytes),
        format_gib(snap.ram.swap_used_bytes),
        snap.ram.pageouts_per_sec,
        snap.ram.pressure.as_str()
    );

    if let Some(bat) = &snap.battery {
        let state = if bat.fully_charged {
            "Full"
        } else if bat.is_charging {
            "Charging"
        } else if bat.external_connected {
            "AC"
        } else {
            "Battery"
        };
        let w = bat
            .power_watts
            .map(|v| format!(" | {:.1}W", v))
            .unwrap_or_default();
        let health = bat
            .health_pct
            .map(|h| format!(" | Health {:.0}%", h))
            .unwrap_or_default();
        let cyc = bat
            .cycle_count
            .map(|c| format!(" ({} cycles)", c))
            .unwrap_or_default();
        let rem = bat
            .time_remaining_mins
            .map(|m| format!(" | Rem {}", format_minutes(m)))
            .unwrap_or_default();
        println!(
            "PWR  : {:.0}% ({}){}{}{}{}",
            bat.charge_pct, state, w, health, cyc, rem
        );
    }

    if snap.fan.fans.is_empty() {
        println!("FAN  : No fan");
    } else {
        let fans: Vec<String> = snap
            .fan
            .fans
            .iter()
            .map(|f| format!("Fan{}: {:.0} RPM", f.index + 1, f.rpm))
            .collect();
        println!("FAN  : {}", fans.join(" | "));
    }
    println!(
        "NET  : {} ({}) | ↓ {}  ↑ {} | Listening ports: {}",
        snap.net.local_ip,
        snap.net.primary_iface,
        format_rate(snap.net.down_bytes_per_sec),
        format_rate(snap.net.up_bytes_per_sec),
        snap.listening_ports.len()
    );

    println!("\nTop RAM Consumers (ri_phys_footprint):");
    for p in snap.top_processes.iter().take(8) {
        let mut tags = Vec::new();
        if p.is_protected {
            tags.push("SYS");
        }
        if p.is_orphan {
            tags.push("ORPHAN");
        } else if p.is_dev {
            tags.push("DEV");
        }
        if p.is_frozen {
            tags.push("FROZEN");
        }
        let tag_s = if tags.is_empty() {
            String::new()
        } else {
            format!(" [{}]", tags.join(","))
        };
        let ports = format_ports_compact(&p.ports);
        let port_col = if ports.is_empty() {
            String::new()
        } else {
            format!(" {}", ports)
        };
        println!(
            "  {:>6}  {:<24}  {:>8}  CPU {:>5.1}%{}{}",
            p.pid,
            p.name.chars().take(24).collect::<String>(),
            format_gib(p.phys_footprint),
            p.cpu_pct,
            port_col,
            tag_s
        );
    }
}
