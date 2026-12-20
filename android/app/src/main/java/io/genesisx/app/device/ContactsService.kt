package io.genesisx.app.device

import android.Manifest
import android.content.ContentProviderOperation
import android.content.ContentUris
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.ContactsContract
import android.provider.ContactsContract.CommonDataKinds.Email
import android.provider.ContactsContract.CommonDataKinds.Event
import android.provider.ContactsContract.CommonDataKinds.Nickname
import android.provider.ContactsContract.CommonDataKinds.Organization
import android.provider.ContactsContract.CommonDataKinds.Phone
import android.provider.ContactsContract.CommonDataKinds.StructuredName
import android.provider.ContactsContract.CommonDataKinds.StructuredPostal
import android.provider.ContactsContract.CommonDataKinds.Website
import android.provider.ContactsContract.Contacts
import android.provider.ContactsContract.Data
import android.provider.ContactsContract.RawContacts
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** The `contacts` tool, through Android's contacts provider (ios ContactsService). */
class ContactsService(private val context: Context) {
    private val cr get() = context.contentResolver

    private fun allowed() = context.checkSelfPermission(Manifest.permission.READ_CONTACTS) == PackageManager.PERMISSION_GRANTED

    private fun canWrite() = context.checkSelfPermission(Manifest.permission.WRITE_CONTACTS) == PackageManager.PERMISSION_GRANTED

    suspend fun run(action: String, a: DeviceArgs): JsonElement = withContext(Dispatchers.IO) {
        if (!allowed()) throw notAllowed("Contacts")
        when (action) {
            "search" -> search(a)
            "get" -> json(id(a), full = true)
            "create" -> create(a)
            "update" -> update(a)
            "delete" -> delete(a)
            else -> throw unknownAction("contacts", action)
        }
    }

    private fun id(a: DeviceArgs): Long {
        val s = a.require("id")
        val id = s.toLongOrNull()
        if (id == null || !exists(id)) throw DeviceError("no contact with id $s; search gives the ids")
        return id
    }

    private fun exists(id: Long) = cr.query(ContentUris.withAppendedId(Contacts.CONTENT_URI, id), arrayOf(Contacts._ID), null, null, null)?.use { it.count > 0 } ?: false

    private fun search(a: DeviceArgs): JsonElement {
        val q = a.require("query")
        val digits = q.count { it.isDigit() }
        val (uri, col) = when {
            q.contains("@") -> Uri.withAppendedPath(Email.CONTENT_FILTER_URI, Uri.encode(q)) to Email.CONTACT_ID
            digits >= 3 && q.all { it.isDigit() || it in " +-()." } -> Uri.withAppendedPath(ContactsContract.PhoneLookup.CONTENT_FILTER_URI, Uri.encode(q)) to ContactsContract.PhoneLookup._ID
            else -> Uri.withAppendedPath(Contacts.CONTENT_FILTER_URI, Uri.encode(q)) to Contacts._ID
        }
        val ids = linkedSetOf<Long>()
        cr.query(uri, arrayOf(col), null, null, null)?.use { c -> while (c.moveToNext()) ids += c.getLong(0) }
        val limit = a.limit(25)
        return buildJsonObject {
            put("contacts", JsonArray(ids.take(limit).map { json(it, full = false) }))
            if (ids.size > limit) put("more", ids.size - limit)
        }
    }

    private fun labelled(list: List<Pair<String?, String>>) = JsonArray(list.map { (l, v) -> buildJsonObject { put("value", v); if (l != null) put("label", l) } })

