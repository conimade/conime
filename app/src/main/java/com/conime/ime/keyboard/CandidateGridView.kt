package com.conime.ime.keyboard

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Typeface
import android.text.TextPaint
import android.text.TextUtils
import android.view.MotionEvent
import android.view.View
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * Paged candidate grid drawn on one canvas. A page used to allocate up to 48
 * TextViews plus row containers on every page change; now the page is just a
 * list slice painted directly, with parent ScrollView handling vertical fling.
 */
class CandidateGridView(context: Context) : View(context) {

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
    private val backgroundPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val textPaint = TextPaint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG)
    private val typeface = Typeface.create("sans-serif", Typeface.NORMAL)
    private val rect = RectF()
    private val smallSize = 20f * scaledDensity
    private val longSize = 15f * scaledDensity
    private val cellHeight = 50f * density
    private val rowHeight = 58f * density
    private val cellGap = 4f * density
    private val cellRadius = 10f * density
    private val topInset = 2f * density
    private val bottomInset = 2f * density
    private val touchSlop = 8f * density

    private var source: List<String> = emptyList()
    private var startIndex = 0
    private var itemCount = 0
    private var columns = 4
    private var downX = 0f
    private var downY = 0f
    private var pressedIndex = -1

    init {
        isClickable = true
        isFocusable = false
        textPaint.typeface = typeface
        textPaint.textAlign = Paint.Align.CENTER
    }

    fun setPage(candidates: List<String>, start: Int, count: Int, columns: Int) {
        source = candidates
        startIndex = start
        itemCount = count.coerceAtLeast(0)
        this.columns = columns.coerceAtLeast(1)
        pressedIndex = -1
        requestLayout()
        invalidate()
    }

    /** Number of rows that fit completely inside the given viewport height. */
    fun rowsForHeight(heightPx: Int): Int {
        val usable = heightPx - topInset - bottomInset
        if (usable <= 0f) return 1
        return (usable / rowHeight).toInt().coerceAtLeast(1)
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val width = MeasureSpec.getSize(widthMeasureSpec)
        val rows = (itemCount + columns - 1) / columns
        val height = if (rows == 0) {
            0
        } else {
            (rows * rowHeight + topInset + bottomInset).roundToInt()
        }
        setMeasuredDimension(width, height)
    }

    private fun columnWidth(): Float = width.toFloat() / columns.coerceAtLeast(1)

    private fun textIndexAt(x: Float, y: Float): Int {
        if (itemCount == 0 || width == 0) return -1
        val step = columnWidth()
        val row = ((y - topInset) / rowHeight).toInt()
        val column = (x / step).toInt()
        if (row < 0 || column < 0 || column >= columns) return -1
        val left = column * step + cellGap
        val right = (column + 1) * step - cellGap
        val top = topInset + row * rowHeight + cellGap
        val bottom = top + cellHeight
        if (x < left || x > right || y < top || y > bottom) return -1
        val index = row * columns + column
        return if (index in 0 until itemCount) index else -1
    }

    override fun onDraw(canvas: Canvas) {
        if (itemCount == 0) return
        val defaultText = palette.candidateText
        val firstText = palette.candidateFirst
        val defaultBg = palette.key
        val firstBg = palette.accentSoft
        val pressedBg = palette.pressed
        val step = columnWidth()
        val radius = cellRadius
        for (index in 0 until itemCount) {
            val row = index / columns
            val column = index % columns
            val left = column * step + cellGap
            val top = topInset + row * rowHeight + cellGap
            val right = (column + 1) * step - cellGap
            val bottom = top + cellHeight
            val selected = startIndex + index == 0
            backgroundPaint.color = when {
                pressedIndex == index -> pressedBg
                selected -> firstBg
                else -> defaultBg
            }
            rect.set(left, top, right, bottom)
            canvas.drawRoundRect(rect, radius, radius, backgroundPaint)

            val text = source[startIndex + index]
            val size = if (text.length <= 2) smallSize else longSize
            textPaint.textSize = size
            textPaint.color = if (selected) firstText else defaultText
            var label = text
            val available = right - left - 8f * density
            if (textPaint.measureText(text) > available) {
                label = TextUtils.ellipsize(text, textPaint, available, TextUtils.TruncateAt.END).toString()
            }
            val baseline = (top + bottom) / 2f - (textPaint.ascent() + textPaint.descent()) / 2f
            canvas.drawText(label, (left + right) / 2f, baseline, textPaint)
        }
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                downX = event.x
                downY = event.y
                pressedIndex = textIndexAt(event.x, event.y)
                invalidate()
                return true
            }

            MotionEvent.ACTION_MOVE -> {
                if (pressedIndex >= 0 &&
                    (abs(event.x - downX) > touchSlop || abs(event.y - downY) > touchSlop)
                ) {
                    pressedIndex = -1
                    invalidate()
                }
                return true
            }

            MotionEvent.ACTION_UP -> {
                val index = textIndexAt(event.x, event.y)
                val pressed = pressedIndex
                pressedIndex = -1
                invalidate()
                if (index >= 0 && index == pressed) {
                    playSoundEffect(android.view.SoundEffectConstants.CLICK)
                    onCandidate?.invoke(startIndex + index)
                }
                return true
            }

            MotionEvent.ACTION_CANCEL -> {
                if (pressedIndex != -1) {
                    pressedIndex = -1
                    invalidate()
                }
                return true
            }
        }
        return super.onTouchEvent(event)
    }
}
