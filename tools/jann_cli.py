"""Control JANN Terminal from any terminal: scripts, CI, or an interactive terminal on a console.

The app must be running (desktop or --server). This script talks to its HTTP
API, so everything it does shows up live in every open window. Only the
standard library is needed. (Claude uses the app's own MCP server instead:
`JANN-Terminal --mcp`, see desktop/src/mcp.rs.)

    python tools/jann_cli.py consoles
    python tools/jann_cli.py read "Motor ctrl" -n 30
    python tools/jann_cli.py send "Motor ctrl" "sys -status" --wait 1.5
    python tools/jann_cli.py attach "Motor ctrl"        # interactive terminal
    python tools/jann_cli.py --help

The app's address comes from --url or the JANN_URL environment variable
(default http://127.0.0.1:8081). If the app is protected with a PIN and runs on
another machine, give it with --pin or the JANN_PIN environment variable. A console can be given by its name, its
number as shown in the tabs (1, 2…), its id (#0, #1…) or its port (COM5).
"""
import argparse
import json
import os
import re
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid
from pathlib import Path

ANSI_RE = re.compile(r"\x1b\[[0-9;?]*[ -/]*[@-~]")
FLASH_SLOTS = ("bootloader", "partitions", "otadata", "app", "filesystem")


class JannError(Exception):
    pass


# ──────────────────────────────────────────────
# HTTP client
# ──────────────────────────────────────────────

