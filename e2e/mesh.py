"""The network drills run only in disposable container network namespaces."""
import json
import subprocess


def compose(root, *args):
    subprocess.run(["docker", "compose", *args], cwd=root, check=True, timeout=85, capture_output=True)


def start(root, image, port, password):
    services = {}
    relays = ["https://server:8443", "https://backup:8443"]
    config = "/home/member/.config/herdrd/config.yaml"
    for name in ("server", "backup", "alpha", "bravo", "charlie"):
        mounts = [f"./{name}.yaml:{config}:ro", "./ca.crt:/lab/ca.crt:ro"]
        service = services[name] = dict(image=image, pull_policy="never", hostname=name, init=True,
                                         volumes=mounts, environment={"TOKIO_WORKER_THREADS":"2"})
        settings = dict(relays=relays, ca_cert="/lab/ca.crt")
        if name in ("server", "backup"):
            settings["dashboard"] = {"auth": dict(username="tester", password=password)}
            settings["server"] = dict(bind="0.0.0.0:8443", public_url=f"https://{name}:8443",
                                      tls_cert="/lab/server.crt", tls_key="/lab/server.key",
                                      enrollment="invite", secret_file="/lab/secret", cluster_dir="/var/lib/herdrd")
            service["ports"] = [f"127.0.0.1:{port + (name=='backup')}:8443"]
            service["networks"] = ["default", "browser"]
            service["command"] = ["server", "--name", "hub"]
            mounts += [f"./{p}:/lab/{p}:ro" for p in ["server.crt", "server.key", "secret"]]
            mounts.append("grants:/var/lib/herdrd")
        else:
            settings["peer"] = {"url":relays[0]}
            service["cap_add"] = ["NET_ADMIN"]
            service["entrypoint"] = ["sh", "-ec"]
            service["command"] = [
                f"until test -e ready; do sleep .2; done; exec herdrd connect --name {name} --invite-file invite"
            ]
        (root / f"{name}.yaml").write_text(json.dumps(settings))
    # Only files mounted into this non-root lab. The host directory stays private.
    for file in root.glob("*"):
        file.chmod(0o644)
    (root / "compose.yaml").write_text(json.dumps(dict(
        name=root.name, services=services, volumes={"grants":{}}, networks={"default":{"internal":True},"browser":{}}
    )))
    compose(root, "up", "-d", "server", "alpha", "bravo", "charlie")
