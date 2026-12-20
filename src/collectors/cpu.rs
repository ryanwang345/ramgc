use crate::collectors::iokit::{sysctl_string, sysctl_val};
use crate::collectors::smc::SmcConnection;
use crate::state::{CpuMetrics, ThermalState};
use mach2::kern_return::KERN_SUCCESS;
use mach2::message::mach_msg_type_number_t;
use mach2::port::mach_port_t;
use mach2::traps::mach_task_self;
use mach2::vm::mach_vm_deallocate;
use mach2::vm_types::{mach_vm_address_t, mach_vm_size_t, natural_t};
use std::time::{SystemTime, UNIX_EPOCH};

const PROCESSOR_CPU_LOAD_INFO: i32 = 2;
const CPU_STATE_USER: usize = 0;
const CPU_STATE_SYSTEM: usize = 1;
const CPU_STATE_IDLE: usize = 2;
const CPU_STATE_NICE: usize = 3;
const CPU_STATE_MAX: usize = 4;

extern "C" {
    fn mach_host_self() -> mach_port_t;
    fn host_processor_info(
        host: mach_port_t,
        flavor: i32,
        out_processor_count: *mut natural_t,
        out_processor_info: *mut *mut i32,
        out_processor_info_cnt: *mut mach_msg_type_number_t,
    ) -> i32;
}

#[repr(C)]
#[derive(Default)]
struct BootTimeVal {
    tv_sec: i64,
    tv_usec: i32,
}

pub struct CpuCollector {
    chip_name: String,
    core_count: usize,
    p_core_count: Option<usize>,
    e_core_count: Option<usize>,
    prev_core_ticks: Option<Vec<(u64, u64, u64, u64)>>,
}

impl CpuCollector {
    pub fn new() -> Self {
        let chip_name = sysctl_string("machdep.cpu.brand_string")
            .unwrap_or_else(|| "Apple Silicon".to_string());
        let core_count = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        let p_core_count = sysctl_val::<i32>("hw.perflevel0.physicalcpu")
            .filter(|&n| n > 0)
            .map(|n| n as usize);
        let e_core_count = sysctl_val::<i32>("hw.perflevel1.physicalcpu")
            .filter(|&n| n > 0)
            .map(|n| n as usize);
        let prev_core_ticks = read_per_core_cpu_ticks();
        Self {
            chip_name,
            core_count,
            p_core_count,
            e_core_count,
            prev_core_ticks,
        }
    }

    pub fn chip_name(&self) -> &str {
        &self.chip_name
    }

    pub fn sample(
        &mut self,
        smc: Option<&SmcConnection>,
        iohid_cpu_temp: Option<f32>,
        power_watts: Option<f32>,
    ) -> CpuMetrics {
        let mut per_core_pct = vec![0.0f32; self.core_count];
        let (user_pct, system_pct, idle_pct) =
            match (self.prev_core_ticks.as_ref(), read_per_core_cpu_ticks()) {
                (Some(prev), Some(cur)) if prev.len() == cur.len() => {
                    let mut sum_u = 0u64;
                    let mut sum_s = 0u64;
                    let mut sum_i = 0u64;
                    per_core_pct.clear();
                    per_core_pct.reserve(cur.len());

                    for (p, c) in prev.iter().zip(cur.iter()) {
                        let du = c.0.saturating_sub(p.0) + c.3.saturating_sub(p.3);
                        let ds = c.1.saturating_sub(p.1);
                        let di = c.2.saturating_sub(p.2);
                        sum_u += du;
                        sum_s += ds;
                        sum_i += di;
                        let ct = (du + ds + di) as f64;
                        let busy = if ct > 0.0 {
                            ((du + ds) as f64 / ct * 100.0).clamp(0.0, 100.0) as f32
                        } else {
                            0.0
                        };
                        per_core_pct.push(busy);
                    }
                    self.prev_core_ticks = Some(cur);

                    let total = (sum_u + sum_s + sum_i) as f64;
                    if total > 0.0 {
                        let u = (sum_u as f64 / total * 100.0) as f32;
                        let s = (sum_s as f64 / total * 100.0) as f32;
                        let i = (100.0 - u - s).max(0.0);
                        (u, s, i)
                    } else {
                        (0.0, 0.0, 100.0)
                    }
                }
                (_, Some(cur)) => {
                    per_core_pct.resize(cur.len(), 0.0);
                    self.prev_core_ticks = Some(cur);
                    (0.0, 0.0, 100.0)
                }
                _ => (0.0, 0.0, 100.0),
            };

        let temp_c = read_smc_cpu_temp(smc).or(iohid_cpu_temp);
        let thermal_state = detect_thermal_state(temp_c);
        let load_avg = read_load_avg();
        let uptime_secs = read_uptime_secs();

        CpuMetrics {
            chip_name: self.chip_name.clone(),
            user_pct,
            system_pct,
            idle_pct,
            temp_c,
            power_watts,
            thermal_state,
            core_count: self.core_count,
            p_core_count: self.p_core_count,
            e_core_count: self.e_core_count,
            per_core_pct,
            load_avg,
            uptime_secs,
        }
    }
}

