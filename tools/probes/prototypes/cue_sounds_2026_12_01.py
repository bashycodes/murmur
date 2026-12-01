#!/usr/bin/env python3
"""Render candidate dictation cue sets (Start, Stop, Lock, Paste, Error) to WAV.

Probe for the 2026-12-01 cue-sound change, not a permanent tool. The current
cues (apps/murmur-windows/src/sounds.rs `recipe()`, 660/880 Hz sine steps) sound
robotic, so this renders three softer candidate sets, all synthesised here (no
third-party samples):

  marimba  soft wooden bar: fundamental + ~4x and ~9.2x overtones, short decays
  bell     glassy bell: inharmonic partials (2.0, 2.76, 5.4, 8.93), long decays
  pop      warm bubble: near-pure sine with a fast upward pitch glide

plus `current`, a port of today's Windows recipe for comparison. The owner
ranked pop > marimba > current > bell, so four pop variants follow, each moving
along one axis: pop_soft, pop_wood, pop_bright, pop_drop. The listening page
shows only pop (base) and those variants.

Each set is a small data table meant to be ported as-is to Rust and Kotlin:
  VOICE: partials (freq ratio, amplitude, decay seconds), attack ms, optional
         pitch glide (fractional rise, time constant seconds)
  CUES:  per cue: total ms, peak dBFS, notes (onset ms, frequency Hz, gain)
A note is sum(amp * sin(phase(ratio*f)) * exp(-t/decay)) under a raised-cosine
attack; the cue gets a raised-cosine fade over its last FADE_MS and is then
scaled so its peak hits the cue's peak dBFS.

Usage: cue_sounds_2026_12_01.py OUT_DIR
Writes OUT_DIR/<set>/<cue>.wav (22050 Hz mono PCM16) and OUT_DIR/index.html (a
listening page fragment with the WAVs inlined), and prints duration, peak and DC
per file. Asserts the acceptance limits. Needs numpy.
"""
import base64
import io
import sys
import wave
from pathlib import Path

import numpy as np

RATE = 22_050
FADE_MS = 30
CUE_NAMES = ["start", "stop", "lock", "paste", "error"]

# Equal-tempered pitches used below (Hz).
F3, GS3, A3, B3 = 174.61, 207.65, 220.00, 246.94
D4, G4, B4 = 293.66, 392.00, 493.88
C5, D5, E5, G5, GS5, B5 = 523.25, 587.33, 659.26, 783.99, 830.61, 987.77
C6, E6 = 1046.50, 1318.51
CS4, E4, A4, CS5, A5, CS6 = 277.18, 329.63, 440.00, 554.37, 880.00, 1108.73

# G major: fifth up / down, triad, small high pop, low falling third
POP_CUES = {
    "start": {"ms": 220, "peak_db": -8, "notes": [(0, G4, 0.8), (90, D5, 1.0)]},
    "stop": {"ms": 220, "peak_db": -8, "notes": [(0, D5, 1.0), (90, G4, 0.8)]},
    "lock": {"ms": 260, "peak_db": -8, "notes": [(0, G4, 0.7), (60, B4, 0.8), (120, D5, 1.0)]},
    "paste": {"ms": 120, "peak_db": -12, "notes": [(0, G5, 1.0)]},
    "error": {"ms": 360, "peak_db": -10, "notes": [(0, D4, 1.0), (140, B3, 0.9)]},
}

