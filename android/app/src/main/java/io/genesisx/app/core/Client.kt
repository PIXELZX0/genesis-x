package io.genesisx.app.core

import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.serializer
import okhttp3.Call
import okhttp3.Callback
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.BufferedSink
import okio.source
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.util.concurrent.TimeUnit
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException

/** The JSON settings every request and answer uses: the server adds fields over time. */
val GXJson = Json {
    ignoreUnknownKeys = true
    explicitNulls = false
    coerceInputValues = true
    isLenient = true
    encodeDefaults = true
}

/**
 * How the app proves who it is to a server: the session a password sign-in returns
 * (sent as the panel's `gx_session` cookie) or an API key (Bearer).
 */
@Serializable
sealed interface GXAuth {
    @Serializable data class Session(val token: String) : GXAuth
    @Serializable data class ApiKey(val key: String) : GXAuth

    val headers: Map<String, String>
        get() = when (this) {
            is Session -> mapOf("Cookie" to "$SESSION_COOKIE=$token")
            is ApiKey -> mapOf("Authorization" to "Bearer $key")
        }
    val isApiKey: Boolean get() = this is ApiKey
}

const val SESSION_COOKIE = "gx_session"

/** A failed request: the HTTP status and the server's `error` text. Status 0 is no answer at all. */
class GXError(val status: Int, override val message: String) : Exception(message) {
    val isUnauthorized get() = status == 401
    /** The vault needs the person's password or a passkey again (HTTP 423). */
    val isVaultLocked get() = status == 423
    /** The request never got an answer (no network, wrong address, TLS failure). */
    val isNetwork get() = status == 0
}

/** What `/api/auth/options` says about a server before anyone signs in. */
@Serializable
data class ServerOptions(val signup: Boolean = false, val password_reset: Boolean = false, val version: String? = null)

private val JSON_TYPE = "application/json".toMediaType()

/** One OkHttp client for the whole app; requests carry their own credentials, never a cookie jar. */
val sharedHttp: OkHttpClient by lazy {
    OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
        .writeTimeout(30, TimeUnit.SECONDS)
        .pingInterval(25, TimeUnit.SECONDS)
        .build()
}

/** Talks to one Genesis X control plane over HTTP. */
class GXClient(val baseUrl: HttpUrl, val auth: GXAuth?) {
    fun with(auth: GXAuth?) = GXClient(baseUrl, auth)

    /** "gx.acme.io" or "10.0.0.5:8080": the address without scheme, for display. */
    val displayHost: String get() = displayHost(baseUrl)

    fun url(path: String, query: Map<String, String?> = emptyMap()): HttpUrl {
        val b = baseUrl.newBuilder()
        val base = baseUrl.encodedPath.trimEnd('/')
        b.encodedPath(base + path.substringBefore('?'))
        // Paths may carry their own query (as in "/api/x?status=decided").
        path.substringAfter('?', "").takeIf { it.isNotEmpty() }?.split('&')?.forEach {
            val (k, v) = it.split('=', limit = 2).let { p -> p[0] to p.getOrElse(1) { "" } }
            b.addEncodedQueryParameter(k, v)
        }
        query.entries.sortedBy { it.key }.forEach { (k, v) -> if (v != null) b.addQueryParameter(k, v) }
        return b.build()
    }

    fun request(method: String, path: String, query: Map<String, String?> = emptyMap(), body: RequestBody? = null, headers: Map<String, String> = emptyMap()): Request {
        val r = Request.Builder().url(url(path, query)).header("Accept", "application/json")
        val b = body ?: if (method == "GET" || method == "DELETE") null else "{}".toRequestBody(JSON_TYPE)
        r.method(method, b)
        auth?.headers?.forEach { (k, v) -> r.header(k, v) }
        headers.forEach { (k, v) -> r.header(k, v) }
        return r.build()
    }

    /** Sends a request and returns the body and headers of a 2xx answer; anything else throws [GXError]. */
    suspend fun send(method: String, path: String, json: String? = null, query: Map<String, String?> = emptyMap(), timeoutSecs: Long? = null): Pair<ByteArray, Response> {
        val req = request(method, path, query, json?.toRequestBody(JSON_TYPE))
        val client = timeoutSecs?.let { sharedHttp.newBuilder().readTimeout(it, TimeUnit.SECONDS).writeTimeout(it, TimeUnit.SECONDS).build() } ?: sharedHttp
        val resp = client.newCall(req).await()
        val bytes = resp.use { it.body.bytes() }
        if (!resp.isSuccessful) throw error(resp.code, bytes)
        return bytes to resp
    }

