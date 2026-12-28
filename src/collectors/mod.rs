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

/// Shared smart-cooling thermal curve (percentage `25..=100` from max silicon °C).
/// Single source of truth used by both macOS AppleSMC and Linux `hwmon` PWM fan controllers.
pub fn smart_curve_pct(max_temp_c: Option<f32>) -> u8 {
    let Some(t) = max_temp_c else {
        return 45;
    };
    if t <= 48.0 {
        25
    } else if t >= 80.0 {
        100
    } else {
        // Smooth linear ramp 25% -> 100% across 48°C..80°C
        let frac = (t - 48.0) / (80.0 - 48.0);
        (25.0 + frac * 75.0).round().clamp(25.0, 100.0) as u8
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
    pub use super::linux::{derive_app_group, inspect_process, RamCollector};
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
            let max_temp = match (snap.cpu.temp_c, snap.gpu.temp_c) {
                (Some(c), Some(g)) => Some(c.max(g)),
                (Some(c), None) => Some(c),
                (None, Some(g)) => Some(g),
                (None, None) => None,
            };
            let res = fan::apply_fan_control(self.smc.as_ref(), &snap.fan.fans, mode, max_temp);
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
