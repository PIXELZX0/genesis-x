"""Runs an agent's script on its computer (see script.rs).

The control plane writes this file, `script.py` and the toolkits into a folder and starts
`run.py`. A tool call appends a line to `requests`; the control plane reads the lines with
`run.py poll <offset>`, runs the calls and writes each result to `reply-<id>`.

Standard library only, Python 3.7 or later.
"""
import builtins
import fcntl
import itertools
import json
import linecache
import os
import sys
import time
import traceback

HERE = os.path.dirname(os.path.abspath(__file__))
REQUESTS = os.path.join(HERE, "requests")
# Touched whenever the control plane polls: without it nobody answers tool calls.
ALIVE = os.path.join(HERE, "alive")
MAX_REQUEST = 4_000_000
PAGE = 24_000
POLL_SECONDS = 20
GONE_SECONDS = 90


class ToolError(Exception):
    """A tool call failed or was refused; the message says why."""


class Output(str):
    """What a tool returned: its text, with any pictures as {media_type, data (base64)}."""

    images = ()

    def json(self):
        return json.loads(self)


def load(path):
    """The JSON in a file, or None while it is not there or not written to its end."""
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    except (FileNotFoundError, ValueError):
        return None


def reply_to(rid):
    path = os.path.join(HERE, "reply-" + rid)
    delay = 0.002
    while True:
        reply = load(path)
        if reply is not None:
            break
        if time.time() - os.stat(ALIVE).st_mtime > GONE_SECONDS:
            print("the run that started this script is gone", file=sys.stderr, flush=True)
            os._exit(1)
        time.sleep(delay)
        delay = min(delay * 1.5, 0.02)
    files = [path]
    if "parts" in reply:
        # Too large for one message: the pieces were written before the reply.
        files += ["%s.%d" % (path, i) for i in range(reply["parts"])]
        text = ""
        for piece in files[1:]:
            with open(piece, encoding="utf-8", newline="") as f:
                text += f.read()
        reply = json.loads(text)
    for f in files:
        os.unlink(f)
    return reply


IDS = itertools.count(1)


def call(name, args):
    rid = "%d-%d" % (os.getpid(), next(IDS))
    line = (json.dumps({"id": rid, "tool": name, "input": args}, allow_nan=False) + "\n").encode()
    if len(line) > MAX_REQUEST:
        raise ToolError("the arguments are too large (%d bytes)" % len(line))
    with open(REQUESTS, "ab", 0) as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        rest = memoryview(line)
        while rest:
            rest = rest[f.write(rest):]
    reply = reply_to(rid)
    if reply["is_error"]:
        raise ToolError(reply["text"])
    out = Output(reply["text"])
    out.images = reply["images"]
    return out


class Tools:
    """`tools.grep(pattern="TODO")` calls the agent's tool of that name."""

    def __getattr__(self, name):
        if name.startswith("_"):
            raise AttributeError(name)

        def tool(*args, **kwargs):
            if args:
                raise TypeError("pass the arguments of %s by name" % name)
            return call(name, kwargs)

        return tool


def parallel(fn, items, workers=8):
    """fn of every item, several at a time, in the order of the items."""
    from concurrent.futures import ThreadPoolExecutor

    with ThreadPoolExecutor(workers) as pool:
        return list(pool.map(fn, items))


def poll(offset):
    """Print the requests after `offset` (up to a page), waiting a while for one, as long
    as the script's folder is there."""
    end = time.time() + POLL_SECONDS
    page = b""
    os.utime(ALIVE)
    while not page and time.time() < end and os.path.exists(ALIVE):
        try:
            with open(REQUESTS, "rb") as f:
                f.seek(offset)
                page = f.read(PAGE)
        except FileNotFoundError:
            pass
        if not page:
            time.sleep(0.01)
    # The mark keeps the output from ever being empty.
    sys.stdout.write(">" + page.decode("ascii"))


def main():
    # Toolkits come after the standard library, as `from toolkits import name`.
    sys.path[0:1] = []
    sys.path.append(os.path.join(HERE, "kits"))
    sys.argv = ["script.py"]
    builtins.tools = Tools()
    builtins.parallel = parallel
    builtins.ToolError = ToolError
    with open(os.path.join(HERE, "script.py"), encoding="utf-8") as f:
        source = f.read()
    # Tracebacks show the script's lines under a short name.
    linecache.cache["script.py"] = (len(source), None, source.splitlines(True), "script.py")
    try:
        exec(compile(source, "script.py", "exec"), {"__name__": "__main__", "__builtins__": builtins})
    except Exception as e:
        sys.stdout.flush()
        report = traceback.TracebackException(type(e), e, e.__traceback__)
        own = [f for f in report.stack if f.filename != __file__]
        report.stack = traceback.StackSummary.from_list(own)
        print("".join(report.format()), end="", file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    if sys.argv[1:2] == ["poll"]:
        poll(int(sys.argv[2]))
    else:
        main()
