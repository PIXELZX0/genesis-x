package io.genesisx.app.screens

import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CalendarMonth
import androidx.compose.material.icons.outlined.Contacts
import androidx.compose.material.icons.outlined.FavoriteBorder
import androidx.compose.material.icons.outlined.LocationOn
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import androidx.health.connect.client.PermissionController
import io.genesisx.app.core.Fmt
import io.genesisx.app.core.t
import io.genesisx.app.device.DeviceBridge
import io.genesisx.app.device.DeviceService
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.Group
import io.genesisx.app.ui.Hairline
import io.genesisx.app.ui.IconTile
import io.genesisx.app.ui.ListRow
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.SectionLabel
import io.genesisx.app.ui.SmallButton
import io.genesisx.app.ui.StatusDot
import io.genesisx.app.ui.TopBar
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.sans
import io.genesisx.app.ui.toast
import kotlinx.coroutines.launch

/** What agents you chat with may use on this phone (design 18-agent-access). */
@Composable
fun AccessScreen() {
    val app = LocalApp.current
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    var asking by remember { mutableStateOf<DeviceService?>(null) }
    var denied by remember { mutableStateOf(false) }

    fun granted(s: DeviceService) = DeviceBridge.handlers.permissions(s).all { ContextCompat.checkSelfPermission(ctx, it) == PackageManager.PERMISSION_GRANTED }

    val perms = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { result ->
        val s = asking ?: return@rememberLauncherForActivityResult
        asking = null
        // Location works with the coarse grant alone; the others need all they ask for.
        val ok = if (s == DeviceService.Location) result.values.any { it } else result.values.all { it }
        if (ok) DeviceBridge.set(s, true) else denied = true
    }
    val health = rememberLauncherForActivityResult(PermissionController.createRequestPermissionResultContract()) { got ->
        if (got.isNotEmpty()) DeviceBridge.set(DeviceService.Health, true) else denied = true
    }

    fun toggle(s: DeviceService, on: Boolean) {
        denied = false
        if (!on) return DeviceBridge.set(s, false)
        when {
            s == DeviceService.Health -> {
                val hs = DeviceBridge.handlers.health
                if (!hs.available) { ctx.toast(t("android.device.noHealth")); return }
                scope.launch {
                    if (hs.granted().isNotEmpty()) DeviceBridge.set(s, true) else health.launch(hs.permissions)
                }
            }
            granted(s) -> DeviceBridge.set(s, true)
            else -> { asking = s; perms.launch(DeviceBridge.handlers.permissions(s)) }
        }
    }

    Column(Modifier.fillMaxSize()) {
        TopBar(t("ios.device.title"))
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Text(t("android.device.body"), style = sans(14.sp, color = GX.text2))
            Group {
                Row(Modifier.fillMaxWidth().padding(14.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    val (color, text) = when (val st = DeviceBridge.status) {
                        DeviceBridge.Status.Connected -> GX.ok to t("ios.device.status.connected", "org" to (app.org?.name ?: ""))
                        DeviceBridge.Status.Connecting -> GX.warn to t("ios.device.status.connecting")
                        DeviceBridge.Status.Unsupported -> GX.err to t("ios.device.status.old")
                        is DeviceBridge.Status.Failed -> GX.err to st.message
                        DeviceBridge.Status.Off -> GX.idle to t("ios.device.status.off")
                    }
                    StatusDot(null, 8.dp, color)
                    Text(text, style = sans(14.sp))
                }
            }
            SectionLabel(t("ios.device.share"))
            Group {
                listOf(
                    Triple(DeviceService.Calendar, Icons.Outlined.CalendarMonth, "ios.device.calendar"),
                    Triple(DeviceService.Contacts, Icons.Outlined.Contacts, "ios.device.contacts"),
                    Triple(DeviceService.Location, Icons.Outlined.LocationOn, "ios.device.location"),
                    Triple(DeviceService.Health, Icons.Outlined.FavoriteBorder, "ios.device.health"),
                ).forEachIndexed { i, (s, icon, key) ->
                    if (i > 0) Hairline(62.dp)
                    val on = s in DeviceBridge.services
                    ListRow(t(key), subtitle = if (s == DeviceService.Health) t("android.device.healthSub") else t("$key.sub"), leading = { IconTile(icon) },
                        trailing = {
                            Switch(on, { toggle(s, it) }, colors = SwitchDefaults.colors(checkedThumbColor = GX.onInk, checkedTrackColor = GX.ink, uncheckedTrackColor = GX.raised, uncheckedBorderColor = GX.border))
                        })
                }
            }
            if (denied) Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(t("android.device.denied"), style = sans(13.sp, color = GX.warn))
                SmallButton(t("ios.device.openSettings")) {
                    ctx.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", ctx.packageName, null)))
                }
            }
            Text(t("android.device.footer"), style = sans(12.5.sp, color = GX.text3))
            if (DeviceBridge.recent.isNotEmpty()) {
                SectionLabel(t("ios.device.recent"))
                Group {
                    DeviceBridge.recent.take(20).forEachIndexed { i, r ->
                        if (i > 0) Hairline(14.dp)
                        Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            StatusDot(null, 6.dp, if (r.ok) GX.ok else GX.err)
                            Text("${r.tool} · ${r.action}", style = mono(13.sp, color = GX.text1), modifier = Modifier.weight(1f))
                            Text(Fmt.ago(r.at.toString()), style = mono(11.sp, color = GX.text3))
                        }
                    }
                }
            }
        }
    }
}
