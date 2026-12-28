package com.conime.ime.voice

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.content.res.AssetManager
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.os.SystemClock
import android.util.Log
import com.conime.ime.BuildConfig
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
import com.k2fsa.sherpa.onnx.SileroVadModelConfig
import com.k2fsa.sherpa.onnx.Vad
import com.k2fsa.sherpa.onnx.VadModelConfig
import java.io.File
import java.io.FileOutputStream
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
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
 *
 * While the keyboard is visible and voice input is enabled the capture thread
 * also keeps the most recent 300 ms in a ring buffer. When a hold starts that
 * pre-roll is prepended to the stream so the first syllable is not clipped;
 * after release the capture thread keeps recording for another 300 ms so the
 * tail is not clipped either. Before final recognition Silero VAD extracts
 * only real speech segments, so pure background noise cannot hallucinate.
 */
class LocalSpeechRecognizer(private val context: Context) {

    interface Callback {
        fun onLevel(level: Float)

        /** Live streaming preview for one segment; stale ids must be ignored. */
        fun onPartialResult(segmentId: Int, text: String)

        /** Finalized (SenseVoice or degraded streaming) text for one segment. */
        fun onSegmentCommit(segmentId: Int, text: String)

        /** All queued segments were delivered and the session is fully drained. */
        fun onFinalSessionComplete()

        fun onError(message: String)
    }

    private val main = Handler(Looper.getMainLooper())
    private val s2t = VoiceS2T(context)

    @Volatile
    private var online: OnlineRecognizer? = null
    @Volatile
    private var offline: OfflineRecognizer? = null
    @Volatile
    private var vad: Vad? = null
    @Volatile
    private var liveVad: Vad? = null
    @Volatile
    private var initFailed = false
    @Volatile
    private var vadFailed = false
    @Volatile
    private var liveVadFailed = false
    @Volatile
    private var preparing = false
    @Volatile
    private var warmedUp = false
    @Volatile
    private var closed = false
    private var modelRootResolved = false
    private var modelRoot: File? = null
    private val initLock = Any()
    private val vadLock = Any()
    private val liveVadLock = Any()

    @Volatile
    private var running = false
    private var worker: Thread? = null
    @Volatile
    private var stream: OnlineStream? = null

    // Continuous capture / pre-roll state. Only held while the keyboard is
    // expanded and voice input is enabled, or while a hold-to-talk session is
    // active.
    private val captureLock = Any()
    private val preRoll = AudioRingBuffer(PREROLL_SAMPLES)
    @Volatile
    private var captureRunning = false
    @Volatile
    private var preRollWanted = false
    private var captureThread: Thread? = null
    @Volatile
    private var captureRecord: AudioRecord? = null
    private var activeSession: Session? = null
    @Volatile
    private var currentSession: Session? = null

    /** Start loading models in the background so the first hold is quick. */
    fun prepare() {
        if (closed || initFailed || preparing) return
        if (online != null && offline != null && (vad != null || vadFailed)) return
        preparing = true
        Thread({
            // Keep preload/warm-up responsive while staying below audio threads.
            Process.setThreadPriority(Process.THREAD_PRIORITY_FOREGROUND)
            synchronized(initLock) {
                if (!closed) {
                    ensureOnline()
                    ensureOffline()
                    ensureVad()
                    ensureLiveVad()
                    warmUpModelsLocked()
                }
            }
            preparing = false
        }, "conime-asr-init").apply {
            isDaemon = true
            start()
        }
    }

    /**
     * Begin maintaining the 300 ms pre-roll ring buffer. Called only while the
     * keyboard is shown and voice input is enabled.
     */
    fun startPreRoll() {
        if (context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            return
        }
        synchronized(captureLock) {
            preRollWanted = true
            if (captureRunning && captureThread?.isAlive == true) return
            if (!startCaptureLocked()) Log.w(TAG, "Unable to start pre-roll capture")
        }
    }

    /**
     * Keyboard hidden / voice disabled / destroyed: stop microphone capture
     * immediately and wipe the pre-roll history for privacy and battery life.
     */
    fun stopPreRoll() {
        val thread: Thread?
        val audio: AudioRecord?
        synchronized(captureLock) {
            preRollWanted = false
            cancelSessionLocked()
            captureRunning = false
            thread = captureThread
            audio = captureRecord
        }
        try {
            audio?.stop()
        } catch (_: Exception) {
            // Already stopped.
        }
        if (thread != null && thread !== Thread.currentThread()) {
            try {
                thread.join(CAPTURE_STOP_JOIN_MS)
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
            }
        }
        synchronized(captureLock) {
            preRoll.clear()
            if (captureThread?.isAlive != true) captureThread = null
        }
    }

