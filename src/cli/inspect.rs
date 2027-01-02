//! Read-only inspection and fan-control CLI subcommands:
//! `info`, `guide`, `gpu`, `ports`, `fan`, plus `--once` and `--status-bar`.

use crate::collectors::topology::scan_home_network_topology;
use crate::collectors::SystemCollector;
use crate::state::{
    self, calc_other_watts_precise, format_gb_decimal, format_gib, format_gib_short,
    format_minutes, format_ports_compact, format_rate, format_rate_short, format_ssd_watts,
    format_uptime, format_watts, SystemSnapshot,
};
use std::time::Duration;

pub(super) fn cmd_fan(mode_arg: Option<&str>) {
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
        println!("\nUsage: sudo vitals fan game  |  sudo vitals fan boost  |  sudo vitals fan 75  |  sudo vitals fan auto");
        return;
    };

    let target_mode = match arg.to_ascii_lowercase().as_str() {
        "auto" => state::FanControlMode::Auto,
        "boost" | "max" | "full" => state::FanControlMode::Boost,
        "game" | "crossover" => state::FanControlMode::Game,
        other => {
            if let Ok(pct) = other.trim_end_matches('%').parse::<u8>() {
                state::FanControlMode::Manual(pct.clamp(20, 100))
            } else {
                eprintln!("Invalid fan mode '{}'. Use: auto, game, boost, or 20..100", arg);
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

pub(super) fn cmd_info(as_json: bool) {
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

pub(super) fn cmd_guide() {
    println!("=== vitals · Complete Parameter Guide (English) ===");
    println!("\n[CPU & System]");
    println!("  User / Sys / Idle  : App code % / XNU kernel syscall % / unused CPU % (host_processor_info)");
    println!("  P / E Cores        : Performance cores (heavy bursts) vs Efficiency cores (low-power background)");
    println!("  Load Avg (1/5/15m) : Average runnable tasks over 1, 5, 15 min (above core count = saturation)");
    println!("  Uptime             : Elapsed time since last macOS boot (kern.boottime)");
    println!("  CPU Temp & Power   : SoC die temperature (IOHID/SMC) & live CPU power draw in Watts (IOReport/SMC)");

    println!("\n[GPU (Apple Silicon Metal / IOAccelerator)]");
    println!("  Device %           : Overall GPU busy ratio across all hardware execution pipelines");
    println!("  Renderer %         : Fragment shaders & Metal Compute workload (AI/LLM inference, video)");
    println!("  Tiler %            : Vertex/geometry transform & Tile-Based Deferred Rendering (TBDR) binning");
    println!("  mGPU & Core Mask   : Homogeneous SIMD core clusters (Apple GPUs have no P/E core split)");
    println!("  GPU Mem (In-Use/Alloc): Active GPU memory vs driver allocated unified memory pool");
    println!("  PB Size            : Tiler Parameter Buffer size for geometry data");
    println!("  SplitScene         : Count of scenes split due to PB overflow (0 is optimal)");
    println!("  Recovery           : Count of GPU hang/reset recoveries (healthy should remain 0)");
    println!("  GPU Power          : Live GPU power draw in Watts via IOReport Energy Model / AppleSMC");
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
    println!("  SSD Temp & Power   : NAND flash thermal sensor & real-time SSD power draw (AppleSMC PH*R / hwmon)");
    println!("  Health / TBW       : Remaining NVMe endurance % & cumulative Terabytes Written");

    println!("\n[Fan, Battery & Network]");
    println!("  Fan RPM            : Real-time AppleSMC fan speed (displays 'No fan' on fanless Macs)");
    println!("  Battery & Power(W) : Charge %, system load wattage, adapter W, battery health %, cycle count");
    println!("  ↓ / ↑ & RX / TX    : Live active en* download/upload rates & cumulative bytes since boot");
    println!("  Listening Ports    : Active TCP LISTEN sockets via native libproc (127.0.0.1=local, 0.0.0.0=LAN)");
}

pub(super) fn cmd_gpu(as_json: bool) {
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
    let gpu_pwr = g
        .power_watts
        .map(|w| format!(" | Power {}", format_watts(w)))
        .unwrap_or_default();
    println!(
        "Pipelines : Device {:.0}% | Renderer {:.0}% | Tiler {:.0}%{} | Temp {}",
        g.device_pct, g.render_pct, g.tiler_pct, gpu_pwr, temp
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

pub(super) fn cmd_ports(as_json: bool) {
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

pub(super) fn print_status_bar(snap: &SystemSnapshot) {
    let cpu_total = snap.cpu.user_pct + snap.cpu.system_pct;
    let cpu_w = snap
        .cpu
        .power_watts
        .map(|w| format!(" {}", format_watts(w)))
        .unwrap_or_default();
    let temp = snap
        .cpu
        .temp_c
        .map(|t| format!(" {:.0}°C", t))
        .unwrap_or_default();
    let gpu_w = snap
        .gpu
        .power_watts
        .map(|w| format!(" {}", format_watts(w)))
        .unwrap_or_default();
    let total_w = snap
        .system_power_watts
        .or_else(|| snap.battery.as_ref().and_then(|b| b.power_watts));
    let bat = if let Some(b) = snap.battery.as_ref() {
        let w = total_w
            .map(|v| format!(" {}", format_watts(v)))
            .unwrap_or_default();
        format!(" | BAT {:.0}%{}", b.charge_pct, w)
    } else if let Some(w) = total_w {
        format!(" | PWR {}", format_watts(w))
    } else {
        String::new()
    };
    println!(
        "CPU {:.0}%{}{} | GPU {:.0}%{} | RAM {}/{}{} | ↓{} ↑{}",
        cpu_total,
        cpu_w,
        temp,
        snap.gpu.device_pct,
        gpu_w,
        format_gib_short(snap.ram.used_bytes),
        format_gib_short(snap.ram.total_bytes),
        bat,
        format_rate_short(snap.net.down_bytes_per_sec),
        format_rate_short(snap.net.up_bytes_per_sec)
    );
}

pub(super) fn print_once(snap: &SystemSnapshot) {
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
    let cpu_pwr = snap
        .cpu
        .power_watts
        .map(|w| format!(" | Power: {}", format_watts(w)))
        .unwrap_or_default();
    println!(
        "CPU  : {} ({}){} | Temp: {} [{}] | User {:.0}% | Sys {:.0}% | Idle {:.0}%",
        snap.cpu.chip_name,
        pe,
        cpu_pwr,
        temp,
        snap.cpu.thermal_state.as_str(),
        snap.cpu.user_pct,
        snap.cpu.system_pct,
        snap.cpu.idle_pct
    );
    let gpu_pwr = snap
        .gpu
        .power_watts
        .map(|w| format!(" | Power {}", format_watts(w)))
        .unwrap_or_default();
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
        "GPU  : {} ({}) | Device {:.0}% | Render {:.0}% | Tiler {:.0}%{}{}{}",
        snap.gpu.chip_name,
        gpu_cores,
        snap.gpu.device_pct,
        snap.gpu.render_pct,
        snap.gpu.tiler_pct,
        gpu_mem,
        gpu_pwr,
        gpu_temp
    );

    let mut ssd_extra = String::new();
    match (snap.disk.ssd_power_watts, snap.disk.ssd_temp_c) {
        (Some(sw), Some(t)) => {
            ssd_extra.push_str(&format!(" | SSD {} · {:.1}°C", format_ssd_watts(sw), t))
        }
        (Some(sw), None) => ssd_extra.push_str(&format!(" | SSD {}", format_ssd_watts(sw))),
        (None, Some(t)) => ssd_extra.push_str(&format!(" | SSD {:.1}°C", t)),
        (None, None) => {}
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

    let total_w = snap
        .system_power_watts
        .or_else(|| snap.battery.as_ref().and_then(|b| b.power_watts));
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
        let w = total_w
            .map(|v| format!(" | Total {}", format_watts(v)))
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
    } else if let Some(tw) = total_w {
        let breakdown = match (snap.cpu.power_watts, snap.gpu.power_watts) {
            (Some(cw), Some(gw)) => {
                let sw = snap.disk.ssd_power_watts.unwrap_or(0.0);
                let other = calc_other_watts_precise(tw, cw, gw, sw);
                if let Some(ssd_w) = snap.disk.ssd_power_watts {
                    format!(
                        " (CPU {} + GPU {} + SSD {} + Other {})",
                        format_watts(cw),
                        format_watts(gw),
                        format_ssd_watts(ssd_w),
                        format_watts(other)
                    )
                } else {
                    format!(
                        " (CPU {} + GPU {} + Other {})",
                        format_watts(cw),
                        format_watts(gw),
                        format_watts(other)
                    )
                }
            }
            _ => String::new(),
        };
        println!("PWR  : Total {} (AC Power){}", format_watts(tw), breakdown);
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

pub(super) fn cmd_lan(as_json: bool) {
    let mut collector = SystemCollector::new();
    let snap = collector.sample(false);
    let topo = scan_home_network_topology(&snap.net.local_ip, &snap.net.primary_iface);

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&topo).unwrap_or_else(|_| "{}".to_string())
        );
        return;
    }

    let ssid = topo.ssid.as_deref().unwrap_or(topo.interface.as_str());
    let wan_lbl = topo.wan_target.as_deref().unwrap_or("-");
    let wan_rtt = topo
        .wan_rtt_ms
        .map(|ms| format!("{:.1}ms", ms))
        .unwrap_or_else(|| "-".to_string());
    println!(
        "=== vitals Home Network Topology ({} · {} · {}ms) ===",
        ssid, topo.subnet_cidr, topo.scan_duration_ms
    );
    println!("WAN Internet {} <── {} ──> Gateway {}", wan_lbl, wan_rtt, topo.gateway_ip.as_deref().unwrap_or("-"));
    println!("Discovered {} active LAN node(s):\n", topo.nodes.len());

    for (i, n) in topo.nodes.iter().enumerate() {
        let prefix = if n.is_gateway {
            "▼  "
        } else if i + 1 == topo.nodes.len() {
            "└──"
        } else {
            "├──"
        };
        let host = n.hostname.as_deref().unwrap_or("-");
        let rtt = n
            .rtt_ms
            .map(|ms| format!("{:.1}ms", ms))
            .unwrap_or_else(|| "-".to_string());
        let ports: Vec<String> = n
            .open_ports
            .iter()
            .map(|p| match &p.detail {
                Some(d) => format!(":{} {}({})", p.port, p.label, d),
                None => format!(":{} {}", p.port, p.label),
            })
            .collect();
        let svcs = if n.mdns_services.is_empty() {
            String::new()
        } else {
            format!(" | mDNS: {}", n.mdns_services.join(", "))
        };
        let port_str = if ports.is_empty() {
            String::new()
        } else {
            format!(" | Ports: {}", ports.join(" "))
        };
        println!(
            "{} {} {:<15}  {:17}  {:<18}  {:>6}  [{}]{}{}",
            prefix,
            n.role.icon(),
            n.ip,
            n.mac,
            host,
            rtt,
            n.role.label(false),
            port_str,
            svcs
        );
    }
    if topo.nodes.iter().any(|n| n.mac == "-") {
        println!("\nNote: Some hardware MACs are masked by non-root OS privacy; run `sudo vitals lan` for complete ARP MACs.");
    }
}



