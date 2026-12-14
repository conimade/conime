package com.conime.ime.keyboard

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.view.View
import kotlin.math.min

/**
 * Draws a single key: a large main glyph, an optional latin hint in the top-right
 * corner, optional small text above/below the glyph, or a vector icon.
 */
class KeyView(context: Context) : View(context) {

    private val density = context.resources.displayMetrics.density
    private val scaledDensity = context.resources.displayMetrics.scaledDensity
    private val backgroundPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val mainPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG)
    private val subPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG)
    private val bounds = RectF()
    private val cornerRadius = 9f * density

    private var currentKey: Key = Key(id = "empty")
    private var palette: KeyboardPalette = KeyboardPalette(context.resources)
    private var icon: Drawable? = null

    var pressedVisual: Boolean = false
        set(value) {
            if (field != value) {
                field = value
                invalidate()
            }
        }

    init {
        isClickable = false
        isFocusable = false
        mainPaint.typeface = Typeface.create("sans-serif", Typeface.NORMAL)
        subPaint.typeface = Typeface.create("sans-serif", Typeface.NORMAL)
    }

    val key: Key
        get() = currentKey

    fun bind(key: Key, palette: KeyboardPalette) {
        currentKey = key
        this.palette = palette
        icon = key.iconRes.takeIf { it != 0 }?.let { res ->
            context.getDrawable(res)?.mutate()?.apply {
                setTint(if (key.style == KeyStyle.ACCENT) 0xFFFFFFFF.toInt() else palette.text)
                alpha = if (key.enabled) 255 else 96
            }
        }
        contentDescription = when {
            key.label.isNotEmpty() -> key.label
            key.text.isNotEmpty() -> key.text
            key.iconRes != 0 -> "key"
            else -> null
        }
        invalidate()
    }

    fun refreshPalette(palette: KeyboardPalette) = bind(currentKey, palette)

    override fun onDraw(canvas: Canvas) {
        val w = width.toFloat()
        val h = height.toFloat()
        if (w <= 0f || h <= 0f) return

        val accent = currentKey.style == KeyStyle.ACCENT
        val normalColor = when {
            accent -> palette.accent
            currentKey.style == KeyStyle.SPECIAL -> palette.specialKey
            else -> palette.key
        }
        backgroundPaint.color = if (pressedVisual) palette.pressed else normalColor
        bounds.set(0.5f, 0.5f, w - 0.5f, h - 0.5f)
        canvas.drawRoundRect(bounds, cornerRadius, cornerRadius, backgroundPaint)

        drawIcon(canvas, w, h)?.let { return }

        val mainSize = currentKey.labelSizeSp * scaledDensity
        mainPaint.textSize = mainSize
        mainPaint.color = when {
            accent -> 0xFFFFFFFF.toInt()
            !currentKey.enabled -> palette.hint
            else -> palette.text
        }

        val hasAbove = currentKey.aboveText.isNotEmpty()
        val hasBelow = currentKey.belowText.isNotEmpty()
        val subSize = currentKey.subTextSizeSp * scaledDensity
        subPaint.textSize = subSize
        subPaint.color = if (accent) 0xCCFFFFFF.toInt() else palette.hint

        val mainBaseline = h / 2f - (mainPaint.ascent() + mainPaint.descent()) / 2f +
            (if (hasAbove) subSize * 0.62f else 0f) -
            (if (hasBelow) subSize * 0.72f else 0f)
        mainPaint.textAlign = Paint.Align.CENTER
        canvas.drawText(currentKey.label, w / 2f, mainBaseline, mainPaint)

        if (hasAbove) {
            subPaint.textAlign = Paint.Align.CENTER
            canvas.drawText(currentKey.aboveText, w / 2f, 6f * density + -subPaint.ascent(), subPaint)
        }
        if (hasBelow) {
            subPaint.textAlign = Paint.Align.CENTER
            canvas.drawText(currentKey.belowText, w / 2f, h - 7f * density, subPaint)
        }
        if (currentKey.hint.isNotEmpty()) {
            subPaint.textAlign = Paint.Align.RIGHT
            canvas.drawText(currentKey.hint, w - 6f * density, 5f * density + -subPaint.ascent(), subPaint)
        }
    }

    private fun drawIcon(canvas: Canvas, w: Float, h: Float): Unit? {
        val drawable = icon ?: return null
        val size = min(min(w * 0.52f, h * 0.5f), 26f * density)
        val half = size / 2f
        drawable.setBounds(
            (w / 2f - half).toInt(),
            (h / 2f - half).toInt(),
            (w / 2f + half).toInt(),
            (h / 2f + half).toInt()
        )
        drawable.draw(canvas)
        return Unit
    }
}
