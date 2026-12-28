package com.conime.ime.keyboard

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.os.Handler
import android.os.Looper
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.animation.DecelerateInterpolator
import kotlin.math.abs
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * Draws a [KeyboardLayout] as rounded keys directly on one canvas and turns
 * raw touch events into key presses, long presses (voice input), and key
 * repeats (backspace).
 *
 * The previous implementation created one child View per key (each with its
 * own Paint and Typeface), so every layout switch and every pressed state
 * triggered a measure/layout/draw walk through ~50 child views. This view owns
 * all key rectangles and paints them in a single pass.
 */
class KeyboardView(context: Context) : View(context) {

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
            val previous = field
            field = value
            val themeChanged = previous.background != value.background ||
                previous.text != value.text
            if (themeChanged) {
                layoutCache.clear()
                iconCache.clear()
                currentGeometryKey = null
                retintIcons()
            }
            invalidate()
        }

    private class Slot(
        val key: Key,
        val icon: Drawable?
    ) {
        val rect = RectF()
    }

    private class CachedLayout(
        val slots: List<Slot>,
        val rowSlots: List<List<Slot>>,
        val lastRowAnchorTop: Float
    )

    private data class IconKey(val resId: Int, val tint: Int, val alpha: Int)

    private var currentLayout: KeyboardLayout? = null
    private var currentLayoutKey: String? = null
    private var currentGeometryKey: String? = null
    private val slots = ArrayList<Slot>()
    private val rowSlots = ArrayList<List<Slot>>()
    private val handler = Handler(Looper.getMainLooper())

    // Keyed by (layout key, view width, row height, theme). Bounded so switching
    // modes repeatedly never grows memory without limit.
    private val layoutCache = object : LinkedHashMap<String, CachedLayout>(16, 0.75f, true) {
        override fun removeEldestEntry(
            eldest: MutableMap.MutableEntry<String, CachedLayout>?
        ): Boolean = size > MAX_CACHED_LAYOUTS
    }

    // Backspace, enter, shift and other icons are shared across layouts.
    private val iconCache = object : LinkedHashMap<IconKey, Drawable>(16, 0.75f, true) {
        override fun removeEldestEntry(
            eldest: MutableMap.MutableEntry<IconKey, Drawable>?
        ): Boolean = size > MAX_CACHED_ICONS
    }

    private val density = context.resources.displayMetrics.density
    private val scaledDensity = context.resources.displayMetrics.scaledDensity
    private val horizontalPadding = 5f * density
    private val verticalPadding = 4f * density
    private val keyGap = 5f * density
    private val rowGap = 5f * density
    private val cornerRadius = 9f * density

    private val backgroundPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val mainPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG)
    private val subPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG)
    private val typeface = Typeface.create("sans-serif", Typeface.NORMAL)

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
                peeking = false
                swipeOffsetX = 0f
                indicatorAlpha = 0f
                invalidate()
            }
        }

    /** Page description shown by the floating indicator, e.g. "中文". */
    var pageLabel: String = ""
    var pageIndex: Int = 0
    var pageCount: Int = 1

    private var activeSlot: Slot? = null
    private var longPressFired = false
    private var repeatActive = false
    private var voiceCaptured = false
    private var downX = 0f
    private var downY = 0f
    private val touchSlop = 12f * density
    private val swipeThreshold = 36f * density
    private var swipeTriggered = false
    private var swipeDirection = 0

    // Sideways slide of the current page. Positive means content sits to the right.
    private var swipeOffsetX = 0f
    private var offsetAnimator: ValueAnimator? = null
    /** Finger is dragging; the side panel shows the page that will be opened. */
    private var peeking = false

    // Floating "中文 2/4" pill, used when a page actually changes.
    private var indicatorAlpha = 0f
    private var indicatorText = ""
    private var indicatorAnimator: ValueAnimator? = null
    private val indicatorBg = Paint(Paint.ANTI_ALIAS_FLAG)
    private val indicatorTextPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG)
    private val edgePaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val indicatorRect = RectF()
    private val scratchRect = RectF()
    private val decelerate = DecelerateInterpolator()

    private var lastRowAnchorTop = 0f

    private val longPressRunnable = Runnable { startLongPress() }
    private val repeatRunnable = object : Runnable {
        override fun run() {
            if (!repeatActive) return
            val slot = activeSlot ?: return
            listener?.onKey(slot.key)
            handler.postDelayed(this, 55L)
        }
    }

    init {
        isClickable = true
        isFocusable = false
        setWillNotDraw(false)
        mainPaint.typeface = typeface
        subPaint.typeface = typeface
        indicatorTextPaint.textAlign = Paint.Align.CENTER
        indicatorTextPaint.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    }

    /** Shows the current page pill briefly (used when tapping arrows or tabs). */
    fun flashPageIndicator() {
        if (!pagingEnabled) return
        flashIndicator(pageText(0))
    }

    fun setLayout(layout: KeyboardLayout) {
        currentLayout = layout
        currentLayoutKey = layout.cacheKey.ifEmpty { "hash:${layout.hashCode()}" }
        currentGeometryKey = null
        cancelPress()
        applyLayout()
        requestLayout()
        invalidate()
    }

    fun refreshPalette(palette: KeyboardPalette) {
        this.palette = palette
    }

    private fun retintIcons() {
        for (slot in slots) {
            val icon = slot.icon ?: continue
            icon.setTint(if (slot.key.style == KeyStyle.ACCENT) 0xFFFFFFFF.toInt() else palette.text)
            icon.alpha = if (slot.key.enabled) 255 else 96
        }
    }

    private fun geometryKey(layoutKey: String): String {
        val theme = (palette.background.toLong() shl 32) or
            (palette.text.toLong() and 0xFFFFFFFFL)
        return "$layoutKey:${width}:${rowHeight.roundToInt()}:$theme"
    }

    /**
     * Populates [slots]/[rowSlots] for the current layout and geometry, from the
     * cache when possible. Cached [Slot] instances are immutable after creation:
     * geometry changes always build fresh slots instead of mutating cached rects.
     */
    private fun applyLayout() {
        val layout = currentLayout ?: return
        val layoutKey = currentLayoutKey ?: return
        val key = geometryKey(layoutKey)
        val cached = layoutCache[key]
        if (cached != null) {
            slots.clear()
            slots.addAll(cached.slots)
            rowSlots.clear()
            rowSlots.addAll(cached.rowSlots)
            lastRowAnchorTop = cached.lastRowAnchorTop
            currentGeometryKey = key
            return
        }

        val newSlots = ArrayList<Slot>()
        val newRows = ArrayList<List<Slot>>(layout.rows.size)
        for (row in layout.rows) {
            val rowList = ArrayList<Slot>(row.keys.size)
            for (keyItem in row.keys) {
                val slot = Slot(keyItem, iconFor(keyItem))
                newSlots.add(slot)
                rowList.add(slot)
            }
            newRows.add(rowList)
        }
        slots.clear()
        slots.addAll(newSlots)
        rowSlots.clear()
        rowSlots.addAll(newRows)
        currentGeometryKey = key
        if (width > 0) {
            positionSlots(layout)
            layoutCache[key] = CachedLayout(
                newSlots.toList(),
                newRows.map { it.toList() },
                lastRowAnchorTop
            )
        } else {
            lastRowAnchorTop = 0f
        }
    }

    private fun iconFor(key: Key): Drawable? {
        if (key.iconRes == 0) return null
        val tint = if (key.style == KeyStyle.ACCENT) 0xFFFFFFFF.toInt() else palette.text
        val alpha = if (key.enabled) 255 else 96
        val cacheKey = IconKey(key.iconRes, tint, alpha)
        iconCache[cacheKey]?.let { return it }
        val drawable = context.getDrawable(key.iconRes)?.mutate()?.apply {
            setTint(tint)
            this.alpha = alpha
        }
        if (drawable != null) iconCache[cacheKey] = drawable
        return drawable
    }

    private fun positionSlots(layout: KeyboardLayout) {
        val available = width - horizontalPadding * 2
        var y = verticalPadding
        lastRowAnchorTop = 0f
        for (rowIndex in layout.rows.indices) {
            val row = layout.rows[rowIndex]
            val rowHeightPx = rowHeight * row.heightFactor
            var totalWeight = 0f
            for (key in row.keys) totalWeight += key.weight
            if (totalWeight < 0.01f) totalWeight = 0.01f
            val totalGap = keyGap * (row.keys.size - 1)
            val widthUnit = (available - totalGap) / totalWeight
            var x = horizontalPadding
            val rowList = rowSlots.getOrNull(rowIndex)
            for (keyIndex in row.keys.indices) {
                val key = row.keys[keyIndex]
                val keyWidth = widthUnit * key.weight
                val slot = rowList?.getOrNull(keyIndex)
                if (slot != null) {
                    slot.rect.set(x, y, x + keyWidth, y + rowHeightPx)
                    if (rowIndex == layout.rows.size - 1 && keyIndex == 0) {
                        lastRowAnchorTop = y
                    }
                }
                x += keyWidth + keyGap
            }
            y += rowHeightPx + rowGap
        }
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
        val layoutKey = currentLayoutKey ?: return
        val key = geometryKey(layoutKey)
        if (key != currentGeometryKey) {
            applyLayout()
        }
    }

    private fun slotAt(x: Float, y: Float): Slot? {
        for (slot in slots) {
            val rect = slot.rect
            if (x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom) return slot
        }
        return null
    }

    override fun onDraw(canvas: Canvas) {
        val offset = swipeOffsetX
        if (offset != 0f) {
            val save = canvas.save()
            canvas.clipRect(0f, 0f, width.toFloat(), height.toFloat())
            canvas.translate(offset, 0f)
            drawKeys(canvas)
            canvas.restoreToCount(save)
            drawEdgeShade(canvas, offset)
            if (peeking) drawIncomingPage(canvas, offset)
        } else {
            drawKeys(canvas)
        }
        drawPageDots(canvas)
        drawIndicator(canvas)
    }

    private fun drawKeys(canvas: Canvas) {
        val active = activeSlot
        for (slot in slots) {
            val key = slot.key
            val rect = slot.rect
            if (rect.width() <= 0f || rect.height() <= 0f) continue
            val accent = key.style == KeyStyle.ACCENT
            backgroundPaint.color = when {
                slot === active -> palette.pressed
                accent -> palette.accent
                key.style == KeyStyle.SPECIAL -> palette.specialKey
                else -> palette.key
            }
            scratchRect.set(rect.left + 0.5f, rect.top + 0.5f, rect.right - 0.5f, rect.bottom - 0.5f)
            canvas.drawRoundRect(scratchRect, cornerRadius, cornerRadius, backgroundPaint)

            val icon = slot.icon
            if (icon != null) {
                val size = min(min(rect.width() * 0.52f, rect.height() * 0.5f), 26f * density)
                val half = size / 2f
                val cx = rect.centerX()
                val cy = rect.centerY()
                icon.setBounds(
                    (cx - half).toInt(),
                    (cy - half).toInt(),
                    (cx + half).toInt(),
                    (cy + half).toInt()
                )
                icon.draw(canvas)
                continue
            }

            val mainSize = key.labelSizeSp * scaledDensity
            mainPaint.textSize = mainSize
            mainPaint.textAlign = Paint.Align.CENTER
            mainPaint.color = when {
                accent -> 0xFFFFFFFF.toInt()
                !key.enabled -> palette.hint
                else -> palette.text
            }
            val hasAbove = key.aboveText.isNotEmpty()
            val hasBelow = key.belowText.isNotEmpty()
            val subSize = key.subTextSizeSp * scaledDensity
            subPaint.textSize = subSize
            subPaint.color = if (accent) 0xCCFFFFFF.toInt() else palette.hint

            val cx = rect.centerX()
            val mainBaseline = rect.centerY() - (mainPaint.ascent() + mainPaint.descent()) / 2f +
                (if (hasAbove) subSize * 0.62f else 0f) -
                (if (hasBelow) subSize * 0.72f else 0f)
            canvas.drawText(key.label, cx, mainBaseline, mainPaint)

            if (hasAbove) {
                subPaint.textAlign = Paint.Align.CENTER
                canvas.drawText(
                    key.aboveText, cx, rect.top + 6f * density - subPaint.ascent(), subPaint
                )
            }
            if (hasBelow) {
                subPaint.textAlign = Paint.Align.CENTER
                canvas.drawText(key.belowText, cx, rect.bottom - 7f * density, subPaint)
            }
            if (key.hint.isNotEmpty()) {
                subPaint.textAlign = Paint.Align.RIGHT
                canvas.drawText(
                    key.hint,
                    rect.right - 6f * density,
                    rect.top + 5f * density - subPaint.ascent(),
                    subPaint
                )
            }
        }
    }

    /** Soft shadow along the edge of the page that is sliding away. */
    private fun drawEdgeShade(canvas: Canvas, offset: Float) {
        val shade = 18f * density
        val boundary = if (offset < 0f) width + offset else offset
        val left: Float
        val right: Float
        val startColor: Int
        val endColor: Int
        if (offset < 0f) {
            left = boundary - shade
            right = boundary
            startColor = 0x00000000
            endColor = 0x38000000
        } else {
            left = boundary
            right = boundary + shade
            startColor = 0x38000000
            endColor = 0x00000000
        }
        if (right <= left) return
        edgePaint.shader = LinearGradient(
            left, 0f, right, 0f, startColor, endColor, Shader.TileMode.CLAMP
        )
        canvas.drawRect(left, 0f, right, height.toFloat(), edgePaint)
        edgePaint.shader = null
    }

    /**
     * The strip revealed beside the current page. It carries the destination
     * page name so a sideways drag reads as turning a page.
     */
    private fun drawIncomingPage(canvas: Canvas, offset: Float) {
        val gap = abs(offset)
        val inset = 5f * density
        val top = verticalPadding
        val bottom = height - verticalPadding
        val rect = scratchRect
        if (offset < 0f) {
            rect.set(width + offset + inset, top, width - inset, bottom)
        } else {
            rect.set(inset, top, offset - inset, bottom)
        }
        if (rect.width() < 8f * density || rect.height() < 8f) return
        val progress = (gap / swipeLimit()).coerceIn(0f, 1f)
        val toNext = offset < 0f
        edgePaint.shader = null
        edgePaint.color = palette.accentSoft
        edgePaint.alpha = (230 * progress).roundToInt().coerceIn(0, 230)
        val radius = 14f * density
        canvas.drawRoundRect(rect, radius, radius, edgePaint)

        val delta = if (toNext) 1 else -1
        val full = pageText(delta)
        val short = pageFraction(delta)
        if (full.isEmpty()) return
        indicatorTextPaint.textSize = 15f * scaledDensity
        indicatorTextPaint.color = palette.accent
        indicatorTextPaint.alpha = (255 * progress).roundToInt().coerceIn(0, 255)
        val pad = 10f * density
        val text = if (indicatorTextPaint.measureText(full) <= rect.width() - pad * 2f) {
            full
        } else {
            short
        }
        if (text.isEmpty() || indicatorTextPaint.measureText(text) > rect.width() - 4f * density) {
            indicatorTextPaint.textSize = 22f * scaledDensity
            val chevron = if (toNext) "›" else "‹"
            val baseline = rect.centerY() -
                (indicatorTextPaint.ascent() + indicatorTextPaint.descent()) / 2f
            canvas.drawText(chevron, rect.centerX(), baseline, indicatorTextPaint)
            return
        }
        val baseline = rect.centerY() -
            (indicatorTextPaint.ascent() + indicatorTextPaint.descent()) / 2f
        canvas.drawText(text, rect.centerX(), baseline, indicatorTextPaint)
    }

    /** Resting page position: one dot per page, drawn in the gap above the bottom row. */
    private fun drawPageDots(canvas: Canvas) {
        if (!pagingEnabled || pageCount <= 1 || width == 0) return
        if (lastRowAnchorTop <= 0f) return
        val count = pageCount
        val y = lastRowAnchorTop - rowGap / 2f
        val maxSpan = width - 36f * density
        val step = min(13f * density, maxSpan / count)
        val start = width / 2f - step * (count - 1) / 2f
        val shift = if (peeking) {
            (-swipeOffsetX / swipeLimit()).coerceIn(-1f, 1f)
        } else {
            0f
        }
        val focus = if (abs(shift) > 0.42f) {
            val dir = if (shift > 0f) 1 else -1
            floorMod(pageIndex + dir, count)
        } else {
            floorMod(pageIndex, count)
        }
        val inactive = 2.3f * density
        val active = 3.1f * density
        val trackH = 16f * density
        val trackW = step * (count - 1) + 18f * density
        edgePaint.shader = null
        edgePaint.color = palette.panel
        edgePaint.alpha = 242
        canvas.drawRoundRect(
            width / 2f - trackW / 2f, y - trackH / 2f,
            width / 2f + trackW / 2f, y + trackH / 2f,
            trackH / 2f, trackH / 2f, edgePaint
        )
        for (index in 0 until count) {
            val cx = start + step * index
            val on = index == focus
            edgePaint.color = if (on) palette.accent else palette.hint
            edgePaint.alpha = if (on) 255 else 110
            canvas.drawCircle(cx, y, if (on) active else inactive, edgePaint)
        }
    }

    private fun swipeLimit(): Float = (width * 0.42f).coerceAtLeast(swipeThreshold)

    private fun floorMod(value: Int, mod: Int): Int {
        if (mod <= 0) return 0
        return ((value % mod) + mod) % mod
    }

    private fun drawIndicator(canvas: Canvas) {
        if (indicatorAlpha <= 0.02f || indicatorText.isEmpty()) return
        val textSize = 13f * scaledDensity
        indicatorTextPaint.textSize = textSize
        val textWidth = indicatorTextPaint.measureText(indicatorText)
        val padH = 15f * density
        val padV = 8f * density
        val pillWidth = textWidth + padH * 2f
        val pillHeight = textSize + padV * 2f
        val cx = width / 2f
        val cy = height / 2f
        indicatorRect.set(
            cx - pillWidth / 2f, cy - pillHeight / 2f,
            cx + pillWidth / 2f, cy + pillHeight / 2f
        )
        val alpha = (indicatorAlpha * 255f).roundToInt().coerceIn(0, 255)
        indicatorBg.color = 0xE0181A1D.toInt()
        indicatorBg.alpha = alpha
        canvas.drawRoundRect(indicatorRect, pillHeight / 2f, pillHeight / 2f, indicatorBg)
        indicatorTextPaint.color = 0xFFFFFFFF.toInt()
        indicatorTextPaint.alpha = alpha
        val baseline = cy - (indicatorTextPaint.ascent() + indicatorTextPaint.descent()) / 2f
        canvas.drawText(indicatorText, cx, baseline, indicatorTextPaint)
    }

    /** "中文 2/4", with a direction arrow while swiping. */
    private fun pageText(delta: Int): String {
        val fraction = pageFraction(delta)
        if (fraction.isEmpty()) return ""
        if (pageLabel.isEmpty()) return fraction
        val arrow = when {
            delta > 0 -> "▶ "
            delta < 0 -> "◀ "
            else -> ""
        }
        return "$arrow$pageLabel $fraction"
    }

    /** "2/4" for the page a swipe of [delta] would land on. */
    private fun pageFraction(delta: Int): String {
        if (pageCount <= 0) return ""
        if (pageCount == 1) return "1/1"
        val target = floorMod(pageIndex + delta, pageCount) + 1
        return "$target/$pageCount"
    }

    private fun flashIndicator(text: String) {
        if (text.isEmpty()) return
        indicatorText = text
        indicatorAnimator?.cancel()
        val start = indicatorAlpha
        indicatorAnimator = ValueAnimator.ofFloat(0f, 1f).apply {
            duration = 820L
            addUpdateListener { animator ->
                val t = animator.animatedFraction
                indicatorAlpha = if (start > 0.4f) {
                    if (t < 0.62f) 1f else ((1f - t) / 0.38f).coerceIn(0f, 1f)
                } else {
                    when {
                        t < 0.12f -> t / 0.12f
                        t < 0.7f -> 1f
                        else -> ((1f - t) / 0.3f).coerceIn(0f, 1f)
                    }
                }
                invalidate()
            }
            start()
        }
    }

    private fun fadeIndicator(duration: Long) {
        if (indicatorAlpha <= 0f) return
        indicatorAnimator?.cancel()
        indicatorAnimator = ValueAnimator.ofFloat(indicatorAlpha, 0f).apply {
            this.duration = duration
            addUpdateListener {
                indicatorAlpha = it.animatedValue as Float
                invalidate()
            }
            start()
        }
    }

    private fun animateOffset(from: Float, to: Float, duration: Long) {
        offsetAnimator?.cancel()
        swipeOffsetX = from
        offsetAnimator = ValueAnimator.ofFloat(from, to).apply {
            this.duration = duration
            interpolator = decelerate
            addUpdateListener {
                swipeOffsetX = it.animatedValue as Float
                invalidate()
            }
            start()
        }
    }

    private fun animateSlideBack() {
        if (swipeOffsetX == 0f) return
        animateOffset(swipeOffsetX, 0f, 160L)
    }

    /**
     * After the layout has switched, bring the new page in from the side the
     * finger was dragging toward, continuing the same motion.
     */
    private fun settleIncoming(delta: Int, from: Float) {
        if (delta == 0 || width == 0) {
            animateSlideBack()
            return
        }
        val start = if (delta > 0) width + from else -width + from
        animateOffset(start, 0f, 260L)
    }

    private fun dismissFeedback() {
        offsetAnimator?.cancel()
        offsetAnimator = null
        indicatorAnimator?.cancel()
        indicatorAnimator = null
        peeking = false
        if (swipeOffsetX != 0f) swipeOffsetX = 0f
        if (indicatorAlpha != 0f) indicatorAlpha = 0f
        invalidate()
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                downX = event.x
                downY = event.y
                swipeTriggered = false
                swipeDirection = 0
                dismissFeedback()
                val slot = slotAt(event.x, event.y) ?: return true
                beginPress(slot)
                return true
            }

            MotionEvent.ACTION_MOVE -> {
                if (voiceCaptured) return true
                if (canSwipePages() && !repeatActive) {
                    val dx = event.x - downX
                    val dy = event.y - downY
                    val horizontal = swipeTriggered ||
                        (abs(dx) > touchSlop && abs(dx) > abs(dy) * 1.2f)
                    if (horizontal) {
                        if (!swipeTriggered) {
                            cancelPress()
                            swipeTriggered = true
                        }
                        val limit = swipeLimit()
                        swipeOffsetX = dx.coerceIn(-limit, limit)
                        swipeDirection = if (dx < 0f) 1 else -1
                        peeking = true
                        indicatorAlpha = 0f
                        invalidate()
                        return true
                    }
                }
                val slot = activeSlot ?: return true
                if (repeatActive) return true
                if (event.x >= slot.rect.left && event.x < slot.rect.right &&
                    event.y >= slot.rect.top && event.y < slot.rect.bottom
                ) return true
                if (abs(event.x - downX) < touchSlop && abs(event.y - downY) < touchSlop) {
                    return true
                }
                handler.removeCallbacks(longPressRunnable)
                longPressFired = false
                val next = slotAt(event.x, event.y)
                if (next !== activeSlot) {
                    activeSlot = next
                    invalidate()
                }
                if (next != null) {
                    scheduleLongPress(next)
                }
                return true
            }

            MotionEvent.ACTION_UP -> {
                if (swipeTriggered) {
                    val dx = event.x - downX
                    val commit = abs(dx) > swipeThreshold
                    val delta = when {
                        !commit -> 0
                        dx < 0f -> 1
                        else -> -1
                    }
                    val from = swipeOffsetX
                    peeking = false
                    resetState()
                    if (delta != 0) {
                        listener?.onPageSwipe(delta)
                        settleIncoming(delta, from)
                        flashIndicator(pageText(0))
                        performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
                    } else {
                        animateSlideBack()
                    }
                    return true
                }
                if (swipeOffsetX != 0f) animateSlideBack()
                if (indicatorAlpha > 0f) fadeIndicator(180L)
                val upSlot = slotAt(event.x, event.y)
                finishPress(upSlot)
                performClick()
                return true
            }

            MotionEvent.ACTION_CANCEL -> {
                if (voiceCaptured) {
                    activeSlot?.let { listener?.onLongPressEnd(it.key) }
                }
                cancelPress()
                peeking = false
                animateSlideBack()
                fadeIndicator(180L)
                return true
            }
        }
        return super.onTouchEvent(event)
    }

    private fun canSwipePages(): Boolean = pagingEnabled && pageCount > 1

    override fun performClick(): Boolean {
        super.performClick()
        return true
    }

    private fun beginPress(slot: Slot) {
        cancelPress()
        activeSlot = slot
        invalidate()
        performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
        scheduleLongPress(slot)
    }

    private fun scheduleLongPress(slot: Slot) {
        val key = slot.key
        if (key.longPress == LongPressAction.NONE && !key.repeatOnLongPress) return
        handler.postDelayed(longPressRunnable, 360L)
    }

    private fun startLongPress() {
        val slot = activeSlot ?: return
        val key = slot.key
        if (key.longPress == LongPressAction.NONE && !key.repeatOnLongPress) return
        longPressFired = true
        performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        if (key.repeatOnLongPress) {
            repeatActive = true
            handler.post(repeatRunnable)
        } else {
            if (key.longPress == LongPressAction.VOICE) voiceCaptured = true
            listener?.onLongPress(key)
        }
    }

    private fun finishPress(upSlot: Slot?) {
        handler.removeCallbacks(longPressRunnable)
        handler.removeCallbacks(repeatRunnable)
        val pressed = activeSlot
        when {
            voiceCaptured -> {
                listener?.onLongPressEnd(pressed?.key ?: upSlot?.key ?: Key("empty"))
            }
            longPressFired -> Unit
            else -> {
                val target = upSlot ?: pressed
                if (target != null) listener?.onKey(target.key)
            }
        }
        resetState()
    }

    private fun cancelPress() {
        handler.removeCallbacks(longPressRunnable)
        handler.removeCallbacks(repeatRunnable)
        resetState()
    }

    private fun resetState() {
        val hadActive = activeSlot != null
        activeSlot = null
        longPressFired = false
        repeatActive = false
        voiceCaptured = false
        swipeTriggered = false
        swipeDirection = 0
        if (hadActive) invalidate()
    }

    override fun onDetachedFromWindow() {
        cancelPress()
        offsetAnimator?.cancel()
        offsetAnimator = null
        indicatorAnimator?.cancel()
        indicatorAnimator = null
        swipeOffsetX = 0f
        peeking = false
        indicatorAlpha = 0f
        super.onDetachedFromWindow()
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        setWillNotDraw(false)
    }

    private companion object {
        const val MAX_CACHED_LAYOUTS = 24
        const val MAX_CACHED_ICONS = 24
    }

}
