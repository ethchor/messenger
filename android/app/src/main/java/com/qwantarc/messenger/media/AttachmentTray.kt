package com.qwantarc.messenger.media

import android.content.Context
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.qwantarc.messenger.core.NewAttachment
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import java.io.File

/** What the card under the composer shows: what there is to add, the camera, or the photos and videos there are. */
enum class MediaSide { Choices, Camera, Photos }

/**
 * Files picked for the next message in a chat or a thread, made ready to
 * send as soon as they're picked. They go with the message, its text as
 * their caption. The view model keeps them, so they outlive rotating the
 * screen and the trip to the photo picker or the camera.
 */
class AttachmentTray(private val context: Context, private val scope: CoroutineScope) {
    sealed interface State {
        data object Preparing : State

        class Ready(val file: PreparedFile) : State

        class Failed(val message: String) : State
    }

    /** [from]: what it is among the phone's photos, if it's from there. */
    class Item(val id: Long, state: State, val from: Uri? = null) {
        var state by mutableStateOf(state)
    }

    val items = mutableStateListOf<Item>()
    private var nextId = 0L

    /** What's open under the composer to add to it. */
    var panel by mutableStateOf<MediaSide?>(null)

    /** How much of the screen that takes, in pixels. */
    var cardHeight by mutableFloatStateOf(0f)

    /** The composer puts the cursor in the text, with the keyboard, and turns this off. */
    var wantsText by mutableStateOf(false)

    /** Back to the text: the keyboard takes the place of the card. */
    fun backToText() {
        panel = null
        wantsText = true
    }

    /** What's in it from the phone's photos, in order. */
    val picked: List<Uri> get() = items.mapNotNull { it.from }

    /** One of the phone's photos or videos: in if it wasn't, out if it was. */
    fun toggle(uri: Uri) {
        val item = items.firstOrNull { it.from == uri }
        if (item != null) remove(item.id) else addMedia(listOf(uri))
    }

    val isPreparing: Boolean get() = items.any { it.state is State.Preparing }
    val hasFiles: Boolean get() = items.any { it.state is State.Ready }

    /** How many more fit in one message. */
    val room: Int get() = (MediaLimits.FILES - items.size).coerceAtLeast(0)

    /** Photos and videos from the photo picker. */
    fun addMedia(uris: List<Uri>) {
        for (uri in uris.take(room)) {
            val video = context.contentResolver.getType(uri)?.startsWith("video/") == true
            prepare(uri) { if (video) Preparation.video(context, uri) else Preparation.photo(context, uri) }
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

    private fun prepare(from: Uri? = null, work: suspend () -> PreparedFile) {
        val item = Item(nextId++, State.Preparing, from)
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
