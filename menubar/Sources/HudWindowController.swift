import AppKit

private final class HudPanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }

    override func sendEvent(_ event: NSEvent) {
        if event.type == .leftMouseDown, !ignoresMouseEvents {
            performDrag(with: event)
            return
        }
        super.sendEvent(event)
    }
}

final class HudWindowController {
    private var panel: HudPanel?
    private var contentView: HudContentView?
    private var moveObserver: NSObjectProtocol?

    func sync(with monitor: MonitorService) {
        if monitor.hudEnabled {
            show(monitor: monitor)
        } else {
            hide()
        }
    }

    func update(with monitor: MonitorService) {
        guard monitor.hudEnabled else { return }
        if panel == nil {
            show(monitor: monitor)
            return
        }
        contentView?.update(with: monitor)
        if let panel, let cv = contentView {
            panel.ignoresMouseEvents = monitor.hudClickThrough
            panel.alphaValue = CGFloat(monitor.hudOpacity)
            let target = cv.preferredSize(style: monitor.hudStyle)
            if abs(panel.frame.width - target.width) > 2 || abs(panel.frame.height - target.height) > 2 {
                var f = panel.frame
                let topY = f.maxY
                f.size = target
                f.origin.y = topY - target.height
                panel.setFrame(f, display: true)
            }
        }
    }

    private func show(monitor: MonitorService) {
        if panel != nil {
            update(with: monitor)
            panel?.orderFrontRegardless()
            return
        }
        let cv = HudContentView()
        let size = cv.preferredSize(style: monitor.hudStyle)
        let origin = savedOrigin(defaultSize: size)
        let frame = NSRect(origin: origin, size: size)

        let p = HudPanel(
            contentRect: frame,
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        p.level = .screenSaver
        p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle, .stationary]
        p.isOpaque = false
        p.backgroundColor = .clear
        p.hasShadow = false
        p.isMovableByWindowBackground = true
        p.hidesOnDeactivate = false
        p.ignoresMouseEvents = monitor.hudClickThrough
        p.alphaValue = CGFloat(monitor.hudOpacity)

        cv.frame = NSRect(origin: .zero, size: size)
        p.contentView = cv
        cv.update(with: monitor)

        moveObserver = NotificationCenter.default.addObserver(
            forName: NSWindow.didMoveNotification,
            object: p,
            queue: .main
        ) { [weak p] _ in
            guard let o = p?.frame.origin else { return }
            UserDefaults.standard.set(Double(o.x), forKey: "vitals.hudPosX")
            UserDefaults.standard.set(Double(o.y), forKey: "vitals.hudPosY")
        }

        self.contentView = cv
        self.panel = p
        p.orderFrontRegardless()
    }

    func hide() {
        if let obs = moveObserver {
            NotificationCenter.default.removeObserver(obs)
            moveObserver = nil
        }
        panel?.orderOut(nil)
        panel = nil
        contentView = nil
    }

    private func savedOrigin(defaultSize: CGSize) -> CGPoint {
        let d = UserDefaults.standard
        if d.object(forKey: "vitals.hudPosX") != nil, d.object(forKey: "vitals.hudPosY") != nil {
            let pt = CGPoint(x: d.double(forKey: "vitals.hudPosX"), y: d.double(forKey: "vitals.hudPosY"))
            if NSScreen.screens.contains(where: { $0.frame.insetBy(dx: -40, dy: -40).contains(pt) }) {
                return pt
            }
        }
        if let screen = NSScreen.main ?? NSScreen.screens.first {
            let vf = screen.visibleFrame
            return CGPoint(x: vf.maxX - defaultSize.width - 20, y: vf.maxY - defaultSize.height - 14)
        }
        return CGPoint(x: 24, y: 800)
    }
}

private final class HudContentView: NSView {
    private var snapshot: VitalsSnapshot?
    private var style: HudStyle = .strip
    private var clickThrough: Bool = false
    private var cpuHist: [Float] = []
    private var gpuHist: [Float] = []

    override var isFlipped: Bool { true }

    func preferredSize(style: HudStyle) -> CGSize {
        let hasExt = snapshot?.disk.volumes.contains { !$0.is_internal } ?? false
        if style == .strip {
            return CGSize(width: 540, height: 32)
        }
        return CGSize(width: 248, height: hasExt ? 148 : 131)
    }

