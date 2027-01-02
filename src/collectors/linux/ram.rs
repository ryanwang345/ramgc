//! Linux memory, process scanning, TCP listening port attribution, and dev-cache cleaner.

use crate::collectors::linux_parse::{
    parse_meminfo, parse_proc_net_tcp, parse_proc_pid_io, parse_proc_pid_stat, parse_proc_status,
    parse_psi_some_avg10, parse_vmstat_swap,
};
use crate::collectors::osinfo::resolve_uid_name;
use crate::state::{
    DevJunkEntry, ListeningPort, MemoryPressure, ProcessEntry, ProcessInspectInfo, RamMetrics,
};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

const DEV_PATTERNS: &[&str] = &[
    "node", "npm", "pnpm", "yarn", "bun", "deno", "tsserver", "esbuild", "vite", "webpack",
    "next-server", "python", "python3", "uvicorn", "gunicorn", "celery", "jupyter", "pytest",
    "cargo", "rustc", "rust-analyzer", "go", "gopls", "java", "gradle", "mvn", "kotlin", "dotnet",
    "ruby", "rails", "php", "clangd", "gcc", "g++", "cmake", "ninja", "postgres", "mysqld",
    "mariadbd", "redis-server", "mongod", "nginx", "caddy", "caddy2", "code", "cursor", "nvim",
];

const AI_PATTERNS: &[&str] = &[
    "ollama", "llama-server", "llama-cli", "vllm", "tgi", "text-generation", "tritonserver",
    "comfyui", "lm-studio", "koboldcpp", "sglang", "mlx", "pytorch", "torchrun", "deepspeed",
];

const VM_PATTERNS: &[&str] = &[
    "docker", "dockerd", "containerd", "podman", "conmon", "qemu", "libvirtd", "kvm",
    "firecracker", "kubelet", "k3s", "runc", "crun", "virtualbox", "vbox",
];

const PROTECTED_SERVER_NAMES: &[&str] = &[
    "systemd", "init", "sshd", "dbus-daemon", "journald", "systemd-journald", "systemd-udevd",
    "systemd-logind", "systemd-networkd", "systemd-resolved", "NetworkManager", "cron", "crond",
    "rsyslogd", "polkitd", "login", "agetty", "getty", "bash", "zsh", "fish", "sh", "dash",
    "tmux", "screen", "sudo", "su", "vitals",
];

pub struct RamCollector {
    uid: u32,
    clk_tck: f64,
    protected_ancestors: HashSet<i32>,
    extra_protected: Vec<String>,
    prev_vm: Option<(u64, u64)>,
    prev_vm_time: Instant,
    prev_proc_cpu: HashMap<i32, u64>,
    prev_proc_io: HashMap<i32, (u64, u64)>,
    baseline_proc_mem: HashMap<i32, u64>,
    uid_cache: HashMap<u32, String>,
    prev_proc_time: Instant,
    pub frozen_pids: HashSet<i32>,
}

