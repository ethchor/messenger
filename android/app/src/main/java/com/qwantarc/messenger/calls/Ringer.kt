package com.qwantarc.messenger.calls

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import android.media.Ringtone
import android.media.RingtoneManager
import android.os.Build
import android.os.VibrationEffect
import android.os.Vibrator
import android.util.Log
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlin.math.PI
import kotlin.math.exp
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sin

/**
 * The sounds of a call: the phone's ringtone for one coming in, the tone
 * while one goes out, and two falling notes when it's over.
 */
internal class Ringer(private val context: Context) {
    private var ringtone: Ringtone? = null
    private val vibrator = context.getSystemService(Vibrator::class.java)
    private val tones = TonePlayer(context, AudioAttributes.USAGE_VOICE_COMMUNICATION)
    private var ringsOut = false
    private var outLoud = false

    fun ring() {
        if (ringtone != null) return
        val mode = context.getSystemService(AudioManager::class.java).ringerMode
        if (mode != AudioManager.RINGER_MODE_SILENT) {
            vibrator?.vibrate(VibrationEffect.createWaveform(longArrayOf(0, 900, 900), 0))
        }
        if (mode != AudioManager.RINGER_MODE_NORMAL) return
        val uri = RingtoneManager.getActualDefaultRingtoneUri(context, RingtoneManager.TYPE_RINGTONE) ?: return
        ringtone = RingtoneManager.getRingtone(context, uri)?.apply {
            audioAttributes = AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE)
                .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                .build()
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) isLooping = true
            play()
        }
    }

    /** While it rings at the other end: from the loudspeaker, or at the ear. */
    fun ringOut(outLoud: Boolean) {
        if (ringsOut && this.outLoud == outLoud) return
        if (ringsOut) tones.move(outLoud) else tones.play(Tones::calling, outLoud, loops = true)
        ringsOut = true
        this.outLoud = outLoud
    }

    /** The call is over: heard where the call was, or out loud when the phone isn't at an ear. */
    fun sayGoodbye(outLoud: Boolean) {
        stop()
        tones.play(Tones::goodbye, outLoud)
    }

    /** Quiet, but for a goodbye that's being said. */
    fun stop() {
        ringtone?.stop()
        ringtone = null
        vibrator?.cancel()
        if (ringsOut) tones.stop()
        ringsOut = false
    }
}

/** The little sound as a message goes. Not when the phone is on silent, nor in a call. */
object SentSound {
    private var player: TonePlayer? = null

    fun play(context: Context) {
        val app = context.applicationContext
        if (app.getSystemService(AudioManager::class.java).ringerMode != AudioManager.RINGER_MODE_NORMAL) return
        if (Calls.ongoing.value != null) return
        val player = player ?: TonePlayer(app, AudioAttributes.USAGE_ASSISTANCE_SONIFICATION).also { player = it }
        player.play(Tones::sent)
    }
}

/**
 * Plays one of [Tones] at a time. Getting the phone's sound ready can take a
 * moment, which would hold up the screen: so it's done on a thread of its
 * own, one thing after the other.
 */
private class TonePlayer(private val context: Context, private val usage: Int) {
    private val thread = Executors.newSingleThreadScheduledExecutor()

    /** Only touched on [thread]. */
    private var track: AudioTrack? = null

