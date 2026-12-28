"""A disposable native mesh for Playwright. No connection to the user's core or preview."""
import argparse
import json
import os
from pathlib import Path
import secrets
import shutil
import signal
import subprocess
import sys
import tempfile
import time

repo = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser()
parser.add_argument("--port", type=int, default=37440)
parser.add_argument("--auth", action="store_true")
parser.add_argument("--invite", action="store_true")
parser.add_argument("--unnamed", action="store_true")
parser.add_argument("--disabled", action="store_true")
parser.add_argument("--native", nargs=2, metavar=("GREP", "SHARD"), help="Run a native CI shard, then stop the lab")
args = parser.parse_args()
url = f"https://localhost:{args.port}"
binary = repo / "target" / "release" / ("herdrd.exe" if os.name == "nt" else "herdrd")
image = os.environ.get("HERDRD_MESH_IMAGE")
if not image and not binary.is_file():
    sys.exit("Build the locked release binary first")
root = Path(tempfile.mkdtemp(prefix="hd-", dir=repo / "target"))
clock = root / "clock"
clock.write_text("+0")
mode = ""
stop = False
owner = os.getppid()
tests = None
children = {}
homes = {}
slot = repo / "target" / f"browser-{args.port}.json"


def certificates():
    def openssl(*arguments):
        subprocess.run(["openssl", *arguments], cwd=root, check=True, capture_output=True)
    openssl("req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes",
            "-keyout", "ca.key", "-out", "ca.crt", "-days", "2", "-subj", "/CN=herdrd browser proof")
    openssl("req", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes",
            "-keyout", "server.key", "-out", "server.csr", "-subj", "/CN=localhost")
    (root / "ext").write_text("subjectAltName=DNS:localhost,DNS:server,DNS:backup,IP:127.0.0.1\nextendedKeyUsage=serverAuth\n")
    openssl("x509", "-req", "-in", "server.csr", "-CA", "ca.crt", "-CAkey", "ca.key", "-CAcreateserial",
            "-out", "server.crt", "-days", "2", "-extfile", "ext")
    (root / "ca.key").unlink()
    (root / "secret").write_text(secrets.token_hex(32))


def prepare(name):
    home = root / name
    home.mkdir(mode=0o700, exist_ok=True)
    env = {k: os.environ[k] for k in ("SystemRoot", "WINDIR", "USERNAME", "PATH", "SHELL", "LANG", "TEMP", "TMP", "COMSPEC", "PATHEXT") if k in os.environ}
    env.update(HOME=str(home), USERPROFILE=str(home), APPDATA=str(home), LOCALAPPDATA=str(home),
               TOKIO_WORKER_THREADS="2", RAYON_NUM_THREADS="1",
               XDG_STATE_HOME=str(home / "state"), XDG_RUNTIME_DIR=str(home / "run"),
               XDG_CONFIG_HOME=str(home / "config"), HC_SESSION=root.name[-4:]+name[0],
               PATH=str(binary.parent) + os.pathsep + os.environ["PATH"])
    (home / "run").mkdir(mode=0o700, exist_ok=True)
    folder = home / "config" / "herdrd"
    folder.mkdir(parents=True, exist_ok=True)
    if os.name=="nt":
        core = folder.parent / "herdr-core"
        core.mkdir(exist_ok=True)
        (core / "config.toml").write_text('shell = ["cmd.exe", "/d"]\n')
    cfg = {"ca_cert": str(root / "ca.crt")}
    if name == "hub":
        cfg["server"] = {"bind": f"127.0.0.1:{args.port}", "public_url": url,
                         "secret_file": str(root / "secret"), "tls_cert": str(root / "server.crt"),
                         "tls_key": str(root / "server.key"), "enrollment": "invite" if args.invite else "shared"}
        if not args.disabled:
            user = "other" if mode == "other" else "tester"
            cfg["dashboard"] = {"auth": {"username": user, "password": password} if args.auth else False}
        if mode == "policy":
            cfg["server"]["policy"] = {"allow": [{"from":"hub", "to":"delta"}, {"from":"echo","to":"hub"}]}
    else:
        cfg["peer"] = {"url": url, "secret_file": str(root / "secret")}
    (folder / "config.yaml").write_text(json.dumps(cfg))
    homes[name] = (env, home)


def launch(name, alias=None):
    env, home = homes[name]
    if sys.platform=="linux" and name=="bravo":
        # Remove only this peer's hc executable for the independent line-loss drill.
        tools = home / "bin"
        tools.mkdir(exist_ok=True)
        if not (tools / "hc").exists():
            (tools / "hc").symlink_to(shutil.which("hc"))
        env = dict(env, PATH=str(tools) + os.pathsep + str(binary.parent))
    if name == "hub" and mode == "expiry":
        env = dict(env, LD_PRELOAD=os.environ["HERDRD_TEST_CLOCK"], FAKETIME_DONT_FAKE_MONOTONIC="1", FAKETIME_NO_CACHE="1",
                   FAKETIME_TIMESTAMP_FILE=str(clock))
    command = ["server"] if name == "hub" else ["connect"]
    if name != "hub" or not args.unnamed:
        command.extend(["--name", alias or name])
    if name != "hub" and args.invite:
        command.extend(["--invite-file", str(home / "token")])
    with (home / "daemon.log").open("ab") as log:
        children[name] = subprocess.Popen([str(binary), *command], cwd=home, env=env,
                                          stdout=log, stderr=log, stdin=subprocess.DEVNULL)


