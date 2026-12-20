package io.genesisx.app.autofill

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.annotation.RequiresApi
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Text
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.credentials.CreatePublicKeyCredentialRequest
import androidx.credentials.CreatePublicKeyCredentialResponse
import androidx.credentials.GetCredentialResponse
import androidx.credentials.GetPublicKeyCredentialOption
import androidx.credentials.PublicKeyCredential
import androidx.credentials.exceptions.CreateCredentialUnknownException
import androidx.credentials.exceptions.GetCredentialUnknownException
import androidx.credentials.provider.CallingAppInfo
import androidx.credentials.provider.PendingIntentHandler
import io.genesisx.app.core.B64URL
import io.genesisx.app.core.GXJson
import io.genesisx.app.core.L
import io.genesisx.app.core.assertPasskey
import io.genesisx.app.core.registerPasskey
import io.genesisx.app.core.t
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.GXTheme
import io.genesisx.app.ui.PrimaryButton
import io.genesisx.app.ui.sans
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import kotlinx.coroutines.launch
import java.security.MessageDigest

/** Signs a sign-in with a vault passkey, makes a new one, or opens the vault first when it is locked. */
@RequiresApi(34)
class PasskeyActivity : ComponentActivity() {
    companion object {
        const val MODE_GET = "get"
        const val MODE_CREATE = "create"
        const val MODE_UNLOCK = "unlock"
        private const val EXTRA_MODE = "gx.mode"
        private const val EXTRA_PASSKEY = "gx.passkey"

        fun pending(c: Context, mode: String, passkey: String?, code: Int): PendingIntent =
            PendingIntent.getActivity(c, code, Intent(c, PasskeyActivity::class.java).putExtra(EXTRA_MODE, mode).putExtra(EXTRA_PASSKEY, passkey),
                PendingIntent.FLAG_MUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)

        private fun sha256(b: ByteArray): ByteArray = MessageDigest.getInstance("SHA-256").digest(b)

        /** Where the request comes from, as WebAuthn names it: a browser passes its own client data; an app is its signing key. */
        fun origin(app: CallingAppInfo): String {
            val cert = app.signingInfo.apkContentsSigners.firstOrNull()?.toByteArray() ?: return "android:apk-key-hash:"
            return "android:apk-key-hash:" + B64URL.encode(sha256(cert))
        }

        /** The client data, made here when the caller (an app) did not pass its hash. */
        fun clientData(type: String, challenge: String, app: CallingAppInfo): ByteArray = buildJsonObject {
            put("type", type); put("challenge", challenge); put("origin", origin(app)); put("androidPackageName", app.packageName)
        }.toString().encodeToByteArray()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        L.init(this)
        io.genesisx.app.ui.toastContext = applicationContext
        val mode = intent.getStringExtra(EXTRA_MODE)
        setContent {
            GXTheme {
                VaultGate(onClose = { fail(mode, "cancelled"); finish() }) { client, org, items ->
                    var error by remember { mutableStateOf<String?>(null) }
                    when (mode) {
                        MODE_UNLOCK -> LaunchedEffect(Unit) {
                            val req = PendingIntentHandler.retrieveBeginGetCredentialRequest(intent)
                            if (req == null) { finish(); return@LaunchedEffect }
                            PendingIntentHandler.setBeginGetCredentialResponse(intent, PasskeyProviderService.entries(this@PasskeyActivity, req, items))
                            setResult(RESULT_OK, intent); finish()
                        }
                        MODE_GET -> LaunchedEffect(Unit) {
                            try { signIn(client, intent.getStringExtra(EXTRA_PASSKEY)!!) } catch (e: Exception) { error = e.message; fail(mode, e.message) }
                        }
                        MODE_CREATE -> {
                            val req = remember { PendingIntentHandler.retrieveProviderCreateCredentialRequest(intent) }
                            val pk = req?.callingRequest as? CreatePublicKeyCredentialRequest
                            val o = remember { pk?.let { runCatching { GXJson.parseToJsonElement(it.requestJson) as JsonObject }.getOrNull() } }
                            val rp = ((o?.get("rp") as? JsonObject)?.get("id") as? JsonPrimitive)?.contentOrNull
                            val user = o?.get("user") as? JsonObject
                            val name = (user?.get("name") as? JsonPrimitive)?.contentOrNull ?: ""
                            var busy by remember { mutableStateOf(false) }
                            val scope = rememberCoroutineScope()
                            Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                                Text(t("ios.autofill.saveTo"), style = sans(16.sp))
                                Text(listOfNotNull(rp, name.ifEmpty { null }).joinToString(" · "), style = sans(14.sp, color = GX.text2))
                                error?.let { Text(it, style = sans(13.sp, color = GX.err)) }
                                PrimaryButton(t("ios.autofill.save"), Modifier.fillMaxWidth(), enabled = rp != null && req != null, busy = busy) {
                                    busy = true
                                    scope.launch {
                                        try { create(client, org, req!!.callingAppInfo, pk!!, o!!) } catch (e: Exception) { error = e.message; busy = false }
                                    }
                                }
                            }
                        }
                    }
                    error?.takeIf { mode != MODE_CREATE }?.let { Text(it, style = sans(14.sp, color = GX.err)) }
                }
            }
        }
    }

    private fun fail(mode: String?, message: String?) {
        val i = Intent()
        when (mode) {
            MODE_GET -> PendingIntentHandler.setGetCredentialException(i, GetCredentialUnknownException(message))
            MODE_CREATE -> PendingIntentHandler.setCreateCredentialException(i, CreateCredentialUnknownException(message))
            else -> {}
        }
        setResult(RESULT_OK, i)
    }

    private suspend fun signIn(client: io.genesisx.app.core.GXClient, passkey: String) {
        val req = PendingIntentHandler.retrieveProviderGetCredentialRequest(intent) ?: error("no request")
        val opt = req.credentialOptions.filterIsInstance<GetPublicKeyCredentialOption>().firstOrNull() ?: error("no passkey request")
        val o = GXJson.parseToJsonElement(opt.requestJson) as JsonObject
        val challenge = (o["challenge"] as? JsonPrimitive)?.contentOrNull ?: error("no challenge")
        val rp = (o["rpId"] as? JsonPrimitive)?.contentOrNull
        val data = if (opt.clientDataHash == null) clientData("webauthn.get", challenge, req.callingAppInfo) else null
        val hash = opt.clientDataHash ?: sha256(data!!)
        val a = client.assertPasskey(passkey, hash, rp)
        val json = buildJsonObject {
            put("id", a.credential_id); put("rawId", a.credential_id); put("type", "public-key"); put("authenticatorAttachment", "platform")
            putJsonObject("response") {
                // A browser that passed its hash keeps its own client data.
                put("clientDataJSON", data?.let(B64URL::encode) ?: "")
                put("authenticatorData", a.authenticator_data); put("signature", a.signature); put("userHandle", a.user_handle)
            }
            putJsonObject("clientExtensionResults") {}
        }
        val result = Intent()
        PendingIntentHandler.setGetCredentialResponse(result, GetCredentialResponse(PublicKeyCredential(json.toString())))
        setResult(RESULT_OK, result)
        finish()
    }

    private suspend fun create(client: io.genesisx.app.core.GXClient, org: String, app: CallingAppInfo, pk: CreatePublicKeyCredentialRequest, o: JsonObject) {
        val rp = ((o["rp"] as? JsonObject)?.get("id") as? JsonPrimitive)?.contentOrNull ?: error("no rp.id")
        val user = o["user"] as? JsonObject ?: error("no user")
        val handle = B64URL.decode((user["id"] as? JsonPrimitive)?.contentOrNull ?: "") ?: error("bad user.id")
        val challenge = (o["challenge"] as? JsonPrimitive)?.contentOrNull ?: error("no challenge")
        val data = if (pk.clientDataHash == null) clientData("webauthn.create", challenge, app) else null
        val hash = pk.clientDataHash ?: sha256(data!!)
        val r = client.registerPasskey(org, rp, (user["name"] as? JsonPrimitive)?.contentOrNull ?: "", (user["displayName"] as? JsonPrimitive)?.contentOrNull ?: "", handle, hash)
        val json = buildJsonObject {
            put("id", r.credential_id); put("rawId", r.credential_id); put("type", "public-key"); put("authenticatorAttachment", "platform")
            putJsonObject("response") {
                put("clientDataJSON", data?.let(B64URL::encode) ?: "")
                put("attestationObject", r.attestation_object); put("authenticatorData", r.authenticator_data)
                put("transports", JsonArray(listOf(JsonPrimitive("internal"), JsonPrimitive("hybrid"))))
            }
            putJsonObject("clientExtensionResults") { putJsonObject("credProps") { put("rk", true) } }
        }
        val result = Intent()
        PendingIntentHandler.setCreateCredentialResponse(result, CreatePublicKeyCredentialResponse(json.toString()))
        setResult(RESULT_OK, result)
        finish()
    }
}
