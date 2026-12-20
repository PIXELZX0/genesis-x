package io.genesisx.app

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.runtime.CompositionLocalProvider
import io.genesisx.app.core.BrowserAuth
import io.genesisx.app.screens.Root
import io.genesisx.app.ui.GXTheme
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.toastContext

class MainActivity : ComponentActivity() {
    private val app get() = (application as GenesisXApp).model

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        toastContext = applicationContext
        if (app.phase == io.genesisx.app.core.AppModel.Phase.Launching) app.launch()
        if (savedInstanceState == null) handle(intent)
        setContent {
            GXTheme {
                CompositionLocalProvider(LocalApp provides app) { Root() }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent)
    }

    override fun onResume() {
        super.onResume()
        BrowserAuth.resumed(app.scope)
    }

    /** genesisx://auth finishes a passkey sign-in; other genesisx:// links open a screen; web links go to the browser. */
    private fun handle(intent: Intent?) {
        val uri = intent?.data ?: return
        when (uri.scheme) {
            "genesisx" -> if (!BrowserAuth.deliver(uri)) app.pendingLink = uri
            "http", "https" -> CustomTabsIntent.Builder().build().launchUrl(this, uri)
        }
    }
}
