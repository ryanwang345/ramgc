import AppKit
import Foundation

private final class StreamWorkerBox: @unchecked Sendable {
    private let lock = NSLock()
    private var process: Process?
    private var pipe: Pipe?
    private var buffer = Data()
    private var generation: UInt64 = 0

    func begin() -> (UInt64, Process, Pipe) {
        stopLocked()
        lock.lock()
        defer { lock.unlock() }
        generation &+= 1
        let gen = generation
        let proc = Process()
        let outPipe = Pipe()
        process = proc
        pipe = outPipe
        buffer.removeAll(keepingCapacity: true)
        return (gen, proc, outPipe)
    }

    func isCurrent(_ gen: UInt64) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return generation == gen
    }

    func appendAndExtractLatestLine(_ chunk: Data, gen: UInt64) -> Data? {
        lock.lock()
        defer { lock.unlock() }
        guard generation == gen else { return nil }
        buffer.append(chunk)
        var latest: Data?
        while let nl = buffer.firstIndex(of: 0x0A) {
            if nl > buffer.startIndex {
                latest = buffer.subdata(in: buffer.startIndex..<nl)
            }
            buffer.removeSubrange(buffer.startIndex...nl)
        }
        if buffer.count > 1024 * 1024 {
            buffer.removeAll(keepingCapacity: false)
        }
        return latest
    }

    func stop() {
        stopLocked()
    }

    private func stopLocked() {
        lock.lock()
        generation &+= 1
        let oldPipe = pipe
        let oldProc = process
        pipe = nil
        process = nil
        buffer.removeAll(keepingCapacity: false)
        lock.unlock()

        oldPipe?.fileHandleForReading.readabilityHandler = nil
        try? oldPipe?.fileHandleForReading.close()
        if let proc = oldProc, proc.isRunning {
            proc.terminate()
        }
    }
}

final class MonitorService {
    var snapshot: VitalsSnapshot?
    var errorMessage: String?

    var cpuHistory: [Float] = []
    var perCoreHistory: [[Float]] = []
    var gpuHistory: [Float] = []
    var gpuRenderHistory: [Float] = []
    var gpuTilerHistory: [Float] = []
    var ramHistory: [Float] = []
    var powerHistory: [Float] = []
    var netDownHistory: [Float] = []
    var netUpHistory: [Float] = []
    var diskReadHistory: [Float] = []
    var diskWriteHistory: [Float] = []
    var extReadHistory: [Float] = []
    var extWriteHistory: [Float] = []

    var onUpdate: (() -> Void)?
    var onHudChanged: (() -> Void)?

    var popoverOpen: Bool = false {
        didSet {
            guard oldValue != popoverOpen else { return }
            if !popoverOpen {
                // Drop cached process list immediately when popover closes to reclaim heap
                cachedProcesses = []
            }
            startStreaming()
        }
    }

    private(set) var cachedProcesses: [ProcessItem] = []
    /// Tiny (< 500 B) snapshot of the last Top 5 groups (persisted in UserDefaults) so Overview
    /// always mounts all 5 rows on frame 0 with zero mid-open rebuild or height jump.
    private(set) var lastTop5: [GroupedProcess] = []
    private static let lastTop5DefaultsKey = "vitals.lastTop5"

    var displayMode: BarDisplayMode {
        didSet {
            UserDefaults.standard.set(displayMode.rawValue, forKey: "vitals.displayMode")
            onUpdate?()
        }
    }
    var refreshInterval: Double {
        didSet {
            UserDefaults.standard.set(refreshInterval, forKey: "vitals.refreshInterval")
            startStreaming()
        }
    }
    var useChinese: Bool {
        didSet {
            UserDefaults.standard.set(useChinese, forKey: "vitals.useChinese")
            onUpdate?()
            onHudChanged?()
        }
    }
    var hudEnabled: Bool {
        didSet {
            UserDefaults.standard.set(hudEnabled, forKey: "vitals.hudEnabled")
            onHudChanged?()
        }
    }
    var hudStyle: HudStyle {
        didSet {
            UserDefaults.standard.set(hudStyle.rawValue, forKey: "vitals.hudStyle")
            onHudChanged?()
        }
    }
    var hudOpacity: Double {
        didSet {
            UserDefaults.standard.set(hudOpacity, forKey: "vitals.hudOpacity")
            onHudChanged?()
        }
    }
    var hudClickThrough: Bool {
        didSet {
            UserDefaults.standard.set(hudClickThrough, forKey: "vitals.hudClickThrough")
            onHudChanged?()
        }
    }

    private let maxHistory = 36
    private let worker = StreamWorkerBox()
    private let vitalsPath: String?
    private var currentIncludesProcs = false

