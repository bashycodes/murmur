package dev.murmur.session

import dev.murmur.bubble.BubbleButton
import dev.murmur.bubble.BubbleGeometry
import dev.murmur.bubble.BubbleUi
import dev.murmur.bubble.PreviewContent
import dev.murmur.core.CommitResult
import dev.murmur.core.FakeMurmurCore
import dev.murmur.core.FieldContext
import dev.murmur.core.SessionConfig
import dev.murmur.data.Contact
import dev.murmur.data.PluginOutcome
import dev.murmur.data.PluginRow
import dev.murmur.data.PluginSend
import dev.murmur.data.PluginTrace
import dev.murmur.data.Plugins
import dev.murmur.debug.DictationTrace
import dev.murmur.debug.InsertOutcome
import dev.murmur.session.DictationState.ErrorKind
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** startPlugin: record → STT → cleanup → the plugin's output; failure buttons; removed meanwhile. */
@OptIn(ExperimentalCoroutinesApi::class)
class PluginRunTest {
    private class FakeAudio : AudioSource {
        var sink: ((ShortArray, Int) -> Unit)? = null
        override fun start(onFrame: (ShortArray, Int) -> Unit): Boolean { sink = onFrame; return true }
        override fun stop() { sink = null }
        fun speak(ms: Int = 1000) { repeat(ms / 100) { sink?.invoke(ShortArray(1600) { 3000 }, 1600) } }
    }

    private val hook = PluginRow("va_1", "Notes", true, "webhook", "https://hooks.example.com/in?token=s3cret", "hooks.example.com", json = "{\"v\":1}")

    private class Host : DictationController.Host {
        var saved: PluginRow? = null
        val sends = mutableListOf<PluginSend>()
        val replies = ArrayDeque<PluginOutcome>()
        val inserted = mutableListOf<String>()
        val outcomes = mutableListOf<String?>()
        val events = mutableListOf<FeedbackEvent>()
        val traces = mutableListOf<DictationTrace>()
        var accepted = true
        val asked = mutableListOf<String>()
        var resent = 0
        override fun askPluginConsent(p: PluginRow): Boolean { if (accepted) return false; asked += p.host; return true }
        override fun pluginHostAccepted(p: PluginRow) = accepted
        var locked = false
        val waiting = mutableListOf<String>()
        override fun screenLocked() = locked
        override fun pluginAnswerWaits(name: String) { waiting += name }
        override fun pluginResent() { resent++ }
        val started = mutableListOf<String>()
        override fun pluginStarted(id: String) { started += id }
        override fun plugin(id: String) = saved?.takeIf { it.id == id }
        override fun runPlugin(send: PluginSend): PluginOutcome { sends += send; return replies.removeFirst() }
        override fun feedback(e: FeedbackEvent) { events += e }
        override suspend fun insert(text: String): Boolean { inserted += text; return true }
        val runs = mutableListOf<PluginTrace?>()
        override fun recordHistory(result: CommitResult, inserted: Boolean, appId: String?, outcome: String?) { outcomes += outcome; runs += result.plugin }
        override fun aiEngine() = "Your AI server"
        var book: List<Contact>? = null
        var readFails = false
        override fun contacts(): List<Contact>? = if (readFails) throw IllegalStateException("provider gone") else book
        var contactsPrompt = false
        val contactAsks = mutableListOf<String>()
        override fun askContacts(p: PluginRow): Boolean {
            if (!contactsPrompt || dev.murmur.data.Contacts.fields(p.ai).isEmpty()) return false
            contactAsks += p.id; return true
        }
        override fun hasMicPermission() = true
        override fun captureContext() = FieldContext(appId = "com.example.notes")
        override fun sessionConfig() = SessionConfig(languages = listOf("en"))
        override fun onRecordingActive(active: Boolean) = Unit
        override fun endpointSilenceMs(): Int? = 2000
        override fun onDictationTrace(trace: DictationTrace) { traces += trace }
    }

    private val audio = FakeAudio()
    private val host = Host().apply { saved = hook }
    private val core = FakeMurmurCore(transcript = "buy oat milk")

    private fun TestScope.controller() = DictationController(
        scope = backgroundScope, audio = audio, host = host, core = { core },
        commitDispatcher = StandardTestDispatcher(testScheduler), now = { currentTime }, wallClock = { 1_793_096_130_123L },
    ).also { it.onFieldFocusChanged(true) }

    private fun TestScope.dictate(c: DictationController, id: String = "va_1") {
        c.startPlugin(id)
        audio.speak(); advanceTimeBy(600)
        c.startPlugin(id) // a second call stops it, like the bubble's ✓
        advanceTimeBy(1_000); runCurrent()
    }

    @Test fun aWebhookGetsTheCleanedTextRawAndAppAndTheBubbleFlashes() = runTest {
        host.replies += PluginOutcome.Sent("Sent to Notes")
        val c = controller()
        c.startPlugin("va_1")
        val rec = c.state.value as DictationState.Recording
        assertEquals("Notes", rec.plugin)
        assertFalse("hands-free", rec.hold)
        assertFalse("a plugin's dictation is cleaned up", core.lastConfig!!.rawMode)
        assertEquals("Notes ▸ recording", PreviewContent.line(rec, null, null, true)!!.text)
        audio.speak(); advanceTimeBy(600)
        c.startPlugin("va_1")
        assertEquals("Sending to Notes…", PreviewContent.line(c.state.value, null, null, true)!!.text)
        advanceTimeBy(1_000); runCurrent()
        val s = host.sends.single()
        assertEquals(PluginSend("{\"v\":1}", "Notes", "buy oat milk", "buy oat milk", "com.example.notes", 1_793_096_130_123L, id = s.id), s)
        assertEquals(DictationState.Ready, c.state.value)
        assertEquals(DictationHint.PluginSent("Sent to Notes"), c.hint.value)
        assertEquals("Sent to Notes", PreviewContent.line(c.state.value, null, c.hint.value, true)!!.text)
        assertEquals(listOf<String>(), host.inserted)
        assertEquals(listOf<String?>(InsertOutcome.PLUGIN_SENT), host.outcomes)
        assertEquals("plugin", host.traces.single().mode)
    }

