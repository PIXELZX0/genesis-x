package io.genesisx.app.core

import android.content.Context
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.net.toUri
import io.genesisx.app.widgets.Widgets
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import okhttp3.HttpUrl
import java.security.MessageDigest

/** The oldest server release the app is written against. */
const val MINIMUM_SERVER_VERSION = "0.3.0"

/** What an agent looks like: one of the characters, in its own colour or another. */
data class CharacterLook(val id: String, val color: String? = null)

/** Which server the app is on, who is signed in, and in which organization. A port of the iOS AppModel. */
class AppModel(private val context: Context) {
    sealed interface Phase {
        data object Launching : Phase
        data object Connect : Phase
        data class SignIn(val url: HttpUrl, val options: ServerOptions) : Phase
        data object Ready : Phase
    }

    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    var phase by mutableStateOf<Phase>(Phase.Launching); private set
    var servers by mutableStateOf(Servers.all()); private set
    var current by mutableStateOf<SavedServer?>(null); private set
    var client by mutableStateOf<GXClient?>(null); private set
    var me by mutableStateOf<Me?>(null); private set
    var orgId by mutableStateOf<String?>(null); private set
    /** Approvals waiting for the signed-in person, for badges. */
    var pendingApprovals by mutableIntStateOf(0)
    /** Chats with people, newest first, for the chat list and badges. */
    var rooms by mutableStateOf<List<Room>>(emptyList()); private set
    /** The character of each agent, for lists that know an agent only by its id. */
    val characters = mutableStateMapOf<String, CharacterLook>()
    /** The organization's agents by name, for messages that name an agent. */
    val agentIds = mutableStateMapOf<String, String>()
    /** Bumped for a room on each of its events, so an open room fetches what is new. */
    val roomVersions = mutableStateMapOf<String, Int>()
    /** Bumped when the language changes, so every screen redraws. */
    var lang by mutableStateOf(L.current); private set
    /** Set when a session expired, to explain why sign-in shows again. */
    var notice by mutableStateOf<String?>(null)
    /** Whether the vault is open for this sign-in (null until asked). */
    var vaultOpen by mutableStateOf<Boolean?>(null)
    /** A genesisx:// link that asked for a screen (from a widget), for the main screen to open. */
    var pendingLink by mutableStateOf<Uri?>(null)

    val unreadRooms get() = rooms.sumOf { it.unread }

    /** The signed-in client. Only screens shown in the Ready phase use it. */
    val api: GXClient get() = client!!
    val org: Me.Org? get() = me?.orgs?.firstOrNull { it.id == orgId } ?: me?.orgs?.firstOrNull()
    val isAdmin get() = org?.isAdmin ?: false
    val usesApiKey get() = client?.auth?.isApiKey ?: false

    private var follow: Job? = null

    private fun upsert(s: SavedServer) {
        servers = listOf(s) + servers.filterNot { it.id == s.id }
        Servers.save(servers)
    }

    // ---- Launch and connect

    /** Opens the last server used, if its credentials still work. */
    fun launch() = scope.launch {
        val id = Servers.last
        val s = servers.firstOrNull { it.id == id }
        val auth = id?.let(Secrets::load)
        if (s == null || auth == null) { phase = Phase.Connect; return@launch }
        open(s, auth)
    }

    /** Checks that an address is a Genesis X server and returns its sign-in options. */
    suspend fun probe(input: String): Pair<HttpUrl, ServerOptions> {
        val url = GXClient.normalize(input) ?: throw GXError(-1, t("ios.connect.invalid"))
        return try {
            url to GXClient(url, null).options()
        } catch (e: GXError) {
            when {
                e.status == -1 || e.status == 404 -> throw GXError(e.status, t("ios.connect.notGx"))
                e.isNetwork && !input.contains("://") && url.scheme == "https" -> {
                    // Without a scheme, try plain HTTP before giving up.
                    val http = url.newBuilder().scheme("http").port(if (url.port == 443) 80 else url.port).build()
                    runCatching { http to GXClient(http, null).options() }.getOrElse { throw e }
                }
                else -> throw e
            }
        }
    }

