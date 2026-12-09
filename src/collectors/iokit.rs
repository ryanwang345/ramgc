#![allow(non_camel_case_types, non_upper_case_globals)]

use core_foundation::base::{CFType, TCFType};
use core_foundation::data::CFData;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef, CFMutableDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_foundation_sys::base::{kCFAllocatorDefault, CFAllocatorRef, CFTypeRef};
use core_foundation_sys::dictionary::CFDictionaryGetValue;
use std::ffi::{c_char, c_void, CString};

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
        let kr = IOServiceGetMatchingServices(kIOMainPortDefault, matching as CFDictionaryRef, &mut iter);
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

pub fn cf_dict_get_string(dict: &CFDictionary<CFString, CFType>, key: &str) -> Option<String> {
    let raw = cf_dict_get_raw(dict, key)?;
    let cf_type = unsafe { CFType::wrap_under_get_rule(raw) };
    Some(cf_type.downcast::<CFString>()?.to_string())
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
