//! Cross-platform connected I/O device collector (Display, Audio, USB, Thunderbolt/USB4, Wired I/O).
//!
//! - **macOS**: combines `ioreg -c IOUSBHostDevice -r -l` (fast USB 2/3/3.1 device tree with speed
//!   and serial numbers — `SPUSBDataType` is empty on macOS 27!) with
//!   `system_profiler -json SPDisplaysDataType SPAudioDataType SPThunderboltDataType` (~0.2s).
//! - **Linux**: scans `/sys/bus/usb/devices` and `/sys/class/drm` directly (zero subprocesses).

use crate::state::{
    format_bytes_human, BlockDeviceRawStats, DiskPartitionInfo, DriveLayoutInfo, IoDevice,
    IoDeviceKind, IoDevicesSnapshot, NvmeIdentifySpecs, NvmePowerState, NvmeSmartInfo,
};

#[cfg(target_os = "macos")]
use crate::collectors::iokit::{
    cf_dict_get_bool, cf_dict_get_bytes, cf_dict_get_i64, cf_dict_get_string, cf_dict_get_subdict,
    for_each_child_service, for_each_service_entry, get_entry_name, get_parent_service,
    io_service_t, kern_return_t, read_entry_properties, IOObjectRelease, KERN_SUCCESS,
};

/// Optional identity metadata returned by NVMe Identify Controller (4KB struct).
#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, Default)]
pub(crate) struct NvmeIdentityInfo {
    pub vendor_name: Option<String>,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub serial: Option<String>,
    pub specs: NvmeIdentifySpecs,
}

/// Map common PCI-SIG Vendor IDs (from NVMe Identify Controller bytes `0..=1`) to manufacturer names.
pub fn nvme_pci_vendor_name(vid: u16) -> Option<&'static str> {
    match vid {
        0x106B => Some("Apple Inc."),
        0x144D => Some("Samsung Electronics"),
        0x15B7 => Some("Western Digital / SanDisk"),
        0x1C5C => Some("SK hynix"),
        0x1E0F => Some("Kioxia (Toshiba)"),
        0x1179 => Some("Toshiba / Kioxia"),
        0xC0A9 | 0x1344 => Some("Crucial / Micron"),
        0x1987 => Some("Phison"),
        0x1E4B => Some("MAXIO / YMTC"),
        0x1CC1 => Some("ADATA"),
        0x2646 => Some("Kingston"),
        0x1D97 => Some("Lexar"),
        0x1B4B => Some("Marvell"),
        0x10EC => Some("Realtek"),
        0x1D6A | 0x8086 => Some("Intel"),
        0x1E95 => Some("SOLIDIGM"),
        0x14A4 => Some("Lite-On"),
        0x126F => Some("Silicon Motion"),
        0x1E49 => Some("ZHITAI / YMTC"),
        0x174C => Some("ASMedia"),
        0x1B21 => Some("ASMedia"),
        0x1C5F => Some("Memblaze"),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn read_nvme_smart_via_plugin(service: io_service_t) -> Option<NvmeSmartInfo> {
    read_nvme_smart_and_identity(service).0
}

#[cfg(target_os = "macos")]
pub(crate) fn read_nvme_smart_and_identity(
    service: io_service_t,
) -> (Option<NvmeSmartInfo>, Option<NvmeIdentityInfo>) {
    use core_foundation::base::CFAllocatorRef;
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct CfUuidBytes {
        byte0: u8,
        byte1: u8,
        byte2: u8,
        byte3: u8,
        byte4: u8,
        byte5: u8,
        byte6: u8,
        byte7: u8,
        byte8: u8,
        byte9: u8,
        byte10: u8,
        byte11: u8,
        byte12: u8,
        byte13: u8,
        byte14: u8,
        byte15: u8,
    }

    type CfUuidRef = *const c_void;

    #[repr(C)]
    struct IoCfPlugInInterface {
        _reserved: *mut c_void,
        query_interface: unsafe extern "C" fn(*mut c_void, CfUuidBytes, *mut *mut c_void) -> i32,
        add_ref: unsafe extern "C" fn(*mut c_void) -> u32,
        release: unsafe extern "C" fn(*mut c_void) -> u32,
        version: u16,
        revision: u16,
        probe: *mut c_void,
        start: *mut c_void,
        stop: *mut c_void,
    }

    #[repr(C)]
    struct IoNvmeSmartInterface {
        _reserved: *mut c_void,
        query_interface: unsafe extern "C" fn(*mut c_void, CfUuidBytes, *mut *mut c_void) -> i32,
        add_ref: unsafe extern "C" fn(*mut c_void) -> u32,
        release: unsafe extern "C" fn(*mut c_void) -> u32,
        version: u16,
        revision: u16,
        smart_read_data: unsafe extern "C" fn(*mut c_void, *mut u8) -> kern_return_t,
        get_identify_data: unsafe extern "C" fn(*mut c_void, *mut u8, u32) -> kern_return_t,
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFUUIDGetConstantUUIDWithBytes(
            alloc: CFAllocatorRef,
            b0: u8, b1: u8, b2: u8, b3: u8,
            b4: u8, b5: u8, b6: u8, b7: u8,
            b8: u8, b9: u8, b10: u8, b11: u8,
            b12: u8, b13: u8, b14: u8, b15: u8,
        ) -> CfUuidRef;
        fn CFUUIDGetUUIDBytes(uuid: CfUuidRef) -> CfUuidBytes;
    }

    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IOCreatePlugInInterfaceForService(
            service: io_service_t,
            plugin_type: CfUuidRef,
            interface_type: CfUuidRef,
            the_interface: *mut *mut *mut IoCfPlugInInterface,
            the_score: *mut i32,
        ) -> kern_return_t;
        fn IODestroyPlugInInterface(interface: *mut *mut IoCfPlugInInterface) -> kern_return_t;
    }

    unsafe {
        // AA0FA6F9-C2D6-457F-B10B-59A13253292F
        let user_client_type = CFUUIDGetConstantUUIDWithBytes(
            std::ptr::null(),
            0xAA, 0x0F, 0xA6, 0xF9, 0xC2, 0xD6, 0x45, 0x7F,
            0xB1, 0x0B, 0x59, 0xA1, 0x32, 0x53, 0x29, 0x2F,
        );
        // C244E858-109C-11D4-91D4-0050E4C6426F
        let iocf_plugin_id = CFUUIDGetConstantUUIDWithBytes(
            std::ptr::null(),
            0xC2, 0x44, 0xE8, 0x58, 0x10, 0x9C, 0x11, 0xD4,
            0x91, 0xD4, 0x00, 0x50, 0xE4, 0xC6, 0x42, 0x6F,
        );
        // CCD1DB19-FD9A-4DAF-BF95-12454B230AB6
        let nvme_smart_id = CFUUIDGetConstantUUIDWithBytes(
            std::ptr::null(),
            0xCC, 0xD1, 0xDB, 0x19, 0xFD, 0x9A, 0x4D, 0xAF,
            0xBF, 0x95, 0x12, 0x45, 0x4B, 0x23, 0x0A, 0xB6,
        );

        let mut plugin_ptr: *mut *mut IoCfPlugInInterface = std::ptr::null_mut();
        let mut score: i32 = 0;
        let kr = IOCreatePlugInInterfaceForService(
            service,
            user_client_type,
            iocf_plugin_id,
            &mut plugin_ptr,
            &mut score,
        );
        if kr != KERN_SUCCESS || plugin_ptr.is_null() || (*plugin_ptr).is_null() {
            return (None, None);
        }

        let mut smart_ptr: *mut c_void = std::ptr::null_mut();
        let iid_bytes = CFUUIDGetUUIDBytes(nvme_smart_id);
        let qres = ((**plugin_ptr).query_interface)(
            plugin_ptr.cast(),
            iid_bytes,
            &mut smart_ptr,
        );
        let mut smart_out = None;
        let mut ident_out = None;
        if qres == 0 && !smart_ptr.is_null() {
            let smart_iface = smart_ptr as *mut *mut IoNvmeSmartInterface;
            if !(*smart_iface).is_null() {
                let mut buf = [0u8; 512];
                let r = ((**smart_iface).smart_read_data)(smart_ptr, buf.as_mut_ptr());
                if r == KERN_SUCCESS {
                    let parsed = parse_nvme_smart_log(&buf);
                    if parsed.temp_c.is_some()
                        || parsed.health_pct.is_some()
                        || parsed.written_tb.is_some()
                    {
                        smart_out = Some(parsed);
                    }
                }
                let mut id_buf = [0u8; 4096];
                let r2 = ((**smart_iface).get_identify_data)(smart_ptr, id_buf.as_mut_ptr(), 0);
                if r2 == KERN_SUCCESS {
                    ident_out = Some(parse_nvme_identify_controller(&id_buf));
                }
                let _ = ((**smart_iface).release)(smart_ptr);
            }
        }
        let _ = IODestroyPlugInInterface(plugin_ptr);
        (smart_out, ident_out)
    }
}