    fun showSignIn(url: HttpUrl, options: ServerOptions) { phase = Phase.SignIn(url, options) }
    fun showConnect() { phase = Phase.Connect }

    /** Opens a saved server: signs straight in when its credentials work. */
    suspend fun select(s: SavedServer) {
        Secrets.load(s.id)?.let { auth ->
            open(s, auth)
            if (phase == Phase.Ready) return
        }
        val url = GXClient.normalize(s.url) ?: throw GXError(-1, t("ios.connect.invalid"))
        phase = Phase.SignIn(url, GXClient(url, null).options())
    }

    suspend fun signIn(url: HttpUrl, email: String, password: String) = finishSignIn(url, GXAuth.Session(GXClient(url, null).login(email, password)))
    suspend fun register(url: HttpUrl, email: String, name: String, password: String, invite: String?) =
        finishSignIn(url, GXAuth.Session(GXClient(url, null).register(email, name, password, invite)))
    suspend fun resetPassword(url: HttpUrl, token: String, password: String) = finishSignIn(url, GXAuth.Session(GXClient(url, null).resetPassword(token, password)))
    suspend fun signIn(url: HttpUrl, apiKey: String) = finishSignIn(url, GXAuth.ApiKey(apiKey.trim()))

    /** Signs in with a passkey on the server's own sign-in page, in a browser tab. */
    suspend fun signInWithPasskey(url: HttpUrl, email: String?) {
        val (code, verifier) = BrowserAuth.viaBrowser(context, url, "signin", email)
        finishSignIn(url, GXAuth.Session(GXClient(url, null).appCodeSession(code, verifier)))
    }

    /** Opens the vault with a passkey, on the server's sign-in page. */
    suspend fun unlockVaultWithPasskey() {
        val c = client ?: return
        val (code, verifier) = BrowserAuth.viaBrowser(context, c.baseUrl, "unlock", me?.email)
        vaultOpen = c.unlockVault(code, verifier).unlocked
    }

    suspend fun unlockVault(password: String) {
        vaultOpen = api.unlockVault(password).unlocked
    }

    /** Asks the server whether the vault is open for this sign-in. */
    suspend fun checkVault() {
        val c = client ?: return
        try {
            vaultOpen = c.vaultLock().unlocked
        } catch (e: Exception) {
            check(e)
            if (vaultOpen == null) vaultOpen = false
        }
    }

    private suspend fun finishSignIn(url: HttpUrl, auth: GXAuth) {
        val c = GXClient(url, auth)
        val m: Me = c.get("/api/me")
        val s = (servers.firstOrNull { GXClient.normalize(it.url) == url } ?: SavedServer(url = url.toString())).copy(lastUsed = System.currentTimeMillis())
        Secrets.save(auth, s.id)
        adopt(s, c, m)
    }

    private suspend fun open(s: SavedServer, auth: GXAuth) {
        val url = GXClient.normalize(s.url) ?: run { phase = Phase.Connect; return }
        val c = GXClient(url, auth)
        try {
            val m: Me = c.get("/api/me")
            adopt(s.copy(lastUsed = System.currentTimeMillis()), c, m)
        } catch (e: GXError) {
            if (e.isUnauthorized) {
                Secrets.delete(s.id)
                notice = t("ios.signIn.expired")
                phase = runCatching { Phase.SignIn(url, GXClient(url, null).options()) }.getOrDefault(Phase.Connect)
            } else {
                // Offline or the server is down: show the list, with the reason.
                notice = e.message
                phase = Phase.Connect
            }
        }
    }

    private fun adopt(s0: SavedServer, c: GXClient, m: Me) {
        val o = m.orgs.firstOrNull { it.id == s0.orgId } ?: m.orgs.firstOrNull()
        val s = s0.copy(orgId = o?.id, label = listOfNotNull(m.name, o?.name).joinToString(" · "))
        upsert(s)
        Servers.last = s.id
        current = s
        client = c
        me = m
        orgId = o?.id
        notice = null
        pendingApprovals = 0
        vaultOpen = null
        rooms = emptyList()
        characters.clear()
        roomVersions.clear()
        phase = Phase.Ready
        startFollowing()
        Widgets.reloadAll(context)
        io.genesisx.app.device.DeviceBridge.update(this)
    }

