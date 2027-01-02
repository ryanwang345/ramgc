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
    var showChevron: Bool = false

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 5) {
                Circle()
                    .fill(color)
                    .frame(width: 6, height: 6)
                Text(title)
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(.secondary)
                if showChevron {
                    Image(systemName: "chevron.right")
                        .font(.system(size: 8, weight: .bold))
                        .foregroundStyle(.tertiary)
                }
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
        .contentShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
    }
}

struct MenuBarPopoverView: View {
    @ObservedObject var monitor: MonitorService

    private var zh: Bool { monitor.useChinese }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let snap = monitor.snapshot {
                switch monitor.activeDetail {
                case .overview:
                    headerBar
                    if monitor.showSettings {
                        settingsCard
                    }
                    overviewContent(snap)
                case .cpu:
                    cpuDetailView(snap)
                case .gpu:
                    gpuDetailView(snap)
                case .ram:
                    ramDetailView(snap)
                case .fanPower:
                    fanPowerDetailView(snap)
                case .ioNet:
                    ioNetDetailView(snap)
                case .processes:
                    processesDetailView(snap)
                }
            } else if let err = monitor.errorMessage {
                headerBar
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
                headerBar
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
        .frame(width: monitor.activeDetail == .overview ? 348 : 376)
        .animation(.easeInOut(duration: 0.16), value: monitor.activeDetail)
    }

    // MARK: - Overview

    private func overviewContent(_ snap: VitalsSnapshot) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            // 2×2 Primary KPI Grid (CPU & GPU clickable!)
            LazyVGrid(columns: [GridItem(.flexible(), spacing: 8), GridItem(.flexible(), spacing: 8)], spacing: 8) {
                Button {
                    monitor.activeDetail = .cpu
                } label: {
                    MetricTile(
                        title: "CPU",
                        value: String(format: "%.0f%%", snap.cpu.totalPct),
                        subtitle: "\(Fmt.temp(snap.cpu.temp_c)) · \(Fmt.watts(snap.cpu.power_watts))",
                        color: colorForTemp(snap.cpu.temp_c, defaultColor: .blue),
                        history: monitor.cpuHistory,
                        maxHistory: 100,
                        showChevron: true
                    )
                }
                .buttonStyle(.plain)
                .help(zh ? "点击查看 CPU 每核心曲线" : "View per-core CPU activity")

                Button {
                    monitor.activeDetail = .gpu
                } label: {
                    MetricTile(
                        title: "GPU",
                        value: String(format: "%.0f%%", snap.gpu.device_pct),
                        subtitle: "\(Fmt.temp(snap.gpu.temp_c)) · \(Fmt.watts(snap.gpu.power_watts))",
                        color: .teal,
                        history: monitor.gpuHistory,
                        maxHistory: 100,
                        showChevron: true
                    )
                }
                .buttonStyle(.plain)
                .help(zh ? "点击查看 GPU 核心拓扑与管线" : "View GPU cores & pipeline")

                Button {
                    monitor.activeDetail = .ram
                } label: {
                    MetricTile(
                        title: zh ? "内存" : "RAM",
                        value: Fmt.bytesGB(snap.ram.used_bytes),
                        subtitle: "/ \(Fmt.bytesGB(snap.ram.total_bytes))",
                        color: snap.ram.usedFraction > 0.85 ? .red : (snap.ram.usedFraction > 0.7 ? .orange : .purple),
                        history: monitor.ramHistory,
                        maxHistory: 100,
                        showChevron: true
                    )
                }
                .buttonStyle(.plain)
                .help(zh ? "点击查看内存分配与换页详情" : "View memory breakdown & paging")

                let fan = snap.fan?.fans.first
                Button {
                    monitor.activeDetail = .fanPower
                } label: {
                    MetricTile(
                        title: zh ? "风扇与功耗" : "Fan & Power",
                        value: fan.map { "\(Int($0.rpm.rounded())) RPM" } ?? Fmt.watts(snap.system_power_watts),
                        subtitle: fan.map { "\(Int($0.duty_pct.rounded()))% · \(Fmt.watts(snap.system_power_watts))" } ?? (zh ? "整机功耗" : "Total"),
                        color: (fan?.manual_mode == true) ? .orange : .green,
                        history: monitor.powerHistory,
                        maxHistory: 60,
                        showChevron: true
                    )
                }
                .buttonStyle(.plain)
                .help(zh ? "点击查看风扇转速与各部件功耗" : "View fan & power breakdown")
            }

