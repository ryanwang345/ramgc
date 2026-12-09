pub mod linux_parse;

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
    pub use super::linux::{derive_app_group, inspect_process, RamCollector};
}
#[cfg(target_os = "linux")]
pub use linux::SystemCollector;

#[cfg(target_os = "macos")]
mod macos_collector {
    use crate::collectors::cpu::CpuCollector;
    use crate::collectors::disk::DiskCollector;
    use crate::collectors::gpu::GpuCollector;
    use crate::collectors::iokit::sample_iohid_thermals;
    use crate::collectors::net::NetCollector;
    use crate::collectors::ram::RamCollector;
    use crate::collectors::smc::SmcConnection;
    use crate::collectors::{battery, fan};
    use crate::state::SystemSnapshot;

    pub struct SystemCollector {
        cpu: CpuCollector,
        gpu: GpuCollector,
        disk: DiskCollector,
        pub ram: RamCollector,
        net: NetCollector,
        smc: Option<SmcConnection>,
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

            Self {
                cpu,
                gpu,
                disk,
                ram,
                net,
                smc,
            }
        }

        pub fn sample(&mut self, refresh_processes: bool) -> SystemSnapshot {
            let thermals = sample_iohid_thermals();
            let cpu = self.cpu.sample(self.smc.as_ref(), thermals.cpu_c);
            let gpu = self.gpu.sample(self.smc.as_ref(), thermals.gpu_c);
            let disk = self.disk.sample(thermals.ssd_c);
            let ram = self.ram.sample_ram();
            let battery = battery::sample_battery();
            let fan = fan::sample_fans(self.smc.as_ref());
            let net = self.net.sample();

            let (top_processes, listening_ports) = if refresh_processes {
                self.ram.sample_processes_and_ports()
            } else {
                (Vec::new(), Vec::new())
            };

            SystemSnapshot {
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
            let thermals = sample_iohid_thermals();
            snap.cpu = self.cpu.sample(self.smc.as_ref(), thermals.cpu_c);
            snap.gpu = self.gpu.sample(self.smc.as_ref(), thermals.gpu_c);
            snap.disk = self.disk.sample(thermals.ssd_c);
            snap.ram = self.ram.sample_ram();
            snap.battery = battery::sample_battery();
            snap.fan = fan::sample_fans(self.smc.as_ref());
            snap.net = self.net.sample();

            if refresh_processes {
                let (procs, ports) = self.ram.sample_processes_and_ports();
                snap.top_processes = procs;
                snap.listening_ports = ports;
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub use macos_collector::SystemCollector;
