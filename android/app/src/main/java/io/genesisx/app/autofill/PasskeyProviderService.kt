package io.genesisx.app.autofill

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.CancellationSignal
import android.os.OutcomeReceiver
import androidx.annotation.RequiresApi
import androidx.credentials.exceptions.ClearCredentialException
import androidx.credentials.exceptions.CreateCredentialException
import androidx.credentials.exceptions.CreateCredentialUnknownException
import androidx.credentials.exceptions.GetCredentialException
import androidx.credentials.exceptions.GetCredentialUnknownException
import androidx.credentials.provider.AuthenticationAction
import androidx.credentials.provider.BeginCreateCredentialRequest
import androidx.credentials.provider.BeginCreateCredentialResponse
import androidx.credentials.provider.BeginCreatePublicKeyCredentialRequest
import androidx.credentials.provider.BeginGetCredentialRequest
import androidx.credentials.provider.BeginGetCredentialResponse
import androidx.credentials.provider.BeginGetPublicKeyCredentialOption
import androidx.credentials.provider.CreateEntry
import androidx.credentials.provider.CredentialEntry
import androidx.credentials.provider.CredentialProviderService
import androidx.credentials.provider.ProviderClearCredentialStateRequest
import androidx.credentials.provider.PublicKeyCredentialEntry
import io.genesisx.app.R
import io.genesisx.app.core.GXError
import io.genesisx.app.core.GXJson
import io.genesisx.app.core.Servers
import io.genesisx.app.core.Vault
import io.genesisx.app.core.VaultItem
import io.genesisx.app.core.vault
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

/**
 * Offers the vault's passkeys to Credential Manager (Android 14 and later), and makes new ones
 * in the vault. The vault is the authenticator: the private key stays on the server, which
 * signs each sign-in ([PasskeyActivity] asks it to).
 */
@RequiresApi(34)
class PasskeyProviderService : CredentialProviderService() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)

    override fun onBeginGetCredentialRequest(request: BeginGetCredentialRequest, cancellationSignal: CancellationSignal, callback: OutcomeReceiver<BeginGetCredentialResponse, GetCredentialException>) {
        val (client, org) = Servers.sharedClient() ?: return callback.onResult(BeginGetCredentialResponse())
        val job = scope.launch {
            try {
                callback.onResult(entries(this@PasskeyProviderService, request, client.vault(org)))
            } catch (e: GXError) {
                if (e.isVaultLocked) {
                    // Locked: one action that opens it, then lists what it has.
                    val pi = PasskeyActivity.pending(this@PasskeyProviderService, PasskeyActivity.MODE_UNLOCK, null, 0)
                    callback.onResult(BeginGetCredentialResponse.Builder().addAuthenticationAction(AuthenticationAction(getString(R.string.passkeys_unlock), pi)).build())
                } else callback.onError(GetCredentialUnknownException(e.message))
            } catch (e: Exception) {
                callback.onError(GetCredentialUnknownException(e.message))
            }
        }
        cancellationSignal.setOnCancelListener { job.cancel() }
    }

    override fun onBeginCreateCredentialRequest(request: BeginCreateCredentialRequest, cancellationSignal: CancellationSignal, callback: OutcomeReceiver<BeginCreateCredentialResponse, CreateCredentialException>) {
        if (request !is BeginCreatePublicKeyCredentialRequest) return callback.onError(CreateCredentialUnknownException("only passkeys"))
        val shared = Servers.shared() ?: return callback.onError(CreateCredentialUnknownException("Genesis X is signed out"))
        val pi = PasskeyActivity.pending(this, PasskeyActivity.MODE_CREATE, null, 1)
        val entry = CreateEntry.Builder(shared.first.label ?: shared.first.host, pi).setDescription(getString(R.string.passkeys_create)).build()
        callback.onResult(BeginCreateCredentialResponse.Builder().addCreateEntry(entry).build())
    }

    override fun onClearCredentialStateRequest(request: ProviderClearCredentialStateRequest, cancellationSignal: CancellationSignal, callback: OutcomeReceiver<Void?, ClearCredentialException>) {
        callback.onResult(null)
    }

    companion object {
        /** The vault's passkeys for each passkey option in the request. */
        fun entries(c: Context, request: BeginGetCredentialRequest, items: List<VaultItem>): BeginGetCredentialResponse {
            val out = mutableListOf<CredentialEntry>()
            var code = 10
            for (opt in request.beginGetCredentialOptions) {
                if (opt !is BeginGetPublicKeyCredentialOption) continue
                val req = runCatching { GXJson.parseToJsonElement(opt.requestJson) as JsonObject }.getOrNull() ?: continue
                val rp = (req["rpId"] as? JsonPrimitive)?.contentOrNull ?: continue
                val allowed = (req["allowCredentials"] as? JsonArray)?.mapNotNull { ((it as? JsonObject)?.get("id") as? JsonPrimitive)?.contentOrNull } ?: emptyList()
                for ((item, key) in Vault.passkeys(items, rp, allowed)) {
                    val pi = PasskeyActivity.pending(c, PasskeyActivity.MODE_GET, key.id, code++)
                    out += PublicKeyCredentialEntry.Builder(c, key.user_name.ifEmpty { item.username ?: item.name }, pi, opt)
                        .setDisplayName(key.display_name.ifEmpty { item.name }).build()
                }
            }
            return BeginGetCredentialResponse.Builder().setCredentialEntries(out).build()
        }
    }
}

@Suppress("unused") private fun Intent.mutable(c: Context, code: Int) = PendingIntent.getActivity(c, code, this, PendingIntent.FLAG_MUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