            ramBreakdownBar(snap.ram)

            Button {
                monitor.activeDetail = .ioNet
            } label: {
                ioAndNetworkCard(snap)
            }
            .buttonStyle(.plain)
            .help(zh ? "点击查看网卡与存储详情" : "View network & storage details")

            if !monitor.topGroupedProcesses.isEmpty {
                Button {
                    monitor.activeDetail = .processes
                } label: {
                    topProcessesCard
                }
                .buttonStyle(.plain)
                .help(zh ? "点击搜索与分页查看全部应用" : "Search & browse all apps")
            }
        }
    }

    // MARK: - CPU Per-Core Detail View

    private func cpuDetailView(_ snap: VitalsSnapshot) -> some View {
        let cores = snap.cpu.per_core_pct ?? []
        let eCount = snap.cpu.e_core_count
        let pCount = snap.cpu.p_core_count

        return VStack(alignment: .leading, spacing: 9) {
            detailHeader(
                title: zh ? "CPU 每核心监控" : "CPU Per-Core Activity",
                subtitle: "\(snap.cpu.chip_name) · \(snap.cpu.core_count)\(zh ? "核" : "C") (\(pCount)P + \(eCount)E)",
                tint: .blue
            )

            // Summary strip
            HStack(spacing: 8) {
                statPill(zh ? "总负载" : "Total", String(format: "%.1f%%", snap.cpu.totalPct), .blue)
                statPill(zh ? "温度" : "Temp", Fmt.temp(snap.cpu.temp_c), colorForTemp(snap.cpu.temp_c, defaultColor: .teal))
                statPill(zh ? "功耗" : "Power", Fmt.watts(snap.cpu.power_watts), .orange)
                statPill(zh ? "系统/用户" : "S/U", String(format: "%.0f/%.0f%%", snap.cpu.system_pct, snap.cpu.user_pct), .secondary)
            }

            // Per-core sparkline grid (E-cores first, P-cores after — matches vitals CLI)
            if !cores.isEmpty {
                let cols = cores.count > 12 ? 3 : 2
                LazyVGrid(
                    columns: Array(repeating: GridItem(.flexible(), spacing: 6), count: cols),
                    spacing: 6
                ) {
                    ForEach(Array(cores.enumerated()), id: \.offset) { idx, pct in
                        let isE = idx < eCount
                        let label = String(format: "%@%02d", isE ? "E" : "P", idx)
                        let hist = idx < monitor.perCoreHistory.count ? monitor.perCoreHistory[idx] : [pct]
                        let col = coreColor(pct: pct, isE: isE)
                        VStack(alignment: .leading, spacing: 3) {
                            HStack(spacing: 3) {
                                Text(label)
                                    .font(.system(size: 10, weight: .bold, design: .monospaced))
                                    .foregroundStyle(isE ? Color.teal : Color.blue)
                                Spacer()
                                Text(String(format: "%.0f%%", pct))
                                    .font(.system(size: 10, weight: .semibold, design: .monospaced))
                                    .monospacedDigit()
                                    .foregroundStyle(pct >= 80 ? .red : .primary)
                            }
                            Sparkline(values: hist, maxValue: 100, color: col)
                                .frame(height: 18)
                        }
                        .padding(.horizontal, 7)
                        .padding(.vertical, 6)
                        .background(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .fill(.quaternary.opacity(0.45))
                        )
                    }
                }
            } else {
                Text(zh ? "暂无每核心采样数据" : "No per-core samples available")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, minHeight: 60)
            }

            // Legend + load averages
            HStack(spacing: 8) {
                legendDot(.teal, zh ? "E 能效核" : "E-Core")
                legendDot(.blue, zh ? "P 性能核" : "P-Core")
                Spacer()
                if snap.cpu.load_avg.count >= 3 {
                    Text(String(format: "Load %.2f · %.2f · %.2f", snap.cpu.load_avg[0], snap.cpu.load_avg[1], snap.cpu.load_avg[2]))
                        .font(.system(size: 9.5, design: .monospaced))
                        .foregroundStyle(.secondary)
                }
            }
            .padding(.horizontal, 2)
        }
    }

    // MARK: - GPU Core Topology & Pipeline Detail View

    private func gpuDetailView(_ snap: VitalsSnapshot) -> some View {
        let g = snap.gpu
        let masks = g.core_masks ?? []
        let slotsPerMgpu = (g.die_core_slots ?? 0) > 0 && !masks.isEmpty
            ? max(1, (g.die_core_slots ?? 0) / masks.count)
            : 10

        var subtitleParts = ["\(g.core_count)\(zh ? "核" : "C")"]
        if let slots = g.die_core_slots { subtitleParts[0] += "/\(slots)\(zh ? "槽" : "s")" }
        if let gen = g.gpu_gen { subtitleParts.append("Gen \(gen)") }
        if let plugin = g.metal_plugin { subtitleParts.append(plugin) }

        return VStack(alignment: .leading, spacing: 9) {
            detailHeader(
                title: zh ? "GPU 核心与管线" : "GPU Cores & Pipeline",
                subtitle: subtitleParts.joined(separator: " · "),
                tint: .teal
            )

            // 3 Pipeline Stage History Cards
            LazyVGrid(columns: [GridItem(.flexible(), spacing: 6), GridItem(.flexible(), spacing: 6), GridItem(.flexible(), spacing: 6)], spacing: 6) {
                pipelineTile("Device", g.device_pct, monitor.gpuHistory, .teal)
                pipelineTile("Render", g.render_pct, monitor.gpuRenderHistory, .blue)
                pipelineTile("Tiler", g.tiler_pct, monitor.gpuTilerHistory, .purple)
            }

            // Thermal & Power pill strip
            HStack(spacing: 8) {
                statPill(zh ? "温度" : "Temp", Fmt.temp(g.temp_c), colorForTemp(g.temp_c, defaultColor: .teal))
                statPill(zh ? "功耗" : "Power", Fmt.watts(g.power_watts), .orange)
                if let gp = g.gp_count {
                    statPill("GP", "\(gp)", .blue)
                }
                if let mg = g.mgpu_count {
                    statPill("mGPU", "\(mg)", .teal)
                }
            }

            // mGPU Core Mask Topology (matches `vitals gpu`)
            if !masks.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text(zh ? "mGPU 核心拓扑掩码" : "mGPU Core Topology Masks")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(.secondary)

                    ForEach(Array(masks.enumerated()), id: \.offset) { dieIdx, mask in
                        let activeCount = (0..<slotsPerMgpu).filter { ((mask >> $0) & 1) != 0 }.count
                        HStack(spacing: 6) {
                            Text("mGPU \(dieIdx)")
                                .font(.system(size: 10, weight: .bold, design: .monospaced))
                                .frame(width: 48, alignment: .leading)

                            HStack(spacing: 3) {
                                ForEach(0..<min(slotsPerMgpu, 16), id: \.self) { bit in
                                    let on = ((mask >> bit) & 1) != 0
                                    RoundedRectangle(cornerRadius: 2.5, style: .continuous)
                                        .fill(on ? Color.teal : Color.secondary.opacity(0.18))
                                        .frame(width: 11, height: 11)
                                }
                            }

                            Spacer()
                            Text(String(format: "%d/%d · 0x%X", activeCount, slotsPerMgpu, mask))
                                .font(.system(size: 9.5, design: .monospaced))
                                .foregroundStyle(.secondary)
                        }
                    }

                    HStack(spacing: 10) {
                        legendDot(.teal, zh ? "已启用核心槽" : "Active Slot")
                        legendDot(Color.secondary.opacity(0.35), zh ? "未启用/屏蔽槽" : "Disabled Slot")
                    }
                    .padding(.top, 1)
                }
                .padding(10)
                .background(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .fill(.quaternary.opacity(0.45))
                )
            }

            // Unified Memory & Pipeline Counters
            VStack(alignment: .leading, spacing: 5) {
                Text(zh ? "统一显存与渲染缓冲" : "Unified Memory & Buffers")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(.secondary)

                kvRow(zh ? "已用 / 已分配显存" : "In-Use / Alloc", "\(Fmt.memMB(g.in_use_mem_bytes)) / \(Fmt.memMB(g.alloc_mem_bytes))")
                if g.pb_size_bytes != nil || g.tiled_scene_bytes != nil {
                    kvRow(
                        zh ? "参数缓冲 / Tile 场景" : "PB / Tiled Scene",
                        "\(Fmt.memMB(g.pb_size_bytes ?? 0)) / \(Fmt.memMB(g.tiled_scene_bytes ?? 0))"
                    )
                }
                if g.split_scene_count != nil || g.recovery_count != nil || g.last_submit_pid != nil {
                    let pidStr = g.last_submit_pid.map { String($0) } ?? "-"
                    kvRow(
                        zh ? "Split · 恢复 · 最近 PID" : "Split · Recovery · PID",
                        "\(g.split_scene_count ?? 0) · \(g.recovery_count ?? 0) · \(pidStr)"
                    )
                }
            }
            .padding(10)
            .background(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .fill(.quaternary.opacity(0.45))
            )
        }
    }

    // MARK: - RAM Detail View

    private func ramDetailView(_ snap: VitalsSnapshot) -> some View {
        let r = snap.ram
        let pressureColor: Color = {
            switch r.pressure.lowercased() {
            case "critical": return .red
            case "warn", "warning": return .orange
            default: return .green
            }
        }()
        let pressureLabel: String = {
            switch (r.pressure.lowercased(), zh) {
            case ("critical", true): return "紧急"
            case ("warn", true), ("warning", true): return "偏紧"
            case (_, true): return "正常"
            default: return r.pressure
            }
        }()

        return VStack(alignment: .leading, spacing: 9) {
            detailHeader(
                title: zh ? "内存详情与换页" : "Memory & Paging",
                subtitle: "\(Fmt.bytesGB(r.used_bytes)) / \(Fmt.bytesGB(r.total_bytes)) · \(String(format: "%.1f%%", r.usedFraction * 100))",
                tint: .purple
            )

            VStack(alignment: .leading, spacing: 5) {
                HStack {
                    Text(zh ? "实时占用曲线" : "Usage History")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(.secondary)
                    Spacer()
                    Text("\(zh ? "压力" : "Pressure"): \(pressureLabel)")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(pressureColor)
                }
                Sparkline(values: monitor.ramHistory, maxValue: 100, color: .purple)
                    .frame(height: 36)
                ramBreakdownBar(r)
            }
            .padding(10)
            .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(.quaternary.opacity(0.45)))

            LazyVGrid(columns: [GridItem(.flexible(), spacing: 6), GridItem(.flexible(), spacing: 6)], spacing: 6) {
                statPill(zh ? "应用内存" : "App", Fmt.bytesGB(r.app_bytes), .blue)
                statPill(zh ? "系统联动" : "Wired", Fmt.bytesGB(r.wired_bytes), .orange)
                statPill(zh ? "压缩内存" : "Compressed", Fmt.bytesGB(r.compressed_bytes), .purple)
                statPill(zh ? "交换空间 (Swap)" : "Swap Used", "\(Fmt.bytesGB(r.swap_used_bytes)) / \(Fmt.bytesGB(r.swap_total_bytes))", .secondary)
            }

            VStack(alignment: .leading, spacing: 5) {
                Text(zh ? "实时换页与解压速率" : "Live Paging Activity")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(.secondary)
                kvRow(zh ? "换入 (Page-ins/s)" : "Page-ins / s", String(format: "%.1f", r.pageins_per_sec ?? 0))
                kvRow(zh ? "换出 (Page-outs/s)" : "Page-outs / s", String(format: "%.1f", r.pageouts_per_sec ?? 0))
                kvRow(zh ? "解压 (Decomp/s)" : "Decompressions / s", String(format: "%.1f", r.decompressions_per_sec ?? 0))
            }
            .padding(10)
            .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(.quaternary.opacity(0.45)))

            Button {
                monitor.activeDetail = .processes
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(.blue)
                    Text(zh ? "搜索并分页浏览全部应用内存" : "Search & browse all apps")
                        .font(.system(size: 11, weight: .medium))
                    Spacer()
                    Image(systemName: "chevron.right")
                        .font(.system(size: 9, weight: .bold))
                        .foregroundStyle(.secondary)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 7)
                .background(RoundedRectangle(cornerRadius: 9, style: .continuous).fill(.quaternary.opacity(0.45)))
            }
            .buttonStyle(.plain)
        }
    }

    // MARK: - Fan & Power Detail View

    private func fanPowerDetailView(_ snap: VitalsSnapshot) -> some View {
        let fans = snap.fan?.fans ?? []
        let sysW = snap.system_power_watts ?? 0

        return VStack(alignment: .leading, spacing: 9) {
            detailHeader(
                title: zh ? "风扇与整机功耗" : "Fan & Power Telemetry",
                subtitle: "\(Fmt.watts(snap.system_power_watts)) · \(snap.cpu.chip_name)",
                tint: .green
            )

            VStack(alignment: .leading, spacing: 5) {
                HStack {
                    Text(zh ? "整机功耗趋势" : "System Power Trend")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(.secondary)
                    Spacer()
                    Text(Fmt.watts(sysW))
                        .font(.system(size: 12, weight: .bold, design: .monospaced))
                        .foregroundStyle(.orange)
                }
                Sparkline(values: monitor.powerHistory, maxValue: 60, color: .orange)
                    .frame(height: 38)
            }
            .padding(10)
            .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(.quaternary.opacity(0.45)))

            // Component power breakdown
            LazyVGrid(columns: [GridItem(.flexible(), spacing: 6), GridItem(.flexible(), spacing: 6), GridItem(.flexible(), spacing: 6)], spacing: 6) {
                statPill("CPU", Fmt.watts(snap.cpu.power_watts), .blue)
                statPill("GPU", Fmt.watts(snap.gpu.power_watts), .teal)
                statPill("SSD", Fmt.watts(snap.disk.ssd_power_watts), .orange)
            }

            // Fans list
            if !fans.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text(zh ? "物理风扇状态" : "Physical Fans")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(.secondary)
                    ForEach(fans) { fan in
                        VStack(alignment: .leading, spacing: 4) {
                            HStack {
                                Text("\(zh ? "风扇" : "Fan") #\(fan.index)")
                                    .font(.system(size: 11, weight: .semibold))
                                Text(fan.manual_mode ? (zh ? "手动接管" : "Manual") : (zh ? "系统自动" : "Auto"))
                                    .font(.system(size: 9.5, weight: .medium))
                                    .foregroundStyle(fan.manual_mode ? .orange : .green)
                                    .padding(.horizontal, 5)
                                    .padding(.vertical, 1)
                                    .background(Capsule().fill((fan.manual_mode ? Color.orange : Color.green).opacity(0.14)))
                                Spacer()
                                Text("\(Int(fan.rpm.rounded())) RPM (\(Int(fan.duty_pct.rounded()))%)")
                                    .font(.system(size: 11, weight: .bold, design: .monospaced))
                                    .monospacedDigit()
                            }
                            ProgressView(value: min(1, max(0, fan.duty_pct / 100.0)))
                                .tint(fan.manual_mode ? .orange : .green)
                            kvRow(
                                zh ? "转速范围 / 目标 / 功耗" : "Range / Target / Power",
                                "\(Int(fan.min_rpm))–\(Int(fan.max_rpm)) · \(Int(fan.target_rpm)) · \(Fmt.watts(fan.power_watts))"
                            )
                        }
                    }
                }
                .padding(10)
                .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(.quaternary.opacity(0.45)))
            }

            HStack(spacing: 8) {
                Button {
                    monitor.openInTerminal(commandArgs: "fan")
                } label: {
                    Label(zh ? "终端查看风扇" : "Inspect Fan CLI", systemImage: "fan")
                        .font(.system(size: 10.5, weight: .medium))
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                Spacer()
                Text(zh ? "调速需 sudo 权限" : "Control needs sudo")
                    .font(.system(size: 9.5))
                    .foregroundStyle(.secondary)
            }
        }
    }

    // MARK: - Storage & Network Detail View

    private func ioNetDetailView(_ snap: VitalsSnapshot) -> some View {
        VStack(alignment: .leading, spacing: 9) {
            detailHeader(
                title: zh ? "存储与网络详情" : "Storage & Network",
                subtitle: "\(snap.net.primary_iface) · \(snap.net.local_ip)",
                tint: .teal
            )

            // Network live sparklines
            VStack(alignment: .leading, spacing: 6) {
                Text(zh ? "实时网络吞吐 (KB/s)" : "Network Throughput (KB/s)")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(.secondary)
                HStack(spacing: 8) {
                    pipelineTile("↓ \(Fmt.rate(snap.net.down_bytes_per_sec))", snap.net.down_bytes_per_sec / 1024.0, monitor.netDownHistory, .teal, suffix: "KB/s")
                    pipelineTile("↑ \(Fmt.rate(snap.net.up_bytes_per_sec))", snap.net.up_bytes_per_sec / 1024.0, monitor.netUpHistory, .blue, suffix: "KB/s")
                }
                if let ifaces = snap.net.interfaces?.filter({ $0.is_up && $0.ipv4 != nil }), !ifaces.isEmpty {
                    ForEach(ifaces.prefix(4)) { iface in
                        kvRow("\(iface.name) · \(iface.ipv4 ?? "-")", "↓\(Fmt.bytesGB(iface.rx_bytes)) ↑\(Fmt.bytesGB(iface.tx_bytes))")
                    }
                }
            }
            .padding(10)
            .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(.quaternary.opacity(0.45)))

            // Storage live sparklines + SMART + volumes
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text(zh ? "存储读写与健康" : "Storage I/O & SMART")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(.secondary)
                    Spacer()
                    let hStr = snap.disk.ssd_health_pct.map { "\($0)%" } ?? "-"
                    let tbwStr = snap.disk.ssd_tbw_tb.map { String(format: "%.2fT", $0) } ?? "-"
                    Text("\(Fmt.temp(snap.disk.ssd_temp_c)) · \(hStr) · TBW \(tbwStr)")
                        .font(.system(size: 9.5, design: .monospaced))
                        .foregroundStyle(.secondary)
                }
                HStack(spacing: 8) {
                    pipelineTile("R \(Fmt.rate(snap.disk.read_bytes_per_sec))", snap.disk.read_bytes_per_sec / 1_048_576.0, monitor.diskReadHistory, .green, suffix: "MB/s")
                    pipelineTile("W \(Fmt.rate(snap.disk.write_bytes_per_sec))", snap.disk.write_bytes_per_sec / 1_048_576.0, monitor.diskWriteHistory, .orange, suffix: "MB/s")
                }
                ForEach(snap.disk.volumes) { vol in
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 5) {
                            Image(systemName: vol.is_internal ? "macmini" : "externaldrive.fill")
                                .font(.system(size: 10))
                                .foregroundStyle(vol.is_internal ? Color.secondary : Color.orange)
                            Text(vol.name)
                                .font(.system(size: 11, weight: .semibold))
                            Text(vol.fs_type.uppercased())
                                .font(.system(size: 9, design: .monospaced))
                                .foregroundStyle(.secondary)
                            Spacer()
                            Text(String(format: "%.1f%%", vol.usedFraction * 100))
                                .font(.system(size: 10, weight: .semibold, design: .monospaced))
                        }
                        ProgressView(value: vol.usedFraction)
                            .tint(vol.is_internal ? .teal : .orange)
                        kvRow(vol.mount_point, "\(Fmt.decimalStorage(vol.used_bytes)) / \(Fmt.decimalStorage(vol.total_bytes))")
                    }
                }
            }
            .padding(10)
            .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(.quaternary.opacity(0.45)))
        }
    }

    // MARK: - Searchable & Paginated Processes Detail View

    private func processesDetailView(_ snap: VitalsSnapshot) -> some View {
        let allItems = monitor.filteredGroupedProcesses(
            query: monitor.processSearchQuery,
            sortByCpu: monitor.processSortByCpu
        )
        let pageSize = 10
        let totalCount = allItems.count
        let totalPages = max(1, (totalCount + pageSize - 1) / pageSize)
        let curPage = min(max(0, monitor.processPage), totalPages - 1)
        let startIdx = curPage * pageSize
        let endIdx = min(startIdx + pageSize, totalCount)
        let pageSlice = startIdx < endIdx ? Array(allItems[startIdx..<endIdx]) : []
        let totalRam = max(Double(snap.ram.total_bytes), 1)

        return VStack(alignment: .leading, spacing: 8) {
            detailHeader(
                title: zh ? "应用内存浏览" : "Memory Apps",
                subtitle: zh
                    ? "共 \(totalCount) 项 · 真实物理占用 Footprint"
                    : "\(totalCount) apps · physical footprint",
                tint: .blue
            )

            // Live Search Bar + Sort Switcher
            HStack(spacing: 6) {
                HStack(spacing: 5) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 11))
                        .foregroundStyle(.secondary)
                    TextField(
                        zh ? "搜索应用名或 PID..." : "Search app or PID...",
                        text: $monitor.processSearchQuery
                    )
                    .textFieldStyle(.plain)
                    .font(.system(size: 11.5))
                    if !monitor.processSearchQuery.isEmpty {
                        Button {
                            monitor.processSearchQuery = ""
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 11))
                                .foregroundStyle(.secondary)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 5)
                .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(.quaternary.opacity(0.6)))

                Picker("", selection: $monitor.processSortByCpu) {
                    Text(zh ? "内存" : "RAM").tag(false)
                    Text("CPU").tag(true)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(width: 92)
            }

            // Paginated Process List (click an app row to expand PIDs)
            VStack(alignment: .leading, spacing: 5) {
                if pageSlice.isEmpty {
                    Text(zh ? "未找到匹配的应用或进程" : "No matching apps or processes")
                        .font(.system(size: 11))
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, minHeight: 80)
                } else {
                    ForEach(Array(pageSlice.enumerated()), id: \.element.id) { offset, proc in
                        let rank = startIdx + offset + 1
                        let pct = Double(proc.bytes) / totalRam * 100.0
                        let isExpanded = monitor.expandedProcessGroup == proc.name
                        VStack(alignment: .leading, spacing: 2) {
                            Button {
                                withAnimation(.easeInOut(duration: 0.14)) {
                                    monitor.expandedProcessGroup = isExpanded ? nil : proc.name
                                }
                            } label: {
                                VStack(alignment: .leading, spacing: 2) {
                                    HStack(spacing: 5) {
                                        Text("\(rank)")
                                            .font(.system(size: 9.5, design: .monospaced))
                                            .foregroundStyle(.tertiary)
                                            .frame(width: 18, alignment: .trailing)
                                        Image(systemName: isExpanded ? "chevron.down" : "chevron.right")
                                            .font(.system(size: 7.5, weight: .bold))
                                            .foregroundStyle(.tertiary)
                                            .frame(width: 8)
                                        Text(proc.name)
                                            .font(.system(size: 11, weight: .medium))
                                            .lineLimit(1)
                                        if proc.count > 1 {
                                            Text("×\(proc.count)")
                                                .font(.system(size: 9, design: .monospaced))
                                                .foregroundStyle(.secondary)
                                        }
                                        Spacer()
                                        if monitor.processSortByCpu {
                                            Text(String(format: "%.1f%%", proc.cpuPct))
                                                .font(.system(size: 9.5, design: .monospaced))
                                                .foregroundStyle(proc.cpuPct >= 20 ? .orange : .teal)
                                        } else {
                                            Text(String(format: "%.1f%%", pct))
                                                .font(.system(size: 9.5, design: .monospaced))
                                                .foregroundStyle(.secondary)
                                        }
                                        Text(Fmt.bytesGB(proc.bytes))
                                            .font(.system(size: 11, weight: .semibold, design: .monospaced))
                                            .monospacedDigit()
                                            .frame(width: 44, alignment: .trailing)
                                    }
                                    ProgressView(value: min(1, max(0, pct / 100.0)))
                                        .tint(pct >= 20 ? .orange : .blue)
                                        .padding(.leading, 31)
                                }
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)

                            if isExpanded {
                                VStack(alignment: .leading, spacing: 2) {
                                    ForEach(proc.children.prefix(6)) { kid in
                                        HStack(spacing: 5) {
                                            Text("PID \(kid.pid)")
                                                .font(.system(size: 9, design: .monospaced))
                                                .foregroundStyle(.secondary)
                                                .frame(width: 58, alignment: .leading)
                                            Text(kid.name)
                                                .font(.system(size: 9.5))
                                                .foregroundStyle(.secondary)
                                                .lineLimit(1)
                                            Spacer()
                                            Text(Fmt.memMB(kid.phys_footprint))
                                                .font(.system(size: 9.5, design: .monospaced))
                                                .foregroundStyle(.secondary)
                                        }
                                    }
                                    if proc.children.count > 6 {
                                        Text(zh ? "…另有 \(proc.children.count - 6) 个子进程" : "…+\(proc.children.count - 6) more")
                                            .font(.system(size: 9))
                                            .foregroundStyle(.tertiary)
                                    }
                                }
                                .padding(.leading, 31)
                                .padding(.vertical, 3)
                            }
                        }
                    }
                }
            }
            .padding(10)
            .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(.quaternary.opacity(0.45)))

            // Pagination Bar
            HStack {
                Button {
                    monitor.processPage = max(0, curPage - 1)
                } label: {
                    HStack(spacing: 2) {
                        Image(systemName: "chevron.left")
                            .font(.system(size: 9, weight: .bold))
                        Text(zh ? "上一页" : "Prev")
                            .font(.system(size: 10.5, weight: .medium))
                    }
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .disabled(curPage == 0)

                Spacer()
                Text(
                    zh
                        ? "第 \(curPage + 1) / \(totalPages) 页 · 共 \(totalCount) 项"
                        : "Page \(curPage + 1) / \(totalPages) · \(totalCount) items"
                )
                .font(.system(size: 10, design: .monospaced))
                .foregroundStyle(.secondary)
                Spacer()

                Button {
                    monitor.processPage = min(totalPages - 1, curPage + 1)
                } label: {
                    HStack(spacing: 2) {
                        Text(zh ? "下一页" : "Next")
                            .font(.system(size: 10.5, weight: .medium))
                        Image(systemName: "chevron.right")
                            .font(.system(size: 9, weight: .bold))
                    }
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .disabled(curPage + 1 >= totalPages)
            }
        }
    }

    private func detailHeader(title: String, subtitle: String, tint: Color) -> some View {
        HStack(spacing: 8) {
            Button {
                monitor.activeDetail = .overview
            } label: {
                HStack(spacing: 3) {
                    Image(systemName: "chevron.left")
                        .font(.system(size: 10, weight: .bold))
                    Text(zh ? "返回" : "Back")
                        .font(.system(size: 11, weight: .medium))
                }
                .foregroundStyle(tint)
                .padding(.horizontal, 7)
                .padding(.vertical, 4)
                .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(tint.opacity(0.13)))
            }
            .buttonStyle(.plain)

            VStack(alignment: .leading, spacing: 1) {
                Text(title)
                    .font(.system(size: 13, weight: .semibold))
                Text(subtitle)
                    .font(.system(size: 10))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            Spacer()

            Button {
                monitor.refreshNow()
            } label: {
                Image(systemName: "arrow.clockwise")
                    .font(.system(size: 11, weight: .semibold))
            }
            .buttonStyle(.borderless)
        }
    }

    private func pipelineTile(_ title: String, _ pct: Double, _ history: [Double], _ color: Color, suffix: String = "%") -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title)
                .font(.system(size: 10, weight: .semibold))
                .foregroundStyle(.secondary)
            Text(suffix == "%" ? String(format: "%.0f%%", pct) : String(format: "%.1f %@", pct, suffix))
                .font(.system(size: suffix == "%" ? 16 : 12, weight: .bold, design: .rounded))
                .monospacedDigit()
            Sparkline(values: history, maxValue: suffix == "%" ? 100 : max(history.max() ?? 10, 10), color: color)
                .frame(height: 18)
        }
        .padding(8)
        .background(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .fill(.quaternary.opacity(0.45))
        )
    }

    private func statPill(_ label: String, _ value: String, _ color: Color) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(label)
                .font(.system(size: 9))
                .foregroundStyle(.secondary)
            Text(value)
                .font(.system(size: 11, weight: .semibold, design: .monospaced))
                .monospacedDigit()
                .foregroundStyle(color)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 7)
        .padding(.vertical, 5)
        .background(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .fill(.quaternary.opacity(0.42))
        )
    }

    private func kvRow(_ label: String, _ value: String) -> some View {
        HStack {
            Text(label)
                .font(.system(size: 10.5))
                .foregroundStyle(.secondary)
            Spacer()
            Text(value)
                .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                .monospacedDigit()
                .foregroundStyle(.primary)
        }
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
            HStack(spacing: 4) {
                Text(zh ? "内存占用 Top 5" : "Top Memory Apps")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(.secondary)
                Image(systemName: "chevron.right")
                    .font(.system(size: 8, weight: .bold))
                    .foregroundStyle(.tertiary)
                Spacer()
            }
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
                monitor.shutdown()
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

    private func coreColor(pct: Double, isE: Bool) -> Color {
        if pct >= 85 { return .red }
        if pct >= 60 { return .orange }
        return isE ? .teal : .blue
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