    private fun json(id: Long, full: Boolean): JsonObject {
        var name = ""
        cr.query(ContentUris.withAppendedId(Contacts.CONTENT_URI, id), arrayOf(Contacts.DISPLAY_NAME_PRIMARY), null, null, null)?.use { c -> if (c.moveToFirst()) name = c.getString(0) ?: "" }
        val phones = mutableListOf<Pair<String?, String>>()
        val emails = mutableListOf<Pair<String?, String>>()
        val addresses = mutableListOf<Pair<String?, String>>()
        val urls = mutableListOf<Pair<String?, String>>()
        var given: String? = null; var family: String? = null; var org: String? = null; var job: String? = null
        var nick: String? = null; var birthday: String? = null
        val res = context.resources
        cr.query(Data.CONTENT_URI, arrayOf(Data.MIMETYPE, Data.DATA1, Data.DATA2, Data.DATA3, Data.DATA4, Data.DATA5), "${Data.CONTACT_ID} = ?", arrayOf(id.toString()), null)?.use { c ->
            while (c.moveToNext()) {
                val d1 = c.getString(1)
                when (c.getString(0)) {
                    Phone.CONTENT_ITEM_TYPE -> d1?.let { phones += Phone.getTypeLabel(res, c.getInt(2), c.getString(3)).toString() to it }
                    Email.CONTENT_ITEM_TYPE -> d1?.let { emails += Email.getTypeLabel(res, c.getInt(2), c.getString(3)).toString() to it }
                    StructuredPostal.CONTENT_ITEM_TYPE -> d1?.let { addresses += StructuredPostal.getTypeLabel(res, c.getInt(2), c.getString(3)).toString() to it.replace("\n", ", ") }
                    Website.CONTENT_ITEM_TYPE -> d1?.let { urls += null to it }
                    StructuredName.CONTENT_ITEM_TYPE -> { given = c.getString(2); family = c.getString(3) }
                    Organization.CONTENT_ITEM_TYPE -> { org = d1; job = c.getString(4) }
                    Nickname.CONTENT_ITEM_TYPE -> nick = d1
                    Event.CONTENT_ITEM_TYPE -> if (c.getInt(2) == Event.TYPE_BIRTHDAY) birthday = d1
                }
            }
        }
        return buildJsonObject {
            put("id", id.toString())
            put("name", name.ifEmpty { listOfNotNull(given, family).joinToString(" ") })
            org?.takeIf { it.isNotEmpty() }?.let { put("organization", it) }
            if (phones.isNotEmpty()) put("phones", labelled(phones))
            if (emails.isNotEmpty()) put("emails", labelled(emails))
            if (!full) return@buildJsonObject
            given?.takeIf { it.isNotEmpty() }?.let { put("given_name", it) }
            family?.takeIf { it.isNotEmpty() }?.let { put("family_name", it) }
            nick?.takeIf { it.isNotEmpty() }?.let { put("nickname", it) }
            job?.takeIf { it.isNotEmpty() }?.let { put("job_title", it) }
            if (addresses.isNotEmpty()) put("addresses", labelled(addresses))
            if (urls.isNotEmpty()) put("urls", labelled(urls))
            birthday?.let { put("birthday", it) }
        }
    }

    private fun phoneType(l: String?) = when (l?.trim()?.lowercase()) {
        null, "", "mobile", "cell", "iphone" -> Phone.TYPE_MOBILE
        "home" -> Phone.TYPE_HOME
        "work" -> Phone.TYPE_WORK
        "main" -> Phone.TYPE_MAIN
        "other" -> Phone.TYPE_OTHER
        else -> Phone.TYPE_CUSTOM
    }

    private fun emailType(l: String?) = when (l?.trim()?.lowercase()) {
        null, "", "home" -> Email.TYPE_HOME
        "work" -> Email.TYPE_WORK
        "other" -> Email.TYPE_OTHER
        "mobile" -> Email.TYPE_MOBILE
        else -> Email.TYPE_CUSTOM
    }

