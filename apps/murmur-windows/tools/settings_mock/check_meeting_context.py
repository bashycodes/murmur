"""Headless check of a meeting's Context box (D221) against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_meeting_context.py [port] [shots dir]
Meetings › a meeting › Summary: the box saves while typing and keeps the
summary, which then says it is older; a redraw takes back nothing; it holds
1000 characters; Regenerate straight from the box uses the text; an edit while
the summary is written is kept, and the new summary says it is older; behind a
slow save an undo and another meeting's text are both saved; a failed save says
so, keeps the text and starts no Regenerate; what an older server left out is
named.
Writes meeting-context-{empty,edited,filled,writing}-{light,dark}.png to the
shots dir (default shots/, gitignored).
"""
import pathlib
import sys

from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).resolve().parent
port = sys.argv[1] if len(sys.argv) > 1 else "8765"
out = pathlib.Path(sys.argv[2]) if len(sys.argv) > 2 else HERE / "shots"
out.mkdir(parents=True, exist_ok=True)
fails = []
errors = []
NOTE = "Release planning for the garden app.\nDana Levi (testing), Omer Katz (design)"
BY = "by the Murmur server"
OLDER = f"{BY}, before the context changed"


def check(name, cond, extra=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  ({extra})" if extra and not cond else ""))
    if not cond:
        fails.append(name)


with sync_playwright() as p:
    b = p.chromium.launch()
    for scheme in ("light", "dark"):
        pg = b.new_page(viewport={"width": 1040, "height": 860}, color_scheme=scheme)
        pg.set_default_timeout(5000)
        pg.set_default_navigation_timeout(20000)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        pg.goto(f"http://127.0.0.1:{port}/settings.html?server=1")
        pg.wait_for_timeout(500)
        pg.evaluate("window.__goPage('meetings')")
        box, by, msg, regen = (pg.locator(f"#mt_{i}") for i in ("context", "summary_by", "status", "regen"))

        def open_summary(mid="m2"):
            pg.click(f'#mt_list [data-id="{mid}"] .lw-mt-open')
            pg.click("#mt_tab_summary")

        def stored(mid="m2"):
            return pg.evaluate(f"window.__TAURI__.core.invoke('meeting_get', {{ id: '{mid}' }}).then((m) => m.context ?? '')")

        def shoot(name):
            pg.mouse.move(0, 0)
            pg.wait_for_timeout(100)
            pg.screenshot(path=str(out / f"meeting-context-{name}-{scheme}.png"))

        open_summary()
        text = pg.inner_text("#mt_summary_text")
        check("empty: nothing to say", box.input_value() == "" and by.inner_text() == BY, by.inner_text())
        shoot("empty")

        # Saved while typing, the box still focused; the summary stays.
        box.fill(NOTE + "\n")
        pg.wait_for_timeout(700)
        check("saves while typing", stored() == NOTE, stored())
        check("the line break just typed stays", box.input_value() == NOTE + "\n")
        check("the summary says it is older", by.inner_text() == OLDER, by.inner_text())
        check("the summary is kept", pg.inner_text("#mt_summary_text") == text)
        pg.evaluate("window.__emit('meetings:changed', { recording: null, transcribing: null, queued: 0, warning: '' })")
        pg.wait_for_timeout(100)
        check("a redraw takes nothing back", box.input_value() == NOTE + "\n")
        shoot("edited")

        # Typed and Regenerate at once: the new summary has it.
        box.fill(NOTE + " and Noa")
        regen.click()
        pg.wait_for_timeout(200)
        check("writing", pg.inner_text("#mt_summary_state") == "Writing the summary…")
        check("the old summary stays meanwhile", pg.inner_text("#mt_summary_text") == text)
        box.fill(NOTE)
        shoot("writing")
        pg.wait_for_timeout(1500)
        check("the edit made meanwhile is kept", stored() == NOTE and box.input_value() == NOTE, stored())
        check("and the new summary is older than it", by.inner_text() == OLDER, by.inner_text())
        box.fill(NOTE + " and Noa")
        pg.wait_for_timeout(700)
        check("the summary was made with the text at the click", by.inner_text() == BY, by.inner_text())
        box.fill(NOTE)
        regen.click()
        pg.wait_for_timeout(1300)
        check("Regenerate: up to date", by.inner_text() == BY, by.inner_text())
        shoot("filled")

        # The box holds what the core takes.
        box.fill("a" * 999)
        box.press("End")
        pg.keyboard.insert_text("bcd")
        pg.wait_for_timeout(700)
        check("no more than 1000 characters fit", stored() == "a" * 999 + "b" == box.input_value(), str(len(stored())))
        box.fill("")
        pg.click("#mt_tab_summary")
        pg.wait_for_timeout(200)
        check("emptied: none", stored() == "", stored())

        # Saves that take a second, or fail.
        pg.evaluate("""() => {
            const inv = window.__TAURI__.core.invoke;
            window.__save = "slow";
            window.__TAURI__.core.invoke = async (cmd, a) => {
                if (cmd === "meeting_set_context" && window.__save === "slow") await new Promise((r) => setTimeout(r, 1000));
                if (cmd === "meeting_set_context" && window.__save === "fails") throw "the disk is full";
                return inv(cmd, a);
            };
        }""")
        box.fill("XY")
        pg.wait_for_timeout(700)
        box.fill("")
        pg.wait_for_timeout(2300)
        check("an undo during a save is saved", stored() == "" == box.input_value(), stored())
        box.fill("Dana")
        pg.wait_for_timeout(700)
        box.fill("Dana and Omer")
        pg.click("#mt_back")
        open_summary("m0")
        check("another meeting has its own box", box.input_value() == "", box.input_value())
        box.fill("Budget")
        pg.wait_for_timeout(3700)
        check("a text behind a slow save is saved", (stored(), stored("m0")) == ("Dana and Omer", "Budget"), f"{stored()} / {stored('m0')}")
        pg.evaluate("window.__save = 'fails'")
        box.fill("Budget 2027")
        regen.click()
        pg.wait_for_timeout(200)
        check("a failed save says so", msg.inner_text() == "the disk is full", msg.inner_text())
        check("and no summary starts without the text", pg.inner_text("#mt_summary_state") != "Writing the summary…" and regen.is_enabled())
        pg.evaluate("window.__save = ''")
        pg.click("#mt_back")
        open_summary()
        box.fill("Dana")
        pg.click("#mt_back")
        open_summary("m0")
        check("its text is still there", box.input_value() == "Budget 2027", box.input_value())
        regen.click()
        pg.wait_for_timeout(1300)
        made = pg.evaluate("window.__TAURI__.core.invoke('meeting_get', { id: 'm0' }).then((m) => m.summary.context)")
        check("and Summarise saves and uses it", stored("m0") == made == "Budget 2027", str(made))
        pg.click("#mt_back")

        # The summary is older than a text that could not be saved, too.
        open_summary()
        regen.click()
        pg.wait_for_timeout(1300)
        check("made with the text in the box", by.inner_text() == BY, by.inner_text())
        pg.evaluate("window.__save = 'fails'")
        box.fill("Dana Levi")
        pg.click("#mt_back")
        open_summary()
        check("older than a text not saved", (stored(), by.inner_text()) == ("Dana", OLDER), by.inner_text())
        pg.evaluate("window.__save = ''")

        # Leaving right after typing saves it to the meeting it was typed in.
        box.fill("Only Dana")
        pg.click("#mt_back")
        pg.wait_for_timeout(200)
        check("Back right after typing keeps it", stored() == "Only Dana", stored())

        # A summary by a server from before this version.
        pg.evaluate("""() => {
            const inv = window.__TAURI__.core.invoke;
            window.__TAURI__.core.invoke = async (cmd, a) => {
                const r = await inv(cmd, a);
                if (cmd === "meeting_get") Object.assign(r.summary, { context: undefined, context_ignored: true });
                return r;
            };
        }""")
        open_summary()
        check("an older server is named", by.inner_text() == f"{BY}, without your context. Update it to use yours.", by.inner_text())
        pg.close()
    b.close()

check("no page errors", not errors, "; ".join(errors))
sys.exit(1 if fails else 0)
