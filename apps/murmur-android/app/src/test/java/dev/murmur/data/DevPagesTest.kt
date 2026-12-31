package dev.murmur.data

import dev.murmur.core.CommitResult
import dev.murmur.core.CommitStatus
import dev.murmur.core.RouteInfo
import dev.murmur.core.Timings
import dev.murmur.data.DevPages.Page
import dev.murmur.data.DevSettings.Route
import dev.murmur.data.DevSettingsForm.Field
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The Developer settings hub + sub-pages: per-page drafts, dirty / save gating, row subtitles. */
class DevPagesTest {
    private val saved = DevSettings.defaults().copy(host = "100.64.0.10", token = "tok_0123456789abcdef")

    // ---- ownership: every form field / input lives on exactly one page ----

    @Test fun everyFieldHasOnePage() {
        for (f in Field.entries) {
            val owners = Page.entries.filter { f in DevPages.fields(it) }
            assertEquals("$f", listOf(DevPages.pageOf(f)), owners)
        }
        assertEquals(Page.SERVER, DevPages.pageOf(Field.TOKEN))
    }

    // ---- drafts ----

    @Test fun freshDraftIsCleanAndCannotSave() {
        val d = DevDraft.of(saved, Page.SERVER)
        assertFalse(d.dirty)
        assertFalse("Save stays disabled until something changed", d.canSave())
    }

    @Test fun editMakesDirtyAndUndoMakesClean() {
        val d = DevDraft.of(saved, Page.SERVER)
        val e = d.edit { copy(port = "7314") }
        assertTrue(e.dirty); assertTrue(e.canSave())
        assertFalse(e.edit { copy(port = saved.port.toString()) }.dirty)
    }

    @Test fun invalidEditIsDirtyButCannotSave() {
        val e = DevDraft.of(saved, Page.SERVER).edit { copy(port = "0") }
        assertTrue(e.dirty)
        assertFalse(e.canSave())
        assertTrue(Field.PORT in e.result().errors)
    }

    @Test fun leavingNeverDropsEditsSilently() {
        val clean = DevDraft.of(saved, Page.SERVER)
        assertEquals(DevDraft.Leave.CLOSE, clean.onLeave())
        // A valid edit (e.g. a pasted token) is saved on the way out.
        assertEquals(DevDraft.Leave.SAVE, clean.edit { copy(token = "t".repeat(DevSettings.MIN_TOKEN_LEN)) }.onLeave())
        // An edit that cannot be saved yet is asked about, never dropped.
        assertEquals(DevDraft.Leave.ASK, clean.edit { copy(port = "0") }.onLeave())
        assertEquals(DevDraft.Leave.CLOSE, clean.edit { copy(port = "0") }.edit { copy(port = saved.port.toString()) }.onLeave())
    }

    @Test fun savedSettingsEqualOldWholePageSave() {
        // Same semantics as the single-page form: the whole DevSettings is validated + written.
        val e = DevDraft.of(saved, Page.SERVER).edit { copy(port = "7400", commitTimeoutBaseMs = "6000") }
        val want = DevSettingsForm.validate(DevSettingsForm.Input.of(saved).copy(port = "7400", commitTimeoutBaseMs = "6000")).settings
        assertEquals(want, e.result().settings)
        assertEquals(saved.token, e.result().settings!!.token)
    }

    @Test fun rebaseKeepsThisPagesEditsAndTakesTheRestFromTheStore() {
        // Functions / the cloud settings saved meanwhile; Server keeps its own edit.
        val d = DevDraft.of(saved, Page.SERVER).edit { copy(port = "7400") }
        val stored = withCloudCleanup(CloudPage.enableStt(saved, 1), 1).copy(allowClient = false, routeOrder = listOf(Route.CLOUD, Route.CLIENT, Route.SERVER))
        val r = d.rebase(stored)
        assertEquals("7400", r.draft.port)
        assertTrue(r.draft.allowCloud); assertTrue(r.draft.allowCloudCleanup); assertFalse(r.draft.allowClient)
        assertEquals(stored.cloud, r.draft.cloud)
        assertEquals(stored.routeOrder, r.draft.routeOrder)
        assertTrue(r.dirty)
        assertFalse(DevDraft.of(saved, Page.SERVER).rebase(stored).dirty)
        // Saving Server writes the engines and the cloud part back unchanged.
        val out = r.result().settings!!
        assertEquals(stored.cloud, out.cloud); assertEquals(stored.cleanupOrder, out.cleanupOrder); assertTrue(out.allowCloudCleanup)
        assertEquals(stored.routeOrder, out.routeOrder); assertFalse(out.allowClient)
    }

    /** The organization's setup ended behind the page: its server stays whole, and the page's other edits too. */
    @Test fun rebaseNeverPutsAnOldServerOverANewOne() {
        val stored = saved.copy(host = "https://murmur.example.com", port = 443, token = "new-token-0123456789")
        val d = DevDraft.of(saved, Page.SERVER)
        val timeout = d.edit { copy(commitTimeoutBaseMs = "7000") }.rebase(stored).result().settings!!
        assertEquals(stored.copy(commitTimeoutBaseMs = 7_000), timeout)
        for (old in listOf(d.edit { copy(port = "7400") }, d.edit { copy(token = "typed-token-0123456789") }))
            assertFalse("no old address with the new key, or the other way round", old.rebase(stored).dirty)
    }

