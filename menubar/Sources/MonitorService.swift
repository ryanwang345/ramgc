import AppKit
import Foundation
import SwiftUI

struct GroupedProcess: Identifiable, Sendable {
    let name: String
    let bytes: UInt64
    let count: Int
    var id: String { name }
}

@MainActor
final class MonitorService: ObservableObject {
    @Published var snapshot: VitalsSnapshot?
    @Published var errorMessage: String?
    @Published var isRefreshing: Bool = false
    @Published var showSettings: Bool = false
    @Published var cpuHistory: [Double] = []
    @Published var gpuHistory: [Double] = []
    @Published var ramHistory: [Double] = []
    @Published var powerHistory: [Double] = []

    @Published var displayMode: BarDisplayMode {
        didSet { UserDefaults.standard.set(displayMode.rawValue, forKey: "vitals.displayMode") }
    }
    @Published var refreshInterval: Double {
        didSet {
            UserDefaults.standard.set(refreshInterval, forKey: "vitals.refreshInterval")
            restartTimer()
        }
    }
    @Published var useChinese: Bool {
        didSet { UserDefaults.standard.set(useChinese, forKey: "vitals.useChinese") }
    }

    private let maxHistory = 40
    private var timer: Timer?
    private var inFlight = false
    private let vitalsPath: String?

    init() {
        let savedMode = UserDefaults.standard.string(forKey: "vitals.displayMode") ?? BarDisplayMode.compact.rawValue
        self.displayMode = BarDisplayMode(rawValue: savedMode) ?? .compact
        let savedInterval = UserDefaults.standard.double(forKey: "vitals.refreshInterval")
        self.refreshInterval = savedInterval > 0 ? savedInterval : 2.0
        if UserDefaults.standard.object(forKey: "vitals.useChinese") != nil {
            self.useChinese = UserDefaults.standard.bool(forKey: "vitals.useChinese")
        } else {
            self.useChinese = true
        }
        self.vitalsPath = Self.locateVitalsBinary()

        refreshNow()
        restartTimer()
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
            return useChinese ? "Vitals" : "Vitals"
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
        guard let procs = snapshot?.top_processes else { return [] }
        var buckets: [String: (UInt64, Int)] = [:]
        for p in procs {
            let key = p.app_group.isEmpty ? p.name : p.app_group
            let cur = buckets[key] ?? (0, 0)
            buckets[key] = (cur.0 + p.phys_footprint, cur.1 + 1)
        }
        return buckets
            .map { GroupedProcess(name: $0.key, bytes: $0.value.0, count: $0.value.1) }
            .sorted { $0.bytes > $1.bytes }
            .prefix(5)
            .map { $0 }
    }

    private func restartTimer() {
        timer?.invalidate()
        timer = Timer.scheduledTimer(withTimeInterval: refreshInterval, repeats: true) { [weak self] _ in
            Task { @MainActor in
                self?.refreshNow()
            }
        }
    }

    func refreshNow() {
        guard !inFlight else { return }
        guard let path = vitalsPath else {
            errorMessage = useChinese ? "未找到 vitals 二进制文件" : "vitals binary not found"
            return
        }
        inFlight = true
        isRefreshing = true

        Task { [weak self] in
            let result = await Task.detached(priority: .utility) {
                Self.fetchSnapshot(binaryPath: path)
            }.value
            guard let self else { return }
            self.inFlight = false
            self.isRefreshing = false
            switch result {
            case .success(let snap):
                self.errorMessage = nil
                self.snapshot = snap
                self.push(&self.cpuHistory, snap.cpu.totalPct)
                self.push(&self.gpuHistory, snap.gpu.device_pct)
                self.push(&self.ramHistory, snap.ram.usedFraction * 100.0)
                self.push(&self.powerHistory, snap.system_power_watts ?? snap.cpu.power_watts ?? 0)
            case .failure(let err):
                self.errorMessage = err.localizedDescription
            }
        }
    }

    private func push(_ arr: inout [Double], _ value: Double) {
        arr.append(value)
        if arr.count > maxHistory {
            arr.removeFirst(arr.count - maxHistory)
        }
    }

    private nonisolated static func fetchSnapshot(binaryPath: String) -> Result<VitalsSnapshot, Error> {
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

    func openInTerminal() {
        guard let path = vitalsPath else { return }
        let escaped = path.replacingOccurrences(of: "\"", with: "\\\"")
        let script = """
        tell application "Terminal"
            activate
            do script "\\"\(escaped)\\""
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
