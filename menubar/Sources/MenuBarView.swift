import SwiftUI

struct Sparkline: View {
    let values: [Double]
    let maxValue: Double
    let color: Color

    var body: some View {
        GeometryReader { geo in
            let w = geo.size.width
            let h = geo.size.height
            let cap = max(maxValue, values.max() ?? 1, 1)
            if values.count >= 2 {
                let step = w / CGFloat(values.count - 1)
                let pts = values.enumerated().map { idx, val -> CGPoint in
                    let norm = max(0, min(1, val / cap))
                    return CGPoint(x: CGFloat(idx) * step, y: h - (CGFloat(norm) * (h - 2)) - 1)
                }
                Path { path in
                    path.move(to: CGPoint(x: 0, y: h))
                    for pt in pts { path.addLine(to: pt) }
                    path.addLine(to: CGPoint(x: pts.last?.x ?? w, y: h))
                    path.closeSubpath()
                }
                .fill(
                    LinearGradient(
                        colors: [color.opacity(0.32), color.opacity(0.02)],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                )

                Path { path in
                    path.move(to: pts[0])
                    for pt in pts.dropFirst() { path.addLine(to: pt) }
                }
                .stroke(color, style: StrokeStyle(lineWidth: 1.5, lineCap: .round, lineJoin: .round))
            } else {
                Path { path in
                    path.move(to: CGPoint(x: 0, y: h - 2))
                    path.addLine(to: CGPoint(x: w, y: h - 2))
                }
                .stroke(color.opacity(0.25), lineWidth: 1)
            }
        }
    }
}

struct MetricTile: View {
    let title: String
    let value: String
    let subtitle: String
    let color: Color
    let history: [Double]
    let maxHistory: Double

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 5) {
                Circle()
                    .fill(color)
                    .frame(width: 6, height: 6)
                Text(title)
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(.secondary)
                Spacer()
                Text(subtitle)
                    .font(.system(size: 10, weight: .medium, design: .monospaced))
                    .foregroundStyle(.secondary)
            }

            Text(value)
                .font(.system(size: 19, weight: .bold, design: .rounded))
                .monospacedDigit()
                .foregroundStyle(.primary)

            Sparkline(values: history, maxValue: maxHistory, color: color)
                .frame(height: 22)
        }
        .padding(10)
        .background(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(.quaternary.opacity(0.45))
        )
    }
}

struct MenuBarPopoverView: View {
    @ObservedObject var monitor: MonitorService

    private var zh: Bool { monitor.useChinese }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            headerBar

