package io.genesisx.app.screens

import android.annotation.SuppressLint
import android.content.Intent
import android.webkit.CookieManager
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import io.genesisx.app.core.GXAuth
import io.genesisx.app.core.SESSION_COOKIE
import io.genesisx.app.core.t
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.RemoteView
import io.genesisx.app.ui.TopBar
import io.genesisx.app.ui.rememberRemote
import kotlinx.serialization.Serializable

@Serializable
data class ArtifactDetail(val id: String, val title: String = "", val kind: String = "html", val version: Int = 1, val share: String = "private", val share_url: String? = null)

/**
 * An artifact, rendered by the server in a web view. The server sends it with a sandbox
 * policy, so its scripts cannot reach the API with the sign-in cookie.
 */
@SuppressLint("SetJavaScriptEnabled")
@Composable
fun ArtifactScreen(id: String, version: Int?) {
    val app = LocalApp.current
    val ctx = LocalContext.current
    val detail = rememberRemote(id) { app.api.get<ArtifactDetail>("/api/artifacts/$id") }
    Column(Modifier.fillMaxSize()) {
        TopBar(detail.value?.title?.ifEmpty { t("common.untitled") } ?: "", detail.value?.let { listOfNotNull(it.kind, "v${version ?: it.version}").joinToString(" · ") }) {
            detail.value?.share_url?.takeIf { detail.value?.share == "public" }?.let { url ->
                IconButton({ ctx.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, url), null)) }) {
                    Icon(Icons.Outlined.Share, t("artifact.shareButton"), tint = GX.text1)
                }
            }
        }
        RemoteView(detail) { d ->
            val c = app.api
            val url = c.url("/api/artifacts/${d.id}/document", mapOf("v" to (version ?: d.version).toString())).toString()
            AndroidView({ context ->
                WebView(context).apply {
                    setBackgroundColor(android.graphics.Color.WHITE)
                    settings.javaScriptEnabled = true
                    settings.domStorageEnabled = true
                    webViewClient = object : WebViewClient() {
                        // Links leave for the browser; the document itself stays here.
                        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                            if (request.isForMainFrame && request.url.toString() != url) {
                                runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, request.url)) }
                                return true
                            }
                            return false
                        }
                    }
                    (c.auth as? GXAuth.Session)?.let { s ->
                        CookieManager.getInstance().setCookie(c.url("/").toString(), "$SESSION_COOKIE=${s.token}; Path=/")
                    }
                    loadUrl(url, c.auth?.headers ?: emptyMap())
                }
            }, Modifier.fillMaxWidth().fillMaxSize().background(Color.White))
        }
    }
}