    init() {
        let d = UserDefaults.standard
        let savedMode = d.string(forKey: "vitals.displayMode") ?? BarDisplayMode.compact.rawValue
        self.displayMode = BarDisplayMode(rawValue: savedMode) ?? .compact
        let savedInterval = d.double(forKey: "vitals.refreshInterval")
        self.refreshInterval = savedInterval > 0 ? savedInterval : 1.0
        self.useChinese = d.object(forKey: "vitals.useChinese") != nil ? d.bool(forKey: "vitals.useChinese") : true
        self.hudEnabled = d.bool(forKey: "vitals.hudEnabled")
        let savedHudStyle = d.string(forKey: "vitals.hudStyle") ?? HudStyle.strip.rawValue
        self.hudStyle = HudStyle(rawValue: savedHudStyle) ?? .strip
        let savedOpacity = d.double(forKey: "vitals.hudOpacity")
        self.hudOpacity = savedOpacity >= 0.2 ? min(1.0, savedOpacity) : 0.85
        self.hudClickThrough = d.object(forKey: "vitals.hudClickThrough") != nil ? d.bool(forKey: "vitals.hudClickThrough") : false
        if let rawTop = d.data(forKey: Self.lastTop5DefaultsKey),
           let decoded = try? JSONDecoder().decode([CachedTopApp].self, from: rawTop) {
            self.lastTop5 = decoded.prefix(5).map {
                GroupedProcess(name: $0.name, bytes: $0.bytes, cpuPct: $0.cpuPct, count: $0.count, children: [])
            }
        }
        self.vitalsPath = Self.locateVitalsBinary()
        startStreaming()
    }

    func shutdown() {
        worker.stop()
    }

    static func locateVitalsBinary() -> String? {
        let fm = FileManager.default
        let bundled = Bundle.main.bundleURL.appendingPathComponent("Contents/MacOS/vitals").path
        if fm.isExecutableFile(atPath: bundled) { return bundled }
        for c in [NSHomeDirectory() + "/.cargo/bin/vitals", "/opt/homebrew/bin/vitals", "/usr/local/bin/vitals"] {
            if fm.isExecutableFile(atPath: c) { return c }
        }
        return nil
    }

    var menuBarText: String {
        guard let snap = snapshot else { return "Vitals" }
        switch displayMode {
        case .iconOnly:
            return ""
        case .compact:
            return "\(Fmt.temp(snap.cpu.temp_c)) · \(Fmt.bytesGB(snap.ram.used_bytes))"
        case .thermal:
            let rpm = String(format: "%.1f", snap.fan?.fans.first?.rpm ?? 0)
            return "\(Fmt.temp(snap.cpu.temp_c)) · \(rpm) RPM"
        case .detailed:
            let cpu = String(format: "%.1f%%", snap.cpu.totalPct)
            return "CPU \(cpu) \(Fmt.temp(snap.cpu.temp_c)) · \(Fmt.bytesGB(snap.ram.used_bytes)) · ↓\(Fmt.rate(snap.net.down_bytes_per_sec)) ↑\(Fmt.rate(snap.net.up_bytes_per_sec))"
        }
    }

    func filteredGroupedProcesses(query: String, sortByCpu: Bool) -> [GroupedProcess] {
        Self.groupProcesses(cachedProcesses, query: query, sortByCpu: sortByCpu)
    }

