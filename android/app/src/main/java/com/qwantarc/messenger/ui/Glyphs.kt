package com.qwantarc.messenger.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.dp

/**
 * The app's icons, drawn to look like the iPhone app's: thin round-ended
 * lines, with a filled form where the iPhone uses one (a chosen tab, send,
 * play). Each is named after the iPhone symbol it stands in for.
 */
internal object Glyphs {
    /** chevron.backward */
    val Back = glyph("Back") { line("M15,4.5 L7.5,12 L15,19.5", width = 2.2f) }

    /** chevron.forward */
    val Forward = glyph("Forward") { line("M9,4.5 L16.5,12 L9,19.5", width = 2.4f) }

    /** laptopcomputer.and.iphone */
    val Devices = glyph("Devices") {
        line("M3.5,6.5h11v8h-11z")
        line("M2,17.5h12")
        line("M17,9h4.5v10.5h-4.5z")
    }

    /** person */
    val Person = glyph("Person") {
        line(circle(12f, 8f, 3.8f))
        line("M4.8,20.5c0.6,-3.7 3.4,-6 7.2,-6s6.6,2.3 7.2,6z")
    }

    /** person.3 */
    val Group = glyph("Group") {
        line(circle(12f, 8.3f, 2.9f))
        line("M7,19.5c0.4,-3 2.4,-4.8 5,-4.8s4.6,1.8 5,4.8z")
        line(circle(5.6f, 9.6f, 2.1f))
        line("M1.8,18.2c0.3,-2.2 1.6,-3.5 3.6,-3.5c0.5,0 1,0.1 1.4,0.3")
        line(circle(18.4f, 9.6f, 2.1f))
        line("M22.2,18.2c-0.3,-2.2 -1.6,-3.5 -3.6,-3.5c-0.5,0 -1,0.1 -1.4,0.3")
    }

    /** photo.on.rectangle */
    val Photos = glyph("Photos") {
        line("M8,4.5h11a2,2 0 0 1 2,2v8.5a2,2 0 0 1 -2,2H8a2,2 0 0 1 -2,-2V6.5a2,2 0 0 1 2,-2z")
        line("M6,15.5 10.5,11 14,14.5 16,12.5 21,16.5")
        fill(circle(16.3f, 8.4f, 1.3f))
        line("M3,8.5v9.5a2.5,2.5 0 0 0 2.5,2.5H17")
    }

    /** photo */
    val Photo = glyph("Photo") {
        line("M6.4,4.5h11.2a3.4,3.4 0 0 1 3.4,3.4v8.2a3.4,3.4 0 0 1 -3.4,3.4H6.4a3.4,3.4 0 0 1 -3.4,-3.4V7.9a3.4,3.4 0 0 1 3.4,-3.4z")
        line(circle(8.7f, 9.8f, 1.7f))
        line("M4,17l5,-4.4 3.4,3 3.6,-4 5,5")
    }

    /** video */
    val Video = glyph("Video") {
        line("M4.5,6.5h9a2,2 0 0 1 2,2v7a2,2 0 0 1 -2,2h-9a2,2 0 0 1 -2,-2v-7a2,2 0 0 1 2,-2z")
        line("M15.5,10.5 21.5,7v10l-6,-3.5")
    }

    /** arrow.triangle.2.circlepath.camera */
    val Flip = glyph("Flip") {
        line("M4,10.5V9.2a2,2 0 0 1 2,-2h2l1.3,-2h5.4l1.3,2h2a2,2 0 0 1 2,2v1.3")
        line("M4,13.5v3.8a2,2 0 0 0 2,2h12a2,2 0 0 0 2,-2v-3.8")
        line("M8.6,12.6a3.5,3.5 0 0 1 6.3,-1.2M15.4,12.9a3.5,3.5 0 0 1 -6.3,1.2")
        line("M15.2,9.4v2.2h-2.2M8.8,16.1v-2.2h2.2")
    }

