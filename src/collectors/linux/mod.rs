//! Linux [`SystemCollector`] orchestrator backed by `/proc` and `/sys`.
//!
//! Submodules mirror the macOS collector layout:
//! - [`metrics`]: CPU, GPU, Disk, Network, Battery, and `hwmon` PWM fan control
//! - [`ram`]: RAM pressure/PSI, process table, port ownership, and dev-junk scanner

mod metrics;
mod ram;

pub use ram::{derive_app_group, inspect_process, purge_memory_cache, scan_dev_junk, RamCollector};

use crate::collectors::osinfo::collect_os_info;
use crate::state::{BatteryMetrics, FanControlMode, OsInfo, SystemSnapshot};
use metrics::{
    apply_linux_fan_control, read_linux_system_power, sample_linux_battery, sample_linux_fans,
    LinuxCpuCollector, LinuxDiskCollector, LinuxGpuCollector, LinuxNetCollector,
};
use std::time::{Duration, Instant};

pub struct SystemCollector {
    cpu: LinuxCpuCollector,
    gpu: LinuxGpuCollector,
    disk: LinuxDiskCollector,
    pub ram: RamCollector,
    net: LinuxNetCollector,
    os: Option<OsInfo>,
    cached_battery: Option<BatteryMetrics>,
    last_battery_poll: Option<Instant>,
    fan_override_active: bool,
}

impl SystemCollector {
    pub fn new() -> Self {
        Self::with_protected(Vec::new())
    }

    pub fn with_protected(extra_protected: Vec<String>) -> Self {
        Self {
            cpu: LinuxCpuCollector::new(),
            gpu: LinuxGpuCollector::new(),
            disk: LinuxDiskCollector::new(),
            ram: RamCollector::with_protected(extra_protected),
            net: LinuxNetCollector::new(),
            os: None,
            cached_battery: None,
            last_battery_poll: None,
            fan_override_active: false,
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
        let res = apply_linux_fan_control(mode, max_temp);
        if res.is_ok() {
            self.fan_override_active = !matches!(mode, FanControlMode::Auto);
        }
        res
    }

    pub fn restore_fans_auto(&mut self) {
        if self.fan_override_active {
            let _ = apply_linux_fan_control(FanControlMode::Auto, None);
            self.fan_override_active = false;
        }
    }

    fn poll_battery(&mut self) -> Option<BatteryMetrics> {
        let stale = self
            .last_battery_poll
            .map(|t| t.elapsed() >= Duration::from_secs(5))
            .unwrap_or(true);
        if stale {
            self.cached_battery = sample_linux_battery();
            self.last_battery_poll = Some(Instant::now());
        }
        self.cached_battery.clone()
    }

    pub fn sample(&mut self, refresh_processes: bool) -> SystemSnapshot {
        let cpu = self.cpu.sample();
        let gpu = self.gpu.sample();
        let disk = self.disk.sample();
        let ram = self.ram.sample_ram();
        let battery = self.poll_battery();
        let system_power_watts =
            read_linux_system_power(battery.as_ref(), cpu.power_watts, gpu.power_watts);
        let fan = sample_linux_fans();
        let net = self.net.sample();

        let os = self
            .os
            .get_or_insert_with(|| {
                let cpu_sum = format!("{} ({} cores)", cpu.chip_name, cpu.core_count);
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

    pub fn update_in_place(&mut self, snap: &mut SystemSnapshot, refresh_processes: bool) {
        snap.cpu = self.cpu.sample();
        snap.gpu = self.gpu.sample();
        snap.disk = self.disk.sample();
        snap.ram = self.ram.sample_ram();
        snap.battery = self.poll_battery();
        snap.system_power_watts = read_linux_system_power(
            snap.battery.as_ref(),
            snap.cpu.power_watts,
            snap.gpu.power_watts,
        );
        snap.fan = sample_linux_fans();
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

