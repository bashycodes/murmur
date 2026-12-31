package dev.murmur.ui

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import android.provider.OpenableColumns
import android.text.format.DateFormat
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.calls.AutoCalls
import dev.murmur.calls.AutoQueue
import dev.murmur.calls.CallEngine
import dev.murmur.calls.CallJobService
import dev.murmur.calls.CallJobState
import dev.murmur.calls.CallRequest
import dev.murmur.calls.CallTranscript
import dev.murmur.calls.CallsView
import dev.murmur.calls.SamsungRecorder
import dev.murmur.calls.SamsungRefused
import dev.murmur.calls.SamsungSend
import dev.murmur.data.EnginePlan
import dev.murmur.data.HistoryPages
import dev.murmur.data.Settings
import dev.murmur.server.ServerDownloads
import dev.murmur.server.ServerModelPages
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import java.io.File
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.util.Date
import kotlin.concurrent.thread

/**
 * Call recordings (D46): pick one with the system picker, transcribe it on the phone in the dictation
 * language, keep the transcript. The list shows each transcript's date, length and
 * first line; one opens with the full text, Copy and Delete. Transcribing only reads
 * the picked file. D245: "Send to Samsung" writes the transcript into its Samsung call recording.
 * The job runs in [CallJobService]; this page shows its progress while open.
 * D49: "Transcribe new calls" (opt-in, READ_MEDIA_AUDIO) queues every recording made
 * after it was turned on; the section shows what waits and what failed (tap to try again).
 */
class CallsActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    private var detailId: String? = null
    private var items: List<CallTranscript> = emptyList()
    private var jobBox: LinearLayout? = null
    private var listBox: LinearLayout? = null
    private var chooseBox: LinearLayout? = null
    /** What [chooseBox] holds: the button, or the speech model that comes in. Neither: the offer of one. */
    private var chooseButton: android.widget.Button? = null
    private var modelBar: DevUi.Progress? = null
    // Twice a second while a model downloads: with the button there it changes nothing, and looking costs file checks.
    private val onDownload: () -> Unit = { if (!isDestroyed && (chooseButton == null || ServerDownloads.job == null)) fillChoose() }
    private var callFolder = false
    private var autoBox: LinearLayout? = null
    private var autoToggle: DevUi.ToggleRow? = null
    private var scope: CoroutineScope? = null
    private var lastState: CallJobState? = null
    /** The open transcript's Samsung call recording (D245), or null. */
    private var recording: File? = null
    /** [recording] is there, or can't be looked for until a tap got access. */
    private var canSend = false
    /** A tap on Send waits for [recording] to be looked up. */
    private var sendAsked = false
    private var recordingLost = false
    private var sendButton: android.widget.Button? = null
    private var sendResult: Pair<String, Tone>? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = DevUi(this)
        detailId = intent.getStringExtra(EXTRA_ID)
        ServerDownloads.listen(onDownload)
    }

    override fun onDestroy() {
        ServerDownloads.unlisten(onDownload)
        super.onDestroy()
    }

    override fun onResume() {
        super.onResume()
        load()
        if (detailId == null) {
            scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate).also { s ->
                s.launch { app.calls.state.collect { st -> onJob(st) } }
            }
            // D49: the app is in the foreground now, so the queue can start (and new files are seen).
            if (app.autoCalls.isEnabled) AutoCalls.kick(this) { runOnUiThread { fillAuto() } }
        } else {
            // A send may have been started by an earlier page of this transcript.
            scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate).also { s ->
                s.launch { app.samsungSend.busy.collect { b -> sendButton?.apply { text = if (b) SENDING else SEND; isEnabled = !b } } }
            }
        }
    }

    override fun onPause() {
        super.onPause()
        scope?.cancel(); scope = null
    }

    private fun load() {
        val id = detailId
        thread(name = "calls-load") {
            val lost = !app.samsungSend.recover()
            val all = runCatching { if (id == null) app.callsStore.list() else listOfNotNull(app.callsStore.load(id)) }.getOrDefault(emptyList())
            val folder = id == null && AutoCalls.hasCallFolder()
            val installed = id != null && SamsungRecorder.installed(this)
            val canLook = installed && SamsungRecorder.canLook(this)
            val samsung = if (canLook) all.firstOrNull()?.let { SamsungRecorder.find(this, it) } else null
            runOnUiThread {
                if (isFinishing || isDestroyed) return@runOnUiThread
                items = all
                callFolder = folder
                recording = samsung
                canSend = samsung != null || (installed && !canLook && all.firstOrNull()?.let(SamsungRecorder::namedLikeACall) == true)
                if (sendAsked && canLook && samsung == null && !app.samsungSend.busy.value) sendResult = NOT_FOUND to Tone.BAD
                if (canLook) sendAsked = false
                recordingLost = lost
                if (id == null) renderList() else all.firstOrNull()?.let(::renderDetail) ?: finish()
            }
        }
    }

    // ---- list ----

    private fun renderList(): Unit = with(ui) {
        rebuild {
            topBar(TITLE, DevUi.TopNav.BACK, { finish() })
            if (recordingLost) banner().show(lost(), Tone.BAD)
            val auto = app.autoCalls.isEnabled || callFolder
            val stored = language().takeIf { it != CallEngine.defaultLanguage(app) }
            if (auto || stored != null) card {
                autoToggle = if (auto) toggleRow(AUTO, "", app.autoCalls.isEnabled).also { r -> r.onChange { on -> setAuto(on) } } else null
                if (stored != null) languageRow(stored)
            }
            autoBox = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }.also { addView(it) }
            chooseBox = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }.also { addView(it) }
            jobBox = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }.also { addView(it) }
            listBox = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }.also { addView(it) }
        }
        chooseButton = null; modelBar = null
        fillChoose()
        fillList()
        fillAuto()
        lastState?.let { renderJob(it) }
    }

    /** A language [stored] for calls that isn't dictation's: it can go back to that, and is offered until the page is left. */
    private fun LinearLayout.languageRow(stored: String): Unit = with(ui) {
        lateinit var row: DevUi.ValueRow
        row = valueRow(null, "Language", CallsView.languageName(stored)) {
            val dictation = CallEngine.defaultLanguage(app)
            choose("Language", listOf(
                DevUi.Choice(dictation, "Same as dictation", CallsView.languageName(dictation)), DevUi.Choice(stored, CallsView.languageName(stored)),
            ), language()) { l ->
                AutoCalls.setLanguage(this@CallsActivity, l.takeIf { it == stored })
                row.set(CallsView.languageName(l))
                modelBar = null
                fillChoose()
            }
        }
    }

    /** The recording picker, or the way to the speech model it needs. */
    private fun fillChoose(): Unit = with(ui) {
        val box = chooseBox ?: return@with
        val job = ServerDownloads.job
        val label = job?.let { ServerModelPages.progress(it.title, it.done, it.total) }.orEmpty()
        val done = job?.takeIf { it.total > 0 }?.let { it.done.toFloat() / it.total } ?: 0f
        if (job != null) modelBar?.let { return@with it.set(done, label) }
        modelBar = null
        val language = language()
        val ready = CallEngine.plan(app, CallEngine.settings(app, language)) !is EnginePlan.Plan.Missing
        // The same view: a new one loses a press and TalkBack's place.
        if (ready && chooseButton != null) return@with
        chooseButton = null
        box.removeAllViews()
        when {
            ready -> chooseButton = box.action(CHOOSE, DevUi.Style.PRIMARY) { pick() }
            job != null -> modelBar = box.progress(done, label)
            else -> {
                ServerDownloads.last?.takeIf { it.tone != Tone.OK }?.let { box.banner().show(it.text, it.tone) }
                box.card { actionLine(NO_MODEL, GET to { GetModel.start(ui, language.takeIf { it != Settings.LANGUAGE_AUTO }, ::fillChoose) }) }
            }
        }
    }

    // ---- auto-transcribe (D49) ----

    private fun setAuto(on: Boolean) {
        if (on == app.autoCalls.isEnabled) return
        if (!on) {
            thread(name = "calls-auto") { AutoCalls.disable(this); runOnUiThread { fillAuto() } }
            return
        }
        if (AutoCalls.hasPermission(this)) enableAuto()
        else requestPermissions(arrayOf(Manifest.permission.READ_MEDIA_AUDIO), REQ_AUDIO)
    }

    private fun enableAuto() {
        thread(name = "calls-auto") {
            val ok = runCatching { AutoCalls.enable(this) }.isSuccess
            runOnUiThread {
                if (!ok) { autoToggle?.isChecked = false; toast("Couldn't turn it on") }
                fillAuto()
            }
        }
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode != REQ_AUDIO) return
        if (grantResults.firstOrNull() == PackageManager.PERMISSION_GRANTED) {
            enableAuto()
        } else {
            autoToggle?.isChecked = false
            toast("Allow Music and audio for Murmur to transcribe new call recordings")
        }
    }

    private fun fillAuto(): Unit = with(ui) {
        val box = autoBox ?: return@with
        box.removeAllViews()
        val q = app.autoCalls
        autoToggle?.isChecked = q.isEnabled
        if (!q.isEnabled) return@with
        val problem = when {
            !AutoCalls.hasPermission(this@CallsActivity) -> AutoQueue.NO_ACCESS
            else -> q.lastScanError
        }
        problem?.let { box.banner().show(it, Tone.WARN) }
        val waiting = q.pending()
        if (waiting > 0) box.note(if (waiting == 1) "1 recording waiting to be transcribed." else "$waiting recordings waiting to be transcribed.")
        val failed = q.failures()
        if (failed.isEmpty()) return@with
        box.card {
            cardHeader("Couldn't transcribe", failed.size.toString())
            for (f in failed) {
                val meta = DateFormat.getMediumDateFormat(this@CallsActivity).format(Date(f.rec.recordedAt))
                listRow(f.rec.name, meta, flag = f.error ?: "Failed", flagTone = Tone.BAD) {
                    ui.confirm("Try again?", "Transcribe ${f.rec.name} again.", "Try again", onYes = {
                        thread(name = "calls-auto") { q.retry(f.rec.id); AutoCalls.kick(this@CallsActivity) { runOnUiThread { fillAuto() } } }
                    })
                }
            }
        }
        box.action("Clear this list") {
            thread(name = "calls-auto") { for (f in failed) q.dismiss(f.rec.id); runOnUiThread { fillAuto() } }
        }
    }

    private fun fillList(): Unit = with(ui) {
        val box = listBox ?: return@with
        box.removeAllViews()
        if (items.isEmpty()) {
            box.note(EMPTY)
            return@with
        }
        box.card {
            for (t in items) {
                val length = CallsView.minutes(t.durationMs)
                val end = LinearLayout(context).apply {
                    gravity = Gravity.CENTER_VERTICAL
                    addView(tv(length, TypeScale.SUB, p.muted).apply { setPadding(dp(8), 0, dp(4), 0) })
                    addView(icon(R.drawable.ic_lw_chevron, p.text, 22))
                    setPadding(0, 0, dp(12), 0)
                    importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
                }
                listRow(whenText(t), CallsView.firstLine(t), trailing = end, actions = listOf("Copy" to { copy(t) }, "Delete" to { delete(t) })) {
                    startActivity(detailIntent(this@CallsActivity, t.id))
                }.view.apply { contentDescription = "$contentDescription, $length" }
            }
        }
    }

    /** "Yesterday 10:12". */
    private fun whenText(t: CallTranscript): String {
        val day = Instant.ofEpochMilli(t.recordedAt).atZone(ZoneId.systemDefault()).toLocalDate()
        return HistoryPages.dayLabel(day, LocalDate.now()) + " " + DateFormat.getTimeFormat(this).format(Date(t.recordedAt))
    }

    private fun onJob(s: CallJobState) {
        val before = lastState
        lastState = s
        if (s is CallJobState.Done && before !is CallJobState.Done) load() // the new transcript
        if (!s.busy && before?.busy == true) fillAuto()
        renderJob(s)
    }

    private fun renderJob(s: CallJobState): Unit = with(ui) {
        val box = jobBox ?: return@with
        box.removeAllViews()
        when (s) {
            is CallJobState.Running -> box.card {
                val label = CallsView.progressLabel(s.name, s.fraction, s.loading)
                progress(s.fraction ?: 0f, label)
                action(CANCEL, DevUi.Style.DANGER) { startService(CallJobService.cancelIntent(this@CallsActivity)) }
            }
            is CallJobState.Failed -> box.banner().show("Couldn't transcribe ${s.name}: ${s.message}", Tone.BAD)
            is CallJobState.Cancelled -> box.banner().show("Transcription of ${s.name} cancelled. Nothing was saved.")
            is CallJobState.Done -> box.banner().show("Transcribed ${s.name}.", Tone.OK)
            CallJobState.Idle -> Unit
        }
    }

    private fun pick() {
        // An automatic job steps aside for a picked file (D49); a picked one doesn't.
        if (app.calls.state.value.busy && app.calls.current?.auto != true) { toast("A recording is already being transcribed"); return }
        val i = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("audio/*")
        try {
            startActivityForResult(i, REQ_PICK)
        } catch (e: android.content.ActivityNotFoundException) {
            toast("No file picker on this phone")
        }
    }

    @Deprecated("Activity result API (the app does not use androidx.activity)")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != REQ_PICK || resultCode != RESULT_OK) return
        val uri = data?.data ?: return
        start(uri)
    }

    /** Hands the picked recording to the service (read grant included). */
    internal fun start(uri: Uri) {
        val (name, modified) = describe(uri)
        val req = CallRequest(uri.toString(), name, modified, language())
        try {
            startForegroundService(CallJobService.startIntent(this, req).setData(uri))
        } catch (e: Exception) {
            toast("Couldn't start the transcription: ${e.message}")
        }
    }

    /** Display name and last-modified time from the provider, when it has them. */
    private fun describe(uri: Uri): Pair<String, Long> {
        var name = uri.lastPathSegment ?: "recording"
        var modified = 0L
        runCatching {
            contentResolver.query(uri, null, null, null, null)?.use { c ->
                if (c.moveToFirst()) {
                    c.getColumnIndex(OpenableColumns.DISPLAY_NAME).takeIf { it >= 0 }?.let { c.getString(it) }?.let { name = it }
                    c.getColumnIndex("last_modified").takeIf { it >= 0 }?.let { if (!c.isNull(it)) modified = c.getLong(it) }
                }
            }
        }
        return name to modified
    }

    private fun language(): String = AutoCalls.language(app)

    // ---- detail ----

    private fun renderDetail(t: CallTranscript): Unit = with(ui) {
        rebuild {
            topBar(DETAIL_TITLE, DevUi.TopNav.BACK, { finish() })
            if (recordingLost) banner().show(lost(), Tone.BAD)
            card {
                infoRow("Recorded", DateFormat.getLongDateFormat(this@CallsActivity).format(Date(t.recordedAt)) + ", " +
                    DateFormat.getTimeFormat(this@CallsActivity).format(Date(t.recordedAt)))
                infoRow("Length", CallsView.clock(t.durationMs))
                infoRow("Language", CallsView.languageName(t.language))
                infoRow("File", t.sourceName)
            }
            card { selectableText(CallsView.text(t)) }
            action(COPY, DevUi.Style.PRIMARY) { copy(t) }
            if (canSend) {
                val busy = app.samsungSend.busy.value
                sendButton = action(if (busy) SENDING else SEND) { askSend(t) }.apply { isEnabled = !busy }
            }
            sendResult?.let { (text, tone) -> banner().show(text, tone) }
            action(DELETE, DevUi.Style.DANGER) { delete(t) }
        }
    }

    // ---- Send to Samsung (D245) ----

    private fun lost() = if (app.samsungSend.hasAccess) SamsungSend.NOT_BACK else LOST

    private fun askSend(t: CallTranscript) {
        sendAsked = true
        if (!app.samsungSend.hasAccess) {
            toast("Allow all files access, then tap $SEND again")
            SetupEntry.openFirst(
                this, Intent(android.provider.Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:$packageName")),
                Intent(android.provider.Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION),
            )
            return
        }
        val f = recording ?: return load()
        sendAsked = false
        if (app.calls.state.value.busy && app.calls.current?.name == t.sourceName) { toast("This recording is being transcribed"); return }
        ui.confirm("Send to Samsung?", "Replaces Samsung's own transcript of this call.", "Send", onYes = { send(t, f) })
    }

    private fun send(t: CallTranscript, f: File) {
        val app = app // not this page: a send may outlive it
        thread(name = "calls-samsung") {
            val result = try {
                if (app.samsungSend.send(f, t.segments)) "Sent to Voice Recorder" to Tone.OK
                else "Sent. Sound comes back when nothing is playing." to Tone.WARN
            } catch (e: SamsungRefused) {
                e.message!! to Tone.BAD
            } catch (e: Exception) { // its own message may hold the file's name
                "Couldn't send it. The recording is as it was." to Tone.BAD
            }
            runOnUiThread {
                sendResult = result
                // Voice Recorder is in front by now.
                Toast.makeText(app, result.first, Toast.LENGTH_LONG).show()
                if (!isFinishing && !isDestroyed) load()
            }
        }
        sendResult = null
        sendButton?.apply { text = SENDING; isEnabled = false }
    }

    // ---- actions ----

    /** Sensitive clip, removed again after a minute. */
    private fun copy(t: CallTranscript) {
        app.clipboard.copy(CallsView.text(t))
        toast("Copied (cleared after 1 minute)")
        ui.announce("Copied")
    }

    private fun delete(t: CallTranscript) {
        ui.confirm("Delete this transcript?", "The recording itself is kept.", "Delete", onYes = {
            thread(name = "calls-delete") {
                app.callsStore.delete(t.id)
                runOnUiThread {
                    ui.announce("Deleted")
                    if (detailId != null) finish() else { items = items.filterNot { it.id == t.id }; fillList() }
                }
            }
        })
    }

    private fun toast(s: String) = Toast.makeText(this, s, Toast.LENGTH_SHORT).show()

    companion object {
        const val TITLE = "Call recordings"
        const val DETAIL_TITLE = "Call transcript"
        const val CHOOSE = "Choose a recording"
        const val CANCEL = "Cancel"
        const val COPY = "Copy"
        const val DELETE = "Delete"
        const val SEND = "Send to Samsung"
        const val SENDING = "Sending to Samsung…"
        const val NOT_FOUND = "No matching phone call recording found"
        const val LOST = "A call recording isn't back in place. Allow all files access for Murmur."
        const val EXTRA_ID = "id"
        const val REQ_PICK = 41
        const val REQ_AUDIO = 42
        const val AUTO = "Transcribe new calls"
        const val NO_MODEL = "Needs a speech model on this phone."
        const val GET = "Get one"
        const val EMPTY = "Choose a recording to turn it into text."

        fun detailIntent(c: Context, id: String): Intent = Intent(c, CallsActivity::class.java).putExtra(EXTRA_ID, id)
    }
}
