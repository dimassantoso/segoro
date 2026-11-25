import SwiftUI

@main
struct SegoroApp: App {
    var body: some Scene {
        WindowGroup {
            TerminalScreenView()
                .preferredColorScheme(.dark)
        }
    }
}