    suspend inline fun <reified T> get(path: String, query: Map<String, String?> = emptyMap()): T = decode(send("GET", path, query = query).first)
    suspend inline fun <reified T> post(path: String, body: Any? = null): T = decode(send("POST", path, json = encodeBody(body)).first)
    suspend inline fun <reified T> patch(path: String, body: Any?): T = decode(send("PATCH", path, json = encodeBody(body)).first)
    suspend inline fun <reified T> put(path: String, body: Any?): T = decode(send("PUT", path, json = encodeBody(body)).first)
    suspend inline fun <reified T> delete(path: String): T = decode(send("DELETE", path).first)

    /** Uploads raw bytes (an attachment) and decodes the answer. */
    suspend inline fun <reified T> upload(path: String, query: Map<String, String?>, data: ByteArray, contentType: String): T =
        decode(uploadRaw(path, query, data.toRequestBody(contentType.toMediaType())))

    /** Uploads a stream without reading it into memory (attachments can be hundreds of MB). */
    suspend inline fun <reified T> upload(path: String, query: Map<String, String?>, length: Long, contentType: String, noinline open: () -> InputStream): T =
        decode(uploadRaw(path, query, object : RequestBody() {
            override fun contentType() = contentType.toMediaType()
            override fun contentLength() = length
            override fun writeTo(sink: BufferedSink) { open().source().use { sink.writeAll(it) } }
        }))

    suspend fun uploadRaw(path: String, query: Map<String, String?>, body: RequestBody): ByteArray {
        val req = request("POST", path, query, body)
        val client = sharedHttp.newBuilder().readTimeout(600, TimeUnit.SECONDS).writeTimeout(600, TimeUnit.SECONDS).build()
        val resp = client.newCall(req).await()
        val bytes = resp.use { it.body.bytes() }
        if (!resp.isSuccessful) throw if (resp.code == 413) GXError(413, L.t("android.fileTooLarge")) else error(resp.code, bytes)
        return bytes
    }

    /** Downloads a body as bytes (an attachment, a picture). */
    suspend fun download(path: String): ByteArray = send("GET", path, timeoutSecs = 120).first

    /** Downloads a body straight into a file (large attachments). */
    suspend fun download(path: String, to: File) {
        val client = sharedHttp.newBuilder().readTimeout(600, TimeUnit.SECONDS).build()
        val resp = client.newCall(request("GET", path)).await()
        resp.use {
            if (!it.isSuccessful) throw error(it.code, it.body.bytes())
            to.outputStream().use { out -> it.body.byteStream().copyTo(out) }
        }
    }

    suspend fun getText(path: String): String = send("GET", path).first.decodeToString()

    // ---- Accounts

    suspend fun options(): ServerOptions = get("/api/auth/options")

    /** Signs in with a password and returns the session token the server set as a cookie. */
    suspend fun login(email: String, password: String): String =
        sessionToken(send("POST", "/api/auth/login", json = encodeBody(mapOf("email" to email, "password" to password))).second)

    suspend fun register(email: String, name: String, password: String, invite: String?): String =
        sessionToken(send("POST", "/api/auth/register", json = encodeBody(mapOf("email" to email, "name" to name, "password" to password, "invite" to invite))).second)

    suspend fun resetPassword(token: String, password: String): String =
        sessionToken(send("POST", "/api/auth/password/reset", json = encodeBody(mapOf("token" to token, "password" to password))).second)

    suspend fun forgotPassword(email: String) {
        send("POST", "/api/auth/password/forgot", json = encodeBody(mapOf("email" to email)))
    }

    /** Finishes a sign-in the server's page did with a passkey: trades its code for a session. */
    suspend fun appCodeSession(code: String, verifier: String): String =
        sessionToken(send("POST", "/api/auth/app-code/session", json = encodeBody(mapOf("code" to code, "verifier" to verifier))).second)

    suspend fun logout() {
        runCatching { send("POST", "/api/auth/logout") }
    }

    // ---- WebSockets

    /** A WebSocket at `path` that the caller drives (for connections that also send). */
    fun webSocket(path: String, listener: WebSocketListener): WebSocket {
        val r = Request.Builder().url(url(path).toString().replaceFirst("http", "ws"))
        auth?.headers?.forEach { (k, v) -> r.header(k, v) }
        return sharedHttp.newWebSocket(r.build(), listener)
    }

