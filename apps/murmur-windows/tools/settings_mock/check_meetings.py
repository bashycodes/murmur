"""Headless check of the Meetings page (Notetaker, D45) against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_meetings.py [port]
The Notetaker is hidden in the release (D51), so this loads
/notetaker-on/settings.html: serve.py flips the UI switch there.
Checks the list (date, duration, app, failed status), opening a transcript
with Me / Others turns, the Transcript / Summary tabs (Transcript first,
arrow keys, each tab's scroll kept, Copy summary, summary in progress,
failed and none yet), the language menu (D215: its rows, transcribing again,
disabled without audio), copy, delete (after the confirm dialog), start and
stop from the page with the live indicator, the meeting detection setting
(D48: off by default, saved to prefs), and the meeting shortcut row in
Settings -> Shortcuts, the Beta badges (D136) and the empty
page of a fresh install (?meetings=0), Speaker 1, 2, 3 (?meetings=speakers),
and the search (?meetings=search):
the list, no result, clearing it, the marks in an open meeting, Enter and
Shift+Enter, a match only in the summary, redraws while typing, slow
replies, Enter or another page right after typing, and a run of events.
Exits non-zero on the first failed check. Writes
shots/meeting-{transcript,summary,list,empty,no-audio,speakers,search-list,search-none,search-open,search-summary}-{light,dark}.png
(gitignored).
"""
import sys
from pathlib import Path

from playwright.sync_api import sync_playwright

port = sys.argv[1] if len(sys.argv) > 1 else "8765"
out = Path(__file__).parent / "shots"
out.mkdir(exist_ok=True)


def check(cond, what):
    print(("ok   " if cond else "FAIL ") + what)
    if not cond:
        sys.exit(1)


