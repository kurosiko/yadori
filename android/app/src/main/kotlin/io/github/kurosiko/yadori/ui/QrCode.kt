package io.github.kurosiko.yadori.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter

/**
 * Pure-Kotlin QR matrix generator using ZXing core so unit tests run on JVM without Bitmap.
 */
fun generateQrMatrix(content: String, quietSize: Int = 33): List<BooleanArray> {
    require(content.isNotBlank()) { "QR content must not be blank" }
    val matrix = QRCodeWriter().encode(content, BarcodeFormat.QR_CODE, quietSize, quietSize)
    return List(matrix.height) { y ->
        BooleanArray(matrix.width) { x -> matrix.get(x, y) }
    }
}

@Composable
fun QrCodeCanvas(
    content: String,
    modifier: Modifier = Modifier,
    size: Dp = 220.dp,
) {
    val rows = remember(content) { generateQrMatrix(content) }
    Canvas(
        modifier = modifier
            .size(size)
            .background(Color.White),
    ) {
        if (rows.isEmpty() || rows[0].isEmpty()) return@Canvas
        val cellW = this.size.width / rows[0].size.toFloat()
        val cellH = this.size.height / rows.size.toFloat()
        rows.forEachIndexed { y, row ->
            row.forEachIndexed { x, filled ->
                if (filled) {
                    drawRect(
                        color = Color.Black,
                        topLeft = Offset(x * cellW, y * cellH),
                        size = Size(cellW + 0.5f, cellH + 0.5f),
                    )
                }
            }
        }
    }
}
