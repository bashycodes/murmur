"""Headless check of the Summary prompt setting (D216) against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_summary_prompt.py [port] [shots dir]
Settings › Functions › Summaries: the field starts from Murmur's prompt with
no Reset; an edit saves and shows Reset; too long is refused with the text
kept, also when another setting saves; Reset and an emptied field store the
default. A summary an older server wrote says so on the Meetings page.
Writes summary-prompt-*.png to the shots dir (default shots/, gitignored).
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
OWN = "List the risks and who watches each one.\nThen the decisions, one line each."


def check(name, cond, extra=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  ({extra})" if extra and not cond else ""))
    if not cond:
        fails.append(name)


with sync_playwright() as p:
    b = p.chromium.launch()
    for scheme in ("light", "dark"):
        pg = b.new_page(viewport={"width": 1040, "height": 900}, color_scheme=scheme)
        pg.set_default_timeout(5000)
        pg.set_default_navigation_timeout(20000)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        pg.goto(f"http://127.0.0.1:{port}/settings.html?server=1")
        pg.wait_for_timeout(600)
        pg.evaluate("window.__goPage('settings-fn-summaries')")
        pg.wait_for_timeout(300)
        field, reset, msg = pg.locator("#summary_prompt"), pg.locator("#summary_prompt_reset"), pg.locator("#summary_prompt_msg")

        def stored():
            return pg.evaluate("window.__TAURI__.core.invoke('get_prefs').then(p => p.summary_prompt ?? '')")

        def shoot(name):
            pg.mouse.move(0, 0)
            pg.wait_for_timeout(1900)  # past the Saved check
            pg.screenshot(path=str(out / f"summary-prompt-{name}-{scheme}.png"))

        def leave():
            pg.locator("#page_settings-fn-summaries h2").click()
            pg.wait_for_timeout(200)

        murmurs = field.input_value()
        check("starts from Murmur's prompt", "Key points:" in murmurs and "Open questions:" in murmurs, murmurs[:60])
        check("no Reset while unedited", not reset.is_visible() and stored() == "")
        shoot("default")

        field.fill(OWN)
        check("Reset while editing", reset.is_visible())
        leave()
        check("an edit is stored", stored() == OWN, stored())
        check("no message after a save", msg.inner_text().strip() == "", msg.inner_text())
        shoot("edited")

        long = "a" * 1501
        field.fill(long)
        leave()
        check("too long says so", "1501 characters, the limit is 1500" in msg.inner_text(), msg.inner_text())
        check("too long is not stored", stored() == OWN)
        shoot("too-long")
        pg.evaluate("""async () => {
            const { prefsStore } = await import("./lib/prefs-store.js");
            await prefsStore.save({ meeting_detection: "ask" });
        }""")
        check("the refused text stays when another setting saves", field.input_value() == long)

        # Reset clicked straight from the field: its change saves first.
        field.fill(OWN + " Be brief.")
        reset.click()
        pg.wait_for_timeout(300)
        check("Reset brings Murmur's prompt back", field.input_value() == murmurs and not reset.is_visible())
        check("Reset stores the default", stored() == "", stored())
        check("Reset clears the message", msg.inner_text().strip() == "", msg.inner_text())
        field.fill("")
        leave()
        check("an emptied field is Murmur's prompt again", field.input_value() == murmurs and stored() == "")

        # The meeting an older server summarised with its own prompt.
        pg.evaluate("""() => {
            const inv = window.__TAURI__.core.invoke;
            window.__TAURI__.core.invoke = async (cmd, a) => {
                const r = await inv(cmd, a);
                if (cmd === "meeting_get") r.summary.prompt_ignored = true;
                return r;
            };
            window.__goPage("meetings");
        }""")
        pg.wait_for_timeout(300)
        pg.click('#mt_list [data-id="m2"] .lw-mt-open')
        pg.wait_for_timeout(200)
        pg.click("#mt_tab_summary")
        by = pg.inner_text("#mt_summary_by")
        check("an older server's own prompt is named", by == "by the Murmur server, with its own prompt. Update it to use yours.", by)
        shoot("older-server")
        pg.close()
    b.close()

check("no page errors", not errors, "; ".join(errors))
sys.exit(1 if fails else 0)
