"""Headless check of naming a meeting's speakers (D226) against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_meeting_speakers.py [port] [shots dir]
Meetings › a call of four (?meetings=speakers): a click on a label, or Enter on
it, opens a box; Enter and leaving the box or the window save, Esc brings the old
name back; every turn of that speaker changes; the same name twice, an emptied
one, a long and a Hebrew one; a refused or failed one stays and says why, also
when the click hid the box; another meeting's progress leaves the box and the
focus alone; a label clicked while another's box is open opens too; copy and the
search use the name; the language menu and Transcribe again ask first.
Writes meeting-speakers-{names,typing,refused,again}-{light,dark}.png to the
shots dir (default shots/, gitignored). Exits non-zero on a failed check.
"""
import sys
from pathlib import Path

from playwright.sync_api import sync_playwright

port = sys.argv[1] if len(sys.argv) > 1 else "8765"
out = Path(sys.argv[2]) if len(sys.argv) > 2 else Path(__file__).parent / "shots"
out.mkdir(parents=True, exist_ok=True)
fails = []
errors = []
NUMBERS = ["Me", "Speaker 1", "Speaker 2", "Speaker 3", "Me", "Speaker 3", "Others", "Speaker 1"]
LONG = "Alexandrina Montgomery-Featherstonehaugh"