    /** arrowshape.turn.up.left */
    val Reply = glyph("Reply") {
        line("M9.5,5 3.5,11l6,6v-3.6c4.4,0 7.6,1.3 10.5,4.6c-0.8,-5 -3.8,-8.6 -10.5,-9.3z")
    }

    /** bubble.left.and.text.bubble.right */
    val Thread = glyph("Thread") {
        line("M5,8h7.5a2.5,2.5 0 0 1 2.5,2.5v4a2.5,2.5 0 0 1 -2.5,2.5H8.6L5,20V17a2.5,2.5 0 0 1 -2.5,-2.5v-4A2.5,2.5 0 0 1 5,8z")
        line("M9,8V6.5A2.5,2.5 0 0 1 11.5,4H19a2.5,2.5 0 0 1 2.5,2.5v4A2.5,2.5 0 0 1 19,13v3l-3,-3")
        line("M5.6,11.6H11.9M5.6,14H9.6", width = 1.4f)
    }

    /** doc.on.doc */
    val Copy = glyph("Copy") {
        line("M9,7h8.5a2,2 0 0 1 2,2v10a2,2 0 0 1 -2,2H9a2,2 0 0 1 -2,-2V9a2,2 0 0 1 2,-2z")
        line("M16.5,4.6A2,2 0 0 0 14.6,3H6.5a2,2 0 0 0 -2,2v10.1A2,2 0 0 0 6,17")
    }

    /** selection.pin.in.out */
    val SelectText = glyph("SelectText") {
        line("M7.5,6v13.5M16.5,4.5V18")
        fill("M7.5,2.9a2,2 0 1 0 0.01,0zM16.5,17.1a2,2 0 1 0 0.01,0z")
    }

    /** pencil */
    val Pencil = glyph("Pencil") { line("M16.2,4.3a2.1,2.1 0 0 1 3,3L8.4,18.1 4,19.6 5.5,15.2z M14.4,6.1 17.4,9.1") }

    /** trash */
    val Trash = glyph("Trash") {
        line("M4,6.5H20M9.5,6.5V4.8a1,1 0 0 1 1,-1h3a1,1 0 0 1 1,1v1.7")
        line("M6,6.5 7,19.2a1.8,1.8 0 0 0 1.8,1.6h6.4a1.8,1.8 0 0 0 1.8,-1.6L18,6.5")
        line("M10,10.5v6.5M14,10.5v6.5")
    }

    /** pin */
    val Pin = glyph("Pin") {
        line("M9.5,3.5h5l-0.8,5.2 3,3.3H7.3l3,-3.3z")
        line("M12,12V20.5")
    }

    /** archivebox */
    val Archive = glyph("Archive") {
        line("M3.5,5.5h17v4h-17z")
        line("M5,9.5v9a1.5,1.5 0 0 0 1.5,1.5h11a1.5,1.5 0 0 0 1.5,-1.5v-9M10,13h4")
    }

    /** bell.slash */
    val BellSlash = glyph("BellSlash") {
        line("M12,3.4a5.6,5.6 0 0 0 -5.6,5.6v3.6L4.4,16.6H17M17.6,12.6V9A5.6,5.6 0 0 0 9.2,4.2")
        line("M9.8,19.4a2.2,2.2 0 0 0 4.4,0M4,3 20,21")
    }

    /** envelope */
    val Envelope = glyph("Envelope") {
        line("M4.5,5.5h15a1.5,1.5 0 0 1 1.5,1.5v10a1.5,1.5 0 0 1 -1.5,1.5h-15A1.5,1.5 0 0 1 3,17V7a1.5,1.5 0 0 1 1.5,-1.5z")
        line("M3.5,6.5 12,13l8.5,-6.5")
    }

