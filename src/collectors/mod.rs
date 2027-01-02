//! OS-specific telemetry collectors behind a unified [`SystemCollector`] facade.
//!
//! - **macOS**: native `IOKit`, `AppleSMC`, `Mach` host stats, and `libproc` (zero external shells
//!   except a 2s-cached `/bin/ps` for cross-user `root` process visibility without `sudo`).
//! - **Linux**: pure `/proc` and `/sys` readers (`linux/` + pure parsers in `linux_parse.rs`).

pub mod bluetooth;
pub mod files;
pub mod io_devices;
pub mod linux_parse;
pub mod osinfo;
pub mod topology;
pub mod wifi;

/// Outcome of a one-click OS memory cache purge (macOS `/usr/sbin/purge`).
#[derive(Debug, Clone)]
pub struct CachePurgeOutcome {
    pub ok: bool,
    pub cache_before_bytes: u64,
    pub cache_after_bytes: u64,
    pub used_before_bytes: u64,
    pub used_after_bytes: u64,
    pub error: Option<String>,
}

/// Compute the combined CPU/GPU thermal control index for unified-SoC cooling:
/// `0.65 * hotter + 0.35 * cooler`.
/// - Protects strongly under sustained dual CPU+GPU load (heat soak),
/// - Stays quieter on brief single-die bursts (e.g. short compiles),
/// - Falls back to whichever sensor is available if one is `None`.
/// Hardware safety override (`>=92°C`) always checks raw `max(CPU, GPU)`.
pub fn combined_soc_temp_c(cpu: Option<f32>, gpu: Option<f32>) -> Option<f32> {
    match (cpu, gpu) {
        (Some(c), Some(g)) => Some(0.65 * c.max(g) + 0.35 * c.min(g)),
        (Some(c), None) => Some(c),
        (None, Some(g)) => Some(g),
        (None, None) => None,
    }
}

/// CrossOver / Wine game cooling curve returning `(final_target_pct, base_temp_pct, power_ff_pct)`:
/// - Base curve from EMA-smoothed max(CPU, GPU) temp:
///   `≤55°C→25%`, `55..72°C→48%`, `72..86°C→75%`, `≥86°C→75%` (cap keeps acoustics quiet)
/// - Power feed-forward from EMA-smoothed system/SoC draw:
///   `≤22W→+0%`, `22..55W→+10%`, `≥55W→+10%` (ramps half a beat early like native AAA titles)
/// - Safety override (`≥92°C` raw temp -> `100%`) is enforced in `apply_fan_control`.
pub fn game_curve_components(smooth_temp_c: Option<f32>, smooth_power_w: Option<f32>) -> (u8, u8, u8) {
    let base: u8 = match smooth_temp_c {
        None => 30,
        Some(t) if t <= 55.0 => 25,
        Some(t) if t <= 72.0 => {
            let frac = (t - 55.0) / (72.0 - 55.0);
            (25.0 + frac * 23.0).round().clamp(25.0, 48.0) as u8
        }
        Some(t) if t >= 86.0 => 75,
        Some(t) => {
            let frac = (t - 72.0) / (86.0 - 72.0);
            (48.0 + frac * 27.0).round().clamp(48.0, 75.0) as u8
        }
    };
    let ff: u8 = match smooth_power_w {
        Some(w) if w > 22.0 => {
            let frac = ((w - 22.0) / (55.0 - 22.0)).clamp(0.0, 1.0);
            (frac * 10.0).round().clamp(0.0, 10.0) as u8
        }
        _ => 0,
    };
    let final_pct = base.saturating_add(ff).clamp(25, 75);
    (final_pct, base, ff)
}

pub fn game_curve_pct(smooth_temp_c: Option<f32>, smooth_power_w: Option<f32>) -> u8 {
    game_curve_components(smooth_temp_c, smooth_power_w).0
}

