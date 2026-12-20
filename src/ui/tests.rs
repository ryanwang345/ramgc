//! Layout, desktop/mobile parity, and process-grouping unit tests for the TUI.

use super::*;
use crate::state::{
    BatteryMetrics, CpuMetrics, DiskMetrics, FanInfo, FanMetrics, GpuMetrics, ListeningPort,
    MemoryPressure, NetInterfaceInfo, NetMetrics, OsInfo, ProcessEntry, RamMetrics,
    ThermalState, VolumeInfo,
};
use ratatui::backend::TestBackend;

fn sample_snapshot() -> SystemSnapshot {
    SystemSnapshot {
        os: OsInfo {
            os_name: "macOS 27.3".to_string(),
            os_build: "Build 26D50".to_string(),
            kernel_version: "Darwin 26.3.0".to_string(),
            arch: "arm64 (Apple Silicon)".to_string(),
            hostname: "nova.local".to_string(),
            model: "Mac16,10".to_string(),
            username: "dev".to_string(),
            shell: "/bin/zsh".to_string(),
            terminal: "iTerm.app".to_string(),
            cpu_summary: "Apple M3 Pro (12 cores: 6P+6E)".to_string(),
            total_ram_bytes: 18 * 1024 * 1024 * 1024,
            boot_time_str: "2026-12-07 06:00:00".to_string(),
            timezone: "EST (UTC-05:00)".to_string(),
        },
        cpu: CpuMetrics {
            chip_name: "Apple M3 Pro".to_string(),
            user_pct: 32.0,
            system_pct: 10.0,
            idle_pct: 58.0,
            temp_c: Some(52.4),
            power_watts: Some(6.4),
            thermal_state: ThermalState::Nominal,
            core_count: 12,
            p_core_count: Some(6),
            e_core_count: Some(6),
            per_core_pct: vec![12.0, 18.0, 8.0, 24.0, 15.0, 9.0, 64.0, 72.0, 48.0, 55.0, 81.0, 39.0],
            load_avg: [2.14, 1.88, 1.62],
            uptime_secs: 2 * 86400 + 5 * 3600 + 18 * 60,
        },
        gpu: GpuMetrics {
            chip_name: "Apple M3 Pro".to_string(),
            core_count: Some(18),
            die_core_slots: Some(20),
            mgpu_count: Some(2),
            gp_count: Some(2),
            gpu_gen: Some(15),
            metal_plugin: Some("AGXMetalG15X".to_string()),
            core_masks: vec![0x3FF, 0x1FF],
            device_pct: 28.0,
            render_pct: 21.0,
            tiler_pct: 7.0,
            temp_c: Some(49.0),
            power_watts: Some(3.8),
            in_use_mem_bytes: 1_800_000_000,
            alloc_mem_bytes: 4_200_000_000,
            pb_size_bytes: 64 * 1024 * 1024,
            tiled_scene_bytes: 128 * 1024 * 1024,
            split_scene_count: 0,
            recovery_count: 0,
            last_submit_pid: Some(4821),
        },
        disk: DiskMetrics {
            volume_name: "Macintosh HD".to_string(),
            used_bytes: 285_000_000_000,
            total_bytes: 500_000_000_000,
            read_bytes_per_sec: 1_500_000.0,
            write_bytes_per_sec: 640_000.0,
            ssd_temp_c: Some(41.0),
            ssd_health_pct: Some(98),
            ssd_tbw_tb: Some(18.42),
            smart_status: Some("Verified".to_string()),
            volumes: vec![
                VolumeInfo {
                    name: "Macintosh HD".to_string(),
                    mount_point: "/System/Volumes/Data".to_string(),
                    fs_type: "apfs".to_string(),
                    used_bytes: 285_000_000_000,
                    total_bytes: 500_000_000_000,
                    is_internal: true,
                },
                VolumeInfo {
                    name: "Samsung T9".to_string(),
                    mount_point: "/Volumes/Samsung T9".to_string(),
                    fs_type: "exfat".to_string(),
                    used_bytes: 1_200_000_000_000,
                    total_bytes: 2_000_000_000_000,
                    is_internal: false,
                },
            ],
        },
        ram: RamMetrics {
            used_bytes: 14_500_000_000,
            total_bytes: 18 * 1024 * 1024 * 1024,
            app_bytes: 8_200_000_000,
            wired_bytes: 3_400_000_000,
            compressed_bytes: 2_900_000_000,
            swap_used_bytes: 1_100_000_000,
            swap_total_bytes: 4 * 1024 * 1024 * 1024,
            pageins_per_sec: 2.0,
            pageouts_per_sec: 0.0,
            decompressions_per_sec: 1.0,
            pressure: MemoryPressure::Normal,
        },
        battery: Some(BatteryMetrics {
            charge_pct: 84.0,
            is_charging: true,
            external_connected: true,
            fully_charged: false,
            power_watts: Some(14.6),
            adapter_watts: Some(67.0),
            health_pct: Some(96.0),
            cycle_count: Some(112),
            temp_c: Some(31.2),
            time_remaining_mins: Some(45),
        }),
        system_power_watts: Some(14.6),
        fan: FanMetrics {
            fans: vec![FanInfo {
                index: 0,
                rpm: 2150.0,
                min_rpm: Some(1200.0),
                max_rpm: Some(5500.0),
                target_rpm: Some(2200.0),
                manual_mode: false,
            }],
        },
        net: NetMetrics {
            down_bytes_per_sec: 2_400_000.0,
            up_bytes_per_sec: 320_000.0,
            local_ip: "100.88.12.5".to_string(),
            primary_iface: "en0".to_string(),
            interfaces: vec![
                NetInterfaceInfo {
                    name: "en0".to_string(),
                    ipv4: Some("192.168.1.42".to_string()),
                    rx_bytes: 12_400_000_000,
                    tx_bytes: 3_100_000_000,
                    is_up: true,
                },
                NetInterfaceInfo {
                    name: "utun4".to_string(),
                    ipv4: Some("100.88.12.5".to_string()),
                    rx_bytes: 1_200_000_000,
                    tx_bytes: 420_000_000,
                    is_up: true,
                },
            ],
        },
        top_processes: vec![
            ProcessEntry {
                pid: 4821,
                ppid: 1,
                user: "dev".to_string(),
                name: "node".to_string(),
                app_group: "node".to_string(),
                phys_footprint: 2_600_000_000,
                cpu_pct: 14.3,
                disk_read_bps: 12_500_000.0,
                disk_write_bps: 4_200_000.0,
                mem_delta_bytes: 95_000_000,
                ports: vec![3000, 5173],
                is_dev: true,
                is_ai: false,
                is_vm: false,
                is_orphan: true,
                is_frozen: false,
                is_protected: false,
            },
            ProcessEntry {
                pid: 5100,
                ppid: 1,
                user: "dev".to_string(),
                name: "ollama_llama_server".to_string(),
                app_group: "Ollama".to_string(),
                phys_footprint: 6_400_000_000,
                cpu_pct: 38.5,
                disk_read_bps: 500_000.0,
                disk_write_bps: 100_000.0,
                mem_delta_bytes: 12_000_000,
                ports: vec![11434],
                is_dev: true,
                is_ai: true,
                is_vm: false,
                is_orphan: false,
                is_frozen: false,
                is_protected: false,
            },
            ProcessEntry {
                pid: 6201,
                ppid: 1,
                user: "dev".to_string(),
                name: "Google Chrome".to_string(),
                app_group: "Google Chrome".to_string(),
                phys_footprint: 900_000_000,
                cpu_pct: 5.0,
                disk_read_bps: 2_000_000.0,
                disk_write_bps: 1_000_000.0,
                mem_delta_bytes: 40_000_000,
                ports: vec![],
                is_dev: false,
                is_ai: false,
                is_vm: false,
                is_orphan: false,
                is_frozen: false,
                is_protected: false,
            },
            ProcessEntry {
                pid: 6202,
                ppid: 6201,
                user: "dev".to_string(),
                name: "Google Chrome Helper (Renderer)".to_string(),
                app_group: "Google Chrome".to_string(),
                phys_footprint: 1_500_000_000,
                cpu_pct: 8.2,
                disk_read_bps: 3_000_000.0,
                disk_write_bps: 2_000_000.0,
                mem_delta_bytes: 180_000_000,
                ports: vec![],
                is_dev: false,
                is_ai: false,
                is_vm: false,
                is_orphan: false,
                is_frozen: false,
                is_protected: false,
            },
            ProcessEntry {
                pid: 7001,
                ppid: 1,
                user: "dev".to_string(),
                name: "OrbStack Helper".to_string(),
                app_group: "OrbStack".to_string(),
                phys_footprint: 2_100_000_000,
                cpu_pct: 3.1,
                disk_read_bps: 25_000_000.0,
                disk_write_bps: 18_000_000.0,
                mem_delta_bytes: -15_000_000,
                ports: vec![],
                is_dev: false,
                is_ai: false,
                is_vm: true,
                is_orphan: false,
                is_frozen: false,
                is_protected: false,
            },
            ProcessEntry {
                pid: 312,
                ppid: 1,
                user: "_windowserver".to_string(),
                name: "WindowServer".to_string(),
                app_group: "WindowServer".to_string(),
                phys_footprint: 1_100_000_000,
                cpu_pct: 4.1,
                disk_read_bps: 0.0,
                disk_write_bps: 0.0,
                mem_delta_bytes: 0,
                ports: vec![],
                is_dev: false,
                is_ai: false,
                is_vm: false,
                is_orphan: false,
                is_frozen: false,
                is_protected: true,
            },
        ],
        listening_ports: vec![
            ListeningPort {
                port: 3000,
                bind_addr: "127.0.0.1".to_string(),
                pid: 4821,
                process_name: "node".to_string(),
                phys_footprint: 2_600_000_000,
                is_dev: true,
                is_protected: false,
            },
            ListeningPort {
                port: 5173,
                bind_addr: "0.0.0.0".to_string(),
                pid: 4821,
                process_name: "node".to_string(),
                phys_footprint: 2_600_000_000,
                is_dev: true,
                is_protected: false,
            },
        ],
    }
}

