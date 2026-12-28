package com.conime.ime

import android.app.Activity
import android.app.AlertDialog
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.AbsListView
import android.widget.BaseAdapter
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ListView
import android.widget.TextView
import android.widget.Toast
import com.conime.ime.input.NativeCore

/** Paginated list of learned voice corrections with per-entry deletion. */
class VoiceLearnerActivity : Activity() {

    private lateinit var listView: ListView
    private lateinit var emptyText: TextView
    private lateinit var countText: TextView
    private lateinit var adapter: LearnerAdapter

    private val entries = ArrayList<NativeCore.VoiceLearnerEntry>()
    private var coreReady = false
    private var loading = false
    private var endReached = false

    private val density get() = resources.displayMetrics.density

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        buildUi()
        startLoading()
    }

    private fun buildUi() {
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(color(R.color.settings_background))
            setPadding(dp(20), dp(18), dp(20), 0)
        }
        setContentView(root)

        val back = TextView(this).apply {
            text = getString(R.string.voice_learner_back)
            setTextColor(color(R.color.settings_accent))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
            setPadding(0, dp(4), dp(12), dp(8))
            isClickable = true
            setOnClickListener { finish() }
        }
        root.addView(back)

        root.addView(TextView(this).apply {
            text = getString(R.string.voice_learner_title)
            setTextColor(color(R.color.settings_text))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 25f)
            typeface = Typeface.create("sans-serif", Typeface.BOLD)
        })

        root.addView(TextView(this).apply {
            text = getString(R.string.voice_learner_subtitle)
            setTextColor(color(R.color.settings_subtext))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12.5f)
            setLineSpacing(0f, 1.15f)
            setPadding(0, dp(6), 0, 0)
        })

        countText = TextView(this).apply {
            text = getString(R.string.voice_learner_loading)
            setTextColor(color(R.color.settings_subtext))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            setPadding(0, dp(10), 0, dp(10))
        }
        root.addView(countText)

        val listContainer = FrameLayout(this)
        root.addView(
            listContainer,
            LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                0,
                1f
            )
        )

        listView = ListView(this).apply {
            divider = null
            dividerHeight = 0
            setPadding(0, 0, 0, dp(20))
            clipToPadding = false
            setSelectionAfterHeaderView()
        }
        adapter = LearnerAdapter()
        listView.adapter = adapter
        listContainer.addView(
            listView,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT
            )
        )

        emptyText = TextView(this).apply {
            text = getString(R.string.voice_learner_loading)
            setTextColor(color(R.color.settings_subtext))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            gravity = Gravity.CENTER
            setPadding(dp(20), dp(40), dp(20), dp(40))
        }
        listContainer.addView(
            emptyText,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.WRAP_CONTENT,
                Gravity.CENTER
            )
        )
        listView.emptyView = emptyText

        listView.setOnScrollListener(object : AbsListView.OnScrollListener {
            override fun onScrollStateChanged(view: AbsListView?, scrollState: Int) = Unit

            override fun onScroll(
                view: AbsListView?,
                firstVisibleItem: Int,
                visibleItemCount: Int,
                totalItemCount: Int
            ) {
                if (totalItemCount == 0) return
                if (firstVisibleItem + visibleItemCount >= totalItemCount - 3) {
                    loadNextPage()
                }
            }
        })
    }

    private fun startLoading() {
        Thread({
            val ready = NativeCore.ensure(applicationContext)
            runOnUiThread {
                if (isFinishing || isDestroyed) return@runOnUiThread
                coreReady = ready
                if (ready) {
                    emptyText.text = getString(R.string.voice_learner_empty)
                    loadNextPage()
                } else {
                    emptyText.text = getString(R.string.voice_learner_error)
                    countText.text = getString(R.string.voice_learner_error)
                }
            }
        }, "conime-voice-learner-load").start()
    }

    private fun loadNextPage() {
        if (!coreReady || loading || endReached) return
        loading = true
        updateCount()
        val offset = entries.size
        val page = NativeCore.voiceLearnerEntries(offset, PAGE_SIZE)
        loading = false
        if (page.isEmpty()) {
            endReached = true
            updateCount()
            return
        }
        entries.addAll(page)
        if (page.size < PAGE_SIZE) endReached = true
        adapter.notifyDataSetChanged()
        updateCount()
    }

    private fun updateCount() {
        countText.text = when {
            !coreReady -> getString(R.string.voice_learner_loading)
            loading -> getString(R.string.voice_learner_loading)
            entries.isEmpty() -> getString(R.string.voice_learner_count, 0)
            endReached -> getString(R.string.voice_learner_count, entries.size)
            else -> getString(R.string.voice_learner_loaded, entries.size)
        }
    }

    private fun confirmDelete(entry: NativeCore.VoiceLearnerEntry) {
        AlertDialog.Builder(this)
            .setTitle(R.string.voice_learner_delete_title)
            .setMessage(
                getString(
                    R.string.voice_learner_delete_message,
                    entry.wrong,
                    entry.correct
                )
            )
            .setPositiveButton(R.string.voice_learner_delete) { _, _ -> deleteEntry(entry) }
            .setNegativeButton(R.string.cancel, null)
            .show()
    }

    private fun deleteEntry(entry: NativeCore.VoiceLearnerEntry) {
        if (!NativeCore.removeVoiceLearnerEntry(entry.wrong)) {
            Toast.makeText(this, R.string.voice_learner_delete_failed, Toast.LENGTH_SHORT).show()
            return
        }
        val index = entries.indexOfFirst { it.wrong == entry.wrong }
        if (index >= 0) {
            entries.removeAt(index)
            adapter.notifyDataSetChanged()
        }
        Toast.makeText(this, R.string.voice_learner_deleted, Toast.LENGTH_SHORT).show()
        updateCount()
        // Refill the viewport when deleting leaves only a few loaded rows.
        if (!endReached && entries.size <= 5) loadNextPage()
    }

    private inner class LearnerAdapter : BaseAdapter() {
        override fun getCount(): Int = entries.size

        override fun getItem(position: Int): Any = entries[position]

        override fun getItemId(position: Int): Long = position.toLong()

        override fun getView(position: Int, convertView: View?, parent: ViewGroup?): View {
            val entry = entries[position]
            val outer = LinearLayout(this@VoiceLearnerActivity).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(0, 0, 0, dp(10))
                layoutParams = AbsListView.LayoutParams(
                    AbsListView.LayoutParams.MATCH_PARENT,
                    AbsListView.LayoutParams.WRAP_CONTENT
                )
            }
            val card = LinearLayout(this@VoiceLearnerActivity).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                background = rounded(color(R.color.settings_card), 14f)
                setPadding(dp(16), dp(13), dp(10), dp(13))
            }
            val textColumn = LinearLayout(this@VoiceLearnerActivity).apply {
                orientation = LinearLayout.VERTICAL
            }
            textColumn.addView(TextView(this@VoiceLearnerActivity).apply {
                text = "${entry.wrong}  →  ${entry.correct}"
                setTextColor(color(R.color.settings_text))
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
                typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
            })
            textColumn.addView(TextView(this@VoiceLearnerActivity).apply {
                text = getString(
                    R.string.voice_learner_entry_meta,
                    entry.weight,
                    entry.lastSeq
                )
                setTextColor(color(R.color.settings_subtext))
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 11.5f)
                setPadding(0, dp(4), 0, 0)
            })
            card.addView(
                textColumn,
                LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
            )

            val deleteButton = TextView(this@VoiceLearnerActivity).apply {
                text = getString(R.string.voice_learner_delete)
                setTextColor(DELETE_COLOR)
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
                typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
                gravity = Gravity.CENTER
                setPadding(dp(12), dp(9), dp(12), dp(9))
                background = rounded(DELETE_BG_COLOR, 10f)
                isClickable = true
                isFocusable = true
                setOnClickListener { confirmDelete(entry) }
            }
            card.addView(deleteButton)

            outer.addView(
                card,
                LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.MATCH_PARENT,
                    LinearLayout.LayoutParams.WRAP_CONTENT
                )
            )
            return outer
        }
    }

    private fun rounded(fill: Int, radiusDp: Float): GradientDrawable =
        GradientDrawable().apply {
            setColor(fill)
            cornerRadius = radiusDp * density
        }

    private fun color(id: Int): Int = getColor(id)

    private fun dp(value: Int): Int = (value * density + 0.5f).toInt()

    companion object {
        private const val PAGE_SIZE = 30
        private val DELETE_COLOR = Color.rgb(214, 69, 69)
        private val DELETE_BG_COLOR = Color.rgb(253, 236, 236)
    }
}
