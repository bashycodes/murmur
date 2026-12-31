package dev.murmur.data

import dev.murmur.core.DictEntry

/**
 * The Dictionary tab (ui/tabs/DictionaryTab) and the add / edit page (ui/DictionaryActivity).
 * The list and edit logic reuses [DictionaryEdit] (normalise, validate, apply, filter); this adds
 * the page texts and the edit form's Save rule (same as Settings: Save is enabled only when
 * something changed and the form validates; leaving dirty asks first).
 */
object DictionaryPages {
    enum class Kind { WORDS, SNIPPETS }

    /** Lists this long get a search field. */
    const val SEARCH_FROM = 8

    /** Words, fixes and snippets together, sorted by word, filtered by [query] (word or what it becomes). */
    fun entries(all: List<DictEntry>, query: String) = DictionaryEdit.filter(all, query, DictionaryEdit.Tab.ALL)

    /**
     * A tab row. "[heard] becomes [word]" when the entry replaces what the engine hears
     * (heard null for a plain spelling word). Snippets: [word] is what you say, [detail] the text
     * it inserts on one line.
     */
    data class Row(val heard: String?, val word: String, val detail: String, val description: String)

    fun row(e: DictEntry): Row {
        val r = e.replacement
        return when {
            e.isSnippet -> flat(r.orEmpty()).let { Row(null, e.word, it, "${e.word}, inserts $it") }
            r != null -> Row(e.word, r, "", "${e.word}, replaced with $r")
            else -> Row(null, e.word, "", e.word)
        }
    }

    /** Line breaks folded to spaces, cut at 80 characters. */
    fun flat(text: String): String {
        val f = text.replace(Regex("\\s*\\n\\s*"), " ").trim()
        return if (f.length > 80) f.take(80) + "…" else f
    }

    data class Empty(val title: String, val hint: String)

    fun empty(k: Kind, query: String, total: Int): Empty {
        val q = query.trim()
        if (total > 0 && q.isNotEmpty()) return Empty("Nothing matches “$q”", "Try another word.")
        return if (k == Kind.SNIPPETS) Empty("No snippets yet", "Tap + to add one.")
        else Empty("No words yet", "Tap + to add names and jargon.")
    }

    /** Search box's TalkBack label (the placeholder is just "Search"). */
    fun searchLabel(k: Kind) = if (k == Kind.SNIPPETS) "Search snippets" else "Search dictionary"

    fun addLabel(k: Kind) = if (k == Kind.SNIPPETS) "Add a snippet" else "Add a word"

    /** Edit page title: "Add word", "Edit snippet", … */
    fun editTitle(isNew: Boolean, snippet: Boolean) = (if (isNew) "Add " else "Edit ") + if (snippet) "snippet" else "word"
}

/** The edit page: a new entry ([original] null) or an existing one. Fields as typed. */
data class DictionaryDraft(val original: DictEntry?, val word: String, val replacement: String, val snippet: Boolean) {
    enum class Field { WORD, REPLACEMENT }

    fun entry(): DictEntry = DictionaryEdit.normalize(word, replacement, snippet)

    /** Compared as both would be saved: an entry stored with a double space, or used often, opens unchanged. */
    val dirty: Boolean get() = original?.let { entry() != of(it).entry() || snippet != it.isSnippet } ?: (word.isNotBlank() || replacement.isNotBlank())

    /** Both fields checked independently, so both errors can show at once (same rules as [DictionaryEdit.validate]). */
    fun errors(all: List<DictEntry>): Map<Field, String> {
        val e = entry()
        val out = LinkedHashMap<Field, String>()
        DictionaryEdit.validate(all, original?.word, DictEntry(e.word, null, false), wantSnippet = false)?.let { out[Field.WORD] = it }
        DictionaryEdit.validate(emptyList(), null, e.copy(word = "x"), wantSnippet = snippet)?.let { out[Field.REPLACEMENT] = it }
        return out
    }

    /** Errors are not shown on a form nobody has typed into yet. */
    fun visibleErrors(all: List<DictEntry>): Map<Field, String> = if (dirty) errors(all) else emptyMap()

    fun canSave(all: List<DictEntry>) = dirty && errors(all).isEmpty()

    fun save(all: List<DictEntry>): List<DictEntry> = DictionaryEdit.apply(all, original?.word, entry())

    companion object {
        fun new(k: DictionaryPages.Kind) = DictionaryDraft(null, "", "", k == DictionaryPages.Kind.SNIPPETS)
        fun of(e: DictEntry) = DictionaryDraft(e, e.word, e.replacement.orEmpty(), e.isSnippet)
    }
}

/**
 * The add / edit page's fields as typed. With [say] filled, [say] is what is heard and [text] what it becomes; alone,
 * [text] is the word to spell. [exact]: a snippet, inserted as written when [say] is all that was said.
 */
data class DictionaryForm(val original: DictEntry?, val text: String, val say: String, val exact: Boolean) {
    private val said get() = say.isNotBlank()
    private val draft get() = DictionaryDraft(original, if (said) say else text, if (said) text else "", exact)

    val dirty get() = draft.dirty

    /** Under [text]. An empty one says nothing: Save is off. */
    fun textError(all: List<DictEntry>): String? =
        if (text.isBlank() || exact && !said) null else draft.visibleErrors(all)[if (said) DictionaryDraft.Field.REPLACEMENT else DictionaryDraft.Field.WORD]

    /** Under [say]. Without it a snippet would turn into a word that long. */
    fun sayError(all: List<DictEntry>): String? = when {
        said -> draft.visibleErrors(all)[DictionaryDraft.Field.WORD]
        exact && dirty -> NEEDS_SAY
        else -> null
    }

    fun canSave(all: List<DictEntry>) = text.isNotBlank() && draft.canSave(all)

    fun save(all: List<DictEntry>) = draft.save(all)

    companion object {
        const val NEEDS_SAY = "Text inserted as written needs this."

        fun new(k: DictionaryPages.Kind) = DictionaryForm(null, "", "", k == DictionaryPages.Kind.SNIPPETS)

        fun of(e: DictEntry): DictionaryForm = e.replacement.let {
            if (it.isNullOrBlank()) DictionaryForm(e, e.word, "", e.isSnippet) else DictionaryForm(e, it, e.word, e.isSnippet)
        }
    }
}