fn read_per_core_cpu_ticks() -> Option<Vec<(u64, u64, u64, u64)>> {
    unsafe {
        let mut num_cpus: natural_t = 0;
        let mut info_ptr: *mut i32 = std::ptr::null_mut();
        let mut info_cnt: mach_msg_type_number_t = 0;
        let kr = host_processor_info(
            mach_host_self(),
            PROCESSOR_CPU_LOAD_INFO,
            &mut num_cpus,
            &mut info_ptr,
            &mut info_cnt,
        );
        if kr != KERN_SUCCESS || info_ptr.is_null() {
            return None;
        }
        let slice = std::slice::from_raw_parts(info_ptr, info_cnt as usize);
        let mut out = Vec::with_capacity(num_cpus as usize);
        for cpu in 0..(num_cpus as usize) {
            let base = cpu * CPU_STATE_MAX;
            if base + CPU_STATE_NICE < slice.len() {
                out.push((
                    slice[base + CPU_STATE_USER] as u32 as u64,
                    slice[base + CPU_STATE_SYSTEM] as u32 as u64,
                    slice[base + CPU_STATE_IDLE] as u32 as u64,
                    slice[base + CPU_STATE_NICE] as u32 as u64,
                ));
            }
        }
        let byte_size = (info_cnt as usize * std::mem::size_of::<i32>()) as mach_vm_size_t;
        mach_vm_deallocate(mach_task_self(), info_ptr as mach_vm_address_t, byte_size);
        Some(out)
    }
}

fn detect_thermal_state(temp_c: Option<f32>) -> ThermalState {
    if let Some(level) = sysctl_val::<i32>("machdep.xcpm.cpu_thermal_level") {
        if level >= 80 {
            return ThermalState::Critical;
        } else if level >= 50 {
            return ThermalState::Serious;
        } else if level >= 20 {
            return ThermalState::Fair;
        }
    }
    match temp_c {
        Some(t) if t >= 95.0 => ThermalState::Critical,
        Some(t) if t >= 85.0 => ThermalState::Serious,
        Some(t) if t >= 72.0 => ThermalState::Fair,
        _ => ThermalState::Nominal,
    }
}

fn read_load_avg() -> [f64; 3] {
    let mut avg = [0.0f64; 3];
    let n = unsafe { libc::getloadavg(avg.as_mut_ptr(), 3) };
    if n == 3 {
        avg
    } else {
        [0.0, 0.0, 0.0]
    }
}

fn read_uptime_secs() -> u64 {
    let Some(bt) = sysctl_val::<BootTimeVal>("kern.boottime") else {
        return 0;
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    now.saturating_sub(bt.tv_sec).max(0) as u64
}

fn read_smc_cpu_temp(smc: Option<&SmcConnection>) -> Option<f32> {
    let smc = smc?;
    const KEYS: &[&str] = &[
        "Tp01", "Tp05", "Tp09", "Tp0D", "Tp0H", "Tp0L", "Tp0P", "Tp0T", "TC0P", "TC0D", "TC0E",
    ];
    let mut sum = 0.0f32;
    let mut count = 0usize;
    for &k in KEYS {
        if let Some(t) = smc.read_key_f32(k) {
            if (10.0..=115.0).contains(&t) {
                sum += t;
                count += 1;
            }
        }
    }
    if count > 0 {
        Some(sum / count as f32)
    } else {
        None
    }
}
