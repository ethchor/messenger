package com.qwantarc.messenger.calls

import io.livekit.android.e2ee.KeyProvider
import livekit.org.webrtc.FrameCryptorFactory
import livekit.org.webrtc.FrameCryptorKeyDerivationAlgorithm
import livekit.org.webrtc.FrameCryptorKeyProvider
import java.security.SecureRandom

/**
 * The keys a call's sound is encrypted with, for LiveKit: one per device and
 * key change, from the core. Every setting is given, never left to LiveKit's
 * default, because every device in a call must use the same ones
 * (docs/CALLS.md, "Media keys"). LiveKit's own provider takes keys as text
 * only, which would change their bytes.
 *
 * Make one only after `LiveKit.create`, which loads the native library.
 */
internal class CallKeys : KeyProvider {
    override val rtcKeyProvider: FrameCryptorKeyProvider = FrameCryptorFactory.createFrameCryptorKeyProvider(
        /* sharedKey = */ false,
        /* ratchetSalt = */ SALT.toByteArray(),
        /* ratchetWindowSize = */ 0,
        // LiveKit plays a frame that ends with these bytes as it is, so its
        // server can add sound of its own. Nobody knows ours, so it can't.
        /* uncryptedMagicBytes = */ ByteArray(32).also { SecureRandom().nextBytes(it) },
        /* failureTolerance = */ -1,
        /* keyRingSize = */ RING,
        // Without a key a frame is dropped, never sent or played as it is.
        /* discardFrameWhenCryptorNotReady = */ true,
        FrameCryptorKeyDerivationAlgorithm.HKDF,
        /* keySizeBits = */ 256,
    )

    /** The index new encryptors start sending with. */
    @Volatile
    var sendingIndex = 0

    fun install(identity: String, index: Int, key: ByteArray) {
        require(key.size == 32) { "a call key is 32 bytes" }
        rtcKeyProvider.setKey(identity, index, key)
    }

    override fun getLatestKeyIndex(participantId: String): Int = sendingIndex

    /** The server's own choice of those bytes: not taken (see above). */
    override fun setSifTrailer(trailer: ByteArray) = Unit

    // Keys come from the core alone: none are shared, set as text, or ratcheted.
    override var enableSharedKey: Boolean
        get() = false
        set(_) = Unit

    override fun setSharedKey(key: String, keyIndex: Int?): Boolean = false
    override fun setKey(key: String, participantId: String?, keyIndex: Int?) = unsupported()
    override fun ratchetSharedKey(keyIndex: Int?): ByteArray = unsupported()
    override fun exportSharedKey(keyIndex: Int?): ByteArray = unsupported()
    override fun ratchetKey(participantId: String, keyIndex: Int?): ByteArray = unsupported()
    override fun exportKey(participantId: String, keyIndex: Int?): ByteArray = unsupported()

    private fun unsupported(): Nothing = throw UnsupportedOperationException("a call's keys come from the core")

    private companion object {
        const val SALT = "LKFrameEncryptionKey"
        const val RING = 16
    }
}
