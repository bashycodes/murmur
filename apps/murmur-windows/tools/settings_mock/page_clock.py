"""Page time that a check moves itself, for the check_*.py scripts.

    hold(pg)               # before pg.goto()
    pg.clock.run_for(200)  # the page gets exactly 200 ms, however slow the machine

So a wait is still a limit: what the page does too late, or undoes too early,
fails; only a slow machine is forgiven. CSS transitions run in real time.
"""
import time


def hold(target):
    """Stop the clock of a page or a context (all its pages share one)."""
    target.clock.install()
    target.clock.pause_at(time.time() + 3600)
