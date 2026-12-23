package com.qwantarc.messenger.media

import android.annotation.SuppressLint
import android.content.Context
import android.util.Rational
import android.util.Size
import android.view.OrientationEventListener
import android.view.Surface
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.CameraState
import androidx.camera.core.FocusMeteringAction
import androidx.camera.core.ImageCapture
import androidx.camera.core.ImageCaptureException
import androidx.camera.core.Preview
import androidx.camera.core.UseCase
import androidx.camera.core.resolutionselector.AspectRatioStrategy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.video.FallbackStrategy
import androidx.camera.video.FileOutputOptions
import androidx.camera.video.Quality
import androidx.camera.video.QualitySelector
import androidx.camera.video.Recorder
import androidx.camera.video.Recording
import androidx.camera.video.VideoCapture
import androidx.camera.video.VideoRecordEvent
import androidx.camera.view.PreviewView
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import androidx.core.util.Consumer
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.Observer
import java.io.File
import java.util.concurrent.Executors
import kotlin.math.abs
import kotlin.math.min

/**
 * The camera for photos and videos to send, live in a card under the
 * composer or over the chats. A photo is cut to what the card showed, so
 * nothing goes along that wasn't in sight.
 */
class SnapCamera(private val context: Context, private val owner: LifecycleOwner) {
    enum class State {
        Starting,
        Ready,

        /** There's none. */
        Missing,

        /** Something else has it, such as another app. */
        Busy,
    }

    enum class Flash { Off, Auto, On }

    /** The live picture, filling its place. */
    val view = PreviewView(context).apply {
        // Drawn with the app, so the card's round corners cut it too.
        implementationMode = PreviewView.ImplementationMode.COMPATIBLE
        scaleType = PreviewView.ScaleType.FILL_CENTER
    }

    var state by mutableStateOf(State.Starting)
        private set
    var hasFlash by mutableStateOf(false)
        private set
    var canFlip by mutableStateOf(false)
        private set

    /** For videos rather than photos. */
    var films by mutableStateOf(false)
        private set
    var recording by mutableStateOf(false)
        private set
    var recordedMs by mutableLongStateOf(0L)
        private set

    /** A photo is being taken. */
    var taking by mutableStateOf(false)
        private set

    private val settings = context.getSharedPreferences("messenger.ui", Context.MODE_PRIVATE)
    private var chosenFlash by mutableStateOf(Flash.entries.getOrElse(settings.getInt("camera.flash", 1)) { Flash.Auto })
    var flash: Flash
        get() = chosenFlash
        set(value) {
            chosenFlash = value
            settings.edit().putInt("camera.flash", value.ordinal).apply()
        }

    private val main = ContextCompat.getMainExecutor(context)
    private val saving = Executors.newSingleThreadExecutor()
    private var provider: ProcessCameraProvider? = null
    private var front = false
    private var camera: Camera? = null
    private var used: List<UseCase> = emptyList()
    private var photos: ImageCapture? = null
    private var videos: VideoCapture<Recorder>? = null
    private var running: Recording? = null
    private var dropsVideo = false
    private var closed = false

    private val watching = Observer<CameraState> { now ->
        if (now.error != null) state = State.Busy else if (now.type == CameraState.Type.OPEN) state = State.Ready
    }

    /** How the phone is held, so what's taken is upright. */
    private var held = Surface.ROTATION_0
    private val turning = object : OrientationEventListener(context) {
        override fun onOrientationChanged(degrees: Int) {
            held = when (degrees) {
                ORIENTATION_UNKNOWN -> return
                in 45..134 -> Surface.ROTATION_270
                in 135..224 -> Surface.ROTATION_180
                in 225..314 -> Surface.ROTATION_90
                else -> Surface.ROTATION_0
            }
        }
    }

    // ---- on and off ----

    fun open() {
        turning.enable()
        val coming = ProcessCameraProvider.getInstance(context)
        coming.addListener({
            if (closed) return@addListener
            provider = runCatching { coming.get() }.getOrNull()
            use()
        }, main)
    }

    fun close() {
        closed = true
        turning.disable()
        if (running != null) dropsVideo = true
        running?.stop()
        letGo()
        saving.shutdown()
    }

    fun flip() {
        if (recording || taking) return
        front = !front
        use()
    }

    /** Between photos and videos. */
    fun film(on: Boolean) {
        if (recording || taking || films == on) return
        films = on
        use()
    }

    private fun letGo() {
        camera?.cameraInfo?.cameraState?.removeObserver(watching)
        camera = null
        photos = null
        videos = null
        if (used.isNotEmpty()) provider?.unbind(*used.toTypedArray())
        used = emptyList()
    }

