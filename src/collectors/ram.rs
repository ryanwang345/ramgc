use crate::collectors::iokit::sysctl_val;
use crate::collectors::ports::collect_pid_listening_ports;
use crate::state::{ListeningPort, MemoryPressure, ProcessEntry, RamMetrics};
use mach2::kern_return::KERN_SUCCESS;
use mach2::mach_time::{mach_timebase_info, mach_timebase_info_data_t};
use mach2::message::mach_msg_type_number_t;
use mach2::port::mach_port_t;
use std::collections::{HashMap, HashSet};
use std::ffi::{c_int, c_void, CStr};
use std::time::Instant;

const HOST_VM_INFO64: i32 = 4;
const SSTOP: u32 = 4;

extern "C" {
    fn mach_host_self() -> mach_port_t;
    fn host_statistics64(
        host: mach_port_t,
        flavor: i32,
        host_info_out: *mut libc::vm_statistics64,
        host_info_out_cnt: *mut mach_msg_type_number_t,
    ) -> i32;
}

#[repr(C)]
#[derive(Default)]
struct XswUsage {
    xsu_total: u64,
    xsu_avail: u64,
    xsu_used: u64,
    xsu_pagesize: u32,
    xsu_encrypted: i32,
}

const DEV_PROCESS_PATTERNS: &[&str] = &[
    "node",
    "npm",
    "pnpm",
    "yarn",
    "bun",
    "deno",
    "vite",
    "next",
    "webpack",
    "esbuild",
    "tsserver",
    "python",
    "uvicorn",
    "gunicorn",
    "pytest",
    "pyright",
    "java",
    "gradle",
    "kotlin",
    "cargo",
    "rustc",
    "rust-analyzer",
    "clangd",
    "swift",
    "sourcekit-lsp",
    "gopls",
    "ruby",
    "php",
    "docker",
    "qemu",
    "ollama",
    "llama",
];

const PROTECTED_NAMES: &[&str] = &[
    "kernel_task",
    "launchd",
    "WindowServer",
    "loginwindow",
    "Finder",
    "Dock",
    "SystemUIServer",
    "ControlCenter",
    "NotificationCenter",
    "Terminal",
    "iTerm2",
    "Ghostty",
    "Alacritty",
    "WezTerm",
    "sshd",
    "login",
    "zsh",
    "bash",
    "fish",
    "tmux",
    "ramgc",
];

pub struct RamCollector {
    total_bytes: u64,
    page_size: u64,
    uid: u32,
    protected_ancestors: HashSet<i32>,
    prev_proc_cpu_ns: HashMap<i32, u64>,
    prev_proc_time: Instant,
    prev_vm_counters: Option<(u64, u64, u64)>,
    prev_vm_time: Instant,
    timebase_numer: u64,
    timebase_denom: u64,
    // Reusable scratch buffers to eliminate transient heap churn during scans
    pids_buf: Vec<i32>,
    fd_buf: Vec<libc::proc_fdinfo>,
    pub frozen_pids: HashSet<i32>,
}

impl RamCollector {
    pub fn new() -> Self {
        let total_bytes = sysctl_val::<u64>("hw.memsize").unwrap_or(0);
        let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64;
        let uid = unsafe { libc::getuid() };
        let protected_ancestors = collect_ancestor_pids();

        let mut tb = mach_timebase_info_data_t { numer: 1, denom: 1 };
        unsafe {
            mach_timebase_info(&mut tb);
        }

        let initial_vm = read_vm_stats64().map(|vm| {
            (
                vm.pageins as u64,
                vm.pageouts as u64,
                vm.decompressions as u64,
            )
        });

        let now = Instant::now();
        Self {
            total_bytes,
            page_size,
            uid,
            protected_ancestors,
            prev_proc_cpu_ns: HashMap::new(),
            prev_proc_time: now,
            prev_vm_counters: initial_vm,
            prev_vm_time: now,
            timebase_numer: tb.numer.max(1) as u64,
            timebase_denom: tb.denom.max(1) as u64,
            pids_buf: Vec::with_capacity(512),
            fd_buf: Vec::with_capacity(128),
            frozen_pids: HashSet::new(),
        }
    }