class Jann:
    def __init__(self, url=None, timeout=10.0, pin=None):
        self.url = (url or os.environ.get("JANN_URL") or "http://127.0.0.1:8081").rstrip("/")
        self.timeout = timeout
        self.pin = pin or os.environ.get("JANN_PIN") or None
        self.token = None   # the session, after signing in with the PIN

    def _send(self, method, url, body, headers, timeout):
        h = {"User-Agent": "jann-mcp", **(headers or {})}
        if self.token:
            h["Authorization"] = f"Bearer {self.token}"
        req = urllib.request.Request(url, data=body, method=method, headers=h)
        with urllib.request.urlopen(req, timeout=timeout or self.timeout) as r:
            return r.read()

    def _login(self):
        """The app asked for the PIN: sign in once, the token goes with every request after."""
        if not self.pin:
            raise JannError("JANN Terminal is protected with a PIN: give it with --pin or JANN_PIN")
        self.token = None
        body = json.dumps({"pin": self.pin}).encode()
        try:
            d = json.loads(self._send("POST", f"{self.url}/api/auth/login", body, {"Content-Type": "application/json"}, None))
        except urllib.error.HTTPError as e:
            msg = (json.loads(e.read() or b"{}") or {}).get("msg") or e.reason
            raise JannError(f"PIN not accepted: {msg}")
        self.token = d.get("token")

    def _req(self, method, path, params=None, body=None, headers=None, timeout=None):
        q = {k: v for k, v in (params or {}).items() if v is not None}
        url = f"{self.url}{path}" + (f"?{urllib.parse.urlencode(q)}" if q else "")
        for attempt in (1, 2):
            try:
                data = self._send(method, url, body, headers, timeout)
                break
            except urllib.error.HTTPError as e:
                if e.code == 401 and attempt == 1:
                    self._login()
                    continue
                data = e.read()
                if not data:
                    raise JannError(f"HTTP {e.code} {e.reason}")
                break
            except urllib.error.URLError as e:
                raise JannError(f"cannot reach JANN Terminal at {self.url} ({e.reason}). Is the app running?")
        return json.loads(data) if data else None

    def get(self, endpoint, /, **params):
        return self._req("GET", endpoint, params)

    def post(self, endpoint, /, **params):
        d = self._req("POST", endpoint, params)
        if isinstance(d, dict) and d.get("ok") is False:
            raise JannError(d.get("msg") or "request failed")
        return d

    def post_files(self, path, files, params):
        """multipart/form-data upload: files = {field: Path}."""
        boundary = uuid.uuid4().hex
        parts = []
        for field, p in files.items():
            parts.append(
                f'--{boundary}\r\nContent-Disposition: form-data; name="{field}"; filename="{p.name}"\r\n'
                f"Content-Type: application/octet-stream\r\n\r\n".encode() + p.read_bytes() + b"\r\n")
        body = b"".join(parts) + f"--{boundary}--\r\n".encode()
        d = self._req("POST", path, params, body, {"Content-Type": f"multipart/form-data; boundary={boundary}"},
                      timeout=120)
        if isinstance(d, dict) and d.get("ok") is False:
            raise JannError(d.get("msg") or "request failed")
        return d

    # ── consoles ──
    def consoles(self):
        slots = self.get("/api/state")["slots"]
        setup = self.get("/api/setup") or {}
        out = []
        for i, s in enumerate(slots):
            su = setup.get(str(s["slot"])) or {}
            out.append({
                "number": i + 1,
                "id": s["slot"],
                "name": s.get("label") or f"B{s['slot'] + 1}",
                "port": s.get("port"),
                "connected": s.get("connected"),
                "reconnecting": s.get("reconnecting"),
                "flashing": s.get("flashing"),
                "baud": s.get("baud") or (su.get("serial") or {}).get("baud"),
                "chip": (su.get("chip") or {}).get("id", "esp32"),
                "log": s.get("recording"),
                "elf": (s.get("elf") or {}).get("name"),
                "sequences": (su.get("seq") or {}).get("list") or [],
                "seq_run": s.get("seq"),
            })
        return out

    def console(self, ref):
        """Find a console by name, tab number, #id or port."""
        cs = self.consoles()
        r = str(ref).strip()
        if r.startswith("#") and r[1:].isdigit():
            hit = [c for c in cs if c["id"] == int(r[1:])]
        elif r.isdigit():
            hit = [c for c in cs if c["number"] == int(r)]
        else:
            low = r.lower()
            hit = [c for c in cs if c["name"].lower() == low] or \
                  [c for c in cs if (c["port"] or "").lower() == low.replace("/dev/", "")] or \
                  [c for c in cs if low in c["name"].lower()]
        if not hit:
            raise JannError(f"no console '{ref}'. Consoles: " + ", ".join(f"{c['number']}:{c['name']}" for c in cs))
        if len(hit) > 1:
            raise JannError(f"'{ref}' matches several consoles: " + ", ".join(c["name"] for c in hit))
        return hit[0]

    def _port_of(self, c):
        if not c["port"] or not c["connected"]:
            raise JannError(f"console '{c['name']}' has no board connected")
        return urllib.parse.quote(c["port"], safe="")

    # ── output ──
    def lines(self, ref, n=50, since=None, pattern=None):
        c = self.console(ref)
        if not c["port"]:
            return c, []
        rows = self.get(f"/api/ports/{urllib.parse.quote(c['port'], safe='')}/buffer",
                        since=since if since is not None else -1, limit=0 if pattern else n)
        rows = [{"seq": r["seq"], "ts": r.get("ts", ""), "text": ANSI_RE.sub("", r.get("line", ""))} for r in rows]
        if pattern:
            rx = re.compile(pattern, re.IGNORECASE)
            rows = [r for r in rows if rx.search(r["text"])][-n:]
        return c, rows

    def last_seq(self, c):
        rows = self.get(f"/api/ports/{self._port_of(c)}/buffer", limit=1)
        return rows[-1]["seq"] if rows else 0

    def collect(self, c, since, seconds, until=None):
        """Lines after `since` for up to `seconds`; stops early when `until` matches."""
        rx = re.compile(until, re.IGNORECASE) if until else None
        end = time.time() + seconds
        got, last = [], since
        while True:
            rows = self.get(f"/api/ports/{self._port_of(c)}/buffer", since=last)
            for r in rows:
                last = r["seq"]
                t = ANSI_RE.sub("", r.get("line", ""))
                got.append(t)
                if rx and rx.search(t):
                    return got, True
            if time.time() >= end:
                return got, False
            time.sleep(0.1)

    def send(self, ref, cmd, wait=1.0, until=None, line_ending=None):
        c = self.console(ref)
        since = self.last_seq(c)
        self.post(f"/api/ports/{self._port_of(c)}/send", cmd=cmd, line_ending=line_ending, origin="mcp")
        if wait <= 0 and not until:
            return c, [], None
        got, hit = self.collect(c, since, max(wait, 0.1) if not until else wait, until)
        return c, got, hit if until else None

    # ── ports / connection ──
    def ports(self):
        return self.get("/api/ports/scan")

    def connect(self, ref, port, baud=None):
        c = self.console(ref)
        setup = (self.get("/api/setup") or {}).get(str(c["id"])) or {}
        ser = setup.get("serial") or {}
        pid = port.replace("/dev/", "")
        self.post(f"/api/ports/{urllib.parse.quote(pid, safe='')}/connect", slot=c["id"],
                  baud=baud or ser.get("baud") or 115200, bytesize=ser.get("bytesize", 8),
                  parity=ser.get("parity", "N"), stopbits=ser.get("stopbits", 1), flow=ser.get("flow", "none"))
        return self.console(f"#{c['id']}")

    def disconnect(self, ref):
        c = self.console(ref)
        if not c["port"]:
            raise JannError(f"console '{c['name']}' has no board")
        self.post(f"/api/ports/{urllib.parse.quote(c['port'], safe='')}/disconnect")
        return c

    def reset(self, ref, mode="run"):
        c = self.console(ref)
        self.post(f"/api/ports/{self._port_of(c)}/reset", mode=mode)
        return c

    def find_speed(self, ref):
        c = self.console(ref)
        d = self._req("POST", f"/api/ports/{self._port_of(c)}/autobaud", timeout=30)
        return c, d

    def crashes(self, ref):
        c = self.console(ref)
        if not c["port"]:
            return c, []
        return c, self.get(f"/api/ports/{urllib.parse.quote(c['port'], safe='')}/crashes")

    # ── command sequences (run by the app) ──
    def seq_run(self, ref, name):
        c = self.console(ref)
        self.post(f"/api/slots/{c['id']}/seq/run", name=name)
        return c

    def seq_stop(self, ref):
        c = self.console(ref)
        self.post(f"/api/slots/{c['id']}/seq/stop")
        return c

    def bench(self):
        return self.get("/api/bench")

    # ── flashing ──
    def flash(self, ref, files, mode="single", address=None, baud=None, timeout=300, progress=None):
        c = self.console(ref)
        port = self._port_of(c)
        params = {"mode": mode, "chip": c["chip"], "baud": baud or 921600}
        if mode == "single":
            if len(files) != 1:
                raise JannError("single mode takes exactly one .bin")
            up = {"file": Path(next(iter(files.values())))}
            params["single_addr"] = address
        else:
            bad = set(files) - set(FLASH_SLOTS)
            if bad:
                raise JannError(f"unknown slot(s) {sorted(bad)}; use {', '.join(FLASH_SLOTS)}")
            up = {k: Path(v) for k, v in files.items()}
        for p in up.values():
            if not p.is_file():
                raise JannError(f"file not found: {p}")
        self.post_files(f"/api/ports/{port}/flash", up, params)
        end, seen = time.time() + timeout, 0
        while time.time() < end:
            time.sleep(0.5)
            st = self.get(f"/api/ports/{port}/flash/status")
            out = st.get("output") or []
            if progress:
                for line in out[seen:]:
                    progress(line)
            seen = len(out)
            if not st.get("running") and st.get("success") is not None:
                return c, bool(st["success"]), "".join(out)
        raise JannError("flash did not finish in time")

    # ── logs / consoles ──
    def log_start(self, ref, path=None):
        c = self.console(ref)
        d = self.post(f"/api/slots/{c['id']}/log/start", path=path or "",
                      name=re.sub(r"[^\w.-]+", "_", c["name"]) + time.strftime("_%Y%m%d-%H%M%S"))
        return c, d.get("path")

    def log_stop(self, ref):
        c = self.console(ref)
        d = self.post(f"/api/slots/{c['id']}/log/stop")
        return c, d.get("path")

    def clear(self, ref):
        c = self.console(ref)
        self.post(f"/api/ports/{self._port_of(c)}/clear")
        return c


