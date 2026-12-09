use crate::collectors::iokit::sysctl_val;
use crate::state::{MemoryPressure, ProcessEntry, RamMetrics};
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
    prev_time: Instant,
    timebase_numer: u64,
    timebase_denom: u64,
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

        Self {
            total_bytes,
            page_size,
            uid,
            protected_ancestors,
            prev_proc_cpu_ns: HashMap::new(),
            prev_time: Instant::now(),
            timebase_numer: tb.numer.max(1) as u64,
            timebase_denom: tb.denom.max(1) as u64,
            frozen_pids: HashSet::new(),
        }
    }

    pub fn sample_ram(&self) -> RamMetrics {
        let mut vm: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
        let mut count =
            (std::mem::size_of::<libc::vm_statistics64>() / std::mem::size_of::<i32>())
                as mach_msg_type_number_t;

        let (app_bytes, wired_bytes, compressed_bytes) = unsafe {
            if host_statistics64(mach_host_self(), HOST_VM_INFO64, &mut vm, &mut count)
                == KERN_SUCCESS
            {
                let app_pages = (vm.internal_page_count as u64)
                    .saturating_sub(vm.purgeable_count as u64);
                let app = app_pages * self.page_size;
                let wired = vm.wire_count as u64 * self.page_size;
                let compressed = vm.compressor_page_count as u64 * self.page_size;
                (app, wired, compressed)
            } else {
                (0, 0, 0)
            }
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
            pressure,
        }
    }

    pub fn sample_processes(&mut self) -> Vec<ProcessEntry> {
        let now = Instant::now();
        let elapsed_ns = now.duration_since(self.prev_time).as_nanos().max(1) as f64;
        self.prev_time = now;

        let pids = list_all_pids();
        let mut next_cpu_map = HashMap::with_capacity(pids.len());
        let mut entries = Vec::new();
        let mut alive_set = HashSet::with_capacity(pids.len());

        for pid in pids {
            if pid <= 0 {
                continue;
            }
            alive_set.insert(pid);

            let Some(bsd) = read_bsd_info(pid) else {
                continue;
            };
            // Non-root governance focuses cleanly on current user's processes
            if bsd.pbi_uid != self.uid {
                continue;
            }
            let Some(rusage) = read_rusage_v4(pid) else {
                continue;
            };
            let phys_footprint = rusage.ri_phys_footprint;
            // Filter tiny helper processes (< 4 MB) to keep the list crisp and fast
            if phys_footprint < 4 * 1024 * 1024 && !self.frozen_pids.contains(&pid) {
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

            let path = read_proc_path(pid).unwrap_or_default();
            let bsd_name = c_char_buf_to_string(&bsd.pbi_name);
            let comm_name = c_char_buf_to_string(&bsd.pbi_comm);
            let name = if !bsd_name.is_empty() {
                bsd_name
            } else if !comm_name.is_empty() {
                comm_name
            } else {
                path.rsplit('/').next().unwrap_or("unknown").to_string()
            };

            let lower_name = name.to_ascii_lowercase();
            let lower_path = path.to_ascii_lowercase();
            let is_dev = DEV_PROCESS_PATTERNS
                .iter()
                .any(|p| lower_name.contains(p) || lower_path.contains(p));
            let is_orphan = bsd.pbi_ppid == 1 && is_dev;
            let is_frozen = bsd.pbi_status == SSTOP || self.frozen_pids.contains(&pid);
            let is_protected = pid <= 100
                || self.protected_ancestors.contains(&pid)
                || PROTECTED_NAMES
                    .iter()
                    .any(|&p| name.eq_ignore_ascii_case(p));

            // Garbage score (0..100): prioritizes big idle / dev / orphan user processes
            let mut score: u32 = 0;
            let mb = phys_footprint / (1024 * 1024);
            if !is_protected {
                score += ((mb as f64 / 20.0).min(45.0)) as u32;
                if cpu_pct < 0.5 && mb >= 100 {
                    score += 20;
                }
                if is_dev {
                    score += 15;
                }
                if is_orphan {
                    score += 20;
                }
            }

            entries.push(ProcessEntry {
                pid,
                ppid: bsd.pbi_ppid as i32,
                name,
                path,
                phys_footprint,
                cpu_pct,
                is_dev,
                is_orphan,
                is_frozen,
                is_protected,
                score: score.min(100) as u8,
            });
        }

        self.prev_proc_cpu_ns = next_cpu_map;
        self.frozen_pids.retain(|p| alive_set.contains(p));

        entries.sort_by(|a, b| b.phys_footprint.cmp(&a.phys_footprint));
        entries.truncate(60);
        entries
    }

    pub fn send_signal(&mut self, pid: i32, sig: i32) -> Result<(), String> {
        if pid <= 100 || self.protected_ancestors.contains(&pid) {
            return Err(format!("PID {} is protected", pid));
        }
        let rc = unsafe { libc::kill(pid, sig) };
        if rc == 0 {
            match sig {
                libc::SIGSTOP => {
                    self.frozen_pids.insert(pid);
                }
                libc::SIGCONT => {
                    self.frozen_pids.remove(&pid);
                }
                libc::SIGTERM | libc::SIGKILL => {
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

    pub fn resume_all_frozen(&mut self) -> usize {
        let pids: Vec<i32> = self.frozen_pids.iter().copied().collect();
        let mut resumed = 0;
        for pid in pids {
            if self.send_signal(pid, libc::SIGCONT).is_ok() {
                resumed += 1;
            }
        }
        resumed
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

fn list_all_pids() -> Vec<i32> {
    unsafe {
        let count = libc::proc_listallpids(std::ptr::null_mut(), 0);
        if count <= 0 {
            return Vec::new();
        }
        let cap = (count as usize) + 64;
        let mut pids = vec![0i32; cap];
        let bytes = libc::proc_listallpids(
            pids.as_mut_ptr() as *mut c_void,
            (cap * std::mem::size_of::<i32>()) as c_int,
        );
        if bytes <= 0 {
            return Vec::new();
        }
        let actual = (bytes as usize) / std::mem::size_of::<i32>();
        pids.truncate(actual);
        pids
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

fn read_proc_path(pid: i32) -> Option<String> {
    let mut buf = vec![0u8; 4096];
    let ret = unsafe {
        libc::proc_pidpath(pid, buf.as_mut_ptr() as *mut c_void, buf.len() as u32)
    };
    if ret > 0 {
        buf.truncate(ret as usize);
        String::from_utf8(buf).ok()
    } else {
        None
    }
}

fn c_char_buf_to_string(buf: &[libc::c_char]) -> String {
    unsafe {
        let ptr = buf.as_ptr();
        // Ensure NUL-termination safety
        if let Some(pos) = buf.iter().position(|&c| c == 0) {
            let bytes = std::slice::from_raw_parts(ptr as *const u8, pos);
            String::from_utf8_lossy(bytes).into_owned()
        } else {
            CStr::from_ptr(ptr).to_string_lossy().into_owned()
        }
    }
}