    pub fn sample_ram(&mut self) -> RamMetrics {
        let now = Instant::now();
        let elapsed = now.duration_since(self.prev_vm_time).as_secs_f64().max(0.05);

        let (app_bytes, wired_bytes, compressed_bytes, pageins_ps, pageouts_ps, decomp_ps) =
            if let Some(vm) = read_vm_stats64() {
                let app_pages = (vm.internal_page_count as u64)
                    .saturating_sub(vm.purgeable_count as u64);
                let app = app_pages * self.page_size;
                let wired = vm.wire_count as u64 * self.page_size;
                let compressed = vm.compressor_page_count as u64 * self.page_size;

                let cur = (
                    vm.pageins as u64,
                    vm.pageouts as u64,
                    vm.decompressions as u64,
                );
                let (pi, po, dc) = match self.prev_vm_counters {
                    Some(prev) => (
                        cur.0.saturating_sub(prev.0) as f64 / elapsed,
                        cur.1.saturating_sub(prev.1) as f64 / elapsed,
                        cur.2.saturating_sub(prev.2) as f64 / elapsed,
                    ),
                    None => (0.0, 0.0, 0.0),
                };
                self.prev_vm_counters = Some(cur);
                self.prev_vm_time = now;

                (app, wired, compressed, pi, po, dc)
            } else {
                (0, 0, 0, 0.0, 0.0, 0.0)
            };

        let used_bytes = app_bytes
            .saturating_add(wired_bytes)
            .saturating_add(compressed_bytes)
            .min(self.total_bytes);

        let swap = sysctl_val::<XswUsage>("vm.swapusage").unwrap_or_default();
        let pressure_raw = sysctl_val::<i32>("kern.memorystatus_vm_pressure_level").unwrap_or(1);
        let pressure = match pressure_raw {
            4 => MemoryPressure::Critical,
            2 => MemoryPressure::Warn,
            _ => MemoryPressure::Normal,
        };

        RamMetrics {
            used_bytes,
            total_bytes: self.total_bytes,
            app_bytes,
            wired_bytes,
            compressed_bytes,
            swap_used_bytes: swap.xsu_used,
            swap_total_bytes: swap.xsu_total,
            pageins_per_sec: pageins_ps,
            pageouts_per_sec: pageouts_ps,
            decompressions_per_sec: decomp_ps,
            pressure,
        }
    }

