package dev.murmur.command

import dev.murmur.ui.PluginShareActivity

/**
 * Selected text on the mode wheel (docs/proposals/android-plugins.md, "Getting the selected text"; slice 11):
 * read once when the wheel opens. In order: the focused field's node selection, the keyboard connection's
 * selected text, then a bounded walk of the active window for any node with a non-empty selection
 * (selectable non-editable text reports one). Never read: a protected node (password, sensitive / URI input,
 * accessibility-data-sensitive) or anything under it; nothing at all while the focused field is protected.
 * The share target's limits: blank is none, over [PluginShareActivity.MAX] characters is cut to the first
 * ones (never inside a surrogate pair) and [Selection.cut] says so. Pure, so all of it is JVM-tested.
 */
object SelectionRead {
    const val MAX_NODES = 500
    const val MAX_DEPTH = 30
    const val BUDGET_MS = 50L

    /** One accessibility node, as much of it as the read needs. */
    interface Node {
        val text: String?
        /** `textSelectionStart/End`; -1 = none. */
        val selStart: Int
        val selEnd: Int
        /** Password, sensitive / URI input type, or accessibility-data-sensitive. */
        val isProtected: Boolean
        val isEditable: Boolean
        val childCount: Int
        fun child(i: Int): Node?
    }

    /**
     * [editable]: it is in a text field (Command Mode can rewrite it). [chars]: its length before any cut.
     * [app]: the package it was selected in (a plugin's `app`), "" = unknown.
     */
    data class Selection(val text: String, val editable: Boolean, val chars: Int, val app: String = "") {
        val cut: Boolean get() = chars > PluginShareActivity.MAX
        /** D21: never printed. */
        override fun toString() = "Selection(chars=$chars, editable=$editable)"
    }

    /**
     * [focused]: the input-focused field, if any. [ime]: the keyboard connection's selected text, asked only
     * when the focused field is not protected. [root]: the active window, asked only when neither has one.
     */
    fun read(focused: Node?, ime: () -> String?, root: () -> Node?, now: () -> Long = ::monotonicMs): Selection? {
        if (focused?.isProtected == true) return null
        focused?.let(::selected)?.let { return limit(it, editable = true) }
        if (focused != null) runCatching(ime).getOrNull()?.takeIf { it.isNotBlank() }?.let { return limit(it, editable = true) }
        val deadline = now() + BUDGET_MS
        var visited = 0
        fun walk(n: Node, depth: Int): Selection? {
            if (depth > MAX_DEPTH || visited >= MAX_NODES || now() >= deadline) return null
            visited++
            if (n.isProtected) return null
            selected(n)?.let { return limit(it, n.isEditable) }
            for (i in 0 until n.childCount) n.child(i)?.let { c -> walk(c, depth + 1)?.let { return it } }
            return null
        }
        return runCatching { root()?.let { walk(it, 0) } }.getOrNull()
    }

    /** The node's selected text, or null when it has none (or only blank). */
    private fun selected(n: Node): String? =
        SelectionSnapshot.of(n.text, n.selStart, n.selEnd)?.takeIf { it.hasSelection }?.selected?.takeIf { it.isNotBlank() }

    private fun limit(text: String, editable: Boolean): Selection {
        val t = text.trim()
        return Selection(PluginShareActivity.first(t), editable, t.codePointCount(0, t.length))
    }

    private fun monotonicMs() = System.nanoTime() / 1_000_000
}
