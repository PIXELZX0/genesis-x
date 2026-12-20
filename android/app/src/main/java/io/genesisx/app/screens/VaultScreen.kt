package io.genesisx.app.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.Key
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.LockOpen
import androidx.compose.material.icons.outlined.Person
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.Fmt
import io.genesisx.app.core.GXError
import io.genesisx.app.core.VaultCode
import io.genesisx.app.core.VaultItem
import io.genesisx.app.core.lockVault
import io.genesisx.app.core.revealSecret
import io.genesisx.app.core.t
import io.genesisx.app.core.totpCode
import io.genesisx.app.core.vault
import io.genesisx.app.ui.Biometrics
import io.genesisx.app.ui.CopyButton
import io.genesisx.app.ui.EmptyState
import io.genesisx.app.ui.ErrorText
import io.genesisx.app.ui.Field
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.Group
import io.genesisx.app.ui.Hairline
import io.genesisx.app.ui.IconTile
import io.genesisx.app.ui.ListRow
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.LocalNav
import io.genesisx.app.ui.PrimaryButton
import io.genesisx.app.ui.RemoteView
import io.genesisx.app.ui.Route
import io.genesisx.app.ui.SearchField
import io.genesisx.app.ui.SecondaryButton
import io.genesisx.app.ui.SectionLabel
import io.genesisx.app.ui.SmallButton
import io.genesisx.app.ui.TopBar
import io.genesisx.app.ui.copy
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.rememberAction
import io.genesisx.app.ui.rememberRemote
import io.genesisx.app.ui.runner
import io.genesisx.app.ui.sans
import kotlinx.coroutines.delay

private fun scopeLabel(i: VaultItem) = when (i.scope) {
    "team" -> listOfNotNull(t("vault.scope.team"), i.team_name).joinToString(" · ")
    "org" -> t("vault.scope.org")
    else -> t("vault.scope.personal")
}

/** Asks for the password or a passkey while the vault is locked (design 17-vault). */
@Composable
private fun VaultUnlock(changed: () -> Unit) {
    val app = LocalApp.current
    var password by remember { mutableStateOf("") }
    val act = rememberAction()
    val run = act.runner()
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(14.dp)) {
        Spacer(Modifier.size(24.dp))
        IconTile(Icons.Outlined.Lock, 56.dp)
        Text(t("vault.locked"), style = sans(20.sp, FontWeight.SemiBold))
        Text(t("vault.lockedBody", "n" to 15), style = sans(14.sp, color = GX.text2))
        if (!app.usesApiKey) {
            Field(t("vault.password"), password, { password = it }, Modifier.fillMaxWidth(), password = true, onDone = { if (password.isNotEmpty()) run { app.unlockVault(password); password = ""; changed() } })
            PrimaryButton(t("vault.unlock"), Modifier.fillMaxWidth(), enabled = password.isNotEmpty(), busy = act.busy) { run { app.unlockVault(password); password = ""; changed() } }
            SecondaryButton(t("android.vault.passkey"), Modifier.fillMaxWidth(), icon = Icons.Outlined.Key) { run { app.unlockVaultWithPasskey(); changed() } }
        }
        act.error?.let { ErrorText(it) }
    }
}

