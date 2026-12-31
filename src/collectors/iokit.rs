#![allow(non_camel_case_types, non_upper_case_globals)]

use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::data::CFData;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef, CFMutableDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_foundation_sys::array::{
    CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef, CFMutableArrayRef,
};
use core_foundation_sys::base::{kCFAllocatorDefault, CFAllocatorRef, CFRelease, CFTypeRef};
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
    pub fn IORegistryEntryGetParentEntry(
        entry: io_registry_entry_t,
        plane: *const c_char,
        parent: *mut io_registry_entry_t,
    ) -> kern_return_t;
    pub fn IORegistryEntryGetChildIterator(
        entry: io_registry_entry_t,
        plane: *const c_char,
        iterator: *mut io_iterator_t,
    ) -> kern_return_t;
    pub fn IORegistryEntryGetName(
        entry: io_registry_entry_t,
        name: *mut c_char,
    ) -> kern_return_t;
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

/// Iterate over all IOKit services matching `class_name`, passing `(handle, props_dict)`.
pub fn for_each_service_entry<F>(class_name: &str, mut f: F)
where
    F: FnMut(io_registry_entry_t, &CFDictionary<CFString, CFType>),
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
                f(entry, &dict);
            }
            IOObjectRelease(entry);
        }
        IOObjectRelease(iter);
    }
}

/// Read the properties dictionary of an arbitrary IOKit registry entry handle.
pub fn read_entry_properties(entry: io_registry_entry_t) -> Option<CFDictionary<CFString, CFType>> {
    unsafe {
        let mut props_ref: CFMutableDictionaryRef = std::ptr::null_mut();
        let kr = IORegistryEntryCreateCFProperties(entry, &mut props_ref, kCFAllocatorDefault, 0);
        if kr == KERN_SUCCESS && !props_ref.is_null() {
            Some(CFDictionary::wrap_under_create_rule(
                props_ref as CFDictionaryRef,
            ))
        } else {
            None
        }
    }
}

/// Return the parent entry handle in the `IOService` plane (caller must `IOObjectRelease`).
pub fn get_parent_service(entry: io_registry_entry_t) -> Option<io_registry_entry_t> {
    let plane = b"IOService\0";
    unsafe {
        let mut parent: io_registry_entry_t = 0;
        if IORegistryEntryGetParentEntry(entry, plane.as_ptr().cast(), &mut parent) == KERN_SUCCESS
            && parent != 0
        {
            Some(parent)
        } else {
            None
        }
    }
}

/// Read the registry entry name (e.g. `"iBootSystemContainer"`, `"Container"`).
pub fn get_entry_name(entry: io_registry_entry_t) -> Option<String> {
    let mut buf = [0 as c_char; 128];
    unsafe {
        if IORegistryEntryGetName(entry, buf.as_mut_ptr()) == KERN_SUCCESS {
            let s = std::ffi::CStr::from_ptr(buf.as_ptr())
                .to_string_lossy()
                .trim()
                .to_string();
            (!s.is_empty()).then_some(s)
        } else {
            None
        }
    }
}

