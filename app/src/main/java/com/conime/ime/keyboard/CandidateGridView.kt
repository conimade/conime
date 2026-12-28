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
    private var sourceVersion = 0L
    private var startIndex = 0
    private var itemCount = 0
    private var columns = 4
    private var downX = 0f
    private var downY = 0f
    private var pressedIndex = -1

    /** Pre-computed geometry and ellipsized label for one candidate cell. */
    private class CachedCell {
        var left = 0f
        var top = 0f
        var right = 0f
        var bottom = 0f
        var centerX = 0f
        var baseline = 0f
        var textSize = 0f
        var label: String = ""
    }

    private data class PageCacheKey(
        val version: Long,
        val start: Int,
        val count: Int,
        val columns: Int,
        val width: Int,
        val smallSize: Float,
        val longSize: Float,
    )

    private var cacheKey: PageCacheKey? = null
    private var cachedCells: Array<CachedCell> = emptyArray()

    init {
        isClickable = true
        isFocusable = false
        textPaint.typeface = typeface
        textPaint.textAlign = Paint.Align.CENTER
    }

    fun setPage(candidates: List<String>, start: Int, count: Int, columns: Int) {
        if (candidates !== source) {
            source = candidates
            sourceVersion++
        }
        val newCount = count.coerceAtLeast(0)
        val newColumns = columns.coerceAtLeast(1)
        val sizeChanged = newCount != itemCount || newColumns != this.columns
        startIndex = start
        itemCount = newCount
        this.columns = newColumns
        pressedIndex = -1
        // The grid's measured height only depends on itemCount and columns, so
        // paging within one page size does not need a parent layout pass.
        if (sizeChanged) requestLayout()
        invalidate()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        if (w != oldw || h != oldh) {
            cacheKey = null
            cachedCells = emptyArray()
        }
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

    private fun ensureCells(): Array<CachedCell> {
        val key = PageCacheKey(
            version = sourceVersion,
            start = startIndex,
            count = itemCount,
            columns = columns,
            width = width,
            smallSize = smallSize,
            longSize = longSize,
        )
        if (key == cacheKey && cachedCells.size == itemCount) return cachedCells
        val cells = Array(itemCount) { CachedCell() }
        val step = columnWidth()
        val insetH = 8f * density
        for (index in 0 until itemCount) {
            val cell = cells[index]
            val row = index / columns
            val column = index % columns
            val left = column * step + cellGap
            val top = topInset + row * rowHeight + cellGap
            val right = (column + 1) * step - cellGap
            val bottom = top + cellHeight
            cell.left = left
            cell.top = top
            cell.right = right
            cell.bottom = bottom
            cell.centerX = (left + right) / 2f

            val text = source[startIndex + index]
            val size = if (text.length <= 2) smallSize else longSize
            textPaint.textSize = size
            cell.textSize = size
            val available = right - left - insetH
            cell.label = if (textPaint.measureText(text) > available) {
                TextUtils.ellipsize(text, textPaint, available, TextUtils.TruncateAt.END).toString()
            } else {
                text
            }
            cell.baseline = (top + bottom) / 2f - (textPaint.ascent() + textPaint.descent()) / 2f
        }
        cacheKey = key
        cachedCells = cells
        return cells
    }

    override fun onDraw(canvas: Canvas) {
        if (itemCount == 0) return
        val defaultText = palette.candidateText
        val firstText = palette.candidateFirst
        val defaultBg = palette.key
        val firstBg = palette.accentSoft
        val pressedBg = palette.pressed
        val radius = cellRadius
        val cells = ensureCells()
        val pressed = pressedIndex
        for (index in 0 until itemCount) {
            val cell = cells[index]
            val selected = startIndex + index == 0
            backgroundPaint.color = when {
                pressed == index -> pressedBg
                selected -> firstBg
                else -> defaultBg
            }
            rect.set(cell.left, cell.top, cell.right, cell.bottom)
            canvas.drawRoundRect(rect, radius, radius, backgroundPaint)

            textPaint.textSize = cell.textSize
            textPaint.color = if (selected) firstText else defaultText
            canvas.drawText(cell.label, cell.centerX, cell.baseline, textPaint)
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
