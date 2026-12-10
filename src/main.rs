mod collectors;
mod config;
mod state;
mod ui;

use clap::{Parser, Subcommand, ValueEnum};
use collectors::SystemCollector;
use config::AppConfig;
use state::{
    format_gb_decimal, format_gib, format_gib_short, format_minutes, format_ports_compact,
    format_rate, format_rate_short, format_signed_bytes_short, format_uptime, MemoryPressure,
    SystemSnapshot, ThermalState,
};
use std::io::Write;
use std::time::{Duration, Instant};
use ui::i18n::Lang;
use ui::theme::ThemeKind;
use ui::{evaluate_alert, send_macos_notification, TuiOptions};

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliLang {
    Zh,
    En,
}

impl From<CliLang> for Lang {
    fn from(value: CliLang) -> Self {
        match value {
            CliLang::Zh => Lang::Zh,
            CliLang::En => Lang::En,
        }
    }
}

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
    Io,
    Growth,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum RecordFormat {
    Csv,
    Jsonl,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ShellKind {
    Zsh,
    Bash,
    Fish,
}

#[derive(Parser, Debug)]
#[command(
    name = "vitals",
    version,
    about = "Lightweight macOS & Linux terminal system monitor & developer RAM manager"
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

    /// Refresh interval in milliseconds for TUI mode (default from config or 1000)
    #[arg(short, long)]
    interval: Option<u64>,

    /// Initial color theme for TUI mode (overrides ~/.config/vitals/config.toml)
    #[arg(long, value_enum)]
    theme: Option<CliTheme>,

    /// UI display language: zh or en (overrides ~/.config/vitals/config.toml)
    #[arg(long, value_enum)]
    lang: Option<CliLang>,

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

    /// Show OS version, kernel, architecture, host, hardware & session environment info
    Info {
        /// Output OS & system info as JSON
        #[arg(long)]
        json: bool,
    },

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

        /// Show only AI / local LLM inference processes (Ollama, LM Studio, llama.cpp, MLX)
        #[arg(long)]
        ai: bool,

        /// Show only VM / container processes (Docker, OrbStack, Colima, QEMU)
        #[arg(long)]
        vm: bool,

        /// Show only orphan developer/AI/VM processes (PPID == 1)
        #[arg(long)]
        orphans: bool,

        /// Aggregate processes by macOS application family (e.g. Chrome + Helpers)
        #[arg(short, long)]
        group: bool,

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

    /// Inspect full command line, working directory (cwd), executable path & uptime for a PID
    Inspect {
        /// Target PID to inspect
        pid: i32,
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

    /// Record time-series telemetry (CSV or JSONL) and compute Min/Avg/P95/Max summary
    Record {
        /// Total recording duration in seconds (default: 30)
        #[arg(short, long, default_value_t = 30)]
        duration: u64,

        /// Sampling interval in milliseconds (default: 1000, min: 250)
        #[arg(short, long, default_value_t = 1000)]
        interval: u64,

        /// Output record format: csv or jsonl
        #[arg(short, long, value_enum, default_value_t = RecordFormat::Csv)]
        format: RecordFormat,

        /// Write records to file instead of stdout
        #[arg(short, long, value_name = "FILE")]
        output: Option<String>,
    },

    /// Run a fast SRE system health & security audit (thermals, RAM pressure, disks, hotspots, LAN ports)
    Doctor,

    /// Inspect or initialize persistent configuration (~/.config/vitals/config.toml)
    Config {
        /// Write default configuration file to ~/.config/vitals/config.toml
        #[arg(long)]
        init: bool,

        /// Overwrite existing config file when used with --init
        #[arg(long)]
        force: bool,

        /// Show effective configuration (default)
        #[arg(long)]
        show: bool,
    },

    /// Print shell completion script for zsh, bash, or fish
    Completions {
        /// Target shell
        #[arg(value_enum)]
        shell: ShellKind,
    },

    /// Print complete English parameter annotations for all metrics (CPU, GPU, RAM, Disk, Fan, Net)
    Guide,

    /// Inspect or control physical fan speed (auto, boost, or 20..100%; writing requires sudo)
    Fan {
        /// Mode: "auto", "boost", or target percentage (20..=100). Omit to inspect current fans.
        mode: Option<String>,
    },
}

fn main() {
    let cli = Cli::parse();
    let cfg = AppConfig::load();

    if let Some(ref cmd) = cli.command {
        match cmd {
            Commands::Top => run_tui_from_cli(&cli, &cfg),
            Commands::Info { json } => cmd_info(*json),
            Commands::Gpu { json } => cmd_gpu(*json),
            Commands::Ports { json } => cmd_ports(*json),
            Commands::Ps {
                dev,
                ai,
                vm,
                orphans,
                group,
                min_mb,
                sort,
                limit,
                json,
            } => cmd_ps(
                *dev,
                *ai,
                *vm,
                *orphans,
                *group,
                *min_mb,
                *sort,
                *limit,
                *json,
                &cfg.protected_names,
            ),
            Commands::Inspect { pid } => cmd_inspect(*pid),
            Commands::Free { pids, force } => cmd_free(pids, *force, &cfg.protected_names),
            Commands::Freeze { pid } => cmd_freeze(*pid, &cfg.protected_names),
            Commands::Resume { pid, all } => cmd_resume(*pid, *all, &cfg.protected_names),
            Commands::Record {
                duration,
                interval,
                format,
                output,
            } => cmd_record(*duration, *interval, *format, output.as_deref()),
            Commands::Doctor => cmd_doctor(&cfg.protected_names),
            Commands::Config { init, force, .. } => cmd_config(*init, *force, &cfg),
            Commands::Completions { shell } => cmd_completions(*shell),
            Commands::Guide => cmd_guide(),
            Commands::Fan { mode } => cmd_fan(mode.as_deref()),
        }
        return;
    }

    let eff_alert_ram = cli.alert_ram.or(cfg.alert_ram_gb);
    let eff_alert_temp = cli.alert_temp.or(cfg.alert_temp_c);

    if cli.json || cli.once || cli.status_bar {
        let mut collector = SystemCollector::with_protected(cfg.protected_names.clone());
        // Wait 250ms so CPU / Disk IO / Network / VM paging deltas are real
        std::thread::sleep(Duration::from_millis(250));
        let need_procs = cli.json || cli.once;
        let snap = collector.sample(need_procs);

        if let Some(alert) = evaluate_alert(&snap, eff_alert_ram, eff_alert_temp) {
            eprintln!("ALERT: {}", alert);
            send_macos_notification("vitals Alert", &alert);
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

    run_tui_from_cli(&cli, &cfg);
}

fn run_tui_from_cli(cli: &Cli, cfg: &AppConfig) {
    let opts = TuiOptions {
        interval_ms: cli.interval.unwrap_or(cfg.interval_ms).clamp(250, 60_000),
        theme: cli.theme.map(Into::into).unwrap_or(cfg.theme),
        lang: cli.lang.map(Into::into).unwrap_or(cfg.lang),
        compact: cli.compact || cfg.compact,
        alert_ram_gb: cli.alert_ram.or(cfg.alert_ram_gb),
        alert_temp_c: cli.alert_temp.or(cfg.alert_temp_c),
        protected_names: cfg.protected_names.clone(),
    };
    if let Err(e) = ui::run_tui(opts) {
        eprintln!("TUI error: {}", e);
        std::process::exit(1);
    }
}

fn cmd_fan(mode_arg: Option<&str>) {
    let mut collector = SystemCollector::new();
    let snap = collector.sample(false);

    let Some(arg) = mode_arg else {
        if snap.fan.fans.is_empty() {
            println!("No physical fan detected (fanless Mac or VM).");
            return;
        }
        println!("=== vitals Fan & Cooling Status ===");
        for fan in &snap.fan.fans {
            let min_r = fan.min_rpm.map(|v| format!("{:.0}", v)).unwrap_or_else(|| "-".to_string());
            let max_r = fan.max_rpm.map(|v| format!("{:.0}", v)).unwrap_or_else(|| "-".to_string());
            let tgt_r = fan.target_rpm.map(|v| format!(" (target {:.0})", v)).unwrap_or_default();
            let md = if fan.manual_mode { "Manual" } else { "Auto" };
            println!(
                "  Fan {}: {:.0} RPM{} | Range {}..{} RPM | Mode: {}",
                fan.index + 1,
                fan.rpm,
                tgt_r,
                min_r,
                max_r,
                md
            );
        }
        println!("\nUsage: sudo vitals fan boost  |  sudo vitals fan 75  |  sudo vitals fan auto");
        return;
    };

    let target_mode = match arg.to_ascii_lowercase().as_str() {
        "auto" => state::FanControlMode::Auto,
        "boost" | "max" | "full" => state::FanControlMode::Boost,
        "smart" => state::FanControlMode::Smart,
        other => {
            if let Ok(pct) = other.trim_end_matches('%').parse::<u8>() {
                state::FanControlMode::Manual(pct.clamp(20, 100))
            } else {
                eprintln!("Invalid fan mode '{}'. Use: auto, boost, smart, or 20..100", arg);
                std::process::exit(1);
            }
        }
    };

    match collector.apply_fan_control(&snap, target_mode) {
        Ok(msg) => {
            println!("✓ {}", msg);
            if !matches!(target_mode, state::FanControlMode::Auto) {
                // Keep CLI fan setting active after process exits until user runs `sudo vitals fan auto`
                std::mem::forget(collector);
                println!("Run `sudo vitals fan auto` when done to hand control back to the OS.");
            }
        }
        Err(e) => {
            eprintln!("✗ {}", e);
            std::process::exit(1);
        }
    }
}

fn cmd_info(as_json: bool) {
    let mut collector = SystemCollector::new();
    let snap = collector.sample(false);
    let os = &snap.os;

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(os).unwrap_or_else(|_| "{}".to_string())
        );
        return;
    }

    println!("=== vitals OS & System Info ({}) ===", os.hostname);
    println!("OS       : {} ({})", os.os_name, os.os_build);
    println!("Kernel   : {}", os.kernel_version);
    println!("Arch     : {}", os.arch);
    println!("Model    : {}", os.model);
    println!("Host     : {}", os.hostname);
    println!("CPU      : {}", os.cpu_summary);
    println!(
        "GPU      : {}{}",
        snap.gpu.chip_name,
        snap.gpu
            .core_count
            .map(|c| format!(" ({} Core)", c))
            .unwrap_or_default()
    );
    println!(
        "RAM      : {} total ({} used · {})",
        format_gib(snap.ram.total_bytes),
        format_gib(snap.ram.used_bytes),
        snap.ram.pressure.as_str()
    );
    println!(
        "Disk     : {} ({} / {})",
        snap.disk.volume_name,
        format_gb_decimal(snap.disk.used_bytes),
        format_gb_decimal(snap.disk.total_bytes)
    );
    println!("Network  : {} ({})", snap.net.local_ip, snap.net.primary_iface);
    println!("User     : {}  |  Shell: {}", os.username, os.shell);
    println!("Terminal : {}", os.terminal);
    println!(
        "Booted   : {} (Up {})",
        os.boot_time_str,
        format_uptime(snap.cpu.uptime_secs)
    );
    println!("Timezone : {}", os.timezone);
}

fn cmd_guide() {
    println!("=== vitals · Complete Parameter Guide (English) ===");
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
        "=== vitals GPU Telemetry (Up {} | Load {:.2} {:.2} {:.2}) ===",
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

#[allow(clippy::too_many_arguments)]
fn cmd_ps(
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

fn cmd_inspect(pid: i32) {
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

fn cmd_free(pids: &[i32], force: bool, protected_names: &[String]) {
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

fn cmd_freeze(pid: i32, protected_names: &[String]) {
    let mut collector = SystemCollector::with_protected(protected_names.to_vec());
    match collector.ram.send_signal(pid, libc::SIGSTOP) {
        Ok(()) => println!("Frozen PID {} (SIGSTOP). Run `vitals resume {}` to restore.", pid, pid),
        Err(e) => {
            eprintln!("Failed to freeze PID {}: {}", pid, e);
            std::process::exit(1);
        }
    }
}

fn cmd_resume(pid: Option<i32>, all: bool, protected_names: &[String]) {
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
        "=== vitals {} · {} (Up {} | Load {:.2} {:.2} {:.2}) ===",
        snap.os.os_name,
        snap.os.hostname,
        format_uptime(snap.cpu.uptime_secs),
        snap.cpu.load_avg[0],
        snap.cpu.load_avg[1],
        snap.cpu.load_avg[2]
    );
    println!(
        "OS   : {} ({}) | {} | {} | Model: {}",
        snap.os.os_name, snap.os.os_build, snap.os.kernel_version, snap.os.arch, snap.os.model
    );
    println!(
        "CPU  : {} ({}) | Temp: {} [{}] | User {:.0}% | Sys {:.0}% | Idle {:.0}%",
        snap.cpu.chip_name,
        pe,
        temp,
        snap.cpu.thermal_state.as_str(),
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
    if snap.disk.volumes.len() > 1 {
        let ext: Vec<String> = snap
            .disk
            .volumes
            .iter()
            .filter(|v| !v.is_internal)
            .map(|v| {
                let pct = if v.total_bytes > 0 {
                    v.used_bytes as f64 / v.total_bytes as f64 * 100.0
                } else {
                    0.0
                };
                format!(
                    "{} ({}/{}, {:.0}%)",
                    v.name,
                    format_gb_decimal(v.used_bytes),
                    format_gb_decimal(v.total_bytes),
                    pct
                )
            })
            .collect();
        if !ext.is_empty() {
            println!("VOLS : {}", ext.join(" | "));
        }
    }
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
            "  {:>6}  {:<10}  {:<22}  {:>8}  CPU {:>5.1}%{}{}",
            p.pid,
            p.user.chars().take(10).collect::<String>(),
            p.name.chars().take(22).collect::<String>(),
            format_gib(p.phys_footprint),
            p.cpu_pct,
            port_col,
            tag_s
        );
    }
}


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

fn cmd_record(duration_secs: u64, interval_ms: u64, format: RecordFormat, output: Option<&str>) {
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
            "timestamp,cpu_pct,cpu_temp_c,thermal_state,gpu_pct,ram_used_gb,ram_pressure,swap_gb,pageouts_s,disk_read_mbs,disk_write_mbs,net_down_mbs,net_up_mbs"
        );
    }

    let mut cpu_s = SeriesStats::default();
    let mut temp_s = SeriesStats::default();
    let mut gpu_s = SeriesStats::default();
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

        cpu_s.push(cpu_tot);
        if let Some(t) = snap.cpu.temp_c {
            temp_s.push(t as f64);
        }
        gpu_s.push(snap.gpu.device_pct as f64);
        ram_s.push(ram_gb);
        disk_s.push(disk_r_mb + disk_w_mb);
        net_s.push(net_d_mb + net_u_mb);

        match format {
            RecordFormat::Csv => {
                let temp_cell = snap
                    .cpu
                    .temp_c
                    .map(|t| format!("{:.1}", t))
                    .unwrap_or_default();
                let _ = writeln!(
                    writer,
                    "{},{:.1},{},{},{:.1},{:.2},{},{:.2},{:.1},{:.2},{:.2},{:.2},{:.2}",
                    ts,
                    cpu_tot,
                    temp_cell,
                    snap.cpu.thermal_state.as_str(),
                    snap.gpu.device_pct,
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
                    "{{\"ts\":{},\"cpu_pct\":{:.1},\"cpu_temp_c\":{},\"thermal\":\"{}\",\"gpu_pct\":{:.1},\"ram_used_gb\":{:.2},\"ram_pressure\":\"{}\",\"swap_gb\":{:.2},\"pageouts_s\":{:.1},\"disk_read_mbs\":{:.2},\"disk_write_mbs\":{:.2},\"net_down_mbs\":{:.2},\"net_up_mbs\":{:.2}}}",
                    ts,
                    cpu_tot,
                    snap.cpu
                        .temp_c
                        .map(|t| format!("{:.1}", t))
                        .unwrap_or_else(|| "null".to_string()),
                    snap.cpu.thermal_state.as_str(),
                    snap.gpu.device_pct,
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
    print_row("CPU Total", "%", &cpu_s);
    print_row("CPU Temp", "C", &temp_s);
    print_row("GPU Device", "%", &gpu_s);
    print_row("RAM Used", "G", &ram_s);
    print_row("Disk R+W", "M", &disk_s);
    print_row("Net D+U", "M", &net_s);
}

fn cmd_doctor(protected_names: &[String]) {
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

fn cmd_config(init: bool, force: bool, cfg: &AppConfig) {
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

fn cmd_completions(shell: ShellKind) {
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