/// Detect whether a CrossOver / Wine game process is currently running (zero subprocesses).
#[cfg(target_os = "macos")]
pub fn detect_crossover_process() -> Option<String> {
    extern "C" {
        fn proc_listallpids(buffer: *mut libc::c_void, buffersize: libc::c_int) -> libc::c_int;
        fn proc_name(
            pid: libc::c_int,
            buffer: *mut libc::c_void,
            buffersize: u32,
        ) -> libc::c_int;
    }
    let count = unsafe { proc_listallpids(std::ptr::null_mut(), 0) };
    if count <= 0 {
        return None;
    }
    let mut pids = vec![0i32; (count as usize).saturating_add(64)];
    let nbytes = (pids.len() * std::mem::size_of::<i32>()) as libc::c_int;
    let filled = unsafe { proc_listallpids(pids.as_mut_ptr().cast(), nbytes) };
    if filled <= 0 {
        return None;
    }
    let mut name_buf = [0u8; 64];
    for &pid in &pids[..(filled as usize).min(pids.len())] {
        if pid <= 0 {
            continue;
        }
        let len = unsafe { proc_name(pid, name_buf.as_mut_ptr().cast(), name_buf.len() as u32) };
        if len <= 0 {
            continue;
        }
        let name = String::from_utf8_lossy(&name_buf[..len as usize]).to_string();
        let lower = name.to_ascii_lowercase();
        if lower.contains("wine64-preloader")
            || lower.contains("wine-preloader")
            || lower == "wine"
            || lower == "wineserver"
            || lower.contains("crossover")
        {
            return Some(name);
        }
    }
    None
}

#[cfg(target_os = "linux")]
pub fn detect_crossover_process() -> Option<String> {
    let entries = std::fs::read_dir("/proc").ok()?;
    for entry in entries.flatten() {
        let Ok(comm) = std::fs::read_to_string(entry.path().join("comm")) else {
            continue;
        };
        let name = comm.trim().to_string();
        let lower = name.to_ascii_lowercase();
        if lower.contains("wine64-preloader")
            || lower.contains("wine-preloader")
            || lower == "wine"
            || lower == "wineserver"
            || lower.contains("crossover")
        {
            return Some(name);
        }
    }
    None
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn detect_crossover_process() -> Option<String> {
    None
}

#[cfg(test)]
mod fan_curve_tests {
    use super::{combined_soc_temp_c, game_curve_components, game_curve_pct};

    #[test]
    fn combined_soc_temp_blends_hotter_and_cooler_dies() {
        assert_eq!(combined_soc_temp_c(None, None), None);
        assert_eq!(combined_soc_temp_c(Some(60.0), None), Some(60.0));
        assert_eq!(combined_soc_temp_c(None, Some(55.0)), Some(55.0));
        // Single-die burst stays quieter than raw max
        let burst = combined_soc_temp_c(Some(75.0), Some(38.0)).unwrap();
        assert!((burst - 62.05).abs() < 0.01);
        // Order invariant (GPU hotter than CPU gives identical weight)
        let gpu_hot = combined_soc_temp_c(Some(38.0), Some(75.0)).unwrap();
        assert!((gpu_hot - burst).abs() < 0.01);
        // Dual load gives full response
        let dual = combined_soc_temp_c(Some(75.0), Some(75.0)).unwrap();
        assert!((dual - 75.0).abs() < 0.01);
    }

    #[test]
    fn crossover_game_curve_applies_power_feedforward_and_caps_quietly() {
        // Cool idle menu with low power -> 25% base + 0% FF
        assert_eq!(game_curve_components(Some(45.0), Some(12.0)), (25, 25, 0));
        // Early 3D load: temp still mild (60°C) but sustained power high (55W) -> +10% FF ramps early!
        let (tot, base, ff) = game_curve_components(Some(60.0), Some(55.0));
        assert_eq!(ff, 10);
        assert_eq!(tot, base + ff);
        assert!(tot > base);
        // Sustained hot load caps smoothly at 75% (safety override >=92°C is applied in fan controller)
        assert_eq!(game_curve_pct(Some(88.0), Some(65.0)), 75);
    }
}

#[cfg(target_os = "macos")]
pub mod battery;
#[cfg(target_os = "macos")]
pub mod cpu;
#[cfg(target_os = "macos")]
pub mod disk;
#[cfg(target_os = "macos")]
pub mod fan;
#[cfg(target_os = "macos")]
pub mod gpu;
#[cfg(target_os = "macos")]
pub mod iokit;
#[cfg(target_os = "macos")]
pub mod net;
#[cfg(target_os = "macos")]
pub mod ports;
#[cfg(target_os = "macos")]
pub mod ram;
#[cfg(target_os = "macos")]
pub mod smc;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "linux")]
pub mod disk {
    pub use super::linux::scan_dev_junk;
}
#[cfg(target_os = "linux")]
pub mod ram {
    #[allow(unused_imports)]
    pub use super::linux::{derive_app_group, inspect_process, purge_memory_cache, RamCollector};
}
#[cfg(target_os = "linux")]
pub use linux::SystemCollector;

