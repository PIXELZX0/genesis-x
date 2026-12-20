package io.genesisx.app.screens

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import io.genesisx.app.R
import io.genesisx.app.core.AppModel
import io.genesisx.app.ui.LocalApp

/** What shows for the app's phase: launching, the server list, sign-in, or the app. */
@Composable
fun Root() {
    val app = LocalApp.current
    // Read so every screen redraws when the language changes.
    @Suppress("UNUSED_VARIABLE") val lang = app.lang
    when (val p = app.phase) {
        AppModel.Phase.Launching -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            Image(painterResource(R.drawable.ic_mark), null, Modifier.size(56.dp))
        }
        AppModel.Phase.Connect -> ConnectScreen()
        is AppModel.Phase.SignIn -> SignInScreen(p.url, p.options)
        AppModel.Phase.Ready -> MainScreen()
    }
}
