package com.conime.ime.voice

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import com.conime.ime.R
import com.k2fsa.sherpa.onnx.EndpointConfig
import com.k2fsa.sherpa.onnx.EndpointRule
import com.k2fsa.sherpa.onnx.FeatureConfig
import com.k2fsa.sherpa.onnx.OfflineModelConfig
import com.k2fsa.sherpa.onnx.OfflineRecognizer
import com.k2fsa.sherpa.onnx.OfflineRecognizerConfig
import com.k2fsa.sherpa.onnx.OfflineSenseVoiceModelConfig
import com.k2fsa.sherpa.onnx.OnlineModelConfig
import com.k2fsa.sherpa.onnx.OnlineRecognizer
import com.k2fsa.sherpa.onnx.OnlineRecognizerConfig
import com.k2fsa.sherpa.onnx.OnlineStream
import com.k2fsa.sherpa.onnx.OnlineTransducerModelConfig
import kotlin.math.log10
import kotlin.math.max
import kotlin.math.sqrt

/**
 * Fully offline dictation built on sherpa-onnx.
 *
 * A small streaming zipformer produces live partial text that the IME shows as
 * a composing region. Every detected pause (and the final release) hands the
 * buffered audio to the SenseVoice model, which re-recognises the whole
 * utterance with punctuation and replaces the composing text. Both models are
 * loaded straight from assets; nothing ever leaves the device.
 */
class LocalSpeechRecognizer(private val context: Context) {

    interface Callback {
        fun onLevel(level: Float)
        fun onPartial(text: String)
        fun onSegmentFinal(text: String)
        fun onFinal(text: String)
        fun onError(message: String)
    }

    private val main = Handler(Looper.getMainLooper())
    private val s2t = VoiceS2T(context)

    @Volatile
    private var online: OnlineRecognizer? = null
    @Volatile
    private var offline: OfflineRecognizer? = null
    @Volatile
    private var initFailed = false
    @Volatile
    private var preparing = false
    private val initLock = Any()

    @Volatile
    private var cancelled = false
    @Volatile
    private var stopRequested = false
    @Volatile
    private var running = false
    private var worker: Thread? = null
    @Volatile
    private var record: AudioRecord? = null
    @Volatile
    private var stream: OnlineStream? = null

    /** Start loading both models in the background so the first hold is quick. */
    fun prepare() {
        if (initFailed || preparing) return
        if (online != null && offline != null) return
        preparing = true
        Thread({
            ensureOnline()
            ensureOffline()
            preparing = false
        }, "conime-asr-init").apply {
            isDaemon = true
            start()
        }
    }

    @Synchronized
    fun start(languageTag: String, traditionalScript: Boolean, callback: Callback): Boolean {
        if (running) return false
        if (context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            callback.onError(context.getString(R.string.voice_permission_needed))
            return false
        }

        // A cancelled session may still be draining its last audio frame.
        val previous = worker
        if (previous != null && previous.isAlive) {
            previous.join(400L)
        }
        if (previous != null && previous.isAlive) {
            callback.onError(context.getString(R.string.voice_busy))
            return false
        }

        running = true
        cancelled = false
        stopRequested = false
        worker = Thread({ runSession(languageTag, traditionalScript, callback) }, "conime-asr").apply {
            isDaemon = true
            start()
        }
        return true
    }

    /** Ask the worker to finish and deliver the final transcript. */
    fun stop() {
        Log.i(TAG, "stop requested")
        stopRequested = true
    }

    /** Abort without delivering any transcript. */
    fun cancel() {
        cancelled = true
        stopRequested = true
        try {
            record?.stop()
        } catch (_: Exception) {
            // Already stopped / never started.
        }
    }

    /** Drop both models to give the memory back while the keyboard is hidden. */
    fun release() {
        cancel()
        if (worker?.isAlive == true) return
        running = false
        synchronized(initLock) {
            try {
                online?.release()
            } catch (_: Throwable) {
                // Native release is best effort.
            }
            try {
                offline?.release()
            } catch (_: Throwable) {
                // Native release is best effort.
            }
            online = null
            offline = null
            initFailed = false
            preparing = false
        }
    }

