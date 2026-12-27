package com.anora.music

import android.content.Context
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.SpringSpec
import androidx.compose.animation.core.spring
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.PI
import org.xmlpull.v1.XmlPullParser

/** iOS's colours, light and dark. */
object Ink {
    val accent = Color(0.98f, 0.18f, 0.28f)
    val primary @Composable get() = if (isSystemInDarkTheme()) Color.White else Color.Black
    val secondary @Composable get() = if (isSystemInDarkTheme()) Color(235, 235, 245, 153) else Color(60, 60, 67, 153)
    val tertiary @Composable get() = if (isSystemInDarkTheme()) Color(235, 235, 245, 76) else Color(60, 60, 67, 76)
    val background @Composable get() = if (isSystemInDarkTheme()) Color.Black else Color.White
    val raised @Composable get() = if (isSystemInDarkTheme()) Color(0xFF1C1C1E) else Color(0xFFF2F2F7)
    val fill @Composable get() = if (isSystemInDarkTheme()) Color(118, 118, 128, 61) else Color(118, 118, 128, 31)
    val line @Composable get() = if (isSystemInDarkTheme()) Color(84, 84, 88, 153) else Color(60, 60, 67, 73)
    val glass @Composable get() = if (isSystemInDarkTheme()) Color(0xFF1E1E20) else Color(0xFFFAFAFC)
}

/** iOS's springs, by their length and bounce. */
fun <T> bouncy(seconds: Double, bounce: Double = 0.0, threshold: T? = null): SpringSpec<T> {
    val speed = 2 * PI / seconds
    return spring((1 - bounce).toFloat(), (speed * speed).toFloat(), threshold)
}

private var family: FontFamily? = null

/** The desktop app's fonts for Windows: a regular one and a bold one. */
@Composable
fun font(): FontFamily = family ?: LocalContext.current.applicationContext.assets.let {
    FontFamily(Font("AnoraSFProDisplay-Regular.ttf", it, FontWeight.Normal), Font("AnoraSFProDisplay-Bold.ttf", it, FontWeight.Bold))
}.also { family = it }

@Composable
fun Text(
    text: String, size: Int = 17, modifier: Modifier = Modifier, weight: FontWeight = FontWeight.Normal, color: Color = Ink.primary,
    lines: Int = 1, align: TextAlign = TextAlign.Start, height: TextUnit = TextUnit.Unspecified,
) = BasicText(
    text, modifier, maxLines = lines, overflow = TextOverflow.Ellipsis,
    style = TextStyle(color, size.sp, weight, fontFamily = font(), textAlign = align, lineHeight = height),
)

val Semibold = FontWeight.SemiBold
val Bold = FontWeight.Bold

/** A press the iOS way: what's under the finger fades. A long press is optional. */
@OptIn(ExperimentalFoundationApi::class)
fun Modifier.tap(enabled: Boolean = true, label: String? = null, faded: Float = 0.45f, onLong: (() -> Unit)? = null, onTap: () -> Unit) = composed {
    val presses = remember { MutableInteractionSource() }
    val pressed by presses.collectIsPressedAsState()
    val haptic = LocalHapticFeedback.current
    combinedClickable(presses, null, enabled, label, Role.Button, onLongClick = onLong?.let { { haptic.performHapticFeedback(HapticFeedbackType.LongPress); it() } }, onClick = onTap)
        .alpha(if (pressed) faded else 1f)
}

private val icons = HashMap<String, ImageVector>()

/** One of the desktop app's icons (crates/ui/icons/web). `label` is what a screen reader says. */
@Composable
fun Icon(name: String, size: Dp, color: Color = Ink.primary, modifier: Modifier = Modifier, label: String? = null) {
    val context = LocalContext.current
    val icon = icons.getOrPut(name) { readIcon(context, name) }
    Image(rememberVectorPainter(icon), label, modifier.size(size), colorFilter = ColorFilter.tint(color))
}

/** The parts of SVG these icons use. */
private fun readIcon(context: Context, name: String): ImageVector = context.assets.open("$name.svg").use { file ->
    val xml = android.util.Xml.newPullParser().apply { setInput(file, null) }
    fun text(name: String): String? = xml.getAttributeValue(null, name)
    fun number(name: String) = text(name)?.toFloat() ?: 0f
    lateinit var out: ImageVector.Builder
    var fill = "currentColor"
    var stroke = "none"
    var width = 1f
    var round = false
    while (xml.next() != XmlPullParser.END_DOCUMENT) {
        if (xml.eventType != XmlPullParser.START_TAG) continue
        val path = when (xml.name) {
            "svg" -> {
                val (x, y, w, h) = text("viewBox")!!.split(' ').map { it.toFloat() }
                out = ImageVector.Builder(name, 24.dp, 24.dp, w, h).addGroup(translationX = -x, translationY = -y)
                fill = text("fill") ?: fill
                stroke = text("stroke") ?: stroke
                width = text("stroke-width")?.toFloat() ?: width
                round = text("stroke-linecap") == "round"
                null
            }
            "path" -> text("d")
            "line" -> "M${number("x1")} ${number("y1")}L${number("x2")} ${number("y2")}"
            "circle", "ellipse" -> {
                val rx = if (xml.name == "circle") number("r") else number("rx")
                val ry = if (xml.name == "circle") rx else number("ry")
                "M${number("cx") - rx} ${number("cy")}a$rx $ry 0 1 0 ${rx * 2} 0a$rx $ry 0 1 0 ${-rx * 2} 0z"
            }
            "rect" -> {
                val r = maxOf(number("rx"), 0.001f)
                val w = number("width") - 2 * r
                val h = number("height") - 2 * r
                "M${number("x") + r} ${number("y")}h${w}a$r $r 0 0 1 $r ${r}v${h}a$r $r 0 0 1 ${-r} ${r}h${-w}a$r $r 0 0 1 ${-r} ${-r}v${-h}a$r $r 0 0 1 $r ${-r}z"
            }
            else -> null
        } ?: continue
        val black = SolidColor(Color.Black)
        out.addPath(
            addPathNodes(path),
            if (text("fill-rule") == "evenodd") PathFillType.EvenOdd else PathFillType.NonZero,
            fill = black.takeIf { (text("fill") ?: fill) != "none" },
            stroke = black.takeIf { (text("stroke") ?: stroke) != "none" },
            fillAlpha = text("opacity")?.toFloat() ?: 1f,
            strokeAlpha = text("opacity")?.toFloat() ?: 1f,
            strokeLineWidth = text("stroke-width")?.toFloat() ?: width,
            strokeLineCap = if (round) StrokeCap.Round else StrokeCap.Butt,
            strokeLineJoin = if (round) StrokeJoin.Round else StrokeJoin.Miter,
        )
    }
    out.clearGroup().build()
}
