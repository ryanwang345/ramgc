use crate::state::{MemoryPressure, SystemSnapshot};
use crate::ui::actions::{ProcFilterPreset, UiAction};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Zh,
    En,
}

impl Lang {
    pub fn toggle(self) -> Self {
        match self {
            Lang::Zh => Lang::En,
            Lang::En => Lang::Zh,
        }
    }

    pub fn is_zh(self) -> bool {
        matches!(self, Lang::Zh)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthLevel {
    Good,
    Warn,
    Hot,
}

/// Produce a single-line plain-language health summary so beginners immediately know
/// whether their Mac is healthy or what to click next.
pub fn diagnose_health(snap: &SystemSnapshot, narrow: bool, lang: Lang) -> (String, HealthLevel, UiAction) {
    let cpu_total = snap.cpu.user_pct + snap.cpu.system_pct;
    let ram_pct = if snap.ram.total_bytes > 0 {
        (snap.ram.used_bytes as f64 / snap.ram.total_bytes as f64) * 100.0
    } else {
        0.0
    };
    let swapping = snap.ram.pageouts_per_sec >= 1.0;

    if snap.ram.pressure == MemoryPressure::Critical || (ram_pct >= 90.0 && swapping) {
        let msg = match (lang, narrow) {
            (Lang::Zh, true) => "内存告急 · 点[f]清理内存".to_string(),
            (Lang::Zh, false) => "内存较满，系统开始变卡 · 点击「内存」或按 [f] 一键释放".to_string(),
            (Lang::En, true) => "RAM Critical · Press [f]".to_string(),
            (Lang::En, false) => "Memory very full & swapping · Click RAM or press [f] to free up".to_string(),
        };
        return (msg, HealthLevel::Hot, UiAction::OpenRam);
    }

    if let Some(t) = snap.cpu.temp_c {
        if t >= 82.0 {
            let msg = match (lang, narrow) {
                (Lang::Zh, true) => format!("机身偏热 {:.0}°C · 点[c]查看", t),
                (Lang::Zh, false) => format!("机身温度偏高 ({:.0}°C)，有程序在满载运行 · 点「处理器」查看", t),
                (Lang::En, true) => format!("Running Hot {:.0}°C · [c]", t),
                (Lang::En, false) => format!("Mac is running hot ({:.0}°C) · Click CPU or press [c] to inspect", t),
            };
            return (msg, HealthLevel::Hot, UiAction::OpenCpu);
        }
    }

    if snap.ram.pressure == MemoryPressure::Warn || ram_pct >= 80.0 || swapping {
        let msg = match (lang, narrow) {
            (Lang::Zh, true) => "内存偏紧 · 点[f]可清理".to_string(),
            (Lang::Zh, false) => "内存占用偏高 · 可点击「内存」关闭不用的软件或后台残留".to_string(),
            (Lang::En, true) => "RAM Tight · [f] Free Up".to_string(),
            (Lang::En, false) => "Memory getting tight · Click RAM or press [f] to close unused apps".to_string(),
        };
        return (msg, HealthLevel::Warn, UiAction::OpenRam);
    }

    if cpu_total >= 80.0 {
        let msg = match (lang, narrow) {
            (Lang::Zh, true) => format!("CPU 较忙 {:.0}% · 点[c]查看", cpu_total),
            (Lang::Zh, false) => format!("处理器较忙 ({:.0}%) · 点击「处理器」或「内存」查看占用软件", cpu_total),
            (Lang::En, true) => format!("CPU Busy {:.0}% · [c]", cpu_total),
            (Lang::En, false) => format!("CPU busy ({:.0}%) · Click CPU or RAM to see active apps", cpu_total),
        };
        return (msg, HealthLevel::Warn, UiAction::OpenCpu);
    }

    let msg = match (lang, narrow) {
        (Lang::Zh, true) => "运行流畅 · 点任意卡片看详情".to_string(),
        (Lang::Zh, false) => "Mac 状态流畅 · 点「内存」清理占用，点 [?] 看新手说明".to_string(),
        (Lang::En, true) => "Smooth · Tap any card".to_string(),
        (Lang::En, false) => "Mac running smoothly · Click RAM to free memory, or [?] for Guide".to_string(),
    };
    (msg, HealthLevel::Good, UiAction::OpenRam)
}

pub fn pressure_label(p: MemoryPressure, lang: Lang) -> &'static str {
    match (lang, p) {
        (Lang::Zh, MemoryPressure::Normal) => "充足",
        (Lang::Zh, MemoryPressure::Warn) => "偏紧",
        (Lang::Zh, MemoryPressure::Critical) => "告急",
        (Lang::En, _) => p.as_str(),
    }
}

pub fn preset_label(p: ProcFilterPreset, narrow: bool, lang: Lang) -> &'static str {
    match (lang, narrow, p) {
        (Lang::Zh, false, ProcFilterPreset::All) => "全部",
        (Lang::Zh, false, ProcFilterPreset::Dev) => "开发",
        (Lang::Zh, false, ProcFilterPreset::Ai) => "AI模型",
        (Lang::Zh, false, ProcFilterPreset::Vm) => "虚拟机",
        (Lang::Zh, false, ProcFilterPreset::Orphan) => "后台残留",
        (Lang::Zh, false, ProcFilterPreset::Frozen) => "已休眠",
        (Lang::Zh, false, ProcFilterPreset::Ports) => "联网端口",
        (Lang::Zh, true, ProcFilterPreset::All) => "全部",
        (Lang::Zh, true, ProcFilterPreset::Dev) => "开发",
        (Lang::Zh, true, ProcFilterPreset::Ai) => "AI",
        (Lang::Zh, true, ProcFilterPreset::Vm) => "虚机",
        (Lang::Zh, true, ProcFilterPreset::Orphan) => "残留",
        (Lang::Zh, true, ProcFilterPreset::Frozen) => "休眠",
        (Lang::Zh, true, ProcFilterPreset::Ports) => "端口",
        (Lang::En, false, _) => p.label(),
        (Lang::En, true, _) => p.short_label(),
    }
}

