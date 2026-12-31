package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.graphics.Typeface
import android.os.Bundle
import android.text.InputType
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import dev.murmur.R
import dev.murmur.admin.AdminApi
import dev.murmur.admin.AdminResult
import dev.murmur.admin.CreatedKey
import dev.murmur.admin.KeyView
import dev.murmur.admin.SecretClip
import dev.murmur.admin.TeamDictionary
import dev.murmur.admin.UsersKeys
import dev.murmur.admin.WhoAmI
import dev.murmur.core.DictEntry
import dev.murmur.data.DictionaryPages
import kotlin.concurrent.thread

/**
 * Users & keys, on the Murmur server's page (D39; Windows: pages/settings/keys.ts). Reached from the
 * Murmur server page's Users & keys row, which only appears when this app's saved token is an admin key.
 *   KEYS     every key with its usage (client, days last used and connected, dictations, audio, model downloads);
 *            tap / "Revoke" → confirm (warns when it is this app's own key). The last admin key
 *            can't be revoked.
 *   NEW KEY  name + admin switch → Create key → the secret, shown once in a dialog with Copy
 *            (a sensitive clip). The dialog's window is FLAG_SECURE, and the secret leaves the
 *            view (and this activity) when it closes; it is never logged or stored.
 *   TEAM DICTIONARY  the server's shared words (every client merges them under its own
 *            dictionary): add a word, optionally with what is said for it, Remove one. A refused edit
 *            shows the server's reason (bad entry, list full, not an admin key).
 * A `forbidden` / `unauthorized` answer (key no longer admin, revoked) closes the page.
 */
