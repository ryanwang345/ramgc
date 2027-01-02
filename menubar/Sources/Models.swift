import Foundation

// MARK: - Root Snapshot (matches `vitals --json` / `vitals --stream`)

struct VitalsSnapshot: Codable, Sendable {
    let os: OsInfo?
    let cpu: CpuInfo
    let gpu: GpuInfo
    let disk: DiskInfo
    let ram: RamInfo
    let battery: BatteryInfo?
    let system_power_watts: Double?
    let fan: FanSection?
    let net: NetInfo
    let top_processes: [ProcessItem]?
    let listening_ports: [PortItem]?
}

struct OsInfo: Codable, Sendable {
    let os_name: String
    let hostname: String
    let model: String
    let cpu_summary: String
    let total_ram_bytes: UInt64
}

struct CpuInfo: Codable, Sendable {
    let chip_name: String
    let user_pct: Double
    let system_pct: Double
    let idle_pct: Double
    let temp_c: Double?
    let power_watts: Double?
    let thermal_state: String
    let core_count: Int
    let p_core_count: Int
    let e_core_count: Int
    let load_avg: [Double]
    let uptime_secs: UInt64
    let per_core_pct: [Double]?

    var totalPct: Double {
        max(0, min(100, user_pct + system_pct))
    }
}

struct GpuInfo: Codable, Sendable {
    let chip_name: String
    let core_count: Int
    let die_core_slots: Int?
    let mgpu_count: Int?
    let gp_count: Int?
    let gpu_gen: Int?
    let metal_plugin: String?
    let core_masks: [UInt32]?
    let device_pct: Double
    let render_pct: Double
    let tiler_pct: Double
    let temp_c: Double?
    let power_watts: Double?
    let in_use_mem_bytes: UInt64
    let alloc_mem_bytes: UInt64
    let pb_size_bytes: UInt64?
    let tiled_scene_bytes: UInt64?
    let split_scene_count: Int?
    let recovery_count: Int?
    let last_submit_pid: Int?
}

struct DiskInfo: Codable, Sendable {
    let volume_name: String
    let used_bytes: UInt64
    let total_bytes: UInt64
    let read_bytes_per_sec: Double
    let write_bytes_per_sec: Double
    let internal_read_bytes_per_sec: Double?
    let internal_write_bytes_per_sec: Double?
    let external_read_bytes_per_sec: Double?
    let external_write_bytes_per_sec: Double?
    let ssd_temp_c: Double?
    let external_ssd_temp_c: Double?
    let external_ssd_health_pct: Int?
    let ssd_power_watts: Double?
    let ssd_health_pct: Int?
    let ssd_tbw_tb: Double?
    let smart_status: String?
    let volumes: [VolumeInfo]
}

struct VolumeInfo: Codable, Sendable, Identifiable {
    let name: String
    let mount_point: String
    let fs_type: String
    let used_bytes: UInt64
    let total_bytes: UInt64
    let is_internal: Bool

    var id: String { mount_point }
    var usedFraction: Double {
        guard total_bytes > 0 else { return 0 }
        return min(1, max(0, Double(used_bytes) / Double(total_bytes)))
    }
}

struct RamInfo: Codable, Sendable {
    let used_bytes: UInt64
    let total_bytes: UInt64
    let app_bytes: UInt64
    let wired_bytes: UInt64
    let compressed_bytes: UInt64
    let swap_used_bytes: UInt64
    let swap_total_bytes: UInt64
    let pageins_per_sec: Double?
    let pageouts_per_sec: Double?
    let decompressions_per_sec: Double?
    let pressure: String

    var usedFraction: Double {
        guard total_bytes > 0 else { return 0 }
        return min(1, max(0, Double(used_bytes) / Double(total_bytes)))
    }
}

struct BatteryInfo: Codable, Sendable {
    let pct: Double?
    let charging: Bool?
    let power_watts: Double?
}

struct FanSection: Codable, Sendable {
    let fans: [FanItem]
}

struct FanItem: Codable, Sendable, Identifiable {
    let index: Int
    let rpm: Double
    let min_rpm: Double
    let max_rpm: Double
    let target_rpm: Double
    let duty_pct: Double
    let power_watts: Double?
    let manual_mode: Bool

    var id: Int { index }
}

