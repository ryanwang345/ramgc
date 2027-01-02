import AppKit

private final class DropdownPanel: NSPanel {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }
}

@main
final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate {
    private let monitor = MonitorService()
    private let hud = HudWindowController()
    private var statusItem: NSStatusItem?
    private var panel: DropdownPanel?
    private var panelVC: PopoverViewController?
    private var dropdownVisible = false
    private var outsideClickMonitor: Any?

    static func main() {
        let app = NSApplication.shared
        let delegate = AppDelegate()
        app.delegate = delegate
        app.setActivationPolicy(.accessory)
        app.run()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        if let btn = item.button {
            btn.image = NSImage(systemSymbolName: "waveform.path.ecg", accessibilityDescription: "Vitals")
            btn.imagePosition = .imageLeft
            btn.font = NSFont.monospacedDigitSystemFont(ofSize: 12, weight: .medium)
            btn.title = " Vitals"
            btn.target = self
            btn.action = #selector(toggleDropdown(_:))
        }
        self.statusItem = item

        monitor.onUpdate = { [weak self] in
            guard let self else { return }
            self.updateStatusTitle()
            self.hud.update(with: self.monitor)
            if self.dropdownVisible {
                self.panelVC?.refresh()
            }
        }
        monitor.onHudChanged = { [weak self] in
            guard let self else { return }
            self.hud.sync(with: self.monitor)
        }

        if monitor.hudEnabled {
            hud.sync(with: monitor)
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        closeDropdown()
        hud.hide()
        monitor.shutdown()
    }

    private func updateStatusTitle() {
        guard let btn = statusItem?.button else { return }
        let text = monitor.menuBarText
        if text.isEmpty {
            btn.imagePosition = .imageOnly
            btn.title = ""
        } else {
            btn.imagePosition = .imageLeft
            btn.title = " " + text
        }
    }

    @objc private func toggleDropdown(_ sender: AnyObject?) {
        if dropdownVisible {
            closeDropdown()
        } else {
            openDropdown()
        }
    }

    private func ensurePanel() -> (DropdownPanel, PopoverViewController, Bool) {
        if let p = panel, let vc = panelVC {
            return (p, vc, false)
        }
        let vc = PopoverViewController(monitor: monitor)
        vc.onPreferredSizeChanged = { [weak self] size in
            self?.resizeDropdown(to: size)
        }
        vc.onRequestClose = { [weak self] in
            self?.closeDropdown()
        }
        vc.loadViewIfNeeded()
        let size = vc.preferredContentSize

        let p = DropdownPanel(
            contentRect: NSRect(x: 0, y: 0, width: size.width, height: size.height),
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        p.level = .popUpMenu
        p.collectionBehavior = [.canJoinAllSpaces, .ignoresCycle, .transient]
        p.isOpaque = false
        p.backgroundColor = .clear
        p.hasShadow = true
        p.hidesOnDeactivate = false
        p.delegate = self
        p.contentView = vc.view

        panelVC = vc
        panel = p
        return (p, vc, true)
    }

    private func openDropdown() {
        guard let btn = statusItem?.button, let btnWin = btn.window else { return }

        let (p, vc, isNew) = ensurePanel()

        CATransaction.begin()
        CATransaction.setDisableActions(true)

        if !isNew {
            vc.prepareForShow()
        }
        let size = vc.preferredContentSize
        let btnFrame = btnWin.convertToScreen(btn.convert(btn.bounds, to: nil))
        let screen = btnWin.screen ?? NSScreen.main ?? NSScreen.screens.first
        let vf = screen?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
        let x = min(max(vf.minX + 8, btnFrame.midX - size.width / 2), vf.maxX - size.width - 8)
        let y = btnFrame.minY - size.height - 4
        p.setFrame(NSRect(x: x, y: y, width: size.width, height: size.height), display: false)
        vc.view.layoutSubtreeIfNeeded()
        p.displayIfNeeded()

        CATransaction.commit()
        CATransaction.flush()

        dropdownVisible = true
        p.makeKeyAndOrderFront(nil)

        outsideClickMonitor = NSEvent.addGlobalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown]) { [weak self] _ in
            self?.closeDropdown()
        }

        // Switch stream to include full process list right after the frame is painted
        // so killing/restarting the child process never delays opening by even 1 ms.
        DispatchQueue.main.async { [weak self] in
            guard let self, self.dropdownVisible else { return }
            self.monitor.popoverOpen = true
        }
    }

    private func resizeDropdown(to size: NSSize) {
        guard let p = panel else { return }
        if abs(p.frame.width - size.width) < 2 && abs(p.frame.height - size.height) < 2 { return }
        var f = p.frame
        let topY = f.maxY
        f.size = size
        f.origin.y = topY - size.height
        p.setFrame(f, display: dropdownVisible)
    }

    func windowDidResignKey(_ notification: Notification) {
        closeDropdown()
    }

    private func closeDropdown() {
        if let m = outsideClickMonitor {
            NSEvent.removeMonitor(m)
            outsideClickMonitor = nil
        }
        guard dropdownVisible else { return }
        dropdownVisible = false
        panel?.orderOut(nil)
        panelVC?.resetToOverviewOnClose()
        monitor.popoverOpen = false
    }
}