    @Test fun automationTextSkipsRecordingAndCleanupAndSendsItAsTextAndRaw() = runTest {
        host.replies += PluginOutcome.Sent("Sent to Notes")
        val c = controller()
        c.runPluginText("va_1", "call the dentist", "tasker")
        assertEquals("Sending to Notes…", PreviewContent.line(c.state.value, null, null, true)!!.text)
        assertEquals("the mic never opened", null, audio.sink)
        runCurrent()
        assertEquals(PluginSend("{\"v\":1}", "Notes", "call the dentist", "call the dentist", "tasker", 1_793_096_130_123L, id = host.sends.single().id), host.sends.single())
        assertEquals(null, core.lastConfig)
        assertEquals(DictationHint.PluginSent("Sent to Notes"), c.hint.value)
        assertEquals(listOf<String?>(InsertOutcome.PLUGIN_SENT), host.outcomes)
        assertEquals(listOf("va_1"), host.started)
    }

    @Test fun sentHintShowsForOneAndAHalfSeconds() = runTest {
        host.replies += PluginOutcome.Sent("Sent to Notes")
        val c = controller()
        c.runPluginText("va_1", "call the dentist", "tasker")
        runCurrent()
        assertEquals(DictationHint.PluginSent("Sent to Notes"), c.hint.value)
        advanceTimeBy(DictationController.SENT_HINT_MS - 1); runCurrent()
        assertEquals(DictationHint.PluginSent("Sent to Notes"), c.hint.value)
        advanceTimeBy(2); runCurrent()
        assertEquals(null, c.hint.value)
    }

    @Test fun automationTextRunsThePluginsAiStepLikeTheBubble() = runTest {
        host.saved = hook.copy(hasAi = true, ai = """{"prompt":"A task.","fields":[{"name":"title"}]}""")
        core.interpretReply = """{"ok":true,"fields":{"title":"Call the dentist"}}"""
        host.replies += PluginOutcome.Sent("Sent to Notes")
        val c = controller()
        c.runPluginText("va_1", "call the dentist", "tasker")
        runCurrent()
        assertEquals(listOf("call the dentist"), core.interprets)
        assertEquals("""{"title":"Call the dentist"}""", host.sends.single().fields)
        assertEquals(null, audio.sink)
    }

    @Test fun anAnswerWhileLockedWaitsForTheUnlock() = runTest {
        host.saved = hook.copy(sink = "popup", host = "")
        host.replies += PluginOutcome.Popup("secret reply")
        host.locked = true
        val c = controller()
        c.runPluginText("va_1", "read my message", "tasker")
        runCurrent()
        assertEquals("no card over the keyguard", DictationState.Ready, c.state.value)
        assertEquals(listOf("Notes"), host.waiting)
        assertEquals(listOf<String?>(InsertOutcome.PLUGIN_SHOWN), host.outcomes)
        host.locked = false
        c.unlocked()
        assertEquals(ErrorKind.CommandAnswer("secret reply"), (c.state.value as DictationState.Error).kind)
        c.unlocked()
        assertEquals("shown once", ErrorKind.CommandAnswer("secret reply"), (c.state.value as DictationState.Error).kind)
    }

    @Test fun automationTextToANewHostIsRefusedNotRecorded() = runTest {
        host.accepted = false
        val c = controller()
        c.runPluginText("va_1", "call the dentist", "")
        assertEquals(listOf<PluginSend>(), host.sends)
        assertEquals(listOf<String>(), host.asked)
        val k = (c.state.value as DictationState.Error).kind as ErrorKind.CommandFailed
        assertEquals("Run Notes once from the bubble to allow hooks.example.com", k.message)
        assertEquals(null, audio.sink)
    }

    @Test fun automationTextWaitsForNoDictation() = runTest {
        val c = controller()
        c.startPlugin("va_1")
        c.runPluginText("va_1", "hello", "")
        assertTrue(c.state.value is DictationState.Recording)
        assertEquals(listOf<PluginSend>(), host.sends)
    }

    @Test fun automationAppLabelsTheBodyOfASpokenRun() = runTest {
        host.replies += PluginOutcome.Sent("Sent to Notes")
        val c = controller()
        c.startPlugin("va_1", "tasker")
        audio.speak(); advanceTimeBy(600)
        c.startPlugin("va_1")
        advanceTimeBy(1_000); runCurrent()
        assertEquals("tasker", host.sends.single().app)
    }