/// Parse NVMe Identify Controller (`CNS = 01h`, 4096 bytes) into identity + controller specs.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn parse_nvme_identify_controller(id_buf: &[u8]) -> NvmeIdentityInfo {
    if id_buf.len() < 84 {
        return NvmeIdentityInfo::default();
    }
    let clean_ascii = |slice: &[u8]| -> Option<String> {
        let s = String::from_utf8_lossy(slice)
            .trim()
            .trim_matches('\0')
            .trim()
            .to_string();
        (!s.is_empty()).then_some(s)
    };
    let vid = u16::from_le_bytes([id_buf[0], id_buf[1]]);
    let ieee = ((id_buf[75] as u32) << 16) | ((id_buf[74] as u32) << 8) | (id_buf[73] as u32);
    let mdts = id_buf[77];
    let cntlid = u16::from_le_bytes([id_buf[78], id_buf[79]]);
    let ver = u32::from_le_bytes([id_buf[80], id_buf[81], id_buf[82], id_buf[83]]);
    let nvme_version = if ver != 0 {
        let major = (ver >> 16) as u16;
        let minor = ((ver >> 8) & 0xFF) as u8;
        let tert = (ver & 0xFF) as u8;
        Some(if tert == 0 {
            format!("{}.{}", major, minor)
        } else {
            format!("{}.{}.{}", major, minor, tert)
        })
    } else {
        None
    };

    let (fw_slots, fw_no_reset, power_states, warn_temp_c, crit_temp_c) = if id_buf.len() >= 270 {
        let frmw = id_buf[260];
        let slots = (frmw >> 1) & 0x07;
        let no_reset = (frmw & 0x10) != 0;
        let npss = (id_buf[263] as usize + 1).min(32);
        let wctemp_k = u16::from_le_bytes([id_buf[266], id_buf[267]]);
        let cctemp_k = u16::from_le_bytes([id_buf[268], id_buf[269]]);
        let warn_c = (wctemp_k > 200 && wctemp_k < 450).then_some((wctemp_k as i16) - 273);
        let crit_c = (cctemp_k > 200 && cctemp_k < 450).then_some((cctemp_k as i16) - 273);

        let mut pss = Vec::new();
        for idx in 0..npss {
            let off = 2048 + idx * 32;
            if id_buf.len() < off + 32 {
                break;
            }
            let psd = &id_buf[off..off + 32];
            let max_raw = u16::from_le_bytes([psd[0], psd[1]]);
            let flags = psd[3];
            let max_scale = if (flags & 0x01) != 0 { 0.0001_f32 } else { 0.01_f32 };
            let operational = (flags & 0x02) == 0;
            let entry_lat_us = u32::from_le_bytes([psd[4], psd[5], psd[6], psd[7]]);
            let exit_lat_us = u32::from_le_bytes([psd[8], psd[9], psd[10], psd[11]]);
            let idle_raw = u16::from_le_bytes([psd[16], psd[17]]);
            let idle_watts = match (psd[18] >> 6) & 0x03 {
                1 => Some(idle_raw as f32 * 0.0001_f32),
                2 => Some(idle_raw as f32 * 0.01_f32),
                _ => None,
            };
            let active_raw = u16::from_le_bytes([psd[20], psd[21]]);
            let active_watts = match (psd[22] >> 6) & 0x03 {
                1 => Some(active_raw as f32 * 0.0001_f32),
                2 => Some(active_raw as f32 * 0.01_f32),
                _ => None,
            };
            let max_watts = max_raw as f32 * max_scale;
            if max_raw == 0
                && active_watts.is_none()
                && idle_watts.is_none()
                && entry_lat_us == 0
                && exit_lat_us == 0
            {
                continue;
            }
            pss.push(NvmePowerState {
                state: idx as u8,
                operational,
                max_watts,
                active_watts,
                idle_watts,
                entry_lat_us,
                exit_lat_us,
            });
        }
        ((slots > 0).then_some(slots), no_reset, pss, warn_c, crit_c)
    } else {
        (None, false, Vec::new(), None, None)
    };

    let num_namespaces = if id_buf.len() >= 520 {
        let nn = u32::from_le_bytes([id_buf[516], id_buf[517], id_buf[518], id_buf[519]]);
        (nn > 0).then_some(nn)
    } else {
        None
    };

    NvmeIdentityInfo {
        vendor_name: nvme_pci_vendor_name(vid)
            .map(str::to_string)
            .or_else(|| (vid != 0).then(|| format!("PCI 0x{:04X}", vid))),
        serial: clean_ascii(&id_buf[4..24]),
        model: clean_ascii(&id_buf[24..64]),
        firmware: clean_ascii(&id_buf[64..72]),
        specs: NvmeIdentifySpecs {
            pci_vendor_id: (vid != 0).then_some(vid),
            ieee_oui: (ieee != 0).then_some(ieee),
            controller_id: (cntlid != 0).then_some(cntlid),
            nvme_version,
            num_namespaces,
            max_transfer_pages: (mdts > 0 && mdts < 31).then_some(1u32 << mdts),
            warn_temp_c,
            crit_temp_c,
            fw_slots,
            fw_no_reset,
            power_states,
        },
    }
}

/// Parse standard NVMe SMART / Health Information Log (Log Identifier 02h, 512 bytes or >=64 bytes).
pub fn parse_nvme_smart_log(blob: &[u8]) -> NvmeSmartInfo {
    let mut info = NvmeSmartInfo::default();
    if blob.len() < 64 {
        return info;
    }
    let k_to_c = |k: u16| -> Option<f32> {
        // Valid SSD range roughly 0°C..127°C (273K..400K)
        (k > 273 && k < 400).then_some((k as f32) - 273.15)
    };
    let read_u128_u64 = |off: usize| -> Option<u64> {
        if blob.len() < off + 16 {
            return None;
        }
        let mut raw = [0u8; 16];
        raw.copy_from_slice(&blob[off..off + 16]);
        Some(u128::from_le_bytes(raw).min(u64::MAX as u128) as u64)
    };

    info.critical_warning = Some(blob[0]);
    // Bytes 1..=2: Composite Temperature (Kelvin, LE u16)
    info.temp_c = k_to_c(u16::from_le_bytes([blob[1], blob[2]]));
    if blob[3] <= 100 {
        info.available_spare_pct = Some(blob[3]);
    }
    if blob[4] <= 100 {
        info.spare_threshold_pct = Some(blob[4]);
    }
    // Byte 5: Percentage Used (0..=100+)
    info.percentage_used = Some(blob[5]);
    info.health_pct = Some(100u8.saturating_sub(blob[5]));

    // Bytes 32..48: Data Units Read (128-bit LE, each unit = 1000 * 512 bytes)
    if let Some(rd_units) = read_u128_u64(32) {
        if rd_units > 0 {
            info.read_tb = Some((rd_units as f64) * 512_000.0 / 1_000_000_000_000.0);
        }
    }
    // Bytes 48..64: Data Units Written (128-bit LE, each unit = 1000 * 512 bytes)
    if let Some(wr_units) = read_u128_u64(48) {
        if wr_units > 0 {
            info.written_tb = Some((wr_units as f64) * 512_000.0 / 1_000_000_000_000.0);
        }
    }

    info.host_read_cmds = read_u128_u64(64);
    info.host_write_cmds = read_u128_u64(80);
    info.controller_busy_mins = read_u128_u64(96);
    info.power_cycles = read_u128_u64(112);
    info.power_on_hours = read_u128_u64(128);
    info.unsafe_shutdowns = read_u128_u64(144);
    info.media_errors = read_u128_u64(160);
    info.error_log_entries = read_u128_u64(176);

    if blob.len() >= 200 {
        info.warning_temp_mins = Some(u32::from_le_bytes([blob[192], blob[193], blob[194], blob[195]]));
        info.critical_temp_mins = Some(u32::from_le_bytes([blob[196], blob[197], blob[198], blob[199]]));
    }

    // Bytes 200..=215: Optional NVMe Temperature Sensors 1..=8 (2 bytes LE Kelvin each)
    for idx in 0..8 {
        let off = 200 + idx * 2;
        if blob.len() >= off + 2 {
            info.sensors_c[idx] = k_to_c(u16::from_le_bytes([blob[off], blob[off + 1]]));
        }
    }

    info
}