    private fun ensureOnline(): OnlineRecognizer? {
        online?.let { return it }
        synchronized(initLock) {
            online?.let { return it }
            if (initFailed) return null
            return try {
                val config = OnlineRecognizerConfig().apply {
                    featConfig = FeatureConfig().apply {
                        sampleRate = SAMPLE_RATE
                        featureDim = 80
                    }
                    modelConfig = OnlineModelConfig().apply {
                        transducer = OnlineTransducerModelConfig().apply {
                            encoder = "$MODEL_DIR/encoder.int8.onnx"
                            decoder = "$MODEL_DIR/decoder.int8.onnx"
                            joiner = "$MODEL_DIR/joiner.int8.onnx"
                        }
                        tokens = "$MODEL_DIR/tokens.txt"
                        numThreads = 2
                        debug = false
                        provider = "cpu"
                        modelType = "zipformer"
                    }
                    decodingMethod = "greedy_search"
                    enableEndpoint = true
                    endpointConfig = EndpointConfig().apply {
                        rule1 = EndpointRule(false, PAUSE_SECONDS, 0f)
                    }
                }
                OnlineRecognizer(context.assets, config).also {
                    online = it
                    Log.i(TAG, "streaming model ready")
                }
            } catch (t: Throwable) {
                initFailed = true
                Log.e(TAG, "Unable to load streaming ASR model", t)
                null
            }
        }
    }
    private fun ensureOffline(): OfflineRecognizer? {
        offline?.let { return it }
        synchronized(initLock) {
            offline?.let { return it }
            if (initFailed) return null
            return try {
                val config = OfflineRecognizerConfig().apply {
                    featConfig = FeatureConfig().apply {
                        sampleRate = SAMPLE_RATE
                        featureDim = 80
                    }
                    modelConfig = OfflineModelConfig().apply {
                        senseVoice = OfflineSenseVoiceModelConfig().apply {
                            model = "$SENSE_DIR/model.int8.onnx"
                            // Auto-detect, then VoiceText.languageAccepted()
                            // accepts Chinese, English and mixed speech.
                            language = "auto"
                            useInverseTextNormalization = true
                        }
                        tokens = "$SENSE_DIR/tokens.txt"
                        numThreads = 2
                        debug = false
                        provider = "cpu"
                        modelType = "sense_voice"
                    }
                }
                OfflineRecognizer(context.assets, config).also {
                    offline = it
                    Log.i(TAG, "SenseVoice model ready")
                }
            } catch (t: Throwable) {
                initFailed = true
                Log.e(TAG, "Unable to load SenseVoice model", t)
                null
            }
        }
    }