    /** hand.raised */
    val Hand = glyph("Hand") {
        line("M8,12V5.5a1.5,1.5 0 0 1 3,0V11M11,10.5V4a1.5,1.5 0 0 1 3,0v6.5M14,10.5V5.5a1.5,1.5 0 0 1 3,0V14")
        line("M8,11.5 6.6,10a1.6,1.6 0 0 0 -2.3,2.2l3.6,4.6A6,6 0 0 0 12.6,19.5h0.4a4,4 0 0 0 4,-4V12")
    }

    /** eraser */
    val Eraser = glyph("Eraser") {
        line("M14.5,4.5 20,10l-8.5,8.5H7.5L4,15z")
        line("M9.5,9.5l5.5,5.5M11.5,18.5H20")
    }

    /** rectangle.portrait.and.arrow.right */
    val Exit = glyph("Exit") {
        line("M14,4.5H7a1.5,1.5 0 0 0 -1.5,1.5v12A1.5,1.5 0 0 0 7,19.5h7")
        line("M11,12H20.5M17.5,9 20.5,12 17.5,15")
    }

    /** clock */
    val Clock = glyph("Clock") {
        line(circle(12f, 12f, 9f))
        line("M12,6.8V12l3.6,2.2")
    }

    // For the messages that go later, as drawn: each as thick as its size asks for.

    /** clock, in a menu */
    val Later = clock("Later", width = 1.95f)

    /** clock, on the button that sends */
    val ClockBold = clock("ClockBold", width = 2.1f)

    /** clock, in small print */
    val ClockSmall = clock("ClockSmall", width = 2.4f)

    private fun clock(name: String, width: Float) = glyph(name) {
        line(circle(12f, 12f, 8.6f), width)
        line("M12,7.2V12l3.2,2", width)
    }

    /** exclamationmark.triangle, in small print */
    val WarningSmall = glyph("WarningSmall") { line("M12,4.5l8.5,15h-17zM12,10v4.5M12,17.2v0.1", width = 2.2f) }

    /** bell.slash, in a menu and in small print */
    val Silent = glyph("Silent", box = 22f) { line("M5,15.5V10a6,6 0 0 1 9.5,-4.9M17,9.5v6H7M9,18.5a2.2,2.2 0 0 0 4,0M3,3l16,16", width = 1.8f) }

    /** bubble.left */
    val Bubble = glyph("Bubble", box = 22f) {
        line("M4,4.5h14a1.5,1.5 0 0 1 1.5,1.5v8a1.5,1.5 0 0 1 -1.5,1.5h-7l-4,3.5v-3.5H4a1.5,1.5 0 0 1 -1.5,-1.5V6A1.5,1.5 0 0 1 4,4.5z", width = 1.8f)
    }

    /** arrow.turn.down.right */
    val InThread = glyph("InThread") { line("M5,5v6a4,4 0 0 0 4,4h9M14,11l4,4 -4,4", width = 1.95f) }

    /** arrow.up, in a menu */
    val Up = glyph("Up") { line("M12,19V5.5M5.8,11.2 12,5l6.2,6.2", width = 1.95f) }

    /** bookmark */
    val Bookmark = glyph("Bookmark") { line("M7.5,3.5h9A1.5,1.5 0 0 1 18,5v15.5l-6,-4.6 -6,4.6V5a1.5,1.5 0 0 1 1.5,-1.5z") }

    /** bookmark.fill */
    val BookmarkFilled = glyph("BookmarkFilled") { fill("M7.5,3.5h9A1.5,1.5 0 0 1 18,5v15.5l-6,-4.6 -6,4.6V5a1.5,1.5 0 0 1 1.5,-1.5z") }

    /** info.circle */
    val Info = glyph("Info") {
        line(circle(12f, 12f, 9f))
        fill(circle(12f, 7.9f, 1.2f))
        line("M12,11V16.6")
    }

    /** square.and.pencil */
    val Compose = glyph("Compose") {
        line("M11,4.5H6.5A2.5,2.5 0 0 0 4,7v10.5A2.5,2.5 0 0 0 6.5,20H17a2.5,2.5 0 0 0 2.5,-2.5V13")
        line("M18.2,3.7a1.9,1.9 0 0 1 2.7,2.7L12.6,14.7 9,15.6 9.9,12z")
    }