/// Sample all active physical block storage drives (internal SSD + external USB/TB4/USB4 enclosures)
/// directly via IOKit in `< 1ms` with zero subprocesses.
#[cfg(target_os = "macos")]
pub fn sample_all_block_devices() -> Vec<BlockDeviceRawStats> {
    let mut out = Vec::new();
    for_each_service_entry("IOBlockStorageDriver", |driver_entry, driver_dict| {
        let mut bsd_name: Option<String> = None;
        let mut capacity_bytes = 0u64;
        for_each_child_service(driver_entry, |child| {
            if bsd_name.is_some() {
                return;
            }
            if let Some(cd) = read_entry_properties(child) {
                if let Some(bn) = cf_dict_get_string(&cd, "BSD Name") {
                    bsd_name = Some(bn);
                    capacity_bytes = cf_dict_get_i64(&cd, "Size").unwrap_or(0).max(0) as u64;
                }
            }
        });
        let Some(bsd) = bsd_name else {
            return;
        };
        if capacity_bytes == 0 {
            return;
        }

        let mut stat = BlockDeviceRawStats {
            bsd_name: bsd,
            capacity_bytes,
            ..Default::default()
        };

        if let Some(stats) = cf_dict_get_subdict(driver_dict, "Statistics") {
            stat.bytes_read = cf_dict_get_i64(&stats, "Bytes (Read)").unwrap_or(0).max(0) as u64;
            stat.bytes_write = cf_dict_get_i64(&stats, "Bytes (Write)").unwrap_or(0).max(0) as u64;
            stat.ops_read = cf_dict_get_i64(&stats, "Operations (Read)").unwrap_or(0).max(0) as u64;
            stat.ops_write = cf_dict_get_i64(&stats, "Operations (Write)").unwrap_or(0).max(0) as u64;
            stat.total_time_read_ns = cf_dict_get_i64(&stats, "Total Time (Read)").unwrap_or(0).max(0) as u64;
            stat.total_time_write_ns = cf_dict_get_i64(&stats, "Total Time (Write)").unwrap_or(0).max(0) as u64;
            stat.errors_read = cf_dict_get_i64(&stats, "Errors (Read)").unwrap_or(0).max(0) as u64;
            stat.errors_write = cf_dict_get_i64(&stats, "Errors (Write)").unwrap_or(0).max(0) as u64;
            stat.retries_read = cf_dict_get_i64(&stats, "Retries (Read)").unwrap_or(0).max(0) as u64;
            stat.retries_write = cf_dict_get_i64(&stats, "Retries (Write)").unwrap_or(0).max(0) as u64;
        }

        // Walk up to 5 ancestors to pull Device Characteristics, Protocol Characteristics & NVMeSMARTData
        let mut cur = get_parent_service(driver_entry);
        let mut depth = 0usize;
        while let Some(node) = cur {
            if let Some(pd) = read_entry_properties(node) {
                if stat.product_name.is_empty() {
                    if let Some(dc) = cf_dict_get_subdict(&pd, "Device Characteristics") {
                        if let Some(pn) = cf_dict_get_string(&dc, "Product Name") {
                            let t = pn.trim().to_string();
                            if !t.is_empty() {
                                stat.product_name = t;
                            }
                        }
                        if stat.vendor_name.is_none() {
                            stat.vendor_name = cf_dict_get_string(&dc, "Vendor Name")
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty());
                        }
                        if stat.firmware_rev.is_none() {
                            stat.firmware_rev = cf_dict_get_string(&dc, "Product Revision Level")
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty());
                        }
                        if stat.serial_number.is_none() {
                            stat.serial_number = cf_dict_get_string(&dc, "Serial Number")
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty());
                        }
                    }
                }
                if stat.interconnect.is_empty() {
                    if let Some(pc) = cf_dict_get_subdict(&pd, "Protocol Characteristics") {
                        if let Some(ic) = cf_dict_get_string(&pc, "Physical Interconnect") {
                            stat.interconnect = ic;
                        }
                        if let Some(loc) = cf_dict_get_string(&pc, "Physical Interconnect Location") {
                            if loc.eq_ignore_ascii_case("External") {
                                stat.is_external = true;
                            }
                        }
                    }
                }
                if stat.power_state_cur.is_none() {
                    if let Some(pm) = cf_dict_get_subdict(&pd, "IOPowerManagement") {
                        let cur_p = cf_dict_get_i64(&pm, "CurrentPowerState")
                            .or_else(|| cf_dict_get_i64(&pm, "DevicePowerState"));
                        let max_p = cf_dict_get_i64(&pm, "MaxPowerState");
                        if let (Some(c), Some(m)) = (cur_p, max_p) {
                            if m > 0 {
                                stat.power_state_cur = Some(c.clamp(0, 255) as u8);
                                stat.power_state_max = Some(m.clamp(0, 255) as u8);
                            }
                        }
                    }
                }
                if stat.smart.temp_c.is_none() && stat.smart.health_pct.is_none() {
                    if let Some(blob) = cf_dict_get_bytes(&pd, "NVMeSMARTData") {
                        let parsed = parse_nvme_smart_log(&blob);
                        if parsed.temp_c.is_some() || parsed.health_pct.is_some() {
                            stat.smart = parsed;
                        }
                    }
                }
                if ((stat.smart.temp_c.is_none() && stat.smart.health_pct.is_none())
                    || stat.nvme_specs.is_none())
                    && cf_dict_get_subdict(&pd, "IOCFPlugInTypes").is_some()
                {
                    let (smart_opt, ident_opt) = read_nvme_smart_and_identity(node);
                    if stat.smart.temp_c.is_none() && stat.smart.health_pct.is_none() {
                        if let Some(parsed) = smart_opt {
                            stat.smart = parsed;
                        }
                    }
                    if let Some(ident) = ident_opt {
                        if stat.vendor_name.is_none() {
                            stat.vendor_name = ident.vendor_name;
                        }
                        if stat.firmware_rev.is_none() {
                            stat.firmware_rev = ident.firmware;
                        }
                        if stat.serial_number.is_none() {
                            stat.serial_number = ident.serial;
                        }
                        if stat.product_name.is_empty() {
                            if let Some(m) = ident.model {
                                stat.product_name = m;
                            }
                        }
                        if stat.nvme_specs.is_none() {
                            stat.nvme_specs = Some(ident.specs);
                        }
                    }
                }
            }
            depth += 1;
            let next = if depth < 8 {
                get_parent_service(node)
            } else {
                None
            };
            unsafe { IOObjectRelease(node) };
            cur = next;
        }

        if stat.product_name.is_empty() {
            stat.product_name = stat.bsd_name.clone();
        }
        if stat.vendor_name.is_none() {
            let upper = stat.product_name.to_ascii_uppercase();
            stat.vendor_name = if upper.starts_with("APPLE") {
                Some("Apple Inc.".to_string())
            } else if upper.contains("SAMSUNG") {
                Some("Samsung Electronics".to_string())
            } else if upper.starts_with("WD") || upper.contains("WESTERN") || upper.contains("SANDISK") {
                Some("Western Digital / SanDisk".to_string())
            } else if upper.contains("KIOXIA") {
                Some("Kioxia".to_string())
            } else if upper.contains("CRUCIAL") || upper.contains("MICRON") {
                Some("Crucial / Micron".to_string())
            } else if upper.contains("KINGSTON") {
                Some("Kingston".to_string())
            } else if upper.contains("SK HYNIX") || upper.contains("HYNIX") {
                Some("SK hynix".to_string())
            } else if upper.contains("LEXAR") {
                Some("Lexar".to_string())
            } else if upper.contains("OWC") {
                Some("OWC".to_string())
            } else {
                None
            };
        }
        if stat.interconnect.is_empty() {
            stat.interconnect = if stat.is_external {
                "External".to_string()
            } else {
                "Internal".to_string()
            };
        }
        out.push(stat);
    });

    out.sort_by(|a, b| {
        b.is_external
            .cmp(&a.is_external)
            .then_with(|| a.bsd_name.cmp(&b.bsd_name))
    });
    out
}

