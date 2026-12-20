package io.genesisx.app.autofill

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Key
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.Person
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.GXClient
import io.genesisx.app.core.GXError
import io.genesisx.app.core.Servers
import io.genesisx.app.core.VaultItem
import io.genesisx.app.core.t
import io.genesisx.app.core.unlockVault
import io.genesisx.app.core.vault
import io.genesisx.app.ui.ErrorText
import io.genesisx.app.ui.Field
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.Group
import io.genesisx.app.ui.Hairline
import io.genesisx.app.ui.IconTile
import io.genesisx.app.ui.ListRow
import io.genesisx.app.ui.PrimaryButton
import io.genesisx.app.ui.SectionLabel
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.sans
import kotlinx.coroutines.launch

/** The vault as autofill and passkeys see it: its items, after opening it with the password when it is locked. */
@Composable
fun VaultGate(onClose: () -> Unit, content: @Composable (client: GXClient, org: String, items: List<VaultItem>) -> Unit) {
    val shared = remember { Servers.sharedClient() }
    val label = remember { Servers.shared()?.first?.let { it.label ?: it.host } ?: "" }
    var items by remember { mutableStateOf<List<VaultItem>?>(null) }
    var locked by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var version by remember { mutableIntStateOf(0) }
    var password by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(version) {
        val (c, org) = shared ?: run { error = t("android.widget.signIn"); return@LaunchedEffect }
        try {
            items = c.vault(org); locked = false; error = null
        } catch (e: GXError) {
            if (e.isVaultLocked) locked = true else error = e.message
        }
    }
    Column(Modifier.fillMaxSize().safeDrawingPadding().padding(16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(t("ios.autofill.title"), style = sans(22.sp, FontWeight.SemiBold), modifier = Modifier.weight(1f))
            IconButton(onClose) { Icon(Icons.Outlined.Close, t("common.cancel"), tint = GX.text2) }
        }
        when {
            error != null -> ErrorText(error!!)
            locked -> {
                Column(Modifier.fillMaxWidth().padding(top = 24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    IconTile(Icons.Outlined.Lock, 48.dp)
                    Text(t("vault.locked"), style = sans(17.sp, FontWeight.SemiBold))
                    Text(t("ios.autofill.locked", "server" to label), style = sans(14.sp, color = GX.text2))
                }
                Field(null, password, { password = it }, placeholder = t("vault.password"), password = true)
                PrimaryButton(t("vault.unlock"), Modifier.fillMaxWidth(), enabled = password.isNotEmpty(), busy = busy) {
                    scope.launch {
                        busy = true
                        try {
                            shared!!.first.unlockVault(password)
                            password = ""
                            version++
                        } catch (e: Exception) {
                            error = null
                            locked = true
                            io.genesisx.app.ui.toastLater(e.message ?: "")
                        } finally { busy = false }
                    }
                }
            }
            items == null -> Box(Modifier.fillMaxWidth().padding(40.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = GX.text3) }
            else -> content(shared!!.first, shared.second, items!!)
        }
    }
}

/** Logins for a site, best match first, with a switch to see all of them. */
@Composable
fun LoginList(items: List<VaultItem>, hosts: List<String>, busy: String?, pick: (VaultItem) -> Unit) {
    var all by remember { mutableStateOf(false) }
    val matches = io.genesisx.app.core.Vault.logins(items, if (all) emptyList() else hosts)
    LazyColumn(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (hosts.isNotEmpty()) item { SectionLabel(hosts.first()) }
        if (matches.isEmpty()) item { Text(t("ios.autofill.noMatch"), style = sans(14.sp, color = GX.text2)) }
        item {
            Group {
                matches.forEachIndexed { i, it ->
                    if (i > 0) Hairline(start = 62.dp)
                    ListRow(
                        it.name, subtitle = it.username ?: it.sites?.firstOrNull(),
                        leading = { IconTile(Icons.Outlined.Person) },
                        trailing = { if (busy == it.id) CircularProgressIndicator(Modifier.size(18.dp), color = GX.text3, strokeWidth = 2.dp) },
                        onClick = { pick(it) },
                    )
                }
            }
        }
        if (!all && hosts.isNotEmpty()) item { TextButton({ all = true }) { Text(t("ios.autofill.all"), style = sans(14.sp, color = GX.text1)) } }
    }
}

@Composable
fun PasskeyRow(title: String, sub: String, busy: Boolean, onClick: () -> Unit) {
    ListRow(title, subtitle = sub, leading = { IconTile(Icons.Outlined.Key) },
        trailing = { if (busy) CircularProgressIndicator(Modifier.size(18.dp), color = GX.text3, strokeWidth = 2.dp) else Text("passkey", style = mono(11.sp, color = GX.text3)) },
        onClick = onClick)
}
