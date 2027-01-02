import AppKit

final class SparklineView: NSView {
    var values: [Float] = [] { didSet { needsDisplay = true } }
    var maxValue: Float = 100 { didSet { needsDisplay = true } }
    var color: NSColor = .systemBlue { didSet { needsDisplay = true } }

    override var isFlipped: Bool { false }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.drawsAsynchronously = false
        layerContentsRedrawPolicy = .onSetNeedsDisplay
    }

    required init?(coder: NSCoder) { fatalError() }

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let w = bounds.width
        let h = bounds.height
        guard w > 2, h > 2 else { return }

        if values.count < 2 {
            ctx.setStrokeColor(color.withAlphaComponent(0.25).cgColor)
            ctx.setLineWidth(1.0)
            ctx.move(to: CGPoint(x: 0, y: 2))
            ctx.addLine(to: CGPoint(x: w, y: 2))
            ctx.strokePath()
            return
        }

        let maxData = values.max() ?? 1
        let cap = max(maxValue, maxData, 1)
        let step = w / CGFloat(values.count - 1)

        let linePath = CGMutablePath()
        for (idx, val) in values.enumerated() {
            let norm = max(0, min(1, CGFloat(val / cap)))
            let pt = CGPoint(x: CGFloat(idx) * step, y: norm * (h - 3) + 1.5)
            if idx == 0 { linePath.move(to: pt) } else { linePath.addLine(to: pt) }
        }

        // Fill gradient under curve
        if let fillPath = linePath.mutableCopy() {
            fillPath.addLine(to: CGPoint(x: w, y: 0))
            fillPath.addLine(to: CGPoint(x: 0, y: 0))
            fillPath.closeSubpath()
            ctx.saveGState()
            ctx.addPath(fillPath)
            ctx.clip()
            let cs = CGColorSpaceCreateDeviceRGB()
            let cols = [color.withAlphaComponent(0.32).cgColor, color.withAlphaComponent(0.02).cgColor] as CFArray
            if let grad = CGGradient(colorsSpace: cs, colors: cols, locations: [0.0, 1.0]) {
                ctx.drawLinearGradient(grad, start: CGPoint(x: 0, y: h), end: CGPoint(x: 0, y: 0), options: [])
            }
            ctx.restoreGState()
        }

        ctx.setStrokeColor(color.cgColor)
        ctx.setLineWidth(1.4)
        ctx.setLineCap(.round)
        ctx.setLineJoin(.round)
        ctx.addPath(linePath)
        ctx.strokePath()
    }
}

final class SegmentedBarView: NSView {
    var segments: [(CGFloat, NSColor)] = [] { didSet { needsDisplay = true } }
    var trackColor: NSColor = NSColor.labelColor.withAlphaComponent(0.14)

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.drawsAsynchronously = false
        layerContentsRedrawPolicy = .onSetNeedsDisplay
    }

    required init?(coder: NSCoder) { fatalError() }

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let r = bounds.height / 2
        let bgPath = CGPath(roundedRect: bounds, cornerWidth: r, cornerHeight: r, transform: nil)
        ctx.saveGState()
        ctx.addPath(bgPath)
        ctx.clip()
        ctx.setFillColor(trackColor.cgColor)
        ctx.fill(bounds)

        var x: CGFloat = 0
        for (frac, col) in segments where frac > 0 {
            let sw = max(0, bounds.width * min(1, frac))
            ctx.setFillColor(col.cgColor)
            ctx.fill(CGRect(x: x, y: 0, width: sw, height: bounds.height))
            x += sw + 1
            if x >= bounds.width { break }
        }
        ctx.restoreGState()
    }
}

final class CardView: NSView {
    var clickHandler: (() -> Void)?
    private var tracking: NSTrackingArea?
    private var hovered = false {
        didSet { applyStyle() }
    }

    init(clickable: Bool = false) {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = 10
        layer?.borderWidth = 0.5
        applyStyle()
        if clickable {
            updateTrackingAreas()
        }
    }

    required init?(coder: NSCoder) { fatalError() }

    private func applyStyle() {
        let isDark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        if isDark {
            layer?.backgroundColor = NSColor.white.withAlphaComponent(hovered ? 0.12 : 0.065).cgColor
            layer?.borderColor = NSColor.white.withAlphaComponent(hovered ? 0.18 : 0.10).cgColor
        } else {
            layer?.backgroundColor = NSColor.black.withAlphaComponent(hovered ? 0.08 : 0.045).cgColor
            layer?.borderColor = NSColor.black.withAlphaComponent(hovered ? 0.12 : 0.07).cgColor
        }
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        applyStyle()
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let t = tracking { removeTrackingArea(t) }
        guard clickHandler != nil else { return }
        let t = NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect], owner: self)
        addTrackingArea(t)
        tracking = t
    }

    override func mouseEntered(with event: NSEvent) {
        if clickHandler != nil { hovered = true }
    }

    override func mouseExited(with event: NSEvent) {
        if clickHandler != nil { hovered = false }
    }

    override func mouseDown(with event: NSEvent) {
        if let handler = clickHandler {
            handler()
        } else {
            super.mouseDown(with: event)
        }
    }
}