#[cfg(not(target_os = "macos"))]
pub fn sample_all_block_devices() -> Vec<BlockDeviceRawStats> {
    Vec::new()
}

/// Map GPT Content UUID / scheme names to readable filesystem type and human role description.
pub fn friendly_partition_meta(content: &str, raw_label: &str) -> (&'static str, &'static str) {
    let up = content.to_ascii_uppercase();
    let lbl_low = raw_label.to_ascii_lowercase();
    if up == "69646961-6700-11AA-AA11-00306543ECAC" || lbl_low.contains("iboot") || lbl_low.contains("isc") {
        ("Apple_APFS_ISC", "引导与安全固件")
    } else if up == "7C3457EF-0000-11AA-AA11-00306543ECAC" || up == "APPLE_APFS" {
        ("Apple_APFS", "系统与用户数据")
    } else if up == "52637672-7900-11AA-AA11-00306543ECAC" || lbl_low.contains("recovery") {
        ("Apple_APFS_Recovery", "恢复与急救模式")
    } else if up == "C12A7328-F81F-11D2-BA4B-00A0C93EC93B" || lbl_low == "efi" {
        ("EFI System", "EFI 引导分区")
    } else if up == "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7" || up.contains("DOS") || up.contains("WINDOWS") {
        ("Basic Data", "exFAT/NTFS 数据")
    } else if up == "48465300-0000-11AA-AA11-00306543ECAC" || up == "APPLE_HFS" {
        ("Apple_HFS", "Mac OS 扩展")
    } else if up == "0FC63DAF-8483-4772-8E79-3D69D8477DE4" {
        ("Linux FS", "Linux 文件系统")
    } else {
        ("Data", "通用分区")
    }
}

