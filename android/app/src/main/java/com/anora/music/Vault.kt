package com.anora.music

import android.content.Context
import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.annotation.Keep
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Where the sign-ins are kept: locked with a key that never leaves the phone. Rust asks for them (`android.rs`). */
object Vault {
    private const val KEY = "anora"
    private const val LOCK = "AES/GCM/NoPadding"
    lateinit var saved: SharedPreferences

    fun open(context: Context) { saved = context.getSharedPreferences("vault", Context.MODE_PRIVATE) }

    /** Reads, or with a value saves it; an empty one is deleted. Null: nothing there. */
    @Keep @JvmStatic fun ask(name: String, value: String?): String? {
        if (value == null) return saved.getString(name, null)?.let { runCatching { unlock(it) }.getOrNull() }
        val edit = saved.edit()
        if (value.isEmpty()) edit.remove(name) else edit.putString(name, lock(value))
        check(edit.commit()) { "Couldn't save the sign-in" }
        return ""
    }

    private val key: SecretKey
        get() = KeyStore.getInstance("AndroidKeyStore").run {
            load(null)
            getKey(KEY, null) as? SecretKey ?: KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
                init(
                    KeyGenParameterSpec.Builder(KEY, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                        .build(),
                )
                generateKey()
            }
        }

    private fun lock(value: String): String {
        val cipher = Cipher.getInstance(LOCK).apply { init(Cipher.ENCRYPT_MODE, key) }
        return Base64.encodeToString(cipher.iv + cipher.doFinal(value.toByteArray()), Base64.NO_WRAP)
    }

    private fun unlock(value: String): String {
        val bytes = Base64.decode(value, Base64.NO_WRAP)
        val cipher = Cipher.getInstance(LOCK).apply { init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, bytes, 0, 12)) }
        return String(cipher.doFinal(bytes, 12, bytes.size - 12))
    }
}
