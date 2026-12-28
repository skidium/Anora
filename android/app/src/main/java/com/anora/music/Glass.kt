package com.anora.music

import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.Paint
import android.graphics.RenderEffect
import android.graphics.RuntimeShader
import android.graphics.Shader
import android.os.Build
import androidx.annotation.RequiresApi
import androidx.compose.foundation.border
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.ClipOp
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.asComposeRenderEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import kotlin.math.PI
import kotlin.math.roundToInt

/*
 * Liquid glass. The two shaders at the end are from Kyant0/backdrop 2.0.0 (https://github.com/Kyant0/backdrop),
 * changed to take one corner radius. The settings and the sliding lens follow BitChord's bar (GPL-3.0), which uses them.
 *
 * Copyright 2025 Kyant
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

/** What shows through the bars: the picture of the pages under them. */
val LocalBackdrop = staticCompositionLocalOf<GraphicsLayer?> { null }

/** Whether this phone can bend a picture (Android 13). Android 12 only blurs, and older ones get a plain bar. */
val bends = Build.VERSION.SDK_INT >= 33

/** The picture is blurred anyway, so a third of its size is enough. */
private const val SMALLER = 1 / 3f

/** A pill of glass over the pages. */
fun Modifier.glass() = composed {
    val under = LocalBackdrop.current
    val own = rememberGraphicsLayer()
    val lens = remember { if (bends) Lens() else null }
    var at by remember { mutableStateOf(Offset.Zero) }
    // Black letters need more white behind them than white ones need black.
    val tint = Ink.glass.copy(if (under == null || Build.VERSION.SDK_INT < 31) 0.96f else if (isDark()) 0.4f else 0.58f)
    val clear = under != null && Build.VERSION.SDK_INT >= 31
    onGloballyPositioned { at = it.positionInRoot() }
        .shadow(12.dp, CircleShape, ambientColor = Color.Black.copy(0.3f), spotColor = Color.Black.copy(0.3f))
        .clip(CircleShape)
        .drawBehind {
            if (clear) {
                val small = IntSize((size.width * SMALLER).roundToInt().coerceAtLeast(1), (size.height * SMALLER).roundToInt().coerceAtLeast(1))
                val blur = 8.dp.toPx() * SMALLER
                val soft = RenderEffect.createBlurEffect(blur, blur, RenderEffect.createColorFilterEffect(vivid), Shader.TileMode.CLAMP)
                val bend = 24.dp.toPx() * SMALLER
                own.renderEffect = (if (lens != null) RenderEffect.createChainEffect(lens.bend(small.toSize(), bend, bend), soft) else soft).asComposeRenderEffect()
                own.record(size = small) { scale(SMALLER, Offset.Zero) { translate(-at.x, -at.y) { drawLayer(under) } } }
                scale(size.width / small.width, size.height / small.height, Offset.Zero) { drawLayer(own) }
            }
            drawRect(tint)
            if (lens != null) rim(lens, Rect(Offset.Zero, size), 1f)
        }
        .border(0.5.dp, Ink.primary.copy(0.1f), CircleShape)
}

private val vivid = ColorMatrixColorFilter(ColorMatrix().apply { setSaturation(1.5f) })

/** Draws a clear lens at `place`, over whatever `scene` draws. `strength` fades it in from 0 to 1. */
@RequiresApi(33)
fun DrawScope.lens(lens: Lens, layer: GraphicsLayer, place: Rect, strength: Float, scene: DrawScope.() -> Unit) {
    val outline = Path().apply { addRoundRect(RoundRect(place, CornerRadius(place.minDimension / 2))) }
    clipPath(outline, ClipOp.Difference) {
        drawIntoCanvas {
            lens.shade.setShadowLayer(12.dp.toPx(), 0f, 2.dp.toPx(), Color.Black.copy(0.3f * strength).toArgb())
            it.nativeCanvas.drawRoundRect(place.left, place.top, place.right, place.bottom, place.minDimension / 2, place.minDimension / 2, lens.shade)
        }
    }
    val whole = IntSize(place.width.roundToInt().coerceAtLeast(1), place.height.roundToInt().coerceAtLeast(1))
    layer.renderEffect = lens.bend(whole.toSize(), 12.dp.toPx() * strength, 14.dp.toPx() * strength).asComposeRenderEffect()
    layer.record(size = whole) { translate(-place.left, -place.top) { scene() } }
    clipPath(outline) {
        translate(place.left, place.top) { drawLayer(layer) }
        rim(lens, place, strength)
    }
}

/** The light along the edge, brightest at two opposite corners. The outer half of the line is clipped away. */
@RequiresApi(33)
private fun DrawScope.rim(lens: Lens, place: Rect, strength: Float) = translate(place.left, place.top) {
    drawRoundRect(lens.light(place.size), size = place.size, cornerRadius = CornerRadius(place.minDimension / 2), alpha = strength, style = Stroke(1.5.dp.toPx()), blendMode = BlendMode.Plus)
}

@RequiresApi(33)
class Lens {
    val shade = Paint(Paint.ANTI_ALIAS_FLAG)
    private val bend = RuntimeShader(BEND)
    private val light = RuntimeShader(LIGHT)

