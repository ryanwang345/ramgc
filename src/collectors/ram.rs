use crate::collectors::iokit::sysctl_val;
use crate::collectors::osinfo::resolve_uid_name;
use crate::collectors::ports::collect_pid_listening_ports;
use crate::state::{
    ListeningPort, MemoryPressure, ProcessEntry, ProcessInspectInfo, RamMetrics,
};
use mach2::kern_return::KERN_SUCCESS;
use mach2::mach_time::{mach_timebase_info, mach_timebase_info_data_t};
use mach2::message::mach_msg_type_number_t;
use mach2::port::mach_port_t;
use std::collections::{HashMap, HashSet};
use std::ffi::{c_int, c_void, CStr};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

const AI_PROCESS_PATTERNS: &[&str] = &[
    "ollama",
    "lm studio",
    "lmstudio",
    "llama",
    "mlx",
    "vllm",
    "comfyui",
    "whisper",
    "stable-diffusion",
    "diffusionbee",
    "draw things",
    "gpt4all",
    "koboldcpp",
    "exllama",
    "sglang",
    "tabby",
    "msty",
];

const VM_PROCESS_PATTERNS: &[&str] = &[
    "docker",
    "orbstack",
    "colima",
    "lima",
    "limactl",
    "qemu",
    "virtualization",
    "utm",
    "parallels",
    "prl_vm_app",
    "vmware",
    "virtualbox",
    "vbox",
    "podman",
    "gvproxy",
    "krunkit",
    "vfkit",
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
    "tailscaled",
    "Tailscale",
    "mosh-server",
    "login",
    "zsh",
    "bash",
    "fish",
    "tmux",
    "screen",
    "vitals",
];

pub struct RamCollector {
    total_bytes: u64,
    page_size: u64,
    uid: u32,
    protected_ancestors: HashSet<i32>,
    extra_protected: Vec<String>,
    prev_proc_cpu_ns: HashMap<i32, u64>,
    prev_proc_io: HashMap<i32, (u64, u64)>,
    baseline_proc_mem: HashMap<i32, u64>,
    prev_proc_time: Instant,
    prev_vm_counters: Option<(u64, u64, u64)>,
    prev_vm_time: Instant,
    timebase_numer: u64,
    timebase_denom: u64,
    // Reusable scratch buffers to eliminate transient heap churn during scans
    pids_buf: Vec<i32>,
    fd_buf: Vec<libc::proc_fdinfo>,
    uid_cache: HashMap<u32, String>,
    cached_other_procs: Vec<ProcessEntry>,
    last_other_poll: Option<Instant>,
    pub frozen_pids: HashSet<i32>,
}

