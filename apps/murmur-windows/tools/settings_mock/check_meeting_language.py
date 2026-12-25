"""Headless check of an open meeting's language menu (D215, D231) against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_meeting_language.py [port] [shots dir]
Transcribing again can cost money, so it starts once, when the pick is final:
Enter, a click on an option, or leaving the menu. Arrow keys and letters on the
closed menu, Esc (closed or open), the language in use and another window in
front start nothing. Playwright can't click inside the native list, so a click
on an option is played by the events Chromium sends for it: input, change,
mouseup, click. Also: another meeting's progress leaves the pick alone, the
question about names is asked once, Copy summary works while the meeting is
transcribed again, and a meeting where nothing was recognised says where it was
transcribed.
Writes meeting-{blank,redo-summary}-{light,dark}.png to the shots dir (default
shots/, gitignored). Exits non-zero on a failed check.
"""
import sys
from pathlib import Path

from playwright.sync_api import sync_playwright

port = sys.argv[1] if len(sys.argv) > 1 else "8765"
out = Path(sys.argv[2]) if len(sys.argv) > 2 else Path(__file__).parent / "shots"
out.mkdir(parents=True, exist_ok=True)
fails = []
errors = []


def check(name, cond, extra=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  ({extra})" if not cond else ""))
    if not cond:
        fails.append(name)


with sync_playwright() as p:
    b = p.chromium.launch()
    pg = b.new_page(viewport={"width": 1040, "height": 760})
    pg.set_default_timeout(5000)
    pg.on("pageerror", lambda e: errors.append(str(e)))

    def open_meeting(id="m2", meetings=""):
        pg.goto(f"http://127.0.0.1:{port}/settings.html?server=1&meetings={meetings}")
        pg.wait_for_function("() => !!window.__goPage")
        pg.wait_for_timeout(200)
        pg.evaluate("window.__goPage('meetings')")
        pg.click(f'#mt_list [data-id="{id}"] .lw-mt-open')
        pg.wait_for_selector("#mt_detail:visible")
        pg.wait_for_timeout(100)

    def press(*keys):
        for k in keys:
            pg.keyboard.press(k)
            pg.wait_for_timeout(40)

    def value():
        return pg.input_value("#mt_lang")

    def starts():
        """The languages it was transcribed again in, after all is quiet."""
        pg.wait_for_timeout(150)
        return pg.evaluate("window.__mockCalls.filter(c => c[0] === 'meeting_set_language').map(c => c[1].language)")

    def is_open():
        return pg.evaluate("document.getElementById('mt_lang').matches(':open')")

    def leave():
        pg.evaluate("document.activeElement.blur()")

    def click_option(v):
        pg.click("#mt_lang")
        pg.keyboard.press("Escape")  # the list itself is out of reach
        pg.evaluate("""(v) => {
          const s = document.getElementById("mt_lang");
          s.value = v;
          for (const t of ["input", "change", "mouseup", "click"]) s.dispatchEvent(new Event(t, { bubbles: true }));
        }""", v)

    # The closed menu: Language, Automatic, Hebrew, English, Mixed.
    open_meeting()
    pg.focus("#mt_lang")
    press("ArrowDown", "ArrowDown", "ArrowDown")
    check("3 arrow keys move the menu and start nothing", value() == "en" and starts() == [], f"{value()} {starts()}")
    press("Enter")
    check("then Enter starts exactly 1", starts() == ["en"], starts())
    check("and does not open the list", not is_open())
    leave()
    pg.wait_for_timeout(1000)
    check("nor does leaving it later start another", starts() == ["en"] and value() == "en", starts())
    pg.focus("#mt_lang")
    press("ArrowDown", "ArrowUp", "Enter")
    leave()
    check("the language in use starts nothing", starts() == ["en"] and value() == "en", starts())
    press("Tab")

    open_meeting()
    pg.focus("#mt_lang")
    press("ArrowDown", "ArrowDown", "Escape")
    check("Esc puts the old value back", value() == "", value())
    leave()
    check("and starts nothing, also after leaving", starts() == [], starts())

    open_meeting()
    pg.focus("#mt_lang")
    press("h")
    check("a letter starts nothing", value() == "he" and starts() == [], starts())
    press("Tab")
    check("leaving with Tab starts exactly 1", starts() == ["he"], starts())

    open_meeting()
    pg.focus("#mt_lang")
    press("ArrowDown", "ArrowDown")
    pg.evaluate("""() => window.__emit("meetings:changed", { recording: null, transcribing: { id: "other", percent: 41 }, queued: 0, warning: "" })""")
    pg.wait_for_timeout(100)
    check("another meeting's progress leaves the pick alone", value() == "he" and starts() == [], value())
    # What the menu gets when another window comes to the front.
    pg.evaluate("document.getElementById('mt_lang').dispatchEvent(new FocusEvent('blur'))")
    check("another window in front starts nothing", value() == "he" and starts() == [], starts())
    pg.click("#mt_tab_summary")
    check("leaving with a click elsewhere starts exactly 1", starts() == ["he"], starts())

    # The open list.
    for opener in ("Space", "Alt+ArrowDown", "Enter", "click"):
        for last, want in (("Enter", ["he"]), ("Tab", ["he"]), ("Escape", [])):
            open_meeting()
            if opener == "click":
                pg.click("#mt_lang")
            else:
                pg.focus("#mt_lang")
                press(opener)
            pg.wait_for_timeout(100)
            opened = is_open()
            press("ArrowDown", "ArrowDown")
            before = starts()
            press(last)
            got = starts()
            old = value() == ("he" if want else "")
            leave()
            check(f"list opened with {opener}, 2 arrow keys, {last}: starts {len(want)}", opened and before == [] and got == want and old and starts() == want, f"{opened} {before} {got} {value()} {starts()}")

    # The mouse.
    open_meeting()
    click_option("he")
    check("a click on an option starts exactly 1, at once", starts() == ["he"], starts())
    leave()
    check("and leaving starts no other", starts() == ["he"], starts())
    pg.wait_for_timeout(900)
    click_option("he")
    leave()
    check("a click on the language in use starts nothing", starts() == ["he"], starts())
    open_meeting()
    pg.focus("#mt_lang")
    press("ArrowDown", "ArrowDown")
    pg.click("#mt_lang")
    check("a press that opens the list takes no pick along", value() == "" and starts() == [], f"{value()} {starts()}")
    press("ArrowDown", "ArrowDown", "Enter")
    check("the same one can be picked in the list", starts() == ["he"], starts())
    open_meeting()
    pg.select_option("#mt_lang", "he")
    check("a pick made without focus (a screen reader, say) starts exactly 1", starts() == ["he"], starts())

    # Names would be lost: one question, and Enter on the menu answers it not.
    open_meeting("m6", "speakers")
    pg.evaluate("window.__TAURI__.core.invoke('meeting_name_speaker', { id: 'm6', voice: 1, name: 'Dana' })")
    pg.wait_for_timeout(150)
    pg.focus("#mt_lang")
    press("ArrowDown", "Enter")
    asks = pg.locator("#mt_again_dlg")
    check("names: Enter asks first", asks.is_visible() and starts() == [], starts())
    pg.click("#mt_again_cancel")
    check("Cancel: the old value, nothing started", value() == "auto" and starts() == [], f"{value()} {starts()}")
    leave()
    check("and it is not asked again", not asks.is_visible() and starts() == [], starts())
    pg.focus("#mt_lang")
    press("ArrowDown", "Tab")
    pg.click("#mt_again_ok")
    check("leaving asks too, OK starts exactly 1", starts() == ["he"], starts())

    # The old summary can be copied while a new transcript is made.
    for scheme in ("light", "dark"):
        pg.emulate_media(color_scheme=scheme)
        open_meeting()
        pg.click("#mt_tab_summary")
        pg.evaluate("window.__copied = null")
        pg.select_option("#mt_lang", "he")
        pg.wait_for_timeout(100)
        check("transcribing again", "Transcribing… 40%" in pg.inner_text("#mt_sub") and pg.is_visible("#mt_summary_text"), pg.inner_text("#mt_sub"))
        check("Copy summary is on", pg.is_enabled("#mt_copy_summary"))
        if pg.is_enabled("#mt_copy_summary"):
            pg.click("#mt_copy_summary")
            pg.wait_for_timeout(50)
        copied = pg.evaluate("window.__copied") or ""
        check("and copies the summary shown", copied.startswith("The release plan was reviewed") and "Action items:" in copied, copied)
        pg.mouse.move(0, 0)
        pg.wait_for_timeout(300)
        pg.screenshot(path=str(out / f"meeting-redo-summary-{scheme}.png"))

        open_meeting("m7", "blank")
        sub = pg.inner_text("#mt_sub")
        check("nothing recognised: says where it was transcribed", sub.endswith("Transcribed on the Murmur server") and pg.inner_text("#mt_turns") == "Nothing was said in this meeting.", sub)
        pg.mouse.move(0, 0)
        pg.wait_for_timeout(300)
        pg.screenshot(path=str(out / f"meeting-blank-{scheme}.png"))
    check("no page errors", errors == [], errors)
    b.close()
if fails:
    sys.exit(f"{len(fails)} failed")
print("MEETING LANGUAGE CHECK PASSED")
