#![allow(non_camel_case_types, non_upper_case_globals)]

use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::data::CFData;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef, CFMutableDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_foundation_sys::array::CFArrayRef;
use core_foundation_sys::base::{kCFAllocatorDefault, CFAllocatorRef, CFTypeRef};
use core_foundation_sys::dictionary::CFDictionaryGetValue;
use core_foundation_sys::string::CFStringRef;
use std::ffi::{c_char, c_void, CString};
use std::sync::OnceLock;

pub type mach_port_t = u32;
pub type io_object_t = mach_port_t;
pub type io_iterator_t = io_object_t;
pub type io_registry_entry_t = io_object_t;
pub type io_service_t = io_object_t;
pub type io_connect_t = io_object_t;
pub type kern_return_t = i32;

pub const KERN_SUCCESS: kern_return_t = 0;
pub const kIOMainPortDefault: mach_port_t = 0;

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    pub fn IOServiceMatching(name: *const c_char) -> CFMutableDictionaryRef;
    pub fn IOServiceGetMatchingServices(
        main_port: mach_port_t,
        matching: CFDictionaryRef,
        existing: *mut io_iterator_t,
    ) -> kern_return_t;
    pub fn IOIteratorNext(iterator: io_iterator_t) -> io_object_t;
    pub fn IORegistryEntryCreateCFProperties(
        entry: io_registry_entry_t,
        properties: *mut CFMutableDictionaryRef,
        allocator: CFAllocatorRef,
        options: u32,
    ) -> kern_return_t;
    pub fn IORegistryEntryCreateCFProperty(
        entry: io_registry_entry_t,
        key: CFStringRef,
        allocator: CFAllocatorRef,
        options: u32,
    ) -> CFTypeRef;
    pub fn IOServiceOpen(
        service: io_service_t,
        owning_task: mach_port_t,
        conn_type: u32,
        connect: *mut io_connect_t,
    ) -> kern_return_t;
    pub fn IOServiceClose(connect: io_connect_t) -> kern_return_t;
    pub fn IOConnectCallStructMethod(
        connection: io_connect_t,
        selector: u32,
        input_struct: *const c_void,
        input_struct_cnt: usize,
        output_struct: *mut c_void,
        output_struct_cnt: *mut usize,
    ) -> kern_return_t;
    pub fn IOObjectRelease(object: io_object_t) -> kern_return_t;
}

/// Iterate over all IOKit services matching `class_name` and invoke `f` with each entry's properties.
pub fn for_each_service_properties<F>(class_name: &str, mut f: F)
where
    F: FnMut(&CFDictionary<CFString, CFType>),
{
    let Ok(c_name) = CString::new(class_name) else {
        return;
    };
    unsafe {
        let matching = IOServiceMatching(c_name.as_ptr());
        if matching.is_null() {
            return;
        }
        let mut iter: io_iterator_t = 0;
        let kr = IOServiceGetMatchingServices(
            kIOMainPortDefault,
            matching as CFDictionaryRef,
            &mut iter,
        );
        if kr != KERN_SUCCESS {
            return;
        }
        loop {
            let entry = IOIteratorNext(iter);
            if entry == 0 {
                break;
            }
            let mut props_ref: CFMutableDictionaryRef = std::ptr::null_mut();
            let kr_props =
                IORegistryEntryCreateCFProperties(entry, &mut props_ref, kCFAllocatorDefault, 0);
            if kr_props == KERN_SUCCESS && !props_ref.is_null() {
                let dict: CFDictionary<CFString, CFType> =
                    CFDictionary::wrap_under_create_rule(props_ref as CFDictionaryRef);
                f(&dict);
            }
            IOObjectRelease(entry);
        }
        IOObjectRelease(iter);
    }
}