    @Test fun aFailedSendOffersSendAgainCopyAndDismissAndResendsTheSameBody() = runTest {
        host.replies += PluginOutcome.Failed("Webhook failed (HTTP 500)")
        host.replies += PluginOutcome.Failed("Webhook failed: could not connect")
        host.replies += PluginOutcome.Sent("Sent to Notes")
        val c = controller()
        dictate(c)
        val k = (c.state.value as DictationState.Error).kind as ErrorKind.PluginFailed
        assertEquals("Webhook failed (HTTP 500)", k.message)
        assertTrue(FeedbackEvent.CommandFailed in host.events)
        assertEquals(listOf<String?>(InsertOutcome.PLUGIN_FAILED), host.outcomes)
        val u = BubbleUi(c.state.value)
        assertEquals(176f, BubbleGeometry.widthDp(u))
        assertEquals(listOf(BubbleButton.RESEND, BubbleButton.COPY, BubbleButton.DISMISS), BubbleGeometry.slots(u, 352f, 112f, { it * 2 }).map { it.button })
        assertEquals("Webhook failed (HTTP 500)", PreviewContent.line(c.state.value, null, null, true)!!.text)
        // D21: the failure the debug log keeps names the status, never the URL.
        val t = host.traces.single()
        assertEquals(InsertOutcome.PLUGIN_FAILED, t.insert.outcome)
        assertFalse(t.toString().contains("s3cret") || t.toString().contains("hooks.example.com"))
        // Nor can the failed state itself print the URL or the dictation.
        assertFalse(c.state.value.toString().let { "s3cret" in it || "oat milk" in it })

        c.resendPlugin(); runCurrent()
        assertEquals("Webhook failed: could not connect", ((c.state.value as DictationState.Error).kind as ErrorKind.PluginFailed).message)
        assertEquals(0, host.resent)
        c.resendPlugin(); runCurrent()
        assertEquals("the History row becomes sent", 1, host.resent)
        assertEquals(DictationState.Ready, c.state.value)
        assertEquals("Send again posts the same body", 1, host.sends.toSet().size)
        assertEquals(3, host.sends.size)
    }

    // ---- D210: ask before sending ----

    @Test fun askBeforeSendingShowsTheFieldsAndSendRunsTheOutputOnce() = runTest {
        host.saved = hook.copy(confirm = true, hasAi = true, ai = """{"prompt":"A message.","fields":[{"name":"to"},{"name":"message"}]}""")
        core.interpretReply = """{"ok":true,"fields":{"to":"Dana","message":"I'm 10 minutes late"}}"""
        host.replies += PluginOutcome.Sent("Sent to Notes")
        val c = controller()
        dictate(c)
        val k = (c.state.value as DictationState.Error).kind as ErrorKind.PluginConfirm
        assertEquals(ErrorKind.PluginConfirm("to: Dana\nmessage: I'm 10 minutes late", "Notes"), k)
        assertEquals("nothing sent before Send", listOf<PluginSend>(), host.sends)
        assertEquals(listOf<String?>(), host.outcomes)
        assertFalse("no error tone", FeedbackEvent.CommandFailed in host.events)
        assertEquals(listOf(BubbleButton.SEND, BubbleButton.DISMISS), BubbleGeometry.slots(BubbleUi(c.state.value), 232f, 112f, { it * 2 }).map { it.button })
        assertFalse("D21", c.state.value.toString().contains("Dana"))
        c.confirmPlugin(); runCurrent()
        c.confirmPlugin(); runCurrent()
        assertEquals("""{"to":"Dana","message":"I'm 10 minutes late"}""", host.sends.single().fields)
        assertEquals(DictationHint.PluginSent("Sent to Notes"), c.hint.value)
        assertEquals(listOf<String?>(InsertOutcome.PLUGIN_SENT), host.outcomes)
        val labels = host.runs.single()!!.steps.map { it.label }
        assertEquals(1, labels.count { it == PluginTrace.AI_FIELDS })
        assertEquals("the output is traced once, after Send", "Sends to hooks.example.com", labels.last())
    }

    @Test fun askBeforeSendingCancelRunsNothing() = runTest {
        host.saved = hook.copy(sink = "tasker", host = "", confirm = true)
        val c = controller()
        c.runPluginText("va_1", "silence my phone", "tasker")
        runCurrent()
        assertEquals("no AI step: the cleaned text", ErrorKind.PluginConfirm("silence my phone", "Notes"), (c.state.value as DictationState.Error).kind)
        c.dismissError(); runCurrent()
        assertEquals(DictationState.Ready, c.state.value)
        assertEquals(listOf<PluginSend>(), host.sends)
        assertEquals(listOf<String?>(InsertOutcome.CANCELLED), host.outcomes)
        c.confirmPlugin(); runCurrent()
        assertEquals("Send after Cancel does nothing", listOf<PluginSend>(), host.sends)
    }

    // ---- D211: a contact field ----

    private val chat = """{"prompt":"A chat message.","fields":[{"name":"to","contact":true},{"name":"message"}]}"""
    private val sams = listOf(Contact(1, "Sam Rivera", "15550104"), Contact(2, "Sam Cohen", "15550105"))
    private fun buttons(c: DictationController) = BubbleGeometry.slots(BubbleUi(c.state.value), 232f, 112f, { it * 2 }).map { it.button }

    @Test fun severalContactsAskWhichAndTheTappedOnesNumberIsSent() = runTest {
        host.saved = hook.copy(hasAi = true, ai = chat)
        host.book = sams
        core.interpretReply = """{"ok":true,"fields":{"to":"Sam","message":"I'm 10 minutes late"}}"""
        host.replies += PluginOutcome.Sent("Sent to Notes")
        val c = controller()
        dictate(c)
        val k = (c.state.value as DictationState.Error).kind as ErrorKind.PluginConfirm
        assertEquals("asked though Ask before sending is off", sams, k.pick!!.matches)
        assertEquals("no Send before a pick", listOf(BubbleButton.DISMISS), buttons(c))
        assertEquals("the pick list shows instead of the card", null, PreviewContent.line(c.state.value, null, null, true))
        c.confirmPlugin(); runCurrent()
        assertEquals(listOf<PluginSend>(), host.sends)
        c.pickContact(1); runCurrent()
        // Ask before sending is off: the tap sends.
        val f = JSONObject(host.sends.single().fields!!)
        assertEquals("15550105", f.getString("to.phone"))
        assertEquals("Sam Cohen", f.getString("to.name"))
        assertEquals("the spoken name stays", "Sam", f.getString("to"))
        assertEquals(listOf<String?>(InsertOutcome.PLUGIN_SENT), host.outcomes)
        assertFalse("no number in the trace", host.runs.single().toString().contains("15550105"))
    }

