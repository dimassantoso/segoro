import SwiftUI

/// Shown once over the terminal, the first time the app opens.
struct WelcomeView: View {
    let onConnect: () -> Void
    let onOpenTerminal: () -> Void

    private static let tips: [(title: String, body: String)] = [
        ("Type directly on the canvas", "Tap anywhere to open the keyboard. The bottom keybar holds ESC, TAB, CTRL and arrows."),
        ("Hold for more actions", "Press and hold text to select and copy. Hold a tab to rename or duplicate it."),
        ("Keep SSH sessions alive", "With a key or saved password, Segoro reconnects when you come back.")
    ]

    private let bgKey = Color(red: 28/255, green: 28/255, blue: 28/255)
    private let bgKeyPressed = Color(red: 42/255, green: 42/255, blue: 42/255)
    private let accentSubtleBg = Color(red: 19/255, green: 34/255, blue: 54/255)
    private let accentSubtlePressed = Color(red: 27/255, green: 49/255, blue: 77/255)
    private let lineHair = Color(red: 34/255, green: 34/255, blue: 34/255)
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
                        .frame(width: 184)
                        .accessibilityLabel("Segoro")
                    Text("A real terminal on your phone.")
                        .font(.system(size: 16))
                        .foregroundColor(textInk)
                        .padding(.top, 18)

                    Rectangle()
                        .fill(lineHair)
                        .frame(height: 1)
                        .padding(.top, 28)
                        .padding(.bottom, 4)

                    ForEach(Self.tips, id: \.title) { tip in
                        VStack(alignment: .leading, spacing: 4) {
                            Text(tip.title)
                                .font(.system(size: 14, weight: .semibold))
                                .foregroundColor(textInk)
                            Text(tip.body)
                                .font(.system(size: 13.5))
                                .foregroundColor(textSecondary)
                        }
                        .padding(.top, 20)
                    }

                    Button(action: onConnect) {
                        Text("Connect to a server")
                            .font(.system(size: 15, weight: .semibold))
                            .foregroundColor(textInk)
                            .frame(maxWidth: .infinity, minHeight: 48)
                    }
                    .buttonStyle(WelcomeFlatButtonStyle(
                        fill: accentSubtleBg,
                        pressedFill: accentSubtlePressed,
                        stroke: accent
                    ))
                    .padding(.top, 36)

                    Button(action: onOpenTerminal) {
                        Text("Open local terminal")
                            .font(.system(size: 15))
                            .foregroundColor(textSecondary)
                            .frame(maxWidth: .infinity, minHeight: 48)
                    }
                    .buttonStyle(WelcomeFlatButtonStyle(
                        fill: bgKey,
                        pressedFill: bgKeyPressed,
                        stroke: lineControl
                    ))
                    .padding(.top, 12)
                }
                .padding(.horizontal, 24)
                .padding(.vertical, 36)
                .frame(maxWidth: 480, minHeight: geo.size.height)
                .frame(maxWidth: .infinity)
            }
        }
        .background(Color.black.ignoresSafeArea())
    }
}

private struct WelcomeFlatButtonStyle: ButtonStyle {
    let fill: Color
    let pressedFill: Color
    let stroke: Color

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(configuration.isPressed ? pressedFill : fill)
            .overlay(RoundedRectangle(cornerRadius: 6).stroke(stroke, lineWidth: 1))
            .cornerRadius(6)
    }
}