def _fmt_console(c):
    st = "flashing" if c["flashing"] else "connected" if c["connected"] else "reconnecting" if c["reconnecting"] else "no board"
    port = f" {c['port']} @ {c['baud']}" if c["port"] else ""
    run = c.get("seq_run") or {}
    extra = "".join([f", log: {c['log']}" if c["log"] else "", f", elf: {c['elf']}" if c["elf"] else "",
                     f", sequence running: {run['name']}" if run.get("running") else ""])
    return f"{c['number']}. {c['name']} (#{c['id']}, {c['chip']}) - {st}{port}{extra}"


def _fmt_step(s):
    k = s.get("kind")
    if k == "send":
        return f"send {s.get('cmd') or '(empty line)'}"
    if k == "wait":
        return f"wait {s.get('ms')} ms"
    return f"wait for \"{s.get('pattern')}\"{' (regex)' if s.get('regex') else ''} within {s.get('timeout')} ms"


def _fmt_seq_run(r):
    if not r:
        return "no run yet"
    of = f" of {r['repeat']}" if r.get("repeat") else ""
    fails = f", {r['fails']} failed" if r.get("fails") else ""
    if r.get("running"):
        return f"RUNNING \"{r['name']}\": pass {r['pass']}{of}, step {r['step']}/{r['steps']}: {r['label']}{fails}"
    return f"last run \"{r['name']}\": {r['result']} (pass {r['pass']}{of}{fails})"