    /// Sample current-user processes AND their native TCP listening ports in one single pass,
    /// reusing scratch buffers and a stack path buffer to minimize heap allocations.
    pub fn sample_processes_and_ports(&mut self) -> (Vec<ProcessEntry>, Vec<ListeningPort>) {
        let now = Instant::now();
        let elapsed_ns = now.duration_since(self.prev_proc_time).as_nanos().max(1) as f64;
        self.prev_proc_time = now;

        list_all_pids_into(&mut self.pids_buf);
        let mut next_cpu_map = HashMap::with_capacity(128);
        let mut entries = Vec::with_capacity(80);
        let mut all_ports = Vec::with_capacity(24);
        let mut alive_set = HashSet::with_capacity(self.pids_buf.len());
        let mut path_buf = [0u8; 4096];

        for i in 0..self.pids_buf.len() {
            let pid = self.pids_buf[i];
            if pid <= 0 {
                continue;
            }
            alive_set.insert(pid);

            let Some(bsd) = read_bsd_info(pid) else {
                continue;
            };
            if bsd.pbi_uid != self.uid {
                continue;
            }
            let Some(rusage) = read_rusage_v4(pid) else {
                continue;
            };
            let phys_footprint = rusage.ri_phys_footprint;

            let bound = collect_pid_listening_ports(pid, &mut self.fd_buf);
            let is_frozen = bsd.pbi_status == SSTOP || self.frozen_pids.contains(&pid);

            let include_in_procs =
                phys_footprint >= 4 * 1024 * 1024 || is_frozen || !bound.is_empty();
            if !include_in_procs {
                continue;
            }

            let raw_ticks = rusage.ri_user_time.saturating_add(rusage.ri_system_time);
            let cpu_ns = (raw_ticks as u128 * self.timebase_numer as u128
                / self.timebase_denom as u128) as u64;
            let cpu_pct = match self.prev_proc_cpu_ns.get(&pid) {
                Some(&prev) => {
                    let delta = cpu_ns.saturating_sub(prev) as f64;
                    ((delta / elapsed_ns) * 100.0) as f32
                }
                None => 0.0,
            };
            next_cpu_map.insert(pid, cpu_ns);

            let path = read_proc_path_buf(pid, &mut path_buf);
            let bsd_name = c_char_buf_to_string(&bsd.pbi_name);
            let comm_name = c_char_buf_to_string(&bsd.pbi_comm);
            let name = if !bsd_name.is_empty() {
                bsd_name
            } else if !comm_name.is_empty() {
                comm_name
            } else {
                path.rsplit('/').next().unwrap_or("unknown").to_string()
            };

            let is_macos_system_path = path.starts_with("/System/Library/")
                || path.starts_with("/usr/libexec/")
                || path.starts_with("/usr/sbin/")
                || path.starts_with("/sbin/");

            let is_protected = pid <= 100
                || is_macos_system_path
                || self.protected_ancestors.contains(&pid)
                || PROTECTED_NAMES
                    .iter()
                    .any(|&p| name.eq_ignore_ascii_case(p));

            let lower_name = name.to_ascii_lowercase();
            let base_name = path
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            let is_dev = !is_macos_system_path
                && DEV_PROCESS_PATTERNS.iter().any(|&p| {
                    lower_name == p
                        || base_name == p
                        || lower_name.starts_with(&format!("{}-", p))
                        || lower_name.starts_with(&format!("{}.", p))
                        || base_name.starts_with(&format!("{}-", p))
                        || (p == "python"
                            && (lower_name.starts_with("python3")
                                || base_name.starts_with("python3")))
                        || (p == "llama"
                            && (lower_name.starts_with("llama") || base_name.starts_with("llama")))
                });
            let is_orphan = bsd.pbi_ppid == 1 && is_dev;

            let mut port_nums: Vec<u16> = Vec::with_capacity(bound.len());
            for (port, bind_addr) in bound {
                if !port_nums.contains(&port) {
                    port_nums.push(port);
                }
                all_ports.push(ListeningPort {
                    port,
                    bind_addr,
                    pid,
                    process_name: name.clone(),
                    phys_footprint,
                    is_dev,
                    is_protected,
                });
            }

            entries.push(ProcessEntry {
                pid,
                ppid: bsd.pbi_ppid as i32,
                name,
                phys_footprint,
                cpu_pct,
                ports: port_nums,
                is_dev,
                is_orphan,
                is_frozen,
                is_protected,
            });
        }

        self.prev_proc_cpu_ns = next_cpu_map;
        self.frozen_pids.retain(|p| alive_set.contains(p));

        entries.sort_by(|a, b| b.phys_footprint.cmp(&a.phys_footprint));
        entries.truncate(80);

        all_ports.sort_by(|a, b| a.port.cmp(&b.port).then_with(|| a.pid.cmp(&b.pid)));
        (entries, all_ports)
    }

    pub fn is_pid_protected(&self, pid: i32) -> bool {
        if pid <= 100 || self.protected_ancestors.contains(&pid) {
            return true;
        }
        let mut path_buf = [0u8; 4096];
        let path = read_proc_path_buf(pid, &mut path_buf);
        if path.starts_with("/System/Library/")
            || path.starts_with("/usr/libexec/")
            || path.starts_with("/usr/sbin/")
            || path.starts_with("/sbin/")
        {
            return true;
        }
        if let Some(bsd) = read_bsd_info(pid) {
            if bsd.pbi_uid != self.uid {
                return true;
            }
            let name = c_char_buf_to_string(&bsd.pbi_name);
            let comm = c_char_buf_to_string(&bsd.pbi_comm);
            return PROTECTED_NAMES
                .iter()
                .any(|&p| name.eq_ignore_ascii_case(p) || comm.eq_ignore_ascii_case(p));
        }
        false
    }

    pub fn send_signal(&mut self, pid: i32, sig: i32) -> Result<(), String> {
        if self.is_pid_protected(pid) {
            return Err(format!("PID {} is protected [SYS]", pid));
        }
        let rc = unsafe { libc::kill(pid, sig) };
        if rc == 0 {
            match sig {
                libc::SIGSTOP => {
                    self.frozen_pids.insert(pid);
                }
                libc::SIGCONT | libc::SIGTERM | libc::SIGKILL => {
                    self.frozen_pids.remove(&pid);
                }
                _ => {}
            }
            Ok(())
        } else {
            let err = std::io::Error::last_os_error();
            Err(format!("kill({}, {}) failed: {}", pid, sig, err))
        }
    }

