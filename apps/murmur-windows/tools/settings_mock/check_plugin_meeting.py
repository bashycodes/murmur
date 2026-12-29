"""Headless check of plugins that start when a meeting ends (D217)
against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_plugin_meeting.py [port]
The card says when it starts and how the last meeting's run went; the
trigger's select turns a plugin into one and back, keeping its shortcut;
paste and card are not offered then; the test needs no sample; what is
saved has no key beside `kind`; the line and the webhook's hint name what is
sent, the transcript only when the Body does; clearing a Body keeps its box;
a key header's key is stored by Save only, apart from the plugin (D256).
Writes shots/plugin-meeting-*.png
(gitignored). Exits non-zero on a failed check.
"""
import pathlib
import sys

from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).resolve().parent
port = sys.argv[1] if len(sys.argv) > 1 else "8765"
out = HERE / "shots"
out.mkdir(exist_ok=True)
fails, errors = [], []


def check(name, cond):
    print(("ok   " if cond else "FAIL ") + name)
    if not cond:
        fails.append(name)


def calls(pg, name):
    return pg.evaluate(f"window.__mockCalls.filter(c => c[0] === '{name}').map(c => c[1])")


with sync_playwright() as p:
    b = p.chromium.launch()
    for scheme in ("light", "dark"):
        pg = b.new_page(viewport={"width": 1280, "height": 980}, color_scheme=scheme)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        pg.add_init_script(f"localStorage.setItem('lw-theme', '{scheme}')")
        pg.goto(f"http://127.0.0.1:{port}/settings.html?plugins=meeting")
        pg.wait_for_timeout(400)
        pg.evaluate("window.__goPage('plugins')")
        pg.wait_for_timeout(300)
        shot = lambda n: pg.screenshot(path=str(out / f"plugin-meeting-{n}-{scheme}.png"))
        cards = pg.locator(".lw-plugin-chip-open")
        sent, off, held = (cards.nth(i).inner_text() for i in range(3))
        check(f"{scheme}: the card says when it starts", "When a meeting ends" in sent and "No shortcut" not in sent)
        check(f"{scheme}: its last run", "Last meeting, " in sent and "Sent to webhook" in sent)
        check(f"{scheme}: why it didn't run", "Didn't run: Meeting summaries are off" in off)
        check(f"{scheme}: none on a plugin with a shortcut", "Last meeting" not in held)
        shot("list")

        cards.nth(0).click()
        pg.wait_for_timeout(200)
        check(f"{scheme}: the trigger is picked", pg.input_value("#va_trigger") == "meeting_end")
        check(f"{scheme}: no shortcut, Use when or sample", not any(pg.locator(s).is_visible() for s in ("#va_chord", "#va_use_when", "#va_test_text")))
        line = lambda: pg.inner_text("#va_line")
        check(f"{scheme}: the line says when, and what the Body sends", line() == "On: starts once after each meeting. Sends the title and summary to https://hooks.example.com/in.")
        nodes = pg.text_content("#va_graph")
        check(f"{scheme}: the graph starts with the meeting", "When a meeting ends" in nodes and "Meeting summary" in nodes and "Speech to text" not in nodes)
        shot("trigger")
        pg.click("#va_add")
        offered = [x.inner_text() for x in pg.locator("#va_add_menu button").all() if x.is_visible()]
        check(f"{scheme}: Add step offers AI, webhook and script", offered == ["Ask AI", "Output: webhook", "Output: script"])
        pg.keyboard.press("ArrowDown")
        check(f"{scheme}: the arrow keys skip what isn't offered", pg.evaluate("document.activeElement.dataset.kind") == "webhook")
        shot("add-step")
        pg.click("#va_add")

        pg.locator(".lw-pg-node.is-step").first.click()
        pg.wait_for_timeout(50)
        check(f"{scheme}: the body and its values", "fields.meeting.title" in pg.input_value("#va_body") and ".transcript" in pg.inner_text("#va_body_hint"))
        kinds = pg.eval_on_selector_all("#va_kind option:not([hidden])", "os => os.map(o => o.value)")
        check(f"{scheme}: Send to offers webhook and script", kinds == ["webhook", "script"])
        hint = lambda: pg.inner_text("#va_hook_hint")
        check(f"{scheme}: the hint names it too", hint() == "Sends the title and summary. http:// isn't encrypted.")
        shot("webhook")
        body = pg.input_value("#va_body")
        pg.fill("#va_body", '{"all": "{{fields.meeting.transcript}}"}')
        check(f"{scheme}: a Body with the transcript says so", "Sends the transcript to " in line() and hint().startswith("Sends the transcript. "))
        shot("webhook-transcript")
        pg.fill("#va_body", "")
        every = "the title, start time, summary, action items and send time"
        check(f"{scheme}: no Body: no transcript", f"Sends {every} to " in line() and hint().startswith(f"Sends {every}. "))
        shot("webhook-no-body")
        pg.fill("#va_body", body)
        pg.select_option("#va_kind", "script")
        check(f"{scheme}: a script gets everything", "Gives everything but its Context, the transcript too, to " in line() or "Off until you choose a script." == line())
        pg.select_option("#va_kind", "webhook")
        check(f"{scheme}: the body comes back after a kind switch", "fields.meeting.title" in pg.input_value("#va_body"))
        pg.click("#va_test")
        pg.wait_for_timeout(150)
        check(f"{scheme}: the test passes on the made-up meeting", pg.inner_text("#va_test_status").startswith("Passed"))
        check(f"{scheme}: only the step has a badge", pg.locator(".lw-pg-badge").count() == 1)
        shot("test")
        pg.fill("#va_body", "")
        pg.click("#va_save")
        pg.wait_for_timeout(150)
        saved = calls(pg, "set_prefs")[-1]["prefs"]["voice_actions"]["items"][0]
        check(f"{scheme}: saved on, with no empty body", saved["enabled"] and "body" not in saved["steps"][0])
        pg.click("#va_back")

        # A held plugin turned into one, then back.
        cards.nth(2).click()
        pg.wait_for_timeout(200)
        pg.select_option("#va_trigger", "meeting_end")
        pg.wait_for_timeout(50)
        check(f"{scheme}: a paste output keeps it off", pg.inner_text("#va_line") == "Off until the output is a webhook or a script.")
        shot("paste")
        pg.click("#va_save")
        pg.wait_for_timeout(150)
        saved = calls(pg, "set_prefs")[-1]["prefs"]["voice_actions"]["items"][2]
        check(f"{scheme}: saved off, the trigger with no other key", saved["enabled"] is False and saved["trigger"] == {"kind": "meeting_end"})
        pg.select_option("#va_trigger", "hold")
        check(f"{scheme}: the shortcut comes back", pg.input_value("#va_chord") == "Ctrl+Alt+N" and pg.locator("#va_test_text").is_visible())
        pg.click("#va_back")
        if pg.locator("#va_discard_ok").is_visible():
            pg.click("#va_discard_ok")

        # A held plugin whose webhook has a Body: clearing it keeps the box.
        cards.nth(3).click()
        pg.wait_for_timeout(200)
        node = pg.locator(".lw-pg-node.is-step").first
        node.click()
        pg.fill("#va_body", "")
        pg.locator(".lw-pg-node").first.click()
        node.click()
        check(f"{scheme}: a cleared Body can be filled again", pg.locator("#va_body").is_visible() and pg.input_value("#va_body") == "")
        check(f"{scheme}: held, its hint is as before", hint() == "Gets the text, transcript, app and time as JSON. http:// isn't encrypted.")
        # D256: a key header. The key is stored by Save, never in the plugin.
        body = '{"captureId": "{{id}}", "text": "{{text}}"}'
        pg.fill("#va_body", body)
        check(f"{scheme}: the hint lists the Body's values", all(v in pg.inner_text("#va_body_hint") for v in ("{{id}}", "{{timezone}}", "{{source}}")))
        keyed = lambda: [c["value"] for c in calls(pg, "webhook_key_set")]
        placeholder = lambda: pg.get_attribute("#va_key", "placeholder")
        pg.fill("#va_key", "sk-made-up-9876")
        saves = len(calls(pg, "set_prefs"))
        pg.click("#va_save")
        pg.wait_for_timeout(100)
        check(f"{scheme}: a key without its header's name isn't saved", "header name" in pg.inner_text("#va_err") and pg.inner_text("#va_saved") == "" and len(calls(pg, "set_prefs")) == saves)
        pg.fill("#va_key_header", "X-Api-Key")
        pg.click("#va_test")
        pg.wait_for_timeout(150)
        check(f"{scheme}: Test run uses the typed key and stores nothing", calls(pg, "voice_action_test")[-1]["key"] == "sk-made-up-9876" and keyed() == [])
        node.click()
        check(f"{scheme}: it is still in its field", pg.input_value("#va_key") == "sk-made-up-9876")
        pg.click("#va_save")
        pg.wait_for_timeout(150)
        saved = calls(pg, "set_prefs")[-1]["prefs"]["voice_actions"]["items"][3]
        check(f"{scheme}: Save stores the key and shows it masked", keyed() == ["sk-made-up-9876"] and pg.input_value("#va_key") == "" and placeholder().endswith("9876 saved"))
        check(f"{scheme}: the plugin has the header and no key", saved["steps"][0]["key_header"] == "X-Api-Key" and saved["steps"][0]["body"] == body and "sk-made" not in str(saved))
        pg.locator("#va_key").scroll_into_view_if_needed()
        shot("webhook-key")
        # Another URL and key, then Discard: the saved ones stay.
        pg.fill("#va_url", "https://hooks.example.com/other")
        pg.fill("#va_key", "sk-another-1111")
        pg.wait_for_timeout(50)
        check(f"{scheme}: another address has no key", placeholder() == "Paste key")
        pg.click("#va_back")
        pg.click("#va_discard_ok")
        cards.nth(3).click()
        pg.wait_for_timeout(200)
        node.click()
        pg.wait_for_timeout(50)
        check(f"{scheme}: Discard keeps the saved key", keyed() == ["sk-made-up-9876"] and pg.input_value("#va_key") == "" and placeholder().endswith("9876 saved"))
        # The key alone is a change too.
        pg.fill("#va_key", "sk-another-1111")
        pg.click("#va_back")
        check(f"{scheme}: a typed key asks before it is lost", pg.locator("#va_discard_ok").is_visible())
        pg.click("#va_discard_ok")
        # A new plugin, discarded.
        pg.click("#va_new")
        pg.locator(".lw-pick-card", has_text="Blank").click()
        pg.fill("#va_name", "Not kept")
        pg.locator(".lw-pg-node.is-step").first.click()
        pg.select_option("#va_kind", "webhook")
        pg.fill("#va_url", "https://hooks.example.com/new")
        pg.fill("#va_key_header", "X-Api-Key")
        pg.fill("#va_key", "sk-another-2222")
        pg.click("#va_back")
        pg.click("#va_discard_ok")
        check(f"{scheme}: a discarded new plugin leaves no key", keyed() == ["sk-made-up-9876"])
        cards.nth(3).click()
        pg.wait_for_timeout(200)
        node.click()
        ai_hint = lambda: pg.inner_text("#va_ai_hint")
        ask_ai = lambda: (pg.click("#va_add"), pg.locator("#va_add_menu [data-kind=interpret]").click())
        ask_ai()
        check(f"{scheme}: held, the AI step's line is as before", ai_hint() == "The AI fills these fields from the text, one per line.")
        pg.click("#va_back")
        pg.click("#va_discard_ok")
        cards.nth(0).click()
        pg.wait_for_timeout(200)
        pg.locator(".lw-pg-node").nth(1).click()
        check(f"{scheme}: the summary step says what it gives", pg.inner_text("#va_stt_hint") == "The meeting's title, start time, summary and action items.")
        ask_ai()
        check(f"{scheme}: the AI step says what the engine reads", ai_hint() == "The AI reads the title, start time, summary and action items.")
        shot("ai")
        pg.close()
    b.close()

check("no page errors", not errors)
if errors:
    print("\n".join(errors))
sys.exit(1 if fails else 0)