    /** While signed in: the approvals badge, the people chats and the agents' looks. */
    private fun startFollowing() {
        follow?.cancel()
        follow = scope.launch {
            launch { reloadCharacters() }
            launch { while (isActive) { refreshApprovalCount(); delay(15_000) } }
            launch { followRooms() }
        }
    }

    /** Asks the home-screen widgets to load again (after a decision, a rename…). */
    fun reloadWidgets() = Widgets.reloadAll(context)

    /** The app's context, for screens that start system activities. */
    val appContext: Context get() = context

    suspend fun reloadMe() {
        runCatching { client?.get<Me>("/api/me") }.getOrNull()?.let { me = it }
    }

    fun setOrg(id: String) {
        orgId = id
        current?.let { s ->
            val n = s.copy(orgId = id, label = listOfNotNull(me?.name, org?.name).joinToString(" · "))
            current = n
            upsert(n)
        }
        startFollowing()
        Widgets.reloadAll(context)
        io.genesisx.app.device.DeviceBridge.update(this)
    }

    suspend fun signOut() {
        val c = client
        if (c?.auth is GXAuth.Session) c.logout()
        current?.let { Secrets.delete(it.id) }
        io.genesisx.app.device.DeviceBridge.stop()
        follow?.cancel()
        val url = c?.baseUrl
        client = null; me = null; current = null
        Servers.last = null
        Widgets.reloadAll(context)
        phase = url?.let { u -> runCatching { Phase.SignIn(u, GXClient(u, null).options()) }.getOrNull() } ?: Phase.Connect
    }

    /** Leaves the server without signing out, to pick another. */
    fun switchServer() {
        io.genesisx.app.device.DeviceBridge.stop()
        follow?.cancel()
        client = null; me = null; current = null
        Servers.last = null
        phase = Phase.Connect
    }

    fun forget(s: SavedServer) {
        Secrets.delete(s.id)
        servers = servers.filterNot { it.id == s.id }
        Servers.save(servers)
    }

    /** Call with any error from the API: an expired session goes back to sign-in. */
    fun check(error: Throwable) {
        val e = error as? GXError ?: return
        if (e.isVaultLocked) vaultOpen = false
        if (!e.isUnauthorized) return
        val s = current ?: return
        Secrets.delete(s.id)
        notice = t("ios.signIn.expired")
        io.genesisx.app.device.DeviceBridge.stop()
        follow?.cancel()
        val url = client?.baseUrl
        client = null; me = null; current = null
        scope.launch {
            phase = url?.let { u -> runCatching { Phase.SignIn(u, GXClient(u, null).options()) }.getOrNull() } ?: Phase.Connect
        }
    }

    fun setLanguage(l: L.Lang?) {
        L.choose(l)
        lang = L.current
    }

    suspend fun refreshApprovalCount() {
        val c = client ?: return
        val o = org ?: return
        runCatching { c.get<List<Approval>>("/api/orgs/${o.id}/approvals") }.getOrNull()?.let { list ->
            pendingApprovals = list.count { it.status == "pending" && it.can_decide }
        }
    }

    /** Fetches what each agent looks like; keeps what it has when that fails. */
    suspend fun reloadCharacters() {
        val c = client ?: return
        val o = org ?: return
        val list = runCatching { c.get<List<Agent>>("/api/orgs/${o.id}/agents") }.getOrNull() ?: return
        list.forEach { a -> a.character?.let { characters[a.id] = CharacterLook(it, a.character_color) }; agentIds[a.name] = a.id }
    }