    /** The data rows for the fields the agent passed, for a raw contact (or the one being inserted, when `raw` is null). */
    private fun ops(a: DeviceArgs, raw: Long?, current: JsonObject?): List<ContentProviderOperation> {
        val out = mutableListOf<ContentProviderOperation>()
        fun replace(mime: String) {
            if (raw != null) out += ContentProviderOperation.newDelete(Data.CONTENT_URI)
                .withSelection("${Data.RAW_CONTACT_ID} = ? AND ${Data.MIMETYPE} = ?", arrayOf(raw.toString(), mime)).build()
        }
        fun insert(mime: String, values: Map<String, Any?>) {
            val b = ContentProviderOperation.newInsert(Data.CONTENT_URI)
            if (raw != null) b.withValue(Data.RAW_CONTACT_ID, raw) else b.withValueBackReference(Data.RAW_CONTACT_ID, 0)
            b.withValue(Data.MIMETYPE, mime)
            values.forEach { (k, v) -> b.withValue(k, v) }
            out += b.build()
        }
        fun cur(k: String) = (current?.get(k) as? kotlinx.serialization.json.JsonPrimitive)?.content
        if (a.has("given_name") || a.has("family_name")) {
            replace(StructuredName.CONTENT_ITEM_TYPE)
            val g = if (a.has("given_name")) a.string("given_name") else cur("given_name")
            val f = if (a.has("family_name")) a.string("family_name") else cur("family_name")
            if (g != null || f != null) insert(StructuredName.CONTENT_ITEM_TYPE, mapOf(StructuredName.GIVEN_NAME to g, StructuredName.FAMILY_NAME to f))
        }
        if (a.has("organization") || a.has("job_title")) {
            replace(Organization.CONTENT_ITEM_TYPE)
            val o = if (a.has("organization")) a.string("organization") else cur("organization")
            val j = if (a.has("job_title")) a.string("job_title") else cur("job_title")
            if (o != null || j != null) insert(Organization.CONTENT_ITEM_TYPE, mapOf(Organization.COMPANY to o, Organization.TITLE to j))
        }
        if (a.has("nickname")) {
            replace(Nickname.CONTENT_ITEM_TYPE)
            a.string("nickname")?.let { insert(Nickname.CONTENT_ITEM_TYPE, mapOf(Nickname.NAME to it)) }
        }
        a.labelled("phones")?.let { list ->
            replace(Phone.CONTENT_ITEM_TYPE)
            for ((l, v) in list) insert(Phone.CONTENT_ITEM_TYPE, mapOf(Phone.NUMBER to v, Phone.TYPE to phoneType(l), Phone.LABEL to l))
        }
        a.labelled("emails")?.let { list ->
            replace(Email.CONTENT_ITEM_TYPE)
            for ((l, v) in list) insert(Email.CONTENT_ITEM_TYPE, mapOf(Email.ADDRESS to v, Email.TYPE to emailType(l), Email.LABEL to l))
        }
        if (a.has("birthday")) {
            if (raw != null) out += ContentProviderOperation.newDelete(Data.CONTENT_URI)
                .withSelection("${Data.RAW_CONTACT_ID} = ? AND ${Data.MIMETYPE} = ? AND ${Event.TYPE} = ?", arrayOf(raw.toString(), Event.CONTENT_ITEM_TYPE, Event.TYPE_BIRTHDAY.toString())).build()
            a.string("birthday")?.let { b ->
                if (!Regex("""\d{4}-\d{2}-\d{2}|--\d{2}-\d{2}""").matches(b)) throw DeviceError("birthday must be YYYY-MM-DD or --MM-DD")
                insert(Event.CONTENT_ITEM_TYPE, mapOf(Event.START_DATE to b, Event.TYPE to Event.TYPE_BIRTHDAY))
            }
        }
        return out
    }

    private fun create(a: DeviceArgs): JsonElement {
        if (!canWrite()) throw notAllowed("Contacts")
        if (listOf("given_name", "family_name", "organization").all { a.string(it) == null }) throw DeviceError("a contact needs given_name, family_name or organization")
        val all = mutableListOf(
            ContentProviderOperation.newInsert(RawContacts.CONTENT_URI).withValue(RawContacts.ACCOUNT_TYPE, null).withValue(RawContacts.ACCOUNT_NAME, null).build(),
        )
        all += ops(a, null, null)
        val res = cr.applyBatch(ContactsContract.AUTHORITY, ArrayList(all))
        val raw = ContentUris.parseId(res[0].uri!!)
        val contact = cr.query(ContentUris.withAppendedId(RawContacts.CONTENT_URI, raw), arrayOf(RawContacts.CONTACT_ID), null, null, null)?.use { if (it.moveToFirst()) it.getLong(0) else null }
            ?: throw DeviceError("the contact was not saved")
        return json(contact, true)
    }

    private fun rawId(contact: Long): Long = cr.query(RawContacts.CONTENT_URI, arrayOf(RawContacts._ID), "${RawContacts.CONTACT_ID} = ?", arrayOf(contact.toString()), null)?.use {
        if (it.moveToFirst()) it.getLong(0) else null
    } ?: throw DeviceError("cannot change this contact")

    private fun update(a: DeviceArgs): JsonElement {
        if (!canWrite()) throw notAllowed("Contacts")
        val id = id(a)
        val ops = ops(a, rawId(id), json(id, true))
        if (ops.isNotEmpty()) cr.applyBatch(ContactsContract.AUTHORITY, ArrayList(ops))
        return json(id, true)
    }

    private fun delete(a: DeviceArgs): JsonElement {
        if (!canWrite()) throw notAllowed("Contacts")
        val id = id(a)
        val name = (json(id, false)["name"] as? kotlinx.serialization.json.JsonPrimitive)?.content ?: ""
        cr.delete(ContentUris.withAppendedId(Contacts.CONTENT_URI, id), null, null)
        return buildJsonObject { put("deleted", name) }
    }
}
