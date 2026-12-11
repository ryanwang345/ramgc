//! Read-only informational modals: global Help/Glossary (`[?]`) and OS/System overview (`[o]`).

use super::{modal_frame, modal_rect};
use crate::state::{format_gib, format_uptime, SystemSnapshot};
use crate::ui::actions::{button_bar_rows, render_button_bar, ActionButton, HitMap, UiAction};
use crate::ui::i18n::Lang;
use crate::ui::theme::Theme;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use ratatui::Frame;

/// Global [?] Beginner-Friendly Guide & Parameter Glossary (scrollable on mobile!)
pub fn render_help_modal(
    f: &mut Frame,
    area: Rect,
    scroll: u16,
    lang: Lang,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let popup = modal_rect(92, 88, area);
    let narrow = popup.width < 66;
    let title = if zh {
        if narrow {
            " 新手说明 (↑↓翻页) ".to_string()
        } else {
            " vitals 电脑管家 · 30秒上手指南与名词大白话 ".to_string()
        }
    } else if narrow {
        " vitals · Guide (↑↓ scroll) ".to_string()
    } else {
        " vitals · Complete Parameter Glossary & Shortcuts ".to_string()
    };
    let inner = modal_frame(f, popup, title, theme, hits);
    if inner.width == 0 || inner.height < 4 {
        return;
    }

    let btns = if zh {
        if narrow {
            [
                ActionButton { key: "[f]", label: "清内存", key_color: theme.green, action: UiAction::OpenRam },
                ActionButton { key: "[c]", label: "CPU", key_color: theme.blue, action: UiAction::OpenCpu },
                ActionButton { key: "[g]", label: "GPU", key_color: theme.teal, action: UiAction::OpenGpu },
                ActionButton { key: "[d]", label: "硬盘", key_color: theme.blue, action: UiAction::OpenDisk },
                ActionButton { key: "[n]", label: "网络", key_color: theme.blue, action: UiAction::OpenNet },
                ActionButton { key: "[l]", label: "EN", key_color: theme.amber, action: UiAction::ToggleLang },
                ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
            ]
        } else {
            [
                ActionButton { key: "[f]", label: "去清理内存", key_color: theme.green, action: UiAction::OpenRam },
                ActionButton { key: "[c]", label: "处理器", key_color: theme.blue, action: UiAction::OpenCpu },
                ActionButton { key: "[g]", label: "显卡", key_color: theme.teal, action: UiAction::OpenGpu },
                ActionButton { key: "[d]", label: "硬盘", key_color: theme.blue, action: UiAction::OpenDisk },
                ActionButton { key: "[n]", label: "网络", key_color: theme.blue, action: UiAction::OpenNet },
                ActionButton { key: "[l]", label: "EN", key_color: theme.amber, action: UiAction::ToggleLang },
                ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
            ]
        }
    } else if narrow {
        [
            ActionButton { key: "[f]", label: "RAM", key_color: theme.green, action: UiAction::OpenRam },
            ActionButton { key: "[c]", label: "CPU", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[g]", label: "GPU", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[d]", label: "Disk", key_color: theme.blue, action: UiAction::OpenDisk },
            ActionButton { key: "[n]", label: "Net", key_color: theme.blue, action: UiAction::OpenNet },
            ActionButton { key: "[l]", label: "中文", key_color: theme.amber, action: UiAction::ToggleLang },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    } else {
        [
            ActionButton { key: "[f]", label: "RAM FreeUp", key_color: theme.green, action: UiAction::OpenRam },
            ActionButton { key: "[c]", label: "CPU", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[g]", label: "GPU", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[d]", label: "Disk", key_color: theme.blue, action: UiAction::OpenDisk },
            ActionButton { key: "[n]", label: "Net", key_color: theme.blue, action: UiAction::OpenNet },
            ActionButton { key: "[l]", label: "中文", key_color: theme.amber, action: UiAction::ToggleLang },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    };
    let bar_h = button_bar_rows(inner.width, &btns).min((inner.height / 3).max(1));

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(4), Constraint::Length(bar_h)])
        .split(inner);

    let rows = if zh {
        vec![
            Line::from(Span::styled(
                "一、这个软件是干什么的？",
                Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(
                "vitals 是你的 Mac 轻量化体检与内存清理工具：一眼看清电脑卡不卡、热不热、谁最吃内存，并安全关闭或暂停不用的软件。",
                Style::default().fg(theme.text_primary),
            )),
            Line::from(""),
            Line::from(Span::styled(
                "二、电脑变卡时，最常用的 3 步清理：",
                Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
            )),
            Line::from(vec![
                Span::styled("  1. 点「RAM 内存」卡片（或按 f）：", Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                Span::styled("默认按软件合并，最占内存的排最前面", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  2. 选中想处理的软件：", Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                Span::styled("按 Enter 可看「这是什么」，点 [Space] 勾选", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  3. 安全释放内存：", Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD)),
                Span::styled("按 [k] 安全关闭（会二次确认），或按 [z] 暂时休眠（随时按 [R] 恢复）", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(""),
            Line::from(Span::styled(
                "三、安全保障（不会弄坏电脑！）",
                Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(
                "  · 带 [系统] 标记的是 macOS/终端/SSH 核心进程，程序会自动拦截，防止误关导致黑屏或断网。",
                Style::default().fg(theme.text_primary),
            )),
            Line::from(Span::styled(
                "  · 点击「安全关闭」或「强制结束」前都会弹出确认框，告知预计释放多少内存。",
                Style::default().fg(theme.text_muted),
            )),
            Line::from(""),
            Line::from(Span::styled(
                "四、常见名词大白话",
                Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
            )),
            Line::from(vec![
                Span::styled("  CPU 处理器   ", Style::default().fg(theme.text_primary)),
                Span::styled("电脑大脑繁忙度；温度 <65°C 凉爽，>82°C 偏热", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  GPU 显卡     ", Style::default().fg(theme.text_primary)),
                Span::styled("负责画面、视频剪辑和本地 AI 大模型推理", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  内存 充足/偏紧/告急 ", Style::default().fg(theme.text_primary)),
                Span::styled("告急或「借硬盘中」说明内存不够用，清掉大软件立刻流畅", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  后台残留     ", Style::default().fg(theme.text_primary)),
                Span::styled("关掉终端后遗留在后台偷吃内存的旧程序，通常可放心清理", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  AI / 虚机    ", Style::default().fg(theme.text_primary)),
                Span::styled("Ollama 等本地大模型或 Docker/虚拟机，不用时关闭最省内存", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  4 维排序     ", Style::default().fg(theme.text_primary)),
                Span::styled("清理页按 [s] 切换：内存占用 → CPU% → 磁盘I/O → 内存增长(ΔRAM)", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  终端命令     ", Style::default().fg(theme.text_primary)),
                Span::styled("终端支持 vitals info / doctor / record / config", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  中英切换     ", Style::default().fg(theme.text_primary)),
                Span::styled("随时按 [l] 在「通俗中文」和「极客英文」之间切换（自动保存配置）", Style::default().fg(theme.text_muted)),
            ]),
        ]
    } else {
        vec![
            Line::from(Span::styled(
                "CPU & System",
                Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
            )),
            Line::from(vec![
                Span::styled("  User / Sys / Idle  ", Style::default().fg(theme.text_primary)),
                Span::styled("App code % / XNU kernel syscall % / unused CPU % (host_processor_info)", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  P / E & Thermal    ", Style::default().fg(theme.text_primary)),
                Span::styled("Performance vs Efficiency cores & kernel thermal state (Nominal/Fair/Serious/Critical)", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  Load Avg & Uptime  ", Style::default().fg(theme.text_primary)),
                Span::styled("1m/5m/15m runnable task queue average & time since last macOS boot", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(Span::styled(
                "GPU (Apple Silicon Metal / IOAccelerator)",
                Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
            )),
            Line::from(vec![
                Span::styled("  Device / Ren / Til ", Style::default().fg(theme.text_primary)),
                Span::styled("Overall busy % / Fragment & Metal Compute (AI) % / Geometry TBDR Tiler %", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  GPU Mem & mGPU     ", Style::default().fg(theme.text_primary)),
                Span::styled("In-Use / Alloc unified memory pool; mGPU = homogeneous SIMD core clusters", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  PB / Split / Rec   ", Style::default().fg(theme.text_primary)),
                Span::styled("Tiler Parameter Buffer; SplitScene>0 = PB overflow; Recovery>0 = GPU reset", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(Span::styled(
                "RAM & Process Governance",
                Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
            )),
            Line::from(vec![
                Span::styled("  App / Wire / Comp  ", Style::default().fg(theme.text_primary)),
                Span::styled("Private app pages / non-swappable kernel RAM / compressed cold pages", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  Pressure & PO/s    ", Style::default().fg(theme.text_primary)),
                Span::styled("Kernel memory pressure (Normal/Warn/Critical); PageOut/s = active swapping", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  4-Way Sort & Insp  ", Style::default().fg(theme.text_primary)),
                Span::styled("[s] cycles RAM/CPU/Disk I/O/ΔRAM; [Enter] shows threads, FDs, Disk I/O, cwd & cmd", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  Footprint & Tags   ", Style::default().fg(theme.text_primary)),
                Span::styled("True physical footprint (ri_phys_footprint); [SYS] protected, [DEV], [AI], [VM], [ORPHAN], [FROZEN]", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(Span::styled(
                "Disk, Fan, Battery, Network & Pro CLI",
                Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
            )),
            Line::from(vec![
                Span::styled("  Disk & Volumes     ", Style::default().fg(theme.text_primary)),
                Span::styled("APFS & external mounted volumes, live R/W throughput, NAND SSD temp, Health & TBW", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  Fan & Power (W)    ", Style::default().fg(theme.text_primary)),
                Span::styled("AppleSMC live RPM (No fan on fanless Macs); system wattage & battery health", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  Net & Ports        ", Style::default().fg(theme.text_primary)),
                Span::styled("Active en* ↓/↑ rate, local IPv4, native libproc TCP LISTEN sockets (amber = LAN)", Style::default().fg(theme.text_muted)),
            ]),
            Line::from(vec![
                Span::styled("  Pro CLI            ", Style::default().fg(theme.text_primary)),
                Span::styled("CLI supports `vitals info`, `doctor`, `record`, `config`, `completions`", Style::default().fg(theme.text_muted)),
            ]),
        ]
    };

    f.render_widget(
        Paragraph::new(rows)
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0)),
        chunks[0],
    );
    render_button_bar(f, chunks[1], &btns, theme.text_muted, hits);
}


/// OS & System Overview modal (`[o]`): displays full OS, kernel, architecture, host, hardware,
/// session environment, boot time, and timezone consistently on both desktop and mobile screens.
pub fn render_system_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    scroll: u16,
    lang: Lang,
    theme: &Theme,
    hits: &mut HitMap,
) {
    let zh = lang.is_zh();
    let popup = modal_rect(86, 84, area);
    let narrow = popup.width < 64;
    let title = if zh {
        if narrow {
            format!(" 系统信息 · {} ", snap.os.hostname)
        } else {
            format!(" 操作系统与硬件基础信息 · {} ", snap.os.hostname)
        }
    } else if narrow {
        format!(" OS Info · {} ", snap.os.hostname)
    } else {
        format!(" OS & System Overview · {} ", snap.os.hostname)
    };
    let inner = modal_frame(f, popup, title, theme, hits);
    if inner.width == 0 || inner.height < 5 {
        return;
    }

    let btns = if zh {
        [
            ActionButton { key: "[c]", label: "CPU", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[g]", label: "GPU", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[f]", label: "内存", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[d]", label: "硬盘", key_color: theme.blue, action: UiAction::OpenDisk },
            ActionButton { key: "[n]", label: "网络", key_color: theme.blue, action: UiAction::OpenNet },
            ActionButton { key: "[Esc]", label: "返回", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    } else {
        [
            ActionButton { key: "[c]", label: "CPU", key_color: theme.blue, action: UiAction::OpenCpu },
            ActionButton { key: "[g]", label: "GPU", key_color: theme.teal, action: UiAction::OpenGpu },
            ActionButton { key: "[f]", label: "RAM", key_color: theme.blue, action: UiAction::OpenRam },
            ActionButton { key: "[d]", label: "Disk", key_color: theme.blue, action: UiAction::OpenDisk },
            ActionButton { key: "[n]", label: "Net", key_color: theme.blue, action: UiAction::OpenNet },
            ActionButton { key: "[Esc]", label: "Close", key_color: theme.blue, action: UiAction::CloseModal },
        ]
    };
    let bar_h = button_bar_rows(inner.width, &btns).min((inner.height / 2).max(1));

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(4), Constraint::Length(bar_h)])
        .split(inner);

    let os = &snap.os;
    let kv = |label_zh: &'static str, label_en: &'static str, val: String, val_color: Color| -> Line<'static> {
        let lbl = if zh { label_zh } else { label_en };
        Line::from(vec![
            Span::styled(
                format!("  {:<10}", lbl),
                Style::default().fg(theme.text_muted),
            ),
            Span::styled(val, Style::default().fg(val_color)),
        ])
    };

    let gpu_line = match snap.gpu.core_count {
        Some(c) => format!("{} ({} Core)", snap.gpu.chip_name, c),
        None => snap.gpu.chip_name.clone(),
    };
    let ram_line = format!(
        "{} / {} ({})",
        format_gib(snap.ram.used_bytes),
        format_gib(snap.ram.total_bytes),
        snap.ram.pressure.as_str()
    );
    let disk_line = format!(
        "{} ({:.1} / {:.1} GB)",
        snap.disk.volume_name,
        snap.disk.used_bytes as f64 / 1_000_000_000.0,
        snap.disk.total_bytes as f64 / 1_000_000_000.0
    );
    let net_line = format!("{} ({})", snap.net.local_ip, snap.net.primary_iface);
    let boot_line = format!(
        "{} ({} {})",
        os.boot_time_str,
        if zh { "已运行" } else { "Up" },
        format_uptime(snap.cpu.uptime_secs)
    );

    let rows = vec![
        Line::from(Span::styled(
            if zh { "一、操作系统与内核" } else { "1. Operating System & Kernel" },
            Style::default().fg(theme.blue).add_modifier(Modifier::BOLD),
        )),
        kv("系统版本", "OS", format!("{} ({})", os.os_name, os.os_build), theme.text_primary),
        kv("内核版本", "Kernel", os.kernel_version.clone(), theme.teal),
        kv("系统架构", "Arch", os.arch.clone(), theme.text_primary),
        kv("设备机型", "Model", os.model.clone(), theme.text_primary),
        kv("主机名称", "Host", os.hostname.clone(), theme.blue),
        Line::from(""),
        Line::from(Span::styled(
            if zh { "二、核心硬件摘要" } else { "2. Hardware Summary" },
            Style::default().fg(theme.teal).add_modifier(Modifier::BOLD),
        )),
        kv("处理器", "CPU", os.cpu_summary.clone(), theme.text_primary),
        kv("图形卡", "GPU", gpu_line, theme.text_primary),
        kv("物理内存", "RAM", ram_line, theme.blue),
        kv("主磁盘", "Disk", disk_line, theme.text_primary),
        kv("网络地址", "Network", net_line, theme.teal),
        Line::from(""),
        Line::from(Span::styled(
            if zh { "三、会话环境与时间" } else { "3. Session & Time" },
            Style::default().fg(theme.green).add_modifier(Modifier::BOLD),
        )),
        kv("当前用户", "User", os.username.clone(), theme.text_primary),
        kv("默认Shell", "Shell", os.shell.clone(), theme.text_muted),
        kv("终端环境", "Terminal", os.terminal.clone(), theme.text_muted),
        kv("开机时间", "Booted", boot_line, theme.text_primary),
        kv("系统时区", "Timezone", os.timezone.clone(), theme.text_muted),
        Line::from(""),
        Line::from(Span::styled(
            if zh { "四、参数说明" } else { "4. OS Parameter Guide" },
            Style::default().fg(theme.amber).add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            if zh {
                "  · 内核 (Kernel)：操作系统最底层核心（macOS 为 XNU/Darwin，Linux 服务器为 Linux 内核）。"
            } else {
                "  · Kernel: Core OS layer managing CPU, VM & drivers (Darwin/XNU on macOS, Linux kernel on servers)."
            },
            Style::default().fg(theme.text_muted),
        )),
        Line::from(Span::styled(
            if zh {
                "  · 架构 (Arch)：CPU 指令集架构（Apple Silicon / ARM64 服务器为 arm64/aarch64，传统 PC/云服务器为 x86_64）。"
            } else {
                "  · Arch: CPU ISA (arm64/aarch64 on Apple Silicon & ARM servers; x86_64 on Intel/AMD servers)."
            },
            Style::default().fg(theme.text_muted),
        )),
        Line::from(Span::styled(
            if zh {
                "  · 快捷命令：终端直接运行 `vitals info` 或 `vitals info --json` 可秒出本页信息。"
            } else {
                "  · CLI tip: Run `vitals info` or `vitals info --json` for instant OS & host telemetry."
            },
            Style::default().fg(theme.text_muted),
        )),
    ];

    f.render_widget(
        Paragraph::new(rows)
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0)),
        chunks[0],
    );
    render_button_bar(f, chunks[1], &btns, theme.text_muted, hits);
}
