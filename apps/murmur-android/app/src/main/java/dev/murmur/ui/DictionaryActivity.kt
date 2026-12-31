package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.text.BidiFormatter
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager.LayoutParams
import android.widget.Button
import android.widget.FrameLayout
import android.widget.Toast
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.core.DictEntry
import dev.murmur.data.DictionaryForm
import dev.murmur.data.DictionaryPages.Kind
import java.util.Locale

/**
 * Add / edit one dictionary entry, opened from the Dictionary tab ([dev.murmur.ui.tabs.DictionaryTab]):
 * a top bar with Back and Save (enabled when changed + valid, [DictionaryForm]), the word or text, what is
 * said for it, and the snippet switch while something is. Delete (existing entries; asks first) is in the bar. Back on a
 * changed form asks to discard.
 *
 * [PAGE_IMPORT] / [PAGE_EXPORT]: no page of their own. They run the system file picker for the
 * shared JSON `[{word, replacement, isSnippet}]` (the file the Windows clone reads), report in a
 * toast and close, so the shell's tabs need no activity-result plumbing.
 */
class DictionaryActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    private var page = PAGE_EDIT
    private var kind = Kind.WORDS

    /** As typed; null once saved or deleted. */
    private var form: DictionaryForm? = null
    private var textRow: DevUi.FieldRow? = null
    private var sayRow: DevUi.FieldRow? = null
    private var exactRow: DevUi.ToggleRow? = null
    /** Top-bar Save (tests). */
    internal var saveButton: Button? = null; private set
    private var backCallback: OnBackInvokedCallback? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = DevUi(this)
        page = intent.getStringExtra(EXTRA_PAGE) ?: PAGE_EDIT
        kind = intent.getStringExtra(EXTRA_KIND)?.let { k -> Kind.entries.firstOrNull { it.name == k } } ?: Kind.WORDS
        when (page) {
            PAGE_IMPORT, PAGE_EXPORT -> {
                window.decorView.setBackgroundColor(ui.t.bg)
                if (savedInstanceState == null) { if (page == PAGE_IMPORT) pick() else export() }
            }
            else -> { page = PAGE_EDIT; if (!renderEdit(savedInstanceState)) finish() }
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        val text = textRow ?: return
        outState.putString(TEXT, text.text)
        outState.putString(SAY, sayRow?.text)
        outState.putBoolean(EXACT, exactRow?.isChecked == true)
        outState.putInt(FOCUS, listOf(textRow, sayRow).indexOfFirst { it?.edit?.hasFocus() == true })
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() = confirmLeave()

    override fun onDestroy() {
        backCallback?.let { onBackInvokedDispatcher.unregisterOnBackInvokedCallback(it) }
        super.onDestroy()
    }

    // =====================================================================================
    // Edit
    // =====================================================================================

    /** False when the entry to edit no longer exists. [saved]: what was typed before the window was made again. */
    private fun renderEdit(saved: Bundle?): Boolean = with(ui) {
        val word = intent.getStringExtra(EXTRA_WORD)
        val existing = word?.let { w -> app.dictionary.all().firstOrNull { it.word.equals(w, ignoreCase = true) } ?: return false }
        val stored = existing?.let(DictionaryForm::of) ?: DictionaryForm.new(kind)
        val f = saved?.getString(TEXT)?.let { stored.copy(text = it, say = saved.getString(SAY).orEmpty(), exact = saved.getBoolean(EXACT)) } ?: stored
        form = f
        title = if (existing == null) "New entry" else "Edit entry"
        screen(t.bgSettings, header = { saveButton = saveBar(topBar(title.toString(), DevUi.TopNav.BACK, { confirmLeave() }, listOfNotNull(
            existing?.let { e -> DevUi.TopAction(R.drawable.ic_lw_delete, "Delete") { confirmDelete(e) { delete(e) } } },
        ))) { onSave() } }) {
            card {
                textRow = fieldRow("Word or text", f.text, PLAIN, hint = "Tailscale") { validate() }
                sayRow = fieldRow("When I say (optional)", f.say, PLAIN, hint = "tail scale") { validate() }
                imeChain(textRow!!, sayRow!!)
                for (r in listOf(textRow!!, sayRow!!)) {
                    // The fields' ids are new in every process: Android would restore a text into the wrong one.
                    r.edit.isSaveEnabled = false
                    // An English sentence, also when it starts with a Hebrew word.
                    r.error.textDirection = View.TEXT_DIRECTION_LTR
                }
                exactRow = toggleRow("Insert exactly as written", "", f.exact).also { it.onChange { validate() } }
            }
        }
        window.setSoftInputMode(
            LayoutParams.SOFT_INPUT_ADJUST_RESIZE or if (existing == null) LayoutParams.SOFT_INPUT_STATE_VISIBLE else LayoutParams.SOFT_INPUT_STATE_UNSPECIFIED,
        )
        listOf(textRow, sayRow).getOrNull(saved?.getInt(FOCUS, -1) ?: if (existing == null) 0 else -1)?.edit?.run { requestFocus(); setSelection(length()) }
        backCallback = OnBackInvokedCallback { confirmLeave() }.also {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, it)
        }
        validate()
        true
    }

    /** A snippet's text has lines and sentences; a word is one line the keyboard must not correct. */
    private fun shape(text: DevUi.FieldRow, say: DevUi.FieldRow, exact: Boolean) {
        val type = if (exact) SENTENCES else PLAIN
        if (text.edit.inputType == type) return
        text.edit.inputType = type
        text.edit.minLines = if (exact) 3 else 1
        text.edit.gravity = Gravity.START or if (exact) Gravity.TOP else Gravity.CENTER_VERTICAL
        ui.imeChain(text, say)
        // Enter starts a line.
        if (exact) text.edit.setOnEditorActionListener(null)
    }

    private fun validate() {
        val text = textRow ?: return
        val say = sayRow ?: return
        val exact = exactRow ?: return
        val old = form ?: return
        exact.row.visibility = if (say.text.isNotBlank() || old.original?.isSnippet == true) View.VISIBLE else View.GONE
        val f = old.copy(text = text.text, say = say.text, exact = exact.isChecked && exact.row.visibility == View.VISIBLE)
        form = f
        shape(text, say, f.exact)
        val all = app.dictionary.all()
        text.setError(f.textError(all))
        say.setError(f.sayError(all))
        val can = f.canSave(all)
        saveButton?.let { it.isEnabled = can; it.alpha = if (can) 1f else 0.38f }
    }

    private fun onSave() {
        validate()
        val f = form ?: return
        val all = app.dictionary.all()
        if (!f.canSave(all)) return
        app.dictionary.replaceAll(f.save(all))
        Toast.makeText(this, "Saved", Toast.LENGTH_SHORT).show()
        form = null
        finish()
    }

    private fun delete(e: DictEntry) {
        app.dictionary.remove(e.word)
        Toast.makeText(this, "Deleted", Toast.LENGTH_SHORT).show()
        form = null
        finish()
    }

    private fun confirmLeave() {
        if (form?.dirty != true) { finish(); return }
        AlertDialog.Builder(this)
            .setTitle("Discard your change?")
            .setNegativeButton("Keep editing", null)
            .setPositiveButton("Discard") { _, _ -> finish() }
            .show()
    }

    // =====================================================================================
    // Import / export (SAF)
    // =====================================================================================

    @Suppress("DEPRECATION")
    private fun pick() = startActivityForResult(
        Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*"), REQ_IMPORT,
    )

    @Suppress("DEPRECATION")
    private fun export() = startActivityForResult(
        Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("application/json")
            .putExtra(Intent.EXTRA_TITLE, "murmur-dictionary.json"),
        REQ_EXPORT,
    )

    @Deprecated("platform Activity result API")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        val uri = data?.data
        val msg = if (resultCode != RESULT_OK || uri == null) null else runCatching {
            when (requestCode) {
                REQ_IMPORT -> {
                    val json = contentResolver.openInputStream(uri)!!.use { it.readBytes().toString(Charsets.UTF_8) }
                    "Imported ${app.dictionary.importJson(json)} entries"
                }
                REQ_EXPORT -> {
                    contentResolver.openOutputStream(uri, "wt")!!.use { it.write(app.dictionary.exportJson().toByteArray()) }
                    "Exported ${app.dictionary.all().size} entries"
                }
                else -> null
            }
        }.getOrElse { "Failed: ${it.message}" }
        msg?.let { Toast.makeText(applicationContext, it, Toast.LENGTH_LONG).show() }
        if (page != PAGE_EDIT) finish()
    }

    companion object {
        private const val PLAIN = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        private const val SENTENCES = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
        private const val TEXT = "text"
        private const val SAY = "say"
        private const val EXACT = "exact"
        private const val FOCUS = "focus"
        private const val REQ_IMPORT = 20
        private const val REQ_EXPORT = 21
        const val EXTRA_PAGE = "page"
        const val EXTRA_KIND = "kind"
        const val EXTRA_WORD = "word"
        const val PAGE_EDIT = "edit"
        const val PAGE_IMPORT = "import"
        const val PAGE_EXPORT = "export"

        fun intent(c: Context, page: String = PAGE_EDIT, kind: Kind = Kind.WORDS): Intent =
            Intent(c, DictionaryActivity::class.java).putExtra(EXTRA_PAGE, page).putExtra(EXTRA_KIND, kind.name)

        /** [word] null = add a new entry of [kind]. */
        fun editIntent(c: Context, kind: Kind, word: String?): Intent = intent(c, PAGE_EDIT, kind).apply { if (word != null) putExtra(EXTRA_WORD, word) }

        fun edit(c: Context, kind: Kind, word: String?) = c.startActivity(editIntent(c, kind, word))

        /** Import ([import] true) or export the dictionary file through the system picker. */
        fun transfer(c: Context, import: Boolean) = c.startActivity(intent(c, if (import) PAGE_IMPORT else PAGE_EXPORT))
    }
}

