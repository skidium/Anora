package com.anora.music

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlin.math.roundToInt

// The pieces a settings page is made of, as iOS draws them.

/** Rows on one rounded card, with a small title above and an explanation below. */
@Composable
fun Group(title: String? = null, footer: String? = null, content: @Composable ColumnScope.() -> Unit) = Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 26.dp)) {
    if (title != null) Text(title, 15, Modifier.padding(16.dp, 0.dp, 16.dp, 7.dp), Semibold, Ink.secondary)
    Column(Modifier.fillMaxWidth().background(Ink.raised, RoundedCornerShape(22.dp)).padding(vertical = 2.dp), content = content)
    if (footer != null) Text(footer, 13, Modifier.padding(16.dp, 7.dp, 16.dp, 0.dp), color = Ink.secondary, lines = 8)
}

@Composable
fun Row(title: String, about: String? = null, value: String? = null, color: Color = Ink.primary, icon: String? = null, arrow: Boolean = false, onTap: (() -> Unit)? = null, end: @Composable () -> Unit = {}) = Row(
    (if (onTap != null) Modifier.tap(onTap = onTap) else Modifier).fillMaxWidth().heightIn(min = 50.dp).padding(16.dp, 8.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    if (icon != null) Icon(icon, 22.dp, Ink.accent)
    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
        Text(title, 17, color = color, lines = 2)
        if (!about.isNullOrEmpty()) Text(about, 13, color = Ink.secondary, lines = 5)
    }
    if (value != null) Text(value, 17, Modifier.widthIn(max = 170.dp), color = Ink.secondary)
    if (arrow) Icon("lucide-chevron-right", 17.dp, Ink.tertiary)
    end()
}

@Composable
fun Switch(title: String, on: Boolean, about: String? = null, set: (Boolean) -> Unit) = Box(Modifier.semantics(true) { toggleableState = ToggleableState(on) }) {
    Row(title, about, onTap = { set(!on) }) {
        val track by animateColorAsState(if (on) Color(0xFF34C759) else Ink.fill)
        val knob by animateDpAsState(if (on) 22.dp else 2.dp, bouncy(0.3))
        Box(Modifier.size(51.dp, 31.dp).background(track, CircleShape), Alignment.CenterStart) {
            Box(Modifier.offset { androidx.compose.ui.unit.IntOffset(knob.roundToPx(), 0) }.size(27.dp).shadow(2.dp, CircleShape).background(Color.White, CircleShape))
        }
    }
}

/** A row that opens a menu; the choice made is on its right. */
@Composable
fun <T> Pick(title: String, now: T, choices: List<Pair<T, String>>, about: String? = null, set: (T) -> Unit) = Box {
    var open by remember { mutableStateOf(false) }
    Row(title, about, choices.firstOrNull { it.first == now }?.second ?: "$now", onTap = { open = true }) { Icon("lucide-chevrons-up-down", 15.dp, Ink.secondary) }
    Box(Modifier.align(Alignment.BottomEnd)) {
        Menu(open, { open = false }) { choices.map { (value, name) -> Choice(name, if (value == now) "lucide-check" else null) { set(value) } } }
    }
}

/** A row with a slider under its name. It is set when the finger lets go. */
@Composable
fun Slide(title: String, value: Float, range: ClosedFloatingPointRange<Float>, step: Float, show: (Float) -> String, set: (Float) -> Unit) = Column(Modifier.padding(16.dp, 10.dp)) {
    var held by remember { mutableStateOf<Float?>(null) }
    val now = held ?: value
    fun near(share: Float) = ((range.start + share.coerceIn(0f, 1f) * (range.endInclusive - range.start)) / step).roundToInt() * step
    val latest by rememberUpdatedState(set)
    Row(Modifier.fillMaxWidth()) {
        Text(title, 17, Modifier.weight(1f))
        Text(show(now), 17, color = Ink.secondary)
    }
    BoxWithConstraints(
        Modifier.fillMaxWidth().height(38.dp).semantics {
            contentDescription = title
            stateDescription = show(now)
            progressBarRangeInfo = ProgressBarRangeInfo(now, range)
            setProgress { latest((it / step).roundToInt() * step); true }
        }.pointerInput(range, step) { detectTapGestures { latest(near(it.x / size.width)) } }.pointerInput(range, step) {
            detectHorizontalDragGestures(onDragEnd = { held?.let(latest); held = null }, onDragCancel = { held = null }) { change, _ -> held = near(change.position.x / size.width) }
        },
        Alignment.CenterStart,
    ) {
        val share = ((now - range.start) / (range.endInclusive - range.start)).coerceIn(0f, 1f)
        Box(Modifier.fillMaxWidth().height(6.dp).background(Ink.fill, CircleShape))
        Box(Modifier.fillMaxWidth(share).height(6.dp).background(Ink.accent, CircleShape))
        Box(Modifier.offset(x = (maxWidth - 26.dp) * share).size(26.dp).shadow(3.dp, CircleShape).background(Color.White, CircleShape))
    }
}

