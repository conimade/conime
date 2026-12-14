package com.conime.ime.keyboard

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * Lays out a [KeyboardLayout] as rounded keys and turns raw touch events into
 * key presses, long presses (voice input), and key repeats (backspace).
 */
class KeyboardView(context: Context) : ViewGroup(context) {

    interface Listener {
        fun onKey(key: Key)
        fun onLongPress(key: Key)
        fun onLongPressEnd(key: Key)
        /** Horizontal page swipe: -1 previous page, +1 next page. */
        fun onPageSwipe(delta: Int) {}
    }

    var listener: Listener? = null

    var palette: KeyboardPalette = KeyboardPalette(context.resources)
        set(value) {
            field = value
            keyViews.forEach { it.refreshPalette(value) }
        }

    private var currentLayout: KeyboardLayout? = null
    private val keyViews = ArrayList<KeyView>()
    private var rowViews: List<List<KeyView>> = emptyList()
    private val handler = Handler(Looper.getMainLooper())

    private val density = context.resources.displayMetrics.density
    private val horizontalPadding = 5f * density
    private val verticalPadding = 4f * density
    private val keyGap = 5f * density
    private val rowGap = 5f * density

    var rowHeight: Float = 56f * density
        set(value) {
            field = value
            requestLayout()
        }

    /** Horizontal swipes flip pages only on paged layouts (symbols, emoji). */
    var pagingEnabled: Boolean = false
        set(value) {
            field = value
            if (!value) {
                swipeTriggered = false
                swipeDirection = 0
            }
        }

    private var activeView: KeyView? = null
    private var longPressFired = false
    private var repeatActive = false
    private var voiceCaptured = false
    private var downX = 0f
    private var downY = 0f
    private val touchSlop = 12f * density
    private val swipeThreshold = 36f * density
    private var swipeTriggered = false
    private var swipeDirection = 0

    private val longPressRunnable = Runnable { startLongPress() }
    private val repeatRunnable = object : Runnable {
        override fun run() {
            if (!repeatActive) return
            val view = activeView ?: return
            listener?.onKey(view.key)
            handler.postDelayed(this, 55L)
        }
    }

    init {
        isClickable = true
        isFocusable = false
        setWillNotDraw(false)
    }

    fun setLayout(layout: KeyboardLayout) {
        currentLayout = layout
        cancelPress()
        removeAllViews()
        keyViews.clear()
        val rows = ArrayList<List<KeyView>>(layout.rows.size)
        for (row in layout.rows) {
            val views = ArrayList<KeyView>(row.keys.size)
            for (key in row.keys) {
                val view = KeyView(context)
                view.bind(key, palette)
                keyViews.add(view)
                addView(view)
                views.add(view)
            }
            rows.add(views)
        }
        rowViews = rows
        requestLayout()
        invalidate()
    }

