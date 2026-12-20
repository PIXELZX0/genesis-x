package io.genesisx.app.screens

import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.PhoneAndroid
import androidx.compose.material.icons.outlined.Widgets
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.BuildConfig
import io.genesisx.app.core.L
import io.genesisx.app.core.t
import io.genesisx.app.device.DeviceBridge
import io.genesisx.app.ui.Avatar
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.Group
import io.genesisx.app.ui.Hairline
import io.genesisx.app.ui.IconTile
import io.genesisx.app.ui.KeyValueRow
import io.genesisx.app.ui.LargeHeader
import io.genesisx.app.ui.ListRow
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.LocalNav
import io.genesisx.app.ui.Route
import io.genesisx.app.ui.SectionLabel
import io.genesisx.app.ui.Tag
import io.genesisx.app.ui.TopBar
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.sans
import kotlinx.coroutines.launch

@Composable
private fun Chevron() = Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, null, tint = GX.text3)

/** The More tab: you, the vault, agent access, widgets, and the web panel (design 15-more). */
@Composable
fun MoreScreen() {
    val app = LocalApp.current
    val nav = LocalNav.current
    val ctx = LocalContext.current
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
        LargeHeader(t("ios.more"))
        Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
            Group {
                ListRow(app.me?.name ?: "", subtitle = listOfNotNull(app.org?.name, app.org?.let { L.tr("role", it.role) }, app.current?.host).joinToString(" · "),
                    leading = { Avatar(app.me?.name ?: "?", 40.dp) }, trailing = { Chevron() }, onClick = { nav.push(Route.Account) })
            }
            Group {
                ListRow(t("nav.vault"), leading = { IconTile(Icons.Outlined.Lock) }, trailing = { Chevron() }, onClick = { nav.push(Route.Vault) })
                Hairline(62.dp)
                val n = DeviceBridge.services.size
                ListRow(t("ios.device.title"), subtitle = if (n == 0) t("ios.device.none") else t("ios.device.count", "n" to n),
                    leading = { IconTile(Icons.Outlined.PhoneAndroid) }, trailing = { Chevron() }, onClick = { nav.push(Route.Access) })
                Hairline(62.dp)
                ListRow(t("nav.widgets"), leading = { IconTile(Icons.Outlined.Widgets) }, trailing = { Chevron() }, onClick = { nav.push(Route.Widgets) })
            }
            app.client?.let { c ->
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    SectionLabel(t("ios.web.title"))
                    Group {
                        ListRow(t("ios.web.open"), subtitle = app.current?.host, leading = { IconTile(Icons.AutoMirrored.Outlined.OpenInNew) },
                            onClick = { ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(c.url("/").toString()))) })
                    }
                    Text(t("ios.web.note"), style = sans(13.sp, color = GX.text3), modifier = Modifier.padding(horizontal = 4.dp))
                }
            }
        }
    }
}

/** Who is signed in, where, and in which organization; language; sign out. */
@Composable
fun AccountScreen() {
    val app = LocalApp.current
    val scope = rememberCoroutineScope()
    var signOut by remember { mutableStateOf(false) }
    var language by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize()) {
        TopBar(t("ios.account"))
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
            Group {
                ListRow(app.me?.name ?: "", subtitle = app.me?.email, leading = { Avatar(app.me?.name ?: "?", 44.dp) },
                    trailing = { if (app.me?.is_superadmin == true) Tag(t("ios.account.sysadmin")) })
            }
            val me = app.me
            if (me != null && me.orgs.size > 1) Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                SectionLabel(t("ios.account.org"))
                Group {
                    me.orgs.forEachIndexed { i, o ->
                        if (i > 0) Hairline(14.dp)
                        ListRow(o.name, subtitle = L.tr("role", o.role), trailing = { if (o.id == app.org?.id) Icon(Icons.Outlined.Check, null, tint = GX.text1) }, onClick = { app.setOrg(o.id) })
                    }
                }
            } else app.org?.let { o ->
                Group {
                    InsetKV(t("ios.account.org"), o.name, mono = false)
                    Hairline(14.dp)
                    InsetKV(t("ios.account.role"), L.tr("role", o.role), mono = false)
                }
            }
            Group {
                ListRow(t("ios.account.language"), trailing = { Text(if (L.followsSystem) t("ios.account.system") else L.current.label, style = sans(14.sp, color = GX.text2)) }, onClick = { language = true })
            }
            Group {
                InsetKV(t("ios.account.server"), app.current?.host ?: "")
                Hairline(14.dp)
                InsetKV(t("ios.account.signedInWith"), if (app.usesApiKey) t("ios.signIn.apiKey") else t("login.password"), mono = false)
                Hairline(14.dp)
                ListRow(t("ios.account.switch"), onClick = { app.switchServer() })
                Hairline(14.dp)
                ListRow(t("ios.account.signOut"), titleColor = GX.err, onClick = { signOut = true })
            }
            Group { InsetKV(t("ios.account.app"), BuildConfig.VERSION_NAME) }
        }
    }
    if (signOut) AlertDialog({ signOut = false }, containerColor = GX.surface, text = { Text(t("ios.account.signOutQ"), style = sans(16.sp, FontWeight.Medium)) },
        confirmButton = { TextButton({ signOut = false; scope.launch { app.signOut() } }) { Text(t("ios.account.signOut"), color = GX.err) } },
        dismissButton = { TextButton({ signOut = false }) { Text(t("common.cancel")) } })
    if (language) AlertDialog({ language = false }, containerColor = GX.surface, title = { Text(t("ios.account.language")) },
        text = {
            Column {
                (listOf<L.Lang?>(null) + L.Lang.entries).forEach { l ->
                    val on = if (l == null) L.followsSystem else !L.followsSystem && L.current == l
                    ListRow(l?.label ?: t("ios.account.system"), trailing = { if (on) Icon(Icons.Outlined.Check, null, tint = GX.text1) }, onClick = { language = false; app.setLanguage(l) })
                }
            }
        },
        confirmButton = {})
}

/** A key and value inside a [Group], with the group's inset. */
@Composable
fun InsetKV(key: String, value: String, mono: Boolean = true) {
    androidx.compose.foundation.layout.Box(Modifier.padding(horizontal = 14.dp)) { KeyValueRow(key, value, mono) }
}
