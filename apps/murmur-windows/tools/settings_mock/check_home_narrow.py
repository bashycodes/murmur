"""Headless check of Home, Insights and Meetings at the window's minimum
size (960x640) with Hebrew rows, against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_home_narrow.py [port] [out-dir]
Home: the stats rail is a row above full-width history (its budget warning
stays), hover actions show under the text without moving the list, a Hebrew row reads right to left. Delete shows
"Deleted · Undo"; Undo keeps the row, otherwise history_delete runs only
after ~6 s. Insights: the heatmap fits its card, newest week on the right.
Meetings: a Hebrew preview and transcript read right to left.
Writes PNGs to out-dir (default shots/, gitignored). Text is synthetic.
"""
import pathlib
import sys

from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).resolve().parent
port = sys.argv[1] if len(sys.argv) > 1 else "8765"
out = pathlib.Path(sys.argv[2]) if len(sys.argv) > 2 else HERE / "shots"
out.mkdir(parents=True, exist_ok=True)
fails = []

HE_ROW = "נקבע פגישה קצרה ביום שלישי, ונעבור יחד על רשימת המשימות לשבוע הבא."
HE_TURNS = ["בוקר טוב לכולם. נתחיל בעדכון קצר על המעבר למשרד החדש, ואחר כך נדבר על לוח הזמנים.", "מצוין, יש לי שתי שאלות על התקציב."]

# Adds one Hebrew history row and one Hebrew meeting to the mock's answers.
INJECT = """([row, turns]) => {
  const orig = window.__TAURI__.core.invoke;
  const now = Date.now();
  const meeting = { id: "mhe", started_ms: now - 600e3, duration_ms: 420e3, app: null, status: "done", has_audio: false,
    turns: turns.map((text, i) => ({ speaker: i ? "others" : "me", start_ms: 1000 + i * 5000, end_ms: 4000 + i * 5000, text })) };
  window.__TAURI__.core.invoke = async (cmd, args) => {
    if (cmd === "meeting_get" && args.id === "mhe") return structuredClone(meeting);
    const r = await orig(cmd, args);
    if (cmd === "history_list" && !args.query && !window.__heGone)
      return [{ id: 99, ts: now - 5e3, app: "notepad.exe", url: null, raw: row, formatted: row, pasted: row, edited: null,
        duration_ms: 4000, words: 12, lang: "he", route: "pc", final_text: row, ai_edited: false, has_audio: true }, ...r];
    if (cmd === "history_delete" && args.id === 99) window.__heGone = true;
    if (cmd === "meeting_list")
      return [{ id: "mhe", started_ms: meeting.started_ms, duration_ms: meeting.duration_ms, app: null, status: "done",
        error: null, turns: 2, preview: turns[0], has_audio: false }, ...r];
    return r;
  };
}"""


