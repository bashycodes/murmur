package dev.murmur.command

import dev.murmur.ui.PluginShareActivity
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SelectionReadTest {
    private class N(
        override val text: String? = null,
        override val selStart: Int = -1,
        override val selEnd: Int = -1,
        override val isProtected: Boolean = false,
        override val isEditable: Boolean = false,
        override val isVisible: Boolean = true,
        override val pkg: String? = "com.example.reader",
        val kids: List<N> = emptyList(),
    ) : SelectionRead.Node {
        var asked = 0
        override val childCount get() = kids.size
        override fun child(i: Int): SelectionRead.Node { asked++; return kids[i] }
    }

    private val bank = "com.example.bank"
    private fun read(focused: N? = null, ime: String? = null, root: N? = null) =
        SelectionRead.read(focused, { ime }, { root }, blocked = { it == bank })

    @Test fun theFocusedFieldsSelectionComesFirstAndIsEditable() {
        val s = read(N("Pick up the parcel tomorrow", 8, 18, isEditable = true), ime = "other", root = N("x", 0, 1))!!
        assertEquals("the parcel", s.text)
        assertTrue(s.editable)
        assertFalse(s.cut)
    }

    @Test fun aBackwardsSelectionIsSwapped() {
        assertEquals("the parcel", read(N("Pick up the parcel", 18, 8, isEditable = true))!!.text)
    }

    @Test fun theKeyboardsSelectionWhenTheNodeHidesIt() {
        val s = read(N("", isEditable = true), ime = "a hidden selection")!!
        assertEquals("a hidden selection", s.text)
        assertTrue(s.editable)
    }

    @Test fun theKeyboardIsNotAskedWithoutAFocusedField() {
        assertNull(read(focused = null, ime = "stale text"))
    }

    @Test fun aSelectableTextViewIsFoundByTheWalkAndIsNotEditable() {
        val root = N(kids = listOf(N("Title"), N(kids = listOf(N("Meet at the corner cafe at noon", 8, 18)))))
        val s = read(root = root)!!
        assertEquals("the corner", s.text)
        assertFalse(s.editable)
        assertEquals("the app is the node's", "com.example.reader", s.app)
    }

    @Test fun aFieldTheWalkFindsIsNeverEditable() {
        assertFalse(read(root = N(kids = listOf(N("an unfocused field", 0, 2, isEditable = true))))!!.editable)
    }

    @Test fun aBlockedAppIsCheckedOnTheNodeTheTextComesFrom() {
        assertNull(read(N("transfer sample", 0, 8, isEditable = true, pkg = bank)))
        assertNull(read(N("", isEditable = true, pkg = bank), ime = "sample"))
        assertNull(read(root = N(pkg = bank, kids = listOf(N("account sample", 0, 7, pkg = bank)))))
        assertEquals("com.example.notes", read(N("note sample", 0, 4, isEditable = true, pkg = "com.example.notes"))!!.app)
    }

    @Test fun hiddenNodesAndWhatIsUnderThemAreSkipped() {
        val hidden = N(isVisible = false, kids = listOf(N("offscreen sample", 0, 9)))
        assertNull(read(root = N(kids = listOf(hidden))))
        assertEquals(0, hidden.asked)
    }

    @Test fun aSlowReadTimesOutToNone() {
        val pool = java.util.concurrent.Executors.newCachedThreadPool()
        try {
            assertEquals("quick", SelectionRead.bounded(pool, 1_000) { "quick" })
            val t0 = System.nanoTime()
            assertNull(SelectionRead.bounded(pool, 50) { Thread.sleep(2_000); "late" })
            assertTrue((System.nanoTime() - t0) / 1_000_000 < 1_000)
            assertNull(SelectionRead.bounded<String>(pool, 1_000) { error("boom") })
        } finally { pool.shutdownNow() }
    }

    @Test fun aPasswordFieldIsNeverRead() {
        assertNull(read(N("hunter-two-sample", 0, 6, isProtected = true, isEditable = true), ime = "hunter", root = N("visible", 0, 3)))
    }

    @Test fun theWalkSkipsProtectedNodesAndWhatIsUnderThem() {
        val secret = N("secret sample", 0, 6, isProtected = true, kids = listOf(N("nested sample", 0, 6)))
        assertNull(read(root = N(kids = listOf(secret))))
        assertEquals(0, secret.asked)
        val s = read(root = N(kids = listOf(secret, N("plain words here", 0, 5))))!!
        assertEquals("plain", s.text)
    }

    @Test fun blankOrCollapsedSelectionsAreNone() {
        assertNull(read(N("two words", 3, 3, isEditable = true)))
        assertNull(read(N("a    b", 1, 5, isEditable = true)))
        assertNull(read(root = N("text", -1, -1)))
    }

    @Test fun overTheLimitIsCutOnACodePointAndSaysSo() {
        val emoji = "😀"
        val long = "a".repeat(PluginShareActivity.MAX - 1) + emoji + "tail"
        val s = read(root = N(long, 0, long.length))!!
        assertTrue(s.cut)
        assertEquals(PluginShareActivity.MAX + 4, s.chars)
        assertEquals(PluginShareActivity.MAX, s.text.codePointCount(0, s.text.length))
        assertTrue("the pair is kept whole", s.text.endsWith(emoji))
    }

    @Test fun theWalkStopsAtTheNodeCap() {
        val deep = (0 until SelectionRead.MAX_NODES + 10).map { N("filler") } + N("found it", 0, 5)
        assertNull(read(root = N(kids = deep)))
    }

    @Test fun theWalkStopsAtItsTimeBudget() {
        var t = 0L
        val root = N(kids = listOf(N("a"), N("b"), N("late", 0, 4)))
        val s = SelectionRead.read(null, { null }, { root }, blocked = { false }, now = { t.also { t += 30 } })
        assertNull(s)
    }

    @Test fun neverPrintsTheText() {
        assertFalse(read(root = N("private words", 0, 7)).toString().contains("private"))
    }
}
