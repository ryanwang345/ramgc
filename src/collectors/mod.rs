pub mod cpu;
pub mod disk;
pub mod fan;
pub mod gpu;
pub mod iokit;
pub mod net;
pub mod ram;
pub mod smc;

use crate::collectors::cpu::CpuCollector;
use crate::collectors::disk::DiskCollector;
use crate::collectors::gpu::GpuCollector;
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
        let cpu = CpuCollector::new();
        let gpu = GpuCollector::new(cpu.chip_name().to_string());
        let disk = DiskCollector::new();
        let ram = RamCollector::new();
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

    pub fn sample(&mut self, include_processes: bool) -> SystemSnapshot {
        let cpu = self.cpu.sample(self.smc.as_ref());
        let gpu = self.gpu.sample();
        let disk = self.disk.sample();
        let ram = self.ram.sample_ram();
        let fan = fan::sample_fans(self.smc.as_ref());
        let net = self.net.sample();
        let top_processes = if include_processes {
            self.ram.sample_processes()
        } else {
            Vec::new()
        };

        SystemSnapshot {
            cpu,
            gpu,
            disk,
            ram,
            fan,
            net,
            top_processes,
        }
    }
}
