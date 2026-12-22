package io.genesisx.app.screens

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.outlined.Email
import androidx.compose.material.icons.outlined.Fingerprint
import androidx.compose.material.icons.outlined.Key
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.Person
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.AppModel
import io.genesisx.app.core.GXClient
import io.genesisx.app.core.Invitation
import io.genesisx.app.core.L
import io.genesisx.app.core.MINIMUM_SERVER_VERSION
import io.genesisx.app.core.ServerOptions
import io.genesisx.app.core.t
import io.genesisx.app.ui.ErrorText
import io.genesisx.app.ui.Field
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.PrimaryButton
import io.genesisx.app.ui.SecondaryButton
import io.genesisx.app.ui.StatusDot
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.rememberAction
import io.genesisx.app.ui.runner
import io.genesisx.app.ui.sans
import okhttp3.HttpUrl

private enum class Mode { Login, Register, Forgot, Reset, Invite, ApiKey }

/** Sign in, create an account, reset a password or join by invitation (design 02-sign-in). Passkeys go through the server's page in the browser. */
@Composable
fun SignInScreen(url: HttpUrl, options: ServerOptions) {
    val app = LocalApp.current
    var mode by remember { mutableStateOf(Mode.Login) }
    var email by remember { mutableStateOf("") }
    var name by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var apiKey by remember { mutableStateOf("") }
    var token by remember { mutableStateOf("") }
    var invitation by remember { mutableStateOf<Invitation?>(null) }
    var sentTo by remember { mutableStateOf<String?>(null) }
    val act = rememberAction()
    val run = act.runner {}
    fun setMode(m: Mode) { mode = m; act.error = null; sentTo = null }

    LaunchedEffect(Unit) {
        SignInLink.pending?.let { SignInLink.pending = null; token = it.token; setMode(if (it.invite) Mode.Invite else Mode.Reset) }
    }
    LaunchedEffect(mode, token) {
        if (mode != Mode.Invite || token.isEmpty()) return@LaunchedEffect
        runCatching { GXClient(url, null).get<Invitation>("/api/auth/invite", mapOf("token" to token)) }
            .onSuccess { invitation = it; email = it.email }.onFailure { act.error = it.message }
    }
    BackHandler(mode != Mode.Login) { setMode(Mode.Login) }

    val canSubmit = when (mode) {
        Mode.Login -> email.isNotBlank() && password.isNotEmpty()
        Mode.Register -> email.isNotBlank() && name.isNotBlank() && password.isNotEmpty()
        Mode.Forgot -> email.isNotBlank()
        Mode.Reset -> password.isNotEmpty() && token.isNotEmpty()
        Mode.Invite -> invitation != null && name.isNotBlank() && password.isNotEmpty()
        Mode.ApiKey -> apiKey.isNotBlank()
    }
    fun submit() {
        if (!canSubmit) return
        app.notice = null
        run {
            when (mode) {
                Mode.Login -> app.signIn(url, email.trim(), password)
                Mode.Register -> app.register(url, email.trim(), name, password, null)
                Mode.Invite -> app.register(url, invitation?.email ?: "", name, password, token)
                Mode.ApiKey -> app.signIn(url, apiKey = apiKey)
                Mode.Reset -> app.resetPassword(url, token, password)
                Mode.Forgot -> { GXClient(url, null).forgotPassword(email.trim()); sentTo = email.trim() }
            }
        }
    }
    val title = when (mode) {
        Mode.Login -> t("login.signIn")
        Mode.Register -> t("login.registerTitle")
        Mode.Forgot -> t("login.forgotTitle")
        Mode.Reset -> t("login.resetTitle")
        Mode.Invite -> invitation?.let { t("login.inviteTitle", "org" to it.org) } ?: t("login.registerTitle")
        Mode.ApiKey -> t("ios.signIn.apiKey")
    }
    val subtitle = when (mode) {
        Mode.Forgot -> t("login.forgotSub")
        Mode.Reset -> t("login.resetSub")
        Mode.Invite -> invitation?.let { i ->
            val role = L.tr("role", i.role)
            i.invited_by?.let { t("login.inviteSub", "name" to it, "role" to role) } ?: t("login.inviteSubAnon", "role" to role)
        }
        else -> null
    }

    Column(
        Modifier.fillMaxSize().safeDrawingPadding().imePadding().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(20.dp),
    ) {
        Row(Modifier.clickable(role = Role.Button) { app.notice = null; if (mode == Mode.Login) app.showConnect() else setMode(Mode.Login) }.padding(vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Icon(Icons.AutoMirrored.Outlined.ArrowBack, null, tint = GX.text2)
            Text(if (mode == Mode.Login) t("ios.servers") else t("login.signIn"), style = sans(16.sp, color = GX.text2))
        }
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(title, style = sans(30.sp, FontWeight.SemiBold))
            subtitle?.let { Text(it, style = sans(15.sp, color = GX.text2)) }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                StatusDot("ok")
                Text(listOfNotNull(GXClient.displayHost(url), options.version).joinToString(" · "), style = mono(13.sp))
                if (url.scheme == "http") Text(t("ios.connect.insecure"), style = mono(12.sp, color = GX.warn))
            }
            if (AppModel.isOlder(options.version, MINIMUM_SERVER_VERSION)) Text(t("ios.connect.old", "version" to MINIMUM_SERVER_VERSION), style = sans(13.sp, color = GX.warn))
        }
        app.notice?.let { ErrorText(it) }
        if (sentTo != null) {
            Text(t("login.sent", "email" to sentTo), style = sans(15.sp, color = GX.text2))
        } else Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
            if (mode == Mode.Register || mode == Mode.Invite) Field(t("common.name"), name, { name = it }, icon = Icons.Outlined.Person)
            if (mode == Mode.Invite) Field(t("login.email"), email, {}, icon = Icons.Outlined.Email, enabled = false, hint = t("login.inviteEmailHint"))
            if (mode == Mode.Login || mode == Mode.Register || mode == Mode.Forgot) Field(t("login.email"), email, { email = it }, icon = Icons.Outlined.Email, keyboard = KeyboardType.Email)
            if (mode == Mode.Login || mode == Mode.Register || mode == Mode.Reset || mode == Mode.Invite) {
                Field(if (mode == Mode.Reset) t("login.newPassword") else t("login.password"), password, { password = it }, password = true,
                    icon = Icons.Outlined.Lock, hint = if (mode == Mode.Login) null else t("login.passwordHint"), onDone = ::submit)
                if (mode == Mode.Login && options.password_reset) Text(t("login.forgot"), style = sans(15.sp, color = GX.text2), modifier = Modifier.clickable(role = Role.Button) { setMode(Mode.Forgot) }.padding(vertical = 4.dp))
            }
            if (mode == Mode.ApiKey) Field(t("ios.signIn.apiKey"), apiKey, { apiKey = it }, placeholder = "gx_…", password = true, icon = Icons.Outlined.Key,
                hint = t("ios.signIn.apiKeyHint"), monoText = true, onDone = ::submit)
        }
        act.error?.let { ErrorText(it) }
        if (sentTo == null) PrimaryButton(
            when (mode) {
                Mode.Login, Mode.ApiKey -> t("login.signIn"); Mode.Register -> t("login.createAccount"); Mode.Forgot -> t("login.sendLink")
                Mode.Reset -> t("login.setPassword"); Mode.Invite -> t("login.join")
            },
            Modifier.fillMaxWidth(), enabled = canSubmit, busy = act.busy, onClick = ::submit,
        )
        if (mode == Mode.Login) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                HorizontalDivider(Modifier.weight(1f), color = GX.border)
                Text(t("login.or"), style = sans(14.sp, color = GX.text3), modifier = Modifier.padding(horizontal = 16.dp))
                HorizontalDivider(Modifier.weight(1f), color = GX.border)
            }
            SecondaryButton(t("login.passkey"), Modifier.fillMaxWidth(), icon = Icons.Outlined.Fingerprint, enabled = !act.busy) {
                run { app.signInWithPasskey(url, email.trim().ifEmpty { null }) }
            }
            SecondaryButton(t("ios.signIn.useKey"), Modifier.fillMaxWidth(), icon = Icons.Outlined.Key) { setMode(Mode.ApiKey) }
            Text(t("android.passkeyBrowser"), style = sans(13.sp, color = GX.text3))
        }
        Box(Modifier.fillMaxWidth().padding(vertical = 8.dp), contentAlignment = Alignment.Center) {
            when (mode) {
                Mode.Login -> if (options.signup) Row {
                    Text(t("login.newHere") + " ", style = sans(15.sp, color = GX.text2))
                    Text(t("login.createAnAccount"), style = sans(15.sp, FontWeight.Medium), modifier = Modifier.clickable(role = Role.Button) { setMode(Mode.Register) })
                }
                Mode.Register, Mode.Invite -> Row {
                    Text(t("login.haveAccount") + " ", style = sans(15.sp, color = GX.text2))
                    Text(t("login.signIn"), style = sans(15.sp, FontWeight.Medium), modifier = Modifier.clickable(role = Role.Button) { setMode(Mode.Login) })
                }
                Mode.Forgot, Mode.Reset -> Text(t("login.remembered"), style = sans(15.sp, FontWeight.Medium), modifier = Modifier.clickable(role = Role.Button) { setMode(Mode.Login) })
                Mode.ApiKey -> Text(t("ios.signIn.usePassword"), style = sans(15.sp, FontWeight.Medium), modifier = Modifier.clickable(role = Role.Button) { setMode(Mode.Login) })
            }
        }
        Box(Modifier.height(8.dp).size(1.dp))
    }
}