SETS = {
    "marimba": {
        "voice": {
            "partials": [(1.0, 1.0, 0.20), (3.93, 0.30, 0.06), (9.2, 0.08, 0.02)],
            "attack_ms": 3,
        },
        "cues": {  # C major: fifth up / down, triad, high tap, low falling third
            "start": {"ms": 240, "peak_db": -8, "notes": [(0, C5, 0.8), (90, G5, 1.0)]},
            "stop": {"ms": 240, "peak_db": -8, "notes": [(0, G5, 1.0), (90, C5, 0.8)]},
            "lock": {"ms": 290, "peak_db": -8, "notes": [(0, C5, 0.7), (70, E5, 0.8), (140, G5, 1.0)]},
            "paste": {"ms": 150, "peak_db": -12, "notes": [(0, C6, 1.0)]},
            "error": {"ms": 380, "peak_db": -10, "notes": [(0, A3, 1.0), (140, F3, 0.9)]},
        },
    },
    "bell": {
        "voice": {
            "partials": [(1.0, 1.0, 0.60), (2.0, 0.35, 0.40), (2.76, 0.45, 0.25),
                         (5.40, 0.18, 0.12), (8.93, 0.08, 0.06)],
            "attack_ms": 2,
        },
        "cues": {  # E major, an octave up from marimba's register
            "start": {"ms": 260, "peak_db": -9, "notes": [(0, E5, 0.8), (90, B5, 1.0)]},
            "stop": {"ms": 260, "peak_db": -9, "notes": [(0, B5, 1.0), (90, E5, 0.8)]},
            "lock": {"ms": 300, "peak_db": -9, "notes": [(0, E5, 0.6), (70, GS5, 0.7), (140, B5, 0.9)]},
            "paste": {"ms": 160, "peak_db": -13, "notes": [(0, E6, 1.0)]},
            "error": {"ms": 390, "peak_db": -11, "notes": [(0, B3, 1.0), (150, GS3, 0.9)]},
        },
    },
    "pop": {
        "voice": {
            "partials": [(1.0, 1.0, 0.07), (2.0, 0.12, 0.03)],
            "attack_ms": 2,
            "glide": (0.35, 0.025),  # pitch rises 35% with a 25 ms time constant
        },
        "cues": POP_CUES,
    },
    "pop_soft": {  # rounder: weaker octave, slower attack, half the glide
        "voice": {
            "partials": [(1.0, 1.0, 0.08), (2.0, 0.04, 0.03)],
            "attack_ms": 6,
            "glide": (0.15, 0.03),
        },
        "cues": {c: {**cue, "peak_db": cue["peak_db"] - 2} for c, cue in POP_CUES.items()},
    },
    "pop_wood": {  # pop plus a quiet marimba-style 3.93x partial for body
        "voice": {
            "partials": [(1.0, 1.0, 0.08), (2.0, 0.08, 0.03), (3.93, 0.15, 0.03)],
            "attack_ms": 3,
            "glide": (0.25, 0.025),
        },
        "cues": POP_CUES,
    },
    "pop_bright": {  # A major, about a fifth higher, quicker decay
        "voice": {
            "partials": [(1.0, 1.0, 0.045), (2.0, 0.15, 0.02)],
            "attack_ms": 2,
            "glide": (0.30, 0.02),
        },
        "cues": {
            "start": {"ms": 180, "peak_db": -9, "notes": [(0, E5, 0.8), (70, A5, 1.0)]},
            "stop": {"ms": 180, "peak_db": -9, "notes": [(0, A5, 1.0), (70, E5, 0.8)]},
            "lock": {"ms": 220, "peak_db": -9, "notes": [(0, A5, 0.7), (50, CS6, 0.8), (100, E6, 0.9)]},
            "paste": {"ms": 100, "peak_db": -13, "notes": [(0, E6, 1.0)]},
            "error": {"ms": 320, "peak_db": -10, "notes": [(0, E4, 1.0), (130, CS4, 0.9)]},
        },
    },
    "pop_drop": {  # water drop: pitch nearly doubles in ~10 ms, very short
        "voice": {
            "partials": [(1.0, 1.0, 0.035), (2.0, 0.06, 0.015)],
            "attack_ms": 1.5,
            "glide": (0.9, 0.01),
        },
        "cues": {
            "start": {"ms": 170, "peak_db": -8, "notes": [(0, G4, 0.8), (70, D5, 1.0)]},
            "stop": {"ms": 170, "peak_db": -8, "notes": [(0, D5, 1.0), (70, G4, 0.8)]},
            "lock": {"ms": 200, "peak_db": -8, "notes": [(0, G4, 0.7), (45, B4, 0.8), (90, D5, 1.0)]},
            "paste": {"ms": 90, "peak_db": -12, "notes": [(0, G5, 1.0)]},
            "error": {"ms": 280, "peak_db": -10, "notes": [(0, D4, 1.0), (120, B3, 0.9)]},
        },
    },
}

