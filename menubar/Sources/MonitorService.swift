import AppKit
import Foundation
import SwiftUI

enum ActiveDetail: Equatable {
    case overview
    case cpu
    case gpu
    case ram
    case fanPower
    case ioNet
    case processes
}

struct GroupedProcess: Identifiable, Sendable {
    let name: String
    let bytes: UInt64
    let cpuPct: Double
    let count: Int
    let children: [ProcessItem]
    var id: String { name }
}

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

    func appendAndExtractLines(_ chunk: Data, gen: UInt64) -> [Data] {
        lock.lock()
        defer { lock.unlock() }
        guard generation == gen else { return [] }
        buffer.append(chunk)
        var lines: [Data] = []
        while let nl = buffer.firstIndex(of: 0x0A) {
            let line = buffer.prefix(upTo: nl)
            if !line.isEmpty {
                lines.append(Data(line))
            }
            buffer.removeSubrange(...nl)
        }
        // Guard against runaway memory if malformed stdout lacks newlines
        if buffer.count > 2 * 1024 * 1024 {
            buffer.removeAll(keepingCapacity: false)
        }
        return lines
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
        buffer.removeAll(keepingCapacity: true)
        lock.unlock()

        oldPipe?.fileHandleForReading.readabilityHandler = nil
        try? oldPipe?.fileHandleForReading.close()
        if let proc = oldProc, proc.isRunning {
            proc.terminate()
        }
    }
}

@MainActor
final class MonitorService: ObservableObject {
    @Published var snapshot: VitalsSnapshot?
    @Published var errorMessage: String?
    @Published var isRefreshing: Bool = false
    @Published var showSettings: Bool = false
    @Published var activeDetail: ActiveDetail = .overview
    @Published var processSearchQuery: String = "" {
        didSet {
            if oldValue != processSearchQuery {
                processPage = 0
            }
        }
    }
    @Published var processPage: Int = 0
    @Published var processSortByCpu: Bool = false {
        didSet {
            if oldValue != processSortByCpu {
                processPage = 0
            }
        }
    }
    @Published var expandedProcessGroup: String? = nil
    @Published var cpuHistory: [Double] = []
    @Published var perCoreHistory: [[Double]] = []
    @Published var gpuHistory: [Double] = []
    @Published var gpuRenderHistory: [Double] = []
    @Published var gpuTilerHistory: [Double] = []
    @Published var ramHistory: [Double] = []
    @Published var powerHistory: [Double] = []
    @Published var netDownHistory: [Double] = []
    @Published var netUpHistory: [Double] = []
    @Published var diskReadHistory: [Double] = []
    @Published var diskWriteHistory: [Double] = []

    @Published var displayMode: BarDisplayMode {
        didSet { UserDefaults.standard.set(displayMode.rawValue, forKey: "vitals.displayMode") }
    }
    @Published var refreshInterval: Double {
        didSet {
            UserDefaults.standard.set(refreshInterval, forKey: "vitals.refreshInterval")
            startStreaming()
        }
    }
    @Published var useChinese: Bool {
        didSet { UserDefaults.standard.set(useChinese, forKey: "vitals.useChinese") }
    }

    private let maxHistory = 40
    private let worker = StreamWorkerBox()
    private var fallbackTimer: Timer?
    private var inFlightFallback = false
    private let vitalsPath: String?
    private var terminateObserver: NSObjectProtocol?