impl RamCollector {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::with_protected(Vec::new())
    }

    pub fn with_protected(extra_protected: Vec<String>) -> Self {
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
            extra_protected,
            prev_proc_cpu_ns: HashMap::new(),
            prev_proc_io: HashMap::new(),
            baseline_proc_mem: HashMap::new(),
            prev_proc_time: now,
            prev_vm_counters: initial_vm,
            prev_vm_time: now,
            timebase_numer: tb.numer.max(1) as u64,
            timebase_denom: tb.denom.max(1) as u64,
            pids_buf: Vec::new(),
            fd_buf: Vec::new(),
            uid_cache: HashMap::new(),
            cached_other_procs: Vec::new(),
            last_other_poll: None,
            frozen_pids: HashSet::new(),
        }
    }

    /// Release process/FD scan scratch buffers and delta maps back to the allocator
    /// when the user closes the RAM / Ports modals.
    pub fn release_scan_buffers(&mut self) {
        self.pids_buf.clear();
        self.pids_buf.shrink_to_fit();
        self.fd_buf.clear();
        self.fd_buf.shrink_to_fit();
        self.uid_cache.clear();
        self.uid_cache.shrink_to_fit();
        self.cached_other_procs.clear();
        self.cached_other_procs.shrink_to_fit();
        self.last_other_poll = None;
        self.prev_proc_cpu_ns.clear();
        self.prev_proc_cpu_ns.shrink_to_fit();
        self.prev_proc_io.clear();
        self.prev_proc_io.shrink_to_fit();
        self.baseline_proc_mem.clear();
        self.baseline_proc_mem.shrink_to_fit();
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
        let elapsed_secs = now.duration_since(self.prev_proc_time).as_secs_f64().max(0.05);
        let elapsed_ns = now.duration_since(self.prev_proc_time).as_nanos().max(1) as f64;
        self.prev_proc_time = now;

        list_all_pids_into(&mut self.pids_buf);
        let mut next_cpu_map = HashMap::with_capacity(128);
        let mut next_io_map = HashMap::with_capacity(128);
        let mut entries = Vec::with_capacity(128);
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
            let is_other_user = self.uid != 0 && bsd.pbi_uid != self.uid;
            let Some(rusage) = read_rusage_v4(pid) else {
                continue;
            };
            let phys_footprint = rusage.ri_phys_footprint;

            let bound = if is_other_user {
                Vec::new()
            } else {
                collect_pid_listening_ports(pid, &mut self.fd_buf)
            };
            let is_frozen = bsd.pbi_status == SSTOP || self.frozen_pids.contains(&pid);
            let include_in_procs = phys_footprint > 0 || is_frozen || !bound.is_empty();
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

            // Per-process live Disk I/O rates from rusage_info_v4 (zero extra syscalls)
            let cur_r = rusage.ri_diskio_bytesread;
            let cur_w = rusage.ri_diskio_byteswritten;
            let (disk_read_bps, disk_write_bps) = match self.prev_proc_io.get(&pid) {
                Some(&(pr, pw)) => (
                    cur_r.saturating_sub(pr) as f64 / elapsed_secs,
                    cur_w.saturating_sub(pw) as f64 / elapsed_secs,
                ),
                None => (0.0, 0.0),
            };
            next_io_map.insert(pid, (cur_r, cur_w));

            // Session baseline RAM growth delta (leak trend radar)
            let baseline = *self.baseline_proc_mem.entry(pid).or_insert(phys_footprint);
            let mem_delta_bytes = (phys_footprint as i64).saturating_sub(baseline as i64);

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
                || is_other_user
                || is_macos_system_path
                || self.protected_ancestors.contains(&pid)
                || PROTECTED_NAMES
                    .iter()
                    .any(|&p| name.eq_ignore_ascii_case(p))
                || self
                    .extra_protected
                    .iter()
                    .any(|p| name.eq_ignore_ascii_case(p));

            let app_group = derive_app_group(path, &name);
            let lower_name = name.to_ascii_lowercase();
            let lower_group = app_group.to_ascii_lowercase();
            let lower_path = path.to_ascii_lowercase();
            let base_name = path
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();

            let is_ai = !is_macos_system_path
                && AI_PROCESS_PATTERNS.iter().any(|&p| {
                    matches_pattern(&lower_name, p)
                        || matches_pattern(&base_name, p)
                        || matches_pattern(&lower_group, p)
                        || lower_path.contains(&format!("/{}/", p))
                });

            let is_vm = !is_macos_system_path
                && VM_PROCESS_PATTERNS.iter().any(|&p| {
                    matches_pattern(&lower_name, p)
                        || matches_pattern(&base_name, p)
                        || matches_pattern(&lower_group, p)
                        || lower_path.contains(&format!("/{}/", p))
                        || lower_name.contains("com.docker.")
                        || lower_name.contains("com.apple.virtualization")
                });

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
            let is_orphan = bsd.pbi_ppid == 1 && (is_dev || is_ai || is_vm);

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

            let user = resolve_uid_name(bsd.pbi_uid, &mut self.uid_cache);
            entries.push(ProcessEntry {
                pid,
                ppid: bsd.pbi_ppid as i32,
                user,
                name,
                app_group,
                phys_footprint,
                cpu_pct,
                disk_read_bps,
                disk_write_bps,
                mem_delta_bytes,
                ports: port_nums,
                is_dev,
                is_ai,
                is_vm,
                is_orphan,
                is_frozen,
                is_protected,
            });
        }

        // On macOS, non-root `proc_pid_rusage` cannot read `root` or system-daemon processes.
        // Supplement with a 2-second cached `/bin/ps` pass (only while RAM/Ports modal is open)
        // so `root` and system users' RAM consumption is visible read-only.
        if self.uid != 0 {
            let need_other = self
                .last_other_poll
                .map(|t| t.elapsed() >= Duration::from_secs(2))
                .unwrap_or(true);
            if need_other {
                self.cached_other_procs = sample_other_user_procs_via_ps(
                    self.uid,
                    &mut self.uid_cache,
                    &mut self.baseline_proc_mem,
                );
                self.last_other_poll = Some(Instant::now());
            }
            let seen_pids: HashSet<i32> = entries.iter().map(|e| e.pid).collect();
            for other in &self.cached_other_procs {
                if !seen_pids.contains(&other.pid) {
                    entries.push(other.clone());
                }
            }
        }

        self.prev_proc_cpu_ns = next_cpu_map;
        self.prev_proc_io = next_io_map;
        self.baseline_proc_mem.retain(|p, _| alive_set.contains(p));
        self.frozen_pids.retain(|p| alive_set.contains(p));

        entries.sort_by(|a, b| b.phys_footprint.cmp(&a.phys_footprint));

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
                .any(|&p| name.eq_ignore_ascii_case(p) || comm.eq_ignore_ascii_case(p))
                || self
                    .extra_protected
                    .iter()
                    .any(|p| name.eq_ignore_ascii_case(p) || comm.eq_ignore_ascii_case(p));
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
        // Also pick up any stopped (SSTOP) current-user processes frozen by another vitals invocation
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