impl RamCollector {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::with_protected(Vec::new())
    }

    pub fn with_protected(extra_protected: Vec<String>) -> Self {
        let uid = unsafe { libc::getuid() };
        let clk_tck = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f64;
        let protected_ancestors = collect_linux_ancestors();
        let init_vm = fs::read_to_string("/proc/vmstat")
            .ok()
            .map(|s| parse_vmstat_swap(&s));
        Self {
            uid,
            clk_tck,
            protected_ancestors,
            extra_protected: extra_protected
                .into_iter()
                .map(|s| s.to_ascii_lowercase())
                .collect(),
            prev_vm: init_vm,
            prev_vm_time: Instant::now(),
            prev_proc_cpu: HashMap::new(),
            prev_proc_io: HashMap::new(),
            baseline_proc_mem: HashMap::new(),
            uid_cache: HashMap::new(),
            prev_proc_time: Instant::now(),
            frozen_pids: HashSet::new(),
        }
    }

    /// Release per-process delta maps back to the allocator when modals close.
    pub fn release_scan_buffers(&mut self) {
        self.prev_proc_cpu.clear();
        self.prev_proc_cpu.shrink_to_fit();
        self.prev_proc_io.clear();
        self.prev_proc_io.shrink_to_fit();
        self.baseline_proc_mem.clear();
        self.baseline_proc_mem.shrink_to_fit();
        self.uid_cache.clear();
        self.uid_cache.shrink_to_fit();
    }

    pub fn sample_ram(&mut self) -> RamMetrics {
        let m = fs::read_to_string("/proc/meminfo")
            .map(|s| parse_meminfo(&s))
            .unwrap_or_default();
        let used_bytes = m.mem_total.saturating_sub(m.mem_available);
        let compressed_bytes = m.zswap.min(used_bytes);
        let non_comp = used_bytes.saturating_sub(compressed_bytes);
        let s_unreclaim = if m.s_unreclaim > 0 {
            m.s_unreclaim
        } else {
            m.slab.saturating_sub(m.s_reclaimable)
        };
        let kernel_min = s_unreclaim
            .saturating_add(m.kernel_stack)
            .saturating_add(m.page_tables)
            .saturating_add(m.mlocked);
        let raw_app = m.anon_pages.saturating_add(m.shmem);
        // Ensure App + Wire + Comp == Used so the segmented RAM bar always matches U:X GB 1:1
        let app_bytes = if raw_app > 0 {
            raw_app.min(non_comp)
        } else {
            non_comp.saturating_sub(kernel_min)
        };
        let wired_bytes = non_comp.saturating_sub(app_bytes);
        let swap_used_bytes = m.swap_total.saturating_sub(m.swap_free);

        let cur_vm = fs::read_to_string("/proc/vmstat")
            .ok()
            .map(|s| parse_vmstat_swap(&s));
        let dt = self.prev_vm_time.elapsed().as_secs_f64().max(0.1);
        let (pageins_per_sec, pageouts_per_sec) = match (self.prev_vm, cur_vm) {
            (Some((p_in, p_out)), Some((c_in, c_out))) => (
                c_in.saturating_sub(p_in) as f64 / dt,
                c_out.saturating_sub(p_out) as f64 / dt,
            ),
            _ => (0.0, 0.0),
        };
        self.prev_vm = cur_vm;
        self.prev_vm_time = Instant::now();

        let psi = fs::read_to_string("/proc/pressure/memory")
            .ok()
            .and_then(|s| parse_psi_some_avg10(&s));
        let avail_pct = if m.mem_total > 0 {
            m.mem_available as f64 / m.mem_total as f64 * 100.0
        } else {
            100.0
        };
        let pressure = if psi.map(|v| v >= 25.0).unwrap_or(false) || avail_pct < 5.0 {
            MemoryPressure::Critical
        } else if psi.map(|v| v >= 5.0).unwrap_or(false) || avail_pct < 15.0 {
            MemoryPressure::Warn
        } else {
            MemoryPressure::Normal
        };

        RamMetrics {
            used_bytes,
            total_bytes: m.mem_total,
            app_bytes,
            wired_bytes,
            compressed_bytes,
            swap_used_bytes,
            swap_total_bytes: m.swap_total,
            pageins_per_sec,
            pageouts_per_sec,
            decompressions_per_sec: 0.0,
            pressure,
        }
    }

    pub fn sample_processes_and_ports(&mut self) -> (Vec<ProcessEntry>, Vec<ListeningPort>) {
        // 1. Collect listening TCP sockets (IPv4 + IPv6) indexed by socket inode
        let mut inode_to_sock: HashMap<u64, (String, u16)> = HashMap::new();
        if let Ok(raw) = fs::read_to_string("/proc/net/tcp") {
            for s in parse_proc_net_tcp(&raw, false) {
                inode_to_sock.insert(s.inode, (s.bind_addr, s.port));
            }
        }
        if let Ok(raw) = fs::read_to_string("/proc/net/tcp6") {
            for s in parse_proc_net_tcp(&raw, true) {
                inode_to_sock.insert(s.inode, (s.bind_addr, s.port));
            }
        }

        let dt = self.prev_proc_time.elapsed().as_secs_f64().max(0.05);
        let mut next_cpu: HashMap<i32, u64> = HashMap::with_capacity(self.prev_proc_cpu.len().max(64));
        let mut next_io: HashMap<i32, (u64, u64)> = HashMap::with_capacity(self.prev_proc_io.len().max(64));
        let mut alive_pids: HashSet<i32> = HashSet::with_capacity(256);

        let mut entries = Vec::with_capacity(128);
        let mut ports = Vec::new();
        let mut seen_port_keys: HashSet<(i32, u16, String)> = HashSet::new();

        let Ok(proc_dir) = fs::read_dir("/proc") else {
            return (entries, ports);
        };
        for entry in proc_dir.flatten() {
            let fname = entry.file_name();
            let Ok(pid) = fname.to_string_lossy().parse::<i32>() else {
                continue;
            };
            if pid <= 0 {
                continue;
            }
            let pdir = entry.path();
            let Ok(status_raw) = fs::read_to_string(pdir.join("status")) else {
                continue;
            };
            let st = parse_proc_status(&status_raw);
            let is_other_user = self.uid != 0 && st.uid != self.uid;
            if st.rss_bytes == 0 {
                continue;
            }

            alive_pids.insert(pid);
            let exe_path = fs::read_link(pdir.join("exe"))
                .ok()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();

            let cpu_pct = fs::read_to_string(pdir.join("stat"))
                .ok()
                .and_then(|s| parse_proc_pid_stat(&s))
                .map(|(ticks, _)| {
                    next_cpu.insert(pid, ticks);
                    if let Some(&prev_ticks) = self.prev_proc_cpu.get(&pid) {
                        let d_secs = ticks.saturating_sub(prev_ticks) as f64 / self.clk_tck;
                        ((d_secs / dt) * 100.0).clamp(0.0, 9999.0) as f32
                    } else {
                        0.0
                    }
                })
                .unwrap_or(0.0);

            let (disk_read_bps, disk_write_bps) = fs::read_to_string(pdir.join("io"))
                .ok()
                .map(|s| parse_proc_pid_io(&s))
                .map(|(rb, wb)| {
                    next_io.insert(pid, (rb, wb));
                    if let Some(&(pr, pw)) = self.prev_proc_io.get(&pid) {
                        (
                            rb.saturating_sub(pr) as f64 / dt,
                            wb.saturating_sub(pw) as f64 / dt,
                        )
                    } else {
                        (0.0, 0.0)
                    }
                })
                .unwrap_or((0.0, 0.0));

            let baseline = *self.baseline_proc_mem.entry(pid).or_insert(st.rss_bytes);
            let mem_delta_bytes = (st.rss_bytes as i128 - baseline as i128)
                .clamp(i64::MIN as i128, i64::MAX as i128) as i64;

            let name = if st.name.is_empty() {
                format!("pid-{}", pid)
            } else {
                st.name
            };
            let is_protected = self.is_protected_proc(pid, &name) || is_other_user;
            let is_ai = matches_any(&name, AI_PATTERNS);
            let is_vm = matches_any(&name, VM_PATTERNS);
            let is_dev = is_ai || is_vm || matches_any(&name, DEV_PATTERNS);
            let is_orphan = st.ppid == 1 && is_dev && !is_protected;
            let is_frozen = st.state == 'T' || self.frozen_pids.contains(&pid);
            let app_group = derive_app_group(&exe_path, &name);

            // Map open socket inodes to listening TCP ports
            let mut proc_ports = Vec::new();
            if !inode_to_sock.is_empty() {
                if let Ok(fds) = fs::read_dir(pdir.join("fd")) {
                    for fd in fds.flatten() {
                        if let Ok(link) = fs::read_link(fd.path()) {
                            let s = link.to_string_lossy();
                            if let Some(ino_s) = s.strip_prefix("socket:[").and_then(|x| x.strip_suffix(']')) {
                                if let Ok(ino) = ino_s.parse::<u64>() {
                                    if let Some((bind_addr, port)) = inode_to_sock.get(&ino) {
                                        if !proc_ports.contains(port) {
                                            proc_ports.push(*port);
                                        }
                                        if seen_port_keys.insert((pid, *port, bind_addr.clone())) {
                                            ports.push(ListeningPort {
                                                port: *port,
                                                bind_addr: bind_addr.clone(),
                                                pid,
                                                process_name: name.clone(),
                                                phys_footprint: st.rss_bytes,
                                                is_dev,
                                                is_protected,
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            proc_ports.sort_unstable();

            let user = resolve_uid_name(st.uid, &mut self.uid_cache);
            entries.push(ProcessEntry {
                pid,
                ppid: st.ppid,
                user,
                name,
                app_group,
                phys_footprint: st.rss_bytes,
                cpu_pct,
                disk_read_bps,
                disk_write_bps,
                mem_delta_bytes,
                ports: proc_ports,
                is_dev,
                is_ai,
                is_vm,
                is_orphan,
                is_frozen,
                is_protected,
            });
        }

        self.prev_proc_cpu = next_cpu;
        self.prev_proc_io = next_io;
        self.baseline_proc_mem.retain(|pid, _| alive_pids.contains(pid));
        self.prev_proc_time = Instant::now();

        entries.sort_by(|a, b| b.phys_footprint.cmp(&a.phys_footprint));
        ports.sort_by(|a, b| a.port.cmp(&b.port).then_with(|| a.pid.cmp(&b.pid)));
        (entries, ports)
    }

    fn is_protected_proc(&self, pid: i32, name: &str) -> bool {
        if pid <= 1 || self.protected_ancestors.contains(&pid) {
            return true;
        }
        let lower = name.to_ascii_lowercase();
        if PROTECTED_SERVER_NAMES
            .iter()
            .any(|p| lower == p.to_ascii_lowercase())
        {
            return true;
        }
        self.extra_protected
            .iter()
            .any(|p| lower == *p || lower.contains(p.as_str()))
    }

    pub fn is_pid_protected(&self, pid: i32) -> bool {
        if pid <= 1 || self.protected_ancestors.contains(&pid) {
            return true;
        }
        let name = fs::read_to_string(format!("/proc/{}/status", pid))
            .map(|s| parse_proc_status(&s).name)
            .unwrap_or_default();
        self.is_protected_proc(pid, &name)
    }

    pub fn send_signal(&mut self, pid: i32, sig: i32) -> Result<(), String> {
        if sig != libc::SIGCONT && self.is_pid_protected(pid) {
            return Err(format!("PID {} is a protected system/shell process", pid));
        }
        let rc = unsafe { libc::kill(pid, sig) };
        if rc == 0 {
            if sig == libc::SIGSTOP {
                self.frozen_pids.insert(pid);
            } else if sig == libc::SIGCONT || sig == libc::SIGTERM || sig == libc::SIGKILL {
                self.frozen_pids.remove(&pid);
            }
            Ok(())
        } else {
            Err(format!("kill({}, {}) failed: {}", pid, sig, std::io::Error::last_os_error()))
        }
    }

    pub fn resume_all_frozen(&mut self) -> usize {
        let mut count = 0usize;
        let tracked: Vec<i32> = self.frozen_pids.iter().copied().collect();
        for pid in tracked {
            if unsafe { libc::kill(pid, libc::SIGCONT) } == 0 {
                count += 1;
            }
        }
        self.frozen_pids.clear();
        if let Ok(rd) = fs::read_dir("/proc") {
            for entry in rd.flatten() {
                let Ok(pid) = entry.file_name().to_string_lossy().parse::<i32>() else {
                    continue;
                };
                if let Ok(raw) = fs::read_to_string(entry.path().join("status")) {
                    let st = parse_proc_status(&raw);
                    if st.state == 'T' && (self.uid == 0 || st.uid == self.uid) {
                        if unsafe { libc::kill(pid, libc::SIGCONT) } == 0 {
                            count += 1;
                        }
                    }
                }
            }
        }
        count
    }
}

pub fn purge_memory_cache() -> crate::collectors::CachePurgeOutcome {
    crate::collectors::CachePurgeOutcome {
        ok: false,
        cache_before_bytes: 0,
        cache_after_bytes: 0,
        used_before_bytes: 0,
        used_after_bytes: 0,
        error: Some("One-click purge uses macOS /usr/sbin/purge (on Linux use `sync; sudo sysctl vm.drop_caches=3`)".to_string()),
    }
}

pub fn inspect_process(pid: i32) -> ProcessInspectInfo {
    let base = format!("/proc/{}", pid);
    let exe_path = fs::read_link(format!("{}/exe", base))
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "-".to_string());
    let cwd = fs::read_link(format!("{}/cwd", base))
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "-".to_string());
    let cmdline = fs::read(format!("{}/cmdline", base))
        .ok()
        .map(|bytes| {
            bytes
                .split(|&b| b == 0)
                .filter(|s| !s.is_empty())
                .map(|s| String::from_utf8_lossy(s).into_owned())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "-".to_string());

    let st = fs::read_to_string(format!("{}/status", base))
        .ok()
        .map(|s| parse_proc_status(&s));
    let thread_count = st.as_ref().map(|s| s.threads);
    let wired_bytes = st.as_ref().map(|s| s.locked_bytes).unwrap_or(0);
    let open_fds = fs::read_dir(format!("{}/fd", base))
        .ok()
        .map(|rd| rd.count() as u32);
    let (disk_read_bytes, disk_write_bytes) = fs::read_to_string(format!("{}/io", base))
        .ok()
        .map(|s| parse_proc_pid_io(&s))
        .unwrap_or((0, 0));

    let uptime_secs = fs::read_to_string(format!("{}/stat", base))
        .ok()
        .and_then(|s| parse_proc_pid_stat(&s))
        .and_then(|(_, start_ticks)| {
            let sys_up = fs::read_to_string("/proc/uptime")
                .ok()
                .map(|u| parse_uptime(&u))?;
            let clk = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as u64;
            let start_s = start_ticks / clk;
            Some(sys_up.saturating_sub(start_s))
        });

    ProcessInspectInfo {
        exe_path,
        cmdline,
        cwd,
        uptime_secs,
        thread_count,
        open_fds,
        disk_read_bytes,
        disk_write_bytes,
        wired_bytes,
    }
}

pub fn derive_app_group(exe_path: &str, name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    if lower.contains("ollama") {
        return "Ollama".to_string();
    }
    if lower.contains("docker") || lower.contains("containerd") {
        return "Docker / containerd".to_string();
    }
    if lower.contains("postgres") {
        return "PostgreSQL".to_string();
    }
    if lower.contains("nginx") {
        return "nginx".to_string();
    }
    if lower.contains("chrome") {
        return "Google Chrome".to_string();
    }
    if !exe_path.is_empty() {
        if let Some(base) = Path::new(exe_path).file_name().and_then(|s| s.to_str()) {
            if !base.is_empty() {
                return base.to_string();
            }
        }
    }
    name.to_string()
}

fn matches_any(name: &str, patterns: &[&str]) -> bool {
    let lower = name.to_ascii_lowercase();
    patterns
        .iter()
        .any(|p| lower == *p || lower.starts_with(p) || lower.contains(p))
}

fn collect_linux_ancestors() -> HashSet<i32> {
    let mut set = HashSet::new();
    let mut cur = unsafe { libc::getpid() };
    for _ in 0..32 {
        if cur <= 1 || !set.insert(cur) {
            break;
        }
        let Ok(raw) = fs::read_to_string(format!("/proc/{}/status", cur)) else {
            break;
        };
        cur = parse_proc_status(&raw).ppid;
    }
    set
}

pub fn scan_dev_junk() -> Vec<DevJunkEntry> {
    let Ok(home) = std::env::var("HOME") else {
        return Vec::new();
    };
    let hp = PathBuf::from(&home);
    let roots = [
        hp.join("projects"),
        hp.join("Projects"),
        hp.join("src"),
        hp.join("work"),
        hp.join("workspace"),
        hp.join("code"),
        hp.join("Downloads"),
    ];
    const JUNK_DIRS: &[(&str, &str)] = &[
        ("node_modules", "Node"),
        ("target", "Rust/Cargo"),
        (".venv", "Python venv"),
        ("__pycache__", "Python cache"),
        (".next", "Next.js"),
        ("build", "Build"),
    ];
    let mut results = Vec::new();
    for root in &roots {
        if root.is_dir() {
            find_junk_recursive(root, 0, 4, JUNK_DIRS, &mut results);
        }
    }
    results.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    results.truncate(30);
    results
}

fn find_junk_recursive(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    junk_dirs: &[(&str, &str)],
    out: &mut Vec<DevJunkEntry>,
) {
    if depth > max_depth || out.len() >= 120 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if !ft.is_dir() || ft.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') && name_str != ".venv" && name_str != ".next" {
            continue;
        }
        let path = entry.path();
        if let Some(&(_, kind)) = junk_dirs.iter().find(|&&(k, _)| k == name_str) {
            if name_str == "target"
                && !path.join("CACHEDIR.TAG").exists()
                && !path.join("debug").exists()
                && !path.join("release").exists()
            {
                continue;
            }
            let size = dir_size_bounded(&path, 8);
            if size >= 5 * 1024 * 1024 {
                out.push(DevJunkEntry {
                    path: path.to_string_lossy().into_owned(),
                    kind: kind.to_string(),
                    size_bytes: size,
                });
            }
        } else {
            find_junk_recursive(&path, depth + 1, max_depth, junk_dirs, out);
        }
    }
}

fn dir_size_bounded(dir: &Path, max_depth: usize) -> u64 {
    if max_depth == 0 {
        return 0;
    }
    let Ok(rd) = fs::read_dir(dir) else { return 0 };
    let mut sum = 0u64;
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_file() {
            sum = sum.saturating_add(entry.metadata().map(|m| m.len()).unwrap_or(0));
        } else if ft.is_dir() {
            sum = sum.saturating_add(dir_size_bounded(&entry.path(), max_depth - 1));
        }
    }
    sum
}