/** The vault: logins and API keys you can see (design 17-vault). Editing stays in the web panel. */
@Composable
fun VaultScreen() {
    val app = LocalApp.current
    val nav = LocalNav.current
    var query by remember { mutableStateOf("") }
    var tick by remember { mutableIntStateOf(0) }
    var locked by remember { mutableStateOf(false) }
    val act = rememberAction()
    val run = act.runner()
    val remote = rememberRemote(app.org?.id, tick) {
        try { app.api.vault(app.org!!.id).also { locked = false } } catch (e: GXError) { if (e.isVaultLocked) { locked = true; emptyList() } else throw e }
    }
    Column(Modifier.fillMaxSize()) {
        TopBar(t("nav.vault")) {
            if (!locked && remote.value != null) IconButton({ run { app.api.lockVault(); tick++ } }) { Icon(Icons.Outlined.LockOpen, t("vault.lock"), tint = GX.text1) }
        }
        if (locked) VaultUnlock { tick++ }
        else {
            SearchField(query, { query = it }, t("vault.search"), Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
            RemoteView(remote) { items ->
                val q = query.trim().lowercase()
                val shown = items.filter { q.isEmpty() || it.name.lowercase().contains(q) || (it.username ?: "").lowercase().contains(q) || (it.sites ?: emptyList()).any { s -> s.contains(q) } }
                if (items.isEmpty()) EmptyState(t("vault.none"), t("vault.noneBody"), Icons.Outlined.Lock)
                else LazyColumn(Modifier.fillMaxSize(), contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    shown.groupBy { scopeLabel(it) }.forEach { (label, list) ->
                        item("h$label") { SectionLabel(label) }
                        item("g$label") {
                            Group {
                                list.forEachIndexed { i, it ->
                                    if (i > 0) Hairline(62.dp)
                                    val sites = (it.sites ?: emptyList()).joinToString(", ")
                                    ListRow(it.name,
                                        subtitle = if (it.hidden == true) t("agent.vault.hidden") else listOfNotNull(it.username, sites.ifEmpty { t("vault.noSite") }).filter { s -> s.isNotEmpty() }.joinToString(" · "),
                                        leading = { IconTile(if (it.isLogin) Icons.Outlined.Person else Icons.Outlined.Key) },
                                        trailing = { Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, null, tint = GX.text3) },
                                        onClick = if (it.hidden == true) null else ({ nav.push(Route.VaultItem(it.id)) }))
                                }
                            }
                        }
                    }
                    item { Text(t("android.vault.autofillHint"), style = sans(12.sp, color = GX.text3)) }
                    act.error?.let { e -> item { ErrorText(e) } }
                }
            }
        }
    }
}

/** One vault item: its user name, secret, one-time code, sites, passkeys and agents. */
@Composable
fun VaultItemScreen(id: String) {
    val app = LocalApp.current
    val remote = rememberRemote(id) { app.api.get<VaultItem>("/api/vault/$id") }
    Column(Modifier.fillMaxSize()) {
        TopBar(remote.value?.name ?: "", remote.value?.let(::scopeLabel))
        RemoteView(remote) { item ->
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Group {
                    item.username?.takeIf { it.isNotEmpty() }?.let { u -> ValueRow(t("vault.username"), u) }
                    if (item.has_secret == true) {
                        if (item.username?.isNotEmpty() == true) Hairline(14.dp)
                        SecretRow(item, if (item.kind == "api_key") t("vault.apiKey") else t("vault.password"))
                    }
                    item.env_name?.let { env -> Hairline(14.dp); ValueRow(t("vault.envName"), "$$env") }
                }
                if (item.has_secret == true) Text(t("vault.shownLogged"), style = sans(12.sp, color = GX.text3))
                if (item.has_totp == true) Group { TotpRow(item) }
                if (item.isLogin) Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    SectionLabel(t("vault.sites"))
                    Group {
                        val sites = item.sites ?: emptyList()
                        if (sites.isEmpty()) Text(t("vault.noSiteWarn"), style = sans(13.sp, color = GX.warn), modifier = Modifier.padding(14.dp))
                        sites.forEachIndexed { i, s -> if (i > 0) Hairline(14.dp); ValueRow(null, s) }
                    }
                }
                val keys = item.passkeys ?: emptyList()
                if (item.isLogin) Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    SectionLabel(t("vault.passkeys"))
                    Group {
                        if (keys.isEmpty()) Text(t("vault.noPasskeys"), style = sans(13.sp, color = GX.text2), modifier = Modifier.padding(14.dp))
                        keys.forEachIndexed { i, p ->
                            if (i > 0) Hairline(14.dp)
                            ListRow(p.rp_id, subtitle = listOf(p.user_name, p.last_used_at?.let { t("time.ago", "t" to Fmt.ago(it)) } ?: t("time.never")).filter { it.isNotEmpty() }.joinToString(" · "),
                                leading = { IconTile(Icons.Outlined.Key) })
                        }
                    }
                }
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    SectionLabel(t("vault.agents"))
                    Group {
                        val agents = item.agents ?: emptyList()
                        if (agents.isEmpty()) Text(t("vault.agentsNone"), style = sans(13.sp, color = GX.text2), modifier = Modifier.padding(14.dp))
                        agents.forEachIndexed { i, a -> if (i > 0) Hairline(14.dp); ListRow(a.name, leading = { io.genesisx.app.ui.AgentAvatar(a.id, a.name, 28.dp) }) }
                    }
                }
                item.notes?.takeIf { it.isNotEmpty() }?.let { n ->
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        SectionLabel(t("vault.notes"))
                        Group { Text(n, style = sans(14.sp), modifier = Modifier.padding(14.dp)) }
                    }
                }
                item.created_by?.let { Text(t("vault.savedBy", "name" to it), style = sans(12.sp, color = GX.text3)) }
            }
        }
    }
}