    fun refreshPalette(palette: KeyboardPalette) {
        this.palette = palette
        keyViews.forEach { it.bind(it.key, palette) }
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val width = MeasureSpec.getSize(widthMeasureSpec)
        val layout = currentLayout
        var height = verticalPadding * 2
        if (layout != null) {
            layout.rows.forEachIndexed { index, row ->
                height += rowHeight * row.heightFactor
                if (index > 0) height += rowGap
            }
        }
        setMeasuredDimension(width, height.roundToInt())
    }

    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        val layout = currentLayout ?: return
        val available = width - horizontalPadding * 2
        var y = verticalPadding
        for ((rowIndex, row) in layout.rows.withIndex()) {
            val rowHeightPx = rowHeight * row.heightFactor
            val totalWeight = row.keys.sumOf { it.weight.toDouble() }.toFloat().coerceAtLeast(0.01f)
            val totalGap = keyGap * (row.keys.size - 1)
            var x = horizontalPadding
            val views = rowViews.getOrNull(rowIndex)
            for ((keyIndex, key) in row.keys.withIndex()) {
                val keyWidth = (available - totalGap) * (key.weight / totalWeight)
                val view = views?.getOrNull(keyIndex)
                if (view != null) {
                    view.measure(
                        MeasureSpec.makeMeasureSpec(keyWidth.roundToInt(), MeasureSpec.EXACTLY),
                        MeasureSpec.makeMeasureSpec(rowHeightPx.roundToInt(), MeasureSpec.EXACTLY)
                    )
                    view.layout(
                        x.roundToInt(),
                        y.roundToInt(),
                        (x + keyWidth).roundToInt(),
                        (y + rowHeightPx).roundToInt()
                    )
                }
                x += keyWidth + keyGap
            }
            y += rowHeightPx + rowGap
        }
    }

    private fun keyAt(x: Float, y: Float): KeyView? {
        for (view in keyViews) {
            if (x >= view.left && x < view.right && y >= view.top && y < view.bottom) return view
        }
        return null
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                downX = event.x
                downY = event.y
                swipeTriggered = false
                swipeDirection = 0
                val view = keyAt(event.x, event.y) ?: return true
                beginPress(view)
                return true
            }

            MotionEvent.ACTION_MOVE -> {
                if (voiceCaptured) return true
                val view = activeView ?: return true
                if (repeatActive) return true
                if (!swipeTriggered) {
                    val dx = event.x - downX
                    val dy = event.y - downY
                    if (pagingEnabled && abs(dx) > swipeThreshold && abs(dx) > abs(dy) * 1.4f) {
                        cancelPress()
                        swipeTriggered = true
                        swipeDirection = if (dx < 0f) 1 else -1
                        return true
                    }
                }
                if (event.x >= view.left && event.x < view.right &&
                    event.y >= view.top && event.y < view.bottom
                ) return true
                if (Math.abs(event.x - downX) < touchSlop && Math.abs(event.y - downY) < touchSlop) {
                    return true
                }
                handler.removeCallbacks(longPressRunnable)
                view.pressedVisual = false
                longPressFired = false
                val next = keyAt(event.x, event.y)
                activeView = next
                if (next != null) {
                    next.pressedVisual = true
                    scheduleLongPress(next)
                }
                return true
            }

            MotionEvent.ACTION_UP -> {
                if (!swipeTriggered && !voiceCaptured && !repeatActive) {
                    val dx = event.x - downX
                    val dy = event.y - downY
                    if (pagingEnabled && abs(dx) > swipeThreshold && abs(dx) > abs(dy) * 1.4f) {
                        swipeTriggered = true
                        swipeDirection = if (dx < 0f) 1 else -1
                    }
                }
                if (swipeTriggered) {
                    val delta = swipeDirection
                    resetState()
                    if (delta != 0) listener?.onPageSwipe(delta)
                    return true
                }
                val upView = keyAt(event.x, event.y)
                finishPress(upView)
                performClick()
                return true
            }

            MotionEvent.ACTION_CANCEL -> {
                if (voiceCaptured) {
                    activeView?.let { listener?.onLongPressEnd(it.key) }
                }
                cancelPress()
                return true
            }
        }
        return super.onTouchEvent(event)
    }

    override fun performClick(): Boolean {
        super.performClick()
        return true
    }

    private fun beginPress(view: KeyView) {
        cancelPress()
        activeView = view
        view.pressedVisual = true
        view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
        scheduleLongPress(view)
    }

    private fun scheduleLongPress(view: KeyView) {
        val key = view.key
        if (key.longPress == LongPressAction.NONE && !key.repeatOnLongPress) return
        handler.postDelayed(longPressRunnable, 360L)
    }

    private fun startLongPress() {
        val view = activeView ?: return
        val key = view.key
        if (key.longPress == LongPressAction.NONE && !key.repeatOnLongPress) return
        longPressFired = true
        view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        if (key.repeatOnLongPress) {
            repeatActive = true
            handler.post(repeatRunnable)
        } else {
            if (key.longPress == LongPressAction.VOICE) voiceCaptured = true
            listener?.onLongPress(key)
        }
    }

    private fun finishPress(upView: KeyView?) {
        handler.removeCallbacks(longPressRunnable)
        handler.removeCallbacks(repeatRunnable)
        val pressed = activeView
        pressed?.pressedVisual = false
        when {
            voiceCaptured -> {
                listener?.onLongPressEnd(pressed?.key ?: upView?.key ?: Key("empty"))
            }
            longPressFired -> Unit
            else -> {
                val target = upView ?: pressed
                if (target != null) listener?.onKey(target.key)
            }
        }
        resetState()
    }

    private fun cancelPress() {
        handler.removeCallbacks(longPressRunnable)
        handler.removeCallbacks(repeatRunnable)
        activeView?.pressedVisual = false
        resetState()
    }

    private fun resetState() {
        activeView = null
        longPressFired = false
        repeatActive = false
        voiceCaptured = false
        swipeTriggered = false
        swipeDirection = 0
    }

    override fun onDetachedFromWindow() {
        cancelPress()
        super.onDetachedFromWindow()
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        setWillNotDraw(false)
    }
}
