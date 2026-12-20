package io.genesisx.app.core

import android.content.Context
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import java.util.Locale

/**
 * Translations: the same JSON the iOS app uses (ios/scripts/gen-strings.mjs turns the
 * panel's web/src/i18n into assets/strings/<lang>.json), plus the Android app's own words
 * in assets/strings-android/<lang>.json. English is the source of truth: a key missing in
 * another language falls back to it.
 */
object L {
    enum class Lang(val code: String, val label: String) { En("en", "English"), Ko("ko", "한국어") }

    private const val PREF = "gx.lang"
    private val dicts = mutableMapOf<Lang, Map<String, String>>()
    private lateinit var app: Context

    @Volatile var current: Lang = Lang.En
        private set

    fun init(context: Context) {
        app = context.applicationContext
        current = detect()
    }

    private fun prefs() = app.getSharedPreferences("gx", Context.MODE_PRIVATE)

    /** Whether the device's language is followed (nothing chosen in the app). */
    val followsSystem get() = prefs().getString(PREF, null) == null

    fun choose(lang: Lang?) {
        if (lang == null) prefs().edit().remove(PREF).apply() else prefs().edit().putString(PREF, lang.code).apply()
        current = detect()
    }

    private fun detect(): Lang {
        prefs().getString(PREF, null)?.let { s -> Lang.entries.firstOrNull { it.code == s }?.let { return it } }
        return if (Locale.getDefault().language == "ko") Lang.Ko else Lang.En
    }

    val locale: Locale get() = if (current == Lang.Ko) Locale.KOREA else Locale.US

    private fun dict(l: Lang): Map<String, String> = synchronized(dicts) {
        dicts.getOrPut(l) {
            val out = HashMap<String, String>()
            for (dir in listOf("strings", "strings-android")) {
                val text = runCatching { app.assets.open("$dir/${l.code}.json").use { it.readBytes().decodeToString() } }.getOrNull() ?: continue
                (GXJson.parseToJsonElement(text) as? JsonObject)?.forEach { (k, v) -> (v as? JsonPrimitive)?.content?.let { out[k] = it } }
            }
            out
        }
    }

    fun has(key: String) = dict(Lang.En).containsKey(key)

    fun fill(s: String, vars: Map<String, Any?>): String {
        if (vars.isEmpty() || !s.contains('{')) return s
        val out = StringBuilder()
        var i = 0
        while (i < s.length) {
            if (s[i] == '{') {
                val close = s.indexOf('}', i)
                if (close > i + 1) {
                    val name = s.substring(i + 1, close)
                    if (name.all { it.isLetterOrDigit() || it == '_' } && vars.containsKey(name)) {
                        out.append(vars[name].toString())
                        i = close + 1
                        continue
                    }
                }
            }
            out.append(s[i])
            i++
        }
        return out.toString()
    }

    /** The text for `key`, with `{name}` placeholders filled from `vars`. */
    fun t(key: String, vararg vars: Pair<String, Any?>): String = fill(dict(current)[key] ?: dict(Lang.En)[key] ?: key, vars.toMap())

    /** Translates a value known only at run time (a status from the server); unknown values show as they are. */
    fun tr(prefix: String, value: String, vararg vars: Pair<String, Any?>): String {
        val k = "$prefix.$value"
        val s = dict(current)[k] ?: dict(Lang.En)[k] ?: return value
        return fill(s, vars.toMap())
    }

    /** A plural form: `key.one` or `key.other`. */
    fun n(key: String, n: Long, vararg vars: Pair<String, Any?>): String {
        val k = if (n == 1L && has("$key.one")) "$key.one" else if (has("$key.other")) "$key.other" else key
        return t(k, "n" to n, *vars)
    }
}

/** Shorthand for [L.t]. */
fun t(key: String, vararg vars: Pair<String, Any?>) = L.t(key, *vars)