@Composable
private fun ValueRow(label: String?, value: String) {
    Row(Modifier.fillMaxWidth().padding(start = 14.dp, end = 6.dp, top = 6.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            label?.let { Text(it, style = sans(12.sp, color = GX.text3)) }
            Text(value, style = mono(14.sp, color = GX.text1))
        }
        CopyButton(value)
    }
}

@Composable
private fun SecretRow(item: VaultItem, label: String) {
    val app = LocalApp.current
    val ctx = LocalContext.current
    var secret by remember { mutableStateOf<String?>(null) }
    val act = rememberAction()
    val run = act.runner()
    suspend fun reveal(): String? {
        if (!Biometrics.confirm(ctx, t("ios.vault.unlockReason", "name" to item.name))) return null
        return secret ?: app.api.revealSecret(item.id).also { secret = it }
    }
    Row(Modifier.fillMaxWidth().padding(start = 14.dp, end = 10.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Column(Modifier.weight(1f)) {
            Text(label, style = sans(12.sp, color = GX.text3))
            Text(secret ?: "••••••••••••", style = mono(14.sp, color = GX.text1))
            act.error?.let { ErrorText(it) }
        }
        SmallButton(if (secret == null) t("vault.show") else t("vault.hide")) { if (secret != null) secret = null else run { reveal() } }
        SmallButton(t("common.copy")) { run { reveal()?.let { ctx.copy(it, sensitive = true) } } }
    }
}

@Composable
private fun TotpRow(item: VaultItem) {
    val app = LocalApp.current
    val ctx = LocalContext.current
    var code by remember { mutableStateOf<VaultCode?>(null) }
    var left by remember { mutableIntStateOf(0) }
    val act = rememberAction()
    val run = act.runner()
    LaunchedEffect(code) {
        val c = code ?: return@LaunchedEffect
        left = c.expires_in
        while (left > 0) { delay(1000); left-- }
        // A new code when this one runs out, while it shows.
        code = runCatching { app.api.totpCode(item.id) }.getOrNull()
    }
    Row(Modifier.fillMaxWidth().padding(start = 14.dp, end = 10.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Column(Modifier.weight(1f)) {
            Text(t("vault.totp"), style = sans(12.sp, color = GX.text3))
            val c = code
            if (c != null) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(c.code.chunked(3).joinToString(" "), style = mono(20.sp, FontWeight.Medium, GX.text1))
                Text(t("vault.codeLeft", "s" to left), style = mono(11.5.sp, color = if (left <= 5) GX.warn else GX.text3))
            } else Text("••• •••", style = mono(20.sp, color = GX.text3))
            act.error?.let { ErrorText(it) }
        }
        val c = code
        if (c == null) SmallButton(t("vault.showCode")) {
            run { if (Biometrics.confirm(ctx, t("ios.vault.unlockReason", "name" to item.name))) code = app.api.totpCode(item.id) }
        } else CopyButton(c.code)
    }
}