def check(name, cond, extra=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  ({extra})" if extra and not cond else ""))
    if not cond:
        fails.append(name)


def deletes(pg):
    return pg.evaluate("window.__mockCalls.filter(([c]) => c === 'history_delete').length")


with sync_playwright() as p:
    b = p.chromium.launch()
    errors = []
    for scheme in ["dark", "light"]:
        tag = f"[{scheme}] "
        pg = b.new_page(viewport={"width": 960, "height": 640}, color_scheme=scheme)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        pg.goto(f"http://127.0.0.1:{port}/settings.html")
        pg.wait_for_timeout(400)
        pg.evaluate(INJECT, [HE_ROW, HE_TURNS])
        pg.evaluate("window.__goPage('home')")
        pg.wait_for_timeout(400)

        stats = pg.locator(".lw-home-stats").bounding_box()
        feed = pg.locator(".lw-home-feed").bounding_box()
        check(tag + "stats row sits above the list", stats["y"] + stats["height"] <= feed["y"] + 1)
        check(tag + "history takes the full width", feed["width"] > 600, str(feed["width"]))
        he = pg.locator('.lw-hist-row[data-id="99"] .lw-hist-text')
        check(tag + "Hebrew row is dir=auto and reads RTL", he.get_attribute("dir") == "auto" and he.evaluate("e => getComputedStyle(e).direction") == "rtl")
        pg.screenshot(path=str(out / f"home-960-{scheme}.png"))

        row = pg.locator('.lw-hist-row[data-id="99"]')
        acts = row.locator(".lw-hist-actions")
        check(tag + "quota help hidden while the budget is not reached", not pg.is_visible("#home_quota_help"))
        before = row.bounding_box()["height"]
        row.hover()
        pg.wait_for_timeout(100)
        check(tag + "hover does not grow the row", row.bounding_box()["height"] == before)
        text_box = row.locator(".lw-hist-text").bounding_box()
        check(tag + "hover actions open under the text", acts.bounding_box()["y"] >= text_box["y"] + text_box["height"] - 1)
        pg.screenshot(path=str(out / f"home-960-hover-{scheme}.png"))

        # Delete, then Undo: nothing is deleted and the row comes back.
        row.locator('button[aria-label="Delete"]').click()
        pg.wait_for_timeout(200)
        check(tag + "toast shows after delete", pg.is_visible("#hist_toast"))
        check(tag + "row leaves the list at once", pg.locator('.lw-hist-row[data-id="99"]').count() == 0)
        pg.screenshot(path=str(out / f"home-960-undo-toast-{scheme}.png"))
        pg.click("#hist_undo")
        pg.wait_for_timeout(300)
        check(tag + "Undo brings the row back, nothing deleted", pg.locator('.lw-hist-row[data-id="99"]').count() == 1 and deletes(pg) == 0)
        check(tag + "toast gone after Undo", not pg.is_visible("#hist_toast"))

        # Delete and wait: history_delete only after the toast runs out.
        pg.locator('.lw-hist-row[data-id="99"]').hover()
        pg.locator('.lw-hist-row[data-id="99"] button[aria-label="Delete"]').click()
        pg.wait_for_timeout(3000)
        check(tag + "not deleted while the toast shows", deletes(pg) == 0)
        pg.wait_for_timeout(3500)
        check(tag + "deleted after ~6 s", deletes(pg) == 1 and not pg.is_visible("#hist_toast"))

        pg.evaluate("window.__goPage('insights')")
        pg.wait_for_timeout(400)
        card = pg.locator("#ins_heat").evaluate("e => { const c = e.closest('.fl-card'); return [c.scrollWidth, c.clientWidth] }")
        check(tag + "heatmap fits its card", card[0] <= card[1], str(card))
        right = pg.locator("#ins_heat").evaluate("e => { const p = e.parentElement.getBoundingClientRect(); const last = [...e.children].pop().getBoundingClientRect(); return last.right <= p.right + 0.5 }")
        check(tag + "newest week is inside the card", right)
        cols = pg.locator("#ins_heat").evaluate("e => getComputedStyle(e).getPropertyValue('--cols')")
        check(tag + "fewer weeks than 18 at 960 px", 0 < int(cols) < 18, cols)
        names = pg.eval_on_selector_all("#ins_apps .fl-usage-label", "es => es.map(e => [e.textContent, getComputedStyle(e).textTransform])")
        check(tag + "app names shown as sent, not upper-cased", names[0] == ["Slack", "none"], str(names))
        pg.screenshot(path=str(out / f"insights-960-{scheme}.png"))

        pg.evaluate("window.__goPage('meetings')")
        pg.wait_for_timeout(400)
        prev = pg.locator(".lw-mt-preview").first
        check(tag + "meeting preview dir=auto, plaintext bidi", prev.get_attribute("dir") == "auto" and prev.evaluate("e => getComputedStyle(e).unicodeBidi") == "plaintext" and prev.evaluate("e => getComputedStyle(e).direction") == "rtl")
        pg.screenshot(path=str(out / f"meetings-he-{scheme}.png"))
        prev.click()
        pg.wait_for_timeout(400)
        said = pg.locator(".lw-mt-said").first
        check(tag + "transcript segment dir=auto, RTL", said.get_attribute("dir") == "auto" and said.evaluate("e => getComputedStyle(e).direction") == "rtl")
        pg.screenshot(path=str(out / f"meeting-he-detail-{scheme}.png"))
        pg.close()

    # Wide window: the rail stays on the right.
    pg = b.new_page(viewport={"width": 1280, "height": 800}, color_scheme="dark")
    pg.goto(f"http://127.0.0.1:{port}/settings.html")
    pg.wait_for_timeout(400)
    pg.evaluate("window.__goPage('home')")
    pg.wait_for_timeout(400)
    stats = pg.locator(".lw-home-stats").bounding_box()
    feed = pg.locator(".lw-home-feed").bounding_box()
    check("[1280] rail stays right of the list", stats["x"] >= feed["x"] + feed["width"])
    pg.screenshot(path=str(out / "home-1280-dark.png"))
    pg.close()

    # Small window, budget reached: the warning stays.
    pg = b.new_page(viewport={"width": 960, "height": 640}, color_scheme="dark")
    pg.add_init_script("window.__budgetReached = true")
    pg.goto(f"http://127.0.0.1:{port}/settings.html")
    pg.wait_for_timeout(400)
    pg.evaluate("window.__goPage('home')")
    pg.wait_for_timeout(400)
    check("[960] budget reached: warning shown", pg.is_visible("#home_quota_help") and "Budget reached" in pg.inner_text("#home_quota_help"))
    pg.screenshot(path=str(out / "home-960-budget-dark.png"))
    b.close()
    check("no page errors", not errors, str(errors))

print("FAILED:" if fails else "all ok", *fails)
sys.exit(1 if fails else 0)