    @Test fun withAskBeforeSendingAPickStillWaitsForSend() = runTest {
        host.saved = hook.copy(hasAi = true, ai = chat, confirm = true)
        host.book = sams
        core.interpretReply = """{"ok":true,"fields":{"to":"Sam","message":"I'm 10 minutes late"}}"""
        host.replies += PluginOutcome.Sent("Sent to Notes")
        val c = controller()
        dictate(c)
        c.pickContact(1); runCurrent()
        val ask = (c.state.value as DictationState.Error).kind as ErrorKind.PluginConfirm
        assertEquals(null, ask.pick)
        assertEquals("to: Sam Cohen, +15550105\nmessage: I'm 10 minutes late", ask.text)
        assertEquals(listOf(BubbleButton.SEND, BubbleButton.DISMISS), buttons(c))
        assertEquals("nothing sent before Send", listOf<PluginSend>(), host.sends)
        c.confirmPlugin(); runCurrent()
        assertEquals("15550105", JSONObject(host.sends.single().fields!!).getString("to.phone"))
    }

    @Test fun contactsThatCantBeReadSayThatNotNoMatch() = runTest {
        host.saved = hook.copy(hasAi = true, ai = chat)
        host.readFails = true
        core.interpretReply = """{"ok":true,"fields":{"to":"Sam","message":"hi"}}"""
        val c = controller()
        dictate(c)
        assertEquals("Send to Notes?\nCouldn't read your contacts", PreviewContent.line(c.state.value, null, null, true)!!.text)
        assertEquals(listOf<PluginSend>(), host.sends)
    }

    @Test fun noContactSaysSoAndSendsNothing() = runTest {
        host.saved = hook.copy(hasAi = true, ai = chat)
        host.book = sams
        core.interpretReply = """{"ok":true,"fields":{"to":"Jordan","message":"hi"}}"""
        val c = controller()
        dictate(c)
        assertEquals("Send to Notes?\nNo contact named Jordan", PreviewContent.line(c.state.value, null, null, true)!!.text)
        assertEquals(listOf(BubbleButton.DISMISS), buttons(c))
        c.confirmPlugin(); c.pickContact(0); runCurrent()
        assertEquals(listOf<PluginSend>(), host.sends)
        c.dismissError(); runCurrent()
        assertEquals(DictationState.Ready, c.state.value)
        assertEquals(listOf<String?>(InsertOutcome.CANCELLED), host.outcomes)
    }

    @Test fun withoutTheContactsPermissionTheCardSaysSo() = runTest {
        host.saved = hook.copy(hasAi = true, ai = chat)
        core.interpretReply = """{"ok":true,"fields":{"to":"Sam","message":"hi"}}"""
        val c = controller()
        dictate(c)
        val k = (c.state.value as DictationState.Error).kind as ErrorKind.PluginConfirm
        assertTrue(k.pick!!.denied)
        assertEquals("a tappable row (opens settings) instead of the card", null, PreviewContent.line(c.state.value, null, null, true))
        assertEquals("Allow Contacts to find Sam", PreviewContent.noContact(k.pick!!))
        assertEquals(listOf(BubbleButton.DISMISS), buttons(c))
        assertEquals(listOf<PluginSend>(), host.sends)
    }

    @Test fun oneContactIsFilledInWithoutAsking() = runTest {
        host.saved = hook.copy(hasAi = true, ai = chat)
        host.book = sams + Contact(3, "Dana Levi", "15550100")
        core.interpretReply = """{"ok":true,"fields":{"to":"dana","message":"hi"}}"""
        host.replies += PluginOutcome.Sent("Sent to Notes")
        val c = controller()
        dictate(c)
        assertEquals("15550100", JSONObject(host.sends.single().fields!!).getString("to.phone"))
        assertEquals(DictationHint.PluginSent("Sent to Notes"), c.hint.value)
    }

    @Test fun autoFindsThePickedPluginsContactField() = runTest {
        host.saved = hook.copy(hasAi = true, ai = chat)
        host.book = sams + Contact(3, "Dana Levi", "15550100")
        core.routeReply = """{"ok":true,"id":"va_1","fields":{"to":"Dana","message":"hi"}}"""
        host.replies += PluginOutcome.Sent("Sent to Notes")
        val c = controller()
        dictate(c, Plugins.AUTO)
        assertEquals("15550100", JSONObject(host.sends.single().fields!!).getString("to.phone"))
    }

    @Test fun autoAsksForContactsForThePickedPlugin() = runTest {
        host.saved = hook.copy(hasAi = true, ai = chat)
        host.contactsPrompt = true
        core.routeReply = """{"ok":true,"id":"va_1","fields":{"to":"Dana","message":"hi"}}"""
        val c = controller()
        dictate(c, Plugins.AUTO)
        assertEquals("asked for the picked plugin, not Auto", listOf("va_1"), host.contactAsks)
        assertEquals(listOf<PluginSend>(), host.sends)
        assertEquals(listOf<String?>(InsertOutcome.CANCELLED), host.outcomes)
    }

    @Test fun aPopUpShowsTheAnswerCardWithCopy() = runTest {
        host.saved = hook.copy(sink = "popup")
        host.replies += PluginOutcome.Popup("Buy oat milk.")
        val c = controller()
        dictate(c)
        assertEquals(DictationState.Error(ErrorKind.CommandAnswer("Buy oat milk.")), c.state.value)
        assertEquals(listOf<String?>(InsertOutcome.PLUGIN_SHOWN), host.outcomes)
    }

