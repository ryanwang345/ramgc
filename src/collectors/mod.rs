pub mod battery;
pub mod cpu;
pub mod disk;
pub mod fan;
pub mod gpu;
pub mod iokit;
pub mod net;
pub mod ports;
pub mod ram;
pub mod smc;

use crate::collectors::cpu::CpuCollector;
use crate::collectors::disk::DiskCollector;
use crate::collectors::gpu::GpuCollector;
use crate::collectors::iokit::sample_iohid_thermals;
use crate::collectors::net::NetCollector;
use crate::collectors::ram::RamCollector;
use crate::collectors::smc::SmcConnection;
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