    /** camera */
    val Camera = glyph("Camera") {
        line("M3,8.7A2.4,2.4 0 0 1 5.4,6.3h2.3l1.6,-2.1h5.4l1.6,2.1h2.3A2.4,2.4 0 0 1 21,8.7v8.9a2.4,2.4 0 0 1 -2.4,2.4H5.4A2.4,2.4 0 0 1 3,17.6z")
        line(circle(12f, 13f, 3.6f))
    }

    /** ellipsis */
    val More = glyph("More") {
        fill(circle(5.2f, 12f, 1.9f))
        fill(circle(12f, 12f, 1.9f))
        fill(circle(18.8f, 12f, 1.9f))
    }

    /** bolt.fill */
    val Bolt = glyph("Bolt") { fill(BOLT) }

    /** bolt.slash.fill */
    val BoltSlash = glyph("BoltSlash") {
        fill("M12.9,2.6L9.2,7.2L15.2,13.2L18,9.7H12.4L14.2,3.2C14.4,2.4 13.4,1.9 12.9,2.6z")
        fill("M7.4,9.5L5.4,12C5.1,12.5 5.4,13.1 6,13.1H11L9.3,20.4C9.1,21.2 10.1,21.7 10.6,21L14,16.2z")
        line("M4.2,4.6L19.8,20.2")
    }

    /** bolt.badge.automatic.fill */
    val BoltAuto = glyph("BoltAuto") {
        fill("M10.4,2.6L2.9,12C2.6,12.5 2.9,13.1 3.5,13.1H8.5L6.8,20.4C6.6,21.2 7.6,21.7 8.1,21L15.4,10.8C15.8,10.3 15.4,9.7 14.8,9.7H9.9L11.7,3.2C11.9,2.4 10.9,1.9 10.4,2.6z")
        line("M15.6,20.6L18.4,13.2L21.2,20.6M16.6,18.2H20.2", width = 1.6f)
    }

    /** bubble.left.and.bubble.right */
    val Chats = glyph("Chats") {
        line("M5,8h7.5a2.5,2.5 0 0 1 2.5,2.5v4a2.5,2.5 0 0 1 -2.5,2.5H8.6L5,20V17a2.5,2.5 0 0 1 -2.5,-2.5v-4A2.5,2.5 0 0 1 5,8z")
        line("M9,8V6.5A2.5,2.5 0 0 1 11.5,4H19a2.5,2.5 0 0 1 2.5,2.5v4A2.5,2.5 0 0 1 19,13v3l-3,-3")
    }

    /** bubble.left.and.bubble.right.fill */
    val ChatsFilled = glyph("ChatsFilled") {
        fill("M5,8h7.5a2.5,2.5 0 0 1 2.5,2.5v4a2.5,2.5 0 0 1 -2.5,2.5H8.6L5,20V17a2.5,2.5 0 0 1 -2.5,-2.5v-4A2.5,2.5 0 0 1 5,8z")
        fill("M11.5,3.5H19a3,3 0 0 1 3,3v4a3,3 0 0 1 -2.5,2.95V16.5L16.3,13.5V10.5A3.9,3.9 0 0 0 12.4,6.6H8.6V6.4A2.9,2.9 0 0 1 11.5,3.5z")
    }

    /** map */
    val Map = glyph("Map") {
        line("M3,6.6 9,4.2 15,6.6 21,4.2V17.4L15,19.8 9,17.4 3,19.8z")
        line("M9,4.2V17.4M15,6.6V19.8")
    }

    /** map.fill */
    val MapFilled = glyph("MapFilled") {
        fill("M2.5,6.5 8.3,4.1V17.6L2.5,20z")
        fill("M9.7,4.1 14.3,6V19.9L9.7,18z")
        fill("M15.7,6 21.5,3.6V17.5L15.7,19.9z")
    }

