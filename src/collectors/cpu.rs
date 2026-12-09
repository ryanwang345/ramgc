use crate::collectors::iokit::sysctl_string;
use crate::collectors::smc::SmcConnection;
use crate::state::CpuMetrics;
use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_foundation_sys::array::CFArrayRef;
use core_foundation_sys::base::{kCFAllocatorDefault, CFAllocatorRef, CFTypeRef};
use core_foundation_sys::string::CFStringRef;
use mach2::kern_return::KERN_SUCCESS;
use mach2::message::mach_msg_type_number_t;
use mach2::port::mach_port_t;
use mach2::traps::mach_task_self;
use mach2::vm::mach_vm_deallocate;
use mach2::vm_types::{mach_vm_address_t, mach_vm_size_t, natural_t};
use std::ffi::{c_void, CString};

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

pub struct CpuCollector {
    chip_name: String,
    core_count: usize,
    prev_ticks: Option<(u64, u64, u64, u64)>,
}

impl CpuCollector {
    pub fn new() -> Self {
        let chip_name = sysctl_string("machdep.cpu.brand_string")
            .unwrap_or_else(|| "Apple Silicon".to_string());
        let core_count = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        let prev_ticks = read_total_cpu_ticks();
        Self {
            chip_name,
            core_count,
            prev_ticks,
        }
    }

    pub fn chip_name(&self) -> &str {
        &self.chip_name
    }

    pub fn sample(&mut self, smc: Option<&SmcConnection>) -> CpuMetrics {
        let (user_pct, system_pct, idle_pct) = match (self.prev_ticks, read_total_cpu_ticks()) {
            (Some((pu, ps, pi, pn)), Some((cu, cs, ci, cn))) => {
                self.prev_ticks = Some((cu, cs, ci, cn));
                let du = cu.saturating_sub(pu) + cn.saturating_sub(pn);
                let ds = cs.saturating_sub(ps);
                let di = ci.saturating_sub(pi);
                let total = (du + ds + di) as f64;
                if total > 0.0 {
                    let u = (du as f64 / total * 100.0) as f32;
                    let s = (ds as f64 / total * 100.0) as f32;
                    let i = (100.0 - u - s).max(0.0);
                    (u, s, i)
                } else {
                    (0.0, 0.0, 100.0)
                }
            }
            (_, Some(cur)) => {
                self.prev_ticks = Some(cur);
                (0.0, 0.0, 100.0)
            }
            _ => (0.0, 0.0, 100.0),
        };

        let temp_c = read_apple_silicon_temp().or_else(|| read_smc_cpu_temp(smc));

        CpuMetrics {
            chip_name: self.chip_name.clone(),
            user_pct,
            system_pct,
            idle_pct,
            temp_c,
            core_count: self.core_count,
        }
    }
}

fn read_total_cpu_ticks() -> Option<(u64, u64, u64, u64)> {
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
        let mut user = 0u64;
        let mut system = 0u64;
        let mut idle = 0u64;
        let mut nice = 0u64;
        for cpu in 0..(num_cpus as usize) {
            let base = cpu * CPU_STATE_MAX;
            if base + CPU_STATE_NICE < slice.len() {
                user += slice[base + CPU_STATE_USER] as u32 as u64;
                system += slice[base + CPU_STATE_SYSTEM] as u32 as u64;
                idle += slice[base + CPU_STATE_IDLE] as u32 as u64;
                nice += slice[base + CPU_STATE_NICE] as u32 as u64;
            }
        }
        let byte_size = (info_cnt as usize * std::mem::size_of::<i32>()) as mach_vm_size_t;
        mach_vm_deallocate(mach_task_self(), info_ptr as mach_vm_address_t, byte_size);
        Some((user, system, idle, nice))
    }
}

