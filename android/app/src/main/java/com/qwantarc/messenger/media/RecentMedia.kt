package com.qwantarc.messenger.media

import android.Manifest
import android.content.ContentUris
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build
import android.provider.MediaStore
import android.util.LruCache
import android.util.Size
import androidx.core.content.ContextCompat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.withContext

/** A photo or a video on the phone. */
class RecentMedia(val id: Long, val uri: Uri, val video: Boolean, val durationMs: Long)

/**
 * The phone's newest photos and videos, to pick from in the card under the
 * composer. They're only shown: what isn't picked is never read, and nothing
 * of it leaves the phone.
 */
object Recents {
    /** What the person lets us see. Some: only the ones they chose. */
    enum class Access { None, Some, All }

    private const val MOST = 600

    /** A few pictures at a time: those flicked past are dropped before their turn. */
    @OptIn(ExperimentalCoroutinesApi::class)
    private val loading = Dispatchers.IO.limitedParallelism(4)

    /** By their file: about four screens of them. */
    private val kept = object : LruCache<Uri, Bitmap>(24 * 1024) {
        override fun sizeOf(key: Uri, value: Bitmap) = value.byteCount / 1024
    }

    val permissions: Array<String> = when {
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE -> arrayOf(
            Manifest.permission.READ_MEDIA_IMAGES, Manifest.permission.READ_MEDIA_VIDEO, Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED,
        )
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU -> arrayOf(Manifest.permission.READ_MEDIA_IMAGES, Manifest.permission.READ_MEDIA_VIDEO)
        else -> arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE)
    }

    fun access(context: Context): Access {
        fun allowed(what: String) = ContextCompat.checkSelfPermission(context, what) == PackageManager.PERMISSION_GRANTED
        return when {
            Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ->
                if (allowed(Manifest.permission.READ_EXTERNAL_STORAGE)) Access.All else Access.None
            allowed(Manifest.permission.READ_MEDIA_IMAGES) || allowed(Manifest.permission.READ_MEDIA_VIDEO) -> Access.All
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE && allowed(Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED) -> Access.Some
            else -> Access.None
        }
    }

    /** The newest first. */
    suspend fun load(context: Context): List<RecentMedia> = withContext(Dispatchers.IO) {
        val columns = arrayOf(MediaStore.Files.FileColumns._ID, MediaStore.Files.FileColumns.MEDIA_TYPE, "duration")
        val image = MediaStore.Files.FileColumns.MEDIA_TYPE_IMAGE
        val video = MediaStore.Files.FileColumns.MEDIA_TYPE_VIDEO
        val found = mutableListOf<RecentMedia>()
        runCatching {
            context.contentResolver.query(
                MediaStore.Files.getContentUri("external"),
                columns,
                "${MediaStore.Files.FileColumns.MEDIA_TYPE} IN ($image, $video)",
                null,
                "${MediaStore.Files.FileColumns.DATE_ADDED} DESC, ${MediaStore.Files.FileColumns._ID} DESC",
            )?.use { rows ->
                while (rows.moveToNext() && found.size < MOST) {
                    val id = rows.getLong(0)
                    val isVideo = rows.getInt(1) == video
                    val table = if (isVideo) MediaStore.Video.Media.EXTERNAL_CONTENT_URI else MediaStore.Images.Media.EXTERNAL_CONTENT_URI
                    found += RecentMedia(id, ContentUris.withAppendedId(table, id), isVideo, rows.getLong(2))
                }
            }
        }
        found
    }

    fun keptThumbnail(media: RecentMedia): Bitmap? = kept[media.uri]

    suspend fun thumbnail(context: Context, media: RecentMedia, side: Int): Bitmap? = kept[media.uri] ?: withContext(loading) {
        runCatching {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                context.contentResolver.loadThumbnail(media.uri, Size(side, side), null)
            } else {
                @Suppress("DEPRECATION")
                if (media.video) {
                    MediaStore.Video.Thumbnails.getThumbnail(context.contentResolver, media.id, MediaStore.Video.Thumbnails.MINI_KIND, null)
                } else {
                    MediaStore.Images.Thumbnails.getThumbnail(context.contentResolver, media.id, MediaStore.Images.Thumbnails.MINI_KIND, null)
                }
            }
        }.getOrNull()?.also { kept.put(media.uri, it) }
    }
}
