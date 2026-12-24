import SwiftUI

/// Shown once over the terminal, the first time the app opens.
struct WelcomeView: View {
    let onConnect: () -> Void
    let onOpenTerminal: () -> Void

    private static let tips: [(title: String, body: String)] = [
        ("Type on the screen", "Tap the terminal to open the keyboard. The bottom row has ESC, TAB, CTRL and arrows."),
        ("Press and hold", "Hold text to copy it. Hold a tab to rename or duplicate it."),
        ("Stay connected", "With a key or saved password, Segoro reconnects when you come back.")
    ]

    private let bgKey = Color(red: 28/255, green: 28/255, blue: 28/255)
    private let lineControl = Color(red: 51/255, green: 51/255, blue: 51/255)
    private let textInk = Color(red: 242/255, green: 242/255, blue: 242/255)
    private let textSecondary = Color(red: 180/255, green: 180/255, blue: 180/255)
    private let accent = Color(red: 88/255, green: 166/255, blue: 255/255)

    var body: some View {
        GeometryReader { geo in
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    Image("Logo")
                        .resizable()
                        .scaledToFit()
                        .frame(width: 200)
                        .accessibilityLabel("Segoro")
                    Text("A real terminal on your phone.")
                        .font(.system(size: 16))
                        .foregroundColor(textInk)
                        .padding(.top, 20)
                        .padding(.bottom, 16)
                    ForEach(Self.tips, id: \.title) { tip in
                        VStack(alignment: .leading, spacing: 4) {
                            Text(tip.title)
                                .font(.system(size: 14, weight: .semibold))
                                .foregroundColor(textInk)
                            Text(tip.body)
                                .font(.system(size: 14))
                                .foregroundColor(textSecondary)
                        }
                        .padding(.top, 20)
                    }
                    button("Connect to a server", stroke: accent, action: onConnect)
                        .padding(.top, 40)
                    button("Open the terminal", stroke: lineControl, action: onOpenTerminal)
                        .padding(.top, 12)
                }
                .padding(28)
                .frame(maxWidth: 480, minHeight: geo.size.height)
                .frame(maxWidth: .infinity)
            }
        }
        .background(Color.black.ignoresSafeArea())
    }

    private func button(_ label: String, stroke: Color, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(label)
                .font(.system(size: 15))
                .foregroundColor(textInk)
                .frame(maxWidth: .infinity, minHeight: 48)
                .background(bgKey)
                .overlay(RoundedRectangle(cornerRadius: 6).stroke(stroke, lineWidth: 1))
                .cornerRadius(6)
        }
    }
}