    private static func groupProcesses(_ procs: [ProcessItem], query: String, sortByCpu: Bool) -> [GroupedProcess] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let filtered = q.isEmpty ? procs : procs.filter {
            $0.name.lowercased().contains(q)
                || $0.app_group.lowercased().contains(q)
                || String($0.pid).contains(q)
        }
        var buckets: [String: (UInt64, Double, [ProcessItem])] = [:]
        for p in filtered {
            let key = p.app_group.isEmpty ? p.name : p.app_group
            var cur = buckets[key] ?? (0, 0, [])
            cur.0 += p.phys_footprint
            cur.1 += p.cpu_pct
            cur.2.append(p)
            buckets[key] = cur
        }
        return buckets.map { key, val in
            let kids = val.2.sorted {
                sortByCpu ? ($0.cpu_pct != $1.cpu_pct ? $0.cpu_pct > $1.cpu_pct : $0.phys_footprint > $1.phys_footprint) : ($0.phys_footprint > $1.phys_footprint)
            }
            return GroupedProcess(name: key, bytes: val.0, cpuPct: val.1, count: val.2.count, children: kids)
        }.sorted {
            if sortByCpu && $0.cpuPct != $1.cpuPct { return $0.cpuPct > $1.cpuPct }
            return $0.bytes > $1.bytes
        }
    }

    func startStreaming() {
        guard let path = vitalsPath else {
            worker.stop()
            errorMessage = useChinese ? "未找到 vitals 二进制文件" : "vitals binary not found"
            onUpdate?()
            return
        }
        let includeProcs = popoverOpen
        currentIncludesProcs = includeProcs
        let intervalMs = max(250, Int((refreshInterval * 1000.0).rounded()))
        let (gen, proc, outPipe) = worker.begin()
        proc.executableURL = URL(fileURLWithPath: path)
        var args = ["--stream", "--interval", "\(intervalMs)"]
        if !includeProcs {
            args.append("--no-procs")
        }
        proc.arguments = args
        proc.standardOutput = outPipe
        proc.standardError = FileHandle.nullDevice
        proc.qualityOfService = .utility

        let box = worker
        outPipe.fileHandleForReading.readabilityHandler = { [weak self] handle in
            autoreleasepool {
                let data = handle.availableData
                if data.isEmpty {
                    handle.readabilityHandler = nil
                    return
                }
                guard let line = box.appendAndExtractLatestLine(data, gen: gen) else { return }
                let decoder = JSONDecoder()
                guard let snap = try? decoder.decode(VitalsSnapshot.self, from: line) else { return }
                DispatchQueue.main.async { [weak self] in
                    guard let self, self.worker.isCurrent(gen) else { return }
                    self.applySnapshot(snap)
                }
            }
        }

        proc.terminationHandler = { _ in
            outPipe.fileHandleForReading.readabilityHandler = nil
        }

        do {
            try proc.run()
            errorMessage = nil
        } catch {
            outPipe.fileHandleForReading.readabilityHandler = nil
            errorMessage = error.localizedDescription
            onUpdate?()
        }
    }

    func refreshNow() {
        startStreaming()
    }

    private func applySnapshot(_ snap: VitalsSnapshot) {
        errorMessage = nil
        snapshot = snap
        if currentIncludesProcs, let procs = snap.top_processes {
            cachedProcesses = procs
            let top5 = Array(Self.groupProcesses(procs, query: "", sortByCpu: false).prefix(5))
            lastTop5 = top5
            let compact = top5.map { CachedTopApp(name: $0.name, bytes: $0.bytes, cpuPct: $0.cpuPct, count: $0.count) }
            if let encoded = try? JSONEncoder().encode(compact) {
                UserDefaults.standard.set(encoded, forKey: Self.lastTop5DefaultsKey)
            }
        }
        push(&cpuHistory, Float(snap.cpu.totalPct))
        if popoverOpen {
            if let cores = snap.cpu.per_core_pct {
                if perCoreHistory.count != cores.count {
                    perCoreHistory = Array(repeating: [], count: cores.count)
                }
                for (idx, pct) in cores.enumerated() {
                    push(&perCoreHistory[idx], Float(pct))
                }
            }
        }
        push(&gpuHistory, Float(snap.gpu.device_pct))
        push(&gpuRenderHistory, Float(snap.gpu.render_pct))
        push(&gpuTilerHistory, Float(snap.gpu.tiler_pct))
        push(&ramHistory, Float(snap.ram.usedFraction * 100.0))
        push(&powerHistory, Float(snap.system_power_watts ?? snap.cpu.power_watts ?? 0))
        push(&netDownHistory, Float(snap.net.down_bytes_per_sec / 1024.0))
        push(&netUpHistory, Float(snap.net.up_bytes_per_sec / 1024.0))
        push(&diskReadHistory, Float((snap.disk.internal_read_bytes_per_sec ?? snap.disk.read_bytes_per_sec) / 1_048_576.0))
        push(&diskWriteHistory, Float((snap.disk.internal_write_bytes_per_sec ?? snap.disk.write_bytes_per_sec) / 1_048_576.0))
        push(&extReadHistory, Float((snap.disk.external_read_bytes_per_sec ?? 0) / 1_048_576.0))
        push(&extWriteHistory, Float((snap.disk.external_write_bytes_per_sec ?? 0) / 1_048_576.0))
        onUpdate?()
    }

    private func push(_ arr: inout [Float], _ value: Float) {
        arr.append(value)
        if arr.count > maxHistory {
            arr.removeFirst(arr.count - maxHistory)
        }
    }

    func openInTerminal(commandArgs: String = "") {
        guard let path = vitalsPath else { return }
        let suffix = commandArgs.isEmpty ? "" : " \(commandArgs)"
        let scriptPath = "/tmp/vitals-launch.command"
        let escaped = path.replacingOccurrences(of: "'", with: "'\\''")
        let body = "#!/bin/sh\nexec '\(escaped)'\(suffix)\n"
        do {
            try body.write(toFile: scriptPath, atomically: true, encoding: .utf8)
            try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: scriptPath)
        } catch {
            return
        }
        let scriptURL = URL(fileURLWithPath: scriptPath)
        let ws = NSWorkspace.shared
        // Prefer user's iTerm2 if installed; otherwise fall back to macOS Terminal.app.
        // Using a .command file via NSWorkspace avoids AppleScript TCC (-1743) blocks completely.
        let candidates = [
            "/Applications/iTerm.app",
            "/System/Applications/Utilities/Terminal.app",
        ]
        for appPath in candidates where FileManager.default.fileExists(atPath: appPath) {
            let appURL = URL(fileURLWithPath: appPath)
            let cfg = NSWorkspace.OpenConfiguration()
            cfg.activates = true
            ws.open([scriptURL], withApplicationAt: appURL, configuration: cfg) { _, _ in }
            return
        }
        ws.open(scriptURL)
    }
}