    private fun runSession(languageTag: String, traditionalScript: Boolean, callback: Callback) {
        // Keyboard language only selects punctuation style; content may mix
        // Chinese and English on either keyboard.
        val chinese = languageTag.startsWith("zh")
        val traditional = traditionalScript
        val engine = ensureOnline()
        if (engine == null) {
            running = false
            if (!cancelled) {
                main.post { callback.onError(context.getString(R.string.voice_local_failed)) }
            }
            return
        }
        if (cancelled || stopRequested) {
            running = false
            return
        }

        val onlineStream = try {
            engine.createStream()
        } catch (t: Throwable) {
            Log.e(TAG, "Unable to create ASR stream", t)
            running = false
            if (!cancelled) {
                main.post { callback.onError(context.getString(R.string.voice_error_generic)) }
            }
            return
        }
        stream = onlineStream

        val audio = try {
            createRecorder()
        } catch (t: Throwable) {
            Log.e(TAG, "Unable to open microphone", t)
            null
        }
        if (audio == null) {
            stream = null
            onlineStream.release()
            running = false
            if (!cancelled) {
                main.post { callback.onError(context.getString(R.string.voice_error_generic)) }
            }
            return
        }
        record = audio

        val pcm = ShortArray(FRAME_SAMPLES)
        val samples = FloatArray(FRAME_SAMPLES)
        val segment = SampleBuffer(SAMPLE_RATE * 60)
        var lastText = ""
        var lastShown = ""
        var lastPartialAt = 0L
        var sampleCount = 0L
        var committed = false
        // End of the most recent frame that contained speech, relative to the
        // start of [segment]. Used to drop the trailing pause that triggered an
        // endpoint so the offline model never sees a second of silence.
        var lastVoiceAt = 0

        try {
            audio.startRecording()
            while (!stopRequested && !cancelled) {
                val read = audio.read(pcm, 0, pcm.size)
                if (read <= 0) {
                    if (read == AudioRecord.ERROR_INVALID_OPERATION ||
                        read == AudioRecord.ERROR_BAD_VALUE
                    ) {
                        break
                    }
                    continue
                }
                sampleCount += read

                var energy = 0.0
                for (i in 0 until read) {
                    val value = pcm[i].toInt()
                    samples[i] = value / 32768.0f
                    energy += value.toDouble() * value
                }
                val rms = sqrt(energy / read)
                val db = if (rms < 1.0) -90.0 else 20.0 * log10(rms / 32768.0)
                val level = ((db + 60.0) / 60.0).toFloat().coerceIn(0f, 1f)
                main.post { callback.onLevel(level) }
                val now = SystemClock.elapsedRealtime()

                segment.append(samples, read)
                if (db >= SPEECH_DB) lastVoiceAt = segment.size
                onlineStream.acceptWaveform(samples.copyOf(read), SAMPLE_RATE)
                while (engine.isReady(onlineStream)) engine.decode(onlineStream)

                if (now - lastPartialAt >= 180L) {
                    lastPartialAt = now
                    val text = engine.getResult(onlineStream).text.trim()
                    if (text.isNotEmpty() && text != lastText) {
                        lastText = text
                        val filtered = VoiceText.filter(text, chinese)
                        val shown = if (traditional) s2t.convert(filtered) else filtered
                        if (shown != lastShown) {
                            lastShown = shown
                            main.post { callback.onPartial(shown) }
                        }
                    }
                }

                if (engine.isEndpoint(onlineStream)) {
                    // Keep at most 200 ms after the last speech frame. The
                    // endpoint rule itself waits ~1.2 s, and feeding that
                    // silence to SenseVoice makes it invent words.
                    val speechEnd = if (lastVoiceAt > 0) {
                        minOf(segment.size, lastVoiceAt + SAMPLE_RATE / 5)
                    } else {
                        0
                    }
                    val audioSegment = segment.toArray(speechEnd)
                    segment.clear()
                    lastVoiceAt = 0
                    val refined = if (audioSegment.isNotEmpty()) {
                        refine(audioSegment)
                    } else {
                        null
                    }
                    val filteredLast = VoiceText.filter(lastText, chinese)
                    val accepted = refined == null ||
                        VoiceText.languageAccepted(refined.lang)
                    val text = when {
                        refined == null -> filteredLast
                        !accepted -> ""
                        else -> VoiceText.filter(refined.text, chinese)
                            .ifEmpty { filteredLast }
                    }
                    Log.i(
                        TAG,
                        "endpoint speech=${audioSegment.size / (SAMPLE_RATE / 1000)}ms " +
                            "lang=${refined?.lang ?: "-"} accepted=$accepted " +
                            "refined=${refined?.text?.length ?: -1} " +
                            "streaming=${lastText.length} -> ${text.length}"
                    )
                    val hadShown = lastShown.isNotEmpty()
                    lastText = ""
                    lastShown = ""
                    lastPartialAt = 0L
                    engine.reset(onlineStream)
                    if (text.isNotEmpty()) {
                        committed = true
                        val shown = if (traditional) s2t.convert(text) else text
                        main.post { callback.onSegmentFinal(shown) }
                    } else if (hadShown) {
                        // The final language check rejected the live text.
                        main.post { callback.onPartial("") }
                    }
                }
            }

            onlineStream.inputFinished()
            while (engine.isReady(onlineStream)) engine.decode(onlineStream)
            var text = VoiceText.filter(
                engine.getResult(onlineStream).text.trim(), chinese
            )
            var rejected = false
            val speechEnd = if (lastVoiceAt > 0) {
                minOf(segment.size, lastVoiceAt + SAMPLE_RATE / 5)
            } else {
                0
            }
            val remaining = segment.toArray(speechEnd)
            segment.clear()
            lastVoiceAt = 0
            val refined = if (remaining.isNotEmpty()) {
                refine(remaining)
            } else {
                null
            }
            if (refined != null) {
                if (!VoiceText.languageAccepted(refined.lang)) {
                    rejected = true
                    text = ""
                } else {
                    val filtered = VoiceText.filter(refined.text, chinese)
                    if (filtered.isNotEmpty()) text = filtered
                }
            }
            if (text.isEmpty() && !rejected) {
                text = VoiceText.filter(lastText, chinese)
            }
            Log.i(
                TAG,
                "final speech=${remaining.size / (SAMPLE_RATE / 1000)}ms " +
                    "lang=${refined?.lang ?: "-"} rejected=$rejected " +
                    "committed=$committed chars=${text.length}: $text"
            )
            if (traditional) text = s2t.convert(text)
            val finalText = text

            running = false
            val tooShort = sampleCount < SAMPLE_RATE / 4
            if (!cancelled) {
                main.post {
                    when {
                        tooShort && !committed ->
                            callback.onError(context.getString(R.string.voice_no_match))
                        finalText.isEmpty() && !committed ->
                            callback.onError(context.getString(R.string.voice_no_match))
                        else -> callback.onFinal(finalText)
                    }
                }
            }
        } catch (t: Throwable) {
            Log.e(TAG, "Local ASR session failed", t)
            running = false
            if (!cancelled) {
                main.post { callback.onError(context.getString(R.string.voice_error_generic)) }
            }
        } finally {
            record = null
            stream = null
            try {
                audio.release()
            } catch (_: Exception) {
                // Ignore.
            }
            try {
                onlineStream.release()
            } catch (_: Throwable) {
                // Ignore.
            }
        }
    }

