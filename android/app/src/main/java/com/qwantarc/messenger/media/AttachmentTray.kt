package com.qwantarc.messenger.media

import android.content.Context
import android.net.Uri
import androidx.compose.animation.core.Animatable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.qwantarc.messenger.core.NewAttachment
import com.qwantarc.messenger.ui.SendChoices
import com.qwantarc.messenger.ui.TimePick
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import java.io.File

/** What the card under the composer shows: what there is to add, or the camera. */
enum class MediaSide { Choices, Camera }

/**
 * Files picked for the next message in a chat or a thread, made ready to
 * send as soon as they're picked. They go with the message, its text as
 * their caption. And what's open around the composer meanwhile. The view
 * model keeps it, so the files outlive rotating the screen and the trip to
 * the photo picker or the camera.
 */
class AttachmentTray(/** What the pickers know it by. */ val key: String, private val context: Context, private val scope: CoroutineScope) {
    sealed interface State {
        data object Preparing : State

        class Ready(val file: PreparedFile) : State

        class Failed(val message: String) : State
    }

    class Item(val id: Long, state: State) {
        var state by mutableStateOf(state)
    }

    val items = mutableStateListOf<Item>()
    private var nextId = 0L

    /** What's open under the composer to add to it. */
    var panel by mutableStateOf<MediaSide?>(null)

    /** How much of the screen that takes, in pixels. */
    var cardHeight by mutableFloatStateOf(0f)

    /** When the message goes, if that's later. It stays picked while one goes back to the text. */
    internal var time by mutableStateOf<TimePick?>(null)
        private set

    /** The card to pick it is open under the composer. */
    var showsTime by mutableStateOf(false)
        private set

    /** The keyboard, or the other card, is taking that card's place, and isn't over all of it yet. */
    var givesWay by mutableStateOf(false)

    /** How much of the screen it takes, in pixels. The card itself moves it. */
    internal val timeHeight = Animatable(0f)

    /** The menu of the held send button. */
    internal val choices = SendChoices()

    /** One of the cards is there. */
    val isOpen: Boolean get() = panel != null || showsTime

    /** What there is to add, where the keyboard or the card with the time was. */
    fun open(side: MediaSide) {
        givesWay = showsTime
        showsTime = false
        panel = side
    }

    /** The card with the time that's picked, or one to start with. */
    fun pickTime() {
        if (time == null) time = TimePick()
        panel = null
        givesWay = false
        showsTime = true
    }

    /** Puts away what's open. Without the card, the message goes at once again. */
    fun close(): Boolean {
        if (!isOpen) return false
        if (showsTime) time = null
        showsTime = false
        panel = null
        return true
    }

    /** The message doesn't wait after all. */
    fun sendsNow() {
        showsTime = false
        time = null
    }

    /** The cursor is in the text: the keyboard takes the place of what's open. */
    fun typing() {
        panel = null
        if (showsTime) givesWay = true
        showsTime = false
    }

    /** The composer puts the cursor in the text, with the keyboard, and turns this off. */
    var wantsText by mutableStateOf(false)

    /** Back to the text: the keyboard takes the place of the card. */
    fun backToText() {
        panel = null
        wantsText = true
    }

    val isPreparing: Boolean get() = items.any { it.state is State.Preparing }
    val hasFiles: Boolean get() = items.any { it.state is State.Ready }

    /** How many more fit in one message. */
    val room: Int get() = (MediaLimits.FILES - items.size).coerceAtLeast(0)

    /** Photos and videos from the photo picker. */
    fun addMedia(uris: List<Uri>) {
        for (uri in uris.take(room)) {
            val video = context.contentResolver.getType(uri)?.startsWith("video/") == true
            prepare { if (video) Preparation.video(context, uri) else Preparation.photo(context, uri) }
        }
    }

    fun addFiles(uris: List<Uri>) {
        for (uri in uris.take(room)) {
            prepare { Preparation.file(context, uri) }
        }
    }

    /** What the camera saved to [file], which goes once it's prepared. */
    fun addCapture(file: File, video: Boolean) {
        if (room == 0) {
            file.delete()
            return
        }
        prepare {
            try {
                val uri = Uri.fromFile(file)
                if (video) Preparation.video(context, uri) else Preparation.photo(context, uri)
            } finally {
                file.delete()
            }
        }
    }

    fun remove(id: Long) {
        val item = items.firstOrNull { it.id == id } ?: return
        (item.state as? State.Ready)?.let { MediaFiles.remove(listOf(it.file.attachment)) }
        items.remove(item)
    }

    /** Hands the prepared files over for sending and empties the tray. */
    fun take(): List<NewAttachment> {
        val files = items.mapNotNull { (it.state as? State.Ready)?.file?.attachment }
        items.clear()
        return files
    }

    /** Empties the tray, deleting what was prepared. */
    fun clear() = MediaFiles.remove(take())

    private fun prepare(work: suspend () -> PreparedFile) {
        val item = Item(nextId++, State.Preparing)
        items.add(item)
        scope.launch {
            val state = try {
                State.Ready(work())
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                State.Failed(e.message ?: "This file can't be sent.")
            }
            if (items.any { it === item }) {
                item.state = state
            } else if (state is State.Ready) {
                // Taken out while it was being prepared.
                MediaFiles.remove(listOf(state.file.attachment))
            }
        }
    }
}