/// Fetch only a single named sub-dictionary property from matching IOKit services
/// (e.g. `PerformanceStatistics`), avoiding deserializing the entire IORegistry tree on every tick.
pub fn for_each_service_property_dict<F>(class_name: &str, prop_key: &str, mut f: F)
where
    F: FnMut(&CFDictionary<CFString, CFType>),
{
    let Ok(c_name) = CString::new(class_name) else {
        return;
    };
    let cf_key = CFString::new(prop_key);
    unsafe {
        let matching = IOServiceMatching(c_name.as_ptr());
        if matching.is_null() {
            return;
        }
        let mut iter: io_iterator_t = 0;
        let kr = IOServiceGetMatchingServices(
            kIOMainPortDefault,
            matching as CFDictionaryRef,
            &mut iter,
        );
        if kr != KERN_SUCCESS {
            return;
        }
        loop {
            let entry = IOIteratorNext(iter);
            if entry == 0 {
                break;
            }
            let raw = IORegistryEntryCreateCFProperty(
                entry,
                cf_key.as_concrete_TypeRef(),
                kCFAllocatorDefault,
                0,
            );
            if !raw.is_null() {
                let cf_val = CFType::wrap_under_create_rule(raw);
                if let Some(sub) = cf_val.downcast::<CFDictionary>() {
                    let typed: CFDictionary<CFString, CFType> =
                        CFDictionary::wrap_under_get_rule(sub.as_concrete_TypeRef());
                    f(&typed);
                }
            }
            IOObjectRelease(entry);
        }
        IOObjectRelease(iter);
    }
}

pub fn cf_dict_get_raw(dict: &CFDictionary<CFString, CFType>, key: &str) -> Option<CFTypeRef> {
    let cf_key = CFString::new(key);
    let ptr = unsafe {
        CFDictionaryGetValue(
            dict.as_concrete_TypeRef(),
            cf_key.as_concrete_TypeRef() as *const c_void,
        )
    };
    if ptr.is_null() {
        None
    } else {
        Some(ptr)
    }
}

pub fn cf_dict_get_i64(dict: &CFDictionary<CFString, CFType>, key: &str) -> Option<i64> {
    let raw = cf_dict_get_raw(dict, key)?;
    let cf_type = unsafe { CFType::wrap_under_get_rule(raw) };
    if let Some(num) = cf_type.downcast::<CFNumber>() {
        return num.to_i64();
    }
    if let Some(data) = cf_type.downcast::<CFData>() {
        let bytes = data.bytes();
        if bytes.len() >= 4 {
            return Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as i64);
        }
    }
    None
}

pub fn cf_dict_get_bool(dict: &CFDictionary<CFString, CFType>, key: &str) -> Option<bool> {
    let raw = cf_dict_get_raw(dict, key)?;
    let cf_type = unsafe { CFType::wrap_under_get_rule(raw) };
    cf_type.downcast::<CFBoolean>().map(bool::from)
}

pub fn cf_dict_get_string(dict: &CFDictionary<CFString, CFType>, key: &str) -> Option<String> {
    let raw = cf_dict_get_raw(dict, key)?;
    let cf_type = unsafe { CFType::wrap_under_get_rule(raw) };
    Some(cf_type.downcast::<CFString>()?.to_string())
}

pub fn cf_dict_get_bytes(dict: &CFDictionary<CFString, CFType>, key: &str) -> Option<Vec<u8>> {
    let raw = cf_dict_get_raw(dict, key)?;
    let cf_type = unsafe { CFType::wrap_under_get_rule(raw) };
    Some(cf_type.downcast::<CFData>()?.bytes().to_vec())
}

pub fn cf_dict_get_u32_array(dict: &CFDictionary<CFString, CFType>, key: &str) -> Vec<u32> {
    let Some(raw) = cf_dict_get_raw(dict, key) else {
        return Vec::new();
    };
    let cf_type = unsafe { CFType::wrap_under_get_rule(raw) };
    let Some(arr) = cf_type.downcast::<CFArray>() else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(arr.len() as usize);
    for i in 0..arr.len() {
        if let Some(item_ptr) = arr.get(i) {
            let item = unsafe { CFType::wrap_under_get_rule(*item_ptr as CFTypeRef) };
            if let Some(num) = item.downcast::<CFNumber>() {
                if let Some(v) = num.to_i64() {
                    if v >= 0 {
                        out.push(v as u32);
                    }
                }
            }
        }
    }
    out
}