#[cfg(target_os = "macos")]
mod macos_collector {
    use crate::collectors::cpu::CpuCollector;
    use crate::collectors::disk::DiskCollector;
    use crate::collectors::gpu::GpuCollector;
    use crate::collectors::iokit::{
        sample_iohid_thermals, IoReportEnergySampler, ThermalSample,
    };
    use crate::collectors::net::NetCollector;
    use crate::collectors::osinfo::collect_os_info;
    use crate::collectors::ram::RamCollector;
    use crate::collectors::smc::SmcConnection;
    use crate::collectors::{battery, fan};
    use crate::state::{BatteryMetrics, FanControlMode, OsInfo, SystemSnapshot};
    use std::time::{Duration, Instant};

    pub struct SystemCollector {
        cpu: CpuCollector,
        gpu: GpuCollector,
        disk: DiskCollector,
        pub ram: RamCollector,
        net: NetCollector,
        smc: Option<SmcConnection>,
        smc_has_thermals: bool,
        power: MacPowerSampler,
        os: Option<OsInfo>,
        cached_thermals: ThermalSample,
        last_thermal_poll: Option<Instant>,
        cached_battery: Option<BatteryMetrics>,
        last_battery_poll: Option<Instant>,
        fan_override_count: usize,
    }

    #[derive(Clone, Copy, Default)]
    struct SmcPmicRails {
        /// Total SoC compute power across physical PMIC rails (`PPMR + PPSR + PPTR`)
        soc_total_w: Option<f32>,
        /// Combined secondary/tertiary PMIC rails (`PPSR + PPTR`) that feed GPU + efficiency clusters
        gpu_shared_rails_w: Option<f32>,
    }

    struct MacPowerSampler {
        ioreport: Option<IoReportEnergySampler>,
        prev_cpu_j: Option<f64>,
        prev_gpu_j: Option<f64>,
        cpu_j_stalled: bool,
        prev_pmic: SmcPmicRails,
        prev_soc_w: Option<f32>,
        prev_dcin_w: Option<f32>,
        prev_ssd_w: Option<f32>,
        prev_time: Instant,
        cached_cpu_w: Option<f32>,
        cached_gpu_w: Option<f32>,
        cached_dcin_w: Option<f32>,
        cached_ssd_w: Option<f32>,
    }

    /// Read physical NAND/SSD flash storage power rails (`PH2R` 2.5V/1.8V + `PH3R` 3.3V on Apple Silicon,
    /// plus `PH0R`/`PH1R`/`PH02`/`PH05`/`PHDR` across Mac generations).
    fn read_smc_ssd_power(smc: Option<&SmcConnection>) -> Option<f32> {
        let smc = smc?;
        let mut sum = 0.0f32;
        let mut found = false;
        for &k in &["PH0R", "PH1R", "PH2R", "PH3R", "PH02", "PH05", "PHDR"] {
            if let Some(w) = smc.read_key_f32(k) {
                if (0.0..=60.0).contains(&w) {
                    sum += w;
                    found = true;
                }
            }
        }
        found.then_some(sum)
    }