def check(name, cond, extra=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  ({extra})" if not cond else ""))
    if not cond:
        fails.append(name)


with sync_playwright() as p:
    b = p.chromium.launch()
    for scheme in ("light", "dark"):
        pg = b.new_page(viewport={"width": 1040, "height": 860}, color_scheme=scheme)
        pg.set_default_timeout(5000)
        pg.set_default_navigation_timeout(20000)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        pg.goto(f"http://127.0.0.1:{port}/settings.html?server=1&meetings=speakers")
        pg.wait_for_timeout(500)
        pg.evaluate("window.__goPage('meetings')")
        pg.click('#mt_list [data-id="m6"] .lw-mt-open')
        pg.wait_for_timeout(200)
        box, found = pg.locator(".lw-mt-name"), pg.locator("#mt_found")
        labels = pg.locator("#mt_turns .lw-mt-who")
        speaker = lambda name, n=0: pg.get_by_role("button", name=name, exact=True).nth(n)

        def who():
            return labels.all_inner_texts()

        def settle():
            pg.wait_for_timeout(120)

        def progress():
            # And its end: the line on top of the page goes away again.
            for job in ('{ id: "other", percent: 41 }', "null"):
                pg.evaluate(f"""() => window.__emit("meetings:changed", {{ recording: null, transcribing: {job}, queued: 0, warning: "" }})""")
                settle()

        def shoot(name):
            pg.mouse.move(0, 0)
            settle()
            pg.screenshot(path=str(out / f"meeting-speakers-{name}-{scheme}.png"))

        check("numbers at first", who() == NUMBERS, who())
        check("Me and Others are no buttons", pg.get_by_role("button", name="Me", exact=True).count() == 0 and speaker("Others").count() == 0)
        check("a label is a button that says Rename", speaker("Speaker 1").get_attribute("title") == "Rename")

        # By mouse, saved with Enter: every turn of that speaker.
        speaker("Speaker 1", 1).click()
        check("the box has the focus and a name", pg.evaluate("document.activeElement.getAttribute('aria-label')") == "Name of Speaker 1")
        pg.keyboard.type("Dana")
        progress()
        check("another meeting's progress leaves the box alone", box.count() == 1 and box.input_value() == "Dana" and pg.evaluate("document.activeElement.className") == "lw-mt-name")
        shoot("typing")
        # What a screen reader reads when the focus is back, with a slow app.
        pg.evaluate("""() => {
          const core = window.__TAURI__.core, invoke = core.invoke;
          core.invoke = async (cmd, args) => {
            if (cmd === "meeting_get") await new Promise((r) => setTimeout(r, 50));
            return invoke(cmd, args);
          };
          document.addEventListener("focusin", (e) => { window.__read = e.target.textContent; core.invoke = invoke; }, { once: true });
        }""")
        pg.keyboard.press("Enter")
        settle()
        settle()
        check("every turn of the speaker", who() == [w.replace("Speaker 1", "Dana") for w in NUMBERS], who())
        check("the focus is back on the label", pg.evaluate("document.activeElement.textContent") == "Dana")
        check("which had the new name by then", pg.evaluate("window.__read") == "Dana", pg.evaluate("window.__read"))
        progress()
        check("and stays there", pg.evaluate("document.activeElement.textContent") == "Dana")

        # By keyboard alone: from the panel to each speaker's first label.
        pg.focus("#mt_panel_transcript")
        stops = []
        for _ in range(3):
            pg.keyboard.press("Tab")
            stops.append(pg.evaluate("document.activeElement.textContent"))
        check("one tab stop for each speaker", stops == ["Dana", "Speaker 2", "Speaker 3"], stops)
        pg.keyboard.press("Enter")
        pg.keyboard.type("Nobody")
        pg.keyboard.press("Escape")
        settle()
        check("Esc keeps the old one", who()[3] == "Speaker 3" and box.count() == 0 and pg.evaluate("document.activeElement.textContent") == "Speaker 3")

        # Refused: the box stays, with the reason under it.
        why = pg.locator(".lw-mt-why")
        tops = lambda: pg.eval_on_selector_all("#mt_turns .lw-mt-turn", "els => els.map(e => Math.round(e.getBoundingClientRect().top))")
        before = tops()
        pg.keyboard.press("Enter")
        pg.keyboard.type("me")
        pg.keyboard.press("Enter")
        settle()
        REASON = '"me" is a label, not a name'
        check("a label is refused, and says why", box.input_value() == "me" and why.all_inner_texts() == [REASON], why.all_inner_texts())
        pg.click("#mt_title")
        settle()
        check("also after a click elsewhere", box.count() == 1 and box.input_value() == "me" and why.all_inner_texts() == [REASON], why.all_inner_texts())
        check("which has the focus", pg.evaluate("document.activeElement.id") == "mt_title")
        check("the box tells a screen reader", box.count() == 1 and box.get_attribute("aria-invalid") == "true" and box.get_attribute("aria-description") == REASON)
        check("no line moved", tops() == before, tops())
        shoot("refused")
        if not box.count():  # so that the rest runs
            speaker("Speaker 3").click()
        box.press("x")
        check("typing on takes the reason away", why.all_inner_texts() == [""] and box.get_attribute("aria-invalid") == "false", why.all_inner_texts())
        box.fill("Others")
        pg.keyboard.press("Enter")
        settle()
        pg.keyboard.press("Escape")
        settle()
        check("Esc leaves a refused one", box.count() == 0 and who()[3] == "Speaker 3" and pg.evaluate("document.activeElement.textContent") == "Speaker 3")

        # The click that leaves the box hides it: the reason is on the page too.
        status = pg.locator("#mt_status")
        check("and takes the reason off the page", status.inner_text() == "", status.inner_text())
        pg.keyboard.press("Enter")
        box.fill("me")
        pg.click("#mt_back")
        settle()
        check("the list says why a name was refused", not box.is_visible() and status.is_visible() and status.inner_text() == REASON, status.inner_text())
        pg.click('#mt_list [data-id="m6"] .lw-mt-open')
        settle()
        check("the name is still in the box", box.count() == 1 and box.input_value() == "me")
        pg.evaluate("""() => {
          const core = window.__TAURI__.core;
          window.__invoke = core.invoke;
          core.invoke = async (cmd, args) => {
            if (cmd === "meeting_name_speaker") throw "disk full";
            return window.__invoke(cmd, args);
          };
        }""")
        box.fill("Noa")
        pg.click("#mt_tab_summary")
        settle()
        check("the Summary tab says why a name was not saved", not box.is_visible() and status.is_visible() and status.inner_text() == "disk full", status.inner_text())
        pg.evaluate("() => { window.__TAURI__.core.invoke = window.__invoke; }")
        pg.click("#mt_tab_transcript")
        box.press("Enter")
        settle()
        check("saved after all, and nothing left to say", who()[3] == "Noa" and status.inner_text() == "", status.inner_text())
        speaker("Noa").click()

        # Leaving the box saves; the label clicked meanwhile opens too.
        box.fill("דנה לוי")
        speaker("Speaker 2").click()
        settle()
        # Without the row that has the box now.
        check("leaving saves", who()[2:5] == ["דנה לוי", "Me", "דנה לוי"], who())
        check("and the clicked label opened", box.count() == 1 and box.get_attribute("placeholder") == "Speaker 2")
        box.fill(LONG + " the third")
        check("no longer than the app keeps", box.input_value() == LONG, box.input_value())
        pg.keyboard.press("Enter")
        settle()
        check("a long name is whole", who()[2] == LONG, who())
        lefts = pg.eval_on_selector_all("#mt_turns .lw-mt-said", "els => [...new Set(els.map(e => Math.round(e.getBoundingClientRect().left)))]")
        check("the texts line up", len(lefts) == 1, lefts)
        apart = pg.eval_on_selector_all("#mt_turns .lw-mt-turn", "els => els.every(e => e.children[1].getBoundingClientRect().right <= e.children[2].getBoundingClientRect().left)")
        check("no name runs into the text", apart)
        shoot("names")

        # Another window in front, or this one closed: saved, and still typing.
        stored = lambda: pg.evaluate("window.__TAURI__.core.invoke('meeting_get', { id: 'm6' }).then((m) => m.speaker_names[1])")
        speaker("Dana").click()
        box.fill("Dana L")
        box.evaluate("e => e.dispatchEvent(new FocusEvent('blur'))")
        settle()
        check("the window goes: what was typed is saved", stored() == "Dana L", stored())
        check("and the box stays", box.count() == 1 and box.input_value() == "Dana L" and pg.evaluate("document.activeElement.className") == "lw-mt-name")
        pg.keyboard.press("Escape")
        settle()
        check("Esc still brings the old name back", stored() == "Dana" and box.count() == 0 and who()[1] == "Dana", stored())

        # The same name twice, then the number back.
        speaker(LONG).click()
        box.fill("Dana")
        pg.keyboard.press("Enter")
        settle()
        check("two speakers read as one", who()[1:3] == ["Dana", "Dana"], who())
        pg.click("#mt_copy")
        settle()
        copied = pg.evaluate("window.__copied")
        check("copied with the names", "\nDana: I can bring" in copied and "\nדנה לוי: I will" in copied, copied)
        speaker("Dana", 1).click()
        box.fill("")
        pg.keyboard.press("Enter")
        settle()
        check("emptied: the number again, of that one alone", who()[1:3] == ["Dana", "Speaker 2"], who())
        check("no summary was made", "Speaker 1: print the posters" in pg.locator("#mt_items").text_content())

        # The search: a name is found and marked, a number is not.
        pg.fill("#mt_query", "דנה")
        pg.wait_for_timeout(350)
        check("a name is marked", found.inner_text() == "1 of 2" and pg.locator("#mt_turns .lw-mt-who mark").count() == 2, found.inner_text())
        pg.fill("#mt_query", "speaker 2")
        pg.wait_for_timeout(350)
        check("a number only where the summary says it", pg.locator("#mt_turns mark").count() == 0 and found.inner_text() == "1 of 1", found.inner_text())
        pg.click("#mt_back")
        pg.fill("#mt_query", "דנה")
        pg.wait_for_timeout(350)
        check("the list finds it", pg.eval_on_selector_all("#mt_list .lw-mt-row", "els => els.map(e => e.dataset.id)") == ["m6"])
        pg.fill("#mt_query", "")
        pg.wait_for_timeout(350)
        pg.click('#mt_list [data-id="m6"] .lw-mt-open')
        settle()

        # Transcribing again asks first, by either way.
        named = who()
        pg.select_option("#mt_lang", "he")
        settle()
        check("the language menu asks", pg.is_visible("#mt_again_dlg"))
        shoot("again")
        pg.click("#mt_again_cancel")
        settle()
        check("Cancel changes nothing", who() == named and pg.input_value("#mt_lang") == "auto", pg.input_value("#mt_lang"))
        pg.eval_on_selector("#mt_retry", "e => { e.hidden = false; e.click(); }")
        settle()
        check("so does Transcribe again", pg.is_visible("#mt_again_dlg"))
        pg.click("#mt_again_cancel")
        pg.select_option("#mt_lang", "he")
        pg.click("#mt_again_ok")
        settle()
        check("no renaming meanwhile", speaker("Dana").count() == 0 and who() == named, who())
        pg.wait_for_timeout(1000)
        check("fresh labels", who() == NUMBERS, who())
        pg.select_option("#mt_lang", "en")
        settle()
        check("no names, no question", not pg.is_visible("#mt_again_dlg"))
        pg.close()
    b.close()

check("no page errors", not errors, errors)
sys.exit(1 if fails else 0)