/** Save at the end of a form's [bar], after its icons, and the title in the room that is left. */
internal fun DevUi.saveBar(bar: DevUi.TopBar, onSave: () -> Unit): Button {
    val save = filledButton("Save", onSave).apply { minWidth = 0; minimumWidth = 0; setPadding(dp(16), 0, dp(16), 0) }
    save.measure(View.MeasureSpec.UNSPECIFIED, View.MeasureSpec.UNSPECIFIED)
    bar.view.addView(save, FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, dp(48), Gravity.END or Gravity.CENTER_VERTICAL).apply { marginEnd = dp(8) })
    (bar.actions.firstOrNull()?.parent as? View)?.let { (it.layoutParams as FrameLayout.LayoutParams).marginEnd = save.measuredWidth + dp(8) }
    placeTitle(bar, save.measuredWidth + dp(16) + dp(48) * bar.actions.size)
    return save
}

/** [bar]'s title in the room beside what takes [end] px at its end: centred on the page while that fits. */
internal fun DevUi.placeTitle(bar: DevUi.TopBar, end: Int) {
    val fits = bar.title.paint.measureText(bar.title.text.toString()) <= ctx.resources.displayMetrics.widthPixels - 2 * end - dp(8)
    bar.title.layoutParams = (bar.title.layoutParams as FrameLayout.LayoutParams).apply { marginEnd = end; marginStart = if (fits) end else dp(56) }
}

/** [text], a person's own words in any language, inside an English sentence: a Hebrew "!" stays at the end of the Hebrew. */
internal fun inEnglish(text: String): String = BidiFormatter.getInstance(Locale.ENGLISH).unicodeWrap(text)

internal fun DevUi.confirmDelete(e: DictEntry, onYes: () -> Unit) =
    confirm("Delete “${inEnglish(e.word)}”?", "It is removed from your dictionary.", "Delete", onYes)
