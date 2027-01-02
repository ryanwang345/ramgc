import SwiftUI

@main
struct VitalsMenuApp: App {
    @StateObject private var monitor = MonitorService()

    var body: some Scene {
        MenuBarExtra {
            MenuBarPopoverView(monitor: monitor)
        } label: {
            HStack(spacing: 4) {
                Image(systemName: "waveform.path.ecg")
                if !monitor.menuBarText.isEmpty {
                    Text(monitor.menuBarText)
                        .font(.system(size: 12, weight: .medium, design: .monospaced))
                        .monospacedDigit()
                }
            }
        }
        .menuBarExtraStyle(.window)
    }
}
