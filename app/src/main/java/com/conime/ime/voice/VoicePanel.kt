package com.conime.ime.voice

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import com.conime.ime.R

/** Small rounded panel shown above the keyboard while dictating. */
class VoicePanel(context: Context) : FrameLayout(context) {

    private val meter = LevelMeterView(context)
    private val titleView = TextView(context)
    private val detailView = TextView(context)

    init {
        val density = resources.displayMetrics.density
        background = GradientDrawable().apply {
            setColor(context.getColor(R.color.voice_panel))
            cornerRadius = 13f * density
        }
        val inner = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(
                (12f * density).toInt(), 0,
                (14f * density).toInt(), 0
            )
        }
        val meterParams = LinearLayout.LayoutParams(
            (46f * density).toInt(), (26f * density).toInt()
        ).apply { marginEnd = (10f * density).toInt() }
        inner.addView(meter, meterParams)

        val texts = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_VERTICAL
        }
        titleView.setTextColor(context.getColor(R.color.voice_text))
        titleView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
        titleView.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        titleView.maxLines = 1
        titleView.ellipsize = TextUtils.TruncateAt.END
        detailView.setTextColor(context.getColor(R.color.voice_accent))
        detailView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 10.5f)
        detailView.maxLines = 1
        detailView.ellipsize = TextUtils.TruncateAt.END
        texts.addView(titleView)
        texts.addView(detailView)
        inner.addView(texts, LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))

        addView(inner, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        visibility = GONE
    }

    fun showListening(level: Float, partial: String, committedChars: Int = 0) {
        visibility = VISIBLE
        titleView.text = if (committedChars > 0) {
            context.getString(R.string.voice_listening_committed, committedChars)
        } else {
            context.getString(R.string.voice_listening)
        }
        detailView.text = partial.ifBlank { context.getString(R.string.voice_hold_hint) }
        meter.addLevel(level)
    }

    fun showProcessing(partial: String) {
        visibility = VISIBLE
        titleView.text = context.getString(R.string.voice_processing)
        detailView.text = partial.ifBlank { "\u2026" }
        meter.decay()
    }

    fun showMessage(message: String) {
        visibility = VISIBLE
        titleView.text = message
        detailView.text = ""
        meter.reset()
    }

    fun hide() {
        visibility = GONE
        meter.reset()
    }

    private class LevelMeterView(context: Context) : View(context) {
        private val barCount = 14
        private val levels = FloatArray(barCount)
        private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = context.getColor(R.color.voice_bar)
            strokeCap = Paint.Cap.ROUND
            strokeWidth = 2.6f * resources.displayMetrics.density
        }
        private val rect = RectF()

        fun addLevel(level: Float) {
            val clamped = level.coerceIn(0f, 1f)
            for (i in 0 until barCount - 1) levels[i] = levels[i + 1] * 0.92f
            levels[barCount - 1] = clamped
            invalidate()
        }

        fun decay() {
            for (i in levels.indices) levels[i] *= 0.5f
            invalidate()
        }

        fun reset() {
            levels.fill(0f)
            invalidate()
        }

        override fun onDraw(canvas: Canvas) {
            if (width == 0 || height == 0) return
            val gap = width.toFloat() / barCount
            val minHeight = 3f * resources.displayMetrics.density
            val maxHeight = height - 4f * resources.displayMetrics.density
            for (i in 0 until barCount) {
                val level = levels[i].coerceIn(0f, 1f)
                val h = minHeight + (maxHeight - minHeight) * level
                val cx = gap * (i + 0.5f)
                val cy = height / 2f
                paint.alpha = 120 + (135 * level).toInt()
                rect.set(cx - paint.strokeWidth / 2f, cy - h / 2f, cx + paint.strokeWidth / 2f, cy + h / 2f)
                canvas.drawRoundRect(rect, paint.strokeWidth, paint.strokeWidth, paint)
            }
        }
    }
}