/// Recognize generic APFS physical-store placeholder GPT labels (empty, `"Container"`,
/// `"Untitled"`, or `"Untitled <N>"`) and replace them using the dynamically discovered
/// inner APFS container BSD name (e.g. `disk7` -> `"APFS Container (disk7)"`).
/// Genuine custom GPT labels set by the user are always preserved verbatim.
pub fn normalize_apfs_container_label(raw_lbl: &str, container_bsd: Option<&str>) -> String {
    let trimmed = raw_lbl.trim();
    let lower = trimmed.to_ascii_lowercase();
    let is_placeholder = lower.is_empty()
        || lower == "container"
        || lower == "untitled"
        || lower
            .strip_prefix("untitled ")
            .map(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
            .unwrap_or(false);
    if is_placeholder {
        match container_bsd.filter(|s| !s.is_empty()) {
            Some(cb) => format!("APFS Container ({})", cb),
            None => "APFS Container".to_string(),
        }
    } else {
        trimmed.to_string()
    }
}

/// Read complete physical-to-logical drive anatomy (`Controller -> Whole Disk -> Partitions`)
/// directly via IOKit in `< 2ms` with zero subprocesses.
#[cfg(target_os = "macos")]
pub fn read_drive_layout(target_bsd: &str) -> Option<DriveLayoutInfo> {
    let mut found: Option<DriveLayoutInfo> = None;

    for_each_service_entry("IOBlockStorageDriver", |driver_entry, _driver_dict| {
        if found.is_some() {
            return;
        }
        let mut whole_media_entry = None;
        let mut whole_props = None;
        for_each_child_service(driver_entry, |child| {
            if whole_media_entry.is_some() {
                return;
            }
            if let Some(cd) = read_entry_properties(child) {
                if cf_dict_get_string(&cd, "BSD Name").as_deref() == Some(target_bsd) {
                    // Retain the info we need immediately within this callback scope
                    let total_bytes = cf_dict_get_i64(&cd, "Size").unwrap_or(0).max(0) as u64;
                    let block_size = cf_dict_get_i64(&cd, "Preferred Block Size").unwrap_or(4096).max(512) as u64;
                    let removable = cf_dict_get_bool(&cd, "Removable").unwrap_or(false);
                    let ejectable = cf_dict_get_bool(&cd, "Ejectable").unwrap_or(false);
                    let content = cf_dict_get_string(&cd, "Content").unwrap_or_default();
                    let scheme = if content.contains("GUID") {
                        "GPT (GUID Partition Table)".to_string()
                    } else if content.contains("FDisk") {
                        "MBR (Master Boot Record)".to_string()
                    } else if content.contains("Apple_partition") {
                        "APM (Apple Partition Map)".to_string()
                    } else if content.is_empty() {
                        "Raw / Unpartitioned".to_string()
                    } else {
                        content
                    };

                    // Collect child partition slices under IOGUIDPartitionScheme / FDiskPartitionScheme
                    let mut partitions = Vec::new();
                    for_each_child_service(child, |sub| {
                        let sub_props = read_entry_properties(sub);
                        let is_scheme = sub_props
                            .as_ref()
                            .and_then(|d| cf_dict_get_string(d, "IOClass"))
                            .map(|c| c.contains("PartitionScheme"))
                            .unwrap_or(false);
                        if is_scheme {
                            for_each_child_service(sub, |part| {
                                if let Some(pd) = read_entry_properties(part) {
                                    if let Some(p_bsd) = cf_dict_get_string(&pd, "BSD Name") {
                                        let p_size = cf_dict_get_i64(&pd, "Size").unwrap_or(0).max(0) as u64;
                                        let p_content = cf_dict_get_string(&pd, "Content")
                                            .or_else(|| cf_dict_get_string(&pd, "Content Hint"))
                                            .unwrap_or_default();
                                        let raw_lbl = get_entry_name(part).unwrap_or_default();
                                        let (ctype, role) = friendly_partition_meta(&p_content, &raw_lbl);
                                        let label = if ctype == "Apple_APFS_ISC" {
                                            "iSCPreboot".to_string()
                                        } else if ctype == "Apple_APFS_Recovery" {
                                            "Recovery".to_string()
                                        } else if ctype == "Apple_APFS" {
                                            // Discover inner APFS container BSD name (e.g. `disk7`) dynamically from IOKit
                                            let mut container_bsd: Option<String> = None;
                                            for_each_child_service(part, |pchild| {
                                                if container_bsd.is_some() {
                                                    return;
                                                }
                                                let is_apfs_scheme = read_entry_properties(pchild)
                                                    .and_then(|d| cf_dict_get_string(&d, "IOClass"))
                                                    .map(|c| c == "AppleAPFSContainerScheme")
                                                    .unwrap_or(false);
                                                if is_apfs_scheme {
                                                    for_each_child_service(pchild, |m| {
                                                        if container_bsd.is_none() {
                                                            if let Some(md) = read_entry_properties(m) {
                                                                if let Some(b) = cf_dict_get_string(&md, "BSD Name") {
                                                                    container_bsd = Some(b);
                                                                }
                                                            }
                                                        }
                                                    });
                                                }
                                            });
                                            normalize_apfs_container_label(&raw_lbl, container_bsd.as_deref())
                                        } else if raw_lbl.is_empty() {
                                            p_bsd.clone()
                                        } else {
                                            raw_lbl
                                        };
                                        partitions.push(DiskPartitionInfo {
                                            bsd_name: p_bsd,
                                            label,
                                            size_bytes: p_size,
                                            content_type: ctype.to_string(),
                                            role_desc: role.to_string(),
                                            is_writable: cf_dict_get_bool(&pd, "Writable").unwrap_or(true),
                                        });
                                    }
                                }
                            });
                        }
                    });
                    partitions.sort_by(|a, b| a.bsd_name.cmp(&b.bsd_name));

                    whole_props = Some((total_bytes, block_size, removable, ejectable, scheme, partitions));
                    whole_media_entry = Some(());
                }
            }
        });

        if let Some((total_bytes, block_size_bytes, removable, ejectable, partition_scheme, partitions)) =
            whole_props
        {
            let mut controller_name = String::new();
            let mut trim_supported = None;

            let mut cur = get_parent_service(driver_entry);
            let mut depth = 0usize;
            while let Some(node) = cur {
                if let Some(pd) = read_entry_properties(node) {
                    if trim_supported.is_none() {
                        if let Some(feat) = cf_dict_get_subdict(&pd, "IOStorageFeatures") {
                            trim_supported = cf_dict_get_bool(&feat, "Unmap");
                        }
                    }
                    if controller_name.is_empty() {
                        if let Some(cls) = cf_dict_get_string(&pd, "IOClass") {
                            if cls.contains("NVMeController") {
                                controller_name = if cls.contains("ANS") {
                                    "Apple SSD Controller".to_string()
                                } else {
                                    cls
                                };
                            }
                        }
                    }
                    if controller_name.is_empty() {
                        if let Some(pc) = cf_dict_get_subdict(&pd, "Protocol Characteristics") {
                            if let Some(ic) = cf_dict_get_string(&pc, "Physical Interconnect") {
                                if ic.contains("Apple Fabric") {
                                    controller_name = "Apple SSD Controller".to_string();
                                } else {
                                    controller_name = format!("{} Storage Controller", ic);
                                }
                            }
                        }
                    }
                }
                depth += 1;
                let next = if depth < 5 {
                    get_parent_service(node)
                } else {
                    None
                };
                unsafe { IOObjectRelease(node) };
                cur = next;
            }
            if controller_name.is_empty() {
                controller_name = "Storage Controller".to_string();
            }

            found = Some(DriveLayoutInfo {
                controller_name,
                partition_scheme,
                block_size_bytes,
                total_bytes,
                removable,
                ejectable,
                trim_supported,
                partitions,
            });
        }
    });

    found
}

#[cfg(not(target_os = "macos"))]
pub fn read_drive_layout(_target_bsd: &str) -> Option<DriveLayoutInfo> {
    None
}

/// Fast targeted poll for a single disk by BSD name (e.g. `"disk4"`).
pub fn sample_block_device_stats(bsd_name: &str) -> Option<BlockDeviceRawStats> {
    sample_all_block_devices()
        .into_iter()
        .find(|d| d.bsd_name == bsd_name)
}

fn storage_device_entries() -> Vec<IoDevice> {
    sample_all_block_devices()
        .into_iter()
        .map(|s| {
            let transport = if s.interconnect.contains("Apple Fabric") {
                "Apple NVMe".to_string()
            } else if s.interconnect.contains("PCI") {
                if s.is_external {
                    "TB/PCIe".to_string()
                } else {
                    "PCIe NVMe".to_string()
                }
            } else if s.interconnect.contains("USB") {
                "USB Storage".to_string()
            } else {
                s.interconnect.clone()
            };
            let cap_str = format_bytes_human(s.capacity_bytes);
            let mut detail_parts = vec![s.bsd_name.clone()];
            if s.is_external {
                detail_parts.push("EXT".to_string());
            } else {
                detail_parts.push("INT".to_string());
            }
            if let Some(t) = s.smart.temp_c {
                detail_parts.push(format!("{:.0}°C", t));
            }
            if let Some(h) = s.smart.health_pct {
                detail_parts.push(format!("{}%", h));
            }
            if let Some(ref fw) = s.firmware_rev {
                detail_parts.push(format!("FW {}", fw));
            }
            IoDevice {
                kind: IoDeviceKind::Storage,
                name: s.product_name,
                connected: true,
                vendor: s.vendor_name,
                transport,
                speed_or_spec: cap_str,
                detail: detail_parts.join(" · "),
                is_hub: false,
                bsd_name: Some(s.bsd_name),
                capacity_bytes: Some(s.capacity_bytes),
                is_external: s.is_external,
            }
        })
        .collect()
}

/// Collect connected displays, audio devices, USB peripherals/hubs, and Thunderbolt/USB4 buses.
pub fn scan_io_devices() -> IoDevicesSnapshot {
    #[cfg(target_os = "macos")]
    {
        let mut devices = Vec::new();

        // 1. Displays, Audio & Thunderbolt/USB4 via system_profiler JSON (~200ms)
        if let Ok(out) = std::process::Command::new("/usr/sbin/system_profiler")
            .args([
                "-json",
                "SPDisplaysDataType",
                "SPAudioDataType",
                "SPThunderboltDataType",
            ])
            .output()
            .or_else(|_| {
                std::process::Command::new("system_profiler")
                    .args([
                        "-json",
                        "SPDisplaysDataType",
                        "SPAudioDataType",
                        "SPThunderboltDataType",
                    ])
                    .output()
            })
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                devices.extend(parse_sp_io_json(&text));
            }
        }

        // 2. USB devices via `ioreg -c IOUSBHostDevice -r -l` (works on macOS 27 where SPUSBDataType is empty)
        if let Ok(out) = std::process::Command::new("/usr/sbin/ioreg")
            .args(["-c", "IOUSBHostDevice", "-r", "-l"])
            .output()
            .or_else(|_| {
                std::process::Command::new("ioreg")
                    .args(["-c", "IOUSBHostDevice", "-r", "-l"])
                    .output()
            })
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                devices.extend(parse_ioreg_usb_devices(&text));
            }
        }

        // 3. Block storage devices (external USB/TB4/USB4 enclosures like OWC 1M2 80G + internal NVMe)
        devices.extend(storage_device_entries());

        sort_io_devices(&mut devices);
        IoDevicesSnapshot { devices }
    }

    #[cfg(target_os = "linux")]
    {
        let mut devices = scan_linux_usb();
        devices.extend(scan_linux_drm());
        // 3. Block storage devices (external USB/TB4/USB4 enclosures like OWC 1M2 80G + internal NVMe)
        devices.extend(storage_device_entries());

        sort_io_devices(&mut devices);
        IoDevicesSnapshot { devices }
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        IoDevicesSnapshot::default()
    }
}

/// Sort order: External Storage -> Connected TB/USB4 -> Display -> Audio -> USB peripherals -> Internal Storage -> USB Hubs -> Idle TB.
pub fn sort_io_devices(devices: &mut [IoDevice]) {
    let rank = |d: &IoDevice| -> u8 {
        match (d.kind, d.connected, d.is_hub, d.is_external) {
            (IoDeviceKind::Storage, true, _, true) => 0,
            (IoDeviceKind::Thunderbolt, true, _, _) => 1,
            (IoDeviceKind::Storage, true, _, false) => 2,
            (IoDeviceKind::Display, true, _, _) => 3,
            (IoDeviceKind::Audio, true, _, _) => 4,
            (IoDeviceKind::Usb, true, false, _) => 5,
            (IoDeviceKind::Usb, true, true, _) => 6,
            (IoDeviceKind::Thunderbolt, false, _, _) => 7,
            _ => 8,
        }
    };
    devices.sort_by(|a, b| {
        rank(a).cmp(&rank(b)).then_with(|| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        })
    });
}