def finish(processes):
    deadline = time.monotonic() + 12
    for child in processes:
        try:
            child.wait(timeout=max(0, deadline - time.monotonic()))
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()


def terminate(name):
    child = children.pop(name, None)
    if child and child.poll() is None:
        child.terminate()
        finish([child])


def end(*_):
    global stop
    stop = True


def line_loss(off):
    binary = homes["bravo"][1] / "bin" / "hc"
    if not off:
        binary.symlink_to(shutil.which("hc"))
        return
    binary.unlink()
    signal_core("bravo", b"connect", signal.SIGTERM)


def signal_core(name, command, sig):
    parent = children[name].pid
    for path in Path(f"/proc/{parent}/task").glob("*/children"):
        for pid in path.read_text().split():
            try:
                proc = Path("/proc") / pid
                argv = (proc / "cmdline").read_bytes().split(b"\0")
                if os.path.basename(argv[0]) == b"hc" and argv[1:2] == [command] and (proc / "stat").read_text().split()[3] == str(parent):
                    if sig == signal.SIGKILL and (proc / "stat").read_text().split()[2] != "T":
                        continue
                    os.kill(int(pid), sig)
                    if command == b"attach" and sig == signal.SIGSTOP:
                        (root / "viewer.pid").write_text(pid)
            except (ProcessLookupError, FileNotFoundError):
                pass


def configure(value):
    global mode
    terminate("hub")
    mode = value
    args.unnamed = mode == "unnamed"
    args.disabled = mode == "disabled"
    args.auth = mode in ("auth", "expiry", "other")
    args.invite = mode in ("invite", "policy")
    clock.write_text("+0")
    prepare("hub")
    launch("hub")


signal.signal(signal.SIGTERM, end)
signal.signal(signal.SIGINT, end)
password = secrets.token_hex(18)
try:
    certificates()
    if image:
        import mesh
        mesh.start(root, image, args.port, password)
    for member in (() if image else ("hub", "alpha", "bravo", "charlie")):
        prepare(member)
        if not args.unnamed and not args.disabled and not args.invite:
            env, home = homes[member]
            subprocess.run(["hc","server","start"],env=env,cwd=home,timeout=15,capture_output=True,check=True)
    for member in homes:
        if member == "hub" or not args.invite:
            launch(member)
    with slot.open("x") as f:
        slot.chmod(0o600)
        json.dump({"root": str(root), "url": url, "password": password}, f)
    print("Isolated lab", url, root.name, flush=True)
    if args.native:
        # On Windows a Playwright-managed web server can be killed without running finally.
        grep, shard = args.native
        tests = subprocess.Popen(["node", "node_modules/playwright/cli.js", "test", "--grep", grep,
                                  "--fully-parallel", "--shard", shard],
                                 cwd=repo / "e2e", env=dict(os.environ, HERDRD_LAB_URL=url))
    while not stop and os.getppid() == owner:
        time.sleep(0.1)
        if tests and tests.poll() is not None:
            sys.exit(tests.returncode)
        control = root / "control.json"
        if control.exists():
            operation, name, *alias = json.loads(control.read_text())
            if operation == "mode":
                configure(name)
            elif operation == "clock":
                pending = clock.with_suffix(".tmp")
                pending.write_text(name)
                pending.replace(clock)
            elif operation == "line":
                line_loss(name=="off")
            elif operation == "bridge":
                signal_core(name, b"connect", {"hold": signal.SIGSTOP, "release": signal.SIGCONT, "drop": signal.SIGKILL}[alias[0]])
            elif operation == "stall":
                (root / "hub.pid").write_text(str(children["hub"].pid))
                os.kill(children["bravo"].pid, signal.SIGSTOP if name == "on" else signal.SIGCONT)
            elif operation == "viewer":
                signal_core("hub", b"attach", signal.SIGSTOP if name == "stop" else signal.SIGCONT)
            elif operation == "enroll" and name in ("delta","echo","foxtrot","golf"):
                prepare(name)
                launch(name, *alias)
            elif name not in homes:
                raise ValueError("Unknown lab member")
            if operation in ("stop", "restart"):
                terminate(name)
            if operation in ("start", "restart") and name not in children:
                launch(name, *alias)
            control.unlink()
        if (root / "stop").exists():
            break
finally:
    if tests and tests.poll() is None:
        tests.terminate()
        tests.wait()
    if image and (root / "compose.yaml").exists():
        mesh.compose(root, "down", "-v", "--timeout", "5")
    for child in children.values():
        if child.poll() is None:
            child.terminate()
    # Playwright gives the whole lab 30 s, not each member.
    finish(children.values())
    stopping = []
    for env, home in homes.values():
        try:
            stopping.append(subprocess.Popen(["hc", "server", "stop"], env=env, cwd=home, stdout=subprocess.DEVNULL))
        except OSError:
            print("Core cleanup failed:", home.name, file=sys.stderr)
    finish(stopping)
    if slot.exists() and json.loads(slot.read_text())["root"] == str(root):
        slot.unlink()
    shutil.rmtree(root, ignore_errors=True)
