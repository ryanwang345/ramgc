//! OS-specific telemetry collectors behind a unified [`SystemCollector`] facade.
//!
//! - **macOS**: native `IOKit`, `AppleSMC`, `Mach` host stats, and `libproc` (zero external shells
//!   except a 2s-cached `/bin/ps` for cross-user `root` process visibility without `sudo`).
//! - **Linux**: pure `/proc` and `/sys` readers (`linux/` + pure parsers in `linux_parse.rs`).

pub mod linux_parse;
pub mod osinfo;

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
    use crate::collectors::iokit::{sample_iohid_thermals, ThermalSample};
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
        os: Option<OsInfo>,
        cached_thermals: ThermalSample,
        last_thermal_poll: Option<Instant>,
        cached_battery: Option<BatteryMetrics>,
        last_battery_poll: Option<Instant>,
        fan_override_count: usize,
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

            Self {
                cpu,
                gpu,
                disk,
                ram,
                net,
                smc,
                smc_has_thermals,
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
            let cpu = self.cpu.sample(self.smc.as_ref(), thermals.cpu_c);
            let gpu = self.gpu.sample(self.smc.as_ref(), thermals.gpu_c);
            let disk = self.disk.sample(thermals.ssd_c);
            let ram = self.ram.sample_ram();
            let battery = self.poll_battery();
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
                fan,
                net,
                top_processes,
                listening_ports,
            }
        }

        /// Update an existing snapshot in place — zero process scanning unless explicitly requested.
        pub fn update_in_place(&mut self, snap: &mut SystemSnapshot, refresh_processes: bool) {
            let thermals = self.poll_thermals();
            snap.cpu = self.cpu.sample(self.smc.as_ref(), thermals.cpu_c);
            snap.gpu = self.gpu.sample(self.smc.as_ref(), thermals.gpu_c);
            snap.disk = self.disk.sample(thermals.ssd_c);
            snap.ram = self.ram.sample_ram();
            snap.battery = self.poll_battery();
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