    /** Opens a WebSocket at `path` and yields its text messages until it closes. */
    fun socket(path: String, query: Map<String, String?> = emptyMap()): Flow<String> = callbackFlow {
        val u = url(path, query).toString().replaceFirst("http", "ws")
        val r = Request.Builder().url(u)
        auth?.headers?.forEach { (k, v) -> r.header(k, v) }
        val ws = sharedHttp.newWebSocket(r.build(), object : WebSocketListener() {
            override fun onMessage(webSocket: WebSocket, text: String) { trySend(text) }
            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) { webSocket.close(1000, null); close() }
            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) { close() }
            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                close(if (response?.code == 401) GXError(401, "unauthorized") else GXError(0, t.message ?: "connection lost"))
            }
        })
        awaitClose { ws.close(1000, null) }
    }

    companion object {
        /**
         * Turns what someone typed ("gx.acme.io", "10.0.0.5:8080", "https://x/") into a base
         * URL. Without a scheme, plain hosts get https and addresses with a port or on the
         * local network get http.
         */
        fun normalize(input: String): HttpUrl? {
            var s = input.trim().trimEnd('/')
            if (s.isEmpty()) return null
            if (!s.contains("://")) {
                val host = s.substringBefore('/')
                val ipv4 = host.split('.').size == 4 && host.all { it.isDigit() || it == '.' || it == ':' }
                val local = host.contains(':') || host.startsWith("localhost") || host.endsWith(".local") || ipv4
                s = (if (local) "http://" else "https://") + s
            }
            val u = s.toHttpUrlOrNull() ?: return null
            return if (u.scheme == "http" || u.scheme == "https") u else null
        }

        fun displayHost(u: HttpUrl): String {
            val default = (u.scheme == "https" && u.port == 443) || (u.scheme == "http" && u.port == 80)
            var s = u.host + if (default) "" else ":${u.port}"
            val p = u.encodedPath
            if (p.isNotEmpty() && p != "/") s += p.trimEnd('/')
            return s
        }

        fun error(status: Int, data: ByteArray): GXError {
            val text = data.decodeToString()
            val msg = runCatching { GXJson.parseToJsonElement(text).jsonObject["error"]?.jsonPrimitive?.content }.getOrNull()
            if (msg != null) return GXError(status, msg)
            return GXError(status, if (text.isBlank() || text.length > 300) "HTTP $status" else text)
        }

        fun sessionToken(resp: Response): String {
            for (h in resp.headers("Set-Cookie")) {
                for (part in h.split(',', ';')) {
                    val kv = part.trim()
                    if (kv.startsWith("$SESSION_COOKIE=")) kv.removePrefix("$SESSION_COOKIE=").takeIf { it.isNotEmpty() }?.let { return it }
                }
            }
            throw GXError(-1, "the server did not start a session")
        }

        inline fun <reified T> decode(bytes: ByteArray): T {
            if (T::class == Unit::class) return Unit as T
            val text = bytes.decodeToString().ifBlank { "null" }
            return try {
                GXJson.decodeFromString(serializer<T>(), text)
            } catch (e: Exception) {
                throw GXError(-1, "unexpected response: ${e.message?.take(200)}")
            }
        }

        /** Request bodies: maps and lists of plain values, JSON elements or @Serializable classes. */
        fun encodeBody(body: Any?): String? = when (body) {
            null -> null
            is String -> body
            is JsonElement -> body.toString()
            else -> toJson(body).toString()
        }

        @Suppress("UNCHECKED_CAST")
        fun toJson(v: Any?): JsonElement = when (v) {
            null -> kotlinx.serialization.json.JsonNull
            is JsonElement -> v
            is String -> kotlinx.serialization.json.JsonPrimitive(v)
            is Number -> kotlinx.serialization.json.JsonPrimitive(v)
            is Boolean -> kotlinx.serialization.json.JsonPrimitive(v)
            is Map<*, *> -> JsonObject(v.entries.associate { (k, x) -> k.toString() to toJson(x) })
            is Iterable<*> -> kotlinx.serialization.json.JsonArray(v.map { toJson(it) })
            is Array<*> -> kotlinx.serialization.json.JsonArray(v.map { toJson(it) })
            else -> GXJson.encodeToJsonElement(serializer(v::class.java) as KSerializer<Any>, v)
        }
    }
}

/** Waits for a call without blocking a thread; cancelling the coroutine cancels the call. */
suspend fun Call.await(): Response = suspendCancellableCoroutine { cont ->
    enqueue(object : Callback {
        override fun onFailure(call: Call, e: IOException) {
            if (!cont.isCancelled) cont.resumeWithException(GXError(0, e.message ?: "no connection"))
        }
        override fun onResponse(call: Call, response: Response) = cont.resume(response)
    })
    cont.invokeOnCancellation { runCatching { cancel() } }
}
