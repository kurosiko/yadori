import CoreImage.CIFilterBuiltins
import SwiftUI
import UIKit

struct QrCodeView: View {
    let content: String
    private let context = CIContext()
    private let filter = CIFilter.qrCodeGenerator()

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
        filter.message = Data(text.utf8)
        filter.correctionLevel = "M"
        guard let outputImage = filter.outputImage else { return nil }
        let scaled = outputImage.transformed(by: CGAffineTransform(scaleX: 8, y: 8))
        guard let cgImage = context.createCGImage(scaled, from: scaled.extent) else { return nil }
        return UIImage(cgImage: cgImage)
    }
}
