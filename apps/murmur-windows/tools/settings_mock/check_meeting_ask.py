"""Headless check of asking about a meeting (D229) against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_meeting_ask.py [port] [shots dir]
Meetings › a call of four (?meetings=speakers) › Ask: Enter and the button ask,
Shift+Enter does not; the box keeps the focus and frees up for the next question;
the answer is announced, newest first; Cancel; a failed question and an answer
that could not be saved stay on the page; each meeting has its own box; Copy,
Delete, the search, Hebrew right to left, and another meeting's progress.
Writes meeting-ask-{empty,answering,answered,not-covered,error}-{light,dark}.png
to the shots dir (default shots/, gitignored). Exits non-zero on a failed check.
"""
import sys
import time
from pathlib import Path

from playwright.sync_api import sync_playwright

port = sys.argv[1] if len(sys.argv) > 1 else "8765"
out = Path(sys.argv[2]) if len(sys.argv) > 2 else Path(__file__).parent / "shots"
out.mkdir(parents=True, exist_ok=True)
fails = []
errors = []
HALL, HALL_A = "When is the open day, and what is still open?", "It is on the ninth. Still open: whether the food stall needs a permit; Speaker 3 asks the town office on Monday."
HEB, HEB_A = "מי מביא את הכיסאות?", "Speaker 2 מביא כארבעים כיסאות."
NOT, NOT_A = "What does the hall cost?", "The meeting does not cover this."
FAIL = "Summaries is set to the Murmur server, which is too old to answer questions."


