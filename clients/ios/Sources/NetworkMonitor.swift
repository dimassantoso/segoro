import Foundation
import Network

/// Watches network path transitions so eligible key-based SSH sessions can auto-reconnect
/// cleanly after Wi-Fi / cellular switches or returning from background.
final class NetworkMonitor: ObservableObject {
    private let monitor = NWPathMonitor()
    private let queue = DispatchQueue(label: "com.segoro.terminal.netmonitor")
    private var wasUnsatisfied = false
    var onNetworkRestored: (() -> Void)?

    @Published private(set) var isConnected: Bool = true

    func start() {
        monitor.pathUpdateHandler = { [weak self] path in
            guard let self else { return }
            let satisfied = path.status == .satisfied
            DispatchQueue.main.async {
                self.isConnected = satisfied
                if !satisfied {
                    self.wasUnsatisfied = true
                } else if self.wasUnsatisfied {
                    self.wasUnsatisfied = false
                    DispatchQueue.main.asyncAfter(deadline: .now() + 1.0) {
                        self.onNetworkRestored?()
                    }
                }
            }
        }
        monitor.start(queue: queue)
    }

    func stop() {
        monitor.cancel()
    }
}
