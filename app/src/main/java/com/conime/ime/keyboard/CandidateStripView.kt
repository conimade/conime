package com.conime.ime.keyboard

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.view.MotionEvent
import android.view.View
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * Candidate strip drawn directly on one canvas. The old implementation created
 * a TextView (and a full layout pass) for every candidate on every keystroke;
 * this view measures and paints the visible chips itself.
 */
class CandidateStripView(context: Context) : View(context) {

    var onCandidate: ((Int) -> Unit)? = null

    var palette: KeyboardPalette = KeyboardPalette(context.resources)
        set(value) {
            if (field !== value) {
                field = value
                invalidate()
            }
        }

    private val density = context.resources.displayMetrics.density
    private val scaledDensity = context.resources.displayMetrics.scaledDensity
    private val textPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG)
    private val typeface = Typeface.create("sans-serif", Typeface.NORMAL)
    private val itemSize = 18f * scaledDensity
    private val hintSize = 12f * scaledDensity
    private val horizontalPadding = 13f * density
    private val hintPadding = 6f * density
    private val touchSlop = 8f * density
    private val chipWidths = FloatArray(STRIP_LIMIT)
    private var chipCount = 0
    private var totalWidth = 0f

    private var items: List<String> = emptyList()
    private var hint: String = ""
    private var downX = 0f
    private var downY = 0f
    private var pressedIndex = -1

    init {
        isClickable = true
        isFocusable = false
        textPaint.typeface = typeface
        textPaint.textAlign = Paint.Align.CENTER
    }

    fun setCandidates(candidates: List<String>) {
        if (candidates === items) return
        if (candidates == items) {
            items = candidates
            return
        }
        items = candidates
        recompute()
        requestLayout()
        invalidate()
    }

    fun setHint(text: String) {
        if (hint == text) return
        hint = text
        if (items.isEmpty()) {
            recompute()
            requestLayout()
            invalidate()
        }
    }

    private fun recompute() {
        chipCount = 0
        totalWidth = 0f
        if (items.isEmpty()) {
            textPaint.textSize = hintSize
            if (hint.isNotEmpty()) {
                totalWidth = textPaint.measureText(hint) + hintPadding * 2f
            }
            return
        }
        textPaint.textSize = itemSize
        val count = min(items.size, STRIP_LIMIT)
        for (index in 0 until count) {
            val width = textPaint.measureText(items[index]) + horizontalPadding * 2f
            chipWidths[index] = width
            totalWidth += width
            chipCount = index + 1
        }
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val heightMode = MeasureSpec.getMode(heightMeasureSpec)
        val height = if (heightMode == MeasureSpec.UNSPECIFIED) {
            (44f * density).roundToInt()
        } else {
            MeasureSpec.getSize(heightMeasureSpec)
        }
        val width = if (totalWidth > 0f) ceil(totalWidth).toInt() else 0
        setMeasuredDimension(width.coerceAtLeast(1), height)
    }

    override fun onDraw(canvas: Canvas) {
        val height = height.toFloat()
        if (items.isEmpty()) {
            if (hint.isEmpty()) return
            textPaint.textSize = hintSize
            textPaint.textAlign = Paint.Align.LEFT
            textPaint.color = palette.hint
            val baseline = height / 2f - (textPaint.ascent() + textPaint.descent()) / 2f
            canvas.drawText(hint, hintPadding, baseline, textPaint)
            return
        }
        textPaint.textSize = itemSize
        textPaint.textAlign = Paint.Align.CENTER
        val baseline = height / 2f - (textPaint.ascent() + textPaint.descent()) / 2f
        var x = 0f
        for (index in 0 until chipCount) {
            val width = chipWidths[index]
            textPaint.color = if (index == 0) palette.candidateFirst else palette.candidateText
            canvas.drawText(items[index], x + width / 2f, baseline, textPaint)
            x += width
        }
    }

    private fun indexAt(x: Float): Int {
        var start = 0f
        for (index in 0 until chipCount) {
            val end = start + chipWidths[index]
            if (x >= start && x < end) return index
            start = end
        }
        return -1
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                downX = event.x
                downY = event.y
                pressedIndex = indexAt(event.x)
                return true
            }

            MotionEvent.ACTION_MOVE -> {
                if (pressedIndex >= 0 &&
                    (abs(event.x - downX) > touchSlop || abs(event.y - downY) > touchSlop)
                ) {
                    pressedIndex = -1
                }
                return true
            }

            MotionEvent.ACTION_UP -> {
                val index = indexAt(event.x)
                val pressed = pressedIndex
                pressedIndex = -1
                if (index >= 0 && index == pressed) {
                    playSoundEffect(android.view.SoundEffectConstants.CLICK)
                    onCandidate?.invoke(index)
                }
                return true
            }

            MotionEvent.ACTION_CANCEL -> {
                pressedIndex = -1
                return true
            }
        }
        return super.onTouchEvent(event)
    }

    companion object {
        private const val STRIP_LIMIT = 10
    }
}