    @Test fun aPastePluginTypesLikeADictation() = runTest {
        host.saved = hook.copy(sink = "paste")
        val c = controller()
        dictate(c)
        assertEquals(1, host.inserted.size)
        assertTrue("paste never goes through the output call", host.sends.isEmpty())
        assertEquals(listOf<String?>(InsertOutcome.INSERTED), host.outcomes)
    }

    @Test fun aPastePluginWithAnAiStepTypesWhatTheCorePicked() = runTest {
        host.saved = hook.copy(sink = "paste", hasAi = true, ai = """{"prompt":"Add emojis.","fields":[{"name":"text"}]}""")
        core.interpretReply = """{"ok":true,"fields":{"text":"Buy oat milk 🥛"}}"""
        host.replies += PluginOutcome.Paste("Buy oat milk 🥛")
        val c = controller()
        dictate(c)
        assertEquals(listOf("buy oat milk"), core.interprets)
        assertEquals("""{"text":"Buy oat milk 🥛"}""", host.sends.single().fields)
        assertEquals(listOf("Buy oat milk 🥛"), host.inserted)
        assertEquals(listOf<String?>(InsertOutcome.INSERTED), host.outcomes)
    }

    @Test fun aPastePluginWhoseAiFieldIsEmptyTypesTheDictation() = runTest {
        host.saved = hook.copy(sink = "paste", hasAi = true, ai = """{"prompt":"Add emojis.","fields":[{"name":"text"}]}""")
        core.interpretReply = """{"ok":true,"fields":{"text":null}}"""
        host.replies += PluginOutcome.Paste("buy oat milk") // the core's fallback
        val c = controller()
        dictate(c)
        assertEquals(listOf("buy oat milk"), host.inserted)
    }

    @Test fun aPastePluginsFailedAiStepTypesNothingAndSendAgainShowsTheText() = runTest {
        host.saved = hook.copy(sink = "paste", hasAi = true, ai = """{"prompt":"Add emojis.","fields":[{"name":"text"}]}""")
        core.interpretReply = """{"ok":false,"error":"AI couldn't read fields: its answer wasn't JSON"}"""
        val c = controller()
        dictate(c)
        assertTrue(((c.state.value as DictationState.Error).kind) is ErrorKind.PluginFailed)
        assertTrue(host.inserted.isEmpty())
        assertEquals(listOf<String?>(InsertOutcome.PLUGIN_FAILED), host.outcomes)
        core.interpretReply = """{"ok":true,"fields":{"text":"Buy oat milk 🥛"}}"""
        host.replies += PluginOutcome.Paste("Buy oat milk 🥛")
        c.resendPlugin(); runCurrent()
        assertEquals(DictationState.Error(ErrorKind.CommandAnswer("Buy oat milk 🥛")), c.state.value)
    }

    @Test fun aPluginRemovedOrChangedWhileRecordingRunsNothing() = runTest {
        val c = controller()
        c.startPlugin("va_1")
        host.saved = hook.copy(json = "{\"v\":2}")
        audio.speak(); advanceTimeBy(600)
        c.startPlugin("va_1"); advanceTimeBy(1_000); runCurrent()
        assertEquals(DictationState.Error(ErrorKind.CommandFailed(Plugins.GONE)), c.state.value)
        assertTrue(host.sends.isEmpty())
        assertEquals(listOf<String?>(InsertOutcome.PLUGIN_FAILED), host.outcomes)
    }

    @Test fun anUnknownOrOffPluginNeverRecords() = runTest {
        val c = controller()
        c.startPlugin("va_gone")
        assertEquals(DictationState.Error(ErrorKind.CommandFailed(Plugins.GONE)), c.state.value)
        assertEquals(null, audio.sink)
    }

    @Test fun aWebhookToANewHostOpensThePrivacySheetInsteadOfRecording() = runTest {
        host.accepted = false
        val c = controller()
        c.startPlugin("va_1")
        assertEquals(listOf("hooks.example.com"), host.asked)
        assertEquals(null, audio.sink)
        assertFalse(c.state.value is DictationState.Recording)
    }

    @Test fun onlyARealStartCountsAsAUseNotARefusalOrTheStop() = runTest {
        val c = controller()
        c.startPlugin("va_gone")
        advanceTimeBy(1000)
        host.accepted = false
        c.startPlugin("va_1")
        assertEquals(listOf("hooks.example.com"), host.asked)
        assertEquals("missing or refused: not counted", emptyList<String>(), host.started)
        host.accepted = true
        host.replies += PluginOutcome.Sent("Sent to Notes")
        advanceTimeBy(1000)
        dictate(c)
        assertEquals("the stopping call is not a second use", listOf("va_1"), host.started)
    }

    @Test fun cancelDropsThePlugin() = runTest {
        val c = controller()
        c.startPlugin("va_1")
        c.cancel()
        assertEquals(DictationState.Ready, c.state.value)
        advanceTimeBy(600)
        c.toggle(hold = false) // the next tap is a plain dictation again
        audio.speak(); advanceTimeBy(600); c.toggle(hold = false); advanceTimeBy(1_000); runCurrent()
        assertTrue(host.sends.isEmpty())
        assertEquals(1, host.inserted.size)
    }

    // ---- the AI step (design slice 4) ----

    private val ai = """{"prompt":"A task.","fields":[{"name":"title"}]}"""

    @Test fun anAiStepReadsFieldsOnTheCoreAndTheyGoWithTheSend() = runTest {
        host.saved = hook.copy(hasAi = true, ai = ai)
        core.interpretReply = """{"ok":true,"fields":{"title":"Buy oat milk"}}"""
        host.replies += PluginOutcome.Sent("Sent to Notes")
        val c = controller()
        dictate(c)
        assertEquals(listOf("buy oat milk"), core.interprets)
        val s = host.sends.single()
        assertEquals(ai, s.ai)
        assertEquals("""{"title":"Buy oat milk"}""", s.fields)
        assertEquals(DictationState.Ready, c.state.value)
        assertFalse("D21: the send never prints its fields", s.toString().contains("oat milk"))
    }