    /** Keeps chats with people current: the list, and the organization's chat events. */
    private suspend fun followRooms() {
        if (!reloadRooms()) return
        while (scope.isActive) {
            val c = client ?: return
            val o = org ?: return
            try {
                c.socket("/api/orgs/${o.id}/rooms/events").collect { text ->
                    val ev = (runCatching { GXJson.parseToJsonElement(text) }.getOrNull() as? JsonObject)?.let(RoomEvent::parse) ?: return@collect
                    val room = when (ev) {
                        is RoomEvent.Message -> ev.room
                        is RoomEvent.Read -> ev.room
                        is RoomEvent.Changed -> ev.room
                        RoomEvent.Resync -> null
                    }
                    if (room != null) roomVersions[room] = (roomVersions[room] ?: 0) + 1
                    else roomVersions.keys.toList().forEach { roomVersions[it] = (roomVersions[it] ?: 0) + 1 }
                    reloadRooms()
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                check(e)
            }
            delay(3000)
            reloadRooms()
        }
    }

    /** Fetches the chats with people; false when the server has none to offer. */
    suspend fun reloadRooms(): Boolean {
        val c = client ?: return false
        val o = org ?: return false
        return try {
            rooms = c.get("/api/orgs/${o.id}/rooms")
            true
        } catch (e: GXError) {
            if (e.status == 404 || e.status == 405) { rooms = emptyList(); false } else { check(e); true }
        }
    }

    /** Your conversation with an agent: its latest session, made when there is none. */
    suspend fun openChat(agent: String): String {
        runCatching { api.post<Created>("/api/agents/$agent/chat") }.getOrNull()?.let { return it.id }
        val past = runCatching { api.get<List<SessionListItem>>("/api/orgs/${org!!.id}/sessions", mapOf("agent" to agent, "limit" to "30")) }.getOrDefault(emptyList())
        past.firstOrNull { it.kind == "chat" && it.mine == true && it.agent_id == agent }?.let { return it.id }
        return api.post<Created>("/api/agents/$agent/sessions").id
    }

    companion object {
        fun isOlder(v: String?, than: String): Boolean {
            if (v == null) return true
            val a = v.split('.').map { p -> p.takeWhile { it.isDigit() }.toIntOrNull() ?: 0 }
            val b = than.split('.').map { it.toIntOrNull() ?: 0 }
            for (i in 0 until maxOf(a.size, b.size)) {
                val x = a.getOrElse(i) { 0 }; val y = b.getOrElse(i) { 0 }
                if (x != y) return x < y
            }
            return false
        }
    }
}

/**
 * Passkeys through the server's own `/app-auth` page in a browser tab (no assetlinks file
 * needed on each server): the page signs in with a passkey of the server's domain and
 * hands a one-time code back through genesisx://auth, which only this app can redeem,
 * with the verifier it kept (PKCE).
 */
object BrowserAuth {
    private var pending: kotlinx.coroutines.CompletableDeferred<Uri>? = null
    private var expected: String? = null
    private var cancelJob: Job? = null

    suspend fun viaBrowser(context: Context, server: HttpUrl, purpose: String, email: String?): Pair<String, String> {
        val verifier = B64URL.random(32)
        val state = B64URL.random(16)
        val challenge = B64URL.encode(MessageDigest.getInstance("SHA-256").digest(verifier.encodeToByteArray()))
        val url = GXClient(server, null).url("/app-auth", mapOf("purpose" to purpose, "challenge" to challenge, "state" to state, "email" to email))
        val d = kotlinx.coroutines.CompletableDeferred<Uri>()
        pending?.cancel()
        pending = d
        expected = state
        androidx.browser.customtabs.CustomTabsIntent.Builder().setShowTitle(true).build()
            .apply { intent.addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK) }
            .launchUrl(context, url.toString().toUri())
        val back = try { d.await() } catch (e: CancellationException) { throw GXError(-1, t("android.passkeyCancelled")) }
        val code = back.getQueryParameter("code")
        if (back.getQueryParameter("state") != state || code == null) throw GXError(-1, t("ios.passkey.failed"))
        return code to verifier
    }

    /** The genesisx://auth link the page opened. True when it was ours. */
    fun deliver(uri: Uri): Boolean {
        if (uri.scheme != "genesisx" || uri.host != "auth") return false
        cancelJob?.cancel()
        pending?.complete(uri)
        pending = null
        return true
    }

    /** The app came back to the front: a tab closed without signing in ends the wait. */
    fun resumed(scope: CoroutineScope) {
        val p = pending ?: return
        cancelJob?.cancel()
        cancelJob = scope.launch {
            delay(1500)
            if (pending === p && !p.isCompleted) { p.cancel(); pending = null }
        }
    }
}