fn matches_pattern(haystack: &str, pat: &str) -> bool {
    if haystack.is_empty() {
        return false;
    }
    haystack == pat
        || haystack.starts_with(&format!("{}-", pat))
        || haystack.starts_with(&format!("{}_", pat))
        || haystack.starts_with(&format!("{}.", pat))
        || haystack.starts_with(&format!("{} ", pat))
        || (pat.len() >= 4 && haystack.contains(pat))
}

/// Derive a clean macOS application family name from the executable path or process name.
/// e.g. `/Applications/Google Chrome.app/.../Google Chrome Helper (Renderer)` -> `Google Chrome`
pub fn derive_app_group(path: &str, fallback_name: &str) -> String {
    if let Some(app_end) = path.find(".app/") {
        let prefix = &path[..app_end];
        if let Some(app_name) = prefix.rsplit('/').next() {
            if !app_name.is_empty() {
                return app_name.to_string();
            }
        }
    }

    // Strip common helper suffixes for non-.app processes
    let mut name = fallback_name.trim();
    for suffix in [
        " Helper (Renderer)",
        " Helper (GPU)",
        " Helper (Plugin)",
        " Helper (Alerts)",
        " Helper",
        " (Renderer)",
        " (GPU)",
        " Web Content",
        " Networking",
        " Graphics",
    ] {
        if let Some(stripped) = name.strip_suffix(suffix) {
            if !stripped.is_empty() {
                name = stripped.trim();
                break;
            }
        }
    }

    let lower = name.to_ascii_lowercase();
    if lower.starts_with("ollama") {
        return "Ollama".to_string();
    }
    if lower.starts_with("com.docker.") {
        return "Docker".to_string();
    }
    if lower.starts_with("python3") {
        return "python3".to_string();
    }
    name.to_string()
}

/// On-demand deep process inspection (called only when user opens Process Inspector).
/// Reads full executable path, KERN_PROCARGS2 command line, PROC_PIDVNODEPATHINFO cwd, and uptime.
pub fn inspect_process(pid: i32) -> ProcessInspectInfo {
    let mut path_buf = [0u8; 4096];
    let exe_path = read_proc_path_buf(pid, &mut path_buf).to_string();
    let cmdline = read_proc_cmdline(pid).unwrap_or_else(|| exe_path.clone());
    let cwd = read_proc_cwd(pid).unwrap_or_else(|| "-".to_string());
    let bsd = read_bsd_info(pid);
    let uptime_secs = bsd.as_ref().and_then(|b| {
        let start = b.pbi_start_tvsec;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_secs();
        if start > 0 && now >= start {
            Some(now - start)
        } else {
            None
        }
    });
    let open_fds = bsd.as_ref().map(|b| b.pbi_nfiles);
    let thread_count = read_task_info(pid).map(|t| t.pti_threadnum as u32);
    let (disk_read_bytes, disk_write_bytes, wired_bytes) = read_rusage_v4(pid)
        .map(|r| (r.ri_diskio_bytesread, r.ri_diskio_byteswritten, r.ri_wired_size))
        .unwrap_or((0, 0, 0));

    ProcessInspectInfo {
        exe_path: if exe_path.is_empty() {
            "-".to_string()
        } else {
            exe_path
        },
        cmdline: if cmdline.is_empty() {
            "-".to_string()
        } else {
            cmdline
        },
        cwd,
        uptime_secs,
        thread_count,
        open_fds,
        disk_read_bytes,
        disk_write_bytes,
        wired_bytes,
    }
}