    /// Resume all tracked frozen processes (used inside live TUI session).
    pub fn resume_all_frozen(&mut self) -> usize {
        let mut pids: HashSet<i32> = self.frozen_pids.iter().copied().collect();
        // Also pick up any stopped (SSTOP) current-user processes frozen by another ramgc invocation
        let mut scan_pids = Vec::new();
        list_all_pids_into(&mut scan_pids);
        for pid in scan_pids {
            if pid <= 100 || self.protected_ancestors.contains(&pid) {
                continue;
            }
            if let Some(bsd) = read_bsd_info(pid) {
                if bsd.pbi_uid == self.uid && bsd.pbi_status == SSTOP {
                    pids.insert(pid);
                }
            }
        }
        let mut resumed = 0;
        for pid in pids {
            if self.send_signal(pid, libc::SIGCONT).is_ok() {
                resumed += 1;
            }
        }
        resumed
    }
}

fn read_vm_stats64() -> Option<libc::vm_statistics64> {
    let mut vm: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut count = (std::mem::size_of::<libc::vm_statistics64>() / std::mem::size_of::<i32>())
        as mach_msg_type_number_t;
    let kr = unsafe { host_statistics64(mach_host_self(), HOST_VM_INFO64, &mut vm, &mut count) };
    if kr == KERN_SUCCESS {
        Some(vm)
    } else {
        None
    }
}

fn collect_ancestor_pids() -> HashSet<i32> {
    let mut set = HashSet::new();
    let mut cur = unsafe { libc::getpid() };
    for _ in 0..32 {
        if cur <= 1 || !set.insert(cur) {
            break;
        }
        if let Some(bsd) = read_bsd_info(cur) {
            cur = bsd.pbi_ppid as i32;
        } else {
            break;
        }
    }
    set
}

fn list_all_pids_into(pids: &mut Vec<i32>) {
    pids.clear();
    unsafe {
        let count = libc::proc_listallpids(std::ptr::null_mut(), 0);
        if count <= 0 {
            return;
        }
        let cap = (count as usize) + 64;
        pids.resize(cap, 0);
        let bytes = libc::proc_listallpids(
            pids.as_mut_ptr() as *mut c_void,
            (cap * std::mem::size_of::<i32>()) as c_int,
        );
        if bytes <= 0 {
            pids.clear();
            return;
        }
        let actual = (bytes as usize) / std::mem::size_of::<i32>();
        pids.truncate(actual);
    }
}

fn read_bsd_info(pid: i32) -> Option<libc::proc_bsdinfo> {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as c_int;
    let ret = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo) as *mut c_void,
            size,
        )
    };
    if ret == size {
        Some(info)
    } else {
        None
    }
}

fn read_rusage_v4(pid: i32) -> Option<libc::rusage_info_v4> {
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    let ret = unsafe {
        libc::proc_pid_rusage(
            pid,
            libc::RUSAGE_INFO_V4,
            (&mut info as *mut libc::rusage_info_v4) as *mut libc::rusage_info_t,
        )
    };
    if ret == 0 {
        Some(info)
    } else {
        None
    }
}

fn read_proc_path_buf<'a>(pid: i32, buf: &'a mut [u8; 4096]) -> &'a str {
    let ret = unsafe {
        libc::proc_pidpath(pid, buf.as_mut_ptr() as *mut c_void, buf.len() as u32)
    };
    if ret > 0 {
        std::str::from_utf8(&buf[..(ret as usize).min(buf.len())]).unwrap_or("")
    } else {
        ""
    }
}

fn c_char_buf_to_string(buf: &[libc::c_char]) -> String {
    unsafe {
        let ptr = buf.as_ptr();
        if let Some(pos) = buf.iter().position(|&c| c == 0) {
            let bytes = std::slice::from_raw_parts(ptr as *const u8, pos);
            String::from_utf8_lossy(bytes).into_owned()
        } else {
            CStr::from_ptr(ptr).to_string_lossy().into_owned()
        }
    }
}