    @Synchronized
    fun start(languageTag: String, traditionalScript: Boolean, callback: Callback): Boolean {
        if (closed || running) return false
        if (context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            callback.onError(context.getString(R.string.voice_permission_needed))
            return false
        }

        // A cancelled session may still be draining its last audio frame.
        val previous = worker
        if (previous != null && previous.isAlive) {
            try {
                previous.join(400L)
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
            }
        }
        if (previous != null && previous.isAlive) {
            callback.onError(context.getString(R.string.voice_busy))
            return false
        }

        val session = Session(SystemClock.elapsedRealtime())
        var started = false
        synchronized(captureLock) {
            val captureOk = if (captureRunning && captureThread?.isAlive == true) {
                true
            } else {
                startCaptureLocked()
            }
            if (captureOk) {
                // Atomic handoff: snapshot the entire pre-roll history first,
                // then route every following frame to this session.
                val pre = preRoll.snapshot()
                if (pre.isNotEmpty()) {
                    session.queue.offer(SessionEvent.Audio(pre, 0f, 0.0, true))
                }
                activeSession = session
                currentSession = session
                started = true
            }
        }
        if (!started) {
            callback.onError(context.getString(R.string.voice_error_generic))
            return false
        }

        running = true
        worker = Thread({ runSession(session, languageTag, traditionalScript, callback) }, "conime-asr").apply {
            isDaemon = true
            start()
        }
        return true
    }

    /** Ask the worker to finish after the 300 ms post-roll and deliver the transcript. */
    fun stop() {
        val session = synchronized(captureLock) { activeSession ?: currentSession }
        if (session == null) {
            Log.i(TAG, "stop requested with no active session")
            return
        }
        if (session.stopRequested) return
        session.heldMs = SystemClock.elapsedRealtime() - session.startedAt
        session.stopRequested = true
        Log.i(TAG, "stop requested held=${session.heldMs}ms")
    }

    /** Abort without delivering any transcript. Pre-roll capture keeps running. */
    fun cancel() {
        synchronized(captureLock) {
            cancelSessionLocked()
        }
    }

    /**
     * Drop models when voice input is disabled or the IME is destroyed.
     * Release runs off the main thread and waits for any worker still using
     * the models, so preload or an active recognition can never race with
     * native release() and tear down models in use.
     */
    fun release() {
        closed = true
        cancel()
        stopPreRoll()
        val dyingWorker = worker
        Thread({
            if (dyingWorker != null && dyingWorker.isAlive) {
                try {
                    dyingWorker.join()
                } catch (_: InterruptedException) {
                    Thread.currentThread().interrupt()
                }
            }
            releaseModelsNow()
        }, "conime-asr-release").apply {
            isDaemon = true
            start()
        }
    }