    func update(with monitor: MonitorService) {
        self.snapshot = monitor.snapshot
        self.style = monitor.hudStyle
        self.clickThrough = monitor.hudClickThrough
        self.cpuHist = monitor.cpuHistory
        self.gpuHist = monitor.gpuHistory
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let radius: CGFloat = style == .strip ? 10 : 12
        let bgPath = CGPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), cornerWidth: radius, cornerHeight: radius, transform: nil)
        ctx.addPath(bgPath)
        ctx.setFillColor(NSColor.black.withAlphaComponent(0.70).cgColor)
        ctx.fillPath()
        ctx.addPath(bgPath)
        ctx.setStrokeColor(NSColor.white.withAlphaComponent(0.18).cgColor)
        ctx.setLineWidth(0.75)
        ctx.strokePath()

        guard let snap = snapshot else {
            drawText("Vitals...", at: CGPoint(x: 12, y: 8), size: 11, weight: .medium, color: .white.withAlphaComponent(0.85))
            return
        }

        if style == .strip {
            drawStrip(snap, ctx: ctx)
        } else {
            drawCard(snap, ctx: ctx)
        }
    }

    private func drawStrip(_ snap: VitalsSnapshot, ctx: CGContext) {
        var x: CGFloat = 12
        let y: CGFloat = 8
        func seg(_ tag: String, _ val: String, _ color: NSColor) {
            x += drawText(tag, at: CGPoint(x: x, y: y + 1), size: 9.5, weight: .bold, color: color) + 4
            x += drawText(val, at: CGPoint(x: x, y: y), size: 11, weight: .bold, color: .white) + 10
            ctx.setFillColor(NSColor.white.withAlphaComponent(0.22).cgColor)
            ctx.fill(CGRect(x: x - 5, y: 10, width: 1, height: 12))
        }
        seg("CPU", String(format: "%.1f%% %@", snap.cpu.totalPct, shortTemp(snap.cpu.temp_c)), .cyan)
        seg("GPU", String(format: "%.1f%% %@ %@", snap.gpu.device_pct, shortTemp(snap.gpu.temp_c), Fmt.watts(snap.gpu.power_watts)), .systemTeal)
        seg("RAM", Fmt.bytesGB(snap.ram.used_bytes), .systemPurple)
        if let fan = snap.fan?.fans.first {
            seg("FAN", String(format: "%.1f", fan.rpm), fan.manual_mode ? .systemOrange : .systemGreen)
        }
        if let sysW = snap.system_power_watts {
            _ = drawText("PWR", at: CGPoint(x: x, y: y + 1), size: 9.5, weight: .bold, color: .systemOrange)
            _ = drawText(Fmt.watts(sysW), at: CGPoint(x: x + 26, y: y), size: 11, weight: .bold, color: .white)
        }
    }

    private func drawCard(_ snap: VitalsSnapshot, ctx: CGContext) {
        let dotCol = tempColor(snap.cpu.temp_c, fallback: .systemGreen)
        ctx.setFillColor(dotCol.cgColor)
        ctx.fillEllipse(in: CGRect(x: 12, y: 13, width: 6, height: 6))
        _ = drawText(snap.cpu.chip_name, at: CGPoint(x: 23, y: 9), size: 10.5, weight: .bold, color: .white.withAlphaComponent(0.92))
        if let w = snap.system_power_watts {
            let ws = Fmt.watts(w)
            let ww = textWidth(ws, size: 10, weight: .semibold)
            _ = drawText(ws, at: CGPoint(x: bounds.width - ww - 12, y: 9.5), size: 10, weight: .semibold, color: .systemOrange)
        }
        ctx.setFillColor(NSColor.white.withAlphaComponent(0.14).cgColor)
        ctx.fill(CGRect(x: 11, y: 28, width: bounds.width - 22, height: 0.6))

        drawCardRow(y: 35, tag: "CPU", pct: snap.cpu.totalPct, sub: "\(shortTemp(snap.cpu.temp_c)) · \(Fmt.watts(snap.cpu.power_watts))", color: .cyan, hist: cpuHist, ctx: ctx)
        drawCardRow(y: 57, tag: "GPU", pct: snap.gpu.device_pct, sub: "\(shortTemp(snap.gpu.temp_c)) · \(Fmt.watts(snap.gpu.power_watts))", color: .systemTeal, hist: gpuHist, ctx: ctx)

        _ = drawText("RAM", at: CGPoint(x: 12, y: 78), size: 10, weight: .bold, color: .systemPurple)
        _ = drawText("\(Fmt.bytesGB(snap.ram.used_bytes)) / \(Fmt.bytesGB(snap.ram.total_bytes))", at: CGPoint(x: 42, y: 78), size: 10, weight: .semibold, color: .white)
        let rp = String(format: "%.1f%%", snap.ram.usedFraction * 100)
        _ = drawText(rp, at: CGPoint(x: bounds.width - textWidth(rp, size: 10, weight: .regular) - 12, y: 78), size: 10, weight: .regular, color: .white.withAlphaComponent(0.7))

        if let fan = snap.fan?.fans.first {
            _ = drawText("FAN", at: CGPoint(x: 12, y: 95), size: 10, weight: .bold, color: fan.manual_mode ? .systemOrange : .systemGreen)
            _ = drawText(String(format: "%.1f RPM", fan.rpm), at: CGPoint(x: 42, y: 95), size: 10, weight: .semibold, color: .white)
            let fp = String(format: "%.1f%%", fan.duty_pct)
            _ = drawText(fp, at: CGPoint(x: bounds.width - textWidth(fp, size: 10, weight: .regular) - 12, y: 95), size: 10, weight: .regular, color: .white.withAlphaComponent(0.7))
        }

        let ir = snap.disk.internal_read_bytes_per_sec ?? snap.disk.read_bytes_per_sec
        let iw = snap.disk.internal_write_bytes_per_sec ?? snap.disk.write_bytes_per_sec
        _ = drawText("INT", at: CGPoint(x: 12, y: 112), size: 10, weight: .bold, color: .systemGreen)
        _ = drawText("R \(Fmt.rate(ir))  W \(Fmt.rate(iw))", at: CGPoint(x: 42, y: 112), size: 9.5, weight: .medium, color: .white.withAlphaComponent(0.85))
        if let t = snap.disk.ssd_temp_c {
            let ts = shortTemp(t)
            _ = drawText(ts, at: CGPoint(x: bounds.width - textWidth(ts, size: 9.5, weight: .regular) - 12, y: 112), size: 9.5, weight: .regular, color: .white.withAlphaComponent(0.68))
        }
        if snap.disk.volumes.contains(where: { !$0.is_internal }) {
            let er = snap.disk.external_read_bytes_per_sec ?? 0
            let ew = snap.disk.external_write_bytes_per_sec ?? 0
            _ = drawText("EXT", at: CGPoint(x: 12, y: 128), size: 10, weight: .bold, color: .systemOrange)
            _ = drawText("R \(Fmt.rate(er))  W \(Fmt.rate(ew))", at: CGPoint(x: 42, y: 128), size: 9.5, weight: .medium, color: .white.withAlphaComponent(0.85))
            if let et = snap.disk.external_ssd_temp_c {
                let ets = shortTemp(et)
                _ = drawText(ets, at: CGPoint(x: bounds.width - textWidth(ets, size: 9.5, weight: .regular) - 12, y: 128), size: 9.5, weight: .regular, color: tempColor(et, fallback: .white.withAlphaComponent(0.68)))
            }
        }
    }

    private func drawCardRow(y: CGFloat, tag: String, pct: Double, sub: String, color: NSColor, hist: [Float], ctx: CGContext) {
        _ = drawText(tag, at: CGPoint(x: 12, y: y + 2), size: 10, weight: .bold, color: color)
        let ps = String(format: "%.1f%%", pct)
        _ = drawText(ps, at: CGPoint(x: 42, y: y + 2), size: 10.5, weight: .bold, color: .white)

        // Compact sparkline snugly bridging percentage and right-side temp/watts
        let sw = textWidth(sub, size: 9.5, weight: .regular)
        let subX = bounds.width - sw - 12
        let srX: CGFloat = 86
        let srW = max(36, subX - srX - 10)
        let sr = CGRect(x: srX, y: y + 2, width: srW, height: 14)
        if hist.count >= 2 {
            let step = sr.width / CGFloat(hist.count - 1)
            ctx.beginPath()
            for (i, v) in hist.enumerated() {
                let norm = max(0, min(1, CGFloat(v / 100.0)))
                let pt = CGPoint(x: sr.minX + CGFloat(i) * step, y: sr.maxY - norm * (sr.height - 2) - 1)
                if i == 0 { ctx.move(to: pt) } else { ctx.addLine(to: pt) }
            }
            ctx.setStrokeColor(color.cgColor)
            ctx.setLineWidth(1.3)
            ctx.strokePath()
        }

        _ = drawText(sub, at: CGPoint(x: subX, y: y + 3), size: 9.5, weight: .regular, color: .white.withAlphaComponent(0.75))
    }

    private func shortTemp(_ c: Double?) -> String {
        guard let c else { return "--°" }
        return String(format: "%.1f°", c)
    }

    private func tempColor(_ c: Double?, fallback: NSColor) -> NSColor {
        guard let c else { return fallback }
        if c >= 90 { return .systemRed }
        if c >= 78 { return .systemOrange }
        return fallback
    }

    private func textWidth(_ text: String, size: CGFloat, weight: NSFont.Weight) -> CGFloat {
        let font = NSFont.monospacedDigitSystemFont(ofSize: size, weight: weight)
        return (text as NSString).size(withAttributes: [.font: font]).width
    }

    @discardableResult
    private func drawText(_ text: String, at origin: CGPoint, size: CGFloat, weight: NSFont.Weight, color: NSColor) -> CGFloat {
        let font = NSFont.monospacedDigitSystemFont(ofSize: size, weight: weight)
        let attrs: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color]
        let ns = text as NSString
        ns.draw(at: origin, withAttributes: attrs)
        return ns.size(withAttributes: attrs).width
    }
}