    /** xmark */
    val Close = glyph("Close") { line("M6.5,6.5 17.5,17.5M17.5,6.5 6.5,17.5", width = 2f) }

    /** xmark, large and light: closes a card */
    val Cross = glyph("Cross") { line("M4.6,4.6 19.4,19.4M19.4,4.6 4.6,19.4", width = 2f) }

    /** plus */
    val Plus = glyph("Plus") { line("M12,5V19M5,12H19", width = 2.3f) }

    /** keyboard */
    val Keyboard = glyph("Keyboard") {
        line("M4.7,5.4h14.6a2.7,2.7 0 0 1 2.7,2.7v7.8a2.7,2.7 0 0 1 -2.7,2.7H4.7a2.7,2.7 0 0 1 -2.7,-2.7V8.1a2.7,2.7 0 0 1 2.7,-2.7z", width = 1.9f)
        for (x in listOf(5.8f, 8.9f, 12f, 15.1f, 18.2f)) {
            fill(circle(x, 8.9f, 0.95f))
            fill(circle(x, 12f, 0.95f))
        }
        line("M8.9,15.3h6.2", width = 1.7f)
    }

    /** arrow.up */
    val ArrowUpRight = glyph("ArrowUpRight") { line("M7,17 17,7M8.5,7H17V15.5", width = 2.4f) }
    val ArrowUp = glyph("ArrowUp") { line("M12,19V5.5M6,11.5 12,5.5 18,11.5", width = 2.5f) }

    /** paintpalette.fill */
    val Palette = glyph("Palette") {
        fill(
            "M12,3a9,9 0 0 0 0,18c1.4,0 2,-0.9 2,-1.8c0,-1.3 -1.1,-1.6 -1.1,-2.7c0,-0.9 0.7,-1.5 1.6,-1.5H17a4,4 0 0 0 4,-4C21,6.6 17,3 12,3z" +
                circle(7.6f, 11.2f, 1.4f) + circle(10f, 7.4f, 1.4f) + circle(14.6f, 7.4f, 1.4f),
            evenOdd = true,
        )
    }

    /** eye */
    val Eye = glyph("Eye") {
        line("M3,12c2.2,-4 5.4,-6 9,-6s6.8,2 9,6c-2.2,4 -5.4,6 -9,6s-6.8,-2 -9,-6z")
        line(circle(12f, 12f, 2.8f))
    }

    /** eye.slash */
    val EyeSlash = glyph("EyeSlash") {
        line("M3,12c2.2,-4 5.4,-6 9,-6s6.8,2 9,6c-2.2,4 -5.4,6 -9,6s-6.8,-2 -9,-6z")
        line(circle(12f, 12f, 2.8f))
        line("M4.5,4.5 19.5,19.5")
    }

    /** paperclip */
    val Attach = glyph("Attach") {
        line("M19.5,11.6 12.3,18.8a4.8,4.8 0 0 1 -6.8,-6.8L12.9,4.6a3.2,3.2 0 0 1 4.5,4.5L10.1,16.4a1.6,1.6 0 0 1 -2.3,-2.3L14.6,7.3")
    }

    /** mic.fill */
    val Mic = glyph("Mic") {
        fill("M12,2.8a3.2,3.2 0 0 1 3.2,3.2v5.2a3.2,3.2 0 0 1 -6.4,0V6a3.2,3.2 0 0 1 3.2,-3.2z")
        line("M5.6,11a6.4,6.4 0 0 0 12.8,0M12,17.6V21")
    }

    /** mic.slash */
    val MicOff = glyph("MicOff") {
        line("M15.2,9.5V6a3.2,3.2 0 0 0 -6.1,-1.4M8.8,8.8v2.4a3.2,3.2 0 0 0 4.9,2.7")
        line("M5.6,11a6.4,6.4 0 0 0 10.3,5.1M18.4,11a6.3,6.3 0 0 1 -0.7,2.9M12,17.6V21M4,3 20,21")
    }

