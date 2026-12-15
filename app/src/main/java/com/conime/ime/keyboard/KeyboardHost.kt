package com.conime.ime.keyboard

import android.content.Context
import android.content.res.Configuration
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.text.TextUtils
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
    data class Listening(val level: Float, val partial: String) : VoiceUiState
    data class Processing(val partial: String) : VoiceUiState
    data class Message(val text: String) : VoiceUiState
}

/**
 * The whole input view: candidate strip on top, keyboard below, and an
 * expandable candidate panel that overlays the keyboard when requested.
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
    private val candidateRow: LinearLayout
    private val expandButton: ImageView
    private val voicePanel: VoicePanel
    private val divider: View

    private val panel: LinearLayout
    private lateinit var panelList: LinearLayout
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
        candidateRow = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        candidateScroll.addView(candidateRow, FrameLayout.LayoutParams(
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
            is VoiceUiState.Listening -> voicePanel.showListening(state.level, state.partial)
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
     * upward until the panel covers most of the screen, so a whole page of
     * candidates is visible without scrolling. Collapsing it returns the view to
     * the normal keyboard height.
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

    /** Height of the input view that makes the open panel fill most of the screen. */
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
        candidateRow.removeAllViews()
        expandButton.visibility = if (candidates.isNotEmpty()) VISIBLE else GONE
        if (candidates.isEmpty()) {
            if (hintText.isNotEmpty()) {
                val hint = TextView(context).apply {
                    text = hintText
                    setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
                    setTextColor(palette.hint)
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                    setPadding(dp(6), 0, dp(6), 0)
                    gravity = Gravity.CENTER_VERTICAL
                }
                candidateRow.addView(hint, LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.WRAP_CONTENT, dp(44)
                ))
            }
            return
        }

        if (candidates.size <= STRIP_LIMIT) {
            candidates.forEachIndexed { index, text ->
                candidateRow.addView(candidateChip(text, index),
                    LinearLayout.LayoutParams(
                        LinearLayout.LayoutParams.WRAP_CONTENT, dp(44)
                    ))
            }
        } else {
            // The strip only previews the best candidates; the expand button
            // opens the paged panel with every homophone.
            for (index in 0 until STRIP_LIMIT) {
                candidateRow.addView(candidateChip(candidates[index], index),
                    LinearLayout.LayoutParams(
                        LinearLayout.LayoutParams.WRAP_CONTENT, dp(44)
                    ))
            }
        }
        candidateScroll.post { candidateScroll.scrollTo(0, 0) }
    }

    private fun candidateChip(text: String, index: Int): TextView =
        TextView(context).apply {
            this.text = text
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
            setTextColor(if (index == 0) palette.candidateFirst else palette.candidateText)
            maxLines = 1
            setPadding(dp(13), 0, dp(13), 0)
            gravity = Gravity.CENTER
            isClickable = true
            isFocusable = true
            setOnClickListener { listener.onCandidate(index) }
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
            LinearLayout.LayoutParams.MATCH_PARENT, dp(40)
        ))

        panelList = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(0, dp(2), 0, dp(2))
        }
        val scroll = ScrollView(context).apply {
            isVerticalScrollBarEnabled = true
            overScrollMode = OVER_SCROLL_IF_CONTENT_SCROLLS
        }
        panelScroll = scroll
        scroll.addView(panelList, FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT
        ))
        root.addView(scroll, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f
        ))
        return root
    }

    private fun renderPanel() {
        panelList.removeAllViews()
        if (candidates.isEmpty()) {
            panelCount.text = context.getString(R.string.candidate_panel_count, 0)
            panelPrev.visibility = GONE
            panelNext.visibility = GONE
            return
        }
        val pages = (candidates.size + PANEL_PAGE_SIZE - 1) / PANEL_PAGE_SIZE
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

        val start = panelPage * PANEL_PAGE_SIZE
        val end = (start + PANEL_PAGE_SIZE).coerceAtMost(candidates.size)
        val page = candidates.subList(start, end)
        val columns = if (page.all { it.length <= 2 }) 6 else 4
        var index = 0
        while (index < page.size) {
            val row = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
            }
            for (column in 0 until columns) {
                if (index >= page.size) {
                    row.addView(View(context), LinearLayout.LayoutParams(0, 1, 1f))
                    continue
                }
                val localIndex = index
                val candidateIndex = start + localIndex
                val text = page[localIndex]
                val chip = TextView(context).apply {
                    this.text = text
                    gravity = Gravity.CENTER
                    setTextSize(
                        TypedValue.COMPLEX_UNIT_SP,
                        if (text.length <= 2) 20f else 15f
                    )
                    setTextColor(
                        if (candidateIndex == 0) palette.candidateFirst else palette.candidateText
                    )
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                    setPadding(dp(4), 0, dp(4), 0)
                    background = rounded(
                        if (candidateIndex == 0) palette.accentSoft else palette.key,
                        10f
                    )
                    isClickable = true
                    isFocusable = true
                    setOnClickListener {
                        togglePanel(false)
                        listener.onCandidate(candidateIndex)
                    }
                }
                row.addView(chip, LinearLayout.LayoutParams(0, dp(50), 1f).apply {
                    setMargins(dp(4), dp(4), dp(4), dp(4))
                })
                index++
            }
            panelList.addView(row, LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
            ))
        }
        // A new page starts at its first row, even if the previous page was
        // scrolled down (the grid can overflow on short screens).
        panelScroll.post { panelScroll.scrollTo(0, 0) }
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
        private const val STRIP_LIMIT = 10
        private const val PANEL_PAGE_SIZE = 48
        private const val PANEL_SCREEN_FRACTION = 0.8f
        private const val ROW_GAP_DP = 5f
        private const val KEY_PADDING_DP = 4f
    }
}