fn usb_speed_label(code: i64) -> &'static str {
    match code {
        0 => "1.5 Mbps",
        1 => "12 Mbps",
        2 => "480 Mbps",
        3 => "5 Gbps",
        4 => "10 Gbps",
        5 => "20 Gbps",
        _ => "-",
    }
}

fn usb_gen_label(code: i64) -> &'static str {
    match code {
        0 => "USB 1.0",
        1 => "USB 1.1",
        2 => "USB 2.0",
        3 => "USB 3.0",
        4 => "USB 3.1",
        5 => "USB 3.2",
        _ => "USB",
    }
}

/// Parse `system_profiler -json SPDisplaysDataType SPAudioDataType SPThunderboltDataType`.
pub fn parse_sp_io_json(json_str: &str) -> Vec<IoDevice> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(json_str) else {
        return Vec::new();
    };
    let mut out = Vec::new();

    // Displays
    if let Some(gpus) = root.get("SPDisplaysDataType").and_then(|v| v.as_array()) {
        for gpu in gpus {
            if let Some(ndrvs) = gpu.get("spdisplays_ndrvs").and_then(|v| v.as_array()) {
                for nd in ndrvs {
                    let name = nd
                        .get("_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Display")
                        .trim()
                        .to_string();
                    let res = nd
                        .get("_spdisplays_resolution")
                        .and_then(|v| v.as_str())
                        .unwrap_or("-")
                        .replace(" x ", "×")
                        .replace(".00Hz", "Hz");
                    let conn = nd
                        .get("spdisplays_connection_type")
                        .and_then(|v| v.as_str())
                        .map(|s| {
                            if s.contains("internal") {
                                "Built-in"
                            } else if s.contains("displayport") {
                                "DP"
                            } else if s.contains("hdmi") {
                                "HDMI"
                            } else {
                                s
                            }
                        })
                        .unwrap_or("Display");
                    out.push(IoDevice {
                        kind: IoDeviceKind::Display,
                        name,
                        connected: true,
                        vendor: None,
                        transport: conn.to_string(),
                        speed_or_spec: res,
                        detail: String::new(),
                        is_hub: false,
                        bsd_name: None,
                        capacity_bytes: None,
                        is_external: false,
                    });
                }
            }
        }
    }

    // Audio
    if let Some(audio_arr) = root.get("SPAudioDataType").and_then(|v| v.as_array()) {
        for grp in audio_arr {
            if let Some(items) = grp.get("_items").and_then(|v| v.as_array()) {
                for it in items {
                    let name = it
                        .get("_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Audio")
                        .trim()
                        .to_string();
                    let tr_raw = it
                        .get("coreaudio_device_transport")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let tr = if tr_raw.contains("hdmi") {
                        "HDMI"
                    } else if tr_raw.contains("displayport") {
                        "DP"
                    } else if tr_raw.contains("builtin") {
                        "Built-in"
                    } else if tr_raw.contains("usb") {
                        "USB"
                    } else if tr_raw.contains("bluetooth") {
                        "BT"
                    } else {
                        "Audio"
                    };
                    let out_ch = it.get("coreaudio_device_output").and_then(|v| v.as_u64());
                    let in_ch = it.get("coreaudio_device_input").and_then(|v| v.as_u64());
                    let spec = match (out_ch, in_ch) {
                        (Some(o), Some(i)) if o > 0 && i > 0 => format!("{}out/{}in", o, i),
                        (Some(o), _) if o > 0 => format!("{}ch Out", o),
                        (_, Some(i)) if i > 0 => format!("{}ch In", i),
                        _ => "-".to_string(),
                    };
                    let sr = it
                        .get("coreaudio_device_srate")
                        .and_then(|v| v.as_u64())
                        .map(|r| format!("{} kHz", r / 1000))
                        .unwrap_or_default();
                    out.push(IoDevice {
                        kind: IoDeviceKind::Audio,
                        name,
                        connected: true,
                        vendor: it
                            .get("coreaudio_device_manufacturer")
                            .and_then(|v| v.as_str())
                            .map(str::to_string),
                        transport: tr.to_string(),
                        speed_or_spec: spec,
                        detail: sr,
                        is_hub: false,
                        bsd_name: None,
                        capacity_bytes: None,
                        is_external: false,
                    });
                }
            }
        }
    }

    // Thunderbolt / USB4 buses
    if let Some(tbs) = root.get("SPThunderboltDataType").and_then(|v| v.as_array()) {
        for bus in tbs {
            let raw_name = bus
                .get("_name")
                .and_then(|v| v.as_str())
                .unwrap_or("TB Bus");
            let label = if let Some(idx) = raw_name.rsplit('_').next() {
                format!("Thunderbolt/USB4 Bus {}", idx)
            } else {
                raw_name.to_string()
            };
            let items = bus
                .get("_items")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            if items.is_empty() {
                out.push(IoDevice {
                    kind: IoDeviceKind::Thunderbolt,
                    name: label,
                    connected: false,
                    vendor: None,
                    transport: "TB/USB4".to_string(),
                    speed_or_spec: "Idle".to_string(),
                    detail: String::new(),
                    is_hub: false,
                    bsd_name: None,
                    capacity_bytes: None,
                    is_external: false,
                });
            } else {
                for sub in items {
                    let sname = sub
                        .get("_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("TB Device")
                        .to_string();
                    let speed = sub
                        .get("current_speed_key")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Connected")
                        .to_string();
                    out.push(IoDevice {
                        kind: IoDeviceKind::Thunderbolt,
                        name: sname,
                        connected: true,
                        vendor: sub
                            .get("vendor_name")
                            .and_then(|v| v.as_str())
                            .map(str::to_string),
                        transport: "TB/USB4".to_string(),
                        speed_or_spec: speed,
                        detail: label.clone(),
                        is_hub: false,
                        bsd_name: None,
                        capacity_bytes: None,
                        is_external: true,
                    });
                }
            }
        }
    }

    out
}

#[derive(Default)]
struct UsbBuilder {
    name: Option<String>,
    vendor: Option<String>,
    vid: Option<i64>,
    pid: Option<i64>,
    serial: Option<String>,
    speed: Option<i64>,
    dev_class: Option<i64>,
}

impl UsbBuilder {
    fn finish(self) -> Option<IoDevice> {
        let name = self.name?;
        let is_hub = self.dev_class == Some(9) || name.to_ascii_lowercase().contains("hub");
        let speed_code = self.speed.unwrap_or(-1);
        let mut detail_parts = Vec::new();
        if let (Some(v), Some(p)) = (self.vid, self.pid) {
            detail_parts.push(format!("0x{:04X}:0x{:04X}", v, p));
        }
        if let Some(sn) = self.serial {
            if !sn.trim_matches('0').is_empty() {
                detail_parts.push(format!("S/N {}", sn));
            }
        }
        Some(IoDevice {
            kind: IoDeviceKind::Usb,
            name,
            connected: true,
            vendor: self.vendor,
            transport: usb_gen_label(speed_code).to_string(),
            speed_or_spec: usb_speed_label(speed_code).to_string(),
            detail: detail_parts.join(" · "),
            is_hub,
            bsd_name: None,
            capacity_bytes: None,
            is_external: false,
        })
    }
}