# apps/murmur-windows/src/sounds.rs recipe(): (segments (f0, f1, ms), amplitude).
CURRENT = {
    "start": ([(660, 660, 60), (880, 880, 80)], 0.30),
    "stop": ([(880, 880, 60), (660, 660, 80)], 0.30),
    "lock": ([(660, 660, 50), (880, 880, 50), (1320, 1320, 80)], 0.30),
    "paste": ([(1400, 1000, 45)], 0.20),
    "error": ([(300, 220, 140), (220, 180, 160)], 0.35),
}


def raised_cos(n):
    """0 -> 1 over n samples (first sample exactly 0)."""
    return 0.5 - 0.5 * np.cos(np.pi * np.arange(n) / max(n, 1))


def note(voice, f, n):
    t = np.arange(n) / RATE
    glide, tau = voice.get("glide", (0.0, 1.0))
    inst = f * (1 + glide * (1 - np.exp(-t / tau)))  # instantaneous Hz of the fundamental
    phase = 2 * np.pi * np.concatenate(([0.0], np.cumsum(inst[:-1]))) / RATE
    out = sum(a * np.sin(r * phase) * np.exp(-t / d) for r, a, d in voice["partials"])
    na = int(RATE * voice["attack_ms"] / 1000)
    out[:na] *= raised_cos(na)
    return out


def render(voice, cue):
    n = int(RATE * cue["ms"] / 1000)
    x = np.zeros(n)
    for onset_ms, f, gain in cue["notes"]:
        i = int(RATE * onset_ms / 1000)
        x[i:] += gain * note(voice, f, n - i)
    nf = int(RATE * FADE_MS / 1000)
    x[-nf:] *= raised_cos(nf)[::-1]
    x *= 10 ** (cue["peak_db"] / 20) / np.abs(x).max()
    return np.round(x * 32767).astype(np.int16)


