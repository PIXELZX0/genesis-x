package io.genesisx.app.screens

import android.net.Uri
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.Dns
import androidx.compose.material.icons.outlined.LockOpen
import androidx.compose.material.icons.outlined.Language
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.R
import io.genesisx.app.core.Fmt
import io.genesisx.app.core.SavedServer
import io.genesisx.app.core.t
import io.genesisx.app.ui.ErrorText
import io.genesisx.app.ui.Field
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.Group
import io.genesisx.app.ui.Hairline
import io.genesisx.app.ui.IconTile
import io.genesisx.app.ui.ListRow
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.PrimaryButton
import io.genesisx.app.ui.SectionLabel
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.rememberAction
import io.genesisx.app.ui.runner
import io.genesisx.app.ui.sans

/** An invitation or password-reset link from an email, pasted into the app. */
data class SignInLink(val invite: Boolean, val server: String, val token: String) {
    companion object {
        /** Handed from the connect screen to the sign-in screen. */
        var pending: SignInLink? = null

        fun parse(s: String): SignInLink? {
            if (!s.contains("://")) return null
            val u = runCatching { Uri.parse(s) }.getOrNull() ?: return null
            val host = u.host ?: return null
            val server = "${u.scheme}://$host${if (u.port > 0) ":${u.port}" else ""}"
            u.getQueryParameter("invite")?.takeIf { it.isNotEmpty() }?.let { return SignInLink(true, server, it) }
            u.getQueryParameter("reset")?.takeIf { it.isNotEmpty() }?.let { return SignInLink(false, server, it) }
            return null
        }
    }
}

/** Pick or add a control plane (design 01-connect). */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ConnectScreen() {
    val app = LocalApp.current
    var address by remember { mutableStateOf("") }
    var forget by remember { mutableStateOf<SavedServer?>(null) }
    val act = rememberAction()
    val run = act.runner {}
    fun connect() {
        val input = address.trim()
        if (input.isEmpty()) return
        // A pasted invitation or password-reset link carries the server and a token.
        val link = SignInLink.parse(input)
        run {
            val (url, options) = app.probe(link?.server ?: input)
            SignInLink.pending = link
            app.showSignIn(url, options)
        }
    }
    Column(
        Modifier.fillMaxSize().safeDrawingPadding().imePadding().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp, vertical = 16.dp),
        verticalArrangement = Arrangement.spacedBy(24.dp),
    ) {
        Column(Modifier.padding(top = 32.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Image(painterResource(R.drawable.ic_mark), null, Modifier.size(44.dp))
            Text(t("ios.connect.title"), style = sans(30.sp, FontWeight.SemiBold))
            Text(t("ios.connect.body"), style = sans(15.sp, color = GX.text2))
        }
        Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Field(t("ios.connect.address"), address, { address = it }, placeholder = "https://gx.example.com", keyboard = KeyboardType.Uri,
                monoText = true, hint = t("ios.connect.hint"), icon = Icons.Outlined.Language, onDone = ::connect)
            act.error?.let { ErrorText(it) } ?: app.notice?.let { ErrorText(it) }
            PrimaryButton(t("ios.connect.connect"), Modifier.fillMaxWidth(), enabled = address.isNotBlank(), busy = act.busy, onClick = ::connect)
        }
        if (app.servers.isNotEmpty()) Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            SectionLabel(t("ios.connect.recent"))
            Group {
                app.servers.forEachIndexed { i, s ->
                    if (i > 0) Hairline()
                    ListRow(
                        s.host, Modifier.combinedClickable(onLongClick = { forget = s }) { run { app.select(s) } },
                        subtitle = s.label ?: Fmt.clock(java.time.Instant.ofEpochMilli(s.lastUsed).toString()),
                        leading = { IconTile(Icons.Outlined.Dns, 34.dp) },
                        trailing = {
                            if (s.url.startsWith("http://")) Icon(Icons.Outlined.LockOpen, t("ios.connect.insecure"), tint = GX.text3, modifier = Modifier.size(14.dp))
                            Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, null, tint = GX.text3)
                        },
                    )
                }
            }
        }
        Text(t("ios.connect.footer"), style = sans(12.5.sp, color = GX.text3), textAlign = TextAlign.Center, modifier = Modifier.fillMaxWidth().widthIn(max = 520.dp))
    }
    forget?.let { s ->
        AlertDialog(
            onDismissRequest = { forget = null },
            title = { Text(s.host, style = mono(16.sp, color = GX.text1)) },
            confirmButton = { TextButton({ app.forget(s); forget = null }) { Text(t("ios.connect.forget"), color = GX.err) } },
            dismissButton = { TextButton({ forget = null }) { Text(t("common.cancel"), color = GX.text2) } },
            containerColor = GX.raised,
        )
    }
}