    /** phone.fill */
    val Phone = glyph("Phone") {
        fill("M6.6,3.2c0.8,-0.3 1.7,0.1 2,0.9l1.3,3c0.3,0.7 0.1,1.5 -0.5,2L8,10.2c1,2.2 2.8,4 5,5l1.1,-1.4c0.5,-0.6 1.3,-0.8 2,-0.5l3,1.3c0.8,0.4 1.2,1.2 0.9,2l-0.8,2.6c-0.2,0.8 -0.9,1.3 -1.7,1.3C9.9,20.5 3.5,14.1 3.5,6.5c0,-0.8 0.5,-1.5 1.3,-1.7z")
    }

    /** phone.down.fill */
    val HangUp = glyph("HangUp") {
        fill("M12,8.6c3.9,0 7.4,1.4 10,3.8c0.6,0.5 0.7,1.4 0.2,2l-1.8,2.3c-0.5,0.6 -1.3,0.8 -2,0.5l-2.8,-1.2c-0.7,-0.3 -1.1,-1 -1.1,-1.7v-1.6c-1.6,-0.5 -3.4,-0.5 -5,0v1.6c0,0.7 -0.4,1.4 -1.1,1.7L5.6,17.2c-0.7,0.3 -1.5,0.1 -2,-0.5l-1.8,-2.3c-0.5,-0.6 -0.4,-1.5 0.2,-2c2.6,-2.4 6.1,-3.8 10,-3.8z")
    }

    /** speaker.wave.2 */
    val Speaker = glyph("Speaker") {
        line("M4,9.5h3.2L11.5,5.5v13L7.2,14.5H4z")
        line("M14.8,9.2a4,4 0 0 1 0,5.6M17.6,6.6a7.6,7.6 0 0 1 0,10.8")
    }

    /** chevron.down */
    val Down = glyph("Down") { line("M4.5,8.5 12,16 19.5,8.5", width = 2.2f) }

    /** arrow.up.circle.fill */
    val Send = glyph("Send") {
        fill(circle(12f, 12f, 10f) + "M12,6.4 17.1,11.5 15.5,13.1 13.2,10.8V17.6H10.8V10.8L8.5,13.1 6.9,11.5z", evenOdd = true)
    }

    /** play.fill */
    val Play = glyph("Play") {
        fill("M8,5.3v13.4c0,0.85 0.93,1.37 1.65,0.92l10.4,-6.7c0.66,-0.42 0.66,-1.4 0,-1.83L9.65,4.38C8.93,3.93 8,4.45 8,5.3z")
    }

    /** pause.fill */
    val Pause = glyph("Pause") {
        fill("M7.2,4.5h2.3a1,1 0 0 1 1,1v13a1,1 0 0 1 -1,1H7.2a1,1 0 0 1 -1,-1v-13a1,1 0 0 1 1,-1z")
        fill("M14.5,4.5h2.3a1,1 0 0 1 1,1v13a1,1 0 0 1 -1,1h-2.3a1,1 0 0 1 -1,-1v-13a1,1 0 0 1 1,-1z")
    }

    /** arrow.down.circle */
    val Download = glyph("Download") {
        line(circle(12f, 12f, 9f))
        line("M12,7.5V16.3M8.2,12.6 12,16.4 15.8,12.6")
    }

    /** doc */
    val Doc = glyph("Doc") {
        line("M7,3h6.6L19,8.4V19a2,2 0 0 1 -2,2H7a2,2 0 0 1 -2,-2V5a2,2 0 0 1 2,-2z")
        line("M13.4,3.2V8.6H18.8")
    }

    /** magnifyingglass */
    val Search = glyph("Search") {
        line(circle(10.5f, 10.5f, 6.5f))
        line("M15.3,15.3 20.5,20.5", width = 2f)
    }

