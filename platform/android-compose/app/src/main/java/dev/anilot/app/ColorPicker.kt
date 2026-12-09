package dev.anilot.app

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp

/** `0xRRGGBB` → [оттенок 0–360, насыщенность 0–1, яркость 0–1]. */
fun accentToHsv(color: Long): FloatArray {
    val hsv = FloatArray(3)
    android.graphics.Color.colorToHSV((0xFF000000 or color).toInt(), hsv)
    return hsv
}

/** [оттенок, насыщенность, яркость] → `0xRRGGBB`. */
fun accentFromHsv(hsv: FloatArray): Long = (android.graphics.Color.HSVToColor(hsv) and 0xFFFFFF).toLong()

/**
 * Выбор абсолютно любого цвета: квадрат «насыщенность × яркость» и полоса оттенков.
 * Нажатие и протягивание пальцем сразу меняют цвет.
 */
@Composable
fun AccentPicker(hsv: FloatArray, onChange: (FloatArray) -> Unit, modifier: Modifier = Modifier) {
    var svSize by remember { mutableStateOf(IntSize.Zero) }
    var hueSize by remember { mutableStateOf(IntSize.Zero) }
    val current by rememberUpdatedState(hsv)
    val emit by rememberUpdatedState(onChange)

    fun pickSv(p: Offset) {
        val s = (p.x / svSize.width.coerceAtLeast(1)).coerceIn(0f, 1f)
        val v = 1f - (p.y / svSize.height.coerceAtLeast(1)).coerceIn(0f, 1f)
        emit(floatArrayOf(current[0], s, v))
    }

    fun pickHue(p: Offset) {
        val h = (p.x / hueSize.width.coerceAtLeast(1)).coerceIn(0f, 1f) * 359.99f
        emit(floatArrayOf(h, current[1], current[2]))
    }

    val outline = pal.border
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(14.dp)) {
        Box(
            Modifier.fillMaxWidth().height(190.dp).clip(RoundedCornerShape(12.dp))
                .border(1.dp, outline, RoundedCornerShape(12.dp))
                .onSizeChanged { svSize = it }
                .pointerInput(Unit) { detectTapGestures { pickSv(it) } }
                .pointerInput(Unit) { detectDragGestures(onDragStart = { pickSv(it) }) { change, _ -> pickSv(change.position) } },
        ) {
            Canvas(Modifier.fillMaxSize()) {
                drawRect(Color.hsv(hsv[0], 1f, 1f))
                drawRect(Brush.horizontalGradient(listOf(Color.White, Color.Transparent)))
                drawRect(Brush.verticalGradient(listOf(Color.Transparent, Color.Black)))
                val c = Offset(hsv[1] * size.width, (1f - hsv[2]) * size.height)
                drawCircle(Color.Black, 12.dp.toPx(), c, style = Stroke(2.dp.toPx()))
                drawCircle(Color.White, 10.dp.toPx(), c, style = Stroke(2.dp.toPx()))
            }
        }
        Box(
            Modifier.fillMaxWidth().height(30.dp).clip(RoundedCornerShape(15.dp))
                .border(1.dp, outline, RoundedCornerShape(15.dp))
                .onSizeChanged { hueSize = it }
                .pointerInput(Unit) { detectTapGestures { pickHue(it) } }
                .pointerInput(Unit) { detectDragGestures(onDragStart = { pickHue(it) }) { change, _ -> pickHue(change.position) } },
        ) {
            Canvas(Modifier.fillMaxSize()) {
                val rainbow = listOf(0f, 60f, 120f, 180f, 240f, 300f, 360f).map { Color.hsv(it.coerceAtMost(359.9f), 1f, 1f) }
                drawRect(Brush.horizontalGradient(rainbow))
                val x = hsv[0] / 360f * size.width
                drawCircle(Color.Black, 13.dp.toPx(), Offset(x, size.height / 2), style = Stroke(2.dp.toPx()))
                drawCircle(Color.White, 11.dp.toPx(), Offset(x, size.height / 2), style = Stroke(2.dp.toPx()))
            }
        }
    }
}