struct NetInterfaceItem: Codable, Sendable, Identifiable {
    let name: String
    let ipv4: String?
    let rx_bytes: UInt64
    let tx_bytes: UInt64
    let is_up: Bool

    var id: String { name }
}

struct NetInfo: Codable, Sendable {
    let down_bytes_per_sec: Double
    let up_bytes_per_sec: Double
    let local_ip: String
    let primary_iface: String
    let interfaces: [NetInterfaceItem]?
}

struct ProcessItem: Codable, Sendable, Identifiable {
    let pid: Int
    let name: String
    let app_group: String
    let phys_footprint: UInt64
    let cpu_pct: Double

    var id: Int { pid }
}

struct PortItem: Codable, Sendable, Identifiable {
    let port: Int
    let process_name: String
    let pid: Int

    var id: String { "\(pid)-\(port)" }
}

// MARK: - Formatting Helpers

enum Fmt {
    static func bytesGB(_ bytes: UInt64) -> String {
        let gb = Double(bytes) / 1_073_741_824.0
        return String(format: "%.1fG", gb)
    }

    static func decimalStorage(_ bytes: UInt64) -> String {
        let tb = Double(bytes) / 1_000_000_000_000.0
        if tb >= 1.0 { return String(format: "%.1fT", tb) }
        let gb = Double(bytes) / 1_000_000_000.0
        return String(format: "%.1fG", gb)
    }

    static func rate(_ bps: Double) -> String {
        if bps < 1024 { return String(format: "%.0fB", bps) }
        let kb = bps / 1024.0
        if kb < 1024 { return String(format: "%.1fK", kb) }
        let mb = kb / 1024.0
        if mb < 1024 { return String(format: "%.1fM", mb) }
        return String(format: "%.1fG", mb / 1024.0)
    }

    static func uptime(_ secs: UInt64, zh: Bool) -> String {
        let days = secs / 86_400
        let hrs = (secs % 86_400) / 3_600
        let mins = (secs % 3_600) / 60
        if days > 0 { return zh ? "\(days)天 \(hrs)时" : "\(days)d \(hrs)h" }
        if hrs > 0 { return zh ? "\(hrs)时 \(mins)分" : "\(hrs)h \(mins)m" }
        return zh ? "\(mins)分" : "\(mins)m"
    }

    static func temp(_ c: Double?) -> String {
        guard let c else { return "--°C" }
        return String(format: "%.1f°C", c)
    }

    static func watts(_ w: Double?) -> String {
        guard let w else { return "--W" }
        return String(format: "%.1fW", w)
    }

    static func autoBytes(_ bytes: UInt64) -> String {
        let kb = 1024.0
        let mb = kb * 1024.0
        let gb = mb * 1024.0
        let tb = gb * 1024.0
        let b = Double(bytes)
        if b >= tb { return String(format: "%.2f TB", b / tb) }
        if b >= gb { return String(format: "%.2f GB", b / gb) }
        if b >= mb { return String(format: "%.2f MB", b / mb) }
        if b >= kb { return String(format: "%.2f KB", b / kb) }
        return "\(bytes) B"
    }
}

// MARK: - Preferences

enum BarDisplayMode: String, CaseIterable {
    case compact
    case detailed
    case thermal
    case iconOnly

    func label(zh: Bool) -> String {
        switch (self, zh) {
        case (.compact, true): return "精简"
        case (.compact, false): return "Compact"
        case (.detailed, true): return "全能"
        case (.detailed, false): return "Full"
        case (.thermal, true): return "散热"
        case (.thermal, false): return "Thermal"
        case (.iconOnly, true): return "仅图标"
        case (.iconOnly, false): return "Icon"
        }
    }
}

enum HudStyle: String, CaseIterable {
    case strip
    case card

    func label(zh: Bool) -> String {
        switch (self, zh) {
        case (.strip, true): return "横条"
        case (.strip, false): return "Strip"
        case (.card, true): return "卡片"
        case (.card, false): return "Card"
        }
    }
}

enum ActiveDetail: Equatable {
    case overview
    case cpu
    case gpu
    case ram
    case fanPower
    case ioNet
    case processes
}

struct GroupedProcess {
    let name: String
    let bytes: UInt64
    let cpuPct: Double
    let count: Int
    let children: [ProcessItem]
}

struct CachedTopApp: Codable, Sendable {
    let name: String
    let bytes: UInt64
    let cpuPct: Double
    let count: Int
}