    /// Read physical PMIC output power sensors (`PPMR`, `PPSR`, `PPTR`) when available on Apple Silicon.
    /// Unlike `PHPC` / `IOReport` DVFS energy-model estimates, these track real PMIC buck-converter draw.
    fn read_smc_pmic_rails(smc: Option<&SmcConnection>) -> SmcPmicRails {
        let Some(smc) = smc else {
            return SmcPmicRails::default();
        };
        let ppmr = smc.read_key_f32("PPMR").filter(|&w| (0.0..=400.0).contains(&w));
        let ppsr = smc.read_key_f32("PPSR").filter(|&w| (0.0..=400.0).contains(&w));
        let pptr = smc.read_key_f32("PPTR").filter(|&w| (0.0..=400.0).contains(&w));

        let soc_total_w = match (ppmr, ppsr, pptr) {
            (Some(m), Some(s), Some(t)) if m + s + t >= 0.2 => Some(m + s + t),
            (Some(m), Some(s), None) if m + s >= 0.2 => Some(m + s),
            _ => None,
        };
        let gpu_shared_rails_w = match (ppsr, pptr) {
            (Some(s), Some(t)) if ppmr.is_some() => Some(s + t),
            _ => None,
        };
        SmcPmicRails {
            soc_total_w,
            gpu_shared_rails_w,
        }
    }

    fn avg_opt(a: Option<f32>, b: Option<f32>) -> Option<f32> {
        match (a, b) {
            (Some(x), Some(y)) => Some(0.5 * (x + y)),
            (None, Some(y)) => Some(y),
            (Some(x), None) => Some(x),
            (None, None) => None,
        }
    }

    fn read_smc_soc_power(smc: Option<&SmcConnection>) -> Option<f32> {
        let smc = smc?;
        for &k in &["PHPC", "PPSM"] {
            if let Some(w) = smc.read_key_f32(k) {
                if (0.05..=500.0).contains(&w) {
                    return Some(w);
                }
            }
        }
        None
    }

    fn read_smc_dcin_power(smc: Option<&SmcConnection>) -> Option<f32> {
        let smc = smc?;
        for &k in &["PDTR", "PD0R", "Pb0f"] {
            if let Some(w) = smc.read_key_f32(k) {
                if (0.2..=1500.0).contains(&w) {
                    return Some(w);
                }
            }
        }
        None
    }

    fn read_smc_system_total_rail(smc: Option<&SmcConnection>) -> Option<f32> {
        let smc = smc?;
        if let Some(w) = smc.read_key_f32("PSTR") {
            if (0.2..=1500.0).contains(&w) {
                return Some(w);
            }
        }
        None
    }

    fn read_smc_dedicated_cpu_power(smc: Option<&SmcConnection>) -> Option<f32> {
        let smc = smc?;
        for &k in &["PCPT", "PCPC", "PC0C", "PCAM", "PCAC"] {
            if let Some(w) = smc.read_key_f32(k) {
                if (0.05..=400.0).contains(&w) {
                    return Some(w);
                }
            }
        }
        None
    }

    fn read_smc_dedicated_gpu_power(smc: Option<&SmcConnection>) -> Option<f32> {
        let smc = smc?;
        for &k in &["PG0R", "PG0C", "PGTR", "PCPG", "PG1R"] {
            if let Some(w) = smc.read_key_f32(k) {
                if (0.05..=400.0).contains(&w) {
                    return Some(w);
                }
            }
        }
        None
    }