/// Parse `ioreg -c IOUSBHostDevice -r -l` into deduplicated USB devices (skipping duplicate child interfaces).
pub fn parse_ioreg_usb_devices(output: &str) -> Vec<IoDevice> {
    let mut stack: Vec<(usize, UsbBuilder)> = Vec::new();
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for line in output.lines() {
        let indent = line
            .bytes()
            .take_while(|&b| b == b' ' || b == b'|')
            .count();
        let trimmed = line[indent..].trim_end();

        if trimmed.starts_with("+-o ") {
            while let Some((top_ind, _)) = stack.last() {
                if indent <= *top_ind {
                    if let Some((_, b)) = stack.pop() {
                        if let Some(dev) = b.finish() {
                            let key = (dev.name.clone(), dev.detail.clone(), dev.transport.clone());
                            if seen.insert(key) {
                                out.push(dev);
                            }
                        }
                    }
                } else {
                    break;
                }
            }
            if trimmed.contains("<class IOUSBHostDevice") {
                let raw_name = trimmed
                    .trim_start_matches("+-o ")
                    .split("  <class")
                    .next()
                    .unwrap_or("")
                    .split('@')
                    .next()
                    .unwrap_or("")
                    .trim();
                let mut b = UsbBuilder::default();
                if !raw_name.is_empty() {
                    b.name = Some(raw_name.to_string());
                }
                stack.push((indent, b));
            }
            continue;
        }

        // Only attach direct properties belonging to the topmost IOUSBHostDevice (not nested interfaces!)
        if let Some((top_ind, cur)) = stack.last_mut() {
            // Direct IOUSBHostDevice properties live at indent <= top_ind + 8 before any sub-node overrides
            if indent > *top_ind + 8 {
                continue;
            }
            if let Some(v) = extract_str(trimmed, "\"USB Product Name\"") {
                cur.name = Some(v.to_string());
            } else if let Some(v) = extract_str(trimmed, "\"USB Vendor Name\"") {
                cur.vendor = Some(v.to_string());
            } else if let Some(v) = extract_str(trimmed, "\"USB Serial Number\"") {
                cur.serial = Some(v.to_string());
            } else if let Some(v) = extract_int(trimmed, "\"idVendor\"") {
                cur.vid = Some(v);
            } else if let Some(v) = extract_int(trimmed, "\"idProduct\"") {
                cur.pid = Some(v);
            } else if let Some(v) = extract_int(trimmed, "\"Device Speed\"") {
                cur.speed = Some(v);
            } else if let Some(v) = extract_int(trimmed, "\"bDeviceClass\"") {
                cur.dev_class = Some(v);
            }
        }
    }

    while let Some((_, b)) = stack.pop() {
        if let Some(dev) = b.finish() {
            let key = (dev.name.clone(), dev.detail.clone(), dev.transport.clone());
            if seen.insert(key) {
                out.push(dev);
            }
        }
    }

    // Hide Apple's internal root hub entries so user sees real plugged hubs/peripherals first
    out.retain(|d| {
        !(d.is_hub
            && d.vendor.as_deref() == Some("Apple")
            && (d.name == "USB2.0 Hub" || d.name == "USB3.1 Hub"))
    });
    out
}

fn extract_str<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(key)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim();
    rest.strip_prefix('"')?.strip_suffix('"')
}

fn extract_int(line: &str, key: &str) -> Option<i64> {
    let rest = line.strip_prefix(key)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim();
    rest.parse::<i64>().ok()
}

#[cfg(target_os = "linux")]
fn scan_linux_usb() -> Vec<IoDevice> {
    let Ok(entries) = std::fs::read_dir("/sys/bus/usb/devices") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        let Ok(prod) = std::fs::read_to_string(p.join("product")) else {
            continue;
        };
        let name = prod.trim().to_string();
        if name.is_empty() || name.contains("Host Controller") {
            continue;
        }
        let vendor = std::fs::read_to_string(p.join("manufacturer"))
            .ok()
            .map(|s| s.trim().to_string());
        let speed = std::fs::read_to_string(p.join("speed"))
            .ok()
            .map(|s| format!("{} Mbps", s.trim()))
            .unwrap_or_else(|| "-".to_string());
        let is_hub = name.to_ascii_lowercase().contains("hub");
        out.push(IoDevice {
            kind: IoDeviceKind::Usb,
            name,
            connected: true,
            vendor,
            transport: "USB".to_string(),
            speed_or_spec: speed,
            detail: String::new(),
            is_hub,
            bsd_name: None,
            capacity_bytes: None,
            is_external: false,
        });
    }
    out
}