    /** square.and.arrow.up */
    val Share = glyph("Share") {
        line("M8.5,9.5H7.2a2,2 0 0 0 -2,2v7.3a2,2 0 0 0 2,2h9.6a2,2 0 0 0 2,-2v-7.3a2,2 0 0 0 -2,-2H15.5")
        line("M12,2.8V14.5M8.5,6.3 12,2.8 15.5,6.3")
    }

    /** exclamationmark.triangle */
    val Warning = glyph("Warning") {
        line("M10.3,4.3a2,2 0 0 1 3.4,0l7.5,13.1a2,2 0 0 1 -1.7,3H4.5a2,2 0 0 1 -1.7,-3z")
        line("M12,9.4V13.8")
        fill(circle(12f, 16.9f, 1.15f))
    }

    /** checkmark.circle.fill */
    val Checked = glyph("Checked") {
        fill(circle(12f, 12f, 10f) + "M6.9,12.5 8.4,11 10.7,13.3 15.6,8.4 17.1,9.9 10.7,16.3z", evenOdd = true)
    }

    /** indianrupeesign */
    val Rupee = glyph("Rupee") { line("M6.5,4.5h11M6.5,8.8h11M6.5,4.5h3.7a4.2,4.2 0 0 1 0,8.6H6.5l8,6.9", width = 2f) }

    /** indianrupeesign.circle.fill */
    val RupeeFilled = glyph("RupeeFilled") {
        fill(circle(12f, 12f, 10f) + "M7.6,6.2H16.4V7.8H13.9Q14.5,8.4 14.7,9.2H16.4V10.8H14.7Q14.2,13.6 11,13.8L15.2,18H12.9L8.3,13.4V12.2H10.4Q12.6,12.2 13,10.8H7.6V9.2H13Q12.5,7.8 10.4,7.8H7.6z", evenOdd = true)
    }

    /** link */
    val Link = glyph("Link") {
        line("M10,14a4.2,4.2 0 0 0 6,0.3l3,-3a4.2,4.2 0 0 0 -6,-6l-1.4,1.4", width = 2f)
        line("M14,10a4.2,4.2 0 0 0 -6,-0.3l-3,3a4.2,4.2 0 0 0 6,6l1.4,-1.4", width = 2f)
    }

    /** chart.bar.xaxis */
    val Poll = glyph("Poll") {
        line("M6,16v-4M12,16V4.5M18,16V8.5", width = 3f)
        line("M3.5,20h17")
    }

    /** A poll, as small as a letter. */
    val Bars = glyph("Bars") { line("M5,20V11M12,20V4M19,20v-6", width = 3.2f) }

    /** person.crop.circle */
    val Profile = glyph("Profile") {
        line(circle(12f, 12f, 9.5f))
        line(circle(12f, 10f, 3.3f))
        line("M6.1,18.9c1.3,-2.3 3.4,-3.6 5.9,-3.6s4.6,1.3 5.9,3.6")
    }

    /** person.2.fill */
    val People = glyph("People") {
        fill(circle(9f, 8.2f, 3.4f))
        fill("M2.5,19.5c0,-3.5 2.9,-5.7 6.5,-5.7s6.5,2.2 6.5,5.7z")
        fill(circle(16.6f, 8.8f, 2.7f))
        fill("M16.9,19.5c0,-1.9 -0.6,-3.4 -1.7,-4.6c0.5,-0.15 1,-0.2 1.6,-0.2c2.9,0 4.9,1.8 4.9,4.8z")
    }

    /** key */
    val Key = glyph("Key") {
        line(circle(7.8f, 12f, 4.3f))
        line("M12.1,12H21V15.2M17.6,12V14.6")
    }

    /** lock */
    val Lock = glyph("Lock") {
        line("M6.6,10.6h10.8a1.6,1.6 0 0 1 1.6,1.6v7.2a1.6,1.6 0 0 1 -1.6,1.6H6.6A1.6,1.6 0 0 1 5,19.4V12.2a1.6,1.6 0 0 1 1.6,-1.6z")
        line("M8,10.6V7.5a4,4 0 0 1 8,0v3.1")
    }