def check(name, cond, extra=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  ({extra})" if not cond else ""))
    if not cond:
        fails.append(name)


with sync_playwright() as p:
    b = p.chromium.launch()
    for scheme in ("light", "dark"):
        pg = b.new_page(viewport={"width": 1040, "height": 860}, color_scheme=scheme)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        # The page's time stands still but for settle(), so an answer (800 ms in
        # the mock) comes neither early nor late on a busy machine.
        pg.clock.install()
        pg.goto(f"http://127.0.0.1:{port}/settings.html?server=1&meetings=speakers")
        pg.clock.pause_at(time.time() + 3600)
        pg.evaluate("window.__goPage('meetings')")
        pg.evaluate("a => { window.__answers = a; }", {HALL: HALL_A, HEB: HEB_A})
        box, button, cancel = pg.locator("#mt_question"), pg.locator("#mt_ask"), pg.locator("#mt_ask_cancel")
        state, said = pg.locator("#mt_ask_state"), pg.locator("#mt_ask_said")
        focus = lambda: pg.evaluate("document.activeElement.id")
        asked = lambda: pg.locator("#mt_answers h4").all_inner_texts()
        answers = lambda: pg.locator("#mt_answers p").all_inner_texts()

        def settle(ms=120):
            pg.clock.run_for(ms)

        def open_(id):
            pg.click(f'#mt_list [data-id="{id}"] .lw-mt-open')
            settle()
            pg.click("#mt_tab_ask")

        def progress():
            pg.evaluate("""async () => window.__emit("meetings:changed", { ...(await window.__TAURI__.core.invoke("meeting_state")), transcribing: null })""")
            settle()

        def shoot(name):
            pg.mouse.move(0, 0)
            settle()
            pg.screenshot(path=str(out / f"meeting-ask-{name}-{scheme}.png"))

        open_("m6")
        check("a third tab", pg.locator("#mt_tabs [role=tab]").all_inner_texts() == ["Transcript", "Summary", "Ask"])
        check("no other tab's Copy", not pg.is_visible("#mt_copy") and not pg.is_visible("#mt_copy_summary"))
        check("nothing to say yet", not state.is_visible() and not cancel.is_visible() and asked() == [])
        shoot("empty")

        # By keyboard: from the tab to the panel to the box.
        pg.keyboard.press("Tab")
        pg.keyboard.press("Tab")
        check("the box is next", focus() == "mt_question", focus())
        pg.keyboard.press("Enter")
        settle()
        check("an empty box asks nothing", not state.is_visible())
        pg.keyboard.type("one")
        pg.keyboard.press("Shift+Enter")
        pg.keyboard.type("two")
        check("Shift+Enter is a new line", box.input_value() == "one\ntwo" and not state.is_visible())
        box.fill(HALL)
        pg.keyboard.press("Enter")
        settle()
        check("it says so", state.inner_text() == "Answering…" and said.text_content() == "Answering…", state.inner_text())
        check("no second one meanwhile", button.is_disabled() and cancel.is_visible())
        check("the question stays until then", box.input_value() == HALL and focus() == "mt_question")
        shoot("answering")
        settle(900)
        check("answered", asked() == [HALL] and answers() == [HALL_A], answers())
        check("and announced", said.text_content() == HALL_A, said.text_content())
        check("ready for the next", box.input_value() == "" and focus() == "mt_question" and button.is_enabled() and not state.is_visible())

        # Typing the next one while this one is answered.
        box.fill(HEB)
        check("Hebrew is typed right to left", box.evaluate("e => getComputedStyle(e).direction") == "rtl")
        button.click()
        settle()
        check("the button gives the focus to the box", focus() == "mt_question")
        box.fill("the next one")
        settle(900)
        check("newest first", asked() == [HEB, HALL], asked())
        check("what was typed meanwhile stays", box.input_value() == "the next one")
        rtl = pg.eval_on_selector_all("#mt_answers h4", "els => els.map(e => getComputedStyle(e).direction)")
        check("each in its own direction", rtl == ["rtl", "ltr"], rtl)
        rtl = pg.eval_on_selector_all("#mt_answers p", "els => els.map(e => getComputedStyle(e).direction)")
        check("the answer in its question's, also after a Latin name", rtl == ["rtl", "ltr"], rtl)
        box.fill("")
        shoot("answered")

        # Cancel: nothing saved, the question still in the box.
        box.fill(NOT)
        pg.keyboard.press("Enter")
        settle()
        cancel.click()
        settle()
        check("cancelled", not state.is_visible() and box.input_value() == NOT and focus() == "mt_question" and said.text_content() == "Cancelled", said.text_content())
        settle(900)
        check("for good", len(asked()) == 2)

        # Cancelled, but it ends only after the next one has begun.
        pg.evaluate("window.__askSlow = true")
        pg.keyboard.press("Enter")
        settle()
        cancel.click()
        pg.evaluate("window.__askSlow = false")
        settle()
        check("free for the next one at once", button.is_enabled())
        pg.keyboard.press("Enter")
        settle(400)
        check("the late one is not read out", said.text_content() == "Answering…" and state.inner_text() == "Answering…", said.text_content())
        cancel.click()
        settle()
        pg.keyboard.press("Enter")
        settle(1000)
        check("not covered", asked()[0] == NOT and answers()[0] == NOT_A, answers())
        shoot("not-covered")

        # A failure: the reason, and the question to ask again.
        pg.evaluate("t => { window.__askFail = t; }", FAIL)
        box.fill("Who prints the posters?")
        pg.keyboard.press("Enter")
        settle(1000)
        check("why there is no answer", state.inner_text() == FAIL and said.text_content() == FAIL, state.inner_text())
        check("the question is still there", box.input_value() == "Who prints the posters?" and len(asked()) == 3)
        shoot("error")
        progress()
        check("also after a redraw", state.inner_text() == FAIL and box.input_value() == "Who prints the posters?")

        # Each meeting has its own box, reason and answers.
        pg.click("#mt_back")
        open_("m2")
        check("another meeting starts empty", box.input_value() == "" and not state.is_visible() and asked() == [])
        pg.click("#mt_back")
        open_("m1")
        check("no transcript, no question", state.inner_text() == "You can ask once the transcript is ready." and button.is_disabled())
        box.fill("Too early?")
        pg.keyboard.press("Enter")
        settle()
        check("also not by Enter", state.inner_text() == "You can ask once the transcript is ready." and box.input_value() == "Too early?")
        pg.click("#mt_back")
        open_("m6")
        check("the first one is as it was left", box.input_value() == "Who prints the posters?" and state.inner_text() == FAIL)
        pg.evaluate("window.__askFail = ''")

        # An answer while another meeting is open: saved, and not read out there.
        pg.focus("#mt_question")
        pg.keyboard.press("Enter")
        settle()
        pg.click("#mt_back")
        open_("m2")
        check("the last one's words are gone", said.text_content() == "", said.text_content())
        OTHER = "Another question is still being answered"
        check("one at a time", state.inner_text() == OTHER and button.is_disabled() and not cancel.is_visible(), state.inner_text())
        box.fill("Me too?")
        pg.keyboard.press("Enter")
        check("Enter says why", said.text_content() == OTHER and box.input_value() == "Me too?", said.text_content())
        settle(900)
        check("free again when that one has its answer", not state.is_visible() and button.is_enabled(), state.text_content())
        check("nothing about it here", asked() == [] and said.text_content() != NOT_A, said.text_content())
        pg.click("#mt_back")
        open_("m6")
        check("there it is", len(asked()) == 4 and box.input_value() == "" and not state.is_visible(), asked())

        # Copy and Delete.
        pg.get_by_role("button", name="Copy question and answer").nth(2).click()
        settle()
        check("copied with its question", pg.evaluate("window.__copied") == f"{HEB}\n\n{HEB_A}", pg.evaluate("window.__copied"))
        first = pg.get_by_role("button", name="Delete question and answer").first
        first.focus()
        progress()
        check("a redraw leaves the focus on a button", pg.evaluate("document.activeElement.getAttribute('aria-label')") == "Delete question and answer")
        pg.keyboard.press("Enter")
        settle()
        check("deleted, that one alone", asked() == [NOT, HEB, HALL], asked())
        check("the focus goes to the box", focus() == "mt_question", focus())

        # The search finds a question and its answer, on their tab.
        pg.click("#mt_back")
        pg.fill("#mt_query", "כארבעים")
        settle(350)
        check("the list finds an answer", pg.eval_on_selector_all("#mt_list .lw-mt-row", "els => els.map(e => e.dataset.id)") == ["m6"])
        pg.click('#mt_list [data-id="m6"] .lw-mt-open')
        settle()
        check("it opens on the Ask tab", pg.locator("#mt_tab_ask").get_attribute("aria-selected") == "true" and pg.locator("#mt_answers mark").all_inner_texts() == ["כארבעים"])
        check("one of one", pg.inner_text("#mt_found") == "1 of 1", pg.inner_text("#mt_found"))
        pg.fill("#mt_query", "")
        settle(350)

        # By keyboard along the tabs, and at the window's smallest width.
        pg.focus("#mt_tab_ask")
        pg.keyboard.press("ArrowRight")
        check("the arrows go round", focus() == "mt_tab_transcript", focus())
        pg.keyboard.press("End")
        check("End is Ask", focus() == "mt_tab_ask", focus())
        pg.set_viewport_size({"width": 640, "height": 700})
        box.fill("a long question " * 30)
        settle()
        wide = pg.evaluate("document.documentElement.scrollWidth - document.documentElement.clientWidth")
        check("nothing runs over the side", wide <= 0 and button.is_visible(), wide)
        pg.close()
    b.close()

check("no page errors", not errors, errors)
sys.exit(1 if fails else 0)