fn read_task_info(pid: i32) -> Option<libc::proc_taskinfo> {
    let mut info: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_taskinfo>() as c_int;
    let ret = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTASKINFO,
            0,
            (&mut info as *mut libc::proc_taskinfo) as *mut c_void,
            size,
        )
    };
    if ret == size {
        Some(info)
    } else {
        None
    }
}

fn sample_cache_and_used_bytes() -> (u64, u64) {
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64;
    let Some(vm) = read_vm_stats64() else {
        return (0, 0);
    };
    let cache = (vm.external_page_count as u64)
        .saturating_add(vm.purgeable_count as u64)
        .saturating_mul(page_size);
    let app = (vm.internal_page_count as u64)
        .saturating_sub(vm.purgeable_count as u64)
        .saturating_mul(page_size);
    let wired = (vm.wire_count as u64).saturating_mul(page_size);
    let comp = (vm.compressor_page_count as u64).saturating_mul(page_size);
    (cache, app.saturating_add(wired).saturating_add(comp))
}

/// Flush macOS disk buffer cache & purgeable memory via `/usr/sbin/purge`.
/// Runs directly when already `root` (`sudo vitals`); otherwise prompts via native macOS Touch ID/password dialog.
pub fn purge_memory_cache() -> crate::collectors::CachePurgeOutcome {
    let (cache_before, used_before) = sample_cache_and_used_bytes();
    let is_root = unsafe { libc::geteuid() } == 0;

    let output = if is_root {
        Command::new("/usr/sbin/purge").output()
    } else {
        Command::new("/usr/bin/osascript")
            .args([
                "-e",
                "do shell script \"/usr/sbin/purge\" with administrator privileges",
            ])
            .output()
    };

    match output {
        Ok(out) if out.status.success() => {
            std::thread::sleep(Duration::from_millis(200));
            let (cache_after, used_after) = sample_cache_and_used_bytes();
            crate::collectors::CachePurgeOutcome {
                ok: true,
                cache_before_bytes: cache_before,
                cache_after_bytes: cache_after,
                used_before_bytes: used_before,
                used_after_bytes: used_after,
                error: None,
            }
        }
        Ok(out) => {
            let raw = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let err = if raw.contains("User canceled") || raw.contains("-128") {
                "Cancelled by user".to_string()
            } else if raw.is_empty() {
                "purge failed".to_string()
            } else {
                raw
            };
            crate::collectors::CachePurgeOutcome {
                ok: false,
                cache_before_bytes: cache_before,
                cache_after_bytes: cache_before,
                used_before_bytes: used_before,
                used_after_bytes: used_before,
                error: Some(err),
            }
        }
        Err(e) => crate::collectors::CachePurgeOutcome {
            ok: false,
            cache_before_bytes: cache_before,
            cache_after_bytes: cache_before,
            used_before_bytes: used_before,
            used_after_bytes: used_before,
            error: Some(format!("Failed to launch purge: {}", e)),
        },
    }
}

fn read_proc_cmdline(pid: i32) -> Option<String> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size: libc::size_t = 0;
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || size < 4 {
        return None;
    }
    let cap = size.min(65536);
    let mut buf = vec![0u8; cap];
    let mut actual_size = cap;
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            buf.as_mut_ptr() as *mut c_void,
            &mut actual_size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || actual_size < 4 {
        return None;
    }
    buf.truncate(actual_size);

    let argc = i32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]).clamp(0, 128) as usize;
    if argc == 0 {
        return None;
    }

    // Skip exec_path\0
    let mut pos = 4;
    while pos < buf.len() && buf[pos] != 0 {
        pos += 1;
    }
    // Skip trailing NUL padding between exec_path and argv[0]
    while pos < buf.len() && buf[pos] == 0 {
        pos += 1;
    }

    let mut args = Vec::with_capacity(argc.min(32));
    for _ in 0..argc {
        if pos >= buf.len() {
            break;
        }
        let start = pos;
        while pos < buf.len() && buf[pos] != 0 {
            pos += 1;
        }
        let arg = String::from_utf8_lossy(&buf[start..pos]).into_owned();
        if !arg.is_empty() {
            args.push(arg);
        }
        pos += 1; // skip NUL terminator
    }

    if args.is_empty() {
        None
    } else {
        let joined = args.join(" ");
        let trimmed: String = joined.chars().take(512).collect();
        Some(trimmed)
    }
}