    fun bend(size: Size, height: Float, amount: Float): RenderEffect {
        bend.setFloatUniform("size", size.width, size.height)
        bend.setFloatUniform("radius", size.minDimension / 2)
        bend.setFloatUniform("refractionHeight", height.coerceAtLeast(0.01f))
        bend.setFloatUniform("refractionAmount", -amount)
        bend.setFloatUniform("depthEffect", 1f)
        bend.setFloatUniform("chromaticAberration", 1f)
        return RenderEffect.createRuntimeShaderEffect(bend, "content")
    }

    fun light(size: Size): ShaderBrush {
        light.setFloatUniform("size", size.width, size.height)
        light.setFloatUniform("radius", size.minDimension / 2)
        light.setColorUniform("color", Color.White.copy(0.5f).toArgb())
        light.setFloatUniform("angle", (PI / 4).toFloat())
        light.setFloatUniform("falloff", 1f)
        return ShaderBrush(light)
    }
}

private const val OUTLINE = """
float sdRoundedRect(float2 coord, float2 halfSize, float radius) {
    float2 cornerCoord = abs(coord) - (halfSize - float2(radius));
    float outside = length(max(cornerCoord, 0.0)) - radius;
    float inside = min(max(cornerCoord.x, cornerCoord.y), 0.0);
    return outside + inside;
}

float2 gradSdRoundedRect(float2 coord, float2 halfSize, float radius) {
    float2 cornerCoord = abs(coord) - (halfSize - float2(radius));
    if (cornerCoord.x >= 0.0 || cornerCoord.y >= 0.0) {
        return sign(coord) * normalize(max(cornerCoord, 0.0));
    } else {
        float gradX = step(cornerCoord.y, cornerCoord.x);
        return sign(coord) * float2(gradX, 1.0 - gradX);
    }
}"""

private const val BEND = """
uniform shader content;

uniform float2 size;
uniform float radius;
uniform float refractionHeight;
uniform float refractionAmount;
uniform float depthEffect;
uniform float chromaticAberration;

$OUTLINE

float circleMap(float x) {
    return 1.0 - sqrt(1.0 - x * x);
}

half4 main(float2 coord) {
    float2 halfSize = size * 0.5;
    float2 centeredCoord = coord - halfSize;

    float sd = sdRoundedRect(centeredCoord, halfSize, radius);
    if (-sd >= refractionHeight) {
        return content.eval(coord);
    }
    sd = min(sd, 0.0);

    float d = circleMap(1.0 - -sd / refractionHeight) * refractionAmount;
    float gradRadius = min(radius * 1.5, min(halfSize.x, halfSize.y));
    float2 grad = normalize(gradSdRoundedRect(centeredCoord, halfSize, gradRadius) + depthEffect * normalize(centeredCoord));

    float2 refractedCoord = coord + d * grad;
    float dispersionIntensity = chromaticAberration * ((centeredCoord.x * centeredCoord.y) / (halfSize.x * halfSize.y));
    float2 dispersedCoord = d * grad * dispersionIntensity;

    half4 color = half4(0.0);

    half4 red = content.eval(refractedCoord + dispersedCoord);
    color.r += red.r / 3.5;
    color.a += red.a / 7.0;

    half4 orange = content.eval(refractedCoord + dispersedCoord * (2.0 / 3.0));
    color.r += orange.r / 3.5;
    color.g += orange.g / 7.0;
    color.a += orange.a / 7.0;

    half4 yellow = content.eval(refractedCoord + dispersedCoord * (1.0 / 3.0));
    color.r += yellow.r / 3.5;
    color.g += yellow.g / 3.5;
    color.a += yellow.a / 7.0;

    half4 green = content.eval(refractedCoord);
    color.g += green.g / 3.5;
    color.a += green.a / 7.0;

    half4 cyan = content.eval(refractedCoord - dispersedCoord * (1.0 / 3.0));
    color.g += cyan.g / 3.5;
    color.b += cyan.b / 3.0;
    color.a += cyan.a / 7.0;

    half4 blue = content.eval(refractedCoord - dispersedCoord * (2.0 / 3.0));
    color.b += blue.b / 3.0;
    color.a += blue.a / 7.0;

    half4 purple = content.eval(refractedCoord - dispersedCoord);
    color.r += purple.r / 7.0;
    color.b += purple.b / 3.0;
    color.a += purple.a / 7.0;

    return color;
}"""

private const val LIGHT = """
uniform float2 size;
uniform float radius;
layout(color) uniform half4 color;
uniform float angle;
uniform float falloff;

$OUTLINE

half4 main(float2 coord) {
    float2 halfSize = size * 0.5;
    float2 centeredCoord = coord - halfSize;

    float gradRadius = min(radius * 1.5, min(halfSize.x, halfSize.y));
    float2 grad = gradSdRoundedRect(centeredCoord, halfSize, gradRadius);
    float2 normal = float2(cos(angle), sin(angle));
    float d = dot(grad, normal);
    float intensity = pow(abs(d), falloff);
    return color * intensity;
}"""