@Composable
fun Field(text: String, hint: String, modifier: Modifier = Modifier, hidden: Boolean = false, onText: (String) -> Unit) = Box(modifier.fillMaxWidth().background(Ink.fill, RoundedCornerShape(14.dp)).padding(14.dp, 12.dp)) {
    if (text.isEmpty()) Text(hint, 17, color = Ink.tertiary)
    BasicTextField(text, onText, Modifier.fillMaxWidth().semantics { contentDescription = hint }, singleLine = true, textStyle = TextStyle(Ink.primary, 17.sp, fontFamily = font()), cursorBrush = SolidColor(Ink.accent),
        visualTransformation = if (hidden) PasswordVisualTransformation() else VisualTransformation.None, keyboardOptions = if (hidden) KeyboardOptions(keyboardType = KeyboardType.Password) else KeyboardOptions.Default)
}

@Composable
fun Capsule(title: String, modifier: Modifier = Modifier, plain: Boolean = false, enabled: Boolean = true, onTap: () -> Unit) = Box(
    modifier.height(48.dp).tap(enabled, onTap = onTap).background(if (plain) Ink.fill else Ink.accent.copy(if (enabled) 1f else 0.4f), CircleShape), Alignment.Center,
) { Text(title, 17, weight = Semibold, color = if (plain) Ink.primary else Color.White, align = TextAlign.Center) }

/** The card in the middle of the screen: a message, a question, or something to type. */
object Card {
    var open by mutableStateOf<(@Composable () -> Unit)?>(null)
    fun close() { open = null }

    fun say(title: String, text: String) { open = { Body(title, text) { Capsule("OK", Modifier.fillMaxWidth()) { close() } } } }

    fun ask(title: String, text: String, yes: String, no: String = "Cancel", run: () -> Unit) {
        open = { Body(title, text) { Buttons(yes, true, no) { close(); run() } } }
    }

    fun type(title: String, fields: List<Pair<String, String>>, yes: String, run: (List<String>) -> Unit) {
        open = {
            val texts = remember { mutableStateListOf<String>().apply { addAll(fields.map { it.second }) } }
            Body(title, null) {
                fields.forEachIndexed { i, (hint, _) -> Field(texts[i], hint) { texts[i] = it } }
                Buttons(yes, texts[0].isNotBlank()) { val typed = texts.map { it.trim() }; close(); run(typed) }
            }
        }
    }

    @Composable
    fun Body(title: String, text: String?, content: @Composable ColumnScope.() -> Unit) = Dialog(::close, DialogProperties(usePlatformDefaultWidth = false)) {
        Column(Modifier.width(310.dp).background(Ink.glass, RoundedCornerShape(30.dp)).verticalScroll(rememberScrollState()).padding(18.dp), Arrangement.spacedBy(12.dp)) {
            Text(title, 17, Modifier.padding(horizontal = 8.dp), Semibold, lines = 3)
            if (text != null) Text(text, 15, Modifier.padding(horizontal = 8.dp), lines = 12, color = Ink.secondary)
            content()
        }
    }

    @Composable
    private fun Buttons(yes: String, enabled: Boolean, no: String = "Cancel", run: () -> Unit) = Row(Modifier.padding(top = 4.dp), Arrangement.spacedBy(10.dp)) {
        Capsule(no, Modifier.weight(1f), plain = true) { close() }
        Capsule(yes, Modifier.weight(1f), enabled = enabled, onTap = run)
    }
}