fn buffer_to_text(buf: &ratatui::buffer::Buffer) -> String {
    let mut out = String::new();
    for y in 0..buf.area.height {
        let mut x = 0u16;
        while x < buf.area.width {
            let sym = buf[(x, y)].symbol();
            out.push_str(sym);
            let step = crate::ui::actions::display_width(sym).max(1);
            x = x.saturating_add(step);
        }
        out.push('\n');
    }
    out
}

#[test]
fn render_mobile_and_desktop_sizes_without_panic() {
    let snap = sample_snapshot();
    let mut history = TelemetryHistory::new();
    for _ in 0..20 {
        history.push(&snap);
    }
    let theme = ThemeKind::Glass.palette();
    let junk = vec![DevJunkEntry {
        path: "/Users/dev/project/node_modules".to_string(),
        kind: "node_modules".to_string(),
        size_bytes: 1_500_000_000,
    }];
    let mut proc_indices = Vec::new();
    fill_visible_proc_indices(&snap, ProcFilterPreset::All, SortMode::Memory, false, "", &mut proc_indices);
    let mut proc_groups = Vec::new();
    build_process_groups(&snap, &proc_indices, SortMode::Memory, false, &mut proc_groups);
    let checked = HashSet::from([4821]);
    let inspect_sample = RamInspectTarget::Process {
        pid: 4821,
        info: crate::state::ProcessInspectInfo {
            exe_path: "/opt/homebrew/bin/node".to_string(),
            cmdline: "node ./node_modules/.bin/vite --port 5173".to_string(),
            cwd: "/Users/dev/webapp".to_string(),
            uptime_secs: Some(3720),
            thread_count: Some(14),
            open_fds: Some(68),
            disk_read_bytes: 420_000_000,
            disk_write_bytes: 128_000_000,
            wired_bytes: 16_000_000,
        },
    };

    let sizes = [
        (32, 16),
        (38, 34),
        (42, 40),
        (46, 26),
        (54, 38),
        (72, 22),
        (120, 38),
    ];

    for &(w, h) in &sizes {
        for lang in [Lang::Zh, Lang::En] {
            let backend = TestBackend::new(w, h);
            let mut terminal = Terminal::new(backend).unwrap();
            let mut hits = HitMap::with_capacity(64);
            let mut ram_ts = TableState::default().with_selected(Some(0));
            let mut disk_ts = TableState::default().with_selected(Some(0));
            let mut net_ts = TableState::default().with_selected(Some(0));

            // Dashboard (normal + compact)
            for compact in [false, true] {
                terminal
                    .draw(|f| {
                        render_dashboard(
                            f,
                            f.area(),
                            &snap,
                            &history,
                            &theme,
                            lang,
                            FocusCard::Ram,
                            1,
                            false,
                            compact,
                            None,
                            0,
                            None,
                            &mut hits,
                        );
                    })
                    .unwrap();
                let rendered = buffer_to_text(terminal.backend().buffer());
                assert!(rendered.contains("vitals"), "missing header at {}x{}", w, h);
                if !compact && w >= 100 && h >= 28 {
                    assert!(
                        rendered.contains("6.4W · 52.4°C"),
                        "Desktop CPU card missing power+temp at {}x{} ({:?}):\n{}",
                        w,
                        h,
                        lang,
                        rendered
                    );
                    let expected_gpu = if lang.is_zh() {
                        "18 核 · 3.8W · 49°C"
                    } else {
                        "18 Core · 3.8W · 49°C"
                    };
                    assert!(
                        rendered.contains(expected_gpu),
                        "Desktop GPU card missing '{}' at {}x{} ({:?}):\n{}",
                        expected_gpu,
                        w,
                        h,
                        lang,
                        rendered
                    );
                    let expected_total = if lang.is_zh() {
                        "整机功耗 14.6W"
                    } else {
                        "Total Power 14.6W"
                    };
                    assert!(
                        rendered.contains(expected_total),
                        "Desktop Fan/Power card missing '{}' at {}x{} ({:?}):\n{}",
                        expected_total,
                        w,
                        h,
                        lang,
                        rendered
                    );
                }
                if w >= 38 && h >= 14 {
                    assert!(
                        rendered.contains("[q]"),
                        "Quit button clipped at {}x{} ({:?}):\n{}",
                        w,
                        h,
                        lang,
                        rendered
                    );
                }
            }

            // All 6 modals
            terminal
                .draw(|f| render_cpu_modal(f, f.area(), &snap, 0, lang, &theme, &mut hits))
                .unwrap();
            assert!(buffer_to_text(terminal.backend().buffer()).contains("[Esc]"));

            terminal
                .draw(|f| render_gpu_modal(f, f.area(), &snap, lang, &theme, &mut hits))
                .unwrap();
            assert!(buffer_to_text(terminal.backend().buffer()).contains("[Esc]"));

            // RAM modal: flat mode, group mode, inspector overlay, confirm dialog
            for group_mode in [false, true] {
                let ram_ctx = RamModalContext {
                    proc_indices: &proc_indices,
                    groups: &proc_groups,
                    group_mode,
                    preset: ProcFilterPreset::All,
                    checked_pids: &checked,
                    sort_mode: SortMode::Memory,
                    sort_asc: false,
                    filter: "",
                    filtering: false,
                    banner: None,
                    session_freed_bytes: 0,
                    inspect: None,
                    confirm: None,
                    lang,
                };
                terminal
                    .draw(|f| {
                        render_ram_modal(f, f.area(), &snap, &mut ram_ts, &ram_ctx, &theme, &mut hits)
                    })
                    .unwrap();
                let ram_text = buffer_to_text(terminal.backend().buffer());
                if group_mode {
                    assert!(ram_text.contains("Ollama"), "RAM group modal missing Ollama at {}x{}", w, h);
                } else {
                    assert!(ram_text.contains("ollama"), "RAM flat modal missing ollama at {}x{}", w, h);
                }
                assert!(ram_text.contains("[Esc]"), "RAM modal clipped Esc at {}x{} ({:?}):\n{}", w, h, lang, ram_text);
            }

            let confirm_sample = ConfirmSignalRequest {
                sig: libc::SIGTERM,
                target_summary: "Google Chrome (2)".to_string(),
                targets: vec![(6201, 900_000_000), (6202, 1_500_000_000)],
                est_bytes: 2_400_000_000,
            };
            let insp_ctx = RamModalContext {
                proc_indices: &proc_indices,
                groups: &proc_groups,
                group_mode: false,
                preset: ProcFilterPreset::All,
                checked_pids: &checked,
                sort_mode: SortMode::Memory,
                sort_asc: false,
                filter: "",
                filtering: false,
                banner: None,
                session_freed_bytes: 0,
                inspect: Some(&inspect_sample),
                confirm: None,
                lang,
            };
            terminal
                .draw(|f| {
                    render_ram_modal(f, f.area(), &snap, &mut ram_ts, &insp_ctx, &theme, &mut hits)
                })
                .unwrap();
            let insp_text = buffer_to_text(terminal.backend().buffer());
            assert!(insp_text.contains("vite"), "Inspector missing cmdline at {}x{}", w, h);
            assert!(insp_text.contains("[Esc]"), "Inspector missing Back at {}x{}", w, h);

            let conf_ctx = RamModalContext {
                inspect: None,
                confirm: Some(&confirm_sample),
                ..insp_ctx
            };
            terminal
                .draw(|f| {
                    render_ram_modal(f, f.area(), &snap, &mut ram_ts, &conf_ctx, &theme, &mut hits)
                })
                .unwrap();
            let conf_text = buffer_to_text(terminal.backend().buffer());
            assert!(conf_text.contains("Google Chrome"), "Confirm missing target at {}x{}", w, h);

            terminal
                .draw(|f| {
                    render_disk_modal(
                        f,
                        f.area(),
                        &snap,
                        &junk,
                        false,
                        &mut disk_ts,
                        lang,
                        &theme,
                        &mut hits,
                    )
                })
                .unwrap();
            assert!(buffer_to_text(terminal.backend().buffer()).contains("[Esc]"));

            terminal
                .draw(|f| {
                    render_net_modal(
                        f,
                        f.area(),
                        &snap,
                        &mut net_ts,
                        lang,
                        &theme,
                        None,
                        &mut hits,
                    )
                })
                .unwrap();
            let net_text = buffer_to_text(terminal.backend().buffer());
            assert!(net_text.contains(":3000"), "Net modal missing port at {}x{}", w, h);
            assert!(net_text.contains("[Esc]"), "Net modal clipped Esc at {}x{}", w, h);

            terminal
                .draw(|f| render_system_modal(f, f.area(), &snap, 0, lang, &theme, &mut hits))
                .unwrap();
            assert!(buffer_to_text(terminal.backend().buffer()).contains("[Esc]"));

            terminal
                .draw(|f| render_help_modal(f, f.area(), 0, lang, &theme, &mut hits))
                .unwrap();
            assert!(buffer_to_text(terminal.backend().buffer()).contains("[Esc]"));
        }
    }

    // Verify desktop Mac (no battery) displays whole-system power in top bar, FAN card & CPU modal
    let mut desktop_mac = snap.clone();
    desktop_mac.battery = None;
    for (lang, exp_top, exp_card, exp_modal) in [
        (Lang::En, "⚡ Total 14.6W", "Total Power 14.6W (AC)", "System & Silicon Power"),
        (Lang::Zh, "⚡ 总功耗 14.6W", "整机功耗 14.6W (交流电)", "整机与芯片功耗"),
    ] {
        let backend = TestBackend::new(120, 38);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut hits = HitMap::with_capacity(64);
        terminal
            .draw(|f| {
                render_dashboard(
                    f,
                    f.area(),
                    &desktop_mac,
                    &history,
                    &theme,
                    lang,
                    FocusCard::Fan,
                    1,
                    false,
                    false,
                    None,
                    0,
                    None,
                    &mut hits,
                )
            })
            .unwrap();
        let txt = buffer_to_text(terminal.backend().buffer());
        assert!(txt.contains(exp_top), "Top bar missing '{}':\n{}", exp_top, txt);
        assert!(txt.contains(exp_card), "FAN card missing '{}':\n{}", exp_card, txt);

        terminal
            .draw(|f| render_cpu_modal(f, f.area(), &desktop_mac, 0, lang, &theme, &mut hits))
            .unwrap();
        let mtxt = buffer_to_text(terminal.backend().buffer());
        assert!(mtxt.contains(exp_modal), "CPU modal missing '{}':\n{}", exp_modal, mtxt);
    }
}

