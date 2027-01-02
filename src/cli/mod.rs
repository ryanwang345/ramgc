//! Command-line interface definitions and subcommand dispatch.
//!
//! Subcommands are grouped by responsibility:
//! - [`inspect`]: read-only telemetry (`info`, `gpu`, `ports`, `guide`, `fan`, `--once`, `--status-bar`)
//! - [`process`]: process management (`ps`, `inspect`, `free`, `freeze`, `resume`)
//! - [`ops`]: operational tooling (`record`, `doctor`, `config`, `completions`)

mod inspect;
mod ops;
mod process;

use clap::{Parser, Subcommand, ValueEnum};
use crate::collectors::SystemCollector;
use crate::config::AppConfig;
use crate::ui::i18n::Lang;
use crate::ui::theme::ThemeKind;
use crate::ui::{self, evaluate_alert, send_macos_notification, TuiOptions};
use inspect::{cmd_fan, cmd_gpu, cmd_guide, cmd_info, cmd_lan, cmd_ports, print_once, print_status_bar};
use ops::{cmd_completions, cmd_config, cmd_doctor, cmd_record};
use process::{cmd_free, cmd_freeze, cmd_inspect, cmd_ps, cmd_resume};
use std::time::Duration;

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
pub(super) enum PsSort {
    Mem,
    Cpu,
    Io,
    Growth,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum RecordFormat {
    Csv,
    Jsonl,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum ShellKind {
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

    /// Continuously stream compact newline-delimited JSON snapshots (for menu bar / daemons)
    #[arg(long)]
    stream: bool,

    /// Skip collecting the full process list in --stream / --json mode for ultra-low overhead
    #[arg(long)]
    no_procs: bool,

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

    /// Scan and print the entire home network LAN topology (hosts, mDNS services, open ports)
    Lan {
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
}

pub fn run() {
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
            Commands::Lan { json } => cmd_lan(*json),
        }
        return;
    }

    let eff_alert_ram = cli.alert_ram.or(cfg.alert_ram_gb);
    let eff_alert_temp = cli.alert_temp.or(cfg.alert_temp_c);

    if cli.stream {
        let interval_ms = cli.interval.unwrap_or(cfg.interval_ms).clamp(250, 60_000);
        run_json_stream(interval_ms, !cli.no_procs, cfg.protected_names.clone());
        return;
    }

    if cli.json || cli.once || cli.status_bar {
        let mut collector = SystemCollector::with_protected(cfg.protected_names.clone());
        // Wait 250ms so CPU / Disk IO / Network / VM paging deltas are real
        std::thread::sleep(Duration::from_millis(250));
        let need_procs = !cli.no_procs && (cli.json || cli.once);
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

fn run_json_stream(interval_ms: u64, include_procs: bool, protected_names: Vec<String>) {
    use std::io::Write;
    use std::time::Instant;

    let mut collector = SystemCollector::with_protected(protected_names);
    let mut hub = crate::shared::SharedHub::bind_default();
    let interval = Duration::from_millis(interval_ms);
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut buf: Vec<u8> = Vec::with_capacity(if include_procs { 32 * 1024 } else { 4 * 1024 });

    // Brief warm-up delta so the very first streamed snapshot has real CPU/IO/IOReport readings
    // without making popover open feel sluggish.
    std::thread::sleep(Duration::from_millis(interval_ms.min(120)));

    loop {
        let cycle_start = Instant::now();
        let snap = collector.sample(include_procs);
        buf.clear();
        if serde_json::to_writer(&mut buf, &snap).is_ok() {
            buf.push(b'\n');
            hub.broadcast(&buf);
            if out.write_all(&buf).is_err() || out.flush().is_err() {
                // Reader closed the pipe (e.g. menu bar quit or restarted interval)
                break;
            }
        }
        let elapsed = cycle_start.elapsed();
        if let Some(mut remain) = interval.checked_sub(elapsed) {
            // Wake briefly to serve newly connected TUI subscribers instantly without blocking
            let slice = Duration::from_millis(50);
            while remain > Duration::ZERO {
                let s = remain.min(slice);
                std::thread::sleep(s);
                hub.accept_pending();
                remain = remain.saturating_sub(s);
            }
        }
    }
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