    private class Refined(val text: String, val lang: String)

    /**
     * Run the multilingual model over one utterance. The caller applies the
     * language gate: zh/yue/en are accepted (mixed speech may be tagged either).
     */
    private fun refine(samples: FloatArray): Refined? {
        if (samples.size < SAMPLE_RATE / 3) return null
        val engine = ensureOffline() ?: return null
        val started = SystemClock.elapsedRealtime()
        return try {
            val stream = engine.createStream()
            try {
                stream.acceptWaveform(samples, SAMPLE_RATE)
                engine.decode(stream)
                val result = engine.getResult(stream)
                val text = result.text.trim()
                Log.i(
                    TAG,
                    "refine ${samples.size / (SAMPLE_RATE / 1000)}ms in " +
                        "${SystemClock.elapsedRealtime() - started}ms " +
                        "lang=${result.lang} -> ${text.length} chars: $text"
                )
                Refined(text, result.lang)
            } finally {
                stream.release()
            }
        } catch (t: Throwable) {
            Log.e(TAG, "SenseVoice refine failed", t)
            null
        }
    }

    private fun createRecorder(): AudioRecord? {
        val minBuffer = AudioRecord.getMinBufferSize(
            SAMPLE_RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT
        )
        // Keep a few seconds of headroom: the worker briefly stops reading while
        // the offline model re-recognises a finished sentence.
        val bufferBytes = max(minBuffer, SAMPLE_RATE * 2 * 3)
        val audio = AudioRecord(
            MediaRecorder.AudioSource.VOICE_RECOGNITION,
            SAMPLE_RATE,
            AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT,
            bufferBytes
        )
        if (audio.state != AudioRecord.STATE_INITIALIZED) {
            audio.release()
            return null
        }
        return audio
    }

    /** Small growable float buffer, avoids boxing on the audio path. */
    private class SampleBuffer(capacity: Int) {
        private var data = FloatArray(capacity.coerceAtLeast(1024))
        private var length = 0

        val size: Int
            get() = length

        fun append(source: FloatArray, count: Int) {
            if (length + count > data.size) {
                var next = data.size * 2
                while (next < length + count) next *= 2
                data = data.copyOf(next)
            }
            System.arraycopy(source, 0, data, length, count)
            length += count
        }

        fun clear() {
            length = 0
        }

        fun toArray(limit: Int = length): FloatArray =
            data.copyOf(limit.coerceIn(0, length))
    }

    companion object {
        private const val TAG = "ConimeAsr"
        private const val MODEL_DIR = "sherpa"
        private const val SENSE_DIR = "sherpa/sensevoice"
        private const val SAMPLE_RATE = 16000
        private const val FRAME_SAMPLES = 1600 // 100 ms
        private const val PAUSE_SECONDS = 1.2f
        private const val SPEECH_DB = -50.0
    }
}