fn read_proc_cwd(pid: i32) -> Option<String> {
    let mut vpi: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as c_int;
    let ret = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            (&mut vpi as *mut libc::proc_vnodepathinfo) as *mut c_void,
            size,
        )
    };
    if ret == size {
        let flat = unsafe {
            std::slice::from_raw_parts(
                vpi.pvi_cdir.vip_path.as_ptr() as *const libc::c_char,
                std::mem::size_of_val(&vpi.pvi_cdir.vip_path),
            )
        };
        let s = c_char_buf_to_string(flat);
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

/// Collect `root` and other system users' processes (`rss >= 4 MB`) via macOS `/bin/ps`,
/// which can inspect cross-user RSS without requiring `sudo`.
fn sample_other_user_procs_via_ps(
    self_uid: u32,
    uid_cache: &mut HashMap<u32, String>,
    baseline_proc_mem: &mut HashMap<i32, u64>,
) -> Vec<ProcessEntry> {
    let Ok(out) = Command::new("/bin/ps")
        .args(["-axo", "pid=,ppid=,uid=,rss=,%cpu=,comm="])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    let mut entries = Vec::new();
    for line in raw.lines() {
        let Some((pid, ppid, uid, rss_kib, cpu_pct, comm)) = parse_ps_other_user_line(line) else {
            continue;
        };
        if uid == self_uid || rss_kib == 0 {
            continue;
        }
        let phys_footprint = rss_kib.saturating_mul(1024);
        let baseline = *baseline_proc_mem.entry(pid).or_insert(phys_footprint);
        let mem_delta_bytes = (phys_footprint as i64).saturating_sub(baseline as i64);
        let user = resolve_uid_name(uid, uid_cache);
        let name = comm.rsplit('/').next().unwrap_or(comm).to_string();
        let app_group = derive_app_group(comm, &name);
        let lower = name.to_ascii_lowercase();
        let is_vm = VM_PROCESS_PATTERNS
            .iter()
            .any(|&p| matches_pattern(&lower, p));
        let is_ai = AI_PROCESS_PATTERNS
            .iter()
            .any(|&p| matches_pattern(&lower, p));
        entries.push(ProcessEntry {
            pid,
            ppid,
            user,
            name,
            app_group,
            phys_footprint,
            cpu_pct,
            disk_read_bps: 0.0,
            disk_write_bps: 0.0,
            mem_delta_bytes,
            ports: Vec::new(),
            is_dev: false,
            is_ai,
            is_vm,
            is_orphan: false,
            is_frozen: false,
            is_protected: true,
        });
    }
    entries
}

fn parse_ps_other_user_line(line: &str) -> Option<(i32, i32, u32, u64, f32, &str)> {
    let rest = line.trim_start();
    if rest.is_empty() {
        return None;
    }
    let mut toks = rest.split_whitespace();
    let pid: i32 = toks.next()?.parse().ok()?;
    let ppid: i32 = toks.next()?.parse().ok()?;
    let uid: u32 = toks.next()?.parse().ok()?;
    let rss_kib: u64 = toks.next()?.parse().ok()?;
    let cpu_str = toks.next()?;
    let cpu_pct: f32 = cpu_str.parse().unwrap_or(0.0);
    // Find where `comm` starts after the 5th numeric token
    let comm_start = cpu_str.as_ptr() as usize - rest.as_ptr() as usize + cpu_str.len();
    let comm = rest.get(comm_start..)?.trim();
    if pid <= 0 || comm.is_empty() {
        return None;
    }
    Some((pid, ppid, uid, rss_kib, cpu_pct, comm))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_ps_other_user_line_root_and_spaces() {
        let line = "  379     1     0  67504   1.2 /System/Library/Core Services/logd";
        let (pid, ppid, uid, rss, cpu, comm) = parse_ps_other_user_line(line).unwrap();
        assert_eq!(pid, 379);
        assert_eq!(ppid, 1);
        assert_eq!(uid, 0);
        assert_eq!(rss, 67504);
        assert!((cpu - 1.2).abs() < 0.01);
        assert_eq!(comm, "/System/Library/Core Services/logd");
    }
}