    impl MacPowerSampler {
        fn new(smc: Option<&SmcConnection>) -> Self {
            let ioreport = IoReportEnergySampler::new();
            let (prev_cpu_j, prev_gpu_j) = ioreport
                .as_ref()
                .and_then(|r| r.read_cumulative_joules())
                .unwrap_or((None, None));
            let prev_pmic = read_smc_pmic_rails(smc);
            let prev_soc_w = read_smc_soc_power(smc);
            let prev_dcin_w = read_smc_dcin_power(smc);
            let prev_ssd_w = read_smc_ssd_power(smc);
            Self {
                ioreport,
                prev_cpu_j,
                prev_gpu_j,
                cpu_j_stalled: false,
                prev_pmic,
                prev_soc_w,
                prev_dcin_w,
                prev_ssd_w,
                prev_time: Instant::now(),
                cached_cpu_w: None,
                cached_gpu_w: None,
                cached_dcin_w: prev_dcin_w,
                cached_ssd_w: prev_ssd_w,
            }
        }

        fn sample(
            &mut self,
            smc: Option<&SmcConnection>,
        ) -> (Option<f32>, Option<f32>, Option<f32>, Option<f32>) {
            let dt = self.prev_time.elapsed().as_secs_f64();
            if dt < 0.08 {
                if self.cached_cpu_w.is_some()
                    || self.cached_gpu_w.is_some()
                    || self.cached_dcin_w.is_some()
                    || self.cached_ssd_w.is_some()
                {
                    return (
                        self.cached_cpu_w,
                        self.cached_gpu_w,
                        self.cached_dcin_w,
                        self.cached_ssd_w,
                    );
                }
                return (
                    read_smc_dedicated_cpu_power(smc),
                    read_smc_dedicated_gpu_power(smc),
                    read_smc_dcin_power(smc),
                    read_smc_ssd_power(smc),
                );
            }

            let cur_j = self
                .ioreport
                .as_ref()
                .and_then(|r| r.read_cumulative_joules());
            let cur_cpu_j = cur_j.and_then(|c| c.0);
            let cur_gpu_j = cur_j.and_then(|c| c.1);

            let ior_cpu_w = match (self.prev_cpu_j, cur_cpu_j) {
                (Some(p), Some(c)) if c > p => {
                    if self.cpu_j_stalled {
                        // Ignore one-shot delayed PMGR batch flush; clear stall only if next tick also streams.
                        self.cpu_j_stalled = false;
                        None
                    } else {
                        let w = ((c - p) / dt) as f32;
                        (0.0..=500.0).contains(&w).then_some(w)
                    }
                }
                (Some(p), Some(c)) if (c - p).abs() < f64::EPSILON => {
                    // PMGR counter did not stream on this tick (e.g. Apple M5 T6050 unprivileged mode).
                    self.cpu_j_stalled = true;
                    None
                }
                _ => None,
            };

            let ior_gpu_w = match (self.prev_gpu_j, cur_gpu_j) {
                (Some(p), Some(c)) if c >= p => {
                    let w = ((c - p) / dt) as f32;
                    (0.0..=500.0).contains(&w).then_some(w)
                }
                _ => None,
            };

            let cur_pmic = read_smc_pmic_rails(smc);
            let avg_pmic_total = avg_opt(self.prev_pmic.soc_total_w, cur_pmic.soc_total_w);
            let avg_gpu_rails = avg_opt(
                self.prev_pmic.gpu_shared_rails_w,
                cur_pmic.gpu_shared_rails_w,
            );

            let cur_soc_w = read_smc_soc_power(smc);
            let avg_soc_w = avg_opt(self.prev_soc_w, cur_soc_w);

            let cur_dcin_w = read_smc_dcin_power(smc);
            let avg_dcin_w = avg_opt(self.prev_dcin_w, cur_dcin_w);

            // Physical SoC compute ceiling: prefer direct PMIC output sum (`PPMR+PPSR+PPTR`),
            // bounded by physical DC-in board power when available.
            let phys_soc_w = avg_pmic_total.map(|pmic| match avg_dcin_w {
                Some(dc) if dc > 1.0 => pmic.min((dc - 0.8).max(0.3)),
                _ => pmic,
            });

            let raw_gpu_w = ior_gpu_w.or_else(|| read_smc_dedicated_gpu_power(smc));

            let (cpu_w, gpu_w) = match (ior_cpu_w, raw_gpu_w, phys_soc_w) {
                // M1–M4 path: both CPU & GPU stream from IOReport; scale proportionally if DVFS model exceeds physical PMIC draw.
                (Some(cw), Some(gw), Some(phys)) if cw + gw > phys && cw + gw > 0.0 => {
                    let scale = phys / (cw + gw);
                    (Some(cw * scale), Some(gw * scale))
                }
                (Some(cw), gw, _) => (Some(cw), gw),
                // M5+ path: IOReport CPU counter is batch-stalled; bound IOReport GPU model by physical GPU-bearing PMIC rails (`PPSR+PPTR`)
                // and derive CPU power from conservation of physical PMIC SoC power (`PPMR+PPSR+PPTR - GPU`).
                (None, Some(gw), Some(phys)) => {
                    let gpu_cap = avg_gpu_rails
                        .map(|rt| (rt - 0.70).max(gw.min(0.25)))
                        .unwrap_or_else(|| (phys - 0.4).max(0.1))
                        .min((phys - 0.3).max(0.05));
                    let cal_gpu = gw.min(gpu_cap).max(0.0);
                    let cal_cpu = (phys - cal_gpu).max(0.05);
                    (Some(cal_cpu), Some(cal_gpu))
                }
                (None, gw, _) => {
                    let cw = read_smc_dedicated_cpu_power(smc).or_else(|| {
                        let soc = avg_soc_w?;
                        let g = gw.unwrap_or(0.0);
                        Some((soc - g).max(0.1))
                    });
                    (cw, gw)
                }
            };

            let cur_ssd_w = read_smc_ssd_power(smc);
            let avg_ssd_w = avg_opt(self.prev_ssd_w, cur_ssd_w);

            self.prev_cpu_j = cur_cpu_j;
            self.prev_gpu_j = cur_gpu_j;
            self.prev_pmic = cur_pmic;
            self.prev_soc_w = cur_soc_w;
            self.prev_dcin_w = cur_dcin_w;
            self.prev_ssd_w = cur_ssd_w;
            self.prev_time = Instant::now();
            self.cached_cpu_w = cpu_w;
            self.cached_gpu_w = gpu_w;
            self.cached_dcin_w = avg_dcin_w;
            self.cached_ssd_w = avg_ssd_w;

            (cpu_w, gpu_w, avg_dcin_w, avg_ssd_w)
        }
    }