pub fn cf_dict_get_subdict(
    dict: &CFDictionary<CFString, CFType>,
    key: &str,
) -> Option<CFDictionary<CFString, CFType>> {
    let raw = cf_dict_get_raw(dict, key)?;
    let cf_type = unsafe { CFType::wrap_under_get_rule(raw) };
    let sub: CFDictionary = cf_type.downcast::<CFDictionary>()?;
    Some(unsafe {
        CFDictionary::<CFString, CFType>::wrap_under_get_rule(sub.as_concrete_TypeRef())
    })
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ThermalSample {
    pub cpu_c: Option<f32>,
    pub gpu_c: Option<f32>,
    pub ssd_c: Option<f32>,
}

/// Read CPU, GPU, and NAND SSD temperatures in a single IOHIDEventSystemClient pass
/// to cut CoreFoundation/IOHID temporary allocations by 66%.
pub fn sample_iohid_thermals() -> ThermalSample {
    let mut cpu_pref_sum = 0.0f64;
    let mut cpu_pref_cnt = 0usize;
    let mut cpu_fb_sum = 0.0f64;
    let mut cpu_fb_cnt = 0usize;
    let mut gpu_sum = 0.0f64;
    let mut gpu_cnt = 0usize;
    let mut ssd_sum = 0.0f64;
    let mut ssd_cnt = 0usize;

    for_each_iohid_temp(|name, temp| {
        if name.contains("NAND") || name.contains("SSD") {
            ssd_sum += temp;
            ssd_cnt += 1;
        } else if name.contains("GPU") || name.contains("gACC") || name.contains("GFX") {
            gpu_sum += temp;
            gpu_cnt += 1;
        } else if name.contains("gas gauge") || name.contains("battery") {
            // Skip battery sensor here (handled by AppleSmartBattery)
        } else if name.contains("tdie")
            || name.contains("SOC MTR")
            || name.contains("pACC")
            || name.contains("eACC")
        {
            cpu_pref_sum += temp;
            cpu_pref_cnt += 1;
        } else {
            cpu_fb_sum += temp;
            cpu_fb_cnt += 1;
        }
    });

    ThermalSample {
        cpu_c: if cpu_pref_cnt > 0 {
            Some((cpu_pref_sum / cpu_pref_cnt as f64) as f32)
        } else if cpu_fb_cnt > 0 {
            Some((cpu_fb_sum / cpu_fb_cnt as f64) as f32)
        } else {
            None
        },
        gpu_c: if gpu_cnt > 0 {
            Some((gpu_sum / gpu_cnt as f64) as f32)
        } else {
            None
        },
        ssd_c: if ssd_cnt > 0 {
            Some((ssd_sum / ssd_cnt as f64) as f32)
        } else {
            None
        },
    }
}

#[derive(Clone, Copy)]
struct IoHidFns {
    create: unsafe extern "C" fn(CFAllocatorRef) -> CFTypeRef,
    set_matching: unsafe extern "C" fn(CFTypeRef, CFDictionaryRef),
    copy_services: unsafe extern "C" fn(CFTypeRef) -> CFArrayRef,
    copy_prop: unsafe extern "C" fn(CFTypeRef, CFStringRef) -> CFTypeRef,
    copy_event: unsafe extern "C" fn(CFTypeRef, i64, i32, i64) -> CFTypeRef,
    get_float: unsafe extern "C" fn(CFTypeRef, u32) -> f64,
}

fn iohid_fns() -> Option<IoHidFns> {
    static FNS: OnceLock<Option<IoHidFns>> = OnceLock::new();
    *FNS.get_or_init(|| unsafe {
        unsafe fn sym<T>(name: &str) -> Option<T> {
            let c = CString::new(name).ok()?;
            let ptr = libc::dlsym(libc::RTLD_DEFAULT, c.as_ptr());
            if ptr.is_null() {
                None
            } else {
                Some(std::mem::transmute_copy(&ptr))
            }
        }
        Some(IoHidFns {
            create: sym("IOHIDEventSystemClientCreate")?,
            set_matching: sym("IOHIDEventSystemClientSetMatching")?,
            copy_services: sym("IOHIDEventSystemClientCopyServices")?,
            copy_prop: sym("IOHIDServiceClientCopyProperty")?,
            copy_event: sym("IOHIDServiceClientCopyEvent")?,
            get_float: sym("IOHIDEventGetFloatValue")?,
        })
    })
}

/// Shared dynamic Apple Silicon IOHID thermal sensor reader (no private framework link dependency).
/// Calls `f(sensor_product_name, temp_celsius)` for each valid reading in 10..=115 °C.
pub fn for_each_iohid_temp<F>(mut f: F)
where
    F: FnMut(&str, f64),
{
    let Some(fns) = iohid_fns() else {
        return;
    };

    unsafe {
        let client_raw = (fns.create)(kCFAllocatorDefault);
        if client_raw.is_null() {
            return;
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
        (fns.set_matching)(client_raw, matching.as_concrete_TypeRef());

        let services_raw = (fns.copy_services)(client_raw);
        if services_raw.is_null() {
            return;
        }
        let services: CFArray<*const c_void> = CFArray::wrap_under_create_rule(services_raw);
        let prod_key = CFString::new("Product");

        const K_IOHID_EVENT_TYPE_TEMPERATURE: i64 = 15;
        const TEMPERATURE_FIELD: u32 = 15u32 << 16;

        for i in 0..services.len() {
            let Some(svc_ptr) = services.get(i) else {
                continue;
            };
            let svc = *svc_ptr as CFTypeRef;
            if svc.is_null() {
                continue;
            }
            let event_raw = (fns.copy_event)(svc, K_IOHID_EVENT_TYPE_TEMPERATURE, 0, 0);
            if event_raw.is_null() {
                continue;
            }
            let _event = CFType::wrap_under_create_rule(event_raw);
            let temp = (fns.get_float)(event_raw, TEMPERATURE_FIELD);
            if !(10.0..=115.0).contains(&temp) {
                continue;
            }

            let mut name = String::new();
            let prop_raw = (fns.copy_prop)(svc, prod_key.as_concrete_TypeRef());
            if !prop_raw.is_null() {
                let prop = CFType::wrap_under_create_rule(prop_raw);
                if let Some(s) = prop.downcast::<CFString>() {
                    name = s.to_string();
                }
            }
            f(&name, temp);
        }
    }
}

/// Read a NUL-terminated string from `sysctlbyname`.
pub fn sysctl_string(name: &str) -> Option<String> {
    let c_name = CString::new(name).ok()?;
    let mut size: usize = 0;
    unsafe {
        if libc::sysctlbyname(
            c_name.as_ptr(),
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        ) != 0
            || size == 0
        {
            return None;
        }
        let mut buf = vec![0u8; size];
        if libc::sysctlbyname(
            c_name.as_ptr(),
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
            std::ptr::null_mut(),
            0,
        ) != 0
        {
            return None;
        }
        if let Some(pos) = buf.iter().position(|&b| b == 0) {
            buf.truncate(pos);
        }
        String::from_utf8(buf).ok()
    }
}

/// Read a fixed-size POD struct or integer from `sysctlbyname`.
pub fn sysctl_val<T: Default>(name: &str) -> Option<T> {
    let c_name = CString::new(name).ok()?;
    let mut val = T::default();
    let mut size = std::mem::size_of::<T>();
    let rc = unsafe {
        libc::sysctlbyname(
            c_name.as_ptr(),
            (&mut val as *mut T) as *mut c_void,
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc == 0 {
        Some(val)
    } else {
        None
    }
}