#[cfg(target_os = "linux")]
fn scan_linux_drm() -> Vec<IoDevice> {
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let fname = entry.file_name().to_string_lossy().to_string();
        if !fname.contains('-') {
            continue;
        }
        let status = std::fs::read_to_string(entry.path().join("status")).unwrap_or_default();
        if status.trim() == "connected" {
            out.push(IoDevice {
                kind: IoDeviceKind::Display,
                name: fname,
                connected: true,
                vendor: None,
                transport: "DRM".to_string(),
                speed_or_spec: "Connected".to_string(),
                detail: String::new(),
                is_hub: false,
                bsd_name: None,
                capacity_bytes: None,
                is_external: false,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sp_io_and_ioreg_usb() {
        let sp = r#"{
  "SPDisplaysDataType": [{
    "spdisplays_ndrvs": [{
      "_name": "MAG274UPF",
      "_spdisplays_resolution": "1920 x 1080 @ 120.00Hz"
    }]
  }],
  "SPAudioDataType": [{
    "_items": [
      {"_name": "MAG274UPF", "coreaudio_device_output": 2, "coreaudio_device_transport": "coreaudio_device_type_hdmi"},
      {"_name": "Mac mini Speakers", "coreaudio_device_output": 2, "coreaudio_device_transport": "coreaudio_device_type_builtin"}
    ]
  }],
  "SPThunderboltDataType": [
    {"_name": "thunderboltusb4_bus_0", "_items": []}
  ]
}"#;
        let mut devs = parse_sp_io_json(sp);
        let usb_raw = r#"
+-o USB3.1 Hub@03200000  <class IOUSBHostDevice, id 0x1>
  |   "bDeviceClass" = 9
  |   "USB Vendor Name" = "Apple"
  |   "USB Product Name" = "USB3.1 Hub"
  |   "Device Speed" = 4
  +-o usb3-hub-port1@03210000  <class AppleUSB30HubPort, id 0x2>
    +-o AX88179A@03211000  <class IOUSBHostDevice, id 0x3>
      |   "bDeviceClass" = 0
      |   "USB Vendor Name" = "ASIX"
      |   "USB Product Name" = "AX88179A"
      |   "Device Speed" = 3
      |   "idVendor" = 2965
      |   "idProduct" = 6032
      |   "USB Serial Number" = "0068DA73A9A75E"
"#;
        devs.extend(parse_ioreg_usb_devices(usb_raw));
        sort_io_devices(&mut devs);

        assert_eq!(devs.len(), 5);
        assert_eq!(devs[0].kind, IoDeviceKind::Display);
        assert_eq!(devs[0].speed_or_spec, "1920×1080 @ 120Hz");
        assert_eq!(devs[1].name, "Mac mini Speakers");
        assert_eq!(devs[2].name, "MAG274UPF");
        assert_eq!(devs[3].name, "AX88179A");
        assert_eq!(devs[3].speed_or_spec, "5 Gbps");
        assert_eq!(devs[3].transport, "USB 3.0");
        assert_eq!(devs[4].kind, IoDeviceKind::Thunderbolt);
        assert!(!devs[4].connected);
    }

    #[test]
    fn parses_nvme_smart_log_temp_health_and_tbw() {
        let mut blob = vec![0u8; 512];
        // Critical Warning: 0x00
        blob[0] = 0x00;
        // Composite temperature: 318 K = 44.85 C
        blob[1..=2].copy_from_slice(&318u16.to_le_bytes());
        // Available Spare: 100%, Threshold: 10%
        blob[3] = 100;
        blob[4] = 10;
        // Percentage used: 3% -> health 97%
        blob[5] = 3;
        // Data Units Read: 2_000_000 -> ~1.024 TB
        blob[32..40].copy_from_slice(&2_000_000u64.to_le_bytes());
        // Data Units Written: 4_000_000 -> ~2.048 TB
        blob[48..56].copy_from_slice(&4_000_000u64.to_le_bytes());
        // Host Read / Write Commands
        blob[64..72].copy_from_slice(&409_700u64.to_le_bytes());
        blob[80..88].copy_from_slice(&309_690u64.to_le_bytes());
        // Controller Busy Time: 2 min
        blob[96..104].copy_from_slice(&2u64.to_le_bytes());
        // Power Cycles: 2
        blob[112..120].copy_from_slice(&2u64.to_le_bytes());
        // Power On Hours: 120
        blob[128..136].copy_from_slice(&120u64.to_le_bytes());
        // Unsafe Shutdowns: 1
        blob[144..152].copy_from_slice(&1u64.to_le_bytes());
        // Media Errors: 0, Error Log Entries: 0
        blob[192..196].copy_from_slice(&5u32.to_le_bytes());
        blob[196..200].copy_from_slice(&1u32.to_le_bytes());
        // Sensor 1: 315 K = 41.85 C, Sensor 2: 328 K = 54.85 C
        blob[200..=201].copy_from_slice(&315u16.to_le_bytes());
        blob[202..=203].copy_from_slice(&328u16.to_le_bytes());

        let s = parse_nvme_smart_log(&blob);
        assert_eq!(s.critical_warning, Some(0));
        assert!((s.temp_c.unwrap() - 44.85).abs() < 0.1);
        assert_eq!(s.available_spare_pct, Some(100));
        assert_eq!(s.spare_threshold_pct, Some(10));
        assert_eq!(s.percentage_used, Some(3));
        assert!((s.sensors_c[0].unwrap() - 41.85).abs() < 0.1);
        assert!((s.sensors_c[1].unwrap() - 54.85).abs() < 0.1);
        assert!(s.sensors_c[2].is_none());
        assert_eq!(s.health_pct, Some(97));
        assert!((s.read_tb.unwrap() - 1.024).abs() < 0.01);
        assert!((s.written_tb.unwrap() - 2.048).abs() < 0.01);
        assert_eq!(s.host_read_cmds, Some(409_700));
        assert_eq!(s.host_write_cmds, Some(309_690));
        assert_eq!(s.controller_busy_mins, Some(2));
        assert_eq!(s.power_cycles, Some(2));
        assert_eq!(s.power_on_hours, Some(120));
        assert_eq!(s.unsafe_shutdowns, Some(1));
        assert_eq!(s.media_errors, Some(0));
        assert_eq!(s.error_log_entries, Some(0));
        assert_eq!(s.warning_temp_mins, Some(5));
        assert_eq!(s.critical_temp_mins, Some(1));
    }

    #[test]
    fn parses_nvme_identify_controller_specs_and_power_states() {
        let mut id = vec![0u8; 4096];
        id[0..2].copy_from_slice(&0x15b7u16.to_le_bytes());
        id[4..16].copy_from_slice(b"260901800111");
        id[24..55].copy_from_slice(b"Sandisk Optimus GX Pro 8100 2TB");
        id[64..72].copy_from_slice(b"830ZRR0A");
        // IEEE OUI 0x001b44 (stored LSB first at 73..=75)
        id[73] = 0x44;
        id[74] = 0x1b;
        id[75] = 0x00;
        // MDTS = 8 -> 256 pages
        id[77] = 8;
        // CNTLID = 1
        id[78..80].copy_from_slice(&1u16.to_le_bytes());
        // VER = 2.0 (0x00020000)
        id[80..84].copy_from_slice(&0x0002_0000u32.to_le_bytes());
        // FRMW = 0x14 (2 slots, no reset required)
        id[260] = 0x14;
        // NPSS = 4 (5 states: PS0..PS4)
        id[263] = 4;
        // WCTEMP = 363 K (90 C), CCTEMP = 367 K (94 C)
        id[266..268].copy_from_slice(&363u16.to_le_bytes());
        id[268..270].copy_from_slice(&367u16.to_le_bytes());
        // NN = 1
        id[516..520].copy_from_slice(&1u32.to_le_bytes());
        // PS0: max 8.00W (800 * 0.01), active 7.52W (752 * 0.01, scale=2 in bits 7:6)
        let ps0 = 2048;
        id[ps0..ps0 + 2].copy_from_slice(&800u16.to_le_bytes());
        id[ps0 + 3] = 0x00;
        id[ps0 + 20..ps0 + 22].copy_from_slice(&752u16.to_le_bytes());
        id[ps0 + 22] = 2 << 6;
        // PS3: non-operational, max 0.0450W (450 * 0.0001, flags=0x03), ent 1500, ex 8500
        let ps3 = 2048 + 3 * 32;
        id[ps3..ps3 + 2].copy_from_slice(&450u16.to_le_bytes());
        id[ps3 + 3] = 0x03;
        id[ps3 + 4..ps3 + 8].copy_from_slice(&1500u32.to_le_bytes());
        id[ps3 + 8..ps3 + 12].copy_from_slice(&8500u32.to_le_bytes());
        // PS4: non-operational, max 0.0030W (30 * 0.0001, flags=0x03), ent 1400, ex 48500
        let ps4 = 2048 + 4 * 32;
        id[ps4..ps4 + 2].copy_from_slice(&30u16.to_le_bytes());
        id[ps4 + 3] = 0x03;
        id[ps4 + 4..ps4 + 8].copy_from_slice(&1400u32.to_le_bytes());
        id[ps4 + 8..ps4 + 12].copy_from_slice(&48500u32.to_le_bytes());

        let parsed = parse_nvme_identify_controller(&id);
        assert_eq!(parsed.vendor_name.as_deref(), Some("Western Digital / SanDisk"));
        assert_eq!(parsed.serial.as_deref(), Some("260901800111"));
        assert_eq!(parsed.model.as_deref(), Some("Sandisk Optimus GX Pro 8100 2TB"));
        assert_eq!(parsed.firmware.as_deref(), Some("830ZRR0A"));
        assert_eq!(parsed.specs.pci_vendor_id, Some(0x15b7));
        assert_eq!(parsed.specs.ieee_oui, Some(0x001b44));
        assert_eq!(parsed.specs.controller_id, Some(1));
        assert_eq!(parsed.specs.nvme_version.as_deref(), Some("2.0"));
        assert_eq!(parsed.specs.num_namespaces, Some(1));
        assert_eq!(parsed.specs.max_transfer_pages, Some(256));
        assert_eq!(parsed.specs.warn_temp_c, Some(90));
        assert_eq!(parsed.specs.crit_temp_c, Some(94));
        assert_eq!(parsed.specs.fw_slots, Some(2));
        assert!(parsed.specs.fw_no_reset);
        assert_eq!(parsed.specs.power_states.len(), 3);
        assert_eq!(parsed.specs.power_states[0].state, 0);
        assert!(parsed.specs.power_states[0].operational);
        assert!((parsed.specs.power_states[0].max_watts - 8.00).abs() < 0.001);
        assert!((parsed.specs.power_states[0].active_watts.unwrap() - 7.52).abs() < 0.001);
        assert_eq!(parsed.specs.power_states[1].state, 3);
        assert!(!parsed.specs.power_states[1].operational);
        assert!((parsed.specs.power_states[1].max_watts - 0.0450).abs() < 0.0001);
        assert_eq!(parsed.specs.power_states[1].entry_lat_us, 1500);
        assert_eq!(parsed.specs.power_states[1].exit_lat_us, 8500);
        assert_eq!(parsed.specs.power_states[2].state, 4);
        assert!((parsed.specs.power_states[2].max_watts - 0.0030).abs() < 0.0001);
    }

    #[test]
    fn normalizes_generic_apfs_container_placeholders() {
        assert_eq!(normalize_apfs_container_label("Untitled 2", Some("disk7")), "APFS Container (disk7)");
        assert_eq!(normalize_apfs_container_label("Untitled", None), "APFS Container");
        assert_eq!(normalize_apfs_container_label("Container", Some("disk1")), "APFS Container (disk1)");
        assert_eq!(normalize_apfs_container_label("", Some("disk3")), "APFS Container (disk3)");
        assert_eq!(normalize_apfs_container_label("CustomData", Some("disk7")), "CustomData");
        assert_eq!(normalize_apfs_container_label("Untitled Notes", Some("disk7")), "Untitled Notes");
    }
}