    fn resolve_system_power_watts(
        smc: Option<&SmcConnection>,
        dcin_w: Option<f32>,
        battery: Option<&BatteryMetrics>,
        cpu_w: Option<f32>,
        gpu_w: Option<f32>,
    ) -> Option<f32> {
        let silicon_sum = cpu_w.unwrap_or(0.0) + gpu_w.unwrap_or(0.0);
        match battery {
            // Desktop Macs: `PDTR` / `PD0R` is a real physical 12.5V DC bus current/voltage measurement — do not artificially inflate it.
            None => dcin_w
                .or_else(|| read_smc_system_total_rail(smc))
                .or_else(|| (silicon_sum > 0.0).then_some(silicon_sum)),
            Some(bat) if !bat.is_charging && bat.external_connected => dcin_w
                .or(bat.power_watts)
                .or_else(|| read_smc_system_total_rail(smc)),
            Some(bat) => bat
                .power_watts
                .or_else(|| read_smc_system_total_rail(smc))
                .map(|w| w.max(silicon_sum)),
        }
    }

    fn read_smc_ssd_temp(smc: Option<&SmcConnection>) -> Option<f32> {
        let smc = smc?;
        for &k in &["TH0a", "TH0b", "TH0x", "TN0D", "TN0P"] {
            if let Some(t) = smc.read_key_f32(k) {
                if (10.0..=115.0).contains(&t) {
                    return Some(t);
                }
            }
        }
        None
    }