    @Test fun aFailedAiStepSendsNothingAndSendAgainReadsAgain() = runTest {
        host.saved = hook.copy(hasAi = true, ai = ai)
        core.interpretReply = """{"ok":false,"error":"AI couldn't read fields: its answer wasn't JSON"}"""
        val c = controller()
        dictate(c)
        val k = (c.state.value as DictationState.Error).kind as ErrorKind.PluginFailed
        assertEquals("AI couldn't read fields: its answer wasn't JSON", k.message)
        assertTrue("no output runs", host.sends.isEmpty())
        assertEquals(listOf<String?>(InsertOutcome.PLUGIN_FAILED), host.outcomes)
        assertTrue(FeedbackEvent.CommandFailed in host.events)
        assertEquals(listOf(BubbleButton.RESEND, BubbleButton.COPY, BubbleButton.DISMISS), BubbleGeometry.slots(BubbleUi(c.state.value), 352f, 112f, { it * 2 }).map { it.button })

        core.interpretReply = """{"ok":true,"fields":{"title":"Buy oat milk"}}"""
        host.replies += PluginOutcome.Failed("Webhook failed (HTTP 500)")
        host.replies += PluginOutcome.Sent("Sent to Notes")
        c.resendPlugin(); runCurrent()
        assertEquals(2, core.interprets.size)
        assertEquals("Webhook failed (HTTP 500)", ((c.state.value as DictationState.Error).kind as ErrorKind.PluginFailed).message)
        c.resendPlugin(); runCurrent()
        assertEquals("fields read once they worked: the same body again", 2, core.interprets.size)
        assertEquals(1, host.sends.toSet().size)
        assertEquals(DictationState.Ready, c.state.value)
    }

    @Test fun anAiStepWithNoEngineSaysWhy() = runTest {
        host.saved = hook.copy(sink = "popup", hasAi = true, ai = ai)
        val c = controller()
        dictate(c)
        val k = (c.state.value as DictationState.Error).kind as ErrorKind.PluginFailed
        assertTrue(k.message, k.message.startsWith("AI couldn't read fields: "))
    }

    // ---- the mode wheel with a selection (slice 11) ----

    @Test fun aSelectionGoesToTheWebhookWithNoRecordingAndNoCleanup() = runTest {
        host.replies += PluginOutcome.Sent("Sent to Notes")
        val c = controller()
        val recorded = mutableListOf<Pair<PluginSend, String>>()
        assertTrue(c.sendText("va_1", "Call the plumber on Monday", "com.example.reader") { s, o, _ -> recorded += s to o })
        assertEquals("Sending to Notes…", PreviewContent.line(c.state.value, null, null, true)!!.text)
        runCurrent()
        assertEquals(PluginSend("{\"v\":1}", "Notes", "Call the plumber on Monday", "Call the plumber on Monday", "com.example.reader", 1_793_096_130_123L, id = host.sends.single().id), host.sends.single())
        assertTrue("no microphone", audio.sink == null)
        assertEquals(null, core.lastConfig)
        assertEquals(DictationState.Ready, c.state.value)
        assertEquals(DictationHint.PluginSent("Sent to Notes"), c.hint.value)
        assertEquals(listOf("va_1"), host.started)
        assertEquals(InsertOutcome.PLUGIN_SENT, recorded.single().second)
    }

    @Test fun aFailedSelectionSendOffersSendAgain() = runTest {
        host.replies += PluginOutcome.Failed("Webhook failed (HTTP 500)")
        host.replies += PluginOutcome.Sent("Sent to Notes")
        val c = controller()
        c.sendText("va_1", "Sample selected words", "") { _, _, _ -> }
        runCurrent()
        assertTrue(((c.state.value as DictationState.Error).kind) is ErrorKind.PluginFailed)
        c.resendPlugin(); runCurrent()
        assertEquals(DictationState.Ready, c.state.value)
        assertEquals(1, host.sends.toSet().size)
    }

    @Test fun aSelectionSendKeepsThePrivacySheetAndTakesPastePlugins() = runTest {
        host.accepted = false
        val c = controller()
        assertFalse("the sheet opened instead: no haptic", c.sendText("va_1", "Sample selected words", "") { _, _, _ -> })
        runCurrent()
        assertEquals(listOf("hooks.example.com"), host.asked)
        assertTrue(host.sends.isEmpty())
        // D190: a paste plugin takes the selection too (here read-only: its answer shows in a card).
        host.saved = hook.copy(sink = "paste")
        host.replies += PluginOutcome.Paste("Sample")
        advanceTimeBy(1_000)
        assertTrue(c.sendText("va_1", "Sample selected words", "") { _, _, _ -> })
        runCurrent()
        assertEquals("Sample selected words", host.sends.single().text)
        assertEquals(DictationState.Error(ErrorKind.CommandAnswer("Sample")), c.state.value)
    }

    // ---- D187 / D190: a plugin on selected text ----

    // No AI step here (the AI's field is Rust's paste_field); the output's Paste is what replaces.
    private val shorter = PluginRow("va_s", "Make it shorter", true, "paste", json = "{\"v\":2}")

    /** [host] with a focused field whose selection is [selected]; what Command Mode's write got. */
    private class FieldHost(val base: Host, val selected: String) : DictationController.Host by base {
        val applied = mutableListOf<Pair<dev.murmur.command.CommandTarget.Field, String>>()
        override fun captureCommand() = dev.murmur.command.CommandTarget.Field("com.example.chat",
            dev.murmur.command.SelectionSnapshot("Hi $selected!", 3, 3 + selected.length))
        override suspend fun applyCommand(target: dev.murmur.command.CommandTarget.Field, text: String): Boolean { applied += target to text; return true }
    }

