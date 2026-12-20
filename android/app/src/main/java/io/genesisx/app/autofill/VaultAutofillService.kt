package io.genesisx.app.autofill

import android.app.PendingIntent
import android.app.assist.AssistStructure
import android.content.Intent
import android.os.CancellationSignal
import android.service.autofill.AutofillService
import android.service.autofill.FillCallback
import android.service.autofill.FillRequest
import android.service.autofill.FillResponse
import android.service.autofill.SaveCallback
import android.service.autofill.SaveRequest
import android.view.View
import android.view.autofill.AutofillId
import android.widget.RemoteViews
import io.genesisx.app.R
import io.genesisx.app.core.Servers

/**
 * Fills sign-in forms in other apps and in browsers with logins from the vault. The form
 * gets one "Genesis X vault" suggestion; picking it opens [AutofillUnlockActivity], which
 * opens the vault if it is locked, lists the logins for the site or app, and fills the one
 * chosen. The password leaves the server only then, and each reveal goes to the audit log.
 */
class VaultAutofillService : AutofillService() {
    override fun onFillRequest(request: FillRequest, cancellationSignal: CancellationSignal, callback: FillCallback) {
        val structure = request.fillContexts.lastOrNull()?.structure ?: return callback.onSuccess(null)
        val form = Form.parse(structure)
        if (form.password == null && form.username == null) return callback.onSuccess(null)
        // Nothing to offer until the app is signed in.
        if (Servers.shared() == null) return callback.onSuccess(null)
        val ids = listOfNotNull(form.username, form.password).toTypedArray()
        val intent = Intent(this, AutofillUnlockActivity::class.java)
            .putExtra(AutofillUnlockActivity.EXTRA_USERNAME, form.username)
            .putExtra(AutofillUnlockActivity.EXTRA_PASSWORD, form.password)
            .putExtra(AutofillUnlockActivity.EXTRA_HOSTS, form.hosts.toTypedArray())
        val sender = PendingIntent.getActivity(this, form.hashCode(), intent, PendingIntent.FLAG_CANCEL_CURRENT or PendingIntent.FLAG_MUTABLE).intentSender
        val presentation = RemoteViews(packageName, R.layout.autofill_item).apply {
            setTextViewText(R.id.autofill_title, getString(R.string.autofill_label))
            setTextViewText(R.id.autofill_sub, form.hosts.firstOrNull() ?: "")
        }
        @Suppress("DEPRECATION")
        callback.onSuccess(FillResponse.Builder().setAuthentication(ids, sender, presentation).build())
    }

    override fun onSaveRequest(request: SaveRequest, callback: SaveCallback) = callback.onSuccess()

    /** The fields of a sign-in form, and what it belongs to: the web domain, or the app's package. */
    data class Form(val username: AutofillId?, val password: AutofillId?, val hosts: List<String>) {
        companion object {
            fun parse(s: AssistStructure): Form {
                var user: AutofillId? = null
                var pass: AutofillId? = null
                var web: String? = null
                var lastText: AutofillId? = null
                fun visit(n: AssistStructure.ViewNode) {
                    n.webDomain?.takeIf { it.isNotBlank() }?.let { if (web == null) web = it }
                    val id = n.autofillId
                    if (id != null && n.autofillType == View.AUTOFILL_TYPE_TEXT) {
                        val hints = (n.autofillHints ?: emptyArray()).map { it.lowercase() }
                        val html = n.htmlInfo?.attributes?.associate { it.first.lowercase() to it.second.lowercase() } ?: emptyMap()
                        val words = listOfNotNull(n.idEntry, n.hint, html["name"], html["id"], html["autocomplete"]).joinToString(" ").lowercase()
                        val isPassword = hints.any { it.contains("password") } || html["type"] == "password" ||
                            (n.inputType and android.text.InputType.TYPE_MASK_VARIATION).let {
                                it == android.text.InputType.TYPE_TEXT_VARIATION_PASSWORD || it == android.text.InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD ||
                                    it == android.text.InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
                            }
                        val isUser = hints.any { it.contains("username") || it.contains("email") } ||
                            listOf("user", "email", "login", "account", "아이디", "이메일").any { words.contains(it) } ||
                            (n.inputType and android.text.InputType.TYPE_MASK_VARIATION) == android.text.InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS
                        when {
                            isPassword && pass == null -> { pass = id; if (user == null) user = lastText }
                            isUser && user == null && pass == null -> user = id
                            !isPassword -> lastText = id
                        }
                    }
                    for (i in 0 until n.childCount) visit(n.getChildAt(i))
                }
                for (i in 0 until s.windowNodeCount) visit(s.getWindowNodeAt(i).rootViewNode)
                val pkg = s.activityComponent?.packageName
                val hosts = listOfNotNull(web?.lowercase()?.removePrefix("www."), pkg?.takeIf { web == null }?.let(::packageHost))
                return Form(user, pass, hosts)
            }

            /** An app's package as the site it most likely signs in to: com.github.android → github.com. */
            fun packageHost(pkg: String): String {
                val p = pkg.split('.')
                return if (p.size >= 2 && p[0] in setOf("com", "net", "org", "io", "co", "kr", "app", "me", "dev")) "${p[1]}.${p[0]}" else pkg
            }
        }
    }
}