    private fun releaseModelsNow() {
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
            try {
                vad?.release()
            } catch (_: Throwable) {
                // Native release is best effort.
            }
            try {
                liveVad?.release()
            } catch (_: Throwable) {
                // Native release is best effort.
            }
            online = null
            offline = null
            vad = null
            liveVad = null
            initFailed = false
            vadFailed = false
            liveVadFailed = false
            preparing = false
            warmedUp = false
        }
    }

    private fun cancelSessionLocked(): Session? {
        val session = activeSession ?: currentSession ?: return null
        activeSession = null
        session.cancelRequested = true
        session.queue.offer(SessionEvent.Discarded)
        return session
    }

    private fun startCaptureLocked(): Boolean {
        if (captureRunning && captureThread?.isAlive == true) return true
        val audio = try {
            createRecorder()
        } catch (t: Throwable) {
            Log.e(TAG, "Unable to open microphone", t)
            null
        }
        if (audio == null) return false
        preRoll.clear()
        captureRunning = true
        captureRecord = audio
        val thread = Thread({ captureLoop(audio) }, "conime-asr-capture").apply {
            isDaemon = true
        }
        captureThread = thread
        try {
            thread.start()
        } catch (t: Throwable) {
            Log.e(TAG, "Unable to start capture thread", t)
            captureRunning = false
            captureThread = null
            captureRecord = null
            try {
                audio.release()
            } catch (_: Exception) {
                // Ignore.
            }
            return false
        }
        return true
    }

    private fun captureLoop(audio: AudioRecord) {
        val pcm = ShortArray(CAPTURE_CHUNK)
        try {
            audio.startRecording()
            if (audio.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
                throw IllegalStateException("AudioRecord failed to start")
            }
            while (captureRunning) {
                val read = audio.read(pcm, 0, pcm.size)
                if (read <= 0) {
                    if (read == AudioRecord.ERROR_INVALID_OPERATION ||
                        read == AudioRecord.ERROR_BAD_VALUE
                    ) {
                        break
                    }
                    continue
                }
                val samples = FloatArray(read)
                var energy = 0.0
                for (i in 0 until read) {
                    val value = pcm[i].toInt()
                    samples[i] = value / 32768.0f
                    energy += value.toDouble() * value
                }
                val rms = sqrt(energy / read)
                val db = if (rms < 1.0) -90.0 else 20.0 * log10(rms / 32768.0)
                val level = ((db + 60.0) / 60.0).toFloat().coerceIn(0f, 1f)
                deliverCapture(samples, level, db)
            }
        } catch (t: Throwable) {
            if (captureRunning) Log.e(TAG, "Audio capture failed", t)
        } finally {
            try {
                audio.stop()
            } catch (_: Exception) {
                // Ignore.
            }
            try {
                audio.release()
            } catch (_: Exception) {
                // Ignore.
            }
            synchronized(captureLock) {
                if (captureRecord === audio) captureRecord = null
                if (captureThread === Thread.currentThread()) {
                    captureThread = null
                    captureRunning = false
                    preRoll.clear()
                    val session = activeSession
                    if (session != null) {
                        activeSession = null
                        session.queue.offer(SessionEvent.Discarded)
                    }
                }
            }
        }
    }

    private fun deliverCapture(samples: FloatArray, level: Float, db: Double) {
        synchronized(captureLock) {
            preRoll.append(samples, samples.size)
            val session = activeSession ?: return
            if (session.cancelRequested) return
            if (!session.stopRequested) {
                session.queue.offer(SessionEvent.Audio(samples, level, db, false))
                return
            }
            if (!session.postRollStarted) {
                session.postRollStarted = true
                session.postRollSamples = 0
                if (session.heldMs < MIN_HOLD_MS) {
                    activeSession = null
                    session.queue.offer(SessionEvent.Discarded)
                    Log.i(TAG, "discarded short hold ${session.heldMs}ms")
                    return
                }
            }
            session.postRollSamples += samples.size
            session.queue.offer(SessionEvent.Audio(samples, level, db, false))
            if (session.postRollSamples >= POSTROLL_SAMPLES) {
                activeSession = null
                session.queue.offer(SessionEvent.Ended)
            }
        }
    }

    private fun modelBaseLocked(relative: String): String {
        if (!modelRootResolved) {
            modelRoot = try {
                ensureModelFiles(context)
            } catch (t: Throwable) {
                Log.e(TAG, "Unable to prepare local model files; using assets", t)
                null
            }
            modelRootResolved = true
        }
        val root = modelRoot
        return if (root != null) File(root, relative).absolutePath else relative
    }

    private fun modelAssetManagerLocked(): AssetManager? {
        // Resolve first so a file-backed mmap is preferred over AssetManager.
        modelBaseLocked(MODEL_DIR)
        return if (modelRoot == null) context.assets else null
    }

    private fun ensureReadyForSession(): OnlineRecognizer? = synchronized(initLock) {
        if (closed) return null
        val engine = ensureOnline() ?: return null
        if (!warmedUp) {
            ensureOffline()
            ensureVad()
            ensureLiveVad()
            warmUpModelsLocked()
        }
        engine
    }

    /** Silent forward pass allocates ONNX Runtime arenas before the first real press. */
    private fun warmUpModelsLocked() {
        if (warmedUp || closed) return
        val silence = FloatArray(SAMPLE_RATE / 2)
        try {
            online?.let { engine ->
                val sample = engine.createStream()
                try {
                    sample.acceptWaveform(silence, SAMPLE_RATE)
                    while (engine.isReady(sample)) engine.decode(sample)
                    engine.getResult(sample)
                } finally {
                    sample.release()
                }
            }
            offline?.let { engine ->
                val sample = engine.createStream()
                try {
                    sample.acceptWaveform(silence, SAMPLE_RATE)
                    engine.decode(sample)
                    engine.getResult(sample)
                } finally {
                    sample.release()
                }
            }
            vad?.let { engine ->
                synchronized(vadLock) {
                    engine.reset()
                    engine.clear()
                    // Silero VAD expects fixed windows; forward only complete
                    // 512-sample frames from the 0.5 s silence buffer.
                    var offset = 0
                    while (offset + VAD_WINDOW_SIZE <= silence.size) {
                        engine.acceptWaveform(silence.copyOfRange(offset, offset + VAD_WINDOW_SIZE))
                        offset += VAD_WINDOW_SIZE
                    }
                    engine.flush()
                    while (!engine.empty()) engine.pop()
                    engine.clear()
                    engine.reset()
                }
            }
            warmedUp = true
            Log.i(TAG, "speech models warmed up")
        } catch (t: Throwable) {
            Log.w(TAG, "Speech model warm-up failed", t)
        } finally {
            // Warm-up is an optimisation only; never retry it on every press.
            warmedUp = true
        }
    }

    private fun ensureOnline(): OnlineRecognizer? {
        online?.let { return it }
        synchronized(initLock) {
            online?.let { return it }
            if (closed || initFailed) return null
            return try {
                val base = modelBaseLocked(MODEL_DIR)
                val assetManager = modelAssetManagerLocked()
                val hotwords = try {
                    VoiceHotwords.refresh(context)
                } catch (t: Throwable) {
                    Log.w(TAG, "Unable to prepare hotword list", t)
                    null
                }
                val config = OnlineRecognizerConfig().apply {
                    featConfig = FeatureConfig().apply {
                        sampleRate = SAMPLE_RATE
                        featureDim = 80
                    }
                    modelConfig = OnlineModelConfig().apply {
                        transducer = OnlineTransducerModelConfig().apply {
                            encoder = "$base/encoder.int8.onnx"
                            decoder = "$base/decoder.int8.onnx"
                            joiner = "$base/joiner.int8.onnx"
                        }
                        tokens = "$base/tokens.txt"
                        numThreads = 2
                        debug = false
                        provider = "cpu"
                        modelType = "zipformer"
                        // sherpa-onnx calls exit(-1) while parsing hotwords when
                        // modeling_unit is empty (the Kotlin default), which
                        // kills the IME process on startup. Use character-level
                        // units so the native parser never aborts.
                        modelingUnit = "cjkchar"
                    }
                    // Contextual biasing requires modified_beam_search.
                    decodingMethod = "modified_beam_search"
                    maxActivePaths = 4
                    enableEndpoint = true
                    endpointConfig = EndpointConfig().apply {
                        rule1 = EndpointRule(false, PAUSE_SECONDS, 0f)
                    }
                    if (hotwords != null) {
                        hotwordsFile = hotwords.absolutePath
                        hotwordsScore = HOTWORDS_SCORE
                    }
                }
                OnlineRecognizer(assetManager, config).also {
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
            if (closed || initFailed) return null
            return try {
                val base = modelBaseLocked(SENSE_DIR)
                val assetManager = modelAssetManagerLocked()
                val config = OfflineRecognizerConfig().apply {
                    featConfig = FeatureConfig().apply {
                        sampleRate = SAMPLE_RATE
                        featureDim = 80
                    }
                    modelConfig = OfflineModelConfig().apply {
                        senseVoice = OfflineSenseVoiceModelConfig().apply {
                            model = "$base/model.int8.onnx"
                            // Auto-detect, then VoiceText.languageAccepted()
                            // accepts Chinese, English and mixed speech.
                            language = "auto"
                            useInverseTextNormalization = true
                        }
                        tokens = "$base/tokens.txt"
                        numThreads = 2
                        debug = false
                        provider = "cpu"
                        modelType = "sense_voice"
                    }
                }
                OfflineRecognizer(assetManager, config).also {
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

    private fun ensureVad(): Vad? {
        vad?.let { return it }
        synchronized(initLock) {
            vad?.let { return it }
            if (closed || vadFailed) return null
            return try {
                val base = modelBaseLocked(MODEL_DIR)
                val assetManager = modelAssetManagerLocked()
                val config = VadModelConfig().apply {
                    sileroVadModelConfig = SileroVadModelConfig().apply {
                        model = "$base/silero_vad.onnx"
                        threshold = 0.5f
                        minSilenceDuration = 0.5f
                        minSpeechDuration = 0.2f
                        windowSize = VAD_WINDOW_SIZE
                    }
                    sampleRate = SAMPLE_RATE
                    numThreads = 1
                    provider = "cpu"
                    debug = false
                }
                Vad(assetManager, config).also {
                    vad = it
                    Log.i(TAG, "Silero VAD ready")
                }
            } catch (t: Throwable) {
                vadFailed = true
                Log.e(TAG, "Unable to load Silero VAD model", t)
                null
            }
        }
    }

    /**
     * Dedicated Silero VAD instance used for live segmentation on the audio
     * loop. Kept separate from [vad] (which [extractSpeech] resets per chunk)
     * so the streaming state is never clobbered by offline refinement.
     */
    private fun ensureLiveVad(): Vad? {
        liveVad?.let { return it }
        synchronized(initLock) {
            liveVad?.let { return it }
            if (closed || liveVadFailed) return null
            return try {
                val base = modelBaseLocked(MODEL_DIR)
                val assetManager = modelAssetManagerLocked()
                val config = VadModelConfig().apply {
                    sileroVadModelConfig = SileroVadModelConfig().apply {
                        model = "$base/silero_vad.onnx"
                        threshold = 0.5f
                        // Per-window speech state only; the 700 ms pause rule is
                        // handled by AudioSegmenter, so no extra VAD hangover.
                        minSilenceDuration = 0f
                        minSpeechDuration = 0f
                        windowSize = VAD_WINDOW_SIZE
                    }
                    sampleRate = SAMPLE_RATE
                    numThreads = 1
                    provider = "cpu"
                    debug = false
                }
                Vad(assetManager, config).also {
                    liveVad = it
                    Log.i(TAG, "Live Silero VAD ready")
                }
            } catch (t: Throwable) {
                liveVadFailed = true
                Log.e(TAG, "Unable to load live Silero VAD model", t)
                null
            }
        }
    }

    private fun runSession(
        session: Session,
        languageTag: String,
        traditionalScript: Boolean,
        callback: Callback
    ) {
        // Keyboard language only selects punctuation style; content may mix
        // Chinese and English on either keyboard.
        val chinese = languageTag.startsWith("zh")
        val traditional = traditionalScript
        val engine = ensureReadyForSession()
        if (engine == null) {
            finishWorker(session)
            postIfActive(session) {
                callback.onError(context.getString(R.string.voice_local_failed))
            }
            return
        }
        if (session.cancelRequested) {
            finishWorker(session)
            return
        }

        var onlineStream = try {
            engine.createStream()
        } catch (t: Throwable) {
            Log.e(TAG, "Unable to create ASR stream", t)
            finishWorker(session)
            postIfActive(session) {
                callback.onError(context.getString(R.string.voice_error_generic))
            }
            return
        }
        stream = onlineStream

        // SenseVoice finalization runs on its own single serial worker so the
        // streaming preview / audio drain loop never blocks on offline ASR.
        val refineExecutor = Executors.newSingleThreadExecutor { runnable ->
            Thread(runnable, "conime-asr-refine").apply { isDaemon = true }
        }
        session.refineExecutor = refineExecutor
        val segmenter = AudioSegmenter()
        val liveVadEngine = ensureLiveVad()
        if (liveVadEngine != null) {
            synchronized(liveVadLock) {
                try {
                    liveVadEngine.reset()
                    liveVadEngine.clear()
                } catch (t: Throwable) {
                    Log.w(TAG, "Unable to reset live VAD", t)
                }
            }
        }
        val sequencer = CommitSequencer(session, callback)
        var lastText = ""
        var lastShown = ""
        var lastPartialAt = 0L
        var lastLevelAt = 0L
        var currentSegmentId = 0
        var discarded = false
        var sessionEnded = false

        fun enqueueSegment(
            chunk: AudioSegmenter.AudioChunk,
            fallbackRaw: String,
            segmentId: Int
        ) {
            if (session.cancelRequested) return
            val forced = chunk.isForcedCut
            val fallbackText = finalizeFallbackText(
                fallbackRaw, chinese, traditional, forced
            )
            // Backlog degradation: when two segments are already waiting for
            // SenseVoice, commit the live streaming text instead of queueing
            // more audio (prevents OOM / capture stalls on slow devices).
            if (session.pendingRefines.get() >= BACKLOG_DEGRADE_THRESHOLD) {
                Log.i(TAG, "refine backlog saturated; degrade segment=$segmentId")
                sequencer.complete(segmentId, fallbackText, forced)
                return
            }
            session.pendingRefines.incrementAndGet()
            try {
                refineExecutor.execute {
                    try {
                        if (session.cancelRequested) return@execute
                        val text = finalizeSegment(
                            chunk.pcm, fallbackRaw, chinese, traditional, forced
                        )
                        sequencer.complete(segmentId, text, forced)
                    } catch (t: Throwable) {
                        Log.e(TAG, "segment $segmentId sensevoice failed", t)
                        sequencer.complete(segmentId, fallbackText, forced)
                    } finally {
                        session.pendingRefines.decrementAndGet()
                    }
                }
            } catch (_: RejectedExecutionException) {
                session.pendingRefines.decrementAndGet()
                sequencer.complete(segmentId, fallbackText, forced)
            }
        }

        try {
            while (!sessionEnded) {
                val event = try {
                    session.queue.take()
                } catch (_: InterruptedException) {
                    Thread.currentThread().interrupt()
                    break
                }
                when (event) {
                    is SessionEvent.Audio -> {
                        if (session.cancelRequested) break
                        val samples = event.samples
                        if (samples.isEmpty()) continue
                        if (!event.preRoll) {
                            val now = SystemClock.elapsedRealtime()
                            if (now - lastLevelAt >= LEVEL_INTERVAL_MS) {
                                lastLevelAt = now
                                postIfActive(session) { callback.onLevel(event.level) }
                            }
                        }
                        // Channel A: live streaming preview.
                        onlineStream.acceptWaveform(samples, SAMPLE_RATE)
                        while (engine.isReady(onlineStream)) engine.decode(onlineStream)

                        val now = SystemClock.elapsedRealtime()
                        if (now - lastPartialAt >= 180L) {
                            lastPartialAt = now
                            val text = engine.getResult(onlineStream).text.trim()
                            if (text.isNotEmpty() && text != lastText) {
                                lastText = text
                                val filtered = VoiceText.filter(text, chinese)
                                val shown = if (traditional) s2t.convert(filtered) else filtered
                                if (shown != lastShown) {
                                    lastShown = shown
                                    val segmentId = currentSegmentId
                                    postIfActive(session) {
                                        callback.onPartialResult(segmentId, shown)
                                    }
                                }
                            }
                        }

                        // Channel B: VAD pause / 3 s sliding-window segmenter.
                        // Prefer real Silero VAD: a fixed energy threshold treats
                        // room noise as speech (no pauses, chopped garbage that
                        // SenseVoice cannot recognise) and drops weak trailing
                        // syllables. Energy is only a fallback when VAD is absent.
                        val probability = if (liveVadEngine != null) {
                            synchronized(liveVadLock) {
                                try {
                                    liveVadEngine.acceptWaveform(samples)
                                    if (liveVadEngine.isSpeechDetected()) 1f else 0f
                                } catch (t: Throwable) {
                                    Log.w(TAG, "Live VAD failed", t)
                                    0f
                                }
                            }
                        } else {
                            if (AudioSegmenter.frameRms(samples) >= SPEECH_RMS_THRESHOLD) {
                                1f
                            } else {
                                0f
                            }
                        }
                        val chunk = segmenter.pushFrame(samples, probability)
                        if (chunk != null) {
                            val fallback = lastText
                            val committedId = currentSegmentId
                            enqueueSegment(chunk, fallback, committedId)
                            currentSegmentId = committedId + 1
                            lastText = ""
                            lastShown = ""
                            lastPartialAt = 0L
                            // Reset the streaming preview with a fresh stream.
                            // Reusing the previous OnlineStream after reset()
                            // sometimes stops emitting partial text, which made
                            // the live preview vanish after the first segment in
                            // long-recording mode.
                            try {
                                val fresh = engine.createStream()
                                val old = onlineStream
                                onlineStream = fresh
                                stream = fresh
                                try {
                                    old.release()
                                } catch (_: Throwable) {
                                    // Ignore double-release style failures.
                                }
                            } catch (t: Throwable) {
                                Log.w(TAG, "Unable to create fresh streaming stream", t)
                                try {
                                    engine.reset(onlineStream)
                                } catch (t2: Throwable) {
                                    Log.w(TAG, "Unable to reset streaming state", t2)
                                }
                            }
                        }
                    }

                    SessionEvent.Ended -> sessionEnded = true
                    SessionEvent.Discarded -> {
                        discarded = true
                        sessionEnded = true
                    }
                }
            }

            if (session.cancelRequested) return
            if (discarded) {
                finishWorker(session)
                postIfActive(session) {
                    callback.onError(context.getString(R.string.voice_no_match))
                }
                return
            }

            // Flush the tail after release, then wait for the serial queue to
            // drain so the final segment is committed before SessionComplete.
            val tail = segmenter.flushSessionStop()
            if (tail != null) {
                enqueueSegment(tail, lastText, currentSegmentId)
            }
            // The final tail may still contain a trailing deduped chunk; the
            // sequencer flushes everything before onFinalSessionComplete.
            try {
                refineExecutor.execute {
                    try {
                        if (!session.cancelRequested) {
                            if (sequencer.hasCommitted()) {
                                postIfActive(session) { callback.onFinalSessionComplete() }
                            } else {
                                postIfActive(session) {
                                    callback.onError(context.getString(R.string.voice_no_match))
                                }
                            }
                        }
                    } finally {
                        session.finishLatch.countDown()
                    }
                }
            } catch (_: RejectedExecutionException) {
                session.finishLatch.countDown()
            }
            while (!session.finishLatch.await(100L, TimeUnit.MILLISECONDS)) {
                if (session.cancelRequested) break
            }
        } catch (t: Throwable) {
            Log.e(TAG, "Local ASR session failed", t)
            finishWorker(session)
            postIfActive(session) {
                callback.onError(context.getString(R.string.voice_error_generic))
            }
        } finally {
            try {
                refineExecutor.shutdownNow()
                refineExecutor.awaitTermination(15L, TimeUnit.SECONDS)
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
            }
            finishWorker(session)
            stream = null
            try {
                onlineStream.release()
            } catch (_: Throwable) {
                // Ignore.
            }
        }
    }

    /**
     * Commit segments strictly in segment-id order, even when a degraded
     * fallback finishes on the capture thread before an earlier SenseVoice
     * task completes on the serial worker.
     */
    private inner class CommitSequencer(
        private val session: Session,
        private val callback: Callback
    ) {
        private val lock = Any()
        private var nextId = 0
        private val ready = HashMap<Int, String>()
        private val readyForced = HashMap<Int, Boolean>()
        private var lastCommittedText = ""
        private var prevWasForcedCut = false

        fun complete(segmentId: Int, text: String, forcedCut: Boolean) {
            synchronized(lock) {
                ready[segmentId] = text
                readyForced[segmentId] = forcedCut
                while (true) {
                    val id = nextId
                    val raw = ready.remove(id) ?: break
                    val forced = readyForced.remove(id) ?: false
                    var value = raw
                    if (prevWasForcedCut && value.isNotEmpty() &&
                        lastCommittedText.isNotEmpty()
                    ) {
                        value = VoiceText.mergeOverlap(lastCommittedText, value)
                    }
                    prevWasForcedCut = forced
                    if (value.isNotEmpty()) {
                        lastCommittedText = value
                        session.anythingCommitted.set(true)
                        postIfActive(session) { callback.onSegmentCommit(id, value) }
                    }
                    nextId++
                }
            }
        }

        fun hasCommitted(): Boolean = session.anythingCommitted.get()
    }

    private fun finalizeFallbackText(
        fallbackRaw: String,
        chinese: Boolean,
        traditional: Boolean,
        isForcedCut: Boolean
    ): String {
        val cleaned = cleanedFallback(fallbackRaw, chinese, isForcedCut)
        if (VoiceText.isFillerOnly(cleaned)) return ""
        return if (traditional) s2t.convert(cleaned) else cleaned
    }

    private fun cleanedFallback(
        fallbackRaw: String,
        chinese: Boolean,
        isForcedCut: Boolean
    ): String {
        if (fallbackRaw.isEmpty()) return ""
        return VoiceText.filterSegment(fallbackRaw, chinese, isForcedCut)
    }

    private fun finalizeSegment(
        pcm: FloatArray,
        fallbackRaw: String,
        chinese: Boolean,
        traditional: Boolean,
        isForcedCut: Boolean
    ): String {
        val fallback = cleanedFallback(fallbackRaw, chinese, isForcedCut)
        var result = fallback
        if (pcm.isNotEmpty()) {
            val speech = extractSpeech(pcm)
            if (speech != null && speech.isEmpty()) {
                // No real speech (silence / background noise): never fall back
                // to the streaming hallucination.
                result = ""
            } else {
                // VAD only gates speech presence; feed the complete chunk
                // (including the 400 ms overlap prefix) to SenseVoice so weak
                // onsets/tails at cut boundaries are not swallowed.
                val refined = refine(pcm, chinese)
                result = when {
                    refined == null -> fallback
                    !VoiceText.languageAccepted(refined.lang) -> ""
                    else -> VoiceText.filterSegment(refined.text, chinese, isForcedCut)
                }
                // Empty/near-noise SenseVoice result must stay empty: falling
                // back to the streaming preview injects its hallucinations.
                if (VoiceText.isFillerOnly(result)) result = ""
            }
        }
        Log.i(
            TAG,
            "segment speech=${pcm.size / (SAMPLE_RATE / 1000)}ms " +
                "forced=$isForcedCut fallback=${fallback.length} -> ${result.length}"
        )
        return if (traditional) s2t.convert(result) else result
    }

    private fun postIfActive(session: Session, block: () -> Unit) {
        if (session.cancelRequested) return
        main.post {
            if (!session.cancelRequested) block()
        }
    }

    private fun finishWorker(session: Session) {
        synchronized(captureLock) {
            if (activeSession === session) activeSession = null
            if (currentSession === session) {
                currentSession = null
                running = false
            }
        }
    }

    private class Refined(val text: String, val lang: String)

    /**
     * Run Silero VAD over one utterance and concatenate its speech segments.
     * Returns null when the VAD engine itself is unavailable; an empty array
     * means the utterance contained no valid speech.
     */
    private fun extractSpeech(samples: FloatArray): FloatArray? {
        if (samples.isEmpty()) return FloatArray(0)
        val engine = ensureVad() ?: return null
        synchronized(vadLock) {
            return try {
                engine.reset()
                engine.clear()
                // Feed fixed 512-sample windows; the detector keeps its state.
                var offset = 0
                while (offset < samples.size) {
                    val end = minOf(offset + VAD_WINDOW_SIZE, samples.size)
                    engine.acceptWaveform(samples.copyOfRange(offset, end))
                    offset = end
                }
                engine.flush()
                val parts = ArrayList<FloatArray>()
                var total = 0
                while (!engine.empty()) {
                    val part = engine.front().samples
                    if (part.isNotEmpty()) {
                        parts.add(part)
                        total += part.size
                    }
                    engine.pop()
                }
                engine.clear()
                engine.reset()
                if (total == 0) {
                    FloatArray(0)
                } else {
                    val out = FloatArray(total)
                    var offset = 0
                    for (part in parts) {
                        System.arraycopy(part, 0, out, offset, part.size)
                        offset += part.size
                    }
                    out
                }
            } catch (t: Throwable) {
                Log.e(TAG, "Silero VAD failed", t)
                null
            }
        }
    }

    /**
     * Run the multilingual model over one utterance. The caller applies the
     * language gate: zh/yue/en are accepted (mixed speech may be tagged either).
     *
     * SenseVoice runs in `auto` mode first. If a short utterance comes back
     * empty, garbled, tagged as rejected Japanese/Korean, or as an unconfident
     * lone syllable, retry once with the keyboard's primary language forced
     * (`zh` for Chinese keyboards, `en` for English keyboards).
     */
    private fun refine(samples: FloatArray, chinese: Boolean): Refined? {
        if (samples.size < SAMPLE_RATE / 3) return null
        val engine = ensureOffline() ?: return null
        val started = SystemClock.elapsedRealtime()
        fun decodeWith(language: String): Refined? {
            val stream = engine.createStream()
            return try {
                stream.acceptWaveform(samples, SAMPLE_RATE)
                engine.decode(stream)
                val result = engine.getResult(stream)
                val text = result.text.trim()
                Log.i(
                    TAG,
                    "refine($language) ${samples.size / (SAMPLE_RATE / 1000)}ms in " +
                        "${SystemClock.elapsedRealtime() - started}ms " +
                        "lang=${result.lang} -> ${text.length} chars: $text"
                )
                Refined(text, result.lang)
            } finally {
                stream.release()
            }
        }
        return try {
            val autoConfig = engine.config
            val first = decodeWith("auto")
            if (first != null && VoiceText.needsLanguageFallback(first.text, first.lang)) {
                val hint = if (chinese) "zh" else "en"
                val hinted = autoConfig.copy(
                    modelConfig = autoConfig.modelConfig.copy(
                        senseVoice = autoConfig.modelConfig.senseVoice.copy(language = hint)
                    )
                )
                engine.setConfig(hinted)
                try {
                    val retry = decodeWith(hint)
                    if (retry != null && retry.text.isNotEmpty()) retry else first
                } finally {
                    engine.setConfig(autoConfig)
                }
            } else {
                first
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

    private class Session(val startedAt: Long) {
        val queue = LinkedBlockingQueue<SessionEvent>()
        @Volatile
        var stopRequested = false
        @Volatile
        var cancelRequested = false
        @Volatile
        var heldMs = 0L
        var postRollStarted = false
        var postRollSamples = 0

        @Volatile
        var refineExecutor: ExecutorService? = null
        val pendingRefines = AtomicInteger(0)
        val anythingCommitted = AtomicBoolean(false)
        val finishLatch = CountDownLatch(1)
    }

    private sealed interface SessionEvent {
        class Audio(
            val samples: FloatArray,
            val level: Float,
            val db: Double,
            val preRoll: Boolean
        ) : SessionEvent

        data object Ended : SessionEvent
        data object Discarded : SessionEvent
    }

    /** Fixed-length ring buffer holding the last 300 ms of 16 kHz audio. */
    private class AudioRingBuffer(private val capacity: Int) {
        private val data = FloatArray(capacity)
        private var writeIndex = 0
        private var size = 0

        fun append(source: FloatArray, count: Int) {
            var offset = 0
            var remaining = minOf(count, source.size)
            while (remaining > 0) {
                val chunk = minOf(remaining, capacity)
                val first = minOf(chunk, capacity - writeIndex)
                System.arraycopy(source, offset, data, writeIndex, first)
                if (first < chunk) {
                    System.arraycopy(source, offset + first, data, 0, chunk - first)
                }
                writeIndex = (writeIndex + chunk) % capacity
                size = minOf(capacity, size + chunk)
                offset += chunk
                remaining -= chunk
            }
        }

        /** Oldest to newest, at most [capacity] samples. */
        fun snapshot(): FloatArray {
            if (size == 0) return FloatArray(0)
            val out = FloatArray(size)
            val start = (writeIndex - size + capacity) % capacity
            val first = minOf(size, capacity - start)
            System.arraycopy(data, start, out, 0, first)
            if (first < size) System.arraycopy(data, 0, out, first, size - first)
            return out
        }

        fun clear() {
            writeIndex = 0
            size = 0
        }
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
        private const val PRE_ROLL_MS = 300
        private const val POST_ROLL_MS = 300
        private const val MIN_HOLD_MS = 250L
        private const val PREROLL_SAMPLES = SAMPLE_RATE * PRE_ROLL_MS / 1000
        private const val POSTROLL_SAMPLES = SAMPLE_RATE * POST_ROLL_MS / 1000
        /** 20 ms capture chunks: 15 chunks make up one 300 ms window. */
        private const val CAPTURE_CHUNK = SAMPLE_RATE / 50
        private const val CAPTURE_STOP_JOIN_MS = 800L
        private const val LEVEL_INTERVAL_MS = 80L
        private const val VAD_WINDOW_SIZE = 512
        private const val PAUSE_SECONDS = 1.2f
        private const val SPEECH_DB = -50.0
        /** Linear RMS equivalent of -50 dBFS used to feed AudioSegmenter. */
        private const val SPEECH_RMS_THRESHOLD = 0.0031622777f
        /** Backlog at which SenseVoice is skipped in favour of streaming text. */
        private const val BACKLOG_DEGRADE_THRESHOLD = 2
        /** Contextual-biasing bonus injected into the streaming Zipformer. */
        private const val HOTWORDS_SCORE = 2.0f

        private val MODEL_FILES = arrayOf(
            "sherpa/encoder.int8.onnx",
            "sherpa/decoder.int8.onnx",
            "sherpa/joiner.int8.onnx",
            "sherpa/tokens.txt",
            "sherpa/silero_vad.onnx",
            "sherpa/sensevoice/model.int8.onnx",
            "sherpa/sensevoice/tokens.txt",
        )
        private const val MODEL_ROOT_NAME = "asr_models"
        private const val MODEL_VERSION_FILE = ".models_version"

        /**
         * Copy the packaged models once per app version into internal storage
         * so sherpa-onnx opens them by absolute path (mmap) instead of reading
         * the whole asset stream into heap. Every file is written to a .tmp,
         * fsynced and atomically renamed; the version marker is written last.
         */
        @Synchronized
        private fun ensureModelFiles(context: Context): File? {
            val root = File(context.filesDir, MODEL_ROOT_NAME)
            val marker = File(root, MODEL_VERSION_FILE)
            val expected = BuildConfig.VERSION_CODE.toString()
            val complete = MODEL_FILES.all { relative ->
                val file = File(root, relative)
                file.isFile && file.length() > 0
            }
            if (complete && marker.isFile && marker.readText().trim() == expected) {
                return root
            }
            val assets = context.assets
            for (relative in MODEL_FILES) {
                val target = File(root, relative)
                target.parentFile?.mkdirs()
                val temp = File(target.parentFile, target.name + ".tmp")
                try {
                    assets.open(relative).use { input ->
                        FileOutputStream(temp).use { output ->
                            input.copyTo(output, 64 * 1024)
                            output.flush()
                            output.fd.sync()
                        }
                    }
                    if (!temp.renameTo(target)) {
                        throw IllegalStateException("Unable to move model into place: $relative")
                    }
                } catch (t: Throwable) {
                    temp.delete()
                    throw t
                }
            }
            if (!MODEL_FILES.all { File(root, it).let { f -> f.isFile && f.length() > 0 } }) {
                throw IllegalStateException("Local model copy is incomplete")
            }
            val markerTemp = File(root, MODEL_VERSION_FILE + ".tmp")
            FileOutputStream(markerTemp).use { output ->
                output.write(expected.toByteArray(Charsets.UTF_8))
                output.flush()
                output.fd.sync()
            }
            if (!markerTemp.renameTo(marker)) {
                markerTemp.delete()
                throw IllegalStateException("Unable to finalize model version marker")
            }
            Log.i(TAG, "extracted speech models for version $expected")
            return root
        }
    }
}
