package io.genesisx.app.autofill

import android.content.Intent
import android.os.Bundle
import android.service.autofill.Dataset
import android.service.autofill.Field
import android.service.autofill.Presentations
import android.view.autofill.AutofillId
import android.view.autofill.AutofillManager
import android.view.autofill.AutofillValue
import android.widget.RemoteViews
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import io.genesisx.app.R
import io.genesisx.app.core.L
import io.genesisx.app.core.revealSecret
import io.genesisx.app.ui.GXTheme
import kotlinx.coroutines.launch

/** One filled login: Android 13 and later describe it with Presentations and Fields, older ones with RemoteViews. */
private fun dataset(label: RemoteViews, user: AutofillId?, username: String, pass: AutofillId?, secret: String): Dataset =
    if (android.os.Build.VERSION.SDK_INT >= 33) {
        val b = Dataset.Builder(Presentations.Builder().setMenuPresentation(label).build())
        user?.let { b.setField(it, Field.Builder().setValue(AutofillValue.forText(username)).build()) }
        pass?.let { b.setField(it, Field.Builder().setValue(AutofillValue.forText(secret)).build()) }
        b.build()
    } else {
        @Suppress("DEPRECATION")
        val b = Dataset.Builder(label)
        @Suppress("DEPRECATION") user?.let { b.setValue(it, AutofillValue.forText(username)) }
        @Suppress("DEPRECATION") pass?.let { b.setValue(it, AutofillValue.forText(secret)) }
        b.build()
    }

/** Opens the vault if it is locked, lists the logins for the form's site or app, and fills the one picked. */
class AutofillUnlockActivity : ComponentActivity() {
    companion object {
        const val EXTRA_USERNAME = "gx.username"
        const val EXTRA_PASSWORD = "gx.password"
        const val EXTRA_HOSTS = "gx.hosts"
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        L.init(this)
        io.genesisx.app.ui.toastContext = applicationContext
        @Suppress("DEPRECATION") val user = intent.getParcelableExtra<AutofillId>(EXTRA_USERNAME)
        @Suppress("DEPRECATION") val pass = intent.getParcelableExtra<AutofillId>(EXTRA_PASSWORD)
        val hosts = intent.getStringArrayExtra(EXTRA_HOSTS)?.toList() ?: emptyList()
        setContent {
            GXTheme {
                val scope = rememberCoroutineScope()
                var busy by remember { mutableStateOf<String?>(null) }
                VaultGate(onClose = { finish() }) { client, _, items ->
                    LoginList(items, hosts, busy) { item ->
                        if (busy != null) return@LoginList
                        busy = item.id
                        scope.launch {
                            try {
                                val secret = if (item.has_secret == false) "" else client.revealSecret(item.id)
                                val label = RemoteViews(packageName, R.layout.autofill_item).apply {
                                    setTextViewText(R.id.autofill_title, item.name); setTextViewText(R.id.autofill_sub, item.username ?: "")
                                }
                                setResult(RESULT_OK, Intent().putExtra(AutofillManager.EXTRA_AUTHENTICATION_RESULT, dataset(label, user, item.username ?: "", pass, secret)))
                                finish()
                            } catch (e: Exception) {
                                io.genesisx.app.ui.toastLater(e.message ?: "")
                                busy = null
                            }
                        }
                    }
                }
            }
        }
    }
}