    fn probe_smc_has_cpu_temp(smc: Option<&SmcConnection>) -> bool {
        let Some(smc) = smc else {
            return false;
        };
        for &k in &[
            "Tp01", "Tp05", "Tp09", "Tp0D", "Tp0H", "Tp0L", "Tp0P", "Tp0T", "TC0P", "TC0D", "TC0E",
        ] {
            if let Some(t) = smc.read_key_f32(k) {
                if (10.0..=115.0).contains(&t) {
                    return true;
                }
            }
        }
        false
    }

    impl SystemCollector {
        pub fn new() -> Self {
            Self::with_protected(Vec::new())
        }

        pub fn with_protected(extra_protected: Vec<String>) -> Self {
            let cpu = CpuCollector::new();
            let gpu = GpuCollector::new(cpu.chip_name().to_string());
            let disk = DiskCollector::new();
            let ram = RamCollector::with_protected(extra_protected);
            let net = NetCollector::new();
            let smc = SmcConnection::open();
            let smc_has_thermals = probe_smc_has_cpu_temp(smc.as_ref());
            let power = MacPowerSampler::new(smc.as_ref());

            Self {
                cpu,
                gpu,
                disk,
                ram,
                net,
                smc,
                smc_has_thermals,
                power,
                os: None,
                cached_thermals: ThermalSample::default(),
                last_thermal_poll: None,
                cached_battery: None,
                last_battery_poll: None,
                fan_override_count: 0,
            }
        }

        pub fn apply_fan_control(
            &mut self,
            snap: &SystemSnapshot,
            mode: FanControlMode,
        ) -> Result<String, String> {
            self.apply_fan_control_with_target(snap, mode, None)
        }

        pub fn apply_fan_control_with_target(
            &mut self,
            snap: &SystemSnapshot,
            mode: FanControlMode,
            target_pct_override: Option<u8>,
        ) -> Result<String, String> {
            let raw_max = match (snap.cpu.temp_c, snap.gpu.temp_c) {
                (Some(c), Some(g)) => Some(c.max(g)),
                (Some(c), None) => Some(c),
                (None, Some(g)) => Some(g),
                (None, None) => None,
            };
            // Always trigger >=92°C safety override from raw max die temp;
            // normal Smart/Game ramping uses combined CPU+GPU index (65% hotter + 35% cooler).
            let control_temp = if raw_max.map(|t| t >= 92.0).unwrap_or(false) {
                raw_max
            } else {
                super::combined_soc_temp_c(snap.cpu.temp_c, snap.gpu.temp_c)
            };
            let res = fan::apply_fan_control(
                self.smc.as_ref(),
                &snap.fan.fans,
                mode,
                control_temp,
                target_pct_override,
            );
            if res.is_ok() {
                self.fan_override_count = if matches!(mode, FanControlMode::Auto) {
                    0
                } else {
                    snap.fan.fans.len()
                };
            }
            res
        }

        pub fn restore_fans_auto(&mut self) {
            if self.fan_override_count > 0 {
                fan::restore_fans_auto(self.smc.as_ref(), self.fan_override_count);
                self.fan_override_count = 0;
            }
        }

        /// Use zero-allocation AppleSMC sensors whenever available, avoiding the ~2 MB
        /// IOHIDEventSystemClient XPC overhead unless SMC keys are unavailable on this Mac.
        fn poll_thermals(&mut self) -> ThermalSample {
            if self.smc_has_thermals {
                return ThermalSample {
                    cpu_c: None,
                    gpu_c: None,
                    ssd_c: read_smc_ssd_temp(self.smc.as_ref()),
                };
            }
            let stale = self
                .last_thermal_poll
                .map(|t| t.elapsed() >= Duration::from_secs(3))
                .unwrap_or(true);
            if stale {
                self.cached_thermals = sample_iohid_thermals();
                self.last_thermal_poll = Some(Instant::now());
            }
            self.cached_thermals
        }