    /** Without [outLoud], it's wherever such sounds come from. */
    fun play(tone: () -> ShortArray, outLoud: Boolean? = null, loops: Boolean = false) = onThread {
        end()
        val samples = tone()
        val next = AudioTrack.Builder()
            .setAudioAttributes(AudioAttributes.Builder().setUsage(usage).setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build())
            .setAudioFormat(
                AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_16BIT).setSampleRate(Tones.RATE)
                    .setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build(),
            )
            .setTransferMode(AudioTrack.MODE_STATIC)
            .setBufferSizeInBytes(samples.size * Short.SIZE_BYTES)
            .build()
        track = next
        next.write(samples, 0, samples.size)
        if (loops) next.setLoopPoints(0, samples.size, -1)
        outLoud?.let { place(next, it) }
        next.play()
        if (!loops) {
            val length = samples.size * 1_000L / Tones.RATE
            thread.schedule({ if (track === next) end() }, length + 400, TimeUnit.MILLISECONDS)
        }
    }

    fun move(outLoud: Boolean) = onThread { track?.let { place(it, outLoud) } }

    fun stop() = onThread { end() }

    private fun end() {
        track?.release()
        track = null
    }

    /** The loudspeaker, or the one at the ear. Headphones stay headphones. */
    private fun place(track: AudioTrack, outLoud: Boolean) {
        val devices = context.getSystemService(AudioManager::class.java).getDevices(AudioManager.GET_DEVICES_OUTPUTS)
        val wanted = if (outLoud) AudioDeviceInfo.TYPE_BUILTIN_SPEAKER else AudioDeviceInfo.TYPE_BUILTIN_EARPIECE
        track.setPreferredDevice(if (devices.any { it.type in ON_THE_HEAD }) null else devices.firstOrNull { it.type == wanted })
        track.setVolume(if (outLoud) 1f else 0.5f)
    }

    /** A phone that can't make a sound still calls. */
    private fun onThread(work: () -> Unit) {
        thread.execute { runCatching(work).onFailure { Log.w("TonePlayer", "no sound", it) } }
    }

    private companion object {
        val ON_THE_HEAD = setOf(
            AudioDeviceInfo.TYPE_WIRED_HEADSET,
            AudioDeviceInfo.TYPE_WIRED_HEADPHONES,
            AudioDeviceInfo.TYPE_USB_HEADSET,
            AudioDeviceInfo.TYPE_BLUETOOTH_A2DP,
            AudioDeviceInfo.TYPE_BLUETOOTH_SCO,
            AudioDeviceInfo.TYPE_BLE_HEADSET,
            AudioDeviceInfo.TYPE_HEARING_AID,
        )
    }
}

/** Made here rather than bundled, and the same as on the iPhone (Ringer.swift). 16-bit, mono. */
internal object Tones {
    const val RATE = 22_050

    /**
     * What a phone line sounds like while it rings at the other end, with
     * overtones, which a phone's small speaker carries better than the note
     * itself.
     */
    val calling by lazy {
        wave(4.0) { t ->
            if (t >= 1.2) {
                0.0
            } else {
                // In and out without a click.
                (tone(425.0, t) + 0.45 * tone(850.0, t) + 0.25 * tone(1_275.0, t)) * minOf(1.0, t / 0.02, (1.2 - t) / 0.04) * 0.36
            }
        }
    }

    val goodbye by lazy {
        val length = 0.62
        fun note(pitch: Double, t: Double) =
            if (t <= 0) 0.0 else (tone(pitch, t) + 0.3 * tone(2 * pitch, t)) * min(1.0, t / 0.008) * exp(-9 * t)
        wave(length) { t -> (note(988.0, t) + note(659.0, t - 0.17)) * min(1.0, (length - t) / 0.05) * 0.4 }
    }

    /** A message on its way: a short soft pop, going up from 520 to 1040 Hz. */
    val sent by lazy {
        val length = 0.085
        wave(0.12) { t -> if (t >= length) 0.0 else sin(2 * PI * (520 * t + 520 * t * t / (2 * length))) * sin(PI * t / length) * 0.4 }
    }

    private fun tone(pitch: Double, t: Double) = sin(2 * PI * pitch * t)

    private fun wave(seconds: Double, sample: (Double) -> Double) =
        ShortArray((seconds * RATE).toInt()) { (sample(it.toDouble() / RATE).coerceIn(-1.0, 1.0) * Short.MAX_VALUE).roundToInt().toShort() }
}
