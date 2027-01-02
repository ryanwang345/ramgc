import AppKit

final class PopoverViewController: NSViewController, NSSearchFieldDelegate {
    private let monitor: MonitorService
    var onPreferredSizeChanged: ((NSSize) -> Void)?
    var onRequestClose: (() -> Void)?
    private let rootStack = NSStackView()
    private let bodyStack = NSStackView()
    private let headerContainer = NSView()
    private let footerContainer = NSView()
    private var activeDetail: ActiveDetail = .overview
    private var builtDetail: ActiveDetail?
    private var showSettings = false
    private var processSearchQuery = ""
    private var processPage = 0
    private var processSortByCpu = false
    private var expandedGroup: String?

    // Lightweight in-place references for zero-allocation tick updates on Overview
    private var ovHeaderSub: NSTextField?
    private var ovBadgeLabel: NSTextField?
    private var ovBadgeView: NSView?
    private var ovCpuVal: NSTextField?
    private var ovCpuSub: NSTextField?
    private var ovCpuSp: SparklineView?
    private var ovGpuVal: NSTextField?
    private var ovGpuSub: NSTextField?
    private var ovGpuSp: SparklineView?
    private var ovRamVal: NSTextField?
    private var ovRamSub: NSTextField?
    private var ovRamSp: SparklineView?
    private var ovFanVal: NSTextField?
    private var ovFanSub: NSTextField?
    private var ovFanSp: SparklineView?
    private var ovRamBar: SegmentedBarView?
    private var ovRamLeg: NSTextField?
    private var ovNetKey: NSTextField?
    private var ovNetVal: NSTextField?
    private var ovDiskKey: NSTextField?
    private var ovVolSpeeds: [NSTextField] = []
    private var ovVolVals: [NSTextField] = []
    private var ovTopKeys: [NSTextField] = []
    private var ovTopVals: [NSTextField] = []

    init(monitor: MonitorService) {
        self.monitor = monitor
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError() }

    private var zh: Bool { monitor.useChinese }

    override func loadView() {
        let host = NSView(frame: NSRect(x: 0, y: 0, width: 368, height: 100))

        rootStack.orientation = .vertical
        rootStack.alignment = .leading
        rootStack.spacing = 8
        rootStack.edgeInsets = NSEdgeInsets(top: 12, left: 12, bottom: 12, right: 12)
        rootStack.translatesAutoresizingMaskIntoConstraints = false

        bodyStack.orientation = .vertical
        bodyStack.alignment = .leading
        bodyStack.spacing = 8
        bodyStack.translatesAutoresizingMaskIntoConstraints = false

        headerContainer.translatesAutoresizingMaskIntoConstraints = false
        footerContainer.translatesAutoresizingMaskIntoConstraints = false

        host.addSubview(rootStack)
        rootStack.addArrangedSubview(headerContainer)
        rootStack.addArrangedSubview(bodyStack)
        rootStack.addArrangedSubview(makeDivider())
        rootStack.addArrangedSubview(footerContainer)

        NSLayoutConstraint.activate([
            rootStack.topAnchor.constraint(equalTo: host.topAnchor),
            rootStack.leadingAnchor.constraint(equalTo: host.leadingAnchor),
            rootStack.trailingAnchor.constraint(equalTo: host.trailingAnchor),
            rootStack.bottomAnchor.constraint(equalTo: host.bottomAnchor),
            rootStack.widthAnchor.constraint(equalToConstant: 368),
            headerContainer.widthAnchor.constraint(equalTo: bodyStack.widthAnchor),
            bodyStack.widthAnchor.constraint(equalTo: rootStack.widthAnchor, constant: -24),
            footerContainer.widthAnchor.constraint(equalTo: bodyStack.widthAnchor),
        ])

        // Pure ObjC/CoreAnimation behind-window frosted blur — gives native translucent menu look
        // without instantiating macOS 27 NSGlassEffectView (which secretly loads SwiftUI + AttributeGraph).
        let vev = NSVisualEffectView(frame: host.bounds)
        vev.material = .menu
        vev.blendingMode = .behindWindow
        vev.state = .active
        vev.wantsLayer = true
        vev.layer?.cornerRadius = 16
        vev.layer?.cornerCurve = .continuous
        vev.layer?.masksToBounds = true
        vev.layer?.borderWidth = 0.5
        vev.layer?.borderColor = NSColor.white.withAlphaComponent(0.18).cgColor
        host.translatesAutoresizingMaskIntoConstraints = false
        vev.addSubview(host)
        pinEdges(host, to: vev)
        self.view = vev
        rebuild()
    }

    /// Called right before ordering the dropdown front so every view is updated and laid out synchronously.
    func prepareForShow() {
        guard isViewLoaded else { return }
        if activeDetail == .overview, builtDetail == .overview, let snap = monitor.snapshot, ovCpuVal != nil {
            updateOverviewInPlace(snap)
        } else {
            rebuild()
        }
        view.layoutSubtreeIfNeeded()
    }

    /// Called when hiding the dropdown so any heavy detail views (e.g. Processes) are freed immediately
    /// while the lightweight Overview hierarchy stays warm for instant next open.
    func resetToOverviewOnClose() {
        guard isViewLoaded else { return }
        let needsReset = (activeDetail != .overview) || showSettings || (builtDetail != .overview)
        showSettings = false
        expandedGroup = nil
        processSearchQuery = ""
        processPage = 0
        if needsReset {
            activeDetail = .overview
            rebuild()
        }
    }

    func refresh() {
        guard isViewLoaded else { return }
        // Fast zero-allocation in-place update for Overview (no view teardown or popover resize!)
        if activeDetail == .overview, builtDetail == .overview, let snap = monitor.snapshot, ovCpuVal != nil {
            updateOverviewInPlace(snap)
            return
        }
        // Don't interrupt active typing inside search field
        if activeDetail == .processes, let field = findSearchField(in: bodyStack), field.currentEditor() != nil {
            return
        }
        // For detail views, update only when visible; skip if nothing loaded
        guard monitor.snapshot != nil else { return }
        rebuild()
    }

