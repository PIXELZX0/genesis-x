@file:Suppress("PropertyName")

package io.genesisx.app.core

import android.util.Base64
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import java.security.SecureRandom

/** A passkey kept in the vault. The vault is the authenticator: the private key never leaves the server. */
@Serializable
data class VaultPasskey(
    val id: String,
    val rp_id: String,
    val credential_id: String,
    val user_handle: String = "",
    val user_name: String = "",
    val display_name: String = "",
    val created_at: String = "",
    val last_used_at: String? = null,
)

/** A login or API key in the vault, without its secrets (those come from `reveal`). */
@Serializable
data class VaultItem(
    val id: String,
    /** `login` or `api_key`. */
    val kind: String,
    val name: String,
    val username: String? = null,
    val sites: List<String>? = null,
    val env_name: String? = null,
    val has_secret: Boolean? = null,
    val has_totp: Boolean? = null,
    val notes: String? = null,
    /** `personal`, `team` or `org`. */
    val scope: String = "personal",
    val team_id: String? = null,
    val team_name: String? = null,
    val created_by: String? = null,
    val created_at: String? = null,
    val last_used_at: String? = null,
    val can_manage: Boolean = false,
    val passkeys: List<VaultPasskey>? = null,
    val agents: List<NamedRef>? = null,
    /** Given to an agent, but someone else's personal item: only its name shows. */
    val hidden: Boolean? = null,
) {
    val isLogin get() = kind == "login"

    /** Whether this login belongs to a host (the host itself or a subdomain of a site). */
    fun matches(host: String): Boolean = (sites ?: emptyList()).any { Vault.siteMatches(host.lowercase(), it) }
}

@Serializable data class VaultSecret(val secret: String)

@Serializable data class VaultCode(val code: String, val expires_in: Int = 30, val period: Int = 30)

@Serializable data class VaultLockState(val unlocked: Boolean, val expires_at: String? = null, val minutes: Int = 15, val passkeys: Boolean? = null)

/** A sign-in the vault signed with a passkey. */
@Serializable
data class PasskeyAssertion(
    val credential_id: String,
    val user_handle: String,
    val rp_id: String,
    val user_name: String = "",
    val authenticator_data: String,
    val signature: String,
)

object Vault {
    /** Whether a page on `host` belongs to `site`: the same host, or a subdomain of it. */
    fun siteMatches(host: String, site: String): Boolean {
        val h = host.lowercase(); val s = site.lowercase()
        return s.isNotEmpty() && (h == s || h.endsWith(".$s"))
    }

    /** The host of a URL ("https://x.com/login") or a bare domain ("x.com"). */
    fun host(of: String): String? {
        val s = if (of.contains("://")) of else "https://$of"
        return runCatching { java.net.URI(s).host?.lowercase() }.getOrNull()
    }

    /** Logins for a web domain or app, best match first: the host itself, then a parent domain. With none, all logins. */
    fun logins(items: List<VaultItem>, hosts: List<String>): List<VaultItem> {
        val logins = items.filter { it.isLogin && it.hidden != true }
        if (hosts.isEmpty()) return logins
        fun rank(i: VaultItem): Int? {
            val sites = (i.sites ?: emptyList()).map { it.lowercase() }
            if (hosts.any { it in sites }) return 0
            if (hosts.any { i.matches(it) }) return 1
            return null
        }
        return logins.mapNotNull { i -> rank(i)?.let { i to it } }.sortedBy { it.second }.map { it.first }
    }

    /** Passkeys for a relying party, limited to the credentials the site allows (none listed allows all). */
    fun passkeys(items: List<VaultItem>, rpId: String, allowed: List<String> = emptyList()): List<Pair<VaultItem, VaultPasskey>> =
        items.flatMap { i -> (i.passkeys ?: emptyList()).map { i to it } }
            .filter { it.second.rp_id.equals(rpId, ignoreCase = true) }
            .filter { allowed.isEmpty() || it.second.credential_id in allowed }
}

object B64URL {
    fun encode(d: ByteArray): String = Base64.encodeToString(d, Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP)
    fun decode(s: String): ByteArray? = runCatching { Base64.decode(s, Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP) }.getOrNull()

    fun random(bytes: Int): String = encode(ByteArray(bytes).also { SecureRandom().nextBytes(it) })
}

suspend fun GXClient.vault(org: String): List<VaultItem> = get("/api/orgs/$org/vault")
suspend fun GXClient.revealSecret(id: String): String = post<VaultSecret>("/api/vault/$id/reveal", mapOf("field" to "secret")).secret
suspend fun GXClient.totpCode(id: String): VaultCode = post("/api/vault/$id/reveal", mapOf("field" to "totp"))
suspend fun GXClient.vaultLock(): VaultLockState = get("/api/vault/lock")
suspend fun GXClient.unlockVault(password: String): VaultLockState = post("/api/vault/unlock", mapOf("password" to password))
suspend fun GXClient.unlockVault(code: String, verifier: String): VaultLockState = post("/api/vault/unlock/code", mapOf("code" to code, "verifier" to verifier))
suspend fun GXClient.lockVault() { post<JsonElement>("/api/vault/lock") }

/** Asks the vault to sign a sign-in with a passkey. */
suspend fun GXClient.assertPasskey(passkey: String, clientDataHash: ByteArray, rpId: String?): PasskeyAssertion =
    post("/api/vault-passkeys/$passkey/assert", mapOf("client_data_hash" to B64URL.encode(clientDataHash), "rp_id" to rpId))

/** A new passkey the vault made, as the platform returns it to the site. */
@Serializable
data class PasskeyRegistration(
    val item_id: String,
    val passkey_id: String,
    val rp_id: String,
    val credential_id: String,
    val attestation_object: String,
    val authenticator_data: String,
)

/** Asks the vault to make a passkey for a site. Without `item`, a new personal login holds it. */
suspend fun GXClient.registerPasskey(org: String, rpId: String, userName: String, displayName: String, userHandle: ByteArray, clientDataHash: ByteArray, item: String? = null): PasskeyRegistration =
    post("/api/orgs/$org/vault/passkeys", mapOf(
        "rp_id" to rpId, "user_name" to userName, "display_name" to displayName, "user_handle" to B64URL.encode(userHandle),
        "client_data_hash" to B64URL.encode(clientDataHash), "item_id" to item,
    ))