    private fun use() {
        letGo()
        val provider = provider ?: return run { state = State.Missing }
        fun has(which: CameraSelector) = runCatching { provider.hasCamera(which) }.getOrDefault(false)
        val back = CameraSelector.DEFAULT_BACK_CAMERA
        val selfie = CameraSelector.DEFAULT_FRONT_CAMERA
        canFlip = has(back) && has(selfie)
        val which = when {
            has(if (front) selfie else back) -> if (front) selfie else back
            has(back) -> back
            has(selfie) -> selfie
            else -> return run { state = State.Missing }
        }
        front = which == selfie
        val shape = if (films) AspectRatioStrategy.RATIO_16_9_FALLBACK_AUTO_STRATEGY else AspectRatioStrategy.RATIO_4_3_FALLBACK_AUTO_STRATEGY
        val preview = Preview.Builder()
            .setResolutionSelector(ResolutionSelector.Builder().setAspectRatioStrategy(shape).build())
            .build()
            .also { it.surfaceProvider = view.surfaceProvider }
        val taker: UseCase = if (films) {
            // Sent at this size anyway.
            val sizes = QualitySelector.fromOrderedList(listOf(Quality.HD, Quality.SD), FallbackStrategy.higherQualityOrLowerThan(Quality.HD))
            VideoCapture.withOutput(Recorder.Builder().setQualitySelector(sizes).build()).also { videos = it }
        } else {
            val large = ResolutionStrategy(Size(3264, 2448), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER)
            ImageCapture.Builder()
                .setResolutionSelector(ResolutionSelector.Builder().setAspectRatioStrategy(shape).setResolutionStrategy(large).build())
                .build()
                .also { photos = it }
        }
        try {
            val opened = provider.bindToLifecycle(owner, which, preview, taker)
            used = listOf(preview, taker)
            camera = opened
            hasFlash = opened.cameraInfo.hasFlashUnit()
            opened.cameraInfo.cameraState.observe(owner, watching)
        } catch (e: Exception) {
            state = State.Busy
        }
    }

    // ---- looking around ----

    fun zoom(by: Float) {
        val now = camera?.cameraInfo?.zoomState?.value ?: return
        camera?.cameraControl?.setZoomRatio((now.zoomRatio * by).coerceIn(now.minZoomRatio, min(now.maxZoomRatio, 10f)))
    }

    /** Focuses on a place in the picture, and measures the light there. */
    fun focus(x: Float, y: Float) {
        val place = view.meteringPointFactory.createPoint(x, y)
        camera?.cameraControl?.startFocusAndMetering(FocusMeteringAction.Builder(place).build())
    }

    // ---- taking ----

    /** Null when it didn't work. The file is whoever gets it's to delete. */
    fun takePhoto(done: (File?) -> Unit) {
        val taker = photos ?: return
        if (taking) return
        taking = true
        taker.flashMode = when (flash) {
            Flash.Off -> ImageCapture.FLASH_MODE_OFF
            Flash.Auto -> ImageCapture.FLASH_MODE_AUTO
            Flash.On -> ImageCapture.FLASH_MODE_ON
        }
        taker.targetRotation = held
        if (view.width > 0 && view.height > 0) {
            val sideways = abs(held - (view.display?.rotation ?: Surface.ROTATION_0)) % 2 == 1
            taker.setCropAspectRatio(if (sideways) Rational(view.height, view.width) else Rational(view.width, view.height))
        }
        val file = MediaFiles.newOutgoingFile(context, "jpg")
        taker.takePicture(
            ImageCapture.OutputFileOptions.Builder(file).build(),
            saving,
            object : ImageCapture.OnImageSavedCallback {
                override fun onImageSaved(results: ImageCapture.OutputFileResults) = finish(file)

                override fun onError(exception: ImageCaptureException) {
                    file.delete()
                    finish(null)
                }

                private fun finish(photo: File?) = main.execute {
                    taking = false
                    if (closed) photo?.delete() else done(photo)
                }
            },
        )
    }

    /** With [sound] when the microphone is allowed. Ends by itself after [LONGEST_MS]. */
    @SuppressLint("MissingPermission")
    fun startRecording(sound: Boolean, done: (File?) -> Unit) {
        val taker = videos ?: return
        if (running != null) return
        dropsVideo = false
        taker.targetRotation = held
        val file = MediaFiles.newOutgoingFile(context, "mp4")
        val where = FileOutputOptions.Builder(file).setDurationLimitMillis(LONGEST_MS).build()
        fun ended(video: File?) {
            if (!closed) camera?.cameraControl?.enableTorch(false)
            running = null
            recording = false
            if (video == null) file.delete()
            if (!dropsVideo) done(video)
        }
        val listener = Consumer<VideoRecordEvent> { event ->
            when (event) {
                is VideoRecordEvent.Status -> recordedMs = event.recordingStats.recordedDurationNanos / 1_000_000
                is VideoRecordEvent.Finalize -> {
                    // Stopped at the longest, or as the app went away: what's there is good.
                    val good = event.error in setOf(
                        VideoRecordEvent.Finalize.ERROR_NONE,
                        VideoRecordEvent.Finalize.ERROR_DURATION_LIMIT_REACHED,
                        VideoRecordEvent.Finalize.ERROR_SOURCE_INACTIVE,
                    )
                    ended(file.takeIf { good && !dropsVideo && it.length() > 0 })
                }
            }
        }
        if (flash == Flash.On && hasFlash) camera?.cameraControl?.enableTorch(true)
        recording = true
        recordedMs = 0
        try {
            val ready = taker.output.prepareRecording(context, where)
            running = (if (sound) ready.withAudioEnabled() else ready).start(main, listener)
        } catch (e: RuntimeException) {
            // Such as a phone that can't record sound with it.
            ended(null)
        }
    }

    fun stopRecording() {
        running?.stop()
    }

    companion object {
        /** Long enough for most, and short enough to still be sent. */
        const val LONGEST_MS = 120_000L
    }
}
