package com.qwantarc.messenger

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.File
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * The key the local database is encrypted with (SQLCipher): 32 random bytes,
 * made the first time and kept sealed by a key in the Android Keystore that
 * never leaves it (in the phone's secure hardware where it has some). The
 * sealed key sits next to the database, out of backups.
 */
object DatabaseKey {
    private const val ALIAS = "messenger-database"
    private const val FILE = "database.key"
    private const val LENGTH = 32
    private const val IV_LENGTH = 12

    @Synchronized
    fun load(context: Context): ByteArray {
        val file = File(context.applicationContext.noBackupFilesDir, FILE)
        if (file.exists()) {
            val stored = file.readBytes()
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, sealer(), GCMParameterSpec(128, stored.copyOfRange(0, IV_LENGTH)))
            return cipher.doFinal(stored.copyOfRange(IV_LENGTH, stored.size)).also {
                check(it.size == LENGTH) { "the database key is damaged" }
            }
        }
        val key = ByteArray(LENGTH).also { SecureRandom().nextBytes(it) }
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, sealer())
        val sealed = cipher.iv + cipher.doFinal(key)
        // Written whole or not at all: a half-written key would lock the database.
        val partial = File(file.parentFile, "$FILE.partial")
        partial.writeBytes(sealed)
        check(partial.renameTo(file)) { "couldn't keep the database key" }
        return key
    }

    private fun sealer(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        generator.init(
            KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }
}