        fn poll_battery(&mut self) -> Option<BatteryMetrics> {
            let stale = self
                .last_battery_poll
                .map(|t| t.elapsed() >= Duration::from_secs(5))
                .unwrap_or(true);
            if stale {
                self.cached_battery = battery::sample_battery();
                self.last_battery_poll = Some(Instant::now());
            }
            self.cached_battery.clone()
        }

        pub fn sample(&mut self, refresh_processes: bool) -> SystemSnapshot {
            let thermals = self.poll_thermals();
            let (cpu_w, gpu_w, dcin_w, ssd_w) = self.power.sample(self.smc.as_ref());
            let cpu = self.cpu.sample(self.smc.as_ref(), thermals.cpu_c, cpu_w);
            let gpu = self.gpu.sample(self.smc.as_ref(), thermals.gpu_c, gpu_w);
            let disk = self.disk.sample(thermals.ssd_c, ssd_w);
            let ram = self.ram.sample_ram();
            let battery = self.poll_battery();
            let system_power_watts = resolve_system_power_watts(
                self.smc.as_ref(),
                dcin_w,
                battery.as_ref(),
                cpu.power_watts,
                gpu.power_watts,
            );
            let fan = fan::sample_fans(self.smc.as_ref());
            let net = self.net.sample();

            let os = self
                .os
                .get_or_insert_with(|| {
                    let cpu_sum = match (cpu.p_core_count, cpu.e_core_count) {
                        (Some(p), Some(e)) => {
                            format!("{} ({} cores: {}P+{}E)", cpu.chip_name, cpu.core_count, p, e)
                        }
                        _ => format!("{} ({} cores)", cpu.chip_name, cpu.core_count),
                    };
                    collect_os_info(cpu_sum, ram.total_bytes, cpu.uptime_secs)
                })
                .clone();

            let (top_processes, listening_ports) = if refresh_processes {
                self.ram.sample_processes_and_ports()
            } else {
                (Vec::new(), Vec::new())
            };

            SystemSnapshot {
                os,
                cpu,
                gpu,
                disk,
                ram,
                battery,
                system_power_watts,
                fan,
                net,
                top_processes,
                listening_ports,
            }
        }

        /// Update an existing snapshot in place — zero process scanning unless explicitly requested.
        pub fn update_in_place(&mut self, snap: &mut SystemSnapshot, refresh_processes: bool) {
            let thermals = self.poll_thermals();
            let (cpu_w, gpu_w, dcin_w, ssd_w) = self.power.sample(self.smc.as_ref());
            snap.cpu = self.cpu.sample(self.smc.as_ref(), thermals.cpu_c, cpu_w);
            snap.gpu = self.gpu.sample(self.smc.as_ref(), thermals.gpu_c, gpu_w);
            snap.disk = self.disk.sample(thermals.ssd_c, ssd_w);
            snap.ram = self.ram.sample_ram();
            snap.battery = self.poll_battery();
            snap.system_power_watts = resolve_system_power_watts(
                self.smc.as_ref(),
                dcin_w,
                snap.battery.as_ref(),
                snap.cpu.power_watts,
                snap.gpu.power_watts,
            );
            snap.fan = fan::sample_fans(self.smc.as_ref());
            snap.net = self.net.sample();

            if refresh_processes {
                let (procs, ports) = self.ram.sample_processes_and_ports();
                snap.top_processes = procs;
                snap.listening_ports = ports;
            }
        }
    }

    impl Drop for SystemCollector {
        fn drop(&mut self) {
            self.restore_fans_auto();
        }
    }
}

#[cfg(target_os = "macos")]
pub use macos_collector::SystemCollector;