def render_current(segs, amp):
    """Port of sounds.rs samples(): 5 ms raised-cosine fades per segment."""
    out, phase = [], 0.0
    for f0, f1, ms in segs:
        n = RATE * ms // 1000
        fade = max(min(RATE * 5 // 1000, n // 2), 1)
        for i in range(n):
            phase += 2 * np.pi * (f0 + (f1 - f0) * i / n) / RATE
            env = (0.5 - 0.5 * np.cos(np.pi * i / fade) if i < fade else
                   0.5 - 0.5 * np.cos(np.pi * (n - 1 - i) / fade) if i >= n - fade else 1.0)
            out.append(int(np.sin(phase) * amp * env * 32767))
    return np.array(out, dtype=np.int16)


def wav_bytes(pcm):
    buf = io.BytesIO()
    with wave.open(buf, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(pcm.tobytes())
    return buf.getvalue()


def stats(pcm):
    x = pcm.astype(np.float64) / 32768
    return {"ms": 1000 * len(pcm) / RATE, "peak_db": 20 * np.log10(np.abs(x).max()),
            "dc": x.mean(), "first": int(pcm[0]), "last": int(pcm[-1])}


PAGE_STYLE = """
:root{--bg:#f7f6f3;--card:#fff;--fg:#1a1a1a;--muted:#6b6b6b;--line:#e4e2dc;--accent:#5b4bd6}
@media (prefers-color-scheme:dark){:root{--bg:#121212;--card:#1d1d1f;--fg:#ececec;--muted:#9a9a9a;--line:#2e2e30;--accent:#a497ff}}
*{box-sizing:border-box}
.page{background:var(--bg);color:var(--fg);font:15px/1.45 system-ui,sans-serif;padding:16px;max-width:760px;margin:0 auto}
h1{font-size:1.3rem;margin:0 0 4px}p.sub{color:var(--muted);margin:0 0 16px}
.card{background:var(--card);border:1px solid var(--line);border-radius:12px;padding:14px;margin-bottom:12px}
.card h2{font-size:1.05rem;margin:0 0 2px}.card p{color:var(--muted);margin:0 0 10px;font-size:.9rem}
.cues{display:flex;flex-wrap:wrap;gap:8px}
button{flex:1 1 90px;min-height:44px;border-radius:8px;border:1px solid var(--accent);background:transparent;
color:var(--accent);font:inherit;cursor:pointer}
button:hover,button:focus-visible{background:var(--accent);color:var(--card)}
"""

# Sets on the listening page: (title, one-line description).
PAGE_SETS = {
    "pop": ("Pop (base)", "The pick so far: a near-pure tone that bends up quickly, like a bubble."),
    "pop_soft": ("Pop soft", "Rounder and a little quieter: gentler start, less bend, almost no overtone."),
    "pop_wood": ("Pop wood", "Pop with a faint marimba knock underneath for more body."),
    "pop_bright": ("Pop bright", "Higher notes and a quicker fade, lighter and airier."),
    "pop_drop": ("Pop drop", "A water drop: a sharp upward bend and a very short ring."),
}


def page(rendered):
    parts = ["<title>Murmur Cue Sounds</title>", f"<style>{PAGE_STYLE}</style>", '<main class="page">',
             "<h1>Murmur cue sounds</h1>",
             '<p class="sub">Pop and four variants, all synthesised. Tap a cue to play it.</p>']
    for name, (title, desc) in PAGE_SETS.items():
        cues = rendered[name]
        parts.append(f'<section class="card"><h2>{title}</h2><p>{desc}</p><div class="cues">')
        for cue, pcm in cues.items():
            uri = "data:audio/wav;base64," + base64.b64encode(wav_bytes(pcm)).decode()
            aid = f"a-{name}-{cue}"
            parts.append(f'<audio id="{aid}" preload="auto" src="{uri}"></audio>'
                         f'<button type="button" onclick="var a=document.getElementById(\'{aid}\');'
                         f'a.currentTime=0;a.play()">{cue.capitalize()}</button>')
        parts.append("</div></section>")
    parts.append("</main>")
    return "\n".join(parts)


def main():
    out = Path(sys.argv[1])
    rendered = {s: {c: render(spec["voice"], spec["cues"][c]) for c in CUE_NAMES} for s, spec in SETS.items()}
    rendered["current"] = {c: render_current(*CURRENT[c]) for c in CUE_NAMES}
    print(f"{'set':8} {'cue':6} {'ms':>4} {'peak dBFS':>9} {'DC':>9} first last")
    for s, cues in rendered.items():
        (out / s).mkdir(parents=True, exist_ok=True)
        for c, pcm in cues.items():
            (out / s / f"{c}.wav").write_bytes(wav_bytes(pcm))
            st = stats(pcm)
            print(f"{s:8} {c:6} {st['ms']:4.0f} {st['peak_db']:9.2f} {st['dc']:9.1e} {st['first']:5} {st['last']:4}")
            if s != "current":  # acceptance limits for the candidates
                assert st["ms"] <= (400 if c == "error" else 300), (s, c, st)
                assert st["peak_db"] <= -6, (s, c, st)
                assert abs(st["first"]) <= 1 and abs(st["last"]) <= 1, (s, c, st)
                assert abs(st["dc"]) < 1e-3, (s, c, st)
    (out / "index.html").write_text(page(rendered))


if __name__ == "__main__":
    main()
