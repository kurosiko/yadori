import CoreImage.CIFilterBuiltins
import SwiftUI
import UIKit

struct QrCodeView: View {
    let content: String
    private static let context = CIContext()

    var body: some View {
        if let image = generateImage(from: content) {
            Image(uiImage: image)
                .interpolation(.none)
                .resizable()
                .scaledToFit()
                .frame(width: 220, height: 220)
                .accessibilityLabel(L("action_show_qr"))
        } else {
            Image(systemName: "qrcode")
                .font(.largeTitle)
                .frame(width: 220, height: 220)
        }
    }

    private func generateImage(from text: String) -> UIImage? {
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(text.utf8)
        filter.correctionLevel = "M"
        guard let outputImage = filter.outputImage else { return nil }
        let scaled = outputImage.transformed(by: CGAffineTransform(scaleX: 8, y: 8))
        guard let cgImage = Self.context.createCGImage(scaled, from: scaled.extent) else { return nil }
        return UIImage(cgImage: cgImage)
    }
}