    @Test fun errorsOnOtherPagesAreReportedSeparately() {
        // A stored value out of range (e.g. an old pref) blocks save; the page must say where.
        val bad = DevSettingsForm.Input.of(saved).copy(connectTimeoutMs = "50")
        val d = DevDraft(bad, bad, Page.SERVER).edit { copy(port = "7400") }
        assertFalse(d.canSave())
        assertTrue(DevPages.offPageErrors(d.result(), Page.SERVER).isEmpty())
        assertEquals(setOf(Field.CONNECT_TIMEOUT), DevPages.offPageErrors(d.result(), Page.ENGINES).keys)
    }

    @Test fun warningsGoToTheirPage() {
        val order = "When the Murmur server is unreachable, audio goes to OpenRouter."
        val all = listOf(DevSettingsForm.BOTH_OFF, DevSettingsForm.NO_HOST, DevSettingsForm.PLAINTEXT, DevSettingsForm.NO_TOKEN, DevSettingsForm.CLOUD_NO_CONSENT, order)
        assertEquals(listOf(DevSettingsForm.BOTH_OFF), DevPages.warningsFor(Page.HUB, all))
        assertEquals(listOf(DevSettingsForm.NO_HOST, DevSettingsForm.PLAINTEXT, DevSettingsForm.NO_TOKEN), DevPages.warningsFor(Page.SERVER, all))
        // D78: the consent warning names the page by its umbrella name, not one provider.
        assertEquals("Cloud speech has no consent yet. Pick OpenRouter again in Settings › Speech to text.", DevSettingsForm.CLOUD_NO_CONSENT)
    }

    // ---- route order ----

    // ---- Speech to text: ranked engines ----

    @Test fun enginesListInStoredOrderWithANewCloudLast() {
        assertEquals(listOf(Route.SERVER, Route.CLIENT, Route.CLOUD), DevPages.engines(saved))
        assertEquals(listOf(Route.CLIENT, Route.SERVER, Route.CLOUD), DevPages.engines(saved.copy(routeOrder = listOf(Route.CLIENT, Route.SERVER))))
        assertEquals(listOf(Route.CLOUD, Route.SERVER, Route.CLIENT), DevPages.engines(CloudPage.enableStt(saved, 1)))
    }

    @Test fun engineSwitches() {
        assertTrue(DevPages.engineOn(saved, Route.SERVER)); assertTrue(DevPages.engineOn(saved, Route.CLIENT)); assertFalse(DevPages.engineOn(saved, Route.CLOUD))
        assertTrue(DevPages.engineOn(CloudPage.enableStt(saved, 5), Route.CLOUD))
    }

    // ---- hub subtitles ----

    @Test fun serverSummaryNeverShowsTheToken() {
        val s = DevSummary.server(saved)
        assertEquals("100.64.0.10:7313 · unencrypted · key set", s)
        assertFalse(s.contains(saved.token))
        assertEquals("Not set", DevSummary.server(DevSettings.defaults()))
        assertEquals("box.ts.net:443 · TLS · pinned · no key", DevSummary.server(saved.copy(host = "https://box.ts.net", port = 443, tlsPinSha256 = "a".repeat(64), token = "")))
        assertEquals("Off · 100.64.0.10:7313", DevSummary.server(saved.copy(allowServer = false)))
        assertEquals("[2001:db8::1]:7313 · TLS · key set", DevSummary.server(saved.copy(host = "wss://[2001:db8::1]")))
    }

    @Test fun timeoutsSummary() = assertEquals("connect 2500 ms · commit 3000 ms", DevSummary.timeouts(saved.copy(connectTimeoutMs = 2500, commitTimeoutBaseMs = 3000)))

    @Test fun cloudSummary() {
        assertEquals("Speech off · Cleanup off", DevSummary.cloud(saved, hasKey = true))
        val noConsent = saved.copy(allowCloud = true, routeOrder = DevSettings.withCloudFirst(saved.routeOrder))
        assertEquals("Speech on, no consent · Cleanup off · no key", DevSummary.cloud(noConsent, hasKey = false))
        val ok = CloudPage.enableStt(saved, 1).let { it.copy(cloud = it.cloud.copy(monthlyBudgetUsd = 5.0)) }
        assertEquals("Speech on · Cleanup off · budget \$5.00", DevSummary.cloud(ok, hasKey = true))
    }

    @Test fun debugSummary() {
        assertEquals("Log off · audio off", DevSummary.debug(log = false, audio = false))
        assertEquals("Log on · audio kept", DevSummary.debug(log = true, audio = true))
    }

    @Test fun statusCardLastDictation() {
        assertNull(DevSummary.lastShort(null))
        val r = CommitResult(CommitStatus.FORMATTED, timings = Timings(totalMs = 900), route = RouteInfo(engine = "remote", server = "100.64.0.10:7313", clientMs = 412))
        assertEquals("Murmur server · client 412 ms", DevSummary.lastShort(r))
        val l = CommitResult(CommitStatus.FORMATTED, timings = Timings(totalMs = 650), route = RouteInfo(engine = "local", fallback = "connect_failed"))
        assertEquals("On-device (fallback: connect_failed) · total 650 ms", DevSummary.lastShort(l))
    }

}
