package com.conime.ime

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.StateListDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.text.InputType
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.SeekBar
import android.widget.Switch
import android.widget.TextView
import android.widget.Toast
import com.conime.ime.input.NativeCore
import com.conime.ime.keyboard.KeyboardHost
import java.io.File
import kotlin.math.roundToInt

/** Launcher / setup screen: enable the IME, pick it, grant the mic, choose script. */
class SettingsActivity : Activity() {

    private lateinit var enableStatus: TextView
    private lateinit var micStatus: TextView
    private lateinit var micButton: TextView
    private lateinit var micCard: LinearLayout
    private val scriptButtons = LinkedHashMap<ScriptMode, TextView>()
    private lateinit var testField: EditText
    private var voiceEnabled = false

    private val density get() = resources.displayMetrics.density

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        buildUi()
    }

    override fun onResume() {
        super.onResume()
        refreshStatus()
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode != REQUEST_MIC) return
        val granted = grantResults.firstOrNull() == PackageManager.PERMISSION_GRANTED
        Toast.makeText(
            this,
            if (granted) R.string.mic_permission_granted else R.string.mic_permission_denied,
            Toast.LENGTH_SHORT
        ).show()
        refreshStatus()
    }

    private fun buildUi() {
        val scroll = ScrollView(this).apply {
            setBackgroundColor(color(R.color.settings_background))
            isFillViewport = true
        }
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(20), dp(22), dp(20), dp(30))
        }
        scroll.addView(root)
        setContentView(scroll)

        root.addView(TextView(this).apply {
            text = getString(R.string.settings_title)
            setTextColor(color(R.color.settings_text))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 29f)
            typeface = Typeface.create("sans-serif", Typeface.BOLD)
        })
        root.addView(TextView(this).apply {
            text = getString(R.string.settings_subtitle)
            setTextColor(color(R.color.settings_subtext))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            setPadding(0, dp(6), 0, 0)
        }, marginParams(top = 0))

        // 1. Enable the IME.
        val enableCard = card(
            title = getString(R.string.settings_enable_title),
            description = getString(R.string.settings_enable_desc)
        )
        enableStatus = TextView(this).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12.5f)
            setPadding(0, dp(8), 0, 0)
        }
        enableCard.addView(enableStatus)
        enableCard.addView(
            actionButton(getString(R.string.settings_enable_button)) { openImeSettings() },
            marginParams(top = 12)
        )
        root.addView(enableCard, marginParams(top = 22))

        // 2. Choose this IME.
        val switchCard = card(
            title = getString(R.string.settings_switch_title),
            description = getString(R.string.settings_switch_desc)
        )
        switchCard.addView(
            actionButton(getString(R.string.settings_switch_button)) { showImePicker() },
            marginParams(top = 12)
        )
        root.addView(switchCard, marginParams(top = 14))

        // 3. Microphone permission.
        micCard = card(
            title = getString(R.string.settings_mic_title),
            description = getString(R.string.settings_mic_denied)
        )
        micStatus = micCard.getChildAt(1) as TextView
        micButton = actionButton(getString(R.string.settings_mic_button)) { requestMic() }
        micCard.addView(micButton, marginParams(top = 12))
        root.addView(micCard, marginParams(top = 14))

        // 4. Chinese script.
        val scriptCard = card(
            title = getString(R.string.settings_script_title),
            description = getString(R.string.settings_script_desc)
        )
        val toggleRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            background = rounded(color(R.color.settings_background), 13f)
            setPadding(dp(3), dp(3), dp(3), dp(3))
        }
        val scriptOptions = listOf(
            ScriptMode.SIMPLIFIED to R.string.settings_script_sc,
            ScriptMode.TRADITIONAL to R.string.settings_script_tc,
            ScriptMode.TRADITIONAL_TO_SIMPLIFIED to R.string.settings_script_tc_sc,
            ScriptMode.SIMPLIFIED_TO_TRADITIONAL to R.string.settings_script_sc_tc
        )
        scriptOptions.forEachIndexed { index, (mode, labelRes) ->
            val button = scriptButton(getString(labelRes), mode)
            scriptButtons[mode] = button
            toggleRow.addView(button, LinearLayout.LayoutParams(0, dp(40), 1f).apply {
                if (index > 0) marginStart = dp(3)
            })
        }
        scriptCard.addView(toggleRow, marginParams(top = 12))
        root.addView(scriptCard, marginParams(top = 14))

        // 5. Keyboard height.
        val heightCard = card(
            title = getString(R.string.settings_height_title),
            description = getString(R.string.settings_height_desc)
        )
        val heightPrefs = getSharedPreferences(KeyboardHost.PREFS, MODE_PRIVATE)
        val heightValue = TextView(this).apply {
            setTextColor(color(R.color.settings_accent))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
            gravity = Gravity.END
        }
        val heightSteps = ((KeyboardHost.HEIGHT_MAX - KeyboardHost.HEIGHT_MIN) * 100f)
            .roundToInt()
        val heightBar = SeekBar(this).apply {
            max = heightSteps
            progress = (
                (heightPrefs.getFloat(KeyboardHost.PREF_HEIGHT, 1f) -
                    KeyboardHost.HEIGHT_MIN) * 100f
                ).roundToInt().coerceIn(0, heightSteps)
            progressTintList = ColorStateList.valueOf(color(R.color.settings_accent))
            thumbTintList = ColorStateList.valueOf(color(R.color.settings_accent))
            setPadding(0, dp(10), 0, 0)
        }
        fun heightPercent(): Float = KeyboardHost.HEIGHT_MIN + heightBar.progress / 100f
        fun renderHeight() {
            heightValue.text = getString(
                R.string.settings_height_value,
                (heightPercent() * 100f).roundToInt()
            )
        }
        renderHeight()
        heightBar.setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
            override fun onProgressChanged(seekBar: SeekBar?, progress: Int, fromUser: Boolean) {
                if (!fromUser) return
                renderHeight()
                heightPrefs.edit()
                    .putFloat(KeyboardHost.PREF_HEIGHT, heightPercent())
                    .apply()
            }

            override fun onStartTrackingTouch(seekBar: SeekBar?) = Unit
            override fun onStopTrackingTouch(seekBar: SeekBar?) = Unit
        })
        val heightRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        heightRow.addView(heightBar, LinearLayout.LayoutParams(0, dp(44), 1f))
        heightRow.addView(heightValue, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { marginStart = dp(10) })
        heightCard.addView(heightRow, marginParams(top = 8))

        val heightScale = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(dp(2), 0, dp(2), 0)
        }
        heightScale.addView(TextView(this).apply {
            text = getString(R.string.settings_height_short)
            setTextColor(color(R.color.settings_subtext))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
        })
        heightScale.addView(View(this), LinearLayout.LayoutParams(0, 1, 1f))
        heightScale.addView(TextView(this).apply {
            text = getString(R.string.settings_height_tall)
            setTextColor(color(R.color.settings_subtext))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
        })
        heightCard.addView(heightScale)
        root.addView(heightCard, marginParams(top = 14))

        // 6. Frequently used characters float to the front.
        val learningCard = card(
            title = getString(R.string.settings_learning_title),
            description = getString(R.string.settings_learning_desc)
        )
        val learningSwitch = styledSwitch(
            getString(R.string.settings_learning_toggle),
            getSharedPreferences("conime_settings", MODE_PRIVATE)
                .getBoolean("zhuyin_learning", true)
        ) { checked ->
            getSharedPreferences("conime_settings", MODE_PRIVATE).edit()
                .putBoolean("zhuyin_learning", checked).apply()
        }
        learningCard.addView(learningSwitch)
        root.addView(learningCard, marginParams(top = 14))

        // 7. Voice input: off by default so the ASR model is never loaded.
        val voiceCard = card(
            title = getString(R.string.settings_voice_title),
            description = getString(R.string.settings_voice_desc)
        )
        val voiceSwitch = styledSwitch(
            getString(R.string.settings_voice_toggle),
            getSharedPreferences("conime_settings", MODE_PRIVATE)
                .getBoolean("voice_input", false)
        ) { checked ->
            getSharedPreferences("conime_settings", MODE_PRIVATE).edit()
                .putBoolean("voice_input", checked).apply()
            voiceEnabled = checked
            refreshVoiceUi()
            if (checked && checkSelfPermission(Manifest.permission.RECORD_AUDIO) !=
                PackageManager.PERMISSION_GRANTED
            ) {
                requestMic()
            }
        }
        voiceCard.addView(voiceSwitch, marginParams(top = 10))
        voiceCard.addView(TextView(this).apply {
            text = getString(R.string.settings_voice_toggle_desc)
            setTextColor(color(R.color.settings_subtext))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 11.5f)
            setLineSpacing(0f, 1.15f)
        }, marginParams(top = 6))
        voiceCard.addView(TextView(this).apply {
            text = getString(R.string.settings_voice_reset_desc)
            setTextColor(color(R.color.settings_subtext))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 11.5f)
            setLineSpacing(0f, 1.15f)
        }, marginParams(top = 10))
        voiceCard.addView(
            actionButton(getString(R.string.settings_voice_view)) {
                startActivity(Intent(this@SettingsActivity, VoiceLearnerActivity::class.java))
            },
            marginParams(top = 12)
        )
        voiceCard.addView(
            actionButton(getString(R.string.settings_voice_reset)) { confirmVoiceReset() },
            marginParams(top = 10)
        )
        root.addView(voiceCard, marginParams(top = 14))

        // 8. Try the keyboard.
        val testCard = card(
            title = getString(R.string.settings_test_title),
            description = getString(R.string.settings_test_hint_voice_off)
        )
        testField = EditText(this).apply {
            hint = getString(R.string.settings_test_hint_voice_off)
            setTextColor(color(R.color.settings_text))
            setHintTextColor(color(R.color.settings_subtext))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or
                InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
            minLines = 3
            gravity = Gravity.TOP
            setPadding(dp(14), dp(12), dp(14), dp(12))
            background = roundedWithStroke(
                color(R.color.settings_card), color(R.color.divider), 12f
            )
        }
        testCard.addView(testField, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, dp(96)
        ).apply { topMargin = dp(12) })
        root.addView(testCard, marginParams(top = 14))

        // Footer.
        root.addView(TextView(this).apply {
            text = getString(R.string.settings_footer)
            setTextColor(color(R.color.settings_subtext))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
            gravity = Gravity.CENTER
            setPadding(0, dp(24), 0, dp(6))
        })
        root.addView(TextView(this).apply {
            text = getString(R.string.settings_version, versionName())
            setTextColor(color(R.color.settings_subtext))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
            gravity = Gravity.CENTER
        })

        updateScriptButtons()
        refreshStatus()
    }

    private fun refreshStatus() {
        val imm = getSystemService(InputMethodManager::class.java)
        // Android 14+ blocks Settings.Secure.ENABLED_INPUT_METHODS for apps
        // targeting API 34 or newer. Ask InputMethodManager instead so the
        // settings screen also works on Android 16 / targetSdk 36.
        val isEnabled = imm.enabledInputMethodList.any { it.packageName == packageName }
        val isCurrent = try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                imm.currentInputMethodInfo?.packageName == packageName
            } else {
                Settings.Secure.getString(
                    contentResolver, Settings.Secure.DEFAULT_INPUT_METHOD
                ).orEmpty().startsWith("$packageName/")
            }
        } catch (_: SecurityException) {
            // Some vendor ROMs restrict this even on older releases.
            false
        }
        enableStatus.text = when {
            isCurrent -> getString(R.string.settings_status_current)
            isEnabled -> getString(R.string.settings_status_enabled)
            else -> getString(R.string.settings_status_disabled)
        }
        enableStatus.setTextColor(
            if (isEnabled) color(R.color.settings_accent) else color(R.color.settings_subtext)
        )

        voiceEnabled = getSharedPreferences("conime_settings", MODE_PRIVATE)
            .getBoolean("voice_input", false)
        refreshVoiceUi()
    }

    private fun refreshVoiceUi() {
        val granted = checkSelfPermission(Manifest.permission.RECORD_AUDIO) ==
            PackageManager.PERMISSION_GRANTED
        micStatus.text = when {
            !voiceEnabled -> getString(R.string.settings_mic_voice_off)
            granted -> getString(R.string.settings_mic_granted)
            else -> getString(R.string.settings_mic_denied)
        }
        micStatus.setTextColor(
            if (voiceEnabled && granted) color(R.color.settings_accent)
            else color(R.color.settings_subtext)
        )
        micButton.visibility =
            if (voiceEnabled && !granted) View.VISIBLE else View.GONE
        testField.hint = getString(
            if (voiceEnabled) R.string.settings_test_hint
            else R.string.settings_test_hint_voice_off
        )
    }

    private fun updateScriptButtons() {
        val current = ScriptMode.fromPref(
            getSharedPreferences("conime_settings", MODE_PRIVATE).getString("script", "tc")
        )
        scriptButtons.forEach { (mode, button) ->
            styleScriptButton(button, mode == current)
        }
    }

    private fun styleScriptButton(button: TextView, selected: Boolean) {
        if (selected) {
            button.background = rounded(color(R.color.settings_accent), 10f)
            button.setTextColor(onColor(color(R.color.settings_accent)))
            button.typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        } else {
            button.background = rounded(Color.TRANSPARENT, 10f)
            button.setTextColor(color(R.color.settings_subtext))
            button.typeface = Typeface.create("sans-serif", Typeface.NORMAL)
        }
    }

    private fun scriptButton(label: String, mode: ScriptMode): TextView =
        TextView(this).apply {
            text = label
            gravity = Gravity.CENTER
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            isClickable = true
            isFocusable = true
            setOnClickListener {
                getSharedPreferences("conime_settings", MODE_PRIVATE).edit()
                    .putString("script", mode.prefValue).apply()
                updateScriptButtons()
                Toast.makeText(
                    this@SettingsActivity,
                    getString(R.string.settings_script_applied, label),
                    Toast.LENGTH_SHORT
                ).show()
            }
        }

    private fun styledSwitch(
        label: String,
        checked: Boolean,
        onChange: (Boolean) -> Unit
    ): Switch = Switch(this).apply {
        text = label
        setTextColor(color(R.color.settings_text))
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
        isChecked = checked
        setPadding(0, dp(10), 0, dp(2))
        thumbTintList = ColorStateList(
            arrayOf(intArrayOf(android.R.attr.state_checked), intArrayOf()),
            intArrayOf(color(R.color.settings_accent), color(R.color.settings_subtext))
        )
        trackTintList = ColorStateList(
            arrayOf(intArrayOf(android.R.attr.state_checked), intArrayOf()),
            intArrayOf(
                blend(Color.WHITE, color(R.color.settings_accent), 0.32f),
                color(R.color.divider)
            )
        )
        setOnCheckedChangeListener { _, value -> onChange(value) }
    }

    private fun card(title: String, description: String): LinearLayout {
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = rounded(color(R.color.settings_card), 18f)
            setPadding(dp(18), dp(16), dp(18), dp(16))
            elevation = dp(1).toFloat()
        }
        card.addView(TextView(this).apply {
            text = title
            setTextColor(color(R.color.settings_text))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
            typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        })
        card.addView(TextView(this).apply {
            text = description
            setTextColor(color(R.color.settings_subtext))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12.5f)
            setPadding(0, dp(4), 0, 0)
            setLineSpacing(0f, 1.15f)
        })
        return card
    }

    private fun actionButton(label: String, action: () -> Unit): TextView =
        TextView(this).apply {
            text = label
            gravity = Gravity.CENTER
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
            setTextColor(color(R.color.settings_accent))
            setPadding(dp(14), dp(11), dp(14), dp(11))
            background = stateBackground(
                color(R.color.settings_accent_soft),
                blend(color(R.color.settings_accent_soft), color(R.color.settings_accent), 0.14f),
                12f
            )
            isClickable = true
            isFocusable = true
            setOnClickListener { action() }
        }

    private fun confirmVoiceReset() {
        AlertDialog.Builder(this)
            .setTitle(R.string.settings_voice_reset_confirm_title)
            .setMessage(R.string.settings_voice_reset_confirm_message)
            .setPositiveButton(R.string.settings_voice_reset_confirm_ok) { _, _ -> resetVoiceLearner() }
            .setNegativeButton(R.string.cancel, null)
            .show()
    }

    private fun resetVoiceLearner() {
        // Load the learner if needed so the in-memory copy is cleared too.
        NativeCore.ensure(applicationContext)
        NativeCore.clearVoiceLearner()
        val file = File(filesDir, "user_hotwords.bin")
        val removed = runCatching {
            when {
                file.exists() -> file.delete()
                else -> true
            }
        }.getOrDefault(false)
        val ok = removed && !file.exists()
        Toast.makeText(
            this,
            getString(if (ok) R.string.settings_voice_reset_done else R.string.settings_voice_reset_failed),
            Toast.LENGTH_SHORT
        ).show()
    }

    private fun openImeSettings() {
        try {
            startActivity(Intent(Settings.ACTION_INPUT_METHOD_SETTINGS))
        } catch (_: Exception) {
            runCatching { startActivity(Intent(Settings.ACTION_SETTINGS)) }
        }
    }

    private fun showImePicker() {
        val imm = getSystemService(INPUT_METHOD_SERVICE) as? InputMethodManager ?: return
        imm.showInputMethodPicker()
    }

    private fun requestMic() {
        val granted = checkSelfPermission(Manifest.permission.RECORD_AUDIO) ==
            PackageManager.PERMISSION_GRANTED
        if (granted) return
        val asked = getSharedPreferences("conime_settings", MODE_PRIVATE)
            .getBoolean("mic_requested", false)
        val rationale = Build.VERSION.SDK_INT < 23 ||
            shouldShowRequestPermissionRationale(Manifest.permission.RECORD_AUDIO)
        if (asked && !rationale) {
            AlertDialog.Builder(this)
                .setTitle(R.string.mic_permission_title)
                .setMessage(R.string.mic_permission_settings_hint)
                .setPositiveButton(R.string.open_settings) { _, _ -> openAppSettings() }
                .setNegativeButton(R.string.cancel, null)
                .show()
            return
        }
        getSharedPreferences("conime_settings", MODE_PRIVATE).edit()
            .putBoolean("mic_requested", true).apply()
        requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), REQUEST_MIC)
    }

    private fun openAppSettings() {
        try {
            startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS).apply {
                data = Uri.fromParts("package", packageName, null)
            })
        } catch (_: Exception) {
            // Ignore.
        }
    }

    private fun versionName(): String = try {
        packageManager.getPackageInfo(packageName, 0).versionName ?: "1.0"
    } catch (_: Exception) {
        "1.0"
    }

    private fun isNight(): Boolean =
        (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
            Configuration.UI_MODE_NIGHT_YES

    private fun onColor(background: Int): Int {
        val luminance = (0.299 * Color.red(background) + 0.587 * Color.green(background) +
            0.114 * Color.blue(background)) / 255.0
        return if (luminance > 0.62) Color.BLACK else Color.WHITE
    }

    private fun blend(base: Int, overlay: Int, fraction: Float): Int {
        val inv = 1f - fraction
        return Color.rgb(
            (Color.red(base) * inv + Color.red(overlay) * fraction).roundToInt(),
            (Color.green(base) * inv + Color.green(overlay) * fraction).roundToInt(),
            (Color.blue(base) * inv + Color.blue(overlay) * fraction).roundToInt()
        )
    }

    private fun rounded(color: Int, radiusDp: Float): GradientDrawable =
        GradientDrawable().apply {
            setColor(color)
            cornerRadius = radiusDp * density
        }

    private fun roundedWithStroke(fill: Int, stroke: Int, radiusDp: Float): GradientDrawable =
        GradientDrawable().apply {
            setColor(fill)
            setStroke(dp(1f).toInt(), stroke)
            cornerRadius = radiusDp * density
        }

    private fun stateBackground(normal: Int, pressed: Int, radiusDp: Float): StateListDrawable =
        StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_pressed), rounded(pressed, radiusDp))
            addState(intArrayOf(), rounded(normal, radiusDp))
        }

    private fun marginParams(top: Int): LinearLayout.LayoutParams =
        LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { topMargin = dp(top.toFloat()) }

    private fun color(id: Int): Int = getColor(id)

    private fun dp(value: Float): Int = (value * density).roundToInt()
    private fun dp(value: Int): Int = (value * density).roundToInt()

    companion object {
        private const val REQUEST_MIC = 4202
    }
}
