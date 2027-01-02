#if DEBUG
import KuragariKit
import UIKit

/// A made-up server for looking at the screens without one. Launch arguments:
/// `-demo` (a usual library), `-demo worst` (the hardest names and numbers),
/// `-demo empty`, `-demo offline` (with `-demo-seen`, films were opened before
/// that, and shows only seen in lists) or `-demo slow` (with `-demo-seen`, what
/// is known shows meanwhile). `-demo-code` has Simkl
/// waiting for its code, `-demo-own` has no apps of Kuragari's there and no
/// Seerr, and with `-demo-away` nothing can be reached any more. With `-demo-downloads` the downloads move on, as while some run.
/// `-demo-changed` has another certificate on the server than the one trusted.
/// With `-demo-quiet` nothing in the Calendar airs after today.
///
/// Not final: the tests change the few answers they are about.
nonisolated class Demo: DemoDownloads, @unchecked Sendable {
    static var asked: Demo? {
        // Xcode starts a preview without launch arguments.
        if ProcessInfo.processInfo.environment["XCODE_RUNNING_FOR_PREVIEWS"] == "1" { return Demo(.usual) }
        let arguments = ProcessInfo.processInfo.arguments
        guard let at = arguments.firstIndex(of: "-demo") else { return nil }
        let kind = arguments.indices.contains(at + 1) ? Kind(rawValue: arguments[at + 1]) : nil
        return Demo(kind ?? .usual)
    }

    // MARK: Pictures

    /// A title as the picture it's known by.
    private static var logo: UIImage {
        let words = NSAttributedString(string: "MERIDIAN", attributes: [.font: UIFont.systemFont(ofSize: 110, weight: .black), .foregroundColor: UIColor.white, .kern: 14])
        return UIGraphicsImageRenderer(size: words.size()).image { _ in words.draw(at: .zero) }
    }

    /// The moon over hills for `demo:<number>`, `nil` for a real address.
    static func picture(_ address: String, pixels: Int) -> UIImage? {
        if address == "demo:logo" { return logo }
        guard address.hasPrefix("demo:"), let number = Int(address.dropFirst(5)) else { return nil }
        let hue = (0.7 + Double(number) * 0.17).truncatingRemainder(dividingBy: 1)
        let size = CGSize(width: 480, height: 480)
        // No larger than asked for, like the server's: at full size, a page of
        // them is more than `ArtworkLoader` keeps.
        let format = UIGraphicsImageRendererFormat.preferred()
        format.scale = min(format.scale, CGFloat(pixels) / size.width)
        return UIGraphicsImageRenderer(size: size, format: format).image { image in
            let colors = [UIColor(hue: hue, saturation: 0.45, brightness: 0.75, alpha: 1).cgColor, UIColor(hue: hue, saturation: 0.7, brightness: 0.12, alpha: 1).cgColor]
            if let light = CGGradient(colorsSpace: nil, colors: colors as CFArray, locations: nil) {
                image.cgContext.drawRadialGradient(light, startCenter: CGPoint(x: 260, y: 170), startRadius: 0, endCenter: CGPoint(x: 260, y: 170), endRadius: 330, options: .drawsAfterEndLocation)
            }
            UIColor(white: 0.93, alpha: 1).setFill()
            UIBezierPath(ovalIn: CGRect(x: 235, y: 145, width: 50, height: 50)).fill()
            UIColor(hue: hue, saturation: 0.6, brightness: 0.1, alpha: 1).setFill()
            let hills = UIBezierPath()
            hills.move(to: CGPoint(x: 0, y: 330))
            hills.addCurve(to: CGPoint(x: 480, y: 320), controlPoint1: CGPoint(x: 180, y: 210), controlPoint2: CGPoint(x: 320, y: 400))
            hills.addLine(to: CGPoint(x: 480, y: 480))
            hills.addLine(to: CGPoint(x: 0, y: 480))
            hills.fill()
        }
    }
}
#endif
