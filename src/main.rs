mod collectors;
mod state;
mod ui;

use clap::Parser;
use collectors::SystemCollector;
use state::{format_gb_decimal, format_gib, format_rate};
use std::time::Duration;

#[derive(Parser, Debug)]
#[command(
    name = "ramgc",
    version,
    about = "Lightweight macOS terminal system monitor & developer RAM garbage manager"
)]
struct Cli {
    /// Print a one-shot hardware & RAM summary to stdout and exit
    #[arg(long)]
    once: bool,

    /// Output current system telemetry as JSON and exit
    #[arg(long)]
    json: bool,

    /// Refresh interval in milliseconds for TUI mode (default: 1000)
    #[arg(short, long, default_value_t = 1000)]
    interval: u64,
}

fn main() {
    let cli = Cli::parse();

    if cli.json || cli.once {
        let mut collector = SystemCollector::new();
        // Wait 300ms so CPU / Disk IO / Network deltas are real rather than zero
        std::thread::sleep(Duration::from_millis(300));
        let snap = collector.sample(true);

        if cli.json {
            match serde_json::to_string_pretty(&snap) {
                Ok(s) => println!("{}", s),
                Err(e) => {
                    eprintln!("Failed to serialize JSON: {}", e);
                    std::process::exit(1);
                }
            }
            return;
        }

        print_once(&snap);
        return;
    }

    if let Err(e) = ui::run_tui(cli.interval) {
        eprintln!("TUI error: {}", e);
        std::process::exit(1);
    }
}

fn print_once(snap: &state::SystemSnapshot) {
    let temp = snap
        .cpu
        .temp_c
        .map(|t| format!("{:.1}°C", t))
        .unwrap_or_else(|| "N/A".to_string());
    let gpu_cores = snap
        .gpu
        .core_count
        .map(|c| format!("{} Core", c))
        .unwrap_or_else(|| "Apple GPU".to_string());

    println!("=== ramgc macOS System Monitor ===");
    println!(
        "CPU  : {} ({} cores) | Temp: {} | User {:.0}% | Sys {:.0}% | Idle {:.0}%",
        snap.cpu.chip_name,
        snap.cpu.core_count,
        temp,
        snap.cpu.user_pct,
        snap.cpu.system_pct,
        snap.cpu.idle_pct
    );
    println!(
        "GPU  : {} ({}) | Device {:.0}% | Render {:.0}% | Tiler {:.0}%",
        snap.gpu.chip_name,
        gpu_cores,
        snap.gpu.device_pct,
        snap.gpu.render_pct,
        snap.gpu.tiler_pct
    );
    println!(
        "DISK : {} | U: {} / T: {} | R: {}  W: {}",
        snap.disk.volume_name,
        format_gb_decimal(snap.disk.used_bytes),
        format_gb_decimal(snap.disk.total_bytes),
        format_rate(snap.disk.read_bytes_per_sec),
        format_rate(snap.disk.write_bytes_per_sec)
    );
    println!(
        "RAM  : U: {} / T: {} | App {} | Wired {} | Comp {} | Swap {} | Pressure: {}",
        format_gib(snap.ram.used_bytes),
        format_gib(snap.ram.total_bytes),
        format_gib(snap.ram.app_bytes),
        format_gib(snap.ram.wired_bytes),
        format_gib(snap.ram.compressed_bytes),
        format_gib(snap.ram.swap_used_bytes),
        snap.ram.pressure.as_str()
    );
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
        "NET  : {} ({}) | ↓ {}  ↑ {}",
        snap.net.local_ip,
        snap.net.primary_iface,
        format_rate(snap.net.down_bytes_per_sec),
        format_rate(snap.net.up_bytes_per_sec)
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
        println!(
            "  {:>6}  {:<24}  {:>8}  CPU {:>5.1}%  Score {:>2}{}",
            p.pid,
            &p.name.chars().take(24).collect::<String>(),
            format_gib(p.phys_footprint),
            p.cpu_pct,
            p.score,
            tag_s
        );
    }
}