    private fun TestScope.fieldController(h: DictationController.Host) = DictationController(
        scope = backgroundScope, audio = audio, host = h, core = { core },
        commitDispatcher = StandardTestDispatcher(testScheduler), now = { currentTime }, wallClock = { 0L },
    ).also { it.onFieldFocusChanged(true) }

    @Test fun aSelectedTextPluginRunsAtOnceAndItsPasteReplacesTheSelection() = runTest {
        host.saved = shorter
        host.replies += PluginOutcome.Paste("Sample, shorter")
        val h = FieldHost(host, "sample text that is long")
        val c = fieldController(h)
        val recorded = mutableListOf<String>()
        assertTrue(c.sendText("va_s", "sample text that is long", "com.example.chat", editable = true) { _, o, _ -> recorded += o })
        runCurrent()
        assertTrue("no microphone", audio.sink == null)
        assertEquals(null, core.lastConfig)
        assertEquals("the selection is the text", "sample text that is long", host.sends.single().text)
        assertEquals("Sample, shorter", h.applied.single().second)
        assertEquals("sample text that is long", h.applied.single().first.selected)
        assertEquals(DictationState.Ready, c.state.value)
        assertEquals(listOf(InsertOutcome.INSERTED), recorded)
    }

    @Test fun aSelectionWithSpacesAroundItKeepsThemAroundTheAnswer() = runTest {
        host.saved = shorter
        host.replies += PluginOutcome.Paste("  Sample, shorter\n")
        // The wheel reads the selection trimmed; the field's selection has its spaces.
        val h = FieldHost(host, " sample text that is long\n")
        val c = fieldController(h)
        assertTrue(c.sendText("va_s", "sample text that is long", "", editable = true) { _, _, _ -> })
        runCurrent()
        assertEquals(" Sample, shorter\n", h.applied.single().second)
    }

    @Test fun aSelectedTextPasteShowsACardWhenTheSelectionCantBeReplaced() = runTest {
        host.saved = shorter
        // Read-only (a page the walk found), then a field whose selection is not the text the plugin got (cut at 10,000).
        for ((editable, selected) in listOf(false to "sample text", true to "something else")) {
            host.replies += PluginOutcome.Paste("Sample")
            val h = FieldHost(host, selected)
            val c = fieldController(h)
            assertTrue(c.sendText("va_s", "sample text", "", editable = editable) { _, _, _ -> })
            runCurrent()
            assertTrue(h.applied.isEmpty())
            assertEquals(DictationState.Error(ErrorKind.CommandAnswer("Sample")), c.state.value)
            advanceTimeBy(1_000)
        }
    }

    @Test fun withoutASelectionThePluginRecords() = runTest {
        // D190: tile, shortcut and Test run start it on what you say, whatever it was made for.
        host.saved = shorter
        val c = controller()
        c.startPlugin("va_s")
        assertEquals("Make it shorter", (c.state.value as DictationState.Recording).plugin)
    }

    @Test fun readAloudSpeaksTheSelectionWithTheStopCard() = runTest {
        val spoken = mutableListOf<String>()
        val h = object : DictationController.Host by host {
            override fun speak(text: String, lang: String, notice: (String) -> Unit, done: (error: String?) -> Unit) { spoken += text }
        }
        val c = DictationController(
            scope = backgroundScope, audio = audio, host = h, core = { core },
            commitDispatcher = StandardTestDispatcher(testScheduler), now = { currentTime }, wallClock = { 0L },
        ).also { it.onFieldFocusChanged(true) }
        assertTrue(c.readAloud("Sample selected words"))
        assertEquals(listOf("Sample selected words"), spoken)
        assertFalse("debounced: a second pick at once is refused", c.readAloud("Sample selected words"))
        assertEquals(DictationState.Error(ErrorKind.Speaking("Sample selected words")), c.state.value)
        assertEquals(listOf(BubbleButton.PAUSE, BubbleButton.DISMISS), BubbleGeometry.slots(BubbleUi(c.state.value), 352f, 112f, { it * 2 }).map { it.button })
    }

    @Test fun autoRunsThePickedPluginWithItsFieldsAndSkipsItsOwnAiStep() = runTest {
        host.saved = hook.copy(hasAi = true, ai = """{"prompt":"A task.","fields":[{"name":"title"}]}""")
        core.routeReply = """{"ok":true,"id":"va_1","fields":{"title":"Buy oat milk"}}"""
        host.replies += PluginOutcome.Sent("Sent to Notes")
        val c = controller()
        c.startPlugin(Plugins.AUTO)
        assertEquals("Auto ▸ recording", PreviewContent.line(c.state.value, null, null, true)!!.text)
        audio.speak(); advanceTimeBy(600)
        c.startPlugin(Plugins.AUTO)
        advanceTimeBy(1_000); runCurrent()
        assertEquals(listOf("buy oat milk"), core.routes)
        assertEquals("its own AI step is skipped", listOf<String>(), core.interprets)
        val s = host.sends.single()
        assertEquals("Notes", s.name)
        assertEquals("""{"title":"Buy oat milk"}""", s.fields)
        assertEquals(DictationHint.PluginSent("Sent to Notes"), c.hint.value)
        assertEquals(listOf<String?>(InsertOutcome.PLUGIN_SENT), host.outcomes)
        assertEquals("Auto itself is not counted as a plugin start", listOf<String>(), host.started)
    }