    init() {
        let savedMode = UserDefaults.standard.string(forKey: "vitals.displayMode") ?? BarDisplayMode.compact.rawValue
        self.displayMode = BarDisplayMode(rawValue: savedMode) ?? .compact
        let savedInterval = UserDefaults.standard.double(forKey: "vitals.refreshInterval")
        // Default 1.0s to match `vitals` CLI continuous cadence (now zero fork/exec overhead!)
        self.refreshInterval = savedInterval > 0 ? savedInterval : 1.0
        if UserDefaults.standard.object(forKey: "vitals.useChinese") != nil {
            self.useChinese = UserDefaults.standard.bool(forKey: "vitals.useChinese")
        } else {
            self.useChinese = true
        }
        self.vitalsPath = Self.locateVitalsBinary()

        terminateObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.willTerminateNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                self?.shutdown()
            }
        }

        startStreaming()
    }

    deinit {
        if let obs = terminateObserver {
            NotificationCenter.default.removeObserver(obs)
        }
        worker.stop()
        fallbackTimer?.invalidate()
    }

    func shutdown() {
        fallbackTimer?.invalidate()
        fallbackTimer = nil
        worker.stop()
    }

    static func locateVitalsBinary() -> String? {
        let fm = FileManager.default
        let bundled = Bundle.main.bundleURL
            .appendingPathComponent("Contents/MacOS/vitals")
            .path
        if fm.isExecutableFile(atPath: bundled) { return bundled }

        let candidates = [
            NSHomeDirectory() + "/.cargo/bin/vitals",
            "/opt/homebrew/bin/vitals",
            "/usr/local/bin/vitals",
        ]
        return candidates.first { fm.isExecutableFile(atPath: $0) }
    }

    var menuBarText: String {
        guard let snap = snapshot else {
            return "Vitals"
        }
        switch displayMode {
        case .iconOnly:
            return ""
        case .compact:
            let temp = Fmt.temp(snap.cpu.temp_c)
            let ram = Fmt.bytesGB(snap.ram.used_bytes)
            return "\(temp) · \(ram)"
        case .thermal:
            let temp = Fmt.temp(snap.cpu.temp_c)
            let rpm = Int((snap.fan?.fans.first?.rpm ?? 0).rounded())
            return "\(temp) · \(rpm) RPM"
        case .detailed:
            let cpu = String(format: "%.0f%%", snap.cpu.totalPct)
            let temp = Fmt.temp(snap.cpu.temp_c)
            let ram = Fmt.bytesGB(snap.ram.used_bytes)
            let dn = Fmt.rate(snap.net.down_bytes_per_sec)
            let up = Fmt.rate(snap.net.up_bytes_per_sec)
            return "CPU \(cpu) \(temp) · \(ram) · ↓\(dn) ↑\(up)"
        }
    }

    var topGroupedProcesses: [GroupedProcess] {
        Array(filteredGroupedProcesses(query: "").prefix(5))
    }

    func filteredGroupedProcesses(query: String, sortByCpu: Bool = false) -> [GroupedProcess] {
        guard let procs = snapshot?.top_processes else { return [] }
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let filtered: [ProcessItem]
        if q.isEmpty {
            filtered = procs
        } else {
            filtered = procs.filter { p in
                p.name.lowercased().contains(q)
                    || p.app_group.lowercased().contains(q)
                    || String(p.pid).contains(q)
            }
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
        return buckets
            .map { key, val in
                let sortedKids = val.2.sorted {
                    sortByCpu ? ($0.cpu_pct != $1.cpu_pct ? $0.cpu_pct > $1.cpu_pct : $0.phys_footprint > $1.phys_footprint) : ($0.phys_footprint > $1.phys_footprint)
                }
                return GroupedProcess(name: key, bytes: val.0, cpuPct: val.1, count: val.2.count, children: sortedKids)
            }
            .sorted {
                if sortByCpu && $0.cpuPct != $1.cpuPct {
                    return $0.cpuPct > $1.cpuPct
                }
                return $0.bytes > $1.bytes
            }
    }

    // MARK: - Zero-Fork Persistent NDJSON Streaming

    func startStreaming() {
        fallbackTimer?.invalidate()
        fallbackTimer = nil
        guard let path = vitalsPath else {
            worker.stop()
            errorMessage = useChinese ? "未找到 vitals 二进制文件" : "vitals binary not found"
            return
        }

        let intervalMs = max(250, Int((refreshInterval * 1000.0).rounded()))
        let (gen, proc, outPipe) = worker.begin()
        proc.executableURL = URL(fileURLWithPath: path)
        proc.arguments = ["--stream", "--interval", "\(intervalMs)"]
        proc.standardOutput = outPipe
        proc.standardError = FileHandle.nullDevice
        proc.qualityOfService = .utility

        let box = worker
        let decoder = JSONDecoder()

        outPipe.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            if data.isEmpty {
                // EOF — worker terminated
                handle.readabilityHandler = nil
                return
            }
            let lines = box.appendAndExtractLines(data, gen: gen)
            guard !lines.isEmpty, let latestLine = lines.last else { return }
            guard let snap = try? decoder.decode(VitalsSnapshot.self, from: latestLine) else { return }
            Task { @MainActor [weak self] in
                guard let self, self.worker.isCurrent(gen) else { return }
                self.applySnapshot(snap)
            }
        }

        proc.terminationHandler = { [weak self] finished in
            outPipe.fileHandleForReading.readabilityHandler = nil
            Task { @MainActor [weak self] in
                guard let self, self.worker.isCurrent(gen) else { return }
                if finished.terminationStatus != 0 {
                    // Older external `vitals` without `--stream`: degrade gracefully to one-shot polling
                    self.startFallbackPolling()
                } else {
                    self.errorMessage = nil
                }
            }
        }

        do {
            try proc.run()
            errorMessage = nil
        } catch {
            outPipe.fileHandleForReading.readabilityHandler = nil
            errorMessage = error.localizedDescription
            startFallbackPolling()
        }
    }

    func refreshNow() {
        // Restarting stream gives immediate fresh reading; or run one-shot if fallback mode is active
        if fallbackTimer != nil {
            pollOnceFallback()
        } else {
            isRefreshing = true
            startStreaming()
            Task { @MainActor [weak self] in
                try? await Task.sleep(nanoseconds: 350_000_000)
                self?.isRefreshing = false
            }
        }
    }

    private func startFallbackPolling() {
        fallbackTimer?.invalidate()
        pollOnceFallback()
        fallbackTimer = Timer.scheduledTimer(withTimeInterval: max(1.0, refreshInterval), repeats: true) { [weak self] _ in
            Task { @MainActor in
                self?.pollOnceFallback()
            }
        }
    }

    private func pollOnceFallback() {
        guard !inFlightFallback, let path = vitalsPath else { return }
        inFlightFallback = true
        isRefreshing = true
        Task { [weak self] in
            let result = await Task.detached(priority: .utility) {
                Self.fetchSnapshotOnce(binaryPath: path)
            }.value
            guard let self else { return }
            self.inFlightFallback = false
            self.isRefreshing = false
            switch result {
            case .success(let snap):
                self.applySnapshot(snap)
            case .failure(let err):
                self.errorMessage = err.localizedDescription
            }
        }
    }

    private func applySnapshot(_ snap: VitalsSnapshot) {
        self.errorMessage = nil
        self.isRefreshing = false
        self.snapshot = snap
        self.push(&self.cpuHistory, snap.cpu.totalPct)
        if let cores = snap.cpu.per_core_pct {
            if self.perCoreHistory.count != cores.count {
                self.perCoreHistory = Array(repeating: [], count: cores.count)
            }
            for (idx, pct) in cores.enumerated() {
                self.push(&self.perCoreHistory[idx], pct)
            }
        }
        self.push(&self.gpuHistory, snap.gpu.device_pct)
        self.push(&self.gpuRenderHistory, snap.gpu.render_pct)
        self.push(&self.gpuTilerHistory, snap.gpu.tiler_pct)
        self.push(&self.ramHistory, snap.ram.usedFraction * 100.0)
        self.push(&self.powerHistory, snap.system_power_watts ?? snap.cpu.power_watts ?? 0)
        self.push(&self.netDownHistory, snap.net.down_bytes_per_sec / 1024.0)
        self.push(&self.netUpHistory, snap.net.up_bytes_per_sec / 1024.0)
        self.push(&self.diskReadHistory, snap.disk.read_bytes_per_sec / 1_048_576.0)
        self.push(&self.diskWriteHistory, snap.disk.write_bytes_per_sec / 1_048_576.0)
    }

    private func push(_ arr: inout [Double], _ value: Double) {
        arr.append(value)
        if arr.count > maxHistory {
            arr.removeFirst(arr.count - maxHistory)
        }
    }

    private nonisolated static func fetchSnapshotOnce(binaryPath: String) -> Result<VitalsSnapshot, Error> {
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: binaryPath)
        proc.arguments = ["--json"]
        let outPipe = Pipe()
        let errPipe = Pipe()
        proc.standardOutput = outPipe
        proc.standardError = errPipe
        do {
            try proc.run()
            let data = outPipe.fileHandleForReading.readDataToEndOfFile()
            let errData = errPipe.fileHandleForReading.readDataToEndOfFile()
            proc.waitUntilExit()
            guard proc.terminationStatus == 0 else {
                let msg = String(data: errData, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? "exit \(proc.terminationStatus)"
                return .failure(NSError(domain: "VitalsMenu", code: Int(proc.terminationStatus), userInfo: [NSLocalizedDescriptionKey: msg]))
            }
            let snap = try JSONDecoder().decode(VitalsSnapshot.self, from: data)
            return .success(snap)
        } catch {
            return .failure(error)
        }
    }

    func openInTerminal(commandArgs: String = "") {
        guard let path = vitalsPath else { return }
        let escaped = path.replacingOccurrences(of: "\"", with: "\\\"")
        let suffix = commandArgs.isEmpty ? "" : " \(commandArgs)"
        let script = """
        tell application "Terminal"
            activate
            do script "\\"\(escaped)\\"\(suffix)"
        end tell
        """
        if let apple = NSAppleScript(source: script) {
            var err: NSDictionary?
            apple.executeAndReturnError(&err)
        }
    }

    func revealVitalsInFinder() {
        guard let path = vitalsPath else { return }
        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)])
    }
}