/// Invoke `f` for each direct child entry handle in the `IOService` plane.
pub fn for_each_child_service<F>(entry: io_registry_entry_t, mut f: F)
where
    F: FnMut(io_registry_entry_t),
{
    let plane = b"IOService\0";
    unsafe {
        let mut iter: io_iterator_t = 0;
        if IORegistryEntryGetChildIterator(entry, plane.as_ptr().cast(), &mut iter) == KERN_SUCCESS {
            loop {
                let child = IOIteratorNext(iter);
                if child == 0 {
                    break;
                }
                f(child);
                IOObjectRelease(child);
            }
            IOObjectRelease(iter);
        }
    }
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

extern "C" {
    fn CFArrayRemoveValueAtIndex(theArray: CFMutableArrayRef, idx: isize);
    fn CFStringGetCString(
        theString: CFStringRef,
        buffer: *mut c_char,
        bufferSize: isize,
        encoding: u32,
    ) -> u8;
}

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

#[derive(Clone, Copy)]
struct IoReportFns {
    copy_channels_in_group: unsafe extern "C" fn(
        CFStringRef,
        CFStringRef,
        u64,
        u64,
        u64,
    ) -> CFMutableDictionaryRef,
    create_subscription: unsafe extern "C" fn(
        *const c_void,
        CFMutableDictionaryRef,
        *mut CFMutableDictionaryRef,
        u64,
        CFMutableDictionaryRef,
    ) -> *mut c_void,
    create_samples:
        unsafe extern "C" fn(*const c_void, CFMutableDictionaryRef, CFTypeRef) -> CFDictionaryRef,
    channel_get_name: unsafe extern "C" fn(CFDictionaryRef) -> CFStringRef,
    channel_get_unit: unsafe extern "C" fn(CFDictionaryRef) -> CFStringRef,
    simple_get_int: unsafe extern "C" fn(CFDictionaryRef, i32) -> i64,
}

fn ioreport_fns() -> Option<IoReportFns> {
    static FNS: OnceLock<Option<IoReportFns>> = OnceLock::new();
    *FNS.get_or_init(|| unsafe {
        let lib_path = CString::new("/usr/lib/libIOReport.dylib").ok()?;
        let handle = libc::dlopen(lib_path.as_ptr(), libc::RTLD_LAZY);
        let lookup_handle = if handle.is_null() {
            libc::RTLD_DEFAULT
        } else {
            handle
        };
        unsafe fn sym<T>(h: *mut c_void, name: &str) -> Option<T> {
            let c = CString::new(name).ok()?;
            let ptr = libc::dlsym(h, c.as_ptr());
            if ptr.is_null() {
                None
            } else {
                Some(std::mem::transmute_copy(&ptr))
            }
        }
        Some(IoReportFns {
            copy_channels_in_group: sym(lookup_handle, "IOReportCopyChannelsInGroup")?,
            create_subscription: sym(lookup_handle, "IOReportCreateSubscription")?,
            create_samples: sym(lookup_handle, "IOReportCreateSamples")?,
            channel_get_name: sym(lookup_handle, "IOReportChannelGetChannelName")?,
            channel_get_unit: sym(lookup_handle, "IOReportChannelGetUnitLabel")?,
            simple_get_int: sym(lookup_handle, "IOReportSimpleGetIntegerValue")?,
        })
    })
}

unsafe fn cf_str_to_stack<'a>(s: CFStringRef, buf: &'a mut [u8; 64]) -> &'a str {
    if s.is_null() {
        return "";
    }
    let ok = CFStringGetCString(
        s,
        buf.as_mut_ptr() as *mut c_char,
        buf.len() as isize,
        K_CF_STRING_ENCODING_UTF8,
    );
    if ok == 0 {
        return "";
    }
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    std::str::from_utf8(&buf[..len]).unwrap_or("")
}

fn is_cpu_energy_channel(name: &str) -> bool {
    name == "CPU Energy" || name.ends_with("_CPU Energy")
}

fn is_gpu_energy_channel(name: &str) -> bool {
    name == "GPU Energy" || name.ends_with("_GPU Energy")
}

/// Persistent 2-channel `IOReport` `"Energy Model"` subscription for unprivileged Apple Silicon
/// CPU and GPU cumulative energy counters (zero subprocesses, zero per-tick Rust heap allocations).
pub struct IoReportEnergySampler {
    sub: *mut c_void,
    subbed: CFMutableDictionaryRef,
    channels_key: CFString,
}

unsafe impl Send for IoReportEnergySampler {}