            if let snap = monitor.snapshot {
                if monitor.showSettings {
                    settingsCard
                }

                // 2×2 Primary KPI Grid
                LazyVGrid(columns: [GridItem(.flexible(), spacing: 8), GridItem(.flexible(), spacing: 8)], spacing: 8) {
                    MetricTile(
                        title: "CPU",
                        value: String(format: "%.0f%%", snap.cpu.totalPct),
                        subtitle: "\(Fmt.temp(snap.cpu.temp_c)) · \(Fmt.watts(snap.cpu.power_watts))",
                        color: colorForTemp(snap.cpu.temp_c, defaultColor: .blue),
                        history: monitor.cpuHistory,
                        maxHistory: 100
                    )
                    MetricTile(
                        title: "GPU",
                        value: String(format: "%.0f%%", snap.gpu.device_pct),
                        subtitle: "\(Fmt.temp(snap.gpu.temp_c)) · \(Fmt.watts(snap.gpu.power_watts))",
                        color: .teal,
                        history: monitor.gpuHistory,
                        maxHistory: 100
                    )
                    MetricTile(
                        title: zh ? "内存" : "RAM",
                        value: "\(Fmt.bytesGB(snap.ram.used_bytes))",
                        subtitle: "/ \(Fmt.bytesGB(snap.ram.total_bytes))",
                        color: snap.ram.usedFraction > 0.85 ? .red : (snap.ram.usedFraction > 0.7 ? .orange : .purple),
                        history: monitor.ramHistory,
                        maxHistory: 100
                    )
                    let fan = snap.fan?.fans.first
                    MetricTile(
                        title: zh ? "风扇与功耗" : "Fan & Power",
                        value: fan.map { "\(Int($0.rpm.rounded())) RPM" } ?? Fmt.watts(snap.system_power_watts),
                        subtitle: fan.map { "\(Int($0.duty_pct.rounded()))% · \(Fmt.watts(snap.system_power_watts))" } ?? (zh ? "整机功耗" : "Total"),
                        color: (fan?.manual_mode == true) ? .orange : .green,
                        history: monitor.powerHistory,
                        maxHistory: 60
                    )
                }

                // Memory Breakdown Strip
                ramBreakdownBar(snap.ram)

                // Disks & External Drives + Network
                ioAndNetworkCard(snap)

                // Top Apps by Physical Memory
                if !monitor.topGroupedProcesses.isEmpty {
                    topProcessesCard
                }
            } else if let err = monitor.errorMessage {
                VStack(alignment: .leading, spacing: 6) {
                    Text(zh ? "采集失败" : "Telemetry Error")
                        .font(.headline)
                    Text(err)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(4)
                }
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 10).fill(.quaternary.opacity(0.45)))
            } else {
                HStack {
                    ProgressView().controlSize(.small)
                    Text(zh ? "正在读取硬件数据..." : "Sampling telemetry...")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, minHeight: 80)
            }

            Divider()

            footerBar
        }
        .padding(12)
        .frame(width: 348)
    }

    private var headerBar: some View {
        HStack(spacing: 8) {
            Image(systemName: "waveform.path.ecg")
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(.teal)

            VStack(alignment: .leading, spacing: 1) {
                Text(monitor.snapshot?.cpu.chip_name ?? "Vitals")
                    .font(.system(size: 13, weight: .semibold))
                if let snap = monitor.snapshot {
                    let host = snap.os?.hostname ?? "Mac"
                    let up = Fmt.uptime(snap.cpu.uptime_secs, zh: zh)
                    Text("\(host) · \(up)")
                        .font(.system(size: 10))
                        .foregroundStyle(.secondary)
                }
            }

            Spacer()

            if let thermal = monitor.snapshot?.cpu.thermal_state {
                let (label, color) = thermalBadge(thermal)
                HStack(spacing: 4) {
                    Circle().fill(color).frame(width: 6, height: 6)
                    Text(label)
                        .font(.system(size: 10, weight: .medium))
                        .foregroundStyle(color)
                }
                .padding(.horizontal, 7)
                .padding(.vertical, 3)
                .background(Capsule().fill(color.opacity(0.14)))
            }

            Button {
                monitor.refreshNow()
            } label: {
                Image(systemName: "arrow.clockwise")
                    .font(.system(size: 11, weight: .semibold))
            }
            .buttonStyle(.borderless)
            .help(zh ? "立即刷新" : "Refresh Now")

            Button {
                withAnimation(.easeInOut(duration: 0.16)) { monitor.showSettings.toggle() }
            } label: {
                Image(systemName: monitor.showSettings ? "gearshape.fill" : "gearshape")
                    .font(.system(size: 12))
            }
            .buttonStyle(.borderless)
            .help(zh ? "显示设置" : "Display Settings")
        }
    }

    private var settingsCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(zh ? "菜单栏显示" : "Menu Bar")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(.secondary)
                Spacer()
                Picker("", selection: $monitor.displayMode) {
                    ForEach(BarDisplayMode.allCases) { mode in
                        Text(mode.label(zh: zh)).tag(mode)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(width: 220)
            }
            HStack {
                Text(zh ? "刷新频率" : "Interval")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(.secondary)
                Spacer()
                Picker("", selection: $monitor.refreshInterval) {
                    Text("1s").tag(1.0)
                    Text("2s").tag(2.0)
                    Text("5s").tag(5.0)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(width: 120)

                Picker("", selection: $monitor.useChinese) {
                    Text("中").tag(true)
                    Text("EN").tag(false)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(width: 72)
            }
        }
        .padding(9)
        .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(.quaternary.opacity(0.55)))
    }

    private func ramBreakdownBar(_ ram: RamInfo) -> some View {
        let total = max(Double(ram.total_bytes), 1)
        let appFrac = Double(ram.app_bytes) / total
        let wiredFrac = Double(ram.wired_bytes) / total
        let compFrac = Double(ram.compressed_bytes) / total

        return VStack(alignment: .leading, spacing: 4) {
            GeometryReader { geo in
                let w = geo.size.width
                HStack(spacing: 1) {
                    Rectangle().fill(Color.blue).frame(width: max(0, w * appFrac))
                    Rectangle().fill(Color.orange).frame(width: max(0, w * wiredFrac))
                    Rectangle().fill(Color.purple).frame(width: max(0, w * compFrac))
                    Spacer(minLength: 0)
                }
                .background(Color.secondary.opacity(0.18))
                .clipShape(Capsule())
            }
            .frame(height: 6)

            HStack(spacing: 10) {
                legendDot(.blue, "\(zh ? "应用" : "App") \(Fmt.bytesGB(ram.app_bytes))")
                legendDot(.orange, "\(zh ? "系统" : "Wired") \(Fmt.bytesGB(ram.wired_bytes))")
                legendDot(.purple, "\(zh ? "压缩" : "Comp") \(Fmt.bytesGB(ram.compressed_bytes))")
                Spacer()
                if ram.swap_used_bytes > 0 {
                    Text("Swap \(Fmt.bytesGB(ram.swap_used_bytes))")
                        .font(.system(size: 10, design: .monospaced))
                        .foregroundStyle(.secondary)
                }
            }
        }
        .padding(.horizontal, 2)
    }

    private func ioAndNetworkCard(_ snap: VitalsSnapshot) -> some View {
        VStack(alignment: .leading, spacing: 7) {
            // Network row
            HStack(spacing: 6) {
                Image(systemName: "network")
                    .font(.system(size: 11))
                    .foregroundStyle(.teal)
                    .frame(width: 14)
                Text(snap.net.primary_iface)
                    .font(.system(size: 11, weight: .semibold))
                Text(snap.net.local_ip)
                    .font(.system(size: 10, design: .monospaced))
                    .foregroundStyle(.secondary)
                Spacer()
                Text("↓\(Fmt.rate(snap.net.down_bytes_per_sec))")
                    .font(.system(size: 11, weight: .medium, design: .monospaced))
                    .foregroundStyle(.teal)
                Text("↑\(Fmt.rate(snap.net.up_bytes_per_sec))")
                    .font(.system(size: 11, weight: .medium, design: .monospaced))
                    .foregroundStyle(.blue)
            }

            Divider().opacity(0.5)

            // Storage throughput & health
            HStack(spacing: 6) {
                Image(systemName: "internaldrive")
                    .font(.system(size: 11))
                    .foregroundStyle(.orange)
                    .frame(width: 14)
                Text(zh ? "存储速率" : "Disk I/O")
                    .font(.system(size: 11, weight: .semibold))
                if let temp = snap.disk.ssd_temp_c {
                    Text(Fmt.temp(temp))
                        .font(.system(size: 10, design: .monospaced))
                        .foregroundStyle(.secondary)
                }
                if let hp = snap.disk.ssd_health_pct {
                    Text("\(hp)%")
                        .font(.system(size: 10, weight: .medium, design: .monospaced))
                        .foregroundStyle(.green)
                }
                Spacer()
                Text("R \(Fmt.rate(snap.disk.read_bytes_per_sec))")
                    .font(.system(size: 11, weight: .medium, design: .monospaced))
                    .foregroundStyle(.green)
                Text("W \(Fmt.rate(snap.disk.write_bytes_per_sec))")
                    .font(.system(size: 11, weight: .medium, design: .monospaced))
                    .foregroundStyle(.orange)
            }

            // Mounted Volumes (internal + external SSDs)
            ForEach(snap.disk.volumes) { vol in
                HStack(spacing: 6) {
                    Image(systemName: vol.is_internal ? "macmini" : "externaldrive.fill")
                        .font(.system(size: 10))
                        .foregroundStyle(vol.is_internal ? Color.secondary : Color.orange)
                        .frame(width: 14)
                    Text(vol.name)
                        .font(.system(size: 11, weight: .medium))
                        .lineLimit(1)
                    Spacer()
                    ProgressView(value: vol.usedFraction)
                        .tint(vol.is_internal ? .teal : .orange)
                        .frame(width: 56)
                    Text("\(Fmt.decimalStorage(vol.used_bytes))/\(Fmt.decimalStorage(vol.total_bytes))")
                        .font(.system(size: 10, design: .monospaced))
                        .foregroundStyle(.secondary)
                        .frame(minWidth: 74, alignment: .trailing)
                }
            }
        }
        .padding(10)
        .background(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(.quaternary.opacity(0.45))
        )
    }

    private var topProcessesCard: some View {
        VStack(alignment: .leading, spacing: 5) {
            Text(zh ? "内存占用 Top 5" : "Top Memory Apps")
                .font(.system(size: 10, weight: .semibold))
                .foregroundStyle(.secondary)
                .padding(.bottom, 1)

            ForEach(monitor.topGroupedProcesses) { proc in
                HStack(spacing: 6) {
                    Text(proc.name)
                        .font(.system(size: 11))
                        .lineLimit(1)
                    if proc.count > 1 {
                        Text("×\(proc.count)")
                            .font(.system(size: 9, design: .monospaced))
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Text(Fmt.bytesGB(proc.bytes))
                        .font(.system(size: 11, weight: .medium, design: .monospaced))
                        .foregroundStyle(.primary)
                }
            }
        }
        .padding(10)
        .background(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(.quaternary.opacity(0.45))
        )
    }

    private var footerBar: some View {
        HStack {
            Button {
                monitor.openInTerminal()
            } label: {
                Label(zh ? "打开 vitals 终端" : "Open vitals TUI", systemImage: "terminal")
                    .font(.system(size: 11, weight: .medium))
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.small)

            Spacer()

            Button(role: .destructive) {
                NSApplication.shared.terminate(nil)
            } label: {
                Text(zh ? "退出" : "Quit")
                    .font(.system(size: 11, weight: .medium))
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
            .keyboardShortcut("q")
        }
    }

    private func legendDot(_ color: Color, _ label: String) -> some View {
        HStack(spacing: 4) {
            Circle().fill(color).frame(width: 5, height: 5)
            Text(label)
                .font(.system(size: 10, design: .monospaced))
                .foregroundStyle(.secondary)
        }
    }

    private func colorForTemp(_ temp: Double?, defaultColor: Color) -> Color {
        guard let temp else { return defaultColor }
        if temp >= 85 { return .red }
        if temp >= 70 { return .orange }
        return defaultColor
    }

    private func thermalBadge(_ raw: String) -> (String, Color) {
        switch raw.lowercased() {
        case "nominal": return (zh ? "凉爽" : "Nominal", .green)
        case "fair": return (zh ? "温热" : "Fair", .orange)
        case "serious", "critical": return (zh ? "过热" : raw, .red)
        default: return (raw, .secondary)
        }
    }
}
