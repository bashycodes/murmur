package dev.murmur.ui

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.text.SpannableString
import android.text.style.ForegroundColorSpan
import android.view.View
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.core.NativeMurmurCore
import dev.murmur.data.CloudCatalog
import dev.murmur.data.CloudCatalog.Use
import dev.murmur.data.DevSettings
import dev.murmur.data.OpenRouter
import dev.murmur.data.CloudPage
import java.text.DateFormat
import java.util.Date
import kotlin.concurrent.thread

/**
 * D28 model picker (spec §2.2): every OpenRouter model that can do the job, from the Rust
 * catalogue (`nativeCloudCatalog`: memory, 24 h cache or the baked list, never the network).
 * Opening the page refreshes it in the background (`nativeRefreshCloudCatalog`, cache-first);
 * "Refresh" forces it. One search by id or name, which also takes an id that isn't listed; filters behind an
 * icon; a price per hour of audio (speech) or per dictation (cleanup), and badges.
 */
class ModelPickerActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    private lateinit var use: Use
    private var query = ""
    private var filters = CloudCatalog.Filters()
    private var status = CloudCatalog.Status()
    private lateinit var listBox: LinearLayout
    private lateinit var filterBox: LinearLayout
    private lateinit var statusLine: TextView
    private lateinit var current: TextView
    private val chips = ArrayList<Pair<Button, () -> Boolean>>()
    @Volatile private var refreshing = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        use = intent.getStringExtra(EXTRA_USE)?.let { w -> Use.entries.firstOrNull { it.wire == w } } ?: Use.STT
        title = if (use == Use.STT) "Speech model" else "AI model"
        ui = DevUi(this)
        runCatching { NativeMurmurCore.setCloudCacheDir(cacheDir.path) }
        render()
        reload()
        refresh(force = false)
    }

    private fun render() = with(ui) {
        screen {
            topBar(title.toString(), DevUi.TopNav.BACK, onNav = ::finish, actions = listOf(DevUi.TopAction(R.drawable.ic_pi_tune, "Filters") {
                filterBox.visibility = if (filterBox.visibility == View.VISIBLE) View.GONE else View.VISIBLE
            }))
            searchField("Search models") { q -> query = q.trim(); reload() }
            filterBox = card {
                if (use == Use.STT) chipRow(
                    toggleChip("Transcription", { filters.sttPath == "transcriptions" }) {
                        filters = filters.copy(sttPath = if (filters.sttPath == "transcriptions") null else "transcriptions")
                    },
                    toggleChip("Chat audio", { filters.sttPath == "chat_audio" }) {
                        filters = filters.copy(sttPath = if (filters.sttPath == "chat_audio") null else "chat_audio")
                    },
                )
                chipRow(
                    toggleChip("Zero-retention only", { filters.zdrOnly }) { filters = filters.copy(zdrOnly = !filters.zdrOnly) },
                    toggleChip("Fast providers", { filters.fastOnly }) { filters = filters.copy(fastOnly = !filters.fastOnly) },
                    toggleChip("Free", { filters.freeOnly }) { filters = filters.copy(freeOnly = !filters.freeOnly) },
                )
                statusLine = infoRow("Model list")
                chipRow(chip("Refresh") { refresh(force = true) }.apply { contentDescription = "Refresh the model list from OpenRouter" })
            }.apply { visibility = View.GONE }
            card { current = infoRow("In use") }
            listBox = card { }
            note(
                if (use == Use.STT) "Prices per hour of audio; ≈ = estimate."
                else "Estimated price per dictation.",
            )
        }
        syncChips()
    }

    /** A filter chip that reads its state from [on]; TalkBack hears "selected" / "not selected". */
    private fun toggleChip(label: String, on: () -> Boolean, flip: () -> Unit): Button =
        ui.chip(label) { flip(); syncChips(); reload() }.also { chips += it to on }

    private fun syncChips() {
        for ((b, on) in chips) {
            val sel = on()
            val label = b.text.toString().removePrefix("✓ ")
            b.text = if (sel) "✓ $label" else label
            b.isSelected = sel
            b.stateDescription = if (sel) "selected" else "not selected"
            b.contentDescription = "Filter $label"
        }
    }

    private fun stored(): DevSettings = app.dev.load()

    /** Re-reads the rows (no network) and redraws the list. */
    private fun reload() {
        val rows = CloudCatalog.decodeRows(catalog(use.wire, query, filters.toJson()))
        val inUse = CloudPage.model(stored(), use)
        current.text = CloudCatalog.modelSummary(inUse, if (use == Use.STT) stored().cloud.stt.sttPath else null)
        statusLine.text = CloudCatalog.sourceLine(status, System.currentTimeMillis()) { DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(it)) } +
            if (refreshing) " · refreshing…" else ""
        listBox.removeAllViews()
        with(ui) {
            // An id the list doesn't know, or that the filters hide, is as good.
            if (OpenRouter.validModelId(query) && rows.none { it.id == query }) {
                listBox.navRow(null, "Use “$query”", chevron = false) { save(query, "auto") }
            } else if (rows.isEmpty()) listBox.emptyState("No model matches", "Try another search or fewer filters, or type a whole model id.")
            for (r in rows.take(MAX_ROWS)) {
                val title = r.name + if (r.recommended) "  ★" else ""
                val row = listBox.listRow(
                    title, CloudCatalog.meta(r, use), flag = CloudCatalog.badgeLine(r).ifEmpty { null }, flagTone = Tone.OK,
                ) { pick(r) }
                row.flag.text = SpannableString(row.flag.text).apply {
                    for (w in CloudCatalog.WARNINGS) indexOf(w).let { if (it >= 0) setSpan(ForegroundColorSpan(t.badgeWarnFg), it, it + w.length, 0) }
                }
                row.view.contentDescription = listOfNotNull(
                    r.name, if (r.recommended) "recommended" else null, r.id, r.priceLabel.ifEmpty { null },
                    CloudCatalog.badgeLine(r).ifEmpty { null }, if (r.id == inUse) "in use" else null,
                ).joinToString(", ")
            }
            if (rows.size > MAX_ROWS) listBox.note("${rows.size - MAX_ROWS} more: refine the search.")
        }
    }

    private fun refresh(force: Boolean) {
        if (refreshing) return
        refreshing = true
        reload()
        thread(name = "or-catalog") {
            val json = runCatching { app.engine.router()?.refreshCloudCatalog(force) ?: NativeMurmurCore.refreshCloudCatalog(force) }.getOrNull()
            json?.let { app.debugLog.event("cloud_catalog_refresh", it) }
            runOnUiThread {
                refreshing = false
                status = CloudCatalog.decodeStatus(json)
                if (!isFinishing) reload()
            }
        }
    }

    private fun pick(r: CloudCatalog.Row) {
        val save = { save(r.id, "auto") }
        if (use == Use.STT && r.chatAudio) {
            ui.confirm("Use a chat model for speech-to-text?", CloudCatalog.CHAT_AUDIO_WARNING, "Use it", onYes = save)
            return
        }
        save()
    }

    private fun save(id: String, sttPath: String) {
        val m = id.trim()
        OpenRouter.modelIdError(m)?.let { Toast.makeText(this, it, Toast.LENGTH_LONG).show(); return }
        val next = CloudPage.withModel(stored(), use, m, sttPath)
        app.dev.saveCloud(cloud = next.cloud)
        app.engine.applyDevSettings(app.dev.load())
        // The router checks the id too (same rule); a refusal there is logged, the stored choice stays.
        app.engine.router()?.setCloudModel(use.wire, m)?.takeIf { !it }?.let { app.debugLog.event("cloud_model", "router refused the model id") }
        Toast.makeText(this, "Model set: $m", Toast.LENGTH_SHORT).show()
        reload()
    }

    companion object {
        const val EXTRA_USE = "use"
        private const val MAX_ROWS = 150

        /** The rows (use, query, filters). Replaced in JVM tests, which have no native library. */
        @Volatile internal var catalog: (String, String, String) -> String = NativeMurmurCore::cloudCatalog

        fun open(ctx: Context, use: Use) = ctx.startActivity(Intent(ctx, ModelPickerActivity::class.java).putExtra(EXTRA_USE, use.wire))
    }
}
