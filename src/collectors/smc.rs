#![allow(non_camel_case_types)]

use crate::collectors::iokit::{
    io_connect_t, io_iterator_t, kIOMainPortDefault, IOConnectCallStructMethod, IOIteratorNext,
    IOObjectRelease, IOServiceClose, IOServiceGetMatchingServices, IOServiceMatching,
    IOServiceOpen, KERN_SUCCESS,
};
use core_foundation::dictionary::CFDictionaryRef;
use std::ffi::{c_void, CString};

const KERNEL_INDEX_SMC: u32 = 2;
const SMC_CMD_READ_BYTES: u8 = 5;
const SMC_CMD_READ_KEYINFO: u8 = 9;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SMCKeyDataVers {
    major: u8,
    minor: u8,
    build: u8,
    reserved: u8,
    release: u16,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SMCKeyDataPLimitData {
    version: u16,
    length: u16,
    cpu_p_limit: u32,
    gpu_p_limit: u32,
    mem_p_limit: u32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SMCKeyDataKeyInfo {
    data_size: u32,
    data_type: u32,
    data_attributes: u8,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SMCKeyData {
    key: u32,
    vers: SMCKeyDataVers,
    p_limit_data: SMCKeyDataPLimitData,
    key_info: SMCKeyDataKeyInfo,
    result: u8,
    status: u8,
    data8: u8,
    data32: u32,
    bytes: [u8; 32],
}

pub struct SmcConnection {
    conn: io_connect_t,
}

impl SmcConnection {
    pub fn open() -> Option<Self> {
        let c_name = CString::new("AppleSMC").ok()?;
        unsafe {
            let matching = IOServiceMatching(c_name.as_ptr());
            if matching.is_null() {
                return None;
            }
            let mut iter: io_iterator_t = 0;
            let kr = IOServiceGetMatchingServices(
                kIOMainPortDefault,
                matching as CFDictionaryRef,
                &mut iter,
            );
            if kr != KERN_SUCCESS {
                return None;
            }
            let device = IOIteratorNext(iter);
            IOObjectRelease(iter);
            if device == 0 {
                return None;
            }
            let mut conn: io_connect_t = 0;
            let kr_open = IOServiceOpen(device, mach2::traps::mach_task_self(), 0, &mut conn);
            IOObjectRelease(device);
            if kr_open == KERN_SUCCESS && conn != 0 {
                Some(Self { conn })
            } else {
                None
            }
        }
    }

    fn call(&self, input: &SMCKeyData) -> Option<SMCKeyData> {
        let mut output = SMCKeyData::default();
        let in_size = std::mem::size_of::<SMCKeyData>();
        let mut out_size = std::mem::size_of::<SMCKeyData>();
        let kr = unsafe {
            IOConnectCallStructMethod(
                self.conn,
                KERNEL_INDEX_SMC,
                (input as *const SMCKeyData) as *const c_void,
                in_size,
                (&mut output as *mut SMCKeyData) as *mut c_void,
                &mut out_size,
            )
        };
        if kr == KERN_SUCCESS {
            Some(output)
        } else {
            None
        }
    }

    pub fn read_key_f32(&self, key_str: &str) -> Option<f32> {
        let key_bytes = key_str.as_bytes();
        if key_bytes.len() != 4 {
            return None;
        }
        let key = u32::from_be_bytes([key_bytes[0], key_bytes[1], key_bytes[2], key_bytes[3]]);

        // Step 1: query key info
        let mut req = SMCKeyData::default();
        req.key = key;
        req.data8 = SMC_CMD_READ_KEYINFO;
        let info = self.call(&req)?;
        if info.key_info.data_size == 0 || info.key_info.data_size > 32 {
            return None;
        }

        // Step 2: read key bytes
        req.key_info.data_size = info.key_info.data_size;
        req.data8 = SMC_CMD_READ_BYTES;
        let val = self.call(&req)?;

        let dtype = info.key_info.data_type.to_be_bytes();
        let bytes = &val.bytes;
        match &dtype {
            b"flt " if info.key_info.data_size >= 4 => {
                Some(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
            }
            b"fpe2" if info.key_info.data_size >= 2 => {
                let raw = u16::from_be_bytes([bytes[0], bytes[1]]);
                Some(raw as f32 / 4.0)
            }
            b"sp78" if info.key_info.data_size >= 2 => {
                let raw = i16::from_be_bytes([bytes[0], bytes[1]]);
                Some(raw as f32 / 256.0)
            }
            b"ui8 " => Some(bytes[0] as f32),
            b"ui16" if info.key_info.data_size >= 2 => {
                Some(u16::from_be_bytes([bytes[0], bytes[1]]) as f32)
            }
            b"ui32" if info.key_info.data_size >= 4 => {
                Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f32)
            }
            _ => None,
        }
    }
}

impl Drop for SmcConnection {
    fn drop(&mut self) {
        unsafe {
            IOServiceClose(self.conn);
        }
    }
}