    private func updateOverviewInPlace(_ snap: VitalsSnapshot) {
        let host = snap.os?.hostname ?? "Mac"
        ovHeaderSub?.stringValue = "\(host) · \(Fmt.uptime(snap.cpu.uptime_secs, zh: zh))"
        let (bTxt, bCol) = thermalBadge(snap.cpu.thermal_state)
        ovBadgeLabel?.stringValue = "● \(bTxt)"
        ovBadgeLabel?.textColor = bCol
        ovBadgeView?.layer?.backgroundColor = bCol.withAlphaComponent(0.16).cgColor

        ovCpuVal?.stringValue = String(format: "%.1f%%", snap.cpu.totalPct)
        ovCpuSub?.stringValue = "\(Fmt.temp(snap.cpu.temp_c)) · \(Fmt.watts(snap.cpu.power_watts))"
        ovCpuSp?.values = monitor.cpuHistory
        ovCpuSp?.color = tempColor(snap.cpu.temp_c, fallback: .systemBlue)

        ovGpuVal?.stringValue = String(format: "%.1f%%", snap.gpu.device_pct)
        ovGpuSub?.stringValue = "\(Fmt.temp(snap.gpu.temp_c)) · \(Fmt.watts(snap.gpu.power_watts))"
        ovGpuSp?.values = monitor.gpuHistory

        ovRamVal?.stringValue = Fmt.bytesGB(snap.ram.used_bytes)
        ovRamSub?.stringValue = "/ \(Fmt.bytesGB(snap.ram.total_bytes))"
        ovRamSp?.values = monitor.ramHistory
        ovRamSp?.color = snap.ram.usedFraction > 0.85 ? .systemRed : (snap.ram.usedFraction > 0.7 ? .systemOrange : .systemPurple)

        let fan = snap.fan?.fans.first
        ovFanVal?.stringValue = fan.map { String(format: "%.1f RPM", $0.rpm) } ?? Fmt.watts(snap.system_power_watts)
        ovFanSub?.stringValue = fan.map { String(format: "%.1f%% · %@", $0.duty_pct, Fmt.watts(snap.system_power_watts)) } ?? ""
        ovFanSp?.values = monitor.powerHistory

        let r = snap.ram
        let tot = max(CGFloat(r.total_bytes), 1)
        ovRamBar?.segments = [
            (CGFloat(r.app_bytes) / tot, .systemBlue),
            (CGFloat(r.wired_bytes) / tot, .systemOrange),
            (CGFloat(r.compressed_bytes) / tot, .systemPurple),
        ]
        ovRamLeg?.stringValue = "\(zh ? "应用" : "App") \(Fmt.bytesGB(r.app_bytes)) · \(zh ? "系统" : "Wired") \(Fmt.bytesGB(r.wired_bytes)) · \(zh ? "压缩" : "Comp") \(Fmt.bytesGB(r.compressed_bytes))" + (r.swap_used_bytes > 0 ? " · Swap \(Fmt.bytesGB(r.swap_used_bytes))" : "")

        ovNetKey?.stringValue = "\(snap.net.primary_iface)  \(snap.net.local_ip)"
        ovNetVal?.stringValue = "↓\(Fmt.rate(snap.net.down_bytes_per_sec))  ↑\(Fmt.rate(snap.net.up_bytes_per_sec))"

        let diskMeta = "\(Fmt.temp(snap.disk.ssd_temp_c)) · \(snap.disk.ssd_health_pct.map { "\($0)%" } ?? "-")"
        ovDiskKey?.stringValue = zh ? "存储速率  \(diskMeta) ›" : "Disk I/O  \(diskMeta) ›"

        if ovVolSpeeds.count != snap.disk.volumes.count {
            rebuild()
            return
        }
        for (i, vol) in snap.disk.volumes.enumerated() {
            if i < ovVolSpeeds.count {
                let r = vol.is_internal ? (snap.disk.internal_read_bytes_per_sec ?? snap.disk.read_bytes_per_sec) : (snap.disk.external_read_bytes_per_sec ?? 0)
                let w = vol.is_internal ? (snap.disk.internal_write_bytes_per_sec ?? snap.disk.write_bytes_per_sec) : (snap.disk.external_write_bytes_per_sec ?? 0)
                ovVolSpeeds[i].stringValue = "R \(Fmt.rate(r)) W \(Fmt.rate(w))"
            }
            if i < ovVolVals.count {
                ovVolVals[i].stringValue = "\(Fmt.decimalStorage(vol.used_bytes))/\(Fmt.decimalStorage(vol.total_bytes))"
            }
        }

        let top5 = monitor.cachedProcesses.isEmpty
            ? monitor.lastTop5
            : Array(monitor.filteredGroupedProcesses(query: "", sortByCpu: false).prefix(5))
        for i in 0..<ovTopKeys.count {
            if i < top5.count {
                let p = top5[i]
                ovTopKeys[i].stringValue = p.count > 1 ? "\(p.name) ×\(p.count)" : p.name
                ovTopKeys[i].textColor = .secondaryLabelColor
                ovTopVals[i].stringValue = Fmt.autoBytes(p.bytes)
            } else {
                ovTopKeys[i].stringValue = "—"
                ovTopKeys[i].textColor = .tertiaryLabelColor
                ovTopVals[i].stringValue = "--"
            }
        }
    }

    private func clearOverviewRefs() {
        ovHeaderSub = nil; ovBadgeLabel = nil; ovBadgeView = nil
        ovCpuVal = nil; ovCpuSub = nil; ovCpuSp = nil
        ovGpuVal = nil; ovGpuSub = nil; ovGpuSp = nil
        ovRamVal = nil; ovRamSub = nil; ovRamSp = nil
        ovFanVal = nil; ovFanSub = nil; ovFanSp = nil
        ovRamBar = nil; ovRamLeg = nil
        ovNetKey = nil; ovNetVal = nil
        ovDiskKey = nil
        ovVolSpeeds = []; ovVolVals = []; ovTopKeys = []; ovTopVals = []
    }

    private func findSearchField(in v: NSView) -> NSSearchField? {
        if let sf = v as? NSSearchField { return sf }
        for sub in v.subviews {
            if let f = findSearchField(in: sub) { return f }
        }
        return nil
    }

    func rebuild() {
        guard isViewLoaded else { return }
        clearOverviewRefs()
        updateHeader()
        updateFooter()

        for v in bodyStack.arrangedSubviews {
            bodyStack.removeArrangedSubview(v)
            v.removeFromSuperview()
        }

        guard let snap = monitor.snapshot else {
            builtDetail = nil
            bodyStack.addArrangedSubview(makeLabel(monitor.errorMessage ?? (zh ? "正在读取硬件数据..." : "Sampling telemetry..."), size: 12, color: .secondaryLabelColor))
            resizePopover()
            return
        }

        builtDetail = activeDetail
        switch activeDetail {
        case .overview:
            if showSettings {
                bodyStack.addArrangedSubview(makeSettingsCard())
            }
            buildOverview(snap)
        case .cpu:
            buildCpuDetail(snap)
        case .gpu:
            buildGpuDetail(snap)
        case .ram:
            buildRamDetail(snap)
        case .fanPower:
            buildFanPowerDetail(snap)
        case .ioNet:
            buildIoNetDetail(snap)
        case .processes:
            buildProcessesDetail(snap)
        }
        resizePopover()
    }

    private func resizePopover() {
        view.layoutSubtreeIfNeeded()
        let size = rootStack.fittingSize
        let target = NSSize(width: 368, height: max(120, ceil(size.height)))
        if abs(preferredContentSize.height - target.height) > 2 || abs(preferredContentSize.width - target.width) > 2 {
            preferredContentSize = target
            onPreferredSizeChanged?(target)
        }
    }

    // MARK: - Header & Footer

    private func updateHeader() {
        headerContainer.subviews.forEach { $0.removeFromSuperview() }
        let row = NSStackView()
        row.orientation = .horizontal
        row.alignment = .centerY
        row.spacing = 6
        row.translatesAutoresizingMaskIntoConstraints = false

        if activeDetail == .overview {
            row.addArrangedSubview(makeSymbol("waveform.path.ecg", size: 13, color: .systemTeal))

            let titleBox = NSStackView()
            titleBox.orientation = .vertical
            titleBox.alignment = .leading
            titleBox.spacing = 1
            titleBox.addArrangedSubview(makeLabel(monitor.snapshot?.cpu.chip_name ?? "Vitals", size: 13, weight: .semibold))
            let sub = makeLabel(
                monitor.snapshot.map { "\($0.os?.hostname ?? "Mac") · \(Fmt.uptime($0.cpu.uptime_secs, zh: zh))" } ?? "",
                size: 10, color: .secondaryLabelColor
            )
            ovHeaderSub = sub
            titleBox.addArrangedSubview(sub)
            row.addArrangedSubview(titleBox)
            row.addArrangedSubview(spacer())

            if let t = monitor.snapshot?.cpu.thermal_state {
                let (txt, col) = thermalBadge(t)
                let (bv, bl) = makeBadge(txt, color: col)
                ovBadgeView = bv
                ovBadgeLabel = bl
                row.addArrangedSubview(bv)
            }
        } else {
            let back = makeCompactButton(zh ? "‹ 返回" : "‹ Back") { [weak self] in
                self?.activeDetail = .overview
                self?.rebuild()
            }
            row.addArrangedSubview(back)
            let titleText: String = {
                switch activeDetail {
                case .cpu: return zh ? "CPU 每核心监控" : "CPU Per-Core"
                case .gpu: return zh ? "GPU 核心与管线" : "GPU Cores & Pipeline"
                case .ram: return zh ? "内存详情与换页" : "Memory & Paging"
                case .fanPower: return zh ? "风扇与整机功耗" : "Fan & Power"
                case .ioNet: return zh ? "存储与网络详情" : "Storage & Network"
                case .processes: return zh ? "应用内存浏览" : "Memory Apps"
                case .overview: return ""
                }
            }()
            row.addArrangedSubview(makeLabel(titleText, size: 12.5, weight: .semibold))
            row.addArrangedSubview(spacer())
        }

        row.addArrangedSubview(makeIconButton(monitor.hudEnabled ? "pin.fill" : "pin", color: monitor.hudEnabled ? .systemOrange : .secondaryLabelColor, tooltip: zh ? "切换悬浮置顶窗" : "Toggle Floating HUD") { [weak self] in
            self?.monitor.hudEnabled.toggle()
            self?.updateHeader()
            if self?.showSettings == true { self?.rebuild() }
        })
        row.addArrangedSubview(makeIconButton("arrow.clockwise", color: .secondaryLabelColor, tooltip: zh ? "立即刷新" : "Refresh") { [weak self] in
            self?.monitor.refreshNow()
        })
        if activeDetail == .overview {
            row.addArrangedSubview(makeIconButton(showSettings ? "gearshape.fill" : "gearshape", color: showSettings ? .controlAccentColor : .secondaryLabelColor, tooltip: zh ? "显示设置" : "Settings") { [weak self] in
                self?.showSettings.toggle()
                self?.rebuild()
            })
        }

        headerContainer.addSubview(row)
        pinEdges(row, to: headerContainer)
    }