impl IoReportEnergySampler {
    pub fn new() -> Option<Self> {
        let fns = ioreport_fns()?;
        let group = CFString::new("Energy Model");
        let channels_key = CFString::new("IOReportChannels");
        unsafe {
            let ch_dict = (fns.copy_channels_in_group)(
                group.as_concrete_TypeRef(),
                std::ptr::null(),
                0,
                0,
                0,
            );
            if ch_dict.is_null() {
                return None;
            }
            let arr = CFDictionaryGetValue(
                ch_dict as CFDictionaryRef,
                channels_key.as_concrete_TypeRef() as *const c_void,
            ) as CFMutableArrayRef;
            if arr.is_null() {
                CFRelease(ch_dict as CFTypeRef);
                return None;
            }
            let mut nbuf = [0u8; 64];
            let count = CFArrayGetCount(arr as CFArrayRef);
            for i in (0..count).rev() {
                let item = CFArrayGetValueAtIndex(arr as CFArrayRef, i) as CFDictionaryRef;
                let keep = !item.is_null() && {
                    let nm = cf_str_to_stack((fns.channel_get_name)(item), &mut nbuf);
                    is_cpu_energy_channel(nm) || is_gpu_energy_channel(nm)
                };
                if !keep {
                    CFArrayRemoveValueAtIndex(arr, i);
                }
            }
            if CFArrayGetCount(arr as CFArrayRef) <= 0 {
                CFRelease(ch_dict as CFTypeRef);
                return None;
            }
            let mut subbed: CFMutableDictionaryRef = std::ptr::null_mut();
            let sub = (fns.create_subscription)(
                std::ptr::null(),
                ch_dict,
                &mut subbed,
                0,
                std::ptr::null_mut(),
            );
            CFRelease(ch_dict as CFTypeRef);
            if sub.is_null() || subbed.is_null() {
                if !sub.is_null() {
                    CFRelease(sub as CFTypeRef);
                }
                if !subbed.is_null() {
                    CFRelease(subbed as CFTypeRef);
                }
                return None;
            }
            Some(Self {
                sub,
                subbed,
                channels_key,
            })
        }
    }

    /// Read cumulative `(cpu_joules, gpu_joules)` from the subscribed `Energy Model` channels.
    pub fn read_cumulative_joules(&self) -> Option<(Option<f64>, Option<f64>)> {
        let fns = ioreport_fns()?;
        unsafe {
            let samples = (fns.create_samples)(self.sub, self.subbed, std::ptr::null());
            if samples.is_null() {
                return None;
            }
            let _samples_guard = CFType::wrap_under_create_rule(samples as CFTypeRef);
            let arr = CFDictionaryGetValue(
                samples,
                self.channels_key.as_concrete_TypeRef() as *const c_void,
            ) as CFArrayRef;
            if arr.is_null() {
                return None;
            }
            let mut cpu_j = 0.0f64;
            let mut has_cpu = false;
            let mut gpu_j = 0.0f64;
            let mut has_gpu = false;
            let mut nbuf = [0u8; 64];
            let mut ubuf = [0u8; 64];

            let count = CFArrayGetCount(arr);
            for i in 0..count {
                let item = CFArrayGetValueAtIndex(arr, i) as CFDictionaryRef;
                if item.is_null() {
                    continue;
                }
                let raw = (fns.simple_get_int)(item, 0);
                if raw <= 0 {
                    continue;
                }
                let nm = cf_str_to_stack((fns.channel_get_name)(item), &mut nbuf);
                let unit = cf_str_to_stack((fns.channel_get_unit)(item), &mut ubuf).trim();
                let scale = match unit {
                    "nJ" => 1e-9,
                    "uJ" | "µJ" => 1e-6,
                    "mJ" => 1e-3,
                    "J" => 1.0,
                    _ => 1e-3,
                };
                let joules = raw as f64 * scale;
                if is_cpu_energy_channel(nm) {
                    cpu_j += joules;
                    has_cpu = true;
                } else if is_gpu_energy_channel(nm) {
                    gpu_j += joules;
                    has_gpu = true;
                }
            }
            Some((has_cpu.then_some(cpu_j), has_gpu.then_some(gpu_j)))
        }
    }
}

impl Drop for IoReportEnergySampler {
    fn drop(&mut self) {
        unsafe {
            if !self.sub.is_null() {
                CFRelease(self.sub as CFTypeRef);
            }
            if !self.subbed.is_null() {
                CFRelease(self.subbed as CFTypeRef);
            }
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