#[test]
fn test_app_grouping_presets_and_live_inspect() {
    let snap = sample_snapshot();
    // Verify derive_app_group extracts outermost .app bundle cleanly
    assert_eq!(
        crate::collectors::ram::derive_app_group(
            "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Helpers/Google Chrome Helper (Renderer).app/Contents/MacOS/Google Chrome Helper (Renderer)",
            "Google Chrome Helper (Renderer)"
        ),
        "Google Chrome"
    );
    assert_eq!(
        crate::collectors::ram::derive_app_group("/usr/local/bin/ollama_llama_server", "ollama_llama_server"),
        "Ollama"
    );

    // Verify AI & VM filter presets
    let mut idx = Vec::new();
    fill_visible_proc_indices(&snap, ProcFilterPreset::Ai, SortMode::Memory, false, "", &mut idx);
    assert_eq!(idx.len(), 1);
    assert_eq!(snap.top_processes[idx[0]].name, "ollama_llama_server");

    fill_visible_proc_indices(&snap, ProcFilterPreset::Vm, SortMode::Memory, false, "", &mut idx);
    assert_eq!(idx.len(), 1);
    assert_eq!(snap.top_processes[idx[0]].name, "OrbStack Helper");

    // Verify Chrome grouping merges both Chrome processes
    fill_visible_proc_indices(&snap, ProcFilterPreset::All, SortMode::Memory, false, "", &mut idx);
    let mut groups = Vec::new();
    build_process_groups(&snap, &idx, SortMode::Memory, false, &mut groups);
    let chrome = groups.iter().find(|g| g.name == "Google Chrome").unwrap();
    assert_eq!(chrome.pids.len(), 2);
    assert_eq!(chrome.total_footprint, 2_400_000_000);

    // Verify live inspect_process on current test process reads exe, cwd, threads & fds
    let me = unsafe { libc::getpid() };
    let info = inspect_process(me);
    assert_ne!(info.exe_path, "-");
    assert_ne!(info.cwd, "-");
    assert_ne!(info.cmdline, "-");
    assert!(info.thread_count.unwrap_or(0) >= 1);

    // Verify multi-column sorting (DiskIo, Growth, PidOrTasks, User, Command, asc/desc)
    fill_visible_proc_indices(&snap, ProcFilterPreset::All, SortMode::DiskIo, false, "", &mut idx);
    assert_eq!(snap.top_processes[idx[0]].name, "OrbStack Helper");
    build_process_groups(&snap, &idx, SortMode::DiskIo, false, &mut groups);
    assert_eq!(groups[0].name, "OrbStack");

    fill_visible_proc_indices(&snap, ProcFilterPreset::All, SortMode::Growth, false, "", &mut idx);
    assert_eq!(snap.top_processes[idx[0]].name, "Google Chrome Helper (Renderer)");
    build_process_groups(&snap, &idx, SortMode::Growth, false, &mut groups);
    assert_eq!(groups[0].name, "Google Chrome");
    assert_eq!(groups[0].total_mem_delta_bytes, 220_000_000);

    build_process_groups(&snap, &idx, SortMode::PidOrTasks, false, &mut groups);
    assert_eq!(groups[0].name, "Google Chrome"); // 2 tasks > 1 task

    build_process_groups(&snap, &idx, SortMode::User, true, &mut groups);
    assert_eq!(groups[0].user, "_windowserver"); // '_' sorts before 'd'

    build_process_groups(&snap, &idx, SortMode::Command, true, &mut groups);
    assert_eq!(groups[0].name, "Google Chrome"); // 'G' first alphabetically
}