    @Test fun autoWithNoPluginThatFitsTypesItAsADictation() = runTest {
        core.routeReply = """{"ok":true,"id":null,"fields":null}"""
        val c = controller()
        dictate(c, Plugins.AUTO)
        assertEquals(listOf<PluginSend>(), host.sends)
        assertEquals(listOf("buy oat milk"), host.inserted)
        assertEquals(listOf<String?>(InsertOutcome.INSERTED), host.outcomes)
    }

    @Test fun autoThatCantPickSendsNothingAndSaysWhy() = runTest {
        core.routeReply = """{"ok":false,"error":"AI couldn't read fields: its answer wasn't JSON"}"""
        val c = controller()
        dictate(c, Plugins.AUTO)
        assertEquals(listOf<PluginSend>(), host.sends)
        assertEquals(listOf<String>(), host.inserted)
        assertEquals(listOf<String?>(InsertOutcome.PLUGIN_FAILED), host.outcomes)
        assertEquals(ErrorKind.CommandFailed("AI couldn't read fields: its answer wasn't JSON"), (c.state.value as DictationState.Error).kind)
    }

    @Test fun autoWhosePickWasRemovedMeanwhileSaysSoAndTypesNothing() = runTest {
        core.routeReply = """{"ok":true,"id":"va_gone","fields":null}"""
        val c = controller()
        dictate(c, Plugins.AUTO)
        assertEquals(listOf<PluginSend>(), host.sends)
        assertEquals(listOf<String>(), host.inserted)
        assertEquals(ErrorKind.CommandFailed(Plugins.GONE), (c.state.value as DictationState.Error).kind)
    }

    // ---- D180: what the run did, for History ----

    @Test fun autoTracesItsPickTheFieldsItReadAndTheOutput() = runTest {
        host.saved = hook.copy(hasAi = true, ai = """{"prompt":"A task.","fields":[{"name":"title"}]}""")
        core.routeReply = """{"ok":true,"id":"va_1","fields":{"title":"Add milk to the shopping list"}}"""
        host.replies += PluginOutcome.Sent("Sent to Notes")
        val c = controller()
        dictate(c, Plugins.AUTO)
        val t = host.runs.single()!!
        assertEquals("Notes", t.plugin)
        assertEquals("Notes", t.auto!!.picked)
        assertEquals(null, t.auto!!.error)
        assertEquals("Your AI server", t.engine)
        assertEquals(listOf(PluginTrace.AI_FIELDS_BY_AUTO, "Sends to hooks.example.com"), t.steps.map { it.label })
        assertEquals(listOf("title" to "Add milk to the shopping list"), t.steps[0].fields)
        assertTrue(t.steps.all { it.ok })
    }

    @Test fun autoWithNoPickTracesTheFallbackToADictation() = runTest {
        core.routeReply = """{"ok":true,"id":null,"fields":null}"""
        val c = controller()
        dictate(c, Plugins.AUTO)
        val t = host.runs.single()!!
        assertEquals(PluginTrace.Auto(null, t.auto!!.ms), t.auto)
        assertEquals(Plugins.AUTO_ROW.name, t.plugin)
        assertEquals(listOf<PluginTrace.Step>(), t.steps)
    }

    @Test fun aFailedStepIsTracedWithItsErrorRedacted() = runTest {
        host.saved = hook.copy(hasAi = true, ai = ai)
        core.interpretReply = """{"ok":true,"fields":{"title":"Buy oat milk"}}"""
        host.replies += PluginOutcome.Failed("Webhook failed (HTTP 401) at https://hooks.example.com/in?token=s3cret")
        val c = controller()
        dictate(c)
        val t = host.runs.single()!!
        assertEquals(null, t.auto)
        assertEquals(listOf(PluginTrace.AI_FIELDS, "Sends to hooks.example.com"), t.steps.map { it.label })
        assertEquals(listOf("title" to "Buy oat milk"), t.steps[0].fields)
        val out = t.steps[1]
        assertFalse(out.ok)
        assertEquals("Webhook failed (HTTP 401) at https://hooks.example.com/…", out.error)
        assertFalse("never the token", t.toJson().contains("s3cret"))
    }

    @Test fun aPastePluginTracesItsPaste() = runTest {
        host.saved = hook.copy(sink = "paste")
        val c = controller()
        dictate(c)
        assertEquals(listOf(PluginTrace.Step("Pastes where you are", true)), host.runs.single()!!.steps)
    }

    @Test fun aPlainDictationHasNoTrace() = runTest {
        val c = controller()
        c.toggle(false)
        audio.speak(); advanceTimeBy(600)
        c.toggle(false)
        advanceTimeBy(1_000); runCurrent()
        assertEquals(listOf<PluginTrace?>(null), host.runs)
    }

    @Test fun sendAgainTracesNothingAndTheNextRunGetsOnlyItsOwnSteps() = runTest {
        host.saved = hook.copy(hasAi = true, ai = ai)
        core.interpretReply = """{"ok":true,"fields":{"title":"Buy oat milk"}}"""
        host.replies += PluginOutcome.Failed("Webhook failed (HTTP 500)")
        host.replies += PluginOutcome.Sent("Sent to Notes")
        host.replies += PluginOutcome.Sent("Sent to Notes")
        val c = controller()
        dictate(c)
        val first = host.runs.single()!!
        assertEquals(listOf(true, false), first.steps.map { it.ok })
        // Send again, and a new dictation started while it may still run: neither writes into the other.
        c.resendPlugin()
        dictate(c)
        assertEquals(2, host.runs.size)
        assertEquals(first, host.runs[0])
        val next = host.runs[1]!!
        assertEquals(listOf(PluginTrace.AI_FIELDS, "Sends to hooks.example.com"), next.steps.map { it.label })
        assertTrue(next.steps.all { it.ok })
    }
}