/// Explain what a process is doing in friendly, everyday language for beginners.
#[allow(clippy::too_many_arguments)]
pub fn explain_process(
    name: &str,
    app_group: &str,
    is_protected: bool,
    is_ai: bool,
    is_vm: bool,
    is_orphan: bool,
    is_dev: bool,
    lang: Lang,
) -> &'static str {
    let lower_n = name.to_ascii_lowercase();
    let lower_g = app_group.to_ascii_lowercase();

    if is_protected {
        return match lang {
            Lang::Zh => "系统或终端核心进程（已自动保护，防止误关导致黑屏、卡死或 SSH 断连）",
            Lang::En => "Protected macOS/terminal core process (blocked to prevent crashes or disconnect)",
        };
    }

    if is_ai {
        return match lang {
            Lang::Zh => "本地 AI 大模型推理服务（常占数 GB 内存，不用时关闭或休眠可立刻释放大量内存）",
            Lang::En => "Local AI / LLM engine (uses large unified memory; safe to close or freeze when idle)",
        };
    }

    if is_vm {
        return match lang {
            Lang::Zh => "容器 / 虚拟机后台（Docker/OrbStack 等，不用时关闭可快速腾出数 GB 内存）",
            Lang::En => "Container / VM runtime (safe to close when not using Docker or virtual machines)",
        };
    }

    if lower_g.contains("chrome")
        || lower_g.contains("safari")
        || lower_g.contains("arc")
        || lower_g.contains("edge")
        || lower_g.contains("firefox")
        || lower_g.contains("brave")
    {
        return match lang {
            Lang::Zh => "网页浏览器及其标签页进程（关闭后可释放大量内存，重开一般会自动恢复标签页）",
            Lang::En => "Web browser & tab processes (safe to close to reclaim RAM; tabs can be restored)",
        };
    }

    if lower_g.contains("visual studio code")
        || lower_g.contains("cursor")
        || lower_g.contains("antigravity")
        || lower_g.contains("xcode")
        || lower_g.contains("intellij")
        || lower_g.contains("pycharm")
        || lower_g.contains("webstorm")
    {
        return match lang {
            Lang::Zh => "代码编辑器及其插件后台（未保存代码请先保存，安全关闭会通知它正常退出）",
            Lang::En => "Code editor & plugin helpers (save your files first; safe close exits gracefully)",
        };
    }

    if lower_n.contains("rust-analyzer")
        || lower_n.contains("tsserver")
        || lower_n.contains("clangd")
        || lower_n.contains("pyright")
        || lower_n.contains("gopls")
        || lower_n.contains("sourcekit")
    {
        return match lang {
            Lang::Zh => "代码补全与索引助手（内存飙升时可放心关闭，编辑器需要时会自动重建）",
            Lang::En => "IDE language server / indexer (safe to close when bloated; IDE restarts it as needed)",
        };
    }

    if is_orphan {
        return match lang {
            Lang::Zh => "后台残留程序（通常是关掉终端后遗留的旧服务，通常可放心关闭释放内存）",
            Lang::En => "Background orphan dev process (left behind after closing a terminal; usually safe to close)",
        };
    }

    if is_dev {
        return match lang {
            Lang::Zh => "开发运行环境 / 本地服务（如 Node/Python/编译任务，不调试时可关闭或先休眠）",
            Lang::En => "Developer runtime / local server (safe to close or freeze when not actively developing)",
        };
    }

    if lower_g.contains("wechat")
        || lower_g.contains("微信")
        || lower_g.contains("slack")
        || lower_g.contains("discord")
        || lower_g.contains("telegram")
        || lower_g.contains("feishu")
        || lower_g.contains("lark")
    {
        return match lang {
            Lang::Zh => "聊天通讯软件（暂时不用时可关闭，或按[z]休眠暂停耗电和内存占用）",
            Lang::En => "Messaging app (safe to close or freeze when you don't need live notifications)",
        };
    }

    match lang {
        Lang::Zh => "普通用户软件（点击「安全关闭」会通知它正常退出；不确定可先点「暂时休眠」）",
        Lang::En => "Regular user application (Safe Close exits gently; use Freeze if unsure)",
    }
}