#[test]
fn preview_mobile_42x40_screens() {
    let snap = sample_snapshot();
    let mut history = TelemetryHistory::new();
    for i in 0..30 {
        let mut s = snap.clone();
        s.cpu.user_pct = 15.0 + (i as f32 * 1.5) % 45.0;
        s.gpu.device_pct = 10.0 + (i as f32 * 2.0) % 35.0;
        s.net.down_bytes_per_sec = ((i % 7) as f64 + 1.0) * 400_000.0;
        history.push(&s);
    }
    let theme = ThemeKind::Glass.palette();
    let mut hits = HitMap::with_capacity(64);
    let backend = TestBackend::new(42, 40);
    let mut terminal = Terminal::new(backend).unwrap();

    let mut proc_indices = Vec::new();
    fill_visible_proc_indices(&snap, ProcFilterPreset::All, SortMode::Memory, false, "", &mut proc_indices);
    let mut proc_groups = Vec::new();
    build_process_groups(&snap, &proc_indices, SortMode::Memory, false, &mut proc_groups);
    let checked = HashSet::from([4821]);
    let mut ram_ts = TableState::default().with_selected(Some(0));

    let ram_ctx = RamModalContext {
        proc_indices: &proc_indices,
        groups: &proc_groups,
        group_mode: true,
        preset: ProcFilterPreset::All,
        checked_pids: &checked,
        sort_mode: SortMode::Memory,
        sort_asc: false,
        filter: "",
        filtering: false,
        banner: None,
        session_freed_bytes: 0,
        inspect: None,
        confirm: None,
        lang: Lang::Zh,
    };
    terminal
        .draw(|f| {
            render_dashboard(
                f,
                f.area(),
                &snap,
                &history,
                &theme,
                Lang::Zh,
                FocusCard::Ram,
                1,
                false,
                false,
                None,
                0,
                None,
                &mut hits,
            )
        })
        .unwrap();
    println!("=== ZH MOBILE DASHBOARD 42x40 ===\n{}", buffer_to_text(terminal.backend().buffer()));

    terminal
        .draw(|f| render_ram_modal(f, f.area(), &snap, &mut ram_ts, &ram_ctx, &theme, &mut hits))
        .unwrap();
    println!("=== ZH MOBILE RAM MODAL 42x40 ===\n{}", buffer_to_text(terminal.backend().buffer()));

    let confirm_sample = ConfirmSignalRequest {
        sig: libc::SIGTERM,
        target_summary: "Google Chrome（2 个进程）".to_string(),
        targets: vec![(6201, 900_000_000), (6202, 1_500_000_000)],
        est_bytes: 2_400_000_000,
    };
    let conf_ctx = RamModalContext {
        confirm: Some(&confirm_sample),
        ..ram_ctx
    };
    terminal
        .draw(|f| render_ram_modal(f, f.area(), &snap, &mut ram_ts, &conf_ctx, &theme, &mut hits))
        .unwrap();
    println!("=== ZH MOBILE CONFIRM DIALOG 42x40 ===\n{}", buffer_to_text(terminal.backend().buffer()));
}