def _fmt_sequences(c):
    out = [f"[{c['name']}] {_fmt_seq_run(c.get('seq_run'))}"]
    for q in c.get("sequences") or []:
        rep = f"x{q.get('repeat')}" if q.get("repeat") else "until stopped"
        stop = "stops on a failure" if q.get("stopOnFail", True) else "goes on after a failure"
        out.append(f"- {q.get('name')} ({rep}, {stop}): " + " -> ".join(_fmt_step(s) for s in q.get("steps") or []))
    if len(out) == 1:
        out.append("No sequences saved in this console (they are made in the app: settings > SEQ).")
    return "\n".join(out)


def _dur(ms):
    s = max(0, int(ms // 1000))
    d, h, m, sec = s // 86400, s % 86400 // 3600, s % 3600 // 60, s % 60
    return (f"{d} d " if d else "") + (f"{h}:{m:02}:{sec:02}" if h or d else f"{m}:{sec:02}")


def _fmt_bench(data):
    now = data.get("now") or 0
    out = []
    for i, b in enumerate(data.get("boards") or [], 1):
        st = b.get("stats")
        if not st:
            out.append(f"{i}. {b['name']} - no board")
            continue
        state = "connected" if b["connected"] else "reconnecting" if b["reconnecting"] else "disconnected"
        up = ""
        if b["connected"]:
            up = f", up {_dur(now - (st['last_boot'] or st['since']))} " + ("since the last boot" if st["last_boot"] else "since connected")
        out.append(f"{i}. {b['name']} ({b['port']}) - {state}{up}")
        reasons = ", ".join(f"{k} x{n}" for k, n in sorted(st["reasons"].items(), key=lambda kv: -kv[1]))
        out.append(f"   boots {st['boots']}" + (f" ({reasons})" if reasons else "")
                   + f", crashes {st['crashes']}, brownouts {st['brownouts']}, reconnects {st['reconnects']},"
                   + f" lines {st['lines']}, counting for {_dur(now - st['since'])}")
        if st.get("last_line"):
            ago = now - st["last_line"]["t"]
            out.append(f"   last line ({_dur(ago) + ' ago' if ago >= 2000 else 'just now'}): {st['last_line']['text']}")
    return "\n".join(out) or "No consoles."


def _fmt_crash(r):
    out = [f"{r.get('time')} - {r.get('reason') or 'crash'}" + (f", fault {r['fault_addr']}" if r.get("fault_addr") else "")]
    if r.get("elf_match") is False:
        out.append("WARNING: the loaded .elf does not match the crashed firmware")
    if not r.get("elf"):
        out.append("(no .elf loaded: addresses only)")
    for f in r.get("frames") or []:
        where = f" at {f['file']}:{f['line']}" if f.get("file") else ""
        out.append(f"  {f['kind']:>4} {f['addr']}  {f.get('func') or '??'}{where}")
    return "\n".join(out)


# ──────────────────────────────────────────────
# Command line
# ──────────────────────────────────────────────

def attach(j, ref):
    """Interactive: print the console's output live, send what you type."""
    c = j.console(ref)
    j._port_of(c)
    print(f"-- {c['name']} ({c['port']} @ {c['baud']}): type commands, Ctrl+C to quit --")
    last = j.last_seq(c)
    for r in j.lines(ref, n=20)[1]:
        print(r["text"])
    stop = threading.Event()

    def pump():
        nonlocal last
        while not stop.is_set():
            try:
                for r in j.get(f"/api/ports/{j._port_of(c)}/buffer", since=last):
                    last = r["seq"]
                    print(ANSI_RE.sub("", r.get("line", "")), flush=True)
            except JannError as e:
                print(f"!! {e}", flush=True)
                time.sleep(2)
            stop.wait(0.15)

    threading.Thread(target=pump, daemon=True).start()
    try:
        for line in sys.stdin:
            j.post(f"/api/ports/{j._port_of(c)}/send", cmd=line.rstrip("\r\n"), origin="cli")
    except KeyboardInterrupt:
        pass
    finally:
        stop.set()


def main(argv=None):
    for stream in (sys.stdout, sys.stderr):      # board output may hold any character
        try:
            stream.reconfigure(errors="replace")
        except Exception:
            pass
    ap = argparse.ArgumentParser(prog="jann", description="Control JANN Terminal from the command line.")
    ap.add_argument("--url", help="app address (default: $JANN_URL or http://127.0.0.1:8081)")
    ap.add_argument("--pin", help="the app's PIN, if it has one and runs on another machine (default: $JANN_PIN)")
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("consoles", help="list consoles")
    sub.add_parser("ports", help="list serial ports")
    p = sub.add_parser("read", help="print a console's recent output"); p.add_argument("console"); p.add_argument("-n", type=int, default=50); p.add_argument("--grep")
    p = sub.add_parser("send", help="send a command and print the reply"); p.add_argument("console"); p.add_argument("command")
    p.add_argument("--wait", type=float, default=1.0); p.add_argument("--until"); p.add_argument("--eol", choices=["crlf", "lf", "cr", "none"])
    p = sub.add_parser("wait", help="wait for a line matching a regex"); p.add_argument("console"); p.add_argument("pattern"); p.add_argument("--timeout", type=float, default=10)
    p = sub.add_parser("attach", help="interactive terminal on a console"); p.add_argument("console")
    p = sub.add_parser("connect", help="connect a port to a console"); p.add_argument("console"); p.add_argument("port"); p.add_argument("--baud", type=int)
    p = sub.add_parser("disconnect", help="disconnect a console's board"); p.add_argument("console")
    p = sub.add_parser("reset", help="reboot a board"); p.add_argument("console"); p.add_argument("--boot", action="store_true", help="into the bootloader")
    p = sub.add_parser("speed", help="find the baud a connected board talks at"); p.add_argument("console")
    p = sub.add_parser("crashes", help="decoded crash reports"); p.add_argument("console"); p.add_argument("-n", type=int, default=1)
    sub.add_parser("bench", help="every board: uptime, boots by reason, crashes, last line")
    p = sub.add_parser("seq", help="command sequences: list, run NAME, stop"); p.add_argument("console")
    p.add_argument("action", nargs="?", default="list", choices=["list", "run", "stop"]); p.add_argument("name", nargs="?")
    p = sub.add_parser("flash", help="flash firmware: one .bin, or slot=path pairs for a full flash")
    p.add_argument("console"); p.add_argument("files", nargs="+", help="app.bin  |  bootloader=b.bin partitions=p.bin app=a.bin …")
    p.add_argument("--addr"); p.add_argument("--baud", type=int, default=921600)
    p = sub.add_parser("log", help="start / stop the session log"); p.add_argument("console"); p.add_argument("action", choices=["start", "stop"]); p.add_argument("--path")
    p = sub.add_parser("clear", help="clear a console"); p.add_argument("console")
    p = sub.add_parser("broadcast", help="send to every connected console"); p.add_argument("command")
    a = ap.parse_args(argv)

    j = Jann(a.url, pin=a.pin)
    try:
        if a.cmd == "consoles":
            for c in j.consoles():
                print(_fmt_console(c))
        elif a.cmd == "ports":
            for pt in j.ports():
                print(f"{pt['device']:12} {pt['description']}" + ("  (in use)" if pt.get("connected") else ""))
        elif a.cmd == "read":
            for r in j.lines(a.console, a.n, pattern=a.grep)[1]:
                print(f"{r['ts']} {r['text']}")
        elif a.cmd == "send":
            _, got, hit = j.send(a.console, a.command, wait=a.wait, until=a.until, line_ending=a.eol)
            print("\n".join(got))
            if a.until and not hit:
                return 1
        elif a.cmd == "wait":
            c = j.console(a.console)
            got, hit = j.collect(c, j.last_seq(c), a.timeout, a.pattern)
            print("\n".join(got))
            return 0 if hit else 1
        elif a.cmd == "attach":
            attach(j, a.console)
        elif a.cmd == "connect":
            print(_fmt_console(j.connect(a.console, a.port, a.baud)))
        elif a.cmd == "disconnect":
            j.disconnect(a.console)
        elif a.cmd == "reset":
            j.reset(a.console, "boot" if a.boot else "run")
        elif a.cmd == "speed":
            c, d = j.find_speed(a.console)
            print(f"{d['baud']} baud" if d.get("ok") else f"not found: {d.get('msg')} (stays at {d.get('baud')})")
            if not d.get("ok"):
                return 1
        elif a.cmd == "crashes":
            _, rs = j.crashes(a.console)
            print("\n\n".join(_fmt_crash(r) for r in rs[-a.n:]) or "no crash reports")
        elif a.cmd == "bench":
            print(_fmt_bench(j.bench()))
        elif a.cmd == "seq":
            if a.action == "run":
                if not a.name:
                    raise JannError("give the sequence's name")
                j.seq_run(a.console, a.name)
            elif a.action == "stop":
                j.seq_stop(a.console)
            else:
                print(_fmt_sequences(j.console(a.console)))
        elif a.cmd == "flash":
            if len(a.files) == 1 and "=" not in a.files[0]:
                _, ok, _ = j.flash(a.console, {"file": a.files[0]}, "single", a.addr, a.baud, progress=lambda l: print(l, end=""))
            else:
                files = dict(f.split("=", 1) for f in a.files)
                _, ok, _ = j.flash(a.console, files, "full", None, a.baud, progress=lambda l: print(l, end=""))
            return 0 if ok else 1
        elif a.cmd == "log":
            _, path = (j.log_start(a.console, a.path) if a.action == "start" else j.log_stop(a.console))
            print(path)
        elif a.cmd == "clear":
            j.clear(a.console)
        elif a.cmd == "broadcast":
            for c in j.consoles():
                if c["connected"]:
                    j.post(f"/api/ports/{j._port_of(c)}/send", cmd=a.command, origin="cli")
    except JannError as e:
        print(f"error: {e}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main() or 0)