    /** bell */
    val Bell = glyph("Bell") {
        line("M12,3.4a5.6,5.6 0 0 0 -5.6,5.6v3.6L4.4,16.6H19.6L17.6,12.6V9A5.6,5.6 0 0 0 12,3.4z")
        line("M9.8,19.4a2.2,2.2 0 0 0 4.4,0")
    }

    /** location.fill */
    val Location = glyph("Location") { fill("M20.6,3.4 3.8,10.9a0.6,0.6 0 0 0 0.1,1.1l7,1.1 1.1,7a0.6,0.6 0 0 0 1.1,0.1z") }

    /** arrow.triangle.turn.up.right.circle.fill */
    val Directions = glyph("Directions") {
        fill(
            circle(12f, 12f, 10f) + "M7.6,16.8V12.4a2,2 0 0 1 2,-2h4.2V7.8l3.8,3.6 -3.8,3.6v-2.5H9.9v4.3z",
            evenOdd = true,
        )
    }

    /** face.smiling */
    val Smile = glyph("Smile") {
        line(circle(12f, 12f, 9f))
        fill(circle(9f, 10f, 1.15f))
        fill(circle(15f, 10f, 1.15f))
        line("M8.3,14.2a4.4,4.4 0 0 0 7.4,0")
    }

    /** sparkles */
    val Sparkles = glyph("Sparkles") {
        fill("M9.6,4.2C10.4,8.8 12.6,11 17.2,11.8C12.6,12.6 10.4,14.8 9.6,19.4C8.8,14.8 6.6,12.6 2,11.8C6.6,11 8.8,8.8 9.6,4.2z")
        fill("M18.2,2.6C18.6,4.7 19.5,5.6 21.6,6C19.5,6.4 18.6,7.3 18.2,9.4C17.8,7.3 16.9,6.4 14.8,6C16.9,5.6 17.8,4.7 18.2,2.6z")
        fill("M18.4,15.4C18.7,17.1 19.5,17.9 21.2,18.2C19.5,18.5 18.7,19.3 18.4,21C18.1,19.3 17.3,18.5 15.6,18.2C17.3,17.9 18.1,17.1 18.4,15.4z")
    }

    private class Builder(val b: ImageVector.Builder) {
        fun line(path: String, width: Float = 1.7f) {
            b.addPath(
                pathData = PathParser().parsePathString(path).toNodes(),
                stroke = SolidColor(Color.Black),
                strokeLineWidth = width,
                strokeLineCap = StrokeCap.Round,
                strokeLineJoin = StrokeJoin.Round,
            )
        }

        fun fill(path: String, evenOdd: Boolean = false) {
            b.addPath(
                pathData = PathParser().parsePathString(path).toNodes(),
                fill = SolidColor(Color.Black),
                pathFillType = if (evenOdd) PathFillType.EvenOdd else PathFillType.NonZero,
            )
        }
    }

    private const val BOLT =
        "M12.9,2.6L5.4,12C5.1,12.5 5.4,13.1 6,13.1H11L9.3,20.4C9.1,21.2 10.1,21.7 10.6,21L17.9,10.8C18.3,10.3 17.9,9.7 17.3,9.7H12.4L14.2,3.2C14.4,2.4 13.4,1.9 12.9,2.6z"

    private fun circle(cx: Float, cy: Float, r: Float) =
        "M${cx - r},${cy}a$r,$r 0 1 0 ${2 * r},0a$r,$r 0 1 0 ${-2 * r},0z"

    private fun glyph(name: String, box: Float = 24f, draw: Builder.() -> Unit): ImageVector {
        val b = ImageVector.Builder(name = name, defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = box, viewportHeight = box)
        Builder(b).draw()
        return b.build()
    }
}