    private func updateFooter() {
        footerContainer.subviews.forEach { $0.removeFromSuperview() }
        let row = NSStackView()
        row.orientation = .horizontal
        row.alignment = .centerY
        row.spacing = 8
        row.translatesAutoresizingMaskIntoConstraints = false

        let openBtn = NSButton(title: zh ? "打开 vitals 终端" : "Open vitals TUI", target: self, action: #selector(onOpenTui))
        openBtn.bezelStyle = .rounded
        openBtn.controlSize = .small
        if #available(macOS 14.0, *) { openBtn.bezelColor = .controlAccentColor }
        row.addArrangedSubview(openBtn)
        row.addArrangedSubview(spacer())

        let quitBtn = NSButton(title: zh ? "退出" : "Quit", target: self, action: #selector(onQuit))
        quitBtn.bezelStyle = .rounded
        quitBtn.controlSize = .small
        quitBtn.keyEquivalent = "q"
        row.addArrangedSubview(quitBtn)

        footerContainer.addSubview(row)
        pinEdges(row, to: footerContainer)
    }

    @objc private func onOpenTui() {
        onRequestClose?()
        monitor.openInTerminal()
    }
    @objc private func onQuit() {
        monitor.shutdown()
        NSApplication.shared.terminate(nil)
    }

    // MARK: - Settings

    private func makeSettingsCard() -> NSView {
        let card = CardView()
        let v = verticalStack(spacing: 7, inset: 9)

        let modeSeg = NSSegmentedControl(labels: BarDisplayMode.allCases.map { $0.label(zh: zh) }, trackingMode: .selectOne, target: self, action: #selector(onModeChanged(_:)))
        modeSeg.selectedSegment = BarDisplayMode.allCases.firstIndex(of: monitor.displayMode) ?? 0
        modeSeg.controlSize = .small
        v.addArrangedSubview(labeledRow(zh ? "菜单栏" : "Bar", control: modeSeg))

        let intRow = NSStackView()
        intRow.orientation = .horizontal
        intRow.spacing = 6
        let intSeg = NSSegmentedControl(labels: ["1s", "2s", "5s"], trackingMode: .selectOne, target: self, action: #selector(onIntervalChanged(_:)))
        intSeg.selectedSegment = [1.0, 2.0, 5.0].firstIndex(where: { abs($0 - monitor.refreshInterval) < 0.1 }) ?? 0
        intSeg.controlSize = .small
        let langSeg = NSSegmentedControl(labels: ["中", "EN"], trackingMode: .selectOne, target: self, action: #selector(onLangChanged(_:)))
        langSeg.selectedSegment = zh ? 0 : 1
        langSeg.controlSize = .small
        intRow.addArrangedSubview(intSeg)
        intRow.addArrangedSubview(langSeg)
        v.addArrangedSubview(labeledRow(zh ? "频率/语言" : "Rate/Lang", control: intRow))

        v.addArrangedSubview(makeDivider())

        let hudRow = NSStackView()
        hudRow.orientation = .horizontal
        hudRow.spacing = 8
        let hudSwitch = NSSwitch()
        hudSwitch.state = monitor.hudEnabled ? .on : .off
        hudSwitch.controlSize = .mini
        hudSwitch.target = self
        hudSwitch.action = #selector(onHudToggle(_:))
        let styleSeg = NSSegmentedControl(labels: HudStyle.allCases.map { $0.label(zh: zh) }, trackingMode: .selectOne, target: self, action: #selector(onHudStyleChanged(_:)))
        styleSeg.selectedSegment = HudStyle.allCases.firstIndex(of: monitor.hudStyle) ?? 0
        styleSeg.controlSize = .small
        hudRow.addArrangedSubview(hudSwitch)
        hudRow.addArrangedSubview(styleSeg)
        v.addArrangedSubview(labeledRow(zh ? "悬浮置顶窗" : "Floating HUD", control: hudRow))

        let opRow = NSStackView()
        opRow.orientation = .horizontal
        opRow.spacing = 6
        let slider = NSSlider(value: monitor.hudOpacity, minValue: 0.25, maxValue: 1.0, target: self, action: #selector(onOpacityChanged(_:)))
        slider.controlSize = .mini
        slider.widthAnchor.constraint(equalToConstant: 140).isActive = true
        opRow.addArrangedSubview(slider)
        opRow.addArrangedSubview(makeLabel("\(Int((monitor.hudOpacity * 100).rounded()))%", size: 10, color: .secondaryLabelColor, mono: true))
        v.addArrangedSubview(labeledRow(zh ? "透明度" : "Opacity", control: opRow))

        let ct = NSButton(checkboxWithTitle: zh ? "鼠标穿透（勾选后不响应点击与拖拽）" : "Click-through (locks dragging)", target: self, action: #selector(onClickThrough(_:)))
        ct.state = monitor.hudClickThrough ? .on : .off
        ct.controlSize = .small
        ct.font = .systemFont(ofSize: 10.5)
        v.addArrangedSubview(ct)

        card.addSubview(v)
        pinEdges(v, to: card)
        fillWidth(card, in: bodyStack)
        return card
    }

    @objc private func onModeChanged(_ s: NSSegmentedControl) { monitor.displayMode = BarDisplayMode.allCases[s.selectedSegment] }
    @objc private func onIntervalChanged(_ s: NSSegmentedControl) { monitor.refreshInterval = [1.0, 2.0, 5.0][s.selectedSegment] }
    @objc private func onLangChanged(_ s: NSSegmentedControl) { monitor.useChinese = (s.selectedSegment == 0); rebuild() }
    @objc private func onHudToggle(_ s: NSSwitch) { monitor.hudEnabled = (s.state == .on); updateHeader() }
    @objc private func onHudStyleChanged(_ s: NSSegmentedControl) { monitor.hudStyle = HudStyle.allCases[s.selectedSegment] }
    @objc private func onOpacityChanged(_ s: NSSlider) { monitor.hudOpacity = s.doubleValue }
    @objc private func onClickThrough(_ s: NSButton) { monitor.hudClickThrough = (s.state == .on) }

    // MARK: - Overview (built once, updated in-place!)

    private func buildOverview(_ snap: VitalsSnapshot) {
        let (cpuTile, cv, cs, csp) = makeMetricTile(
            title: "CPU ›", value: String(format: "%.1f%%", snap.cpu.totalPct),
            sub: "\(Fmt.temp(snap.cpu.temp_c)) · \(Fmt.watts(snap.cpu.power_watts))",
            color: tempColor(snap.cpu.temp_c, fallback: .systemBlue), history: monitor.cpuHistory, maxVal: 100
        ) { [weak self] in self?.activeDetail = .cpu; self?.rebuild() }
        ovCpuVal = cv; ovCpuSub = cs; ovCpuSp = csp

        let (gpuTile, gv, gs, gsp) = makeMetricTile(
            title: "GPU ›", value: String(format: "%.1f%%", snap.gpu.device_pct),
            sub: "\(Fmt.temp(snap.gpu.temp_c)) · \(Fmt.watts(snap.gpu.power_watts))",
            color: .systemTeal, history: monitor.gpuHistory, maxVal: 100
        ) { [weak self] in self?.activeDetail = .gpu; self?.rebuild() }
        ovGpuVal = gv; ovGpuSub = gs; ovGpuSp = gsp

        let (ramTile, rv, rs, rsp) = makeMetricTile(
            title: zh ? "内存 ›" : "RAM ›", value: Fmt.bytesGB(snap.ram.used_bytes),
            sub: "/ \(Fmt.bytesGB(snap.ram.total_bytes))",
            color: snap.ram.usedFraction > 0.85 ? .systemRed : (snap.ram.usedFraction > 0.7 ? .systemOrange : .systemPurple),
            history: monitor.ramHistory, maxVal: 100
        ) { [weak self] in self?.activeDetail = .ram; self?.rebuild() }
        ovRamVal = rv; ovRamSub = rs; ovRamSp = rsp

        let fan = snap.fan?.fans.first
        let (fanTile, fv, fs, fsp) = makeMetricTile(
            title: zh ? "风扇与功耗 ›" : "Fan & Power ›",
            value: fan.map { String(format: "%.1f RPM", $0.rpm) } ?? Fmt.watts(snap.system_power_watts),
            sub: fan.map { String(format: "%.1f%% · %@", $0.duty_pct, Fmt.watts(snap.system_power_watts)) } ?? "",
            color: (fan?.manual_mode == true) ? .systemOrange : .systemGreen, history: monitor.powerHistory, maxVal: 60
        ) { [weak self] in self?.activeDetail = .fanPower; self?.rebuild() }
        ovFanVal = fv; ovFanSub = fs; ovFanSp = fsp

        addGridRow(left: cpuTile, right: gpuTile)
        addGridRow(left: ramTile, right: fanTile)

        let (barWrap, bar, leg) = makeRamBar(snap.ram)
        ovRamBar = bar; ovRamLeg = leg
        bodyStack.addArrangedSubview(barWrap)
        barWrap.widthAnchor.constraint(equalTo: bodyStack.widthAnchor).isActive = true

        let ioCard = CardView(clickable: true)
        ioCard.clickHandler = { [weak self] in self?.activeDetail = .ioNet; self?.rebuild() }
        let iov = verticalStack(spacing: 5, inset: 9)
        let (nr, nk, nv) = makeKvRow("\(snap.net.primary_iface)  \(snap.net.local_ip)", "↓\(Fmt.rate(snap.net.down_bytes_per_sec))  ↑\(Fmt.rate(snap.net.up_bytes_per_sec))", valColor: .systemTeal)
        ovNetKey = nk; ovNetVal = nv
        iov.addArrangedSubview(nr)
        iov.addArrangedSubview(makeDivider())
        let diskMeta = "\(Fmt.temp(snap.disk.ssd_temp_c)) · \(snap.disk.ssd_health_pct.map { "\($0)%" } ?? "-")"
        let (dr, dk, _) = makeKvRow(zh ? "存储速率  \(diskMeta) ›" : "Disk I/O  \(diskMeta) ›", "", valColor: .systemOrange)
        ovDiskKey = dk
        iov.addArrangedSubview(dr)
        for vol in snap.disk.volumes {
            let icon = vol.is_internal ? "●" : "◆"
            let vr = NSStackView()
            vr.orientation = .horizontal
            vr.spacing = 5
            let nameLbl = makeLabel("\(icon) \(vol.name)", size: 10.5, color: .secondaryLabelColor)
            nameLbl.lineBreakMode = .byTruncatingTail
            nameLbl.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            let r = vol.is_internal ? (snap.disk.internal_read_bytes_per_sec ?? snap.disk.read_bytes_per_sec) : (snap.disk.external_read_bytes_per_sec ?? 0)
            let w = vol.is_internal ? (snap.disk.internal_write_bytes_per_sec ?? snap.disk.write_bytes_per_sec) : (snap.disk.external_write_bytes_per_sec ?? 0)
            let spdLbl = makeLabel("R \(Fmt.rate(r)) W \(Fmt.rate(w))", size: 9.5, weight: .medium, color: vol.is_internal ? .systemGreen : .systemOrange, mono: true)
            spdLbl.setContentHuggingPriority(.required, for: .horizontal)
            spdLbl.setContentCompressionResistancePriority(.required, for: .horizontal)
            let capLbl = makeLabel("\(Fmt.decimalStorage(vol.used_bytes))/\(Fmt.decimalStorage(vol.total_bytes))", size: 9.5, color: .secondaryLabelColor, mono: true)
            capLbl.setContentHuggingPriority(.required, for: .horizontal)
            capLbl.setContentCompressionResistancePriority(.required, for: .horizontal)
            vr.addArrangedSubview(nameLbl)
            vr.addArrangedSubview(spacer())
            vr.addArrangedSubview(spdLbl)
            vr.addArrangedSubview(capLbl)
            ovVolSpeeds.append(spdLbl)
            ovVolVals.append(capLbl)
            iov.addArrangedSubview(vr)
        }
        ioCard.addSubview(iov)
        pinEdges(iov, to: ioCard)
        fillWidth(ioCard, in: bodyStack)

        let top5 = monitor.cachedProcesses.isEmpty
            ? monitor.lastTop5
            : Array(monitor.filteredGroupedProcesses(query: "", sortByCpu: false).prefix(5))
        // Always mount 5 fixed rows on frame 0 so the lower region never pops in or resizes mid-open.
        let pCard = CardView(clickable: true)
        pCard.clickHandler = { [weak self] in self?.activeDetail = .processes; self?.rebuild() }
        let pv = verticalStack(spacing: 4, inset: 9)
        pv.addArrangedSubview(makeLabel(zh ? "内存占用 Top 5（点击搜索 / 分页）›" : "Top 5 Memory Apps (search / page) ›", size: 10, weight: .semibold, color: .secondaryLabelColor))
        for i in 0..<5 {
            if i < top5.count {
                let p = top5[i]
                let name = p.count > 1 ? "\(p.name) ×\(p.count)" : p.name
                let (pr, pk, pvl) = makeKvRow(name, Fmt.autoBytes(p.bytes))
                ovTopKeys.append(pk); ovTopVals.append(pvl)
                pv.addArrangedSubview(pr)
            } else {
                let (pr, pk, pvl) = makeKvRow("—", "--")
                pk.textColor = .tertiaryLabelColor
                ovTopKeys.append(pk); ovTopVals.append(pvl)
                pv.addArrangedSubview(pr)
            }
        }
        pCard.addSubview(pv)
        pinEdges(pv, to: pCard)
        fillWidth(pCard, in: bodyStack)
    }

    // MARK: - Detail Views

    private func buildCpuDetail(_ snap: VitalsSnapshot) {
        let cores = snap.cpu.per_core_pct ?? []
        let eCount = snap.cpu.e_core_count
        let sumCard = CardView()
        let sv = verticalStack(spacing: 4, inset: 9)
        sv.addArrangedSubview(kvRow(snap.cpu.chip_name, "\(snap.cpu.core_count)C (\(snap.cpu.p_core_count)P + \(eCount)E)", valColor: .systemBlue))
        sv.addArrangedSubview(kvRow(zh ? "总负载 / 温度 / 功耗" : "Load / Temp / Power", String(format: "%.1f%% · %@ · %@", snap.cpu.totalPct, Fmt.temp(snap.cpu.temp_c), Fmt.watts(snap.cpu.power_watts))))
        if snap.cpu.load_avg.count >= 3 {
            sv.addArrangedSubview(kvRow("Load Avg (1/5/15m)", String(format: "%.1f · %.1f · %.1f", snap.cpu.load_avg[0], snap.cpu.load_avg[1], snap.cpu.load_avg[2]), valColor: .secondaryLabelColor))
        }
        sumCard.addSubview(sv)
        pinEdges(sv, to: sumCard)
        fillWidth(sumCard, in: bodyStack)

        let cols = cores.count > 12 ? 3 : 2
        var i = 0
        while i < cores.count {
            let row = NSStackView()
            row.orientation = .horizontal
            row.distribution = .fillEqually
            row.spacing = 6
            for c in 0..<cols {
                let idx = i + c
                if idx < cores.count {
                    let isE = idx < eCount
                    let pct = cores[idx]
                    let hist = idx < monitor.perCoreHistory.count ? monitor.perCoreHistory[idx] : [Float(pct)]
                    let tile = CardView()
                    let tv = verticalStack(spacing: 2, inset: 6)
                    let top = NSStackView()
                    top.orientation = .horizontal
                    top.addArrangedSubview(makeLabel(String(format: "%@%02d", isE ? "E" : "P", idx), size: 9.5, weight: .bold, color: isE ? .systemTeal : .systemBlue, mono: true))
                    top.addArrangedSubview(spacer())
                    top.addArrangedSubview(makeLabel(String(format: "%.1f%%", pct), size: 9.5, weight: .semibold, color: pct >= 85 ? .systemRed : .labelColor, mono: true))
                    tv.addArrangedSubview(top)
                    let sp = SparklineView()
                    sp.values = hist
                    sp.maxValue = 100
                    sp.color = pct >= 85 ? .systemRed : (pct >= 60 ? .systemOrange : (isE ? .systemTeal : .systemBlue))
                    sp.heightAnchor.constraint(equalToConstant: 16).isActive = true
                    tv.addArrangedSubview(sp)
                    sp.widthAnchor.constraint(equalTo: tv.widthAnchor, constant: -12).isActive = true
                    tile.addSubview(tv)
                    pinEdges(tv, to: tile)
                    row.addArrangedSubview(tile)
                } else {
                    row.addArrangedSubview(NSView())
                }
            }
            bodyStack.addArrangedSubview(row)
            row.widthAnchor.constraint(equalTo: bodyStack.widthAnchor).isActive = true
            i += cols
        }
    }

    private func buildGpuDetail(_ snap: VitalsSnapshot) {
        let g = snap.gpu
        let row = NSStackView()
        row.orientation = .horizontal
        row.distribution = .fillEqually
        row.spacing = 6
        row.addArrangedSubview(makeMiniPipe("Device", g.device_pct, monitor.gpuHistory, .systemTeal))
        row.addArrangedSubview(makeMiniPipe("Render", g.render_pct, monitor.gpuRenderHistory, .systemBlue))
        row.addArrangedSubview(makeMiniPipe("Tiler", g.tiler_pct, monitor.gpuTilerHistory, .systemPurple))
        bodyStack.addArrangedSubview(row)
        row.widthAnchor.constraint(equalTo: bodyStack.widthAnchor).isActive = true

        if let masks = g.core_masks, !masks.isEmpty {
            let slotsPerDie = max(1, (g.die_core_slots ?? 20) / masks.count)
            let topoCard = CardView()
            let tv = verticalStack(spacing: 5, inset: 9)
            tv.addArrangedSubview(makeLabel(zh ? "mGPU 核心拓扑掩码" : "mGPU Core Topology", size: 10, weight: .semibold, color: .secondaryLabelColor))
            for (di, mask) in masks.enumerated() {
                let r = NSStackView()
                r.orientation = .horizontal
                r.spacing = 4
                let tag = makeLabel("mGPU \(di)", size: 10, weight: .bold, mono: true)
                tag.widthAnchor.constraint(equalToConstant: 48).isActive = true
                r.addArrangedSubview(tag)
                var active = 0
                for bit in 0..<min(slotsPerDie, 16) {
                    let on = ((mask >> bit) & 1) != 0
                    if on { active += 1 }
                    let sq = NSView()
                    sq.wantsLayer = true
                    sq.layer?.cornerRadius = 2.5
                    sq.layer?.backgroundColor = (on ? NSColor.systemTeal : NSColor.labelColor.withAlphaComponent(0.16)).cgColor
                    sq.widthAnchor.constraint(equalToConstant: 11).isActive = true
                    sq.heightAnchor.constraint(equalToConstant: 11).isActive = true
                    r.addArrangedSubview(sq)
                }
                r.addArrangedSubview(spacer())
                r.addArrangedSubview(makeLabel(String(format: "%d/%d · 0x%X", active, slotsPerDie, mask), size: 9.5, color: .secondaryLabelColor, mono: true))
                tv.addArrangedSubview(r)
            }
            topoCard.addSubview(tv)
            pinEdges(tv, to: topoCard)
            fillWidth(topoCard, in: bodyStack)
        }

        let memCard = CardView()
        let mv = verticalStack(spacing: 4, inset: 9)
        mv.addArrangedSubview(kvRow(zh ? "温度 / 功耗" : "Temp / Power", "\(Fmt.temp(g.temp_c)) · \(Fmt.watts(g.power_watts))", valColor: .systemOrange))
        mv.addArrangedSubview(kvRow(zh ? "已用 / 已分配显存" : "In-Use / Alloc", "\(Fmt.autoBytes(g.in_use_mem_bytes)) / \(Fmt.autoBytes(g.alloc_mem_bytes))"))
        mv.addArrangedSubview(kvRow(zh ? "PB / Tile 场景" : "PB / Tiled Scene", "\(Fmt.autoBytes(g.pb_size_bytes ?? 0)) / \(Fmt.autoBytes(g.tiled_scene_bytes ?? 0))"))
        mv.addArrangedSubview(kvRow("Split · Recovery · PID", "\(g.split_scene_count ?? 0) · \(g.recovery_count ?? 0) · \(g.last_submit_pid.map(String.init) ?? "-")"))
        memCard.addSubview(mv)
        pinEdges(mv, to: memCard)
        fillWidth(memCard, in: bodyStack)
    }

    private func buildRamDetail(_ snap: VitalsSnapshot) {
        let r = snap.ram
        let card = CardView()
        let cv = verticalStack(spacing: 6, inset: 9)
        cv.addArrangedSubview(kvRow(zh ? "实时占用" : "Used", "\(Fmt.bytesGB(r.used_bytes)) / \(Fmt.bytesGB(r.total_bytes)) (\(String(format: "%.1f%%", r.usedFraction * 100)))", valColor: .systemPurple))
        let sp = SparklineView()
        sp.values = monitor.ramHistory
        sp.maxValue = 100
        sp.color = .systemPurple
        sp.heightAnchor.constraint(equalToConstant: 34).isActive = true
        cv.addArrangedSubview(sp)
        sp.widthAnchor.constraint(equalTo: cv.widthAnchor, constant: -18).isActive = true
        let (ramBar, _, _) = makeRamBar(r)
        cv.addArrangedSubview(ramBar)
        ramBar.widthAnchor.constraint(equalTo: cv.widthAnchor, constant: -18).isActive = true
        card.addSubview(cv)
        pinEdges(cv, to: card)
        fillWidth(card, in: bodyStack)

        let info = CardView()
        let iv = verticalStack(spacing: 4, inset: 9)
        iv.addArrangedSubview(kvRow(zh ? "应用内存" : "App", Fmt.autoBytes(r.app_bytes), valColor: .systemBlue))
        iv.addArrangedSubview(kvRow(zh ? "系统联动" : "Wired", Fmt.autoBytes(r.wired_bytes), valColor: .systemOrange))
        iv.addArrangedSubview(kvRow(zh ? "压缩内存" : "Compressed", Fmt.autoBytes(r.compressed_bytes), valColor: .systemPurple))
        iv.addArrangedSubview(kvRow("Swap", "\(Fmt.autoBytes(r.swap_used_bytes)) / \(Fmt.autoBytes(r.swap_total_bytes))"))
        iv.addArrangedSubview(makeDivider())
        iv.addArrangedSubview(kvRow(zh ? "换入 / 换出 / 解压 (/s)" : "PageIn / Out / Decomp", String(format: "%.1f / %.1f / %.1f", r.pageins_per_sec ?? 0, r.pageouts_per_sec ?? 0, r.decompressions_per_sec ?? 0), valColor: .secondaryLabelColor))
        info.addSubview(iv)
        pinEdges(iv, to: info)
        fillWidth(info, in: bodyStack)

        let browse = CardView(clickable: true)
        browse.clickHandler = { [weak self] in self?.activeDetail = .processes; self?.rebuild() }
        let bv = verticalStack(spacing: 2, inset: 8)
        bv.addArrangedSubview(kvRow(zh ? "搜索并分页浏览全部应用内存" : "Search & browse all apps", "›", valColor: .systemBlue))
        browse.addSubview(bv)
        pinEdges(bv, to: browse)
        fillWidth(browse, in: bodyStack)
    }

    private func buildFanPowerDetail(_ snap: VitalsSnapshot) {
        let pCard = CardView()
        let pv = verticalStack(spacing: 5, inset: 9)
        pv.addArrangedSubview(kvRow(zh ? "整机功耗趋势" : "System Power", Fmt.watts(snap.system_power_watts), valColor: .systemOrange))
        let sp = SparklineView()
        sp.values = monitor.powerHistory
        sp.maxValue = 60
        sp.color = .systemOrange
        sp.heightAnchor.constraint(equalToConstant: 36).isActive = true
        pv.addArrangedSubview(sp)
        sp.widthAnchor.constraint(equalTo: pv.widthAnchor, constant: -18).isActive = true
        pv.addArrangedSubview(kvRow("CPU / GPU / SSD", "\(Fmt.watts(snap.cpu.power_watts)) · \(Fmt.watts(snap.gpu.power_watts)) · \(Fmt.watts(snap.disk.ssd_power_watts))"))
        pCard.addSubview(pv)
        pinEdges(pv, to: pCard)
        fillWidth(pCard, in: bodyStack)

        if let fans = snap.fan?.fans, !fans.isEmpty {
            let fCard = CardView()
            let fv = verticalStack(spacing: 5, inset: 9)
            for f in fans {
                let mode = f.manual_mode ? (zh ? "手动" : "Manual") : (zh ? "自动" : "Auto")
                fv.addArrangedSubview(kvRow("\(zh ? "风扇" : "Fan") #\(f.index) (\(mode))", String(format: "%.1f RPM · %.1f%%", f.rpm, f.duty_pct), valColor: f.manual_mode ? .systemOrange : .systemGreen))
                fv.addArrangedSubview(kvRow(zh ? "范围 / 目标 / 功耗" : "Range / Target / W", String(format: "%.1f–%.1f · %.1f · %@", f.min_rpm, f.max_rpm, f.target_rpm, Fmt.watts(f.power_watts)), valColor: .secondaryLabelColor))
            }
            fCard.addSubview(fv)
            pinEdges(fv, to: fCard)
            fillWidth(fCard, in: bodyStack)
        }
    }

    private func buildIoNetDetail(_ snap: VitalsSnapshot) {
        let nCard = CardView()
        let nv = verticalStack(spacing: 5, inset: 9)
        nv.addArrangedSubview(kvRow(zh ? "网络吞吐 (\(snap.net.primary_iface))" : "Network (\(snap.net.primary_iface))", "↓\(Fmt.rate(snap.net.down_bytes_per_sec))  ↑\(Fmt.rate(snap.net.up_bytes_per_sec))", valColor: .systemTeal))
        let nr = NSStackView()
        nr.orientation = .horizontal
        nr.distribution = .fillEqually
        nr.spacing = 6
        nr.addArrangedSubview(makeMiniRate("↓ KB/s", monitor.netDownHistory, .systemTeal))
        nr.addArrangedSubview(makeMiniRate("↑ KB/s", monitor.netUpHistory, .systemBlue))
        nv.addArrangedSubview(nr)
        nr.widthAnchor.constraint(equalTo: nv.widthAnchor, constant: -18).isActive = true
        if let ifs = snap.net.interfaces?.filter({ $0.is_up && $0.ipv4 != nil }) {
            for iface in ifs.prefix(4) {
                nv.addArrangedSubview(kvRow("\(iface.name) · \(iface.ipv4 ?? "-")", "↓\(Fmt.autoBytes(iface.rx_bytes)) ↑\(Fmt.autoBytes(iface.tx_bytes))", valColor: .secondaryLabelColor))
            }
        }
        nCard.addSubview(nv)
        pinEdges(nv, to: nCard)
        fillWidth(nCard, in: bodyStack)

        let dCard = CardView()
        let dv = verticalStack(spacing: 5, inset: 9)
        let hStr = snap.disk.ssd_health_pct.map { "\($0)%" } ?? "-"
        let tbw = snap.disk.ssd_tbw_tb.map { String(format: "%.1fT", $0) } ?? "-"
        dv.addArrangedSubview(kvRow(zh ? "存储与 SMART" : "Storage & SMART", "\(Fmt.temp(snap.disk.ssd_temp_c)) · \(hStr) · TBW \(tbw)", valColor: .systemGreen))
        let ir = snap.disk.internal_read_bytes_per_sec ?? snap.disk.read_bytes_per_sec
        let iw = snap.disk.internal_write_bytes_per_sec ?? snap.disk.write_bytes_per_sec
        dv.addArrangedSubview(kvRow(zh ? "内置 SSD" : "Internal SSD", "R \(Fmt.rate(ir))  W \(Fmt.rate(iw))", valColor: .systemGreen))
        let dr = NSStackView()
        dr.orientation = .horizontal
        dr.distribution = .fillEqually
        dr.spacing = 6
        dr.addArrangedSubview(makeMiniRate(zh ? "内置 R MB/s" : "Int R MB/s", monitor.diskReadHistory, .systemGreen))
        dr.addArrangedSubview(makeMiniRate(zh ? "内置 W MB/s" : "Int W MB/s", monitor.diskWriteHistory, .systemOrange))
        dv.addArrangedSubview(dr)
        dr.widthAnchor.constraint(equalTo: dv.widthAnchor, constant: -18).isActive = true

        let hasExt = snap.disk.volumes.contains { !$0.is_internal }
            || (snap.disk.external_read_bytes_per_sec ?? 0) > 0
            || (snap.disk.external_write_bytes_per_sec ?? 0) > 0
        if hasExt {
            let er = snap.disk.external_read_bytes_per_sec ?? 0
            let ew = snap.disk.external_write_bytes_per_sec ?? 0
            let extTemp = snap.disk.external_ssd_temp_c.map { " · \(Fmt.temp($0))" } ?? ""
            let extHp = snap.disk.external_ssd_health_pct.map { " · \($0)%" } ?? ""
            dv.addArrangedSubview(kvRow(zh ? "外置硬盘\(extTemp)\(extHp)" : "External\(extTemp)\(extHp)", "R \(Fmt.rate(er))  W \(Fmt.rate(ew))", valColor: .systemOrange))
            let erow = NSStackView()
            erow.orientation = .horizontal
            erow.distribution = .fillEqually
            erow.spacing = 6
            erow.addArrangedSubview(makeMiniRate(zh ? "外置 R MB/s" : "Ext R MB/s", monitor.extReadHistory, .systemTeal))
            erow.addArrangedSubview(makeMiniRate(zh ? "外置 W MB/s" : "Ext W MB/s", monitor.extWriteHistory, .systemOrange))
            dv.addArrangedSubview(erow)
            erow.widthAnchor.constraint(equalTo: dv.widthAnchor, constant: -18).isActive = true
        }
        for v in snap.disk.volumes {
            dv.addArrangedSubview(kvRow("\(v.name) (\(v.fs_type.uppercased()))", "\(Fmt.decimalStorage(v.used_bytes)) / \(Fmt.decimalStorage(v.total_bytes))", valColor: v.is_internal ? .secondaryLabelColor : .systemOrange))
        }
        dCard.addSubview(dv)
        pinEdges(dv, to: dCard)
        fillWidth(dCard, in: bodyStack)
    }

    private func buildProcessesDetail(_ snap: VitalsSnapshot) {
        let allItems = monitor.filteredGroupedProcesses(query: processSearchQuery, sortByCpu: processSortByCpu)
        let pageSize = 10
        let total = allItems.count
        let pages = max(1, (total + pageSize - 1) / pageSize)
        processPage = min(max(0, processPage), pages - 1)
        let start = processPage * pageSize
        let end = min(start + pageSize, total)
        let slice = start < end ? Array(allItems[start..<end]) : []
        let totalRam = max(Double(snap.ram.total_bytes), 1)

        let bar = NSStackView()
        bar.orientation = .horizontal
        bar.spacing = 6
        let search = NSSearchField()
        search.placeholderString = zh ? "搜索应用名或 PID..." : "Search app or PID..."
        search.stringValue = processSearchQuery
        search.delegate = self
        search.controlSize = .small
        let sortSeg = NSSegmentedControl(labels: [zh ? "内存" : "RAM", "CPU"], trackingMode: .selectOne, target: self, action: #selector(onSortChanged(_:)))
        sortSeg.selectedSegment = processSortByCpu ? 1 : 0
        sortSeg.controlSize = .small
        bar.addArrangedSubview(search)
        bar.addArrangedSubview(sortSeg)
        bodyStack.addArrangedSubview(bar)
        bar.widthAnchor.constraint(equalTo: bodyStack.widthAnchor).isActive = true

        let card = CardView()
        let lv = verticalStack(spacing: 5, inset: 9)
        if slice.isEmpty {
            lv.addArrangedSubview(makeLabel(zh ? "未找到匹配的应用（或正在载入...）" : "No matches (loading...)", size: 11, color: .secondaryLabelColor))
        } else {
            for (offset, proc) in slice.enumerated() {
                let rank = start + offset + 1
                let pct = Double(proc.bytes) / totalRam * 100.0
                let isExp = expandedGroup == proc.name
                let rowBox = CardView(clickable: true)
                rowBox.layer?.backgroundColor = NSColor.clear.cgColor
                rowBox.layer?.borderWidth = 0
                rowBox.clickHandler = { [weak self] in
                    self?.expandedGroup = isExp ? nil : proc.name
                    self?.rebuild()
                }
                let rv = verticalStack(spacing: 2, inset: 2)
                let title = proc.count > 1 ? "\(rank). \(isExp ? "▾" : "▸") \(proc.name) ×\(proc.count)" : "\(rank). \(isExp ? "▾" : "▸") \(proc.name)"
                let rightVal = processSortByCpu ? String(format: "%.1f%%  %@", proc.cpuPct, Fmt.autoBytes(proc.bytes)) : String(format: "%.1f%%  %@", pct, Fmt.autoBytes(proc.bytes))
                rv.addArrangedSubview(kvRow(title, rightVal))
                let seg = SegmentedBarView()
                seg.segments = [(CGFloat(pct / 100.0), pct >= 20 ? .systemOrange : .systemBlue)]
                seg.heightAnchor.constraint(equalToConstant: 4).isActive = true
                rv.addArrangedSubview(seg)
                seg.widthAnchor.constraint(equalTo: rv.widthAnchor, constant: -4).isActive = true
                if isExp {
                    for kid in proc.children.prefix(6) {
                        rv.addArrangedSubview(kvRow("    PID \(kid.pid)  \(kid.name)", Fmt.autoBytes(kid.phys_footprint), size: 9.5, valColor: .secondaryLabelColor))
                    }
                    if proc.children.count > 6 {
                        rv.addArrangedSubview(makeLabel(zh ? "    …另有 \(proc.children.count - 6) 个子进程" : "    …+\(proc.children.count - 6) more", size: 9, color: .tertiaryLabelColor))
                    }
                }
                rowBox.addSubview(rv)
                pinEdges(rv, to: rowBox)
                lv.addArrangedSubview(rowBox)
                rowBox.widthAnchor.constraint(equalTo: lv.widthAnchor, constant: -18).isActive = true
            }
        }
        card.addSubview(lv)
        pinEdges(lv, to: card)
        fillWidth(card, in: bodyStack)

        let pRow = NSStackView()
        pRow.orientation = .horizontal
        let prev = makeCompactButton(zh ? "‹ 上一页" : "‹ Prev") { [weak self] in
            self?.processPage = max(0, (self?.processPage ?? 0) - 1)
            self?.rebuild()
        }
        prev.isEnabled = processPage > 0
        let next = makeCompactButton(zh ? "下一页 ›" : "Next ›") { [weak self] in
            self?.processPage = min(pages - 1, (self?.processPage ?? 0) + 1)
            self?.rebuild()
        }
        next.isEnabled = processPage + 1 < pages
        pRow.addArrangedSubview(prev)
        pRow.addArrangedSubview(spacer())
        pRow.addArrangedSubview(makeLabel(zh ? "第 \(processPage + 1) / \(pages) 页 · 共 \(total) 项" : "Page \(processPage + 1) / \(pages) · \(total)", size: 10, color: .secondaryLabelColor, mono: true))
        pRow.addArrangedSubview(spacer())
        pRow.addArrangedSubview(next)
        bodyStack.addArrangedSubview(pRow)
        pRow.widthAnchor.constraint(equalTo: bodyStack.widthAnchor).isActive = true
    }

    func controlTextDidChange(_ obj: Notification) {
        if let sf = obj.object as? NSSearchField {
            processSearchQuery = sf.stringValue
            processPage = 0
            let cur = sf.stringValue
            rebuild()
            if let nf = findSearchField(in: bodyStack) {
                nf.stringValue = cur
                view.window?.makeFirstResponder(nf)
                nf.currentEditor()?.selectedRange = NSRange(location: cur.utf16.count, length: 0)
            }
        }
    }

    @objc private func onSortChanged(_ s: NSSegmentedControl) {
        processSortByCpu = (s.selectedSegment == 1)
        processPage = 0
        rebuild()
    }

    // MARK: - View Builders

    private func makeMetricTile(title: String, value: String, sub: String, color: NSColor, history: [Float], maxVal: Float, onClick: @escaping () -> Void) -> (NSView, NSTextField, NSTextField, SparklineView) {
        let card = CardView(clickable: true)
        card.clickHandler = onClick
        let v = verticalStack(spacing: 4, inset: 9)
        let top = NSStackView()
        top.orientation = .horizontal
        top.spacing = 4
        let dot = NSView()
        dot.wantsLayer = true
        dot.layer?.cornerRadius = 3
        dot.layer?.backgroundColor = color.cgColor
        dot.widthAnchor.constraint(equalToConstant: 6).isActive = true
        dot.heightAnchor.constraint(equalToConstant: 6).isActive = true
        let subLbl = makeLabel(sub, size: 9.5, color: .secondaryLabelColor, mono: true)
        top.addArrangedSubview(dot)
        top.addArrangedSubview(makeLabel(title, size: 11, weight: .semibold, color: .secondaryLabelColor))
        top.addArrangedSubview(spacer())
        top.addArrangedSubview(subLbl)
        v.addArrangedSubview(top)
        let valLbl = makeLabel(value, size: 18, weight: .bold, mono: true)
        v.addArrangedSubview(valLbl)
        let sp = SparklineView()
        sp.values = history
        sp.maxValue = maxVal
        sp.color = color
        sp.heightAnchor.constraint(equalToConstant: 20).isActive = true
        v.addArrangedSubview(sp)
        sp.widthAnchor.constraint(equalTo: v.widthAnchor, constant: -18).isActive = true
        card.addSubview(v)
        pinEdges(v, to: card)
        return (card, valLbl, subLbl, sp)
    }

    private func makeMiniPipe(_ title: String, _ pct: Double, _ hist: [Float], _ color: NSColor) -> NSView {
        let c = CardView()
        let v = verticalStack(spacing: 2, inset: 7)
        v.addArrangedSubview(makeLabel(title, size: 10, weight: .semibold, color: .secondaryLabelColor))
        v.addArrangedSubview(makeLabel(String(format: "%.1f%%", pct), size: 15, weight: .bold, mono: true))
        let sp = SparklineView()
        sp.values = hist
        sp.maxValue = 100
        sp.color = color
        sp.heightAnchor.constraint(equalToConstant: 16).isActive = true
        v.addArrangedSubview(sp)
        sp.widthAnchor.constraint(equalTo: v.widthAnchor, constant: -14).isActive = true
        c.addSubview(v)
        pinEdges(v, to: c)
        return c
    }

    private func makeMiniRate(_ title: String, _ hist: [Float], _ color: NSColor) -> NSView {
        let c = CardView()
        let v = verticalStack(spacing: 2, inset: 6)
        v.addArrangedSubview(makeLabel(title, size: 9.5, weight: .semibold, color: .secondaryLabelColor))
        let sp = SparklineView()
        sp.values = hist
        sp.maxValue = max(hist.max() ?? 10, 10)
        sp.color = color
        sp.heightAnchor.constraint(equalToConstant: 24).isActive = true
        v.addArrangedSubview(sp)
        sp.widthAnchor.constraint(equalTo: v.widthAnchor, constant: -12).isActive = true
        c.addSubview(v)
        pinEdges(v, to: c)
        return c
    }

    private func makeRamBar(_ r: RamInfo) -> (NSView, SegmentedBarView, NSTextField) {
        let v = NSStackView()
        v.orientation = .vertical
        v.alignment = .leading
        v.spacing = 3
        let bar = SegmentedBarView()
        let tot = max(CGFloat(r.total_bytes), 1)
        bar.segments = [
            (CGFloat(r.app_bytes) / tot, .systemBlue),
            (CGFloat(r.wired_bytes) / tot, .systemOrange),
            (CGFloat(r.compressed_bytes) / tot, .systemPurple),
        ]
        bar.heightAnchor.constraint(equalToConstant: 6).isActive = true
        v.addArrangedSubview(bar)
        bar.widthAnchor.constraint(equalTo: v.widthAnchor).isActive = true
        let leg = makeLabel(
            "\(zh ? "应用" : "App") \(Fmt.bytesGB(r.app_bytes)) · \(zh ? "系统" : "Wired") \(Fmt.bytesGB(r.wired_bytes)) · \(zh ? "压缩" : "Comp") \(Fmt.bytesGB(r.compressed_bytes))" + (r.swap_used_bytes > 0 ? " · Swap \(Fmt.bytesGB(r.swap_used_bytes))" : ""),
            size: 9.0, color: .secondaryLabelColor, mono: true
        )
        v.addArrangedSubview(leg)
        return (v, bar, leg)
    }

    private func addGridRow(left: NSView, right: NSView) {
        let row = NSStackView()
        row.orientation = .horizontal
        row.distribution = .fillEqually
        row.spacing = 8
        row.addArrangedSubview(left)
        row.addArrangedSubview(right)
        bodyStack.addArrangedSubview(row)
        row.widthAnchor.constraint(equalTo: bodyStack.widthAnchor).isActive = true
    }

    private func kvRow(_ key: String, _ val: String, size: CGFloat = 10.5, valColor: NSColor = .labelColor) -> NSView {
        makeKvRow(key, val, size: size, valColor: valColor).0
    }

    private func makeKvRow(_ key: String, _ val: String, size: CGFloat = 10.5, valColor: NSColor = .labelColor) -> (NSView, NSTextField, NSTextField) {
        let r = NSStackView()
        r.orientation = .horizontal
        r.spacing = 6
        let k = makeLabel(key, size: size, color: .secondaryLabelColor)
        k.lineBreakMode = .byTruncatingTail
        k.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let v = makeLabel(val, size: size, weight: .medium, color: valColor, mono: true)
        v.setContentHuggingPriority(.required, for: .horizontal)
        v.setContentCompressionResistancePriority(.required, for: .horizontal)
        r.addArrangedSubview(k)
        r.addArrangedSubview(spacer())
        r.addArrangedSubview(v)
        return (r, k, v)
    }

    private func labeledRow(_ label: String, control: NSView) -> NSView {
        let r = NSStackView()
        r.orientation = .horizontal
        r.alignment = .centerY
        r.addArrangedSubview(makeLabel(label, size: 11, weight: .medium, color: .secondaryLabelColor))
        r.addArrangedSubview(spacer())
        r.addArrangedSubview(control)
        return r
    }

    private func verticalStack(spacing: CGFloat, inset: CGFloat) -> NSStackView {
        let s = NSStackView()
        s.orientation = .vertical
        s.alignment = .leading
        s.spacing = spacing
        s.edgeInsets = NSEdgeInsets(top: inset, left: inset, bottom: inset, right: inset)
        s.translatesAutoresizingMaskIntoConstraints = false
        return s
    }

    private func makeLabel(_ text: String, size: CGFloat, weight: NSFont.Weight = .regular, color: NSColor = .labelColor, mono: Bool = false) -> NSTextField {
        let tf = NSTextField(labelWithString: text)
        tf.font = mono ? NSFont.monospacedDigitSystemFont(ofSize: size, weight: weight) : NSFont.systemFont(ofSize: size, weight: weight)
        tf.textColor = color
        return tf
    }

    private func makeBadge(_ text: String, color: NSColor) -> (NSView, NSTextField) {
        let v = NSView()
        v.wantsLayer = true
        v.layer?.cornerRadius = 8
        v.layer?.backgroundColor = color.withAlphaComponent(0.16).cgColor
        let l = makeLabel("● \(text)", size: 9.5, weight: .semibold, color: color)
        l.translatesAutoresizingMaskIntoConstraints = false
        v.addSubview(l)
        NSLayoutConstraint.activate([
            l.topAnchor.constraint(equalTo: v.topAnchor, constant: 2),
            l.bottomAnchor.constraint(equalTo: v.bottomAnchor, constant: -2),
            l.leadingAnchor.constraint(equalTo: v.leadingAnchor, constant: 6),
            l.trailingAnchor.constraint(equalTo: v.trailingAnchor, constant: -6),
        ])
        return (v, l)
    }

    private func makeSymbol(_ name: String, size: CGFloat, color: NSColor) -> NSImageView {
        let iv = NSImageView()
        if let img = NSImage(systemSymbolName: name, accessibilityDescription: nil) {
            let cfg = NSImage.SymbolConfiguration(pointSize: size, weight: .semibold)
            iv.image = img.withSymbolConfiguration(cfg)
            iv.contentTintColor = color
        }
        return iv
    }

    private func makeIconButton(_ symbol: String, color: NSColor, tooltip: String, action: @escaping () -> Void) -> NSButton {
        let btn = ActionButton(action: action)
        btn.isBordered = false
        if let img = NSImage(systemSymbolName: symbol, accessibilityDescription: tooltip) {
            let cfg = NSImage.SymbolConfiguration(pointSize: 11.5, weight: .semibold)
            btn.image = img.withSymbolConfiguration(cfg)
            btn.contentTintColor = color
        }
        btn.toolTip = tooltip
        btn.widthAnchor.constraint(equalToConstant: 20).isActive = true
        btn.heightAnchor.constraint(equalToConstant: 20).isActive = true
        return btn
    }

    private func makeCompactButton(_ title: String, action: @escaping () -> Void) -> NSButton {
        let btn = ActionButton(action: action)
        btn.title = title
        btn.bezelStyle = .rounded
        btn.controlSize = .small
        btn.font = .systemFont(ofSize: 10.5, weight: .medium)
        return btn
    }

    private func makeDivider() -> NSView {
        let d = NSView()
        d.wantsLayer = true
        d.layer?.backgroundColor = NSColor.separatorColor.withAlphaComponent(0.35).cgColor
        d.translatesAutoresizingMaskIntoConstraints = false
        d.heightAnchor.constraint(equalToConstant: 0.75).isActive = true
        return d
    }

    private func spacer() -> NSView {
        let s = NSView()
        s.setContentHuggingPriority(.defaultLow, for: .horizontal)
        s.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return s
    }

    private func pinEdges(_ child: NSView, to parent: NSView) {
        NSLayoutConstraint.activate([
            child.topAnchor.constraint(equalTo: parent.topAnchor),
            child.leadingAnchor.constraint(equalTo: parent.leadingAnchor),
            child.trailingAnchor.constraint(equalTo: parent.trailingAnchor),
            child.bottomAnchor.constraint(equalTo: parent.bottomAnchor),
        ])
    }

    private func fillWidth(_ child: NSView, in stack: NSStackView) {
        stack.addArrangedSubview(child)
        child.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
    }

    private func tempColor(_ c: Double?, fallback: NSColor) -> NSColor {
        guard let c else { return fallback }
        if c >= 85 { return .systemRed }
        if c >= 70 { return .systemOrange }
        return fallback
    }

    private func thermalBadge(_ raw: String) -> (String, NSColor) {
        switch raw.lowercased() {
        case "nominal": return (zh ? "凉爽" : "Nominal", .systemGreen)
        case "fair": return (zh ? "温热" : "Fair", .systemOrange)
        case "serious", "critical": return (zh ? "过热" : raw, .systemRed)
        default: return (raw, .secondaryLabelColor)
        }
    }
}

private final class ActionButton: NSButton {
    private let callback: () -> Void
    init(action: @escaping () -> Void) {
        self.callback = action
        super.init(frame: .zero)
        self.target = self
        self.action = #selector(fire)
    }
    required init?(coder: NSCoder) { fatalError() }
    @objc private func fire() { callback() }
}
