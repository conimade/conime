package com.conime.ime

import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.content.res.Configuration
import android.inputmethodservice.InputMethodService
import android.media.AudioManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.text.InputType
import android.util.Log
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodSubtype
import com.conime.ime.input.EnglishEngine
import com.conime.ime.input.NativeCore
import com.conime.ime.input.ZhuyinEngine
import com.conime.ime.keyboard.Key
import com.conime.ime.keyboard.KeyAction
import com.conime.ime.keyboard.KeyLayouts
import com.conime.ime.keyboard.KeyboardHost
import com.conime.ime.keyboard.LongPressAction
import com.conime.ime.keyboard.VoiceUiState
import com.conime.ime.voice.VoiceInputController
import com.conime.ime.voice.VoiceText

class ConimeImeService : InputMethodService(),
    KeyboardHost.Listener,
    VoiceInputController.Listener {

    private enum class Mode { ZHUYIN, ENGLISH, SYMBOLS, EMOJI }

    private lateinit var host: KeyboardHost
    private var voice: VoiceInputController? = null
    private val handler = Handler(Looper.getMainLooper())
    private val settingsPrefs by lazy {
        getSharedPreferences(KeyboardHost.PREFS, Context.MODE_PRIVATE)
    }
    private val settingsListener = SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
        when (key) {
            KeyboardHost.PREF_HEIGHT -> {
                if (::host.isInitialized) {
                    handler.post {
                        if (::host.isInitialized) host.applyMetrics()
                    }
                }
            }

            PREF_VOICE_INPUT -> handler.post {
                readVoicePreference()
                if (voiceEnabled) {
                    // Keep the models resident as soon as voice input is enabled;
                    // start microphone pre-roll only when the keyboard is visible.
                    val controller = ensureVoice()
                    if (isInputViewShown) controller.warmUp() else controller.preload()
                    if (::host.isInitialized) host.setHint(hintForMode())
                } else {
                    cancelVoiceSession()
                    voice?.destroy()
                    voice = null
                    if (::host.isInitialized) host.setHint(hintForMode())
                }
            }
        }
    }

    // One dictionary covers simplified and traditional characters; the script
    // mode filters displayed candidates and converts committed text.
    private val zhuyinEngineDelegate = lazy { ZhuyinEngine(this, "zhuyin.txt") }
    private val zhuyinEngine by zhuyinEngineDelegate
    private val englishDelegate = lazy { EnglishEngine(this) }
    private val english by englishDelegate

    private var mode = Mode.ZHUYIN
    private var returnMode = Mode.ZHUYIN
    private var scriptMode = ScriptMode.TRADITIONAL
    private var enterIcon = R.drawable.ic_enter

    private var shift = false
    private var capsLock = false

    private var zhuyinBuffer = ""
    private var englishWord = ""
    private var candidates: List<String> = emptyList()
    private var emojiPage = 0
    private var symbolCategory = 0
    private var symbolPage = 0
    private var lastInputType = InputType.TYPE_CLASS_TEXT
    private var privateField = false

    private var voiceEnabled = false
    private var voiceBusy = false
    private var voiceListening = false
    private var voiceStartTime = 0L
    private var voiceLevel = 0f
    private var voicePartial = ""
    private var voiceStreamHint = ""
    private var voiceComposing = false
    private var voiceComposingSegmentId = -1
    private var voiceLastCommittedSegmentId = -1
    private var voiceCommittedChars = 0

    private val ic: InputConnection?
        get() = currentInputConnection

    override fun onCreate() {
        super.onCreate()
        // The speech model is only created when the user enables voice input;
        // the default keyboard costs no ASR memory or CPU. Once enabled, it is
        // preloaded immediately and stays resident while the IME lives.
        readScript()
        settingsPrefs.registerOnSharedPreferenceChangeListener(settingsListener)
        if (voiceEnabled) ensureVoice().preload()
    }

    override fun onCreateInputView(): View {
        host = KeyboardHost(this, this)
        host.visibleGlyphFilter = { items, start, end ->
            if (mode == Mode.ZHUYIN) zhuyinEngine.filterGlyphs(items, start, end) else null
        }
        host.onCandidatesFiltered = { updated ->
            if (mode == Mode.ZHUYIN) candidates = updated
        }
        updateKeyboard()
        refreshCandidateBar()
        return host
    }

    override fun onStartInput(attribute: EditorInfo?, restarting: Boolean) {
        super.onStartInput(attribute, restarting)
        readScript()
        enterIcon = resolveEnterIcon(attribute)
        resetComposingState()
        if (::host.isInitialized) {
            updateKeyboard()
            refreshCandidateBar()
        }
    }

    override fun onStartInputView(info: EditorInfo?, restarting: Boolean) {
        super.onStartInputView(info, restarting)
        if (!::host.isInitialized) return
        if (voiceEnabled) ensureVoice().warmUp()
        readScript()
        enterIcon = resolveEnterIcon(info)
        resetComposingState()
        lastInputType = info?.inputType ?: InputType.TYPE_CLASS_TEXT
        applyModeForInputType(lastInputType)
        host.applyTheme()
        host.applyMetrics()
        updateKeyboard()
        refreshCandidateBar()
    }

    override fun onFinishInputView(finishingInput: Boolean) {
        Log.i(VOICE_LOG, "onFinishInputView finishing=$finishingInput")
        cancelVoiceSession("onFinishInputView")
        voice?.stopPreRoll()
        NativeCore.flushVoiceLearner()
        NativeCore.saveVoiceLearnerAsync()
        flushLearningAsync()
        resetComposingState()
        super.onFinishInputView(finishingInput)
    }

    override fun onFinishInput() {
        Log.i(VOICE_LOG, "onFinishInput")
        cancelVoiceSession("onFinishInput")
        voice?.stopPreRoll()
        resetComposingState()
        super.onFinishInput()
    }

    override fun onWindowHidden() {
        Log.i(VOICE_LOG, "onWindowHidden")
        cancelVoiceSession("onWindowHidden")
        voice?.stopPreRoll()
        super.onWindowHidden()
    }

    override fun onDestroy() {
        settingsPrefs.unregisterOnSharedPreferenceChangeListener(settingsListener)
        handler.removeCallbacksAndMessages(null)
        if (zhuyinEngineDelegate.isInitialized()) zhuyinEngine.flushAndShutdown()
        if (englishDelegate.isInitialized()) english.flushAndShutdown()
        voice?.destroy()
        voice = null
        NativeCore.destroy()
        super.onDestroy()
    }

    /** Flush debounced learning state without instantiating unused engines. */
    private fun flushLearningAsync() {
        if (zhuyinEngineDelegate.isInitialized()) zhuyinEngine.flushAsync()
        if (englishDelegate.isInitialized()) english.flushAsync()
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        if (!::host.isInitialized) return
        host.applyTheme()
        host.applyMetrics()
        updateKeyboard()
        refreshCandidateBar()
    }

    override fun onCurrentInputMethodSubtypeChanged(newSubtype: InputMethodSubtype) {
        super.onCurrentInputMethodSubtypeChanged(newSubtype)
        val locale = if (Build.VERSION.SDK_INT >= 24) newSubtype.locale else null
        val next = when {
            locale == null -> return
            locale.startsWith("en") -> Mode.ENGLISH
            locale.startsWith("zh") -> Mode.ZHUYIN
            else -> return
        }
        if (next == mode) return
        if (mode == Mode.SYMBOLS || mode == Mode.EMOJI) return
        finalizePendingInput()
        mode = next
        returnMode = next
        shift = false
        capsLock = false
        if (::host.isInitialized) {
            updateKeyboard()
            refreshCandidateBar()
        }
    }

    override fun onEvaluateFullscreenMode(): Boolean = false

    /** Route hardware/Bluetooth keys through the same composing logic as the on-screen keys. */
    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        when (keyCode) {
            KeyEvent.KEYCODE_DEL -> {
                if (!voiceBusy) handleBackspace()
                return true
            }

            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> return true
            KeyEvent.KEYCODE_SPACE -> return true
        }
        return super.onKeyDown(keyCode, event)
    }

    override fun onKeyUp(keyCode: Int, event: KeyEvent): Boolean {
        when (keyCode) {
            KeyEvent.KEYCODE_DEL -> return true
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> {
                if (!voiceBusy) handleEnter()
                return true
            }

            KeyEvent.KEYCODE_SPACE -> {
                if (!voiceBusy) handleSpace()
                return true
            }
        }
        return super.onKeyUp(keyCode, event)
    }

    // ------------------------------------------------------------------ input

    override fun onKey(key: Key) {
        if (voiceBusy || key.action == KeyAction.NONE) return
        playClick()
        when (key.action) {
            KeyAction.INSERT -> when (mode) {
                Mode.ZHUYIN -> handleZhuyinSymbol(key.text)
                Mode.ENGLISH -> handleEnglishLetter(key.text)
                else -> commitDirect(key.text)
            }

            KeyAction.SPACE -> handleSpace()
            KeyAction.BACKSPACE -> handleBackspace()
            KeyAction.ENTER -> handleEnter()
            KeyAction.SHIFT -> toggleShift()
            KeyAction.SYMBOLS -> switchMode(Mode.SYMBOLS)
            KeyAction.SYMBOL_CATEGORY -> {
                if (mode == Mode.SYMBOLS) {
                    val index = key.text.toIntOrNull() ?: return
                    if (index != symbolCategory &&
                        index in 0 until KeyLayouts.SYMBOL_CATEGORY_COUNT
                    ) {
                        symbolCategory = index
                        symbolPage = 0
                        updateKeyboard()
                        refreshCandidateBar()
                        host.flashPageIndicator()
                    }
                }
            }
            KeyAction.LETTERS -> switchMode(returnMode)
            KeyAction.EMOJI -> switchMode(Mode.EMOJI)
            KeyAction.LANGUAGE -> toggleLanguage()
            KeyAction.PAGE_PREV -> {
                if (mode == Mode.SYMBOLS) {
                    changeSymbolPage(-1)
                    host.flashPageIndicator()
                } else {
                    emojiPage =
                        (emojiPage - 1 + KeyLayouts.EMOJI_PAGE_COUNT) % KeyLayouts.EMOJI_PAGE_COUNT
                    updateKeyboard()
                    host.flashPageIndicator()
                }
            }
            KeyAction.PAGE_NEXT -> {
                if (mode == Mode.SYMBOLS) {
                    changeSymbolPage(1)
                    host.flashPageIndicator()
                } else {
                    emojiPage = (emojiPage + 1) % KeyLayouts.EMOJI_PAGE_COUNT
                    updateKeyboard()
                    host.flashPageIndicator()
                }
            }
            KeyAction.NONE -> Unit
        }
    }

    override fun onLongPress(key: Key) {
        if (voiceBusy) return
        when (key.longPress) {
            LongPressAction.VOICE -> beginVoice()
            LongPressAction.ALT_INSERT -> {
                finalizePendingInput()
                commitDirect(key.longPressText)
            }
            LongPressAction.CAPS -> {
                capsLock = true
                shift = true
                scheduleLayoutUpdate()
            }
            LongPressAction.NONE -> Unit
        }
    }

    override fun onLongPressEnd(key: Key) {
        if (key.longPress == LongPressAction.VOICE) endVoice("voiceLongPressEnd")
    }

    override fun onCandidate(index: Int) {
        if (voiceBusy) return
        val text = candidates.getOrNull(index) ?: return
        when (mode) {
            Mode.ZHUYIN -> {
                val output = zhuyinEngine.toOutput(text)
                ic?.commitText(output, 1)
                if (VoiceText.shouldLearn(privateField)) zhuyinEngine.learn(zhuyinBuffer, text)
                recordManualCommit(output)
                zhuyinBuffer = ""
                refreshCandidateBar()
            }
            Mode.ENGLISH -> {
                val cased = english.matchCase(text, englishWord)
                ic?.commitText(cased, 1)
                if (VoiceText.shouldLearn(privateField)) english.learn(cased)
                recordManualCommit(cased)
                ic?.commitText(" ", 1)
                recordManualCommit(" ")
                englishWord = ""
                shift = false
                scheduleLayoutUpdate()
            }
            else -> Unit
        }
    }

    override fun onModeChipTap() {
        if (voiceBusy) return
        when (mode) {
            Mode.ZHUYIN -> switchMode(Mode.ENGLISH)
            Mode.ENGLISH -> switchMode(Mode.ZHUYIN)
            Mode.SYMBOLS, Mode.EMOJI -> switchMode(returnMode)
        }
    }

    override fun onPageSwipe(delta: Int) {
        if (voiceBusy) return
        when (mode) {
            Mode.SYMBOLS -> changeSymbolPage(delta)
            Mode.EMOJI -> {
                emojiPage =
                    (emojiPage + delta + KeyLayouts.EMOJI_PAGE_COUNT) % KeyLayouts.EMOJI_PAGE_COUNT
                updateKeyboard()
            }
            else -> Unit
        }
    }

    override fun onVoiceHoldStart() {
        beginVoice()
    }

    override fun onVoiceHoldEnd() {
        endVoice("voiceHoldEnd")
    }

    // ---------------------------------------------------------------- zhuyin

    private fun handleZhuyinSymbol(symbol: String) {
        if (symbol.isEmpty()) return
        val buffer = zhuyinBuffer
        val isTone = KeyLayouts.isTone(symbol)

        if (buffer.isEmpty()) {
            if (isTone) return
            setZhuyinBuffer(symbol)
            return
        }

        val lastIsTone = KeyLayouts.isTone(buffer.last().toString())
        if (lastIsTone) {
            if (isTone) {
                setZhuyinBuffer(buffer.dropLast(1) + symbol)
                return
            }
            finalizeZhuyinSyllable()
            setZhuyinBuffer(symbol)
            return
        }

        if (isTone) {
            val next = buffer + symbol
            if (zhuyinEngine.candidates(next).isNotEmpty()) setZhuyinBuffer(next)
            return
        }

        if (KeyLayouts.isInitial(symbol)) {
            finalizeZhuyinSyllable()
            setZhuyinBuffer(symbol)
            return
        }

        val next = buffer + symbol
        if (zhuyinEngine.isPrefix(next)) {
            setZhuyinBuffer(next)
        } else {
            finalizeZhuyinSyllable()
            if (zhuyinEngine.isPrefix(symbol)) setZhuyinBuffer(symbol)
        }
    }

    private fun setZhuyinBuffer(buffer: String) {
        zhuyinBuffer = buffer
        if (buffer.isEmpty()) {
            ic?.finishComposingText()
        } else {
            ic?.setComposingText(buffer, 1)
        }
        refreshCandidateBar()
    }

    private fun finalizeZhuyinSyllable() {
        if (zhuyinBuffer.isEmpty()) return
        val top = candidates.firstOrNull()
        if (top != null) {
            val output = zhuyinEngine.toOutput(top)
            ic?.commitText(output, 1)
            if (!privateField) zhuyinEngine.learn(zhuyinBuffer, top)
            recordManualCommit(output)
        } else {
            ic?.finishComposingText()
        }
        zhuyinBuffer = ""
        candidates = emptyList()
        refreshCandidateBar()
    }

    // --------------------------------------------------------------- english

    private fun handleEnglishLetter(letter: String) {
        englishWord += letter
        ic?.setComposingText(englishWord, 1)
        if (shift && !capsLock) {
            shift = false
            scheduleLayoutUpdate()
        }
        refreshCandidateBar()
    }

    private fun commitEnglishWord(appendSpace: Boolean = false, commitTyped: Boolean = true) {
        val word = englishWord
        if (word.isNotEmpty()) {
            if (commitTyped) {
                ic?.commitText(word, 1)
                if (VoiceText.shouldLearn(privateField)) english.learn(word)
                recordManualCommit(word)
            } else {
                ic?.finishComposingText()
            }
            englishWord = ""
        }
        if (appendSpace) {
            ic?.commitText(" ", 1)
            recordManualCommit(" ")
        }
        refreshCandidateBar()
    }

    private fun deleteOne() {
        val connection = ic ?: return
        val deleted = connection.deleteSurroundingTextInCodePoints(1, 0)
        if (!deleted) connection.deleteSurroundingText(1, 0)
    }

    private fun deleteCommittedOne() {
        deleteOne()
        if (!privateField) NativeCore.onBackspace()
    }

    private fun recordManualCommit(text: String) {
        if (!privateField && text.isNotEmpty()) NativeCore.onManualCommit(text)
    }

    private fun handleBackspace() {
        when (mode) {
            Mode.ZHUYIN -> {
                if (zhuyinBuffer.isNotEmpty()) {
                    val next = zhuyinBuffer.dropLast(1)
                    if (next.isEmpty()) {
                        zhuyinBuffer = ""
                        ic?.finishComposingText()
                    } else {
                        zhuyinBuffer = next
                        ic?.setComposingText(next, 1)
                    }
                    refreshCandidateBar()
                } else {
                    deleteCommittedOne()
                }
            }

            Mode.ENGLISH -> {
                if (englishWord.isNotEmpty()) {
                    val next = englishWord.dropLast(1)
                    englishWord = next
                    if (next.isEmpty()) ic?.finishComposingText() else ic?.setComposingText(next, 1)
                    refreshCandidateBar()
                } else {
                    deleteCommittedOne()
                }
            }

            else -> deleteCommittedOne()
        }
    }

    private fun handleSpace() {
        when (mode) {
            Mode.ZHUYIN -> {
                if (zhuyinBuffer.isNotEmpty()) {
                    finalizeZhuyinSyllable()
                } else {
                    ic?.commitText(" ", 1)
                    recordManualCommit(" ")
                }
            }

            Mode.ENGLISH -> {
                if (englishWord.isNotEmpty()) commitEnglishWord(appendSpace = true)
                else {
                    ic?.commitText(" ", 1)
                    recordManualCommit(" ")
                }
            }

            else -> {
                ic?.commitText(" ", 1)
                recordManualCommit(" ")
            }
        }
    }

    private fun handleEnter() {
        finalizePendingInput()
        recordManualCommit("\n")
        if (!sendDefaultEditorAction(true)) {
            ic?.sendKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER))
            ic?.sendKeyEvent(KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_ENTER))
        }
        shift = false
        capsLock = false
        scheduleLayoutUpdate()
    }

    private fun commitDirect(text: String) {
        if (text.isEmpty()) return
        ic?.commitText(text, 1)
        recordManualCommit(text)
        refreshCandidateBar()
    }

    private fun finalizePendingInput() {
        when (mode) {
            Mode.ZHUYIN -> if (zhuyinBuffer.isNotEmpty()) finalizeZhuyinSyllable()
            Mode.ENGLISH -> if (englishWord.isNotEmpty()) commitEnglishWord()
            else -> Unit
        }
    }

    // ------------------------------------------------------------------ modes

    private fun changeSymbolPage(delta: Int) {
        val pages = KeyLayouts.symbolPageCount(symbolCategory)
        if (pages <= 1) return
        val current = symbolPage.coerceIn(0, pages - 1)
        symbolPage = (current + delta + pages) % pages
        updateKeyboard()
        refreshCandidateBar()
    }

    private fun switchMode(next: Mode) {
        if (next == mode) return
        finalizePendingInput()
        if (mode == Mode.ZHUYIN || mode == Mode.ENGLISH) returnMode = mode
        if (next == Mode.SYMBOLS) {
            symbolCategory = 0
            symbolPage = 0
        }
        mode = next
        shift = false
        capsLock = false
        updateKeyboard()
        refreshCandidateBar()
    }

    private fun toggleLanguage() {
        when (mode) {
            Mode.ZHUYIN -> switchMode(Mode.ENGLISH)
            Mode.ENGLISH -> switchMode(Mode.ZHUYIN)
            else -> switchMode(returnMode)
        }
    }

    private fun toggleShift() {
        if (capsLock) {
            capsLock = false
            shift = false
        } else {
            shift = !shift
        }
        scheduleLayoutUpdate()
    }

    private fun scheduleLayoutUpdate() {
        handler.post {
            if (!::host.isInitialized) return@post
            updateKeyboard()
            refreshCandidateBar()
        }
    }

    private fun updateKeyboard() {
        if (!::host.isInitialized) return
        val layout = when (mode) {
            Mode.ZHUYIN -> KeyLayouts.zhuyin(enterIcon)
            Mode.ENGLISH -> KeyLayouts.english(shift, enterIcon)
            Mode.SYMBOLS -> KeyLayouts.symbols(
                enterIcon,
                if (returnMode == Mode.ZHUYIN) "，" else ",",
                symbolCategory,
                symbolPage
            )
            Mode.EMOJI -> KeyLayouts.emoji(emojiPage, enterIcon)
        }
        host.setLayout(layout, mode == Mode.SYMBOLS || mode == Mode.EMOJI)
        when (mode) {
            Mode.SYMBOLS -> host.setPageInfo(
                KeyLayouts.symbolCategoryLabel(symbolCategory),
                symbolPage,
                KeyLayouts.symbolPageCount(symbolCategory)
            )
            Mode.EMOJI -> host.setPageInfo(
                getString(R.string.emoji_page_label),
                emojiPage,
                KeyLayouts.EMOJI_PAGE_COUNT
            )
            else -> host.setPageInfo("", 0, 1)
        }
        host.setModeLabel(
            when (mode) {
                Mode.ZHUYIN -> "注音"
                Mode.ENGLISH -> "EN"
                Mode.SYMBOLS -> "123"
                Mode.EMOJI -> "☺"
            }
        )
        host.setHint(hintForMode())
    }

    private fun refreshCandidateBar() {
        if (!::host.isInitialized) return
        candidates = when (mode) {
            Mode.ZHUYIN -> zhuyinEngine.candidates(zhuyinBuffer)
            Mode.ENGLISH -> if (privateField) emptyList() else english.suggestions(englishWord)
            else -> emptyList()
        }
        val idle = when (mode) {
            Mode.ZHUYIN -> zhuyinBuffer.isEmpty()
            Mode.ENGLISH -> englishWord.isEmpty()
            else -> true
        }
        host.setHint(if (idle) hintForMode() else "")
        host.setCandidates(candidates)
    }

    private fun hintForMode(): String = when (mode) {
        Mode.ZHUYIN -> getString(
            if (voiceEnabled) R.string.hint_zhuyin else R.string.hint_zhuyin_no_voice
        )

        Mode.ENGLISH -> getString(
            if (voiceEnabled) R.string.hint_english else R.string.hint_english_no_voice
        )
        Mode.SYMBOLS -> {
            val category = symbolCategory.coerceIn(0, KeyLayouts.SYMBOL_CATEGORY_COUNT - 1)
            val pages = KeyLayouts.symbolPageCount(category)
            val page = symbolPage.coerceIn(0, pages - 1)
            getString(
                if (pages > 1) R.string.symbol_page_hint else R.string.symbol_page_hint_single,
                KeyLayouts.symbolCategoryLabel(category),
                page + 1,
                pages
            )
        }
        else -> ""
    }

    private fun resetComposingState() {
        zhuyinBuffer = ""
        englishWord = ""
        candidates = emptyList()
        shift = false
        capsLock = false
    }

    private fun readScript() {
        val prefs = getSharedPreferences("conime_settings", Context.MODE_PRIVATE)
        scriptMode = ScriptMode.fromPref(prefs.getString("script", "tc"))
        zhuyinEngine.setScriptMode(scriptMode)
        val learn = prefs.getBoolean("zhuyin_learning", true)
        zhuyinEngine.setLearningEnabled(learn)
        readVoicePreference()
    }

    private fun readVoicePreference() {
        voiceEnabled = getSharedPreferences("conime_settings", Context.MODE_PRIVATE)
            .getBoolean(PREF_VOICE_INPUT, false)
    }

    /** Create the speech controller on first use so a silent keyboard stays light. */
    private fun ensureVoice(): VoiceInputController =
        voice ?: VoiceInputController(this, this).also { voice = it }

    /** Pick a sensible starting layout for the field that was just focused. */
    private fun applyModeForInputType(inputType: Int) {
        val klass = inputType and InputType.TYPE_MASK_CLASS
        val variation = inputType and InputType.TYPE_MASK_VARIATION
        privateField = klass == InputType.TYPE_CLASS_TEXT && variation in setOf(
            InputType.TYPE_TEXT_VARIATION_PASSWORD,
            InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD,
            InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD
        )
        val next = when (klass) {
            InputType.TYPE_CLASS_NUMBER,
            InputType.TYPE_CLASS_PHONE,
            InputType.TYPE_CLASS_DATETIME -> Mode.SYMBOLS

            InputType.TYPE_CLASS_TEXT -> when (variation) {
                InputType.TYPE_TEXT_VARIATION_URI,
                InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
                InputType.TYPE_TEXT_VARIATION_WEB_EMAIL_ADDRESS,
                InputType.TYPE_TEXT_VARIATION_PASSWORD,
                InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD,
                InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD,
                InputType.TYPE_TEXT_VARIATION_FILTER -> Mode.ENGLISH

                else -> if (mode == Mode.ENGLISH) Mode.ENGLISH else Mode.ZHUYIN
            }

            else -> return
        }
        mode = next
        if (next == Mode.SYMBOLS) {
            symbolCategory = 0
            symbolPage = 0
        }
        returnMode = if (next == Mode.SYMBOLS || next == Mode.EMOJI) Mode.ENGLISH else next
    }

    private fun resolveEnterIcon(info: EditorInfo?): Int {
        val action = (info?.imeOptions ?: 0) and EditorInfo.IME_MASK_ACTION
        return when (action) {
            EditorInfo.IME_ACTION_SEARCH -> R.drawable.ic_search
            EditorInfo.IME_ACTION_SEND -> R.drawable.ic_send
            EditorInfo.IME_ACTION_DONE -> R.drawable.ic_check
            else -> R.drawable.ic_enter
        }
    }

    private fun playClick() {
        try {
            val enabled = Settings.System.getInt(
                contentResolver, Settings.System.SOUND_EFFECTS_ENABLED, 0
            ) == 1
            if (!enabled) return
            val audio = getSystemService(Context.AUDIO_SERVICE) as? AudioManager ?: return
            audio.playSoundEffect(AudioManager.FX_KEYPRESS_STANDARD, 0.6f)
        } catch (_: Exception) {
            // Never let a missing audio service break typing.
        }
    }

    // ------------------------------------------------------------------ voice

    private fun beginVoice() {
        if (voiceBusy) return
        if (!voiceEnabled) {
            showVoiceMessage(getString(R.string.voice_disabled))
            return
        }
        finalizePendingInput()
        clearVoiceComposing()
        val chinese = when (mode) {
            Mode.ZHUYIN -> true
            Mode.ENGLISH -> false
            else -> returnMode == Mode.ZHUYIN
        }
        val tag = VoiceInputController.languageTagFor(chinese, scriptMode.outputTraditional)
        Log.i(VOICE_LOG, "beginVoice tag=$tag")
        voiceBusy = true
        voiceListening = true
        voiceStartTime = SystemClock.elapsedRealtime()
        voiceLevel = 0f
        voicePartial = ""
        voiceStreamHint = ""
        voiceComposingSegmentId = -1
        voiceLastCommittedSegmentId = -1
        voiceCommittedChars = 0
        host.setVoiceState(VoiceUiState.Listening(0f, "", 0))
        if (!ensureVoice().start(tag, scriptMode.outputTraditional)) {
            voiceBusy = false
            voiceListening = false
        }
    }

    private fun endVoice(reason: String) {
        if (!voiceListening) return
        voiceListening = false
        val held = SystemClock.elapsedRealtime() - voiceStartTime
        Log.i(VOICE_LOG, "endVoice reason=$reason held=${held}ms")
        if (held < VOICE_MIN_HOLD_MS) {
            voice?.cancel()
            voiceBusy = false
            showVoiceMessage(getString(R.string.voice_too_short))
            return
        }
        voice?.stop()
    }

    private fun cancelVoiceSession(reason: String = "settingsOrDestroy") {
        Log.i(VOICE_LOG, "cancelVoiceSession reason=$reason busy=$voiceBusy listening=$voiceListening")
        if (!voiceBusy && !voiceListening) {
            clearVoiceComposing()
            if (::host.isInitialized) host.setVoiceState(VoiceUiState.Idle)
            return
        }
        voice?.cancel()
        voiceBusy = false
        voiceListening = false
        voicePartial = ""
        voiceStreamHint = ""
        voiceComposingSegmentId = -1
        voiceLastCommittedSegmentId = -1
        voiceCommittedChars = 0
        clearVoiceComposing()
        if (::host.isInitialized) host.setVoiceState(VoiceUiState.Idle)
    }

    /** Replace the live composing region with nothing (cancel / error). */
    private fun clearVoiceComposing() {
        voiceComposing = false
        voiceComposingSegmentId = -1
        try {
            ic?.setComposingText("", 1)
            ic?.finishComposingText()
        } catch (_: Exception) {
            // The field may have gone away while dictating.
        }
    }

    private fun commitVoiceText(text: String) {
        voiceComposing = false
        voiceComposingSegmentId = -1
        try {
            ic?.commitText(text, 1)
        } catch (_: Exception) {
            // The target field/connection may disappear while SenseVoice is
            // still finalizing a segment; never crash the IME over it.
        }
        if (mode == Mode.ENGLISH) {
            ic?.commitText(" ", 1)
            if (VoiceText.shouldLearn(privateField)) {
                text.split(Regex("\\s+")).forEach { english.learn(it) }
            }
        }
    }

    private fun showVoiceMessage(message: String) {
        if (!::host.isInitialized) return
        host.setVoiceState(VoiceUiState.Message(message))
        handler.postDelayed({
            if (!voiceBusy && !voiceListening && ::host.isInitialized) {
                host.setVoiceState(VoiceUiState.Idle)
            }
        }, 2600L)
    }

    override fun onListeningStarted() {
        voiceListening = true
    }

    private fun showVoiceListening() {
        if (voiceListening && ::host.isInitialized) {
            val hint = voiceStreamHint.ifBlank { voicePartial }
            host.setVoiceState(
                VoiceUiState.Listening(voiceLevel, hint, voiceCommittedChars)
            )
        }
    }

    override fun onLevel(level: Float) {
        voiceLevel = level
        showVoiceListening()
    }

    override fun onPartialResult(segmentId: Int, text: String) {
        // Never let a delayed frame from an older segment overwrite the new
        // segment's live composing region.
        if (voiceComposing && segmentId < voiceComposingSegmentId) return
        voicePartial = text
        if (text.isNotEmpty()) voiceStreamHint = text
        val target = ic
        if (target != null) {
            if (text.isNotEmpty()) {
                voiceComposing = true
                voiceComposingSegmentId = segmentId
                try {
                    target.setComposingText(text, 1)
                } catch (_: Exception) {
                    // The field may have gone away mid-sentence.
                }
            } else if (voiceComposing) {
                // The language gate rejected the live text; remove it instead
                // of leaving English/Japanese characters in the editor.
                voiceComposing = false
                voiceComposingSegmentId = -1
                try {
                    target.setComposingText("", 1)
                    target.finishComposingText()
                } catch (_: Exception) {
                    // Ignore.
                }
            }
        }
        showVoiceListening()
    }

    override fun onSegmentCommit(segmentId: Int, text: String) {
        if (segmentId <= voiceLastCommittedSegmentId) return
        voiceLastCommittedSegmentId = segmentId
        val trimmed = text.trim()
        // A newer segment's streaming preview may already be showing; it must
        // survive this older segment's commit and be restored afterwards.
        val keepNewerPreview = voiceComposing &&
            voiceComposingSegmentId > segmentId && voicePartial.isNotBlank()
        val previewId = voiceComposingSegmentId
        val previewText = voicePartial
        voicePartial = ""
        if (trimmed.isEmpty()) {
            // VAD / language gate rejected this segment: clear its preview only.
            if (voiceComposing && voiceComposingSegmentId <= segmentId) {
                clearVoiceComposing()
            }
            if (keepNewerPreview) restoreVoicePreview(previewId, previewText)
            showVoiceListening()
            return
        }
        // Apply learned tone-tolerant corrections after cleanup/dedup and
        // before final output, then remember the committed text so a
        // backspace + manual retype can teach the next correction.
        val finalText = if (privateField) {
            trimmed
        } else {
            NativeCore.correctVoiceText(trimmed).trim().ifEmpty { trimmed }
        }
        // commitText replaces the current composing range with the finalized
        // text and leaves the cursor at its end; the local composing flag is
        // cleared so the next segment's partial starts a fresh range.
        commitVoiceText(finalText)
        if (VoiceText.shouldLearn(privateField)) NativeCore.onVoiceCommitted(finalText)
        voiceCommittedChars += finalText.codePointCount(0, finalText.length)
        if (keepNewerPreview) restoreVoicePreview(previewId, previewText)
        showVoiceListening()
    }

    private fun restoreVoicePreview(segmentId: Int, text: String) {
        if (text.isEmpty()) return
        voicePartial = text
        voiceComposing = true
        voiceComposingSegmentId = segmentId
        try {
            ic?.setComposingText(text, 1)
        } catch (_: Exception) {
            // Ignore.
        }
    }

    override fun onProcessing(partial: String) {
        if (::host.isInitialized) host.setVoiceState(VoiceUiState.Processing(partial))
    }

    override fun onFinalSessionComplete() {
        Log.i(VOICE_LOG, "onFinalSessionComplete committed=$voiceCommittedChars")
        voiceBusy = false
        voiceListening = false
        voicePartial = ""
        voiceStreamHint = ""
        clearVoiceComposing()
        voiceLastCommittedSegmentId = -1
        voiceCommittedChars = 0
        if (::host.isInitialized) host.setVoiceState(VoiceUiState.Idle)
        refreshCandidateBar()
    }

    override fun onError(message: String) {
        Log.i(VOICE_LOG, "onError message=$message")
        voiceBusy = false
        voiceListening = false
        clearVoiceComposing()
        showVoiceMessage(message)
    }

    override fun onPermissionRequired() {
        showVoiceMessage(getString(R.string.voice_permission_needed))
        launchPermissionActivity()
    }

    override fun onFinished() {
        Log.i(VOICE_LOG, "onFinished busy=$voiceBusy listening=$voiceListening")
        voiceBusy = false
        voiceListening = false
        if (::host.isInitialized) {
            when (host.voiceState) {
                is VoiceUiState.Listening, is VoiceUiState.Processing ->
                    host.setVoiceState(VoiceUiState.Idle)
                else -> Unit
            }
        }
    }

    private fun launchPermissionActivity() {
        try {
            startActivity(
                Intent(this, PermissionActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
            )
        } catch (_: Exception) {
            // Starting an activity is not always allowed from an IME; the
            // settings screen offers a manual permission button as a fallback.
        }
    }

    private companion object {
        const val PREF_VOICE_INPUT = "voice_input"
        const val VOICE_MIN_HOLD_MS = 250L
        const val VOICE_LOG = "ConimeVoiceDiag"
    }
}