class UsersKeysActivity : Activity() {
    private lateinit var ui: DevUi
    private var api: AdminApi? = null
    private lateinit var listCard: LinearLayout
    private lateinit var banner: DevUi.Result
    private lateinit var status: DevUi.Result
    private lateinit var name: DevUi.FieldRow
    private lateinit var admin: DevUi.ToggleRow
    private var keys: List<KeyView> = emptyList()
    private lateinit var teamCard: LinearLayout
    private lateinit var teamText: DevUi.FieldRow
    private lateinit var teamSay: DevUi.FieldRow
    private lateinit var teamStatus: DevUi.Result
    private var teamBusy = false
    private var busy = false
    /** The open secret dialog (tests read it; cleared on dismiss). */
    internal var secretDialog: AlertDialog? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        title = UsersKeys.TITLE
        ui = DevUi(this)
        api = UsersKeys.factory(this)
        if (api == null) { finish(); return }
        render()
        load()
        loadTeam()
    }

    override fun onDestroy() {
        secretDialog?.dismiss()
        super.onDestroy()
    }

    private val alive get() = !isFinishing && !isDestroyed

    private fun render() = with(ui) {
        screen {
            topBar(UsersKeys.TITLE, DevUi.TopNav.BACK, onNav = ::finish,
                actions = listOf(DevUi.TopAction(R.drawable.ic_dev_reset, "Refresh the keys") { load() }))
            note("One key per person or device.")
            banner = banner()
            sectionLabel("KEYS")
            listCard = card { emptyState("Loading…", "Asking the server for its keys") }
            sectionLabel("NEW KEY")
            card {
                name = fieldRow("Name", "", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS,
                    help = "Who or what it is for. Letters, digits, . _ -", hint = "phone") { name.setError(null) }
                admin = toggleRow("Admin", "Can create and revoke keys", false)
            }
            action("Create key", DevUi.Style.PRIMARY) { onCreateKey() }
            status = result()
            sectionLabel("TEAM DICTIONARY")
            note("Words every app on this server uses.")
            teamCard = card { emptyState("Loading…", "Asking the server for its team dictionary") }
            card {
                teamText = fieldRow("Word or text", "", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS,
                    hint = "Quillon") { teamText.setError(null) }
                teamSay = fieldRow("When I say (optional)", "", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS,
                    hint = "quill on") { teamSay.setError(null) }
                imeChain(teamText, teamSay)
            }
            action("Add to team dictionary", DevUi.Style.TONAL) { onAddTeam() }
            teamStatus = result()
        }
    }

    /** Off the main thread; [then] runs on it while the page is open. Errors that end the page close it. */
    private fun <T> request(what: String, call: (AdminApi) -> AdminResult<T>, then: (AdminResult<T>) -> Unit) {
        val a = api ?: return
        thread(name = "users-keys-$what") {
            val r = call(a)
            runOnUiThread {
                if (!alive) return@runOnUiThread
                if (r is AdminResult.Err && UsersKeys.mustLeave(r.code)) {
                    Toast.makeText(this, UsersKeys.errorText(r), Toast.LENGTH_LONG).show()
                    finish()
                    return@runOnUiThread
                }
                then(r)
            }
        }
    }

    private fun load() {
        request("list", AdminApi::listKeys) { r ->
            when (r) {
                is AdminResult.Ok -> { keys = r.value; banner.show(""); renderKeys() }
                is AdminResult.Err -> {
                    banner.show(UsersKeys.errorText(r), Tone.BAD)
                    if (keys.isEmpty()) { listCard.removeAllViews(); with(ui) { listCard.emptyState("Couldn't load the keys", "Check the connection, then Refresh") } }
                }
            }
        }
    }

    /** A row's button ends where the rows end, not at the card's edge as an icon does. */
    private fun rowChip(text: String, onClick: () -> Unit) = ui.chip(text) { onClick() }.apply {
        layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { marginEnd = ui.dp(16) }
    }

    private fun renderKeys() = with(ui) {
        listCard.removeAllViews()
        if (keys.isEmpty()) { listCard.emptyState("No keys yet", "Create one below"); return@with }
        for (k in UsersKeys.sorted(keys)) {
            val can = UsersKeys.canRevoke(k, keys)
            val revoke = if (can) rowChip("Revoke") { confirmRevoke(k) }.apply { contentDescription = "Revoke ${k.name}" } else null
            listCard.listRow(
                title = k.name, meta = UsersKeys.meta(k), badge = UsersKeys.badge(k),
                flag = when {
                    !k.active -> "Revoked"
                    k.admin && !can -> "Last admin key: create another admin key to revoke it"
                    else -> null
                },
                flagTone = if (k.active) Tone.WARN else Tone.BAD,
                trailing = revoke,
                actions = if (can) listOf("Revoke ${k.name}" to { confirmRevoke(k) }) else emptyList(),
            ) { if (can) confirmRevoke(k) }.run {
                // The row shows two lines; TalkBack reads them all.
                if (k.active) meta.text = UsersKeys.meta(k).lines().take(2).joinToString("\n")
            }
        }
    }

    private fun onCreateKey() {
        if (busy) return
        val n = name.text.trim()
        UsersKeys.nameError(n)?.let { name.setError(it); return }
        busy = true
        status.show("Creating $n…")
        request("create", { it.createKey(n, admin.isChecked) }) { r ->
            busy = false
            when (r) {
                is AdminResult.Ok -> {
                    name.edit.setText(""); admin.isChecked = false
                    status.show("Created ${r.value.key.name}", Tone.OK)
                    showSecret(r.value)
                    load()
                }
                is AdminResult.Err -> status.show(UsersKeys.errorText(r), Tone.BAD)
            }
        }
    }

    private val team get() = dev.murmur.MurmurApp.of(this).team

    /** Off the main thread; [then] runs on it while the page is open. */
    private fun <T> teamCall(what: String, call: () -> T, then: (T) -> Unit) {
        thread(name = "team-dictionary-$what") {
            val r = call()
            runOnUiThread { if (alive) then(r) }
        }
    }

    private fun loadTeam() {
        teamCall("refresh", { team.refreshNow() }) { r ->
            renderTeam()
            r?.error?.let { teamStatus.show(TeamDictionary.errorText(it), Tone.BAD) }
        }
    }

    private fun renderTeam() = with(ui) {
        teamCard.removeAllViews()
        val entries = team.entries
        if (entries.isEmpty()) { teamCard.emptyState("No team words yet", "Add one below"); return@with }
        for (e in DictionaryPages.entries(entries, "")) {
            val remove = rowChip("Remove") { confirmRemoveTeam(e) }.apply { contentDescription = "Remove ${e.word}" }
            teamCard.listRow(
                title = e.word, meta = e.replacement?.let { "becomes $it" }.orEmpty(),
                trailing = remove, actions = listOf("Remove ${e.word}" to { confirmRemoveTeam(e) }),
            ) { confirmRemoveTeam(e) }.run { if (e.replacement == null) (meta.parent as View).visibility = View.GONE }
        }
    }

    private fun onAddTeam() {
        if (teamBusy) return
        val text = teamText.text.trim()
        val say = teamSay.text.trim()
        if (text.isEmpty()) return teamText.setError(TeamDictionary.wordError(text))
        // Alone, the text is the word to spell; with [say] it is what that becomes.
        val w = say.ifEmpty { text }
        val r = if (say.isEmpty()) "" else text
        TeamDictionary.wordError(w)?.let { return (if (say.isEmpty()) teamText else teamSay).setError(it) }
        teamBusy = true
        teamStatus.show("Adding $w…")
        teamCall("add", { team.add(w, r) }) { res ->
            teamBusy = false
            when (res) {
                is AdminResult.Ok -> {
                    teamText.edit.setText(""); teamSay.edit.setText("")
                    teamStatus.show("Added $w", Tone.OK)
                    renderTeam()
                }
                is AdminResult.Err -> teamStatus.show(TeamDictionary.errorText(res), Tone.BAD)
            }
        }
    }

    private fun confirmRemoveTeam(e: DictEntry) {
        ui.confirm("Remove ${e.word}?", "It leaves every app's team dictionary.", "Remove",
            onYes = { removeTeam(e) })
    }

    private fun removeTeam(e: DictEntry) {
        teamStatus.show("Removing ${e.word}…")
        teamCall("remove", { team.remove(e.word) }) { res ->
            when (res) {
                is AdminResult.Ok -> { teamStatus.show("Removed ${e.word}", Tone.OK); renderTeam() }
                is AdminResult.Err -> teamStatus.show(TeamDictionary.errorText(res), Tone.BAD)
            }
        }
    }

    /** The secret, once: monospace, Copy (sensitive clip), Done. Gone from the view on close. */
    private fun showSecret(c: CreatedKey) = with(ui) {
        val secret = tv(c.secret, 16f).apply {
            typeface = Typeface.MONOSPACE
            setPadding(dp(4), dp(12), dp(4), dp(12))
            importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
            importantForContentCapture = View.IMPORTANT_FOR_CONTENT_CAPTURE_NO_EXCLUDE_DESCENDANTS
        }
        val copied = tv("", TypeScale.SUB, p.muted).apply { visibility = View.GONE; accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE }
        val label = c.key.name
        val box = LinearLayout(this@UsersKeysActivity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(24), dp(8), dp(24), 0)
            addView(tv("Copy it now: it's shown only once. Use it as the Murmur key on \"$label\".", TypeScale.SUB, p.text))
            addView(secret)
            addView(outlinedButton("Copy") {
                val ok = SecretClip.copy(this@UsersKeysActivity, "Server key for $label", secret.text.toString())
                copied.text = if (ok) "Copied." else "Couldn't copy: no clipboard."
                copied.visibility = View.VISIBLE
            }.apply { contentDescription = "Copy the new key"; minHeight = dp(48); minimumHeight = dp(48) })
            addView(copied)
        }
        val d = AlertDialog.Builder(this@UsersKeysActivity)
            .setTitle("Key created")
            .setView(box)
            .setCancelable(false)
            .setPositiveButton("Done", null)
            .create()
        d.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        d.setOnDismissListener { secret.text = ""; secretDialog = null }
        secretDialog = d
        d.show()
    }

    private fun confirmRevoke(k: KeyView) {
        ui.confirm("Revoke ${k.name}?", UsersKeys.revokeMessage(k), "Revoke", onYes = { revoke(k) })
    }

    private fun revoke(k: KeyView) {
        status.show("Revoking ${k.name}…")
        request("revoke", { it.revokeKey(k.id) }) { r ->
            when (r) {
                is AdminResult.Ok -> { status.show("Revoked ${k.name}", Tone.OK); load() }
                is AdminResult.Err -> status.show(UsersKeys.errorText(r), Tone.BAD)
            }
        }
    }

    companion object {
        fun open(ctx: Context) = ctx.startActivity(Intent(ctx, UsersKeysActivity::class.java))

        /**
         * The Murmur server page's Users & keys row: hidden until `whoami` says the saved key is an
         * admin key (403, 401, offline, an old server, the local flavour: stays hidden). Call
         * [Entry.check] again after a save; it asks only when the saved server changed.
         */
        internal fun entry(a: Activity, ui: DevUi, parent: LinearLayout): Entry = with(ui) {
            lateinit var row: DevUi.NavRow
            val card = parent.card { row = navRow(R.drawable.ic_dev_lock, UsersKeys.TITLE, "") { open(a) } }.apply { visibility = View.GONE }
            Entry(a, card, row).also { it.check() }
        }
    }

    internal class Entry(private val a: Activity, private val card: View, private val row: DevUi.NavRow) {
        private var askedFor: String? = null

        fun check() {
            val api = UsersKeys.factory(a)
            if (api == null) { show(null); askedFor = null; return }
            val key = dev.murmur.MurmurApp.of(a).dev.load().toServerConfigJson().toString()
            if (key == askedFor) return
            askedFor = key
            thread(name = "users-keys-whoami") {
                val r = api.whoami()
                a.runOnUiThread { if (!a.isDestroyed && askedFor == key) show(r) }
            }
        }

        private fun show(r: AdminResult<WhoAmI>?) {
            val on = UsersKeys.showEntry(r)
            card.visibility = if (on) View.VISIBLE else View.GONE
            if (on) row.setSubtitle("Admin key \"${(r as AdminResult.Ok).value.name}\"")
        }
    }
}
