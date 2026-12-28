"""Run the browser checks (check_*.py) against the mock, in parallel.

From apps/murmur-windows:
    python3 tools/settings_mock/run_checks.py                  # all of them
    python3 tools/settings_mock/run_checks.py org_setup notes  # some
Serves the committed ui/dist itself on a free port; after a change under
ui/src run `npm --prefix ui run build` first. Needs Playwright and its
headless Chromium, at the version in requirements.txt:
    pip install -r tools/settings_mock/requirements.txt
    playwright install --only-shell chromium
Prints the output of failed checks only, then one summary line with each
check's seconds. Exits non-zero when a check fails or hangs. Screenshots go to
shots/ (gitignored). No retries: a check that fails now and then has a bug.
"""
import argparse
import http.server
import os
import pathlib
import signal
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor, as_completed

import serve

HERE = pathlib.Path(__file__).resolve().parent
running = set()


class QuietHandler(serve.Handler):
    def log_message(self, *args):
        pass


def names(given):
    """The check files for `given` ("notes", "check_notes" or "check_notes.py"), or all."""
    every = {f.stem.removeprefix("check_"): f for f in sorted(HERE.glob("check_*.py"))}
    if not every:
        raise SystemExit(f"no checks found in {HERE}")
    if not given:
        return every
    picked = {pathlib.Path(g).stem.removeprefix("check_") for g in given}
    if picked - every.keys():
        raise SystemExit(f"no such check: {', '.join(sorted(picked - every.keys()))}")
    return {n: f for n, f in every.items() if n in picked}


def stop(proc):
    try:
        os.killpg(proc.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass  # it ended just now


def run(path, port, limit):
    """(failure or None, output, seconds) of one check."""
    start = time.monotonic()
    # Its own process group, so stopping it takes Playwright's driver along;
    # the browser exits when the driver's pipe closes.
    proc = subprocess.Popen(
        [sys.executable, "-u", str(path), str(port)],
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True,
    )
    running.add(proc)
    try:
        out, _ = proc.communicate(timeout=limit)
        failure = f"exit {proc.returncode}" if proc.returncode else None
    except subprocess.TimeoutExpired:
        stop(proc)
        out, _ = proc.communicate()
        failure = f"hung, stopped after {limit:g} s"
    running.discard(proc)
    return failure, out.decode(errors="replace"), time.monotonic() - start


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("check", nargs="*", help="checks to run, with or without check_ and .py (default: all)")
    ap.add_argument("-j", "--jobs", type=int, default=os.cpu_count(), help="checks at once (default: the CPU count, %(default)s)")
    ap.add_argument("--timeout", type=float, default=180, help="seconds before a check counts as hung (default: %(default)s)")
    args = ap.parse_args()
    checks = names(args.check)
    signal.signal(signal.SIGTERM, signal.default_int_handler)  # as Ctrl-C: the checks stop too

    server = serve.make_server(0, QuietHandler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    start = time.monotonic()
    failed, took = [], {}
    with ThreadPoolExecutor(args.jobs) as pool:
        # The longest first (by size, near enough), so none is left to run alone at the end.
        order = sorted(checks, key=lambda n: -checks[n].stat().st_size)
        jobs = {pool.submit(run, checks[n], server.server_port, args.timeout): n for n in order}
        try:
            for job in as_completed(jobs):
                name = jobs[job]
                failure, out, took[name] = job.result()
                if failure:
                    failed.append(name)
                    print(f"=== check_{name}.py: {failure}\n{out.rstrip()}\n", flush=True)
        except KeyboardInterrupt:
            pool.shutdown(wait=False, cancel_futures=True)
            for proc in list(running):
                stop(proc)
            raise
    times = ", ".join(f"{n} {s:.0f}" for n, s in sorted(took.items(), key=lambda t: -t[1]))
    result = f"{len(failed)} of {len(checks)} FAILED ({', '.join(sorted(failed))})" if failed else f"{len(checks)} ok"
    print(f"{result} in {time.monotonic() - start:.0f} s, {args.jobs} at once; seconds each: {times}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