#[test]
fn test_mobile_and_desktop_information_parity() {
    let snap = sample_snapshot();
    let mut history = TelemetryHistory::new();
    for _ in 0..10 {
        history.push(&snap);
    }
    let theme = ThemeKind::Glass.palette();
    let junk = vec![DevJunkEntry {
        path: "/Users/dev/project/node_modules".to_string(),
        kind: "node_modules".to_string(),
        size_bytes: 1_500_000_000,
    }];
    let mut proc_indices = Vec::new();
    fill_visible_proc_indices(&snap, ProcFilterPreset::All, SortMode::Memory, false, "", &mut proc_indices);
    let mut proc_groups = Vec::new();
    build_process_groups(&snap, &proc_indices, SortMode::Memory, false, &mut proc_groups);
    let checked = HashSet::new();
    let inspect_sample = RamInspectTarget::Process {
        pid: 4821,
        info: crate::state::ProcessInspectInfo {
            exe_path: "/opt/homebrew/bin/node".to_string(),
            cmdline: "node ./node_modules/.bin/vite --port 5173".to_string(),
            cwd: "/Users/dev/webapp".to_string(),
            uptime_secs: Some(3720),
            thread_count: Some(14),
            open_fds: Some(68),
            disk_read_bytes: 420_000_000,
            disk_write_bytes: 128_000_000,
            wired_bytes: 16_000_000,
        },
    };

    let backend = TestBackend::new(42, 40);
    let mut terminal = Terminal::new(backend).unwrap();
    let mut hits = HitMap::with_capacity(64);
    let mut ram_ts = TableState::default().with_selected(Some(0));
    let mut disk_ts = TableState::default().with_selected(Some(0));
    let mut net_ts = TableState::default().with_selected(Some(0));

    // 1. Mobile Dashboard ZH parity — every desktop field present on 42x40!
    terminal
        .draw(|f| {
            render_dashboard(
                f, f.area(), &snap, &history, &theme, Lang::Zh, FocusCard::Ram, 1, false,
                false, None, 0, None, &mut hits,
            )
        })
        .unwrap();
    let dash = buffer_to_text(terminal.backend().buffer());
    for needle in [
        "macOS 27.3",
        "arm64",
        "nova.local",
        "2d 5h",
        "Apple M3 Pro",
        "6.4W",
        "3.8W",
        "18 核",
        "45m",
        "96%(112c)",
        "虚存",
        "充电中",
        "2个端口",
    ] {
        assert!(dash.contains(needle), "Mobile Dashboard missing '{}':\n{}", needle, dash);
    }
    assert!(
        !dash.contains("2.14 1.88 1.62")
            && !dash.contains("负载")
            && !dash.contains("Load")
            && !dash.contains("[e]导出")
            && !dash.contains("[e]Export")
            && !dash.contains("[e]Snap"),
        "Dashboard should not show Load or Export:\n{}",
        dash
    );

    // 2. Mobile RAM modal ZH parity — ALL 7 filter presets + 2-line rich rows (procs, CPU%, ports, RAM, tag)!
    let ram_ctx = RamModalContext {
        proc_indices: &proc_indices,
        groups: &proc_groups,
        group_mode: true,
        preset: ProcFilterPreset::All,
        checked_pids: &checked,
        sort_mode: SortMode::Memory,
        sort_asc: false,
        filter: "",
        filtering: false,
        banner: None,
        session_freed_bytes: 0,
        inspect: None,
        confirm: None,
        lang: Lang::Zh,
    };
    terminal
        .draw(|f| render_ram_modal(f, f.area(), &snap, &mut ram_ts, &ram_ctx, &theme, &mut hits))
        .unwrap();
    let ram_txt = buffer_to_text(terminal.backend().buffer());
    for chip in ["1·全部:6", "2·开发:2", "3·AI:1", "4·虚机:1", "5·残留:1", "6·休眠:0", "7·端口:2"] {
        assert!(ram_txt.contains(chip), "Mobile RAM modal dropped filter chip '{}':\n{}", chip, ram_txt);
    }
    for needle in [":11434", ":3000,:5173", "38.5%", "14.3%", "2进程", "dev", "用途:", "解1/s", "[↵]详情"] {
        assert!(ram_txt.contains(needle), "Mobile RAM modal missing desktop field '{}':\n{}", needle, ram_txt);
    }

    // 3. Mobile Process Inspector parity (Threads, FDs, Disk Total, EXE, CWD, CMD)
    let insp_ctx = RamModalContext {
        group_mode: false,
        inspect: Some(&inspect_sample),
        ..ram_ctx
    };
    terminal
        .draw(|f| render_ram_modal(f, f.area(), &snap, &mut ram_ts, &insp_ctx, &theme, &mut hits))
        .unwrap();
    let insp_txt = buffer_to_text(terminal.backend().buffer());
    for needle in ["线程:", "句柄(FD):", "磁盘累计:", "路径 ", "目录 ", "命令 "] {
        assert!(insp_txt.contains(needle), "Mobile Inspector missing '{}':\n{}", needle, insp_txt);
    }

    // 4. Mobile CPU modal parity — 2-column grid shows ALL 12 cores (E00..P11) simultaneously!
    terminal
        .draw(|f| render_cpu_modal(f, f.area(), &snap, 0, Lang::Zh, &theme, &mut hits))
        .unwrap();
    let cpu_txt = buffer_to_text(terminal.backend().buffer());
    for needle in ["6.4W", "散热正常", "负载", "E00", "P11", "电池与功耗", "健康", "循环", "预计剩余"] {
        assert!(cpu_txt.contains(needle), "Mobile CPU modal missing '{}':\n{}", needle, cpu_txt);
    }

    // 5. Mobile GPU modal parity — full load avg, GP count, mGPU mask, pipelines & guide
    terminal
        .draw(|f| render_gpu_modal(f, f.area(), &snap, Lang::Zh, &theme, &mut hits))
        .unwrap();
    let gpu_txt = buffer_to_text(terminal.backend().buffer());
    for needle in ["2GP", "3.8W", "2.14 1.88 1.62", "0x3FF", "几何", "显存"] {
        assert!(gpu_txt.contains(needle), "Mobile GPU modal missing '{}':\n{}", needle, gpu_txt);
    }

    // 6. Mobile Disk modal parity — volumes + 2-line dev cache rows (size, type, path) + guide
    terminal
        .draw(|f| render_disk_modal(f, f.area(), &snap, &junk, false, &mut disk_ts, Lang::Zh, &theme, &mut hits))
        .unwrap();
    let disk_txt = buffer_to_text(terminal.backend().buffer());
    for needle in ["Macintosh HD", "Samsung T9", "apfs", "exfat", "[node_modules]", "node_modules", "参数说明"] {
        assert!(disk_txt.contains(needle), "Mobile Disk modal missing '{}':\n{}", needle, disk_txt);
    }

    // 7. Mobile Net modal parity — 2-line interface rows + 2-line port rows (Port, Bind, PID, Process, RAM, Tag)
    terminal
        .draw(|f| render_net_modal(f, f.area(), &snap, &mut net_ts, Lang::Zh, &theme, None, &mut hits))
        .unwrap();
    let net_txt = buffer_to_text(terminal.backend().buffer());
    for needle in ["UP", "127.0.0.1", "0.0.0.0", "LAN", "PID 4821", "[开发]", "参数说明", "绑定地址"] {
        assert!(net_txt.contains(needle), "Mobile Net modal missing '{}':\n{}", needle, net_txt);
    }

    // 8. Mobile OS Info modal parity
    terminal
        .draw(|f| render_system_modal(f, f.area(), &snap, 0, Lang::Zh, &theme, &mut hits))
        .unwrap();
    let sys_txt = buffer_to_text(terminal.backend().buffer());
    for needle in ["macOS 27.3", "Darwin 26.3.0", "arm64", "Mac16,10", "nova.local", "EST"] {
        assert!(sys_txt.contains(needle), "Mobile OS modal missing '{}':\n{}", needle, sys_txt);
    }
}
