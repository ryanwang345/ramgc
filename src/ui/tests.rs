//! Layout, desktop/mobile parity, and process-grouping unit tests for the TUI.

use super::*;
use crate::state::{
    BatteryMetrics, BluetoothController, BluetoothDevice, BluetoothSnapshot, CpuMetrics,
    DiskMetrics, FanInfo, FanMetrics, GpuMetrics, IoDevice, IoDeviceKind, IoDevicesSnapshot,
    ListeningPort, MemoryPressure, NetInterfaceInfo, NetMetrics, OsInfo, ProcessEntry, RamMetrics,
    StorageItemEntry, ThermalState, VolumeInfo,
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
            internal_read_bytes_per_sec: 1_200_000.0,
            internal_write_bytes_per_sec: 540_000.0,
            external_read_bytes_per_sec: 300_000.0,
            external_write_bytes_per_sec: 100_000.0,
            ssd_temp_c: Some(41.0),
            external_ssd_temp_c: Some(34.0),
            external_ssd_health_pct: Some(100),
            ssd_power_watts: Some(0.42),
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
                duty_pct: Some(18.5),
                power_watts: Some(0.38),
                power_is_estimated: true,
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

            let empty_periph = DashboardPeripherals::default();
            // Dashboard (normal + compact)
            for compact in [false, true] {
                terminal
                    .draw(|f| {
                        render_dashboard(
                            f,
                            f.area(),
                            &snap,
                            &history,
                            &empty_periph,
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
                        rendered.contains("6.40W · 52.4°C"),
                        "Desktop CPU card missing power+temp at {}x{} ({:?}):\n{}",
                        w,
                        h,
                        lang,
                        rendered
                    );
                    let expected_gpu = if lang.is_zh() {
                        "18 核 · 3.80W · 49°C"
                    } else {
                        "18 Core · 3.80W · 49°C"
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
                        "整机功耗 14.60W"
                    } else {
                        "Total Power 14.60W"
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
                    let expected_ext = if lang.is_zh() {
                        "外置 Samsung T9 · 1.20 TB / 2.00 TB (60%)"
                    } else {
                        "EXT Samsung T9 · 1.20 TB / 2.00 TB (60%)"
                    };
                    assert!(
                        rendered.contains(expected_ext),
                        "Desktop Disk card missing external volume '{}' at {}x{} ({:?}):\n{}",
                        expected_ext,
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
                .draw(|f| render_cpu_modal(f, f.area(), &snap, &history, 0, lang, &theme, &mut hits))
                .unwrap();
            assert!(buffer_to_text(terminal.backend().buffer()).contains("[Esc]"));

            terminal
                .draw(|f| render_gpu_modal(f, f.area(), &snap, &history, lang, &theme, &mut hits))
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

            let empty_cats: Vec<StorageCategoryData> = Vec::new();
            let empty_large: Vec<LargeFileEntry> = Vec::new();
            let empty_sys: Vec<SystemFileEntry> = Vec::new();
            let empty_sys_junk: Vec<crate::state::SystemJunkEntry> = Vec::new();
            let empty_browse: Vec<DirItemEntry> = Vec::new();
            let junk_idx: Vec<usize> = (0..junk.len()).collect();
            let empty_idx: Vec<usize> = Vec::new();
            let empty_chk: HashSet<String> = HashSet::new();
            let disk_ctx = DiskModalContext {
                tab: DiskModalTab::DevCache,
                categories: &empty_cats,
                active_category: None,
                category_indices: &empty_idx,
                storage_scanning: false,
                category_selected: 0,
                junk: &junk,
                junk_indices: &junk_idx,
                junk_scanning: false,
                large_files: &empty_large,
                large_indices: &empty_idx,
                large_scanning: false,
                large_min_bytes: 100 * 1024 * 1024,
                large_root: "/Users/dev",
                sys_files: &empty_sys,
                sys_indices: &empty_idx,
                sys_scanning: false,
                sys_junk: &empty_sys_junk,
                sys_junk_indices: &empty_idx,
                sys_junk_scanning: false,
                browse_dir: "/Users/dev",
                browse_items: &empty_browse,
                browse_indices: &empty_idx,
                browse_error: None,
                sizing_busy: false,
                show_hidden: false,
                sort_mode: FileSortMode::Size,
                sort_asc: false,
                checked_paths: &empty_chk,
                filter: "",
                filtering: false,
                rename_target: None,
                rename_input: "",
                banner: None,
                inspect: None,
                confirm: None,
                lang,
            };
            terminal
                .draw(|f| {
                    render_disk_modal(
                        f,
                        f.area(),
                        &snap,
                        &mut disk_ts,
                        &disk_ctx,
                        &theme,
                        &mut hits,
                    )
                })
                .unwrap();
            assert!(buffer_to_text(terminal.backend().buffer()).contains("[Esc]"));

            let mut dev_ts = TableState::default().with_selected(Some(0));
            let mut bt_ts = TableState::default().with_selected(Some(0));
            let mut io_ts = TableState::default().with_selected(Some(0));
            let net_ctx = NetModalContext {
                tab: NetModalTab::Ports,
                history: &history,
                chart_expanded: false,
                wifi: None,
                devices: &[],
                scanned: true,
                scanning: false,
                topology: None,
                selected_topo: 0,
                topo_scanning: false,
                bluetooth: None,
                bt_scanning: false,
                io_devices: None,
                io_scanning: false,
                io_monitor: None,
                lang,
                toast: None,
            };
            terminal
                .draw(|f| {
                    render_net_modal(
                        f,
                        f.area(),
                        &snap,
                        &mut net_ts,
                        &mut dev_ts,
                        &mut bt_ts,
                        &mut io_ts,
                        &net_ctx,
                        &theme,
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
        (Lang::En, "⚡ Total 14.60W", "Total Power 14.60W (AC)", "System & Silicon Power"),
        (Lang::Zh, "⚡ 总功耗 14.60W", "整机功耗 14.60W (交流电)", "整机与芯片功耗"),
    ] {
        let backend = TestBackend::new(120, 38);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut hits = HitMap::with_capacity(64);
        let empty_periph = DashboardPeripherals::default();
        terminal
            .draw(|f| {
                render_dashboard(
                    f,
                    f.area(),
                    &desktop_mac,
                    &history,
                    &empty_periph,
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
        assert!(
            txt.contains("0.42W · 41°C · 57%"),
            "Disk card missing SSD power badge:\n{}",
            txt
        );
        assert!(
            txt.contains("~0.38W"),
            "FAN card missing separate fan power:\n{}",
            txt
        );

        terminal
            .draw(|f| render_cpu_modal(f, f.area(), &desktop_mac, &history, 0, lang, &theme, &mut hits))
            .unwrap();
        let mtxt = buffer_to_text(terminal.backend().buffer());
        assert!(mtxt.contains(exp_modal), "CPU modal missing '{}':\n{}", exp_modal, mtxt);
        assert!(mtxt.contains("SSD") && mtxt.contains("0.42W"), "CPU modal missing SSD power breakdown:\n{}", mtxt);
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
    let empty_periph = DashboardPeripherals::default();
    terminal
        .draw(|f| {
            render_dashboard(
                f,
                f.area(),
                &snap,
                &history,
                &empty_periph,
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
    let empty_periph = DashboardPeripherals::default();
    terminal
        .draw(|f| {
            render_dashboard(
                f, f.area(), &snap, &history, &empty_periph, &theme, Lang::Zh, FocusCard::Ram, 1, false,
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
        "6.40W",
        "3.80W",
        "0.42W",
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

    // 4. Mobile CPU modal parity — grid shows ALL 12 cores (E00..P11) with history sparklines!
    terminal
        .draw(|f| render_cpu_modal(f, f.area(), &snap, &history, 0, Lang::Zh, &theme, &mut hits))
        .unwrap();
    let cpu_txt = buffer_to_text(terminal.backend().buffer());
    for needle in ["6.40W", "散热正常", "负载", "E00", "P11", "电池与功耗", "健康", "循环", "预计剩余"] {
        assert!(cpu_txt.contains(needle), "Mobile CPU modal missing '{}':\n{}", needle, cpu_txt);
    }

    // 5. Mobile GPU modal parity — full load avg, GP count, mGPU mask, pipelines & guide
    terminal
        .draw(|f| render_gpu_modal(f, f.area(), &snap, &history, Lang::Zh, &theme, &mut hits))
        .unwrap();
    let gpu_txt = buffer_to_text(terminal.backend().buffer());
    for needle in ["2GP", "3.80W", "2.14 1.88 1.62", "0x3FF", "几何", "显存"] {
        assert!(gpu_txt.contains(needle), "Mobile GPU modal missing '{}':\n{}", needle, gpu_txt);
    }

    // 6. Mobile Disk modal parity — volumes + 2-line dev cache rows (size, type, path) + guide
    let junk_idx: Vec<usize> = (0..junk.len()).collect();
    let empty_idx: Vec<usize> = Vec::new();
    let empty_chk: HashSet<String> = HashSet::new();
    let large_sample = vec![LargeFileEntry {
        path: "/Users/dev/Movies/demo.mp4".to_string(),
        name: "demo.mp4".to_string(),
        category: "Video".to_string(),
        size_bytes: 2_500_000_000,
        modified_secs: Some(1_760_000_000),
        safety: crate::state::FileSafety::Caution,
    }];
    let large_idx = vec![0usize];
    let sys_sample = vec![SystemFileEntry {
        path: "/Users/dev/Library/Caches".to_string(),
        label: "User App Caches".to_string(),
        label_zh: "用户应用缓存".to_string(),
        scope: "USER".to_string(),
        size_bytes: 3_200_000_000,
        size_known: true,
        safety: crate::state::FileSafety::Safe,
        exists: true,
        is_dir: true,
    }];
    let sys_idx = vec![0usize];
    let browse_sample = vec![DirItemEntry {
        path: "/Users/dev/Downloads/archive.zip".to_string(),
        name: "archive.zip".to_string(),
        is_dir: false,
        is_symlink: false,
        is_hidden: false,
        size_bytes: 420_000_000,
        size_known: true,
        modified_secs: Some(1_760_000_000),
        mode: 0o100644,
        safety: crate::state::FileSafety::Caution,
    }];
    let browse_idx = vec![0usize];

    let sample_cats = vec![
        StorageCategoryData {
            kind: StorageCategoryKind::Applications,
            size_bytes: 116_120_000_000,
            ready: true,
            items: vec![
                StorageItemEntry {
                    path: "/Users/dev/Library/Application Support/Steam/steamapps/common/Cyberpunk 2077".to_string(),
                    name: "Cyberpunk 2077".to_string(),
                    kind: "Other".to_string(),
                    size_bytes: 86_710_000_000,
                    accessed_secs: Some(1_760_000_000),
                    modified_secs: Some(1_760_000_000),
                    is_dir: true,
                    safety: crate::state::FileSafety::Caution,
                },
                StorageItemEntry {
                    path: "/Applications/Final Cut Pro.app".to_string(),
                    name: "Final Cut Pro".to_string(),
                    kind: "Universal".to_string(),
                    size_bytes: 7_390_000_000,
                    accessed_secs: Some(1_759_900_000),
                    modified_secs: Some(1_759_900_000),
                    is_dir: true,
                    safety: crate::state::FileSafety::Caution,
                },
            ],
            root_dir: Some("/Applications".to_string()),
        },
        StorageCategoryData {
            kind: StorageCategoryKind::SystemData,
            size_bytes: 45_910_000_000,
            ready: true,
            items: Vec::new(),
            root_dir: Some("/Library".to_string()),
        },
    ];
    let sys_junk_sample = vec![
        crate::state::SystemJunkEntry {
            path: "/Users/dev/Library/Caches/Google/Chrome".to_string(),
            category: "Browser Cache".to_string(),
            category_zh: "浏览器缓存".to_string(),
            size_bytes: 1_850_000_000,
            is_dir: true,
            is_trash: false,
            is_snapshot: false,
        },
        crate::state::SystemJunkEntry {
            path: "com.apple.TimeMachine.2026-12-24-130852.local".to_string(),
            category: "TM Snapshot".to_string(),
            category_zh: "TM 快照".to_string(),
            size_bytes: 0,
            is_dir: false,
            is_trash: false,
            is_snapshot: true,
        },
    ];
    let sys_junk_idx = vec![0usize, 1usize];
    let cat_idx = vec![0usize, 1usize];
    let disk_ctx_cache = DiskModalContext {
        tab: DiskModalTab::DevCache,
        categories: &sample_cats,
        active_category: None,
        category_indices: &cat_idx,
        storage_scanning: false,
        category_selected: 0,
        junk: &junk,
        junk_indices: &junk_idx,
        junk_scanning: false,
        large_files: &large_sample,
        large_indices: &empty_idx,
        large_scanning: false,
        large_min_bytes: 100 * 1024 * 1024,
        large_root: "/Users/dev",
        sys_files: &sys_sample,
        sys_indices: &empty_idx,
        sys_scanning: false,
        sys_junk: &sys_junk_sample,
        sys_junk_indices: &empty_idx,
        sys_junk_scanning: false,
        browse_dir: "/Users/dev/Downloads",
        browse_items: &browse_sample,
        browse_indices: &empty_idx,
        browse_error: None,
        sizing_busy: false,
        show_hidden: false,
        sort_mode: FileSortMode::Size,
        sort_asc: false,
        checked_paths: &empty_chk,
        filter: "",
        filtering: false,
        rename_target: None,
        rename_input: "",
        banner: None,
        inspect: None,
        confirm: None,
        lang: Lang::Zh,
    };
    terminal
        .draw(|f| render_disk_modal(f, f.area(), &snap, &mut disk_ts, &disk_ctx_cache, &theme, &mut hits))
        .unwrap();
    let disk_txt = buffer_to_text(terminal.backend().buffer());
    for needle in ["0.42W", "Macintosh HD", "Samsung T9", "apfs", "exfat", "[node_modules]", "node_modules", "参数说明"] {
        assert!(disk_txt.contains(needle), "Mobile Disk modal missing '{}':\n{}", needle, disk_txt);
    }

    // 6b. Apple-style Storage Overview & Applications Drill-Down (Screenshot 1 & 2 parity)
    let disk_ctx_storage = DiskModalContext {
        tab: DiskModalTab::Storage,
        active_category: None,
        ..disk_ctx_cache
    };
    terminal
        .draw(|f| render_disk_modal(f, f.area(), &snap, &mut disk_ts, &disk_ctx_storage, &theme, &mut hits))
        .unwrap();
    let stor_txt = buffer_to_text(terminal.backend().buffer());
    for needle in ["应用程序", "116.12 GB", "系统数据", "45.91 GB", "废纸篓", "Macintosh HD", "Samsung T9"] {
        assert!(stor_txt.contains(needle), "Storage Overview missing '{}':\n{}", needle, stor_txt);
    }

    let disk_ctx_apps = DiskModalContext {
        tab: DiskModalTab::Storage,
        active_category: Some(StorageCategoryKind::Applications),
        ..disk_ctx_cache
    };
    terminal
        .draw(|f| render_disk_modal(f, f.area(), &snap, &mut disk_ts, &disk_ctx_apps, &theme, &mut hits))
        .unwrap();
    let apps_txt = buffer_to_text(terminal.backend().buffer());
    for needle in ["Cyberpunk 2077", "86.71 GB", "Final Cut Pro", "Universal"] {
        assert!(apps_txt.contains(needle), "Applications drill-down missing '{}':\n{}", needle, apps_txt);
    }

    // 6c. Mobile Disk tabs: Large Files, System Files, File Browser
    let disk_ctx_large = DiskModalContext {
        tab: DiskModalTab::LargeFiles,
        large_indices: &large_idx,
        ..disk_ctx_cache
    };
    terminal
        .draw(|f| render_disk_modal(f, f.area(), &snap, &mut disk_ts, &disk_ctx_large, &theme, &mut hits))
        .unwrap();
    let large_txt = buffer_to_text(terminal.backend().buffer());
    assert!(large_txt.contains("demo.mp4"), "Large Files tab missing item:\n{}", large_txt);

    let disk_ctx_sys = DiskModalContext {
        tab: DiskModalTab::SystemFiles,
        sys_indices: &sys_idx,
        ..disk_ctx_cache
    };
    terminal
        .draw(|f| render_disk_modal(f, f.area(), &snap, &mut disk_ts, &disk_ctx_sys, &theme, &mut hits))
        .unwrap();
    let sys_f_txt = buffer_to_text(terminal.backend().buffer());
    assert!(sys_f_txt.contains("用户应用缓存"), "System Files tab missing label:\n{}", sys_f_txt);

    let disk_ctx_browse = DiskModalContext {
        tab: DiskModalTab::Browser,
        browse_indices: &browse_idx,
        ..disk_ctx_cache
    };
    terminal
        .draw(|f| render_disk_modal(f, f.area(), &snap, &mut disk_ts, &disk_ctx_browse, &theme, &mut hits))
        .unwrap();
    let browse_txt = buffer_to_text(terminal.backend().buffer());
    assert!(browse_txt.contains("archive.zip"), "Browser tab missing item:\n{}", browse_txt);

    let disk_ctx_sys_junk = DiskModalContext {
        tab: DiskModalTab::SystemJunk,
        sys_junk_indices: &sys_junk_idx,
        ..disk_ctx_cache
    };
    terminal
        .draw(|f| render_disk_modal(f, f.area(), &snap, &mut disk_ts, &disk_ctx_sys_junk, &theme, &mut hits))
        .unwrap();
    let junk_cln_txt = buffer_to_text(terminal.backend().buffer());
    for needle in ["6清理", "浏览器缓存", "Chrome", "TM 快照", "2026-12-24-130852"] {
        assert!(junk_cln_txt.contains(needle), "SystemJunk tab missing '{}':\n{}", needle, junk_cln_txt);
    }

    let clean_req = crate::ui::modals::DiskConfirmDeleteRequest {
        kind: crate::ui::actions::DiskDeleteKind::CleanSystemJunk,
        paths: vec!["/Users/dev/Library/Caches/Google/Chrome".to_string()],
        total_bytes: 1_850_000_000,
        skipped_protected: 0,
    };
    let disk_ctx_confirm_junk = DiskModalContext {
        confirm: Some(&clean_req),
        ..disk_ctx_sys_junk
    };
    terminal
        .draw(|f| render_disk_modal(f, f.area(), &snap, &mut disk_ts, &disk_ctx_confirm_junk, &theme, &mut hits))
        .unwrap();
    let confirm_junk_txt = buffer_to_text(terminal.backend().buffer());
    assert!(
        confirm_junk_txt.contains("确认清理系统垃圾") && confirm_junk_txt.contains("立即清理"),
        "SystemJunk confirm dialog missing expected labels:\n{}",
        confirm_junk_txt
    );

    // 7. Mobile Net modal parity — Wi-Fi Status & Connected Devices + 2-line interface/port rows
    let mut dev_ts = TableState::default().with_selected(Some(0));
    let sample_wifi = WifiStatus {
        interface: "en1".to_string(),
        connected: true,
        ssid: Some("HomeWiFi".to_string()),
        phy_mode: Some("802.11ax".to_string()),
        channel: Some("44 (5GHz, 80MHz)".to_string()),
        security: Some("WPA2 Personal".to_string()),
        signal_dbm: Some(-48),
        noise_dbm: Some(-90),
        tx_rate_mbps: Some(1080),
        mcs_index: Some(10),
        gateway_ip: Some("10.0.0.1".to_string()),
        subnet_mask: Some("255.255.255.0".to_string()),
        dns_servers: vec!["1.1.1.1".to_string()],
    };
    let sample_devs = vec![
        LanDevice {
            ip: "10.0.0.1".to_string(),
            mac: "80:da:c2:a1:7f:5b".to_string(),
            interface: "en1".to_string(),
            is_self: false,
            is_gateway: true,
            is_private_mac: false,
            is_permanent: false,
        },
        LanDevice {
            ip: "10.0.0.226".to_string(),
            mac: "ba:51:e6:36:13:f8".to_string(),
            interface: "en1".to_string(),
            is_self: false,
            is_gateway: false,
            is_private_mac: true,
            is_permanent: false,
        },
    ];
    let mut bt_ts = TableState::default().with_selected(Some(0));
    let sample_bt = BluetoothSnapshot {
        controller: Some(BluetoothController {
            address: "BC:74:EA:DC:3C:BC".to_string(),
            state_on: true,
            chipset: Some("Apple N1".to_string()),
            discoverable: false,
            firmware: Some("MAC FW Version: 26.319.0.0".to_string()),
            transport: Some("PCIe".to_string()),
            vendor: Some("0x004C (Apple)".to_string()),
            product_id: Some("0x7938".to_string()),
            supported_services: vec!["HID".to_string(), "A2DP".to_string(), "LEA".to_string()],
        }),
        devices: vec![
            BluetoothDevice {
                name: "MX Anywhere 3S".to_string(),
                address: "DB:05:26:80:B1:C3".to_string(),
                connected: true,
                minor_type: Some("Mouse".to_string()),
                vendor_id: Some("0x046D".to_string()),
                product_id: Some("0xB037".to_string()),
                firmware: Some("RBM24.01_0006".to_string()),
                case_version: None,
                serial_number: None,
                serial_left: None,
                serial_right: None,
                services: Some("0x400020 < HID BLE >".to_string()),
                rssi_dbm: None,
                battery_main: None,
                battery_left: None,
                battery_right: None,
                battery_case: None,
                report_interval_us: Some(8000),
                transport: Some("BLE".to_string()),
            },
            BluetoothDevice {
                name: "iPhone".to_string(),
                address: "8C:08:AA:5B:38:99".to_string(),
                connected: false,
                minor_type: None,
                vendor_id: None,
                product_id: None,
                firmware: None,
                case_version: None,
                serial_number: None,
                serial_left: None,
                serial_right: None,
                services: None,
                rssi_dbm: Some(-45),
                battery_main: None,
                battery_left: None,
                battery_right: None,
                battery_case: None,
                report_interval_us: None,
                transport: None,
            },
        ],
    };
    let mut io_ts = TableState::default().with_selected(Some(0));
    let sample_io = IoDevicesSnapshot {
        devices: vec![
            IoDevice {
                kind: IoDeviceKind::Display,
                name: "MAG274UPF".to_string(),
                connected: true,
                vendor: None,
                transport: "HDMI".to_string(),
                speed_or_spec: "1920×1080 @ 120Hz".to_string(),
                detail: String::new(),
                is_hub: false,
                bsd_name: None,
                capacity_bytes: None,
                is_external: false,
            },
            IoDevice {
                kind: IoDeviceKind::Usb,
                name: "AX88179A".to_string(),
                connected: true,
                vendor: Some("ASIX".to_string()),
                transport: "USB 3.0".to_string(),
                speed_or_spec: "5 Gbps".to_string(),
                detail: "0x0B95:0x1790".to_string(),
                is_hub: false,
                bsd_name: None,
                capacity_bytes: None,
                is_external: false,
            },
        ],
    };
    let net_ctx_wifi = NetModalContext {
        tab: NetModalTab::WifiDevices,
        history: &history,
        chart_expanded: false,
        wifi: Some(&sample_wifi),
        devices: &sample_devs,
        scanned: true,
        scanning: false,
        topology: None,
        selected_topo: 0,
        topo_scanning: false,
        bluetooth: Some(&sample_bt),
        bt_scanning: false,
        io_devices: Some(&sample_io),
        io_scanning: false,
        io_monitor: None,
        lang: Lang::Zh,
        toast: None,
    };
    terminal
        .draw(|f| render_net_modal(f, f.area(), &snap, &mut net_ts, &mut dev_ts, &mut bt_ts, &mut io_ts, &net_ctx_wifi, &theme, &mut hits))
        .unwrap();
    let wifi_txt = buffer_to_text(terminal.backend().buffer());
    for needle in ["HomeWiFi", "1080 Mbps", "-48 dBm", "10.0.0.1", "[网关]", "[随机MAC]"] {
        assert!(wifi_txt.contains(needle), "Mobile Wi-Fi tab missing '{}':\n{}", needle, wifi_txt);
    }

    let net_ctx_ports = NetModalContext {
        tab: NetModalTab::Ports,
        ..net_ctx_wifi
    };
    terminal
        .draw(|f| render_net_modal(f, f.area(), &snap, &mut net_ts, &mut dev_ts, &mut bt_ts, &mut io_ts, &net_ctx_ports, &theme, &mut hits))
        .unwrap();
    let net_txt = buffer_to_text(terminal.backend().buffer());
    for needle in ["UP", "127.0.0.1", "0.0.0.0", "LAN", "PID 4821", "[开发]", "参数说明", "绑定地址"] {
        assert!(net_txt.contains(needle), "Mobile Net modal missing '{}':\n{}", needle, net_txt);
    }
    for removed in ["1 Wi-Fi", "3 蓝牙", "4 I/O", "1·Wi-Fi", "3·蓝牙", "4·I/O"] {
        assert!(!net_txt.contains(removed), "Net modal should not show tab '{}':\n{}", removed, net_txt);
    }

    let net_ctx_bt = NetModalContext {
        tab: NetModalTab::Bluetooth,
        ..net_ctx_wifi
    };
    terminal
        .draw(|f| render_net_modal(f, f.area(), &snap, &mut net_ts, &mut dev_ts, &mut bt_ts, &mut io_ts, &net_ctx_bt, &theme, &mut hits))
        .unwrap();
    let bt_txt = buffer_to_text(terminal.backend().buffer());
    for needle in ["Apple N1", "MX Anywhere 3S", "125 Hz", "iPhone", "-45 dBm", "已连", "附近"] {
        assert!(bt_txt.contains(needle), "Mobile BT tab missing '{}':\n{}", needle, bt_txt);
    }

    let net_ctx_io = NetModalContext {
        tab: NetModalTab::IoDevices,
        ..net_ctx_wifi
    };
    terminal
        .draw(|f| render_net_modal(f, f.area(), &snap, &mut net_ts, &mut dev_ts, &mut bt_ts, &mut io_ts, &net_ctx_io, &theme, &mut hits))
        .unwrap();
    let io_txt = buffer_to_text(terminal.backend().buffer());
    for needle in ["MAG274UPF", "AX88179A", "5 Gbps", "已连"] {
        assert!(io_txt.contains(needle), "Mobile I/O tab missing '{}':\n{}", needle, io_txt);
    }

    // 9. Main Dashboard live peripheral tables (96x44 & 132x40)
    let rich_periph = DashboardPeripherals {
        wifi: Some(&sample_wifi),
        lan_devices: &sample_devs,
        bluetooth: Some(&sample_bt),
        io_devices: Some(&sample_io),
        scanning_wifi: false,
        scanning_bt: false,
        scanning_io: false,
    };
    for (dw, dh) in [(42u16, 22u16), (44u16, 30u16), (72u16, 31u16), (96u16, 44u16), (132u16, 40u16)] {
        let mut dt = Terminal::new(TestBackend::new(dw, dh)).unwrap();
        dt.draw(|f| {
            render_dashboard(
                f, f.area(), &snap, &history, &rich_periph, &theme, Lang::Zh,
                FocusCard::None, 1, false, false, None, 0, None, &mut hits,
            )
        })
        .unwrap();
        let dtxt = buffer_to_text(dt.backend().buffer());
        if dw == 44 && dh == 30 {
            println!("=== 44x30 SMALL WINDOW ===\n{}", dtxt);
        }
        if dw < 68 {
            for needle in ["CPU", "GPU", "RAM", "DSK", "FAN", "NET", "PWR", "WiFi", "蓝牙", "I/O"] {
                assert!(dtxt.contains(needle), "Compact {}x{} missing '{}':\n{}", dw, dh, needle, dtxt);
            }
            if dh >= 28 {
                for needle in ["MX Anywhere", "HomeWiFi", "MAG274UPF", "AX88179A"] {
                    assert!(dtxt.contains(needle), "Compact {}x{} missing '{}':\n{}", dw, dh, needle, dtxt);
                }
            }
        } else {
            let bt_needle = if dw < 80 { "MX Anywhere" } else { "MX Anywhere 3S" };
            for needle in ["Wi-Fi 与设备", "HomeWiFi", "蓝牙设备", bt_needle, "I/O 设备连接状态", "MAG274UPF", "AX88179A"] {
                assert!(dtxt.contains(needle), "Dashboard {}x{} missing '{}':\n{}", dw, dh, needle, dtxt);
            }
        }
    }

    // 8. Mobile OS Info modal parity
    terminal
        .draw(|f| render_system_modal(f, f.area(), &snap, 0, Lang::Zh, &theme, &mut hits))
        .unwrap();
    let sys_txt = buffer_to_text(terminal.backend().buffer());
    for needle in ["macOS 27.3", "Darwin 26.3.0", "arm64", "Mac16,10", "nova.local", "EST"] {
        assert!(sys_txt.contains(needle), "Mobile OS modal missing '{}':\n{}", needle, sys_txt);
    }

    // 10. Desktop 140x44 Network Live Charts & 3-Node Topology Diagram (healthy + packet-loss diagnosis)
    let mut rich_hist = history.clone();
    for i in 0..12 {
        rich_hist.push_net_probe(
            crate::state::NetProbeSample {
                gateway_rtt_ms: Some(2.4 + (i % 3) as f32 * 0.2),
                wan_rtt_ms: Some(20.8 + (i % 4) as f32 * 0.5),
                gateway_attempted: true,
                wan_attempted: true,
                wifi_rssi_dbm: Some(-48 + (i % 2)),
                wifi_noise_dbm: Some(-90),
                wifi_tx_mbps: Some(1080),
            },
            Some("64.71.255.204"),
        );
    }
    let mut desk_term = Terminal::new(TestBackend::new(140, 44)).unwrap();
    let desk_wifi_ctx = NetModalContext {
        tab: NetModalTab::WifiDevices,
        history: &rich_hist,
        chart_expanded: false,
        wifi: Some(&sample_wifi),
        devices: &sample_devs,
        scanned: true,
        scanning: false,
        topology: None,
        selected_topo: 0,
        topo_scanning: false,
        bluetooth: Some(&sample_bt),
        bt_scanning: false,
        io_devices: Some(&sample_io),
        io_scanning: false,
        io_monitor: None,
        lang: Lang::Zh,
        toast: None,
    };
    desk_term
        .draw(|f| {
            render_net_modal(
                f,
                f.area(),
                &snap,
                &mut net_ts,
                &mut dev_ts,
                &mut bt_ts,
                &mut io_ts,
                &desk_wifi_ctx,
                &theme,
                &mut hits,
            )
        })
        .unwrap();
    let desk_wifi_txt = buffer_to_text(desk_term.backend().buffer());
    println!("=== ZH DESKTOP NETWORK MODAL 140x44 ===\n{}", desk_wifi_txt);
    for needle in [
        "Wi-Fi 与链路状态",
        "实时网络监控图表",
        "网络流畅极佳",
        "本机(en1)",
        "网关 10.0.0.1",
        "外网 64.71.255.204",
        "↓↑ 实时流量",
        "⇄ 延迟 (ms)",
        "22.3ms",
        "〰 Wi-Fi 信号",
        "-30",
        "-90",
        "[g]网卡与端口",
        "[z]放大图表",
    ] {
        assert!(
            desk_wifi_txt.contains(needle),
            "Desktop 140x44 Wi-Fi & Topology modal missing '{}':\n{}",
            needle,
            desk_wifi_txt
        );
    }

    // Verify zoomed chart mode (`[z]`) and WAN packet-loss diagnosis when router is OK
    let mut loss_hist = rich_hist.clone();
    for _ in 0..8 {
        loss_hist.push_net_probe(
            crate::state::NetProbeSample {
                gateway_rtt_ms: Some(2.5),
                wan_rtt_ms: None,
                gateway_attempted: true,
                wan_attempted: true,
                wifi_rssi_dbm: Some(-48),
                wifi_noise_dbm: Some(-90),
                wifi_tx_mbps: Some(1080),
            },
            Some("64.71.255.204"),
        );
    }
    let zoom_loss_ctx = NetModalContext {
        history: &loss_hist,
        chart_expanded: true,
        ..desk_wifi_ctx
    };
    desk_term
        .draw(|f| {
            render_net_modal(
                f,
                f.area(),
                &snap,
                &mut net_ts,
                &mut dev_ts,
                &mut bt_ts,
                &mut io_ts,
                &zoom_loss_ctx,
                &theme,
                &mut hits,
            )
        })
        .unwrap();
    let zoom_txt = buffer_to_text(desk_term.backend().buffer());
    assert!(
        zoom_txt.contains("外网断流/丢包") && zoom_txt.contains("Wi-Fi 路由器正常"),
        "Expected WAN packet loss pinpointing router OK, got:\n{}",
        zoom_txt
    );

    // Verify background Wi-Fi/ARP re-scan (`scanned: true, scanning: true`) NEVER flickers or hides the device panel
    let empty_rescan_ctx = NetModalContext {
        devices: &[],
        scanned: true,
        scanning: true,
        chart_expanded: false,
        ..desk_wifi_ctx
    };
    desk_term
        .draw(|f| {
            render_net_modal(
                f,
                f.area(),
                &snap,
                &mut net_ts,
                &mut dev_ts,
                &mut bt_ts,
                &mut io_ts,
                &empty_rescan_ctx,
                &theme,
                &mut hits,
            )
        })
        .unwrap();
    let rescan_txt = buffer_to_text(desk_term.backend().buffer());
    assert!(
        !rescan_txt.contains("扫描中…") && !rescan_txt.contains("正在读取系统 ARP 活跃设备"),
        "Background re-scan after initial scan must not flash scanning placeholder:\n{}",
        rescan_txt
    );

    // Verify Home Network Topology modal renders cleanly on BOTH 140x44 desktop and 42x40 mobile
    let sample_topo = crate::state::HomeNetworkTopology {
        ssid: Some("HomeWiFi".to_string()),
        interface: "en1".to_string(),
        subnet_cidr: "10.0.0.0/24".to_string(),
        local_ip: "10.0.0.83".to_string(),
        gateway_ip: Some("10.0.0.1".to_string()),
        dns_servers: vec!["64.71.255.204".to_string()],
        wan_target: Some("64.71.255.204".to_string()),
        wan_rtt_ms: Some(18.5),
        scan_duration_ms: 820,
        scanned_at: "16:45:00".to_string(),
        nodes: vec![
            crate::state::LanTopologyNode {
                ip: "10.0.0.1".to_string(),
                mac: "80:da:c2:a1:7f:5b".to_string(),
                interface: "en1".to_string(),
                hostname: None,
                device_model: None,
                role: crate::state::LanNodeRole::Gateway,
                rtt_ms: Some(3.8),
                is_self: false,
                is_gateway: true,
                is_private_mac: false,
                open_ports: vec![crate::state::LanServiceInfo {
                    port: 80,
                    protocol: "TCP".to_string(),
                    label: "HTTP".to_string(),
                    detail: None,
                }],
                mdns_services: vec![],
                discovery_source: "ARP+ICMP+TCP".to_string(),
            },
            crate::state::LanTopologyNode {
                ip: "10.0.0.83".to_string(),
                mac: "c6:86:03:cb:3b:48".to_string(),
                interface: "en1".to_string(),
                hostname: Some("nova.local".to_string()),
                device_model: None,
                role: crate::state::LanNodeRole::ThisMac,
                rtt_ms: Some(0.1),
                is_self: true,
                is_gateway: false,
                is_private_mac: false,
                open_ports: vec![],
                mdns_services: vec![],
                discovery_source: "ARP+mDNS".to_string(),
            },
            crate::state::LanTopologyNode {
                ip: "10.0.0.210".to_string(),
                mac: "90:9b:6f:17:a4:a5".to_string(),
                interface: "en1".to_string(),
                hostname: Some("rwang-ltm.local".to_string()),
                device_model: Some("Mac16,1".to_string()),
                role: crate::state::LanNodeRole::AppleDevice,
                rtt_ms: Some(4.2),
                is_self: false,
                is_gateway: false,
                is_private_mac: false,
                open_ports: vec![
                    crate::state::LanServiceInfo {
                        port: 5000,
                        protocol: "TCP".to_string(),
                        label: "AirTunes/AirPlay".to_string(),
                        detail: Some("AirTunes/865.7.1".to_string()),
                    },
                    crate::state::LanServiceInfo {
                        port: 62077,
                        protocol: "TCP".to_string(),
                        label: "Apple Sync".to_string(),
                        detail: None,
                    },
                ],
                mdns_services: vec!["AirPlay".to_string(), "Apple Companion".to_string()],
                discovery_source: "ARP+ICMP+mDNS+TCP".to_string(),
            },
        ],
    };
    let topo_ctx = NetModalContext {
        tab: NetModalTab::Topology,
        topology: Some(&sample_topo),
        selected_topo: 2,
        topo_scanning: false,
        ..desk_wifi_ctx
    };
    desk_term
        .draw(|f| {
            render_net_modal(
                f,
                f.area(),
                &snap,
                &mut net_ts,
                &mut dev_ts,
                &mut bt_ts,
                &mut io_ts,
                &topo_ctx,
                &theme,
                &mut hits,
            )
        })
        .unwrap();
    let desk_topo_txt = buffer_to_text(desk_term.backend().buffer());
    for needle in [
        "全屋家庭网络拓扑扫描图",
        "10.0.0.0/24",
        "64.71.255.204",
        "10.0.0.1",
        "rwang-ltm",
        "AirTunes/865.7.1",
        ":5000",
        "Apple Companion",
        "[r]全网扫描",
    ] {
        assert!(
            desk_topo_txt.contains(needle),
            "Desktop topology modal missing '{}':\n{}",
            needle,
            desk_topo_txt
        );
    }

    let mut mob_term = Terminal::new(TestBackend::new(42, 40)).unwrap();
    mob_term
        .draw(|f| {
            render_net_modal(
                f,
                f.area(),
                &snap,
                &mut net_ts,
                &mut dev_ts,
                &mut bt_ts,
                &mut io_ts,
                &topo_ctx,
                &theme,
                &mut hits,
            )
        })
        .unwrap();
    let mob_topo_txt = buffer_to_text(mob_term.backend().buffer());
    for needle in ["10.0.0.1", "10.0.0.83", "10.0.0.210", "rwang-ltm", ":5000"] {
        assert!(
            mob_topo_txt.contains(needle),
            "Mobile 42x40 topology modal missing '{}':\n{}",
            needle,
            mob_topo_txt
        );
    }

    // Verify Live I/O Interface Monitor (OWC 1M2 80G style external TB/USB4 NVMe enclosure)
    let mut hist_arr = [(0.0f64, 0.0f64); crate::state::HISTORY_LEN];
    for (i, slot) in hist_arr.iter_mut().enumerate().skip(20) {
        *slot = (
            (3_800 + (i * 35) % 800) as f64 * 1024.0 * 1024.0,
            (2_900 + (i * 25) % 600) as f64 * 1024.0 * 1024.0,
        );
    }
    let sample_mon = crate::state::IoMonitorViewData {
        device_name: "OWC Express 1M2 80G".to_string(),
        vendor_name: Some("Samsung Electronics".to_string()),
        firmware_rev: Some("4B2QGXA7".to_string()),
        serial_number: Some("S73ZNX0W123456".to_string()),
        kind_label: "硬盘".to_string(),
        transport: "TB/PCIe".to_string(),
        link_spec: "80 Gbps".to_string(),
        bsd_name: Some("disk4".to_string()),
        is_external: true,
        capacity_bytes: Some(4_000_000_000_000),
        is_waiting_for_device: false,
        is_network_fallback: false,
        show_layout: false,
        drive_layout: Some(crate::state::DriveLayoutInfo {
            controller_name: "Apple SSD Controller".to_string(),
            partition_scheme: "GPT (GUID Partition Table)".to_string(),
            block_size_bytes: 4096,
            total_bytes: 500_277_792_768,
            removable: false,
            ejectable: false,
            trim_supported: Some(true),
            partitions: vec![
                crate::state::DiskPartitionInfo {
                    bsd_name: "disk0s1".to_string(),
                    label: "iSCPreboot".to_string(),
                    size_bytes: 576_716_800,
                    content_type: "Apple_APFS_ISC".to_string(),
                    role_desc: "引导与安全固件".to_string(),
                    is_writable: true,
                },
                crate::state::DiskPartitionInfo {
                    bsd_name: "disk0s2".to_string(),
                    label: "Macintosh HD".to_string(),
                    size_bytes: 494_332_366_848,
                    content_type: "Apple_APFS".to_string(),
                    role_desc: "主系统与用户数据容器".to_string(),
                    is_writable: true,
                },
                crate::state::DiskPartitionInfo {
                    bsd_name: "disk0s3".to_string(),
                    label: "Recovery".to_string(),
                    size_bytes: 5_368_664_064,
                    content_type: "Apple_APFS_Recovery".to_string(),
                    role_desc: "恢复模式".to_string(),
                    is_writable: true,
                },
            ],
        }),
        read_bps: 5_200.0 * 1024.0 * 1024.0,
        write_bps: 4_100.0 * 1024.0 * 1024.0,
        peak_read_bps: 6_100.0 * 1024.0 * 1024.0,
        peak_write_bps: 5_300.0 * 1024.0 * 1024.0,
        total_read_bytes: 120_000_000_000,
        total_write_bytes: 85_000_000_000,
        read_iops: 145_000.0,
        write_iops: 98_000.0,
        avg_read_us: Some(115.0),
        avg_write_us: Some(165.0),
        errors: 0,
        retries: 0,
        smart: crate::state::NvmeSmartInfo {
            critical_warning: Some(0),
            temp_c: Some(48.0),
            sensors_c: [Some(44.0), Some(56.0), None, None, None, None, None, None],
            available_spare_pct: Some(100),
            spare_threshold_pct: Some(10),
            percentage_used: Some(0),
            health_pct: Some(100),
            read_tb: Some(1.24),
            written_tb: Some(0.86),
            host_read_cmds: Some(409_700),
            host_write_cmds: Some(309_690),
            controller_busy_mins: Some(2),
            power_cycles: Some(2),
            power_on_hours: Some(32),
            unsafe_shutdowns: Some(1),
            media_errors: Some(0),
            error_log_entries: Some(0),
            warning_temp_mins: Some(0),
            critical_temp_mins: Some(0),
        },
        nvme_specs: Some(crate::state::NvmeIdentifySpecs {
            pci_vendor_id: Some(0x15b7),
            ieee_oui: Some(0x001b44),
            controller_id: Some(1),
            nvme_version: Some("2.0".to_string()),
            num_namespaces: Some(1),
            max_transfer_pages: Some(256),
            warn_temp_c: Some(90),
            crit_temp_c: Some(94),
            fw_slots: Some(2),
            fw_no_reset: true,
            power_states: vec![
                crate::state::NvmePowerState {
                    state: 0,
                    operational: true,
                    max_watts: 8.00,
                    active_watts: Some(7.52),
                    idle_watts: None,
                    entry_lat_us: 0,
                    exit_lat_us: 0,
                },
                crate::state::NvmePowerState {
                    state: 3,
                    operational: false,
                    max_watts: 0.0450,
                    active_watts: None,
                    idle_watts: None,
                    entry_lat_us: 1500,
                    exit_lat_us: 8500,
                },
            ],
        }),
        internal_ssd_power_w: Some(0.45),
        power_state_cur: Some(2),
        power_state_max: Some(2),
        history_ordered: hist_arr,
    };
    let io_mon_ctx = NetModalContext {
        tab: NetModalTab::IoDevices,
        io_monitor: Some(&sample_mon),
        ..desk_wifi_ctx
    };
    desk_term
        .draw(|f| {
            render_net_modal(
                f,
                f.area(),
                &snap,
                &mut net_ts,
                &mut dev_ts,
                &mut bt_ts,
                &mut io_ts,
                &io_mon_ctx,
                &theme,
                &mut hits,
            )
        })
        .unwrap();
    let desk_mon_txt = buffer_to_text(desk_term.backend().buffer());
    for needle in [
        "OWC Express 1M2 80G",
        "Samsung Electronics",
        "4B2QGXA7",
        "disk4",
        "48.0°C · 正常",
        "S1 44°C · S2 56°C",
        "NVMe SMART",
        "100%",
        "备用 100% (≥10%)",
        "通电 32h · 2次 · 异常1 · 错0",
        "NVMe 2.0",
        "VID 0x15b7",
        "OUI 001b44",
        "256 Pages",
        "警告 90°C · 临界 94°C",
        "PS0 8.00W(活7.52W) · 2档",
        "命令 R:409.7k W:309.7k",
        "[z]清零峰值",
    ] {
        assert!(
            desk_mon_txt.contains(needle),
            "Desktop I/O monitor missing '{}':\n{}",
            needle,
            desk_mon_txt
        );
    }
    for removed in ["整机功耗", "单口瓦数", "18.50W"] {
        assert!(
            !desk_mon_txt.contains(removed),
            "Desktop I/O monitor should not contain '{}':\n{}",
            removed,
            desk_mon_txt
        );
    }

    mob_term
        .draw(|f| {
            render_net_modal(
                f,
                f.area(),
                &snap,
                &mut net_ts,
                &mut dev_ts,
                &mut bt_ts,
                &mut io_ts,
                &io_mon_ctx,
                &theme,
                &mut hits,
            )
        })
        .unwrap();
    let mob_mon_txt = buffer_to_text(mob_term.backend().buffer());
    for needle in ["OWC Express 1M2 80G", "disk4", "48.0°C", "0.45W"] {
        assert!(
            mob_mon_txt.contains(needle),
            "Mobile 42x40 I/O monitor missing '{}':\n{}",
            needle,
            mob_mon_txt
        );
    }

    // Verify `[p]硬盘组成与分区` view renders cleanly on both 140x44 and 42x40
    let mut layout_mon = sample_mon.clone();
    layout_mon.show_layout = true;
    let layout_ctx = NetModalContext {
        tab: NetModalTab::IoDevices,
        io_monitor: Some(&layout_mon),
        ..desk_wifi_ctx
    };
    desk_term
        .draw(|f| {
            render_net_modal(
                f,
                f.area(),
                &snap,
                &mut net_ts,
                &mut dev_ts,
                &mut bt_ts,
                &mut io_ts,
                &layout_ctx,
                &theme,
                &mut hits,
            )
        })
        .unwrap();
    let desk_layout_txt = buffer_to_text(desk_term.backend().buffer());
    assert!(
        !desk_layout_txt.contains("─制造厂商"),
        "I/O summary border must not bleed behind monitor header:\n{}",
        desk_layout_txt
    );
    for needle in [
        "Apple SSD Controller",
        "硬盘规格与健康详情",
        "状态 正常",
        "异常断电",
        "数据错 0",
        "功耗档位",
        "0.0450W",
        "GPT",
        "disk0s1",
        "iSCPreboot",
        "disk0s2",
        "Macintosh HD",
        "disk0s3",
        "Recovery",
        "500.28 GB",
        "465.92 GiB",
        "0.12%",
        "98.81%",
        "1.07%",
        "[p]实时速率波形",
    ] {
        assert!(
            desk_layout_txt.contains(needle),
            "Desktop drive layout view missing '{}':\n{}",
            needle,
            desk_layout_txt
        );
    }

    mob_term
        .draw(|f| {
            render_net_modal(
                f,
                f.area(),
                &snap,
                &mut net_ts,
                &mut dev_ts,
                &mut bt_ts,
                &mut io_ts,
                &layout_ctx,
                &theme,
                &mut hits,
            )
        })
        .unwrap();
    let mob_layout_txt = buffer_to_text(mob_term.backend().buffer());
    for needle in ["Apple SSD Controller", "disk0s1", "disk0s2", "disk0s3"] {
        assert!(
            mob_layout_txt.contains(needle),
            "Mobile 42x40 drive layout view missing '{}':\n{}",
            needle,
            mob_layout_txt
        );
    }

    // Verify medium (88x30) responsive breakpoint renders cleanly without dropping key specs
    let mut med_term = Terminal::new(TestBackend::new(88, 30)).unwrap();
    med_term
        .draw(|f| {
            render_net_modal(
                f,
                f.area(),
                &snap,
                &mut net_ts,
                &mut dev_ts,
                &mut bt_ts,
                &mut io_ts,
                &layout_ctx,
                &theme,
                &mut hits,
            )
        })
        .unwrap();
    let med_layout_txt = buffer_to_text(med_term.backend().buffer());
    for needle in [
        "Apple SSD Controller",
        "disk0s1",
        "disk0s2",
        "disk0s3",
        "状态 正常",
        "功耗档位",
        "控制器与容量审计",
    ] {
        assert!(
            med_layout_txt.contains(needle),
            "Medium 88x30 drive layout view missing '{}':\n{}",
            needle,
            med_layout_txt
        );
    }

    // Verify English mode has zero leaked Chinese partition descriptions
    let en_layout_ctx = NetModalContext {
        tab: NetModalTab::IoDevices,
        io_monitor: Some(&layout_mon),
        lang: Lang::En,
        ..desk_wifi_ctx
    };
    desk_term
        .draw(|f| {
            render_net_modal(
                f,
                f.area(),
                &snap,
                &mut net_ts,
                &mut dev_ts,
                &mut bt_ts,
                &mut io_ts,
                &en_layout_ctx,
                &theme,
                &mut hits,
            )
        })
        .unwrap();
    let en_layout_txt = buffer_to_text(desk_term.backend().buffer());
    for needle in ["Boot & Security", "OS & User Data", "Recovery OS"] {
        assert!(
            en_layout_txt.contains(needle),
            "English drive layout missing '{}':\n{}",
            needle,
            en_layout_txt
        );
    }
    for leaked in ["引导", "系统与用户", "恢复模式", "恢复与急救"] {
        assert!(
            !en_layout_txt.contains(leaked),
            "English drive layout leaked Chinese '{}':\n{}",
            leaked,
            en_layout_txt
        );
    }

    // Verify 2x2 separate Fan Control charts (CPU, GPU, Combined, Fan Speed) + plain-language summary
    // on desktop 140x44, medium 96x34, and mobile 42x40.
    let mut fan_hist = TelemetryHistory::new();
    for step in 0..40 {
        let mut s = snap.clone();
        s.cpu.temp_c = Some(48.0 + (step as f32) * 0.55);
        s.gpu.temp_c = Some(45.0 + (step as f32) * 0.48);
        if let Some(f0) = s.fan.fans.get_mut(0) {
            f0.rpm = 1200.0 + (step as f32) * 45.0;
            f0.target_rpm = Some(1400.0 + (step as f32) * 40.0);
        }
        fan_hist.push(&s);
    }
    let game_telem = crate::state::FanGameTelemetry {
        raw_max_temp_c: Some(68.1),
        ema_temp_c: Some(65.8),
        raw_power_w: Some(36.0),
        ema_power_w: Some(34.5),
        power_ff_pct: 4,
        target_pct: 43,
        crossover_proc: Some("wine64-preloader".to_string()),
        engaged: true,
    };
    desk_term
        .draw(|f| {
            crate::ui::modals::render_fan_modal(
                f,
                f.area(),
                &snap,
                &fan_hist,
                1000,
                crate::state::FanControlMode::Game,
                80,
                None,
                None,
                Some(&game_telem),
                false,
                Lang::Zh,
                &theme,
                &mut hits,
            )
        })
        .unwrap();
    let desk_fan_txt = buffer_to_text(desk_term.backend().buffer());
    for needle in [
        "风扇与散热控制",
        "[1]",
        "● [2] 游戏",
        "● 接管中",
        "[3]",
        "[4]",
        "[-] 手动-10%",
        "[+] 手动+10%",
        "CPU 温度",
        "GPU 温度",
        "综合温度（控风扇依据）",
        "风扇转速",
        "-59s",
        "现在",
        "65.8°C",
        "34.5W",
        "FF +4%",
        "wine64-preloader",
        "工程参数",
    ] {
        assert!(
            desk_fan_txt.contains(needle),
            "Desktop Game fan modal missing '{}':\n{}",
            needle,
            desk_fan_txt
        );
    }
    assert!(!desk_fan_txt.contains("一句话看懂当前散热"), "Summary card should be removed:\n{}", desk_fan_txt);

    // Manual mode default hides engineering jargon; English routine echoes stay filtered in ZH.
    desk_term
        .draw(|f| {
            crate::ui::modals::render_fan_modal(
                f,
                f.area(),
                &snap,
                &fan_hist,
                1000,
                crate::state::FanControlMode::Manual(30),
                80,
                None,
                Some(("✓ Restored system Auto fan control", ToastKind::Success)),
                Some(&game_telem),
                false,
                Lang::Zh,
                &theme,
                &mut hits,
            )
        })
        .unwrap();
    let desk_manual_clean = buffer_to_text(desk_term.backend().buffer());
    assert!(desk_manual_clean.contains("● [4] 手动 30%"), "Missing active manual pill:\n{}", desk_manual_clean);
    assert!(desk_manual_clean.contains("[-] 减速-10%"), "Missing explicit minus control:\n{}", desk_manual_clean);
    assert!(desk_manual_clean.contains("[+] 加速+10%"), "Missing explicit plus control:\n{}", desk_manual_clean);
    assert!(desk_manual_clean.contains("[-]减少 / [+]增加"), "Missing fan chart +/- hint:\n{}", desk_manual_clean);
    assert!(desk_manual_clean.contains("距 92°C 还有"), "Missing headroom readout:\n{}", desk_manual_clean);
    assert!(desk_manual_clean.contains("余量 "), "Missing top-border conclusion badge:\n{}", desk_manual_clean);
    assert!(!desk_manual_clean.contains("Restored system Auto"), "Routine English echo leaked in ZH:\n{}", desk_manual_clean);
    assert!(!desk_manual_clean.contains("死区±3%"), "Engineering jargon should be hidden by default:\n{}", desk_manual_clean);

    desk_term
        .draw(|f| {
            crate::ui::modals::render_fan_modal(
                f,
                f.area(),
                &snap,
                &fan_hist,
                1000,
                crate::state::FanControlMode::Manual(30),
                80,
                None,
                None,
                Some(&game_telem),
                true,
                Lang::Zh,
                &theme,
                &mut hits,
            )
        })
        .unwrap();
    let desk_manual_diag = buffer_to_text(desk_term.backend().buffer());
    assert!(desk_manual_diag.contains("死区±3%/≥3s"), "Diagnostics strip missing when [d] toggled:\n{}", desk_manual_diag);
    assert!(desk_manual_diag.contains("收起参数"), "Toggle label should switch to 收起参数:\n{}", desk_manual_diag);

    // Boost confirmation dialog defaults to 70% and offers 70% / 80% / 90% / 100%
    desk_term
        .draw(|f| {
            crate::ui::modals::render_fan_modal(
                f,
                f.area(),
                &snap,
                &fan_hist,
                1000,
                crate::state::FanControlMode::Auto,
                70,
                Some(70),
                None,
                Some(&game_telem),
                false,
                Lang::Zh,
                &theme,
                &mut hits,
            )
        })
        .unwrap();
    let desk_boost_dlg = buffer_to_text(desk_term.backend().buffer());
    for needle in [
        "确认开启强冷模式？",
        "● [1] 70%(默认)",
        "[2] 80%",
        "[3] 90%",
        "[4] 100%",
        "确认开启 70%",
        "取消",
    ] {
        assert!(
            desk_boost_dlg.contains(needle),
            "Boost confirm dialog missing '{}':\n{}",
            needle,
            desk_boost_dlg
        );
    }

    let mut mid_term = Terminal::new(TestBackend::new(96, 34)).unwrap();
    mid_term
        .draw(|f| {
            crate::ui::modals::render_fan_modal(
                f,
                f.area(),
                &snap,
                &fan_hist,
                1000,
                crate::state::FanControlMode::Auto,
                70,
                None,
                None,
                Some(&game_telem),
                false,
                Lang::En,
                &theme,
                &mut hits,
            )
        })
        .unwrap();
    let mid_fan_txt = buffer_to_text(mid_term.backend().buffer());
    for needle in ["CPU Temp", "GPU Temp", "Combined Temp", "Fan Speed", "[1]", "[2]", "[3]", "[4]", "-59s", "Now", "Diagnostics"] {
        assert!(
            mid_fan_txt.contains(needle),
            "Medium 96x34 Smart fan modal missing '{}':\n{}",
            needle,
            mid_fan_txt
        );
    }
    assert!(!mid_fan_txt.contains("现在"), "EN fan modal leaked Chinese '现在':\n{}", mid_fan_txt);

    mob_term
        .draw(|f| {
            crate::ui::modals::render_fan_modal(
                f,
                f.area(),
                &snap,
                &fan_hist,
                1000,
                crate::state::FanControlMode::Game,
                80,
                None,
                None,
                Some(&game_telem),
                false,
                Lang::Zh,
                &theme,
                &mut hits,
            )
        })
        .unwrap();
    let mob_fan_txt = buffer_to_text(mob_term.backend().buffer());
    assert!(
        mob_fan_txt.contains("[2]游戏"),
        "Mobile 42x40 Game fan modal missing '[2]游戏':\n{}",
        mob_fan_txt
    );
}
