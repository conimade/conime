package com.conime.ime.keyboard

import android.content.Context
import android.content.res.Configuration
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import com.conime.ime.R
import com.conime.ime.voice.VoicePanel
import kotlin.math.roundToInt

sealed interface VoiceUiState {
    data object Idle : VoiceUiState
    data class Listening(
        val level: Float,
        val partial: String,
        val committedChars: Int = 0
    ) : VoiceUiState
    data class Processing(val partial: String) : VoiceUiState
    data class Message(val text: String) : VoiceUiState
}

/**
 * The whole input view: candidate strip on top, keyboard below, and an
 * expandable candidate panel that overlays the keyboard when requested.
 *
 * The strip, the key grid and the expanded candidate grid are custom canvas
 * views, so typing does not allocate or re-layout a View per candidate/key.
 */
class KeyboardHost(
    context: Context,
    private val listener: Listener
) : FrameLayout(context) {

    interface Listener {
        fun onKey(key: Key)
        fun onLongPress(key: Key)
        fun onLongPressEnd(key: Key)
        fun onPageSwipe(delta: Int)
        fun onCandidate(index: Int)
        fun onModeChipTap()
        fun onVoiceHoldStart()
        fun onVoiceHoldEnd()
    }

    private val column: LinearLayout
    private val toolbar: FrameLayout
    private val modeChip: TextView
    private val candidateScroll: HorizontalScrollView
    private val candidateStrip: CandidateStripView
    private val expandButton: ImageView
    private val voicePanel: VoicePanel
    private val divider: View

    private val panel: LinearLayout
    private lateinit var panelGrid: CandidateGridView
    private lateinit var panelScroll: ScrollView
    private lateinit var panelCount: TextView
    private lateinit var panelPrev: TextView
    private lateinit var panelNext: TextView

    private var palette = KeyboardPalette(context.resources)
    private var candidates: List<String> = emptyList()
    private var hintText: String = ""
    private var modeLabel: String = "注音"
    private var panelOpen = false
    private var panelPage = 0
    var voiceState: VoiceUiState = VoiceUiState.Idle
        private set

    /** Optional glyph filter for a visible expanded-panel page [start, end). */
    var visibleGlyphFilter: ((List<String>, Int, Int) -> List<String>?)? = null

    /** Notifies the owner when a page filter replaced [candidates]. */
    var onCandidatesFiltered: ((List<String>) -> Unit)? = null

    private val keyboard = KeyboardView(context)
    private val density = resources.displayMetrics.density

    init {
        setBackgroundColor(palette.background)

        column = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
        }

        toolbar = FrameLayout(context)
        val bar = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(6), 0, dp(2), 0)
        }

        modeChip = TextView(context).apply {
            gravity = Gravity.CENTER
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
            isClickable = true
            isFocusable = true
            contentDescription = context.getString(R.string.switch_language)
            setOnClickListener { listener.onModeChipTap() }
        }
        bar.addView(modeChip, LinearLayout.LayoutParams(dp(42), dp(30)).apply {
            marginEnd = dp(2)
        })
        modeChip.text = modeLabel

        candidateScroll = HorizontalScrollView(context).apply {
            isHorizontalScrollBarEnabled = false
            overScrollMode = OVER_SCROLL_NEVER
            isFillViewport = false
        }
        candidateStrip = CandidateStripView(context).apply {
            onCandidate = { index -> listener.onCandidate(index) }
        }
        candidateScroll.addView(candidateStrip, FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.WRAP_CONTENT, FrameLayout.LayoutParams.MATCH_PARENT
        ))
        bar.addView(candidateScroll, LinearLayout.LayoutParams(0, dp(44), 1f).apply {
            marginStart = dp(4)
        })

        expandButton = ImageView(context).apply {
            setImageResource(R.drawable.ic_expand_more)
            scaleType = ImageView.ScaleType.FIT_CENTER
            setPadding(dp(7), dp(13), dp(7), dp(13))
            isClickable = true
            contentDescription = context.getString(R.string.expand_candidates)
            visibility = GONE
            setOnClickListener { togglePanel(!panelOpen) }
        }
        bar.addView(expandButton, LinearLayout.LayoutParams(dp(34), dp(44)))

        toolbar.addView(bar, FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT
        ))

        divider = View(context)
        toolbar.addView(divider, FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT, dp(1), Gravity.BOTTOM
        ))

        voicePanel = VoicePanel(context)
        toolbar.addView(voicePanel, FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT
        ).apply {
            setMargins(dp(3), dp(2), dp(3), dp(2))
        })

        column.addView(toolbar, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, dp(46)
        ))

        keyboard.listener = object : KeyboardView.Listener {
            override fun onKey(key: Key) = listener.onKey(key)
            override fun onLongPress(key: Key) = listener.onLongPress(key)
            override fun onLongPressEnd(key: Key) = listener.onLongPressEnd(key)
            override fun onPageSwipe(delta: Int) = listener.onPageSwipe(delta)
        }
        column.addView(keyboard, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ))

        panel = buildPanel()
        addView(column, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        addView(panel, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT).apply {
            topMargin = dp(46)
        })

        applyTheme()
        applyMetrics()
    }

    fun setLayout(layout: KeyboardLayout, paging: Boolean = false) {
        keyboard.pagingEnabled = paging
        keyboard.setLayout(layout)
    }

    /** Page description used by the floating page pill while swiping. */
    fun setPageInfo(label: String, index: Int, count: Int) {
        keyboard.pageLabel = label
        keyboard.pageIndex = index
        keyboard.pageCount = count
        keyboard.invalidate()
    }

    fun flashPageIndicator() = keyboard.flashPageIndicator()

    fun setCandidates(items: List<String>) {
        if (items != candidates) {
            panelPage = 0
        }
        candidates = items
        if (panelOpen && items.isEmpty()) togglePanel(false)
        renderCandidates()
        if (panelOpen) renderPanel()
    }

    fun setHint(text: String) {
        hintText = text
        if (candidates.isEmpty()) renderCandidates()
    }

    fun setModeLabel(label: String) {
        if (modeLabel == label) return
        modeLabel = label
        modeChip.text = label
    }

    fun setVoiceState(state: VoiceUiState) {
        voiceState = state
        when (state) {
            VoiceUiState.Idle -> voicePanel.hide()
            is VoiceUiState.Listening ->
                voicePanel.showListening(state.level, state.partial, state.committedChars)
            is VoiceUiState.Processing -> voicePanel.showProcessing(state.partial)
            is VoiceUiState.Message -> voicePanel.showMessage(state.text)
        }
    }

    fun applyTheme() {
        palette = KeyboardPalette(resources)
        setBackgroundColor(palette.background)
        toolbar.setBackgroundColor(palette.panel)
        divider.setBackgroundColor(palette.divider)
        modeChip.setTextColor(palette.accent)
        modeChip.background = rounded(palette.accentSoft, 14f)
        expandButton.setColorFilter(palette.hint)
        keyboard.palette = palette
        candidateStrip.palette = palette
        panelGrid.palette = palette
        panel.background = panelBackground()
        renderCandidates()
        if (panelOpen) renderPanel()
    }

    fun applyMetrics() {
        val config = resources.configuration
        val landscape = config.orientation == Configuration.ORIENTATION_LANDSCAPE
        val baseDp = when {
            landscape -> 42f
            config.screenHeightDp < 620 -> 47f
            config.screenHeightDp < 720 -> 51f
            else -> 56f
        }
        val scale = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .getFloat(PREF_HEIGHT, 1f)
            .coerceIn(HEIGHT_MIN, HEIGHT_MAX)
        val barDp = if (landscape) 42 else 46
        // Keep five rows plus the toolbar on screen even at the maximum height.
        val maxTotalDp = config.screenHeightDp * (if (landscape) 0.86f else 0.58f)
        val maxRowDp = ((maxTotalDp - barDp - ROW_GAP_DP * 4 - KEY_PADDING_DP * 2) / 5f)
            .coerceAtLeast(baseDp * HEIGHT_MIN)
        val rowDp = (baseDp * scale).coerceIn(baseDp * HEIGHT_MIN, maxRowDp)
        keyboard.rowHeight = rowDp * density
        toolbar.layoutParams = (toolbar.layoutParams as LinearLayout.LayoutParams).apply {
            height = dp(barDp)
        }
        panel.layoutParams = (panel.layoutParams as LayoutParams).apply {
            topMargin = dp(barDp)
        }
        requestLayout()
    }

    /**
     * The keyboard height must not depend on whether the candidate panel is
     * visible. A MATCH_PARENT overlay would otherwise stretch the input view to
     * the whole screen, and the editor would hide the soft keyboard.
     *
     * The expanded candidate panel is the exception: it grows the input view
     * upward until the panel covers half of the screen. The page size is then
     * calculated from the panel viewport so a whole page fits without scrolling.
     * Collapsing it returns the view to the normal keyboard height.
     */
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val width = MeasureSpec.getSize(widthMeasureSpec)
        column.measure(
            MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
        )
        val collapsed = column.measuredHeight
        val top = (panel.layoutParams as LayoutParams).topMargin
        val height = if (panelOpen) {
            expandedHeight(collapsed, top, heightMeasureSpec)
        } else {
            collapsed
        }
        panel.measure(
            MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec((height - top).coerceAtLeast(0), MeasureSpec.EXACTLY)
        )
        setMeasuredDimension(width, height)
    }

    /** Height of the input view that makes the open panel fill half of the screen. */
    private fun expandedHeight(collapsed: Int, top: Int, heightMeasureSpec: Int): Int {
        val target = (displayHeightPx() * PANEL_SCREEN_FRACTION).roundToInt() + top
        // Respect the space the window manager grants the input view.
        val limit = if (MeasureSpec.getMode(heightMeasureSpec) == MeasureSpec.AT_MOST) {
            MeasureSpec.getSize(heightMeasureSpec)
        } else {
            target
        }
        return target.coerceAtMost(limit).coerceAtLeast(collapsed)
    }

    private fun displayHeightPx(): Int {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val manager = context.getSystemService(Context.WINDOW_SERVICE) as WindowManager
            return manager.currentWindowMetrics.bounds.height()
        }
        @Suppress("DEPRECATION")
        return resources.displayMetrics.heightPixels
    }

    private fun renderCandidates() {
        expandButton.visibility = if (candidates.isNotEmpty()) VISIBLE else GONE
        candidateStrip.setCandidates(candidates)
        candidateStrip.setHint(if (candidates.isEmpty()) hintText else "")
        if (candidates.isNotEmpty() && candidateScroll.scrollX != 0) {
            candidateScroll.scrollTo(0, 0)
        }
    }

    private fun arrowButton(symbol: String, enabled: Boolean, action: () -> Unit): TextView =
        TextView(context).apply {
            text = symbol
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 22f)
            setTextColor(palette.accent)
            alpha = if (enabled) 1f else 0.3f
            gravity = Gravity.CENTER
            isClickable = enabled
            isFocusable = enabled
            setOnClickListener { if (enabled) action() }
        }

    private fun buildPanel(): LinearLayout {
        val root = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            background = panelBackground()
            setPadding(dp(8), dp(6), dp(8), dp(8))
            visibility = GONE
            isClickable = true
            elevation = dp(4).toFloat()
        }

        val header = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(6), 0, dp(6), 0)
        }
        val title = TextView(context).apply {
            text = context.getString(R.string.candidate_panel_title)
            setTextColor(palette.accent)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        }
        panelCount = TextView(context).apply {
            setTextColor(palette.hint)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
        }
        val close = TextView(context).apply {
            text = context.getString(R.string.candidate_panel_close)
            setTextColor(palette.accent)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            gravity = Gravity.CENTER
            setPadding(dp(12), dp(7), dp(12), dp(7))
            background = rounded(palette.accentSoft, 12f)
            isClickable = true
            isFocusable = true
            setOnClickListener { togglePanel(false) }
        }
        header.addView(title)
        header.addView(panelCount, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { marginStart = dp(8) })
        panelPrev = arrowButton("‹", enabled = false) {}
        panelNext = arrowButton("›", enabled = false) {}
        header.addView(panelPrev, LinearLayout.LayoutParams(dp(26), dp(30)).apply {
            marginStart = dp(4)
        })
        header.addView(panelNext, LinearLayout.LayoutParams(dp(26), dp(30)))
        header.addView(View(context), LinearLayout.LayoutParams(0, 1, 1f))
        header.addView(close, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ))
        root.addView(header, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, dp(PANEL_HEADER_DP)
        ))

        panelGrid = CandidateGridView(context).apply {
            palette = this@KeyboardHost.palette
            onCandidate = { index ->
                togglePanel(false)
                listener.onCandidate(index)
            }
        }
        val scroll = ScrollView(context).apply {
            isVerticalScrollBarEnabled = true
            overScrollMode = OVER_SCROLL_IF_CONTENT_SCROLLS
        }
        panelScroll = scroll
        scroll.addOnLayoutChangeListener { _, _, top, _, bottom, _, oldTop, _, oldBottom ->
            if (panelOpen && (bottom - top) != (oldBottom - oldTop)) renderPanel()
        }
        scroll.addView(panelGrid, FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT
        ))
        root.addView(scroll, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f
        ))
        return root
    }

    private fun renderPanel() {
        if (candidates.isEmpty()) {
            panelCount.text = context.getString(R.string.candidate_panel_count, 0)
            panelPrev.visibility = GONE
            panelNext.visibility = GONE
            panelGrid.setPage(emptyList(), 0, 0, PANEL_COLUMNS_LONG)
            return
        }
        val rows = panelGrid.rowsForHeight(panelGridViewportHeight())
        val pageStarts = buildPageStarts(rows)
        val pages = pageStarts.size.coerceAtLeast(1)
        panelPage = panelPage.coerceIn(0, pages - 1)
        panelCount.text = if (pages > 1) {
            context.getString(
                R.string.candidate_panel_page, candidates.size, panelPage + 1, pages
            )
        } else {
            context.getString(R.string.candidate_panel_count, candidates.size)
        }
        panelPrev.visibility = if (pages > 1) VISIBLE else GONE
        panelNext.visibility = if (pages > 1) VISIBLE else GONE
        panelPrev.alpha = if (panelPage > 0) 1f else 0.3f
        panelNext.alpha = if (panelPage < pages - 1) 1f else 0.3f
        panelPrev.setOnClickListener {
            if (panelPage > 0) {
                panelPage--
                renderPanel()
            }
        }
        panelNext.setOnClickListener {
            if (panelPage < pages - 1) {
                panelPage++
                renderPanel()
            }
        }

        val start = pageStarts.getOrElse(panelPage) { 0 }
        val columns = panelColumns(start, rows)
        val end = (start + rows * columns).coerceAtMost(candidates.size)
        val filtered = visibleGlyphFilter?.invoke(candidates, start, end)
        if (filtered != null && filtered != candidates) {
            candidates = filtered
            onCandidatesFiltered?.invoke(filtered)
            renderPanel()
            return
        }
        panelGrid.setPage(candidates, start, end - start, columns)
        // A new page starts at its first row, even if the previous page was
        // scrolled down (the grid can overflow on short screens).
        panelScroll.scrollTo(0, 0)
    }

    /** Viewport height available to the candidate grid inside the open panel. */
    private fun panelGridViewportHeight(): Int {
        if (panelScroll.height > 0) return panelScroll.height
        val panelHeight = (displayHeightPx() * PANEL_SCREEN_FRACTION).roundToInt()
        return (panelHeight - panel.paddingTop - panel.paddingBottom - dp(PANEL_HEADER_DP))
            .coerceAtLeast(0)
    }

    /** Page start offsets for a grid with the given number of visible rows. */
    private fun buildPageStarts(rows: Int): List<Int> {
        val starts = ArrayList<Int>()
        var start = 0
        while (start < candidates.size) {
            starts.add(start)
            start += rows * panelColumns(start, rows)
        }
        return starts
    }

    /** Six columns fit for short candidates; longer entries need four. */
    private fun panelColumns(start: Int, rows: Int): Int {
        val end = (start + rows * PANEL_COLUMNS_SHORT).coerceAtMost(candidates.size)
        for (index in start until end) {
            if (candidates[index].length > PANEL_SHORT_MAX_CHARS) return PANEL_COLUMNS_LONG
        }
        return PANEL_COLUMNS_SHORT
    }

    private fun togglePanel(open: Boolean) {
        if (panelOpen == open) return
        panelOpen = open
        if (open) {
            panelPage = 0
            renderPanel()
            panel.visibility = VISIBLE
            panel.alpha = 0f
            panel.animate().alpha(1f).setDuration(120L).start()
            keyboard.visibility = VISIBLE
        } else {
            panel.visibility = GONE
        }
        // Growing or shrinking the panel also grows or shrinks the input view.
        requestLayout()
    }

    private fun panelBackground(): GradientDrawable {
        val radius = 18f * density
        return GradientDrawable().apply {
            setColor(palette.panel)
            cornerRadii = floatArrayOf(radius, radius, radius, radius, 0f, 0f, 0f, 0f)
        }
    }

    private fun rounded(color: Int, radiusDp: Float): GradientDrawable =
        GradientDrawable().apply {
            setColor(color)
            cornerRadius = radiusDp * density
        }

    private fun dp(value: Int): Int = (value * density).roundToInt()

    companion object {
        const val PREFS = "conime_settings"
        const val PREF_HEIGHT = "keyboard_height"
        const val HEIGHT_MIN = 0.7f
        const val HEIGHT_MAX = 1.4f
        private const val PANEL_SCREEN_FRACTION = 0.5f
        private const val PANEL_HEADER_DP = 40
        private const val PANEL_COLUMNS_SHORT = 6
        private const val PANEL_COLUMNS_LONG = 4
        private const val PANEL_SHORT_MAX_CHARS = 2
        private const val ROW_GAP_DP = 5f
        private const val KEY_PADDING_DP = 4f
    }
}