with sync_playwright() as p:
    b = p.chromium.launch()
    pg = b.new_page(viewport={"width": 1280, "height": 800})
    errors = []
    pg.on("pageerror", lambda e: errors.append(str(e)))
    pg.goto(f"http://127.0.0.1:{port}/notetaker-on/settings.html")
    pg.wait_for_timeout(300)
    nav = pg.locator('.lw-sidebar [data-page="meetings"]')
    check(nav.inner_text().split() == ["Meetings", "Beta"], f"nav says Meetings + Beta: {nav.inner_text()!r}")
    nav.click()
    pg.wait_for_timeout(200)
    check(pg.is_visible("#page_meetings"), "Meetings page shown")
    for scheme in ("light", "dark"):
        pg.emulate_media(color_scheme=scheme)
        pg.mouse.move(0, 0)
        pg.wait_for_timeout(500)
        pg.screenshot(path=str(out / f"meeting-list-{scheme}.png"))
    pg.emulate_media(color_scheme="light")
    rows = pg.locator("#mt_list .lw-mt-row")
    check(rows.count() == 4, f"four meetings listed ({rows.count()})")
    first = rows.nth(0).inner_text()
    check("25 min" in first and "teams" in first, f"duration + app: {first!r}")
    check("Thanks for joining" in first, "preview line")
    failed = rows.nth(3).inner_text()
    check("Failed: speech model not found" in failed, f"failed status (oldest, last): {failed!r}")
    check(pg.locator('#mt_list [data-id="m1"] [aria-label="Transcribe again"]').count() == 1, "retry on a failed meeting")

    # Open the transcript.
    pg.click('#mt_list [data-id="m2"] .lw-mt-open')
    pg.wait_for_timeout(200)
    check(pg.is_visible("#mt_detail") and not pg.is_visible("#mt_list_view"), "transcript view")
    check(pg.inner_text("#mt_sub").endswith("7 parts on the Murmur server, 1 on this PC"), "route that transcribed it")
    check(not pg.is_visible("#mt_detect_card"), "no auto-record card in the detail view")
    langs = pg.eval_on_selector_all("#mt_lang option", "els => els.map(e => e.textContent)")
    check(langs == ["Language", "Automatic", "Hebrew", "English", "Mixed"], f"language menu: {langs}")
    check(pg.input_value("#mt_lang") == "" and pg.is_disabled("#mt_lang option >> nth=0"), "none stored: starts on a row that can't be picked")
    check(pg.is_enabled("#mt_lang") and not pg.is_visible("#mt_lang_why"), "language menu on while the audio is kept")
    # Another meeting's progress leaves the menu's rows alone (it may be open).
    pg.evaluate("""() => {
      window.__row = document.querySelector("#mt_lang").options[1];
      window.__emit("meetings:changed", { recording: null, transcribing: { id: "other", percent: 41 }, queued: 0, warning: "" });
    }""")
    pg.wait_for_timeout(200)
    check(pg.evaluate("window.__row === document.querySelector('#mt_lang').options[1]"), "progress keeps the menu's rows")
    pg.select_option("#mt_lang", "auto")
    pg.wait_for_timeout(200)
    check("Transcribing… 40%" in pg.inner_text("#mt_sub") and pg.is_disabled("#mt_lang"), "picking Automatic transcribes again")
    check(pg.locator("#mt_turns .lw-mt-turn").count() == 3 and pg.is_enabled("#mt_copy"), "the old transcript stays, and can be copied")
    pg.wait_for_timeout(1000)
    check(pg.input_value("#mt_lang") == "auto" and pg.is_enabled("#mt_lang"), "done, the pick is kept")
    check(pg.locator("#mt_lang option").count() == 4, "a stored language: only real rows")
    who = pg.eval_on_selector_all("#mt_turns .lw-mt-who", "els => els.map(e => e.textContent)")
    check(who == ["Me", "Others", "Me"], f"speakers in order: {who}")
    stamps = pg.eval_on_selector_all("#mt_turns .lw-mt-stamp", "els => els.map(e => e.textContent)")
    check(stamps == ["0:01", "0:05", "0:12"], f"stamps: {stamps}")

    # Tabs: Transcript first, an accessible tablist.
    def tab_state():
        return pg.eval_on_selector_all(
            "#mt_tabs [role=tab]",
            "els => els.map(e => [e.textContent, e.getAttribute('aria-selected'), e.tabIndex])",
        )

    check(tab_state() == [["Transcript", "true", 0], ["Summary", "false", -1], ["Ask", "false", -1]], f"opens on Transcript: {tab_state()}")
    check(pg.is_visible("#mt_turns") and not pg.is_visible("#mt_panel_summary"), "transcript panel shown")
    check(pg.is_visible("#mt_copy") and not pg.is_visible("#mt_copy_summary"), "Copy transcript on the Transcript tab")
    check(pg.get_attribute("#mt_panel_summary", "aria-labelledby") == "mt_tab_summary", "panel labelled by its tab")
    pg.click("#mt_tab_summary")
    check(tab_state()[1][1] == "true" and pg.is_visible("#mt_panel_summary") and not pg.is_visible("#mt_turns"), "Summary tab by click")
    check(pg.is_visible("#mt_copy_summary") and not pg.is_visible("#mt_copy"), "Copy summary on the Summary tab")
    check(pg.inner_text("#mt_summary_by") == "by the Murmur server", f"by engine: {pg.inner_text('#mt_summary_by')!r}")
    check(pg.locator("#mt_items li").count() == 2, "action items")
    pg.click("#mt_copy_summary")
    pg.wait_for_timeout(100)
    want = ("The release plan was reviewed; the installer build is ready for testing.\n\nAction items:\n"
            "- Me: try the installer on the laptop tonight\n- Others: share the test notes by Monday")
    check(pg.evaluate("window.__copied") == want, f"copy summary: {pg.evaluate('window.__copied')!r}")
    # Arrow keys move along the tabs and focus the new one.
    pg.focus("#mt_tab_summary")
    pg.keyboard.press("ArrowLeft")
    check(tab_state()[0][1] == "true" and pg.evaluate("document.activeElement.id") == "mt_tab_transcript", "ArrowLeft to Transcript")
    pg.keyboard.press("ArrowRight")
    check(tab_state()[1][1] == "true" and pg.evaluate("document.activeElement.id") == "mt_tab_summary", "ArrowRight to Summary")
    pg.keyboard.press("ArrowRight")
    pg.keyboard.press("ArrowRight")
    check(tab_state()[0][1] == "true", "ArrowRight wraps to Transcript")
    # Each tab keeps its scroll position (a short window so the page scrolls).
    pg.set_viewport_size({"width": 1280, "height": 360})
    main = "document.querySelector('#page_meetings').closest('.lw-main')"
    pg.evaluate(f"{main}.scrollTop = 120")
    top = pg.evaluate(f"{main}.scrollTop")
    check(top > 0, f"transcript scrolled ({top})")
    # Clicked in script: Playwright's click would scroll the tab into view first.
    pg.evaluate("document.getElementById('mt_tab_summary').click()")
    pg.evaluate(f"{main}.scrollTop = 0")
    pg.evaluate("document.getElementById('mt_tab_transcript').click()")
    check(pg.evaluate(f"{main}.scrollTop") == top, "transcript scroll kept")
    pg.set_viewport_size({"width": 1280, "height": 800})
    # Summary in progress (Regenerate), then done again; the tab stays put.
    pg.click("#mt_tab_summary")
    pg.click("#mt_regen")
    pg.wait_for_timeout(150)
    check(pg.inner_text("#mt_summary_state").startswith("Writing the summary"), "in progress")
    check(pg.is_disabled("#mt_regen") and pg.is_disabled("#mt_copy_summary"), "no Regenerate / Copy while writing")
    pg.wait_for_timeout(900)
    check(not pg.is_visible("#mt_summary_state") and not pg.is_disabled("#mt_copy_summary"), "done again")
    check(tab_state()[1][1] == "true", "a refresh keeps the Summary tab")
    for scheme in ("light", "dark"):
        pg.emulate_media(color_scheme=scheme)
        pg.click("#mt_tab_transcript")
        pg.mouse.move(0, 0)
        pg.wait_for_timeout(500)  # past the colour transitions
        pg.screenshot(path=str(out / f"meeting-transcript-{scheme}.png"), full_page=True)
        pg.click("#mt_tab_summary")
        pg.mouse.move(0, 0)
        pg.wait_for_timeout(500)
        pg.screenshot(path=str(out / f"meeting-summary-{scheme}.png"), full_page=True)
    pg.emulate_media(color_scheme="light")

    # Failed summary: says why, offers Regenerate; another meeting opens on Transcript.
    pg.click("#mt_back")
    pg.wait_for_timeout(200)
    pg.click('#mt_list [data-id="m3"] .lw-mt-open')
    pg.wait_for_timeout(200)
    check(tab_state()[0][1] == "true", "another meeting opens on Transcript")
    pg.click("#mt_tab_summary")
    check(pg.inner_text("#mt_summary_state") == "No summary: the server did not answer", "failed state")
    check(pg.inner_text("#mt_regen") == "Regenerate" and not pg.is_disabled("#mt_regen"), "failed offers Regenerate")
    check(pg.is_disabled("#mt_copy_summary"), "nothing to copy when failed")
    # None yet: offers Summarise.
    pg.click("#mt_back")
    pg.wait_for_timeout(200)
    pg.click('#mt_list [data-id="m0"] .lw-mt-open')
    pg.wait_for_timeout(200)
    pg.click("#mt_tab_summary")
    check(pg.inner_text("#mt_summary_state") == "No summary yet", "none yet")
    check(pg.inner_text("#mt_regen") == "Summarise", "none yet offers Summarise")
    check(pg.is_disabled("#mt_lang") and pg.is_visible("#mt_lang_why"), "language menu off, with the reason, once the audio is gone")
    pg.click("#mt_tab_transcript")
    for scheme in ("light", "dark"):
        pg.emulate_media(color_scheme=scheme)
        pg.mouse.move(0, 0)
        pg.wait_for_timeout(500)
        pg.screenshot(path=str(out / f"meeting-no-audio-{scheme}.png"))
    pg.emulate_media(color_scheme="light")
    check(pg.is_disabled("#mt_copy_summary"), "nothing to copy yet")
    pg.click("#mt_back")
    pg.wait_for_timeout(200)
    pg.click('#mt_list [data-id="m2"] .lw-mt-open')
    pg.wait_for_timeout(200)

    pg.click("#mt_copy")
    pg.wait_for_timeout(100)
    copied = pg.evaluate("window.__copied") or ""
    check(copied.startswith("Me: Thanks") and "\nOthers: Sounds good" in copied, "copy")

    # Delete: cancel keeps it, OK removes it.
    pg.click("#mt_delete")
    pg.wait_for_timeout(100)
    check(pg.evaluate("document.getElementById('mt_del_dlg').open"), "confirm dialog")
    pg.click("#mt_del_cancel")
    pg.wait_for_timeout(100)
    check(pg.is_visible("#mt_detail"), "cancel keeps the meeting")
    pg.click("#mt_delete")
    pg.wait_for_timeout(100)
    pg.click("#mt_del_ok")
    pg.wait_for_timeout(200)
    check(pg.is_visible("#mt_list_view") and rows.count() == 3, "deleted, back on the list")

    # Start / stop from the page.
    pg.click("#mt_toggle")
    pg.wait_for_timeout(200)
    check(pg.is_visible("#mt_live") and "Recording" in pg.inner_text("#mt_live"), "recording indicator")
    check(pg.inner_text("#mt_toggle") == "Stop recording", "button says Stop")
    pg.click("#mt_toggle")
    pg.wait_for_timeout(200)
    check(pg.inner_text("#mt_toggle") == "Start recording", "stopped")
    check(rows.count() == 4 and "Waiting to be transcribed" in rows.nth(0).inner_text(), "new meeting queued")

    # Meeting detection (D48): off by default, saved to prefs.
    check(pg.input_value("#mt_detect") == "off", "detection off by default")
    pg.select_option("#mt_detect", "ask")
    pg.wait_for_timeout(200)
    saved = pg.evaluate("window.__TAURI__.core.invoke('get_prefs').then(p => p.meeting_detection)")
    check(saved == "ask", f"detection saved: {saved!r}")

    # The shortcut row.
    pg.evaluate("window.__goPage('settings-shortcuts')")
    pg.wait_for_timeout(200)
    check(pg.locator("#meeting").count() == 1, "meeting shortcut field in Shortcuts")
    check(errors == [], f"no page errors {errors}")

    # A fresh install: no meetings, the empty page.
    pg.goto(f"http://127.0.0.1:{port}/notetaker-on/settings.html?meetings=0")
    pg.wait_for_timeout(300)
    pg.click('.lw-sidebar [data-page="meetings"]')
    pg.wait_for_timeout(200)
    check(pg.locator("#mt_list .lw-mt-row").count() == 0, "no meetings listed")
    check(pg.is_visible("#mt_empty"), "empty page")
    for scheme in ("light", "dark"):
        pg.emulate_media(color_scheme=scheme)
        pg.mouse.move(0, 0)
        pg.wait_for_timeout(500)
        pg.screenshot(path=str(out / f"meeting-empty-{scheme}.png"))

    # The others told apart (D223).
    pg.goto(f"http://127.0.0.1:{port}/notetaker-on/settings.html?meetings=speakers")
    pg.wait_for_timeout(300)
    pg.click('.lw-sidebar [data-page="meetings"]')
    pg.click('#mt_list [data-id="m6"] .lw-mt-open')
    pg.wait_for_timeout(200)
    who = pg.eval_on_selector_all("#mt_turns .lw-mt-who", "els => els.map(e => e.textContent)")
    check(who == ["Me", "Speaker 1", "Speaker 2", "Speaker 3", "Me", "Speaker 3", "Others", "Speaker 1"], f"who spoke: {who}")
    lefts = pg.eval_on_selector_all("#mt_turns .lw-mt-said", "els => [...new Set(els.map(e => Math.round(e.getBoundingClientRect().left)))]")
    check(len(lefts) == 1, f"the texts line up: {lefts}")
    highs = pg.eval_on_selector_all("#mt_turns .lw-mt-who", "els => [...new Set(els.map(e => Math.round(e.getBoundingClientRect().height)))]")
    check(len(highs) == 1, f"every label is on one line: {highs}")
    for scheme in ("light", "dark"):
        pg.emulate_media(color_scheme=scheme)
        pg.mouse.move(0, 0)
        pg.wait_for_timeout(500)
        pg.screenshot(path=str(out / f"meeting-speakers-{scheme}.png"))
    pg.click("#mt_copy")
    pg.wait_for_timeout(100)
    check("\nSpeaker 2: I can bring" in pg.evaluate("window.__copied"), "copied with the labels")

    # Search.
    pg.goto(f"http://127.0.0.1:{port}/notetaker-on/settings.html?meetings=search")
    pg.wait_for_timeout(300)
    pg.click('.lw-sidebar [data-page="meetings"]')
    pg.wait_for_timeout(200)

    def shoot(name):
        for scheme in ("light", "dark"):
            pg.emulate_media(color_scheme=scheme)
            pg.mouse.move(0, 0)
            pg.wait_for_timeout(500)
            pg.screenshot(path=str(out / f"meeting-{name}-{scheme}.png"))
        pg.emulate_media(color_scheme="light")

    def find(text):
        pg.fill("#mt_query", text)
        pg.wait_for_timeout(300)

    def ids():
        return pg.eval_on_selector_all("#mt_list .lw-mt-row", "els => els.map(e => e.dataset.id)")

    def redraw():
        pg.evaluate("""() => window.__emit("meetings:changed", { recording: null, transcribing: { id: "other", percent: 41 }, queued: 0, warning: "" })""")
        pg.wait_for_timeout(100)

    found = lambda: pg.inner_text("#mt_found")
    now = "document.querySelector('#mt_detail mark[aria-current]')"
    in_view = f"(() => {{ const r = {now}.getBoundingClientRect(), s = document.querySelector('.lw-mt-search').getBoundingClientRect(); return r.top > s.bottom && r.bottom < innerHeight && s.top >= 0 && s.top < 180; }})()"
    check(ids() == ["m5", "m2", "m0", "m3", "m1"], f"all of them before a search: {ids()}")
    pg.get_by_role("searchbox", name="Search your meetings").focus()
    pg.keyboard.type("installer", delay=30)
    pg.wait_for_timeout(300)
    check(ids() == ["m2"], f"only the meetings with the text: {ids()}")
    redraw()
    check(ids() == ["m2"] and pg.input_value("#mt_query") == "installer", "progress keeps the search")
    check(pg.evaluate("document.activeElement.id") == "mt_query", "and the focus")
    find("SPRING fair")
    check(ids() == ["m5"], "title, any case")
    find("e")
    shoot("search-list")
    find("<i>zebra</i> .*")
    check(ids() == [] and pg.is_visible("#mt_none") and not pg.is_visible("#mt_empty"), "no result says so")
    shoot("search-none")
    find("")
    check(len(ids()) == 5 and not pg.is_visible("#mt_none"), "cleared: all of them again")

    # By keyboard from the box to the first match, far down the transcript.
    pg.focus("#mt_query")
    find("lantern")
    for _ in range(5):
        pg.keyboard.press("Tab")
        if pg.evaluate("document.activeElement.className") == "lw-mt-open":
            break
    pg.keyboard.press("Enter")
    pg.wait_for_timeout(300)
    check(pg.is_visible("#mt_detail") and found() == "1 of 3", f"opened on its first match: {found()!r}")
    check(pg.evaluate(in_view), "the first match and the box are in view")
    check(pg.evaluate("document.activeElement.id") == "mt_query", "the box has the focus")
    shoot("search-open")
    pg.keyboard.press("Enter")
    check(found() == "2 of 3" and tab_state()[0][1] == "true", "Enter: the next match")
    pg.keyboard.press("Enter")
    check(found() == "3 of 3" and tab_state()[1][1] == "true" and pg.evaluate(in_view), "then the one in the summary, on its tab")
    pg.keyboard.press("Shift+Enter")
    check(found() == "2 of 3" and tab_state()[0][1] == "true" and pg.evaluate(in_view), "Shift+Enter: back to the transcript")
    top = pg.evaluate(f"{main}.scrollTop")
    redraw()
    check(found() == "2 of 3" and pg.evaluate(f"{main}.scrollTop") == top, "progress keeps the match and the scroll")
    pg.keyboard.press("Enter")
    pg.keyboard.press("Enter")
    check(found() == "1 of 3", "round to the first")
    pg.click("#mt_tab_summary")
    pg.focus("#mt_query")
    pg.keyboard.press("Enter")
    check(found() == "3 of 3" and tab_state()[1][1] == "true", "goes on in the tab that is shown")

    # The same box searches the open meeting.
    pg.focus("#mt_query")
    pg.keyboard.press("Control+a")
    pg.keyboard.type("orchestra", delay=30)
    pg.wait_for_timeout(300)
    check(found() == "1 of 1" and tab_state()[1][1] == "true", "only in the summary: its tab")
    check(pg.inner_text("#mt_items mark") == "orchestra", "marked in the action items")
    check(pg.evaluate("document.activeElement.id") == "mt_query", "typing keeps the focus")
    shoot("search-summary")
    find("הפגישה מחר")
    check(pg.locator("#mt_turns mark").count() == 12 and tab_state()[0][1] == "true", "Hebrew without vowel marks")
    check(pg.inner_text(f"#mt_turns mark >> nth=0") == "הַפְּגִישָׁה מָחָר", "marked with its vowel marks")
    find("<b>fair</b> & (a+b)*")
    check(pg.locator("#mt_turns mark").count() == 12 and pg.locator("#mt_turns b").count() == 0, "text stays text, never HTML")
    find("zebra")
    check(found() == "No matches" and pg.locator("#mt_detail mark").count() == 0, "no match in the meeting")
    pg.click("#mt_back")
    pg.wait_for_timeout(200)
    check(ids() == [] and found() == "", "back on the list, the search is kept")
    find("the installer build is ready for")
    pg.click('#mt_list [data-id="m2"] .lw-mt-open')
    pg.wait_for_timeout(200)
    check(found() == "1 of 2", "another meeting opens on its own first match")
    find("")
    check(found() == "" and pg.locator("#mt_detail mark").count() == 0, "cleared: no marks")
    pg.click("#mt_back")
    pg.wait_for_timeout(200)
    check(len(ids()) == 5, "and the whole list")
    # A meeting found by its title alone.
    pg.evaluate("window.__TAURI__.core.invoke('meeting_rename', { id: 'm0', title: 'Kiosk rota' })")
    find("kiosk")
    pg.click('#mt_list [data-id="m0"] .lw-mt-open')
    pg.wait_for_timeout(200)
    check(found() == "In the title" and tab_state()[0][1] == "true", f"only in the title: says so ({found()!r})")
    pg.click("#mt_back")
    find("")
    # Going back while the meeting is still being read stays on the list.
    pg.click('#mt_list [data-id="m2"] .lw-mt-open')
    pg.wait_for_timeout(200)
    pg.evaluate("""() => { window.__emit("meetings:changed", { recording: null, transcribing: null, queued: 0, warning: "" }); document.getElementById("mt_back").click(); }""")
    pg.wait_for_timeout(200)
    check(pg.is_visible("#mt_list_view") and not pg.is_visible("#mt_detail"), "Back wins over a redraw")

    # Slow replies: `window.__slow(cmd, args)` = how many ms each one takes.
    pg.evaluate("""() => {
      const core = window.__TAURI__.core, real = core.invoke;
      window.__running = 0;
      window.__most = 0;
      core.invoke = async (cmd, args) => {
        const reply = await real(cmd, args), ms = window.__slow?.(cmd, args) ?? 0;
        if (cmd === "meeting_list") window.__most = Math.max(window.__most, ++window.__running);
        if (ms) await new Promise((done) => setTimeout(done, ms));
        if (cmd === "meeting_list") window.__running--;
        return reply;
      };
    }""")
    row = lambda id: f"document.querySelector('#mt_list [data-id=\"{id}\"] .lw-mt-open').click()"
    first_line = lambda: pg.inner_text("#mt_turns .lw-mt-said >> nth=0")
    for a_ms, b_ms in ((50, 200), (200, 50)):
        pg.evaluate(f"window.__slow = (cmd, args) => cmd === 'meeting_get' ? (args.id === 'm2' ? {a_ms} : {b_ms}) : 0")
        pg.evaluate(f"() => {{ {row('m2')}; {row('m0')}; }}")
        pg.wait_for_timeout(120)
        check(pg.is_visible("#mt_detail") == (b_ms < 120), f"the first click's reply opens nothing ({a_ms} / {b_ms} ms)")
        pg.wait_for_timeout(250)
        check(first_line().startswith("Can you send the budget"), f"the last click wins ({a_ms} / {b_ms} ms)")
        pg.click("#mt_back")
        pg.wait_for_timeout(100)
    pg.evaluate("window.__slow = null")

    # A search in an open meeting reads no file, and has its newest version.
    pg.click('#mt_list [data-id="m5"] .lw-mt-open')
    pg.wait_for_timeout(200)
    pg.evaluate("window.__TAURI__.core.invoke('meeting_rename', { id: 'm5', title: 'Autumn fair' })")
    pg.wait_for_timeout(100)
    pg.evaluate("window.__mockCalls.length = 0")
    find("lantern")
    check(found() == "1 of 3" and pg.evaluate("window.__mockCalls.length") == 0, "searched without a read")
    check(pg.input_value("#mt_title") == "Autumn fair", "in the version the last event brought")
    # Enter right after typing: the new text's matches, not the old ones.
    pg.keyboard.press("Enter")
    pg.fill("#mt_query", "fair")
    pg.keyboard.press("Enter")
    now_said = pg.inner_text("#mt_detail mark[aria-current]")
    check(found().startswith("2 of ") and now_said == "fair", f"Enter while typing: in the new matches ({found()!r}, {now_said!r})")
    pg.wait_for_timeout(300)
    check(found().startswith("2 of "), "and it stays there")
    # Leaving the page right after typing: the next page's scroll is left alone.
    pg.set_viewport_size({"width": 1280, "height": 360})
    pg.fill("#mt_query", "lantern")
    pg.evaluate("window.__goPage('home')")
    pg.evaluate(f"{main}.scrollTop = 50")
    check(pg.evaluate(f"{main}.scrollTop") == 50, "the next page is scrolled")
    pg.wait_for_timeout(350)
    check(pg.evaluate(f"{main}.scrollTop") == 50, "and a late search leaves it there")
    pg.set_viewport_size({"width": 1280, "height": 800})
    pg.click('.lw-sidebar [data-page="meetings"]')
    pg.wait_for_timeout(200)
    check(found() == "1 of 3", f"back on the page: the new text's matches ({found()!r})")
    pg.click("#mt_back")
    pg.wait_for_timeout(200)

    # Progress events faster than the list is read: results still show.
    pg.evaluate("""() => {
      window.__most = 0;
      window.__slow = (cmd) => (cmd === "meeting_list" ? 150 : 0);
      window.__storm = setInterval(() => window.__emit("meetings:changed", { recording: null, transcribing: { id: "other", percent: 41 }, queued: 0, warning: "" }), 40);
    }""")
    pg.fill("#mt_query", "installer")
    pg.wait_for_timeout(700)
    check(ids() == ["m2"], f"results show while events keep coming: {ids()}")
    pg.evaluate("clearInterval(window.__storm)")
    check(pg.evaluate("window.__most") == 1, "one read of the list at a time")
    pg.wait_for_timeout(400)
    find("")
    pg.wait_for_timeout(200)
    check(len(ids()) == 5, "and the last read is drawn")
    check(errors == [], f"no page errors {errors}")
    b.close()
print("MEETINGS PAGE CHECK PASSED")