fn read_smc_cpu_temp(smc: Option<&SmcConnection>) -> Option<f32> {
    let smc = smc?;
    // Common Apple Silicon & Intel CPU thermal SMC keys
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

/// Read Apple Silicon SoC thermal sensors dynamically via IOHIDEventSystemClient (no private link dependency).
fn read_apple_silicon_temp() -> Option<f32> {
    type FnCreate = unsafe extern "C" fn(CFAllocatorRef) -> CFTypeRef;
    type FnSetMatching = unsafe extern "C" fn(CFTypeRef, CFDictionaryRef);
    type FnCopyServices = unsafe extern "C" fn(CFTypeRef) -> CFArrayRef;
    type FnCopyProp = unsafe extern "C" fn(CFTypeRef, CFStringRef) -> CFTypeRef;
    type FnCopyEvent = unsafe extern "C" fn(CFTypeRef, i64, i32, i64) -> CFTypeRef;
    type FnGetFloat = unsafe extern "C" fn(CFTypeRef, u32) -> f64;

    unsafe fn sym<T>(name: &str) -> Option<T> {
        let c = CString::new(name).ok()?;
        let ptr = libc::dlsym(libc::RTLD_DEFAULT, c.as_ptr());
        if ptr.is_null() {
            None
        } else {
            Some(std::mem::transmute_copy(&ptr))
        }
    }

    unsafe {
        let create: FnCreate = sym("IOHIDEventSystemClientCreate")?;
        let set_matching: FnSetMatching = sym("IOHIDEventSystemClientSetMatching")?;
        let copy_services: FnCopyServices = sym("IOHIDEventSystemClientCopyServices")?;
        let copy_prop: FnCopyProp = sym("IOHIDServiceClientCopyProperty")?;
        let copy_event: FnCopyEvent = sym("IOHIDServiceClientCopyEvent")?;
        let get_float: FnGetFloat = sym("IOHIDEventGetFloatValue")?;

        let client_raw = create(kCFAllocatorDefault);
        if client_raw.is_null() {
            return None;
        }
        let _client = CFType::wrap_under_create_rule(client_raw);

        let matching = CFDictionary::from_CFType_pairs(&[
            (
                CFString::new("PrimaryUsagePage"),
                CFNumber::from(0xff00i32).as_CFType(),
            ),
            (
                CFString::new("PrimaryUsage"),
                CFNumber::from(5i32).as_CFType(),
            ),
        ]);
        set_matching(client_raw, matching.as_concrete_TypeRef());

        let services_raw = copy_services(client_raw);
        if services_raw.is_null() {
            return None;
        }
        let services: CFArray<*const c_void> = CFArray::wrap_under_create_rule(services_raw);
        let prod_key = CFString::new("Product");

        const K_IOHID_EVENT_TYPE_TEMPERATURE: i64 = 15;
        const TEMPERATURE_FIELD: u32 = (15u32) << 16;

        let mut preferred_sum = 0.0f64;
        let mut preferred_cnt = 0usize;
        let mut fallback_sum = 0.0f64;
        let mut fallback_cnt = 0usize;

        for i in 0..services.len() {
            let Some(svc_ptr) = services.get(i) else {
                continue;
            };
            let svc = *svc_ptr as CFTypeRef;
            if svc.is_null() {
                continue;
            }
            let event_raw = copy_event(svc, K_IOHID_EVENT_TYPE_TEMPERATURE, 0, 0);
            if event_raw.is_null() {
                continue;
            }
            let _event = CFType::wrap_under_create_rule(event_raw);
            let temp = get_float(event_raw, TEMPERATURE_FIELD);
            if !(10.0..=115.0).contains(&temp) {
                continue;
            }

            let mut is_cpu_sensor = false;
            let prop_raw = copy_prop(svc, prod_key.as_concrete_TypeRef());
            if !prop_raw.is_null() {
                let prop = CFType::wrap_under_create_rule(prop_raw);
                if let Some(s) = prop.downcast::<CFString>() {
                    let name = s.to_string();
                    if name.contains("tdie")
                        || name.contains("SOC MTR")
                        || name.contains("pACC")
                        || name.contains("eACC")
                    {
                        is_cpu_sensor = true;
                    }
                }
            }

            if is_cpu_sensor {
                preferred_sum += temp;
                preferred_cnt += 1;
            } else {
                fallback_sum += temp;
                fallback_cnt += 1;
            }
        }

        if preferred_cnt > 0 {
            Some((preferred_sum / preferred_cnt as f64) as f32)
        } else if fallback_cnt > 0 {
            Some((fallback_sum / fallback_cnt as f64) as f32)
        } else {
            None
        }
    }
}
