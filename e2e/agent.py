"""A terminal with real hc status reports and a countable first turn."""
from pathlib import Path
import signal
import subprocess
import sys


def report(state, suffix=""):
    print(f"\033]7501;state={state}{suffix}\033\\", flush=True)


def interrupted(*_):
    print("Turn stopped", flush=True)
    report("idle")


signal.signal(signal.SIGINT, interrupted)
report("idle")
for line in sys.stdin:
    if not line.strip():
        continue
    with Path("agent-input").open("a") as record:
        record.write(line)
    if "block" in line:
        print("Which artifact?", flush=True)
        report("blocked", ":kind=question")
    elif "work" in line:
        subprocess.run(["hc","run","--bg","--name","review-helper","--no-notify","--",
                        "sh","-c",r"printf '\033]7501;state=idle\033\\'; read answer"],
                       check=True, stdout=subprocess.DEVNULL)
        report("working", ":progress=50")
    elif "fail" in line:
        report("error")
    else:
        print("Task received", flush=True)
        report("done")
