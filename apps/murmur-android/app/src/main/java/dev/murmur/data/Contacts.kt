package dev.murmur.data

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.provider.ContactsContract.CommonDataKinds.Phone
import android.telephony.PhoneNumberUtils
import android.telephony.TelephonyManager
import org.json.JSONObject
import java.text.Normalizer
import java.util.Locale

/**
 * D211: one phone number of a contact on this phone. [id] groups a person's numbers; [phone] is digits
 * with the country code and no `+` (`15550100`), as [Contacts.phone] makes it.
 */
data class Contact(val id: Long, val name: String, val phone: String, val mobile: Boolean = false) {
    /** Contacts never leave the phone, logs included. */
    override fun toString() = "Contact(…)"
}

/**
 * D211: a plugin's contact field. The AI reads a name; the phone looks it up here and the send gets
 * `<field>.phone` and `<field>.name` next to it ([put]), so a body template can use
 * `{{fields.to.phone}}` and `{{fields.to.name}}`. Only the picked contact's number and name are sent.
 */
object Contacts {
    /** Most matches the pick list offers. */
    const val MAX_MATCHES = 8

    /** The names of AI step [aiJson]'s contact fields. */
    fun fields(aiJson: String): List<String> = Plugins.aiOf(aiJson).second.filter { it.contact }.map { it.name }

    /** Without case, accents or Hebrew points, words split on anything but letters and digits. */
    fun key(s: String): String = Normalizer.normalize(s, Normalizer.Form.NFD).replace(Regex("\\p{Mn}+"), "")
        .lowercase(Locale.ROOT).replace(Regex("[^\\p{L}\\p{N}]+"), " ").trim()

    /**
     * The people [spoken] names in [book], one number each (a mobile one when they have it): those whose
     * whole name it is, else those whose first name it is. Never a guess beyond that: two or none go to
     * the pick card.
     */
    fun match(spoken: String, book: List<Contact>): List<Contact> {
        val k = key(spoken)
        if (k.isEmpty()) return emptyList()
        val people = book.groupBy { it.id }.values.map { nums -> nums.firstOrNull { it.mobile } ?: nums.first() }
        // The same name and number twice (two accounts' copies) is one row.
        return people.filter { key(it.name) == k }.ifEmpty { people.filter { key(it.name).substringBefore(' ') == k } }.distinctBy { it.name to it.phone }
    }

    /**
     * [number] as digits with the country code, no `+`: the contacts provider's E.164 [normalized] when
     * it has one, else [number] placed in [region] (the phone's country), else its own digits (a leading
     * `00` dropped). A local number the phone can't place keeps its digits as stored.
     */
    fun phone(number: String, normalized: String?, region: String): String {
        val e164 = normalized?.takeIf { it.startsWith("+") }
            ?: runCatching { PhoneNumberUtils.formatNumberToE164(number, region) }.getOrNull()
        return (e164 ?: number.trim().removePrefix("00")).filter { it in '0'..'9' }
    }

    /** The phone's country (ISO, `US`): its network's, else its SIM's, else the locale's. */
    fun region(c: Context): String {
        val t = c.getSystemService(TelephonyManager::class.java)
        return listOfNotNull(t?.networkCountryIso, t?.simCountryIso, Locale.getDefault().country)
            .firstOrNull { it.isNotBlank() }.orEmpty().uppercase(Locale.ROOT)
    }

    fun allowed(c: Context) = c.checkSelfPermission(Manifest.permission.READ_CONTACTS) == PackageManager.PERMISSION_GRANTED

    /** Every phone number in the phone's contacts, or null without the Contacts permission; throws when they can't be read. Blocking. */
    fun read(c: Context): List<Contact>? {
        if (!allowed(c)) return null
        val region = region(c)
        val cols = arrayOf(Phone.CONTACT_ID, Phone.DISPLAY_NAME_PRIMARY, Phone.NUMBER, Phone.NORMALIZED_NUMBER, Phone.TYPE)
        return checkNotNull(c.contentResolver.query(Phone.CONTENT_URI, cols, null, null, null)) { "no contacts provider" }.use { r ->
            buildList {
                while (r.moveToNext()) {
                    val phone = phone(r.getString(2) ?: continue, r.getString(3), region)
                    if (phone.isEmpty()) continue
                    add(Contact(r.getLong(0), r.getString(1).orEmpty(), phone, r.getInt(4) == Phone.TYPE_MOBILE))
                }
            }
        }
    }

    /** Field [field]'s spoken name in [fieldsJson] ("" = none). */
    fun spoken(fieldsJson: String?, field: String): String =
        fieldsJson?.let { runCatching { JSONObject(it) }.getOrNull() }?.let { if (it.isNull(field)) "" else it.optString(field) }.orEmpty()

    /** [fieldsJson] with `<field>.phone` and `<field>.name` from [c]; `<field>` stays the spoken name. */
    fun put(fieldsJson: String?, field: String, c: Contact): String =
        JSONObject(fieldsJson ?: "{}").put("$field.phone", c.phone).put("$field.name", c.name).toString()
}
