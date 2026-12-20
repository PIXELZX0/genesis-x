package io.genesisx.app.core

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import java.security.KeyStore
import java.util.UUID
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** A control plane the app knows. Secrets are kept by [Secrets], not here. */
@Serializable
data class SavedServer(
    val id: String = UUID.randomUUID().toString(),
    val url: String,
    /** "yuchan · Acme", once signed in. */
    val label: String? = null,
    val lastUsed: Long = System.currentTimeMillis(),
    val orgId: String? = null,
) {
    val host: String get() = GXClient.normalize(url)?.let(GXClient::displayHost) ?: url
}

/**
 * Credentials, one per saved server, sealed with an AES key that never leaves the Android
 * Keystore (the Keychain's place on iOS). They are not in backups: the key stays on the device.
 */
object Secrets {
    private const val KEY = "io.genesisx.app.auth"
    private lateinit var prefs: android.content.SharedPreferences

    fun init(context: Context) {
        prefs = context.getSharedPreferences("gx.secrets", Context.MODE_PRIVATE)
    }

    private fun key(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getEntry(KEY, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val g = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        g.init(
            KeyGenParameterSpec.Builder(KEY, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return g.generateKey()
    }

    fun save(auth: GXAuth, server: String) {
        val c = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.ENCRYPT_MODE, key()) }
        val sealed = c.iv + c.doFinal(GXJson.encodeToString(GXAuth.serializer(), auth).encodeToByteArray())
        prefs.edit().putString(server, Base64.encodeToString(sealed, Base64.NO_WRAP)).apply()
    }

    fun load(server: String): GXAuth? = runCatching {
        val sealed = Base64.decode(prefs.getString(server, null) ?: return null, Base64.NO_WRAP)
        val c = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, sealed, 0, 12)) }
        GXJson.decodeFromString(GXAuth.serializer(), c.doFinal(sealed, 12, sealed.size - 12).decodeToString())
    }.getOrNull()

    fun delete(server: String) = prefs.edit().remove(server).apply()
}

/** The saved servers and which one was used last. */
object Servers {
    private lateinit var prefs: android.content.SharedPreferences
    private const val LIST = "gx.servers"
    private const val LAST = "gx.lastServer"
    private val listSer = ListSerializer(SavedServer.serializer())

    fun init(context: Context) {
        prefs = context.getSharedPreferences("gx", Context.MODE_PRIVATE)
    }

    fun all(): List<SavedServer> = runCatching { GXJson.decodeFromString(listSer, prefs.getString(LIST, "[]")!!) }.getOrDefault(emptyList()).sortedByDescending { it.lastUsed }

    fun save(list: List<SavedServer>) = prefs.edit().putString(LIST, GXJson.encodeToString(listSer, list)).apply()

    var last: String?
        get() = prefs.getString(LAST, null)
        set(v) = prefs.edit().apply { if (v == null) remove(LAST) else putString(LAST, v) }.apply()

    /** The server and organization widgets and autofill use: the one the app is on. */
    fun shared(): Triple<SavedServer, GXAuth, String>? {
        val id = last ?: return null
        val s = all().firstOrNull { it.id == id } ?: return null
        val auth = Secrets.load(id) ?: return null
        val org = s.orgId ?: return null
        return Triple(s, auth, org)
    }

    /** A client for [shared], for widgets and autofill. */
    fun sharedClient(): Pair<GXClient, String>? {
        val (s, auth, org) = shared() ?: return null
        val url = GXClient.normalize(s.url) ?: return null
        return GXClient(url, auth) to org
    }
}
