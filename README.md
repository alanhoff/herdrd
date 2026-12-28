# herdrd

Join a trusted group of machines once, then use ordinary `hc` commands.
herdrd discovers peers, registers them with herdr-core and transports the
core's byte stream without interpreting it. The optional dashboard can
ask `hc` to run commands on a selected machine.

**Trust every permitted caller with the destination account.** A caller can
execute commands, change files and control terminals as the user running
`hc`, including that account's onward access and local herdrd commands.
Use an unnamed server to keep the administrative account off the mesh.
See [herdr-core security](https://github.com/herdrdev/herdr-core/blob/v0.1.23/docs/security.md).

## Downloads

[Download the latest release](https://github.com/alanhoff/herdrd/releases/latest)
for Linux (x64 or ARM64), macOS (Apple silicon) or Windows (x64). On Linux,
choose `gnu` for glibc or `musl` for a static binary. Each archive contains
`herdrd` or `herdrd.exe`. Peers also need [herdr-core 0.1.23](https://releases.herdr.dev/core/0.1.23/manifest.json).

The [build workflow](.github/workflows/release.yml) builds all six targets
on pull requests and pushes to `main`. To release, bump `[package].version`
in `Cargo.toml` on `main`. Once all six builds succeed, GitHub Actions tags
that commit and publishes the archives and `SHA256SUMS`. No manual tag is needed.

## Run on Linux

Source builds use Rust 1.100.0 with the `wasm32-unknown-unknown` target
(see [rust-toolchain.toml](rust-toolchain.toml)), `clang`, `llvm-ar` and
[Native Shell 0.11.1](https://nsh.dev/docs/installation/) with its web runtime.
Cargo packages the dashboard into the binary. Release users do not need Native Shell.
Install [herdr-core 0.1.23](https://releases.herdr.dev/core/0.1.23/manifest.json)
on each peer, including a named server. The Dockerfile pins both supported
Linux archive digests. For a local install, use an empty install directory or
an account without an existing core installation:

```sh
cargo install wasm-bindgen-cli --version 0.2.130 --locked
cargo build --release --locked
(
  set -eu
  target="linux-$(uname -m)"
  manifest=$(curl -fsS https://releases.herdr.dev/core/0.1.23/manifest.json)
  release=$(printf '%s' "$manifest" | jq -e --arg t "$target" '.targets[$t]')
  curl -fsS "$(echo "$release" | jq -r .url)" -o target/core.tar.gz
  echo "$(echo "$release" | jq -r .sha256)  target/core.tar.gz" | sha256sum -c -
  tar xzf target/core.tar.gz -C target herdr-core
  sudo install -m 755 target/herdr-core target/release/herdrd /usr/local/bin/
  sudo ln -s herdr-core /usr/local/bin/hc
)
```

Keep all three binaries on the **core's** noninteractive PATH. Run the daemon
and `hc` as the same user with the same home, state directory and `HC_SESSION`.
Copy [config.example.yaml](config.example.yaml) to
`$XDG_CONFIG_HOME/herdrd/config.yaml` (default `~/.config/herdrd/config.yaml`).
Set the server's reachable HTTPS origin, certificate chain and key. Set
`ca_cert` on all machines for a private CA; omit it for public roots. Use
the same high-entropy secret file contents on each host in **shared mode**,
e.g. one value generated with `openssl rand -hex 32`. This gives all machines
full access to each other. Keep files private. CLI values override YAML.

```sh
herdrd server --bind 0.0.0.0:8443               # discovery and relay only
herdrd server --bind 0.0.0.0:8443 --name hub    # alternative: also a peer
herdrd connect --url https://server:8443 --name alpha
# Repeat connect on the other machines with their own names.
hc machine ls
hc exec --on bravo cat /etc/hostname
hc exec --on charlie hc ls --json
```

In 0.1.23, `hc ls` shows a combined view and has no `--on` flag. The last
command runs it from Charlie's perspective.

Use `peer.secret_file` instead of `--secret` to keep the token out of process
listings. Only an explicit server `--name` starts a peer. Keep the private
identity, socket and ownership records in `$XDG_STATE_HOME/herdrd`
(default `~/.local/state/herdrd`) local to that installation. Do not clone
them. Do not manually replace or remove a managed name while herdrd is
dispatching work or updating the registry. Those hc operations take a name,
not a conditional target.

## Dashboard

The dashboard is off by default. To enable it on a server, add this
top-level section to `config.yaml` and replace the example credentials:

```yaml
dashboard:
  auth: {username: "admin", password: "replace-with-a-long-random-password"}
```

Open `/dashboard` on the server's HTTPS origin, for example
<https://localhost:3000/dashboard>. It uses `server.bind` and the server's TLS
certificate. There is no extra port. The `connect` role does not serve it.

**Machines** lets you search by name or endpoint ID, filter by status and
inspect heartbeats. A named server (`server --name hub`) can also ping
online peers allowed by policy. **Health** shows the server role, relay
connections, UDP address discovery and any reported issues.

Open the dashboard at the configured `server.public_url` origin. On an active
named hub, choose **Open machine** to check the core, inspect resource use or
open **Programs** and **Files**. Install this build of herdrd on the core's
PATH on each machine for file and resource operations.

- **Programs** runs an executable with a JSON argument list, or a shell
  command when explicitly selected. **Quick execution** captures output
  without a terminal. If a reply is lost, use **Check outcomes** before
  deciding whether to run anything again.
- **Attach** takes control. **Observe** watches without typing or resizing.
  After a reconnect, inspect the screen before choosing **Take control**.
  **Detach** (Ctrl+Shift+Space) leaves the program running.
- **Files** previews, edits, uploads, downloads and copies between machines.
  Select a file or folder to rename it. Select one or more to download a
  ZIP, copy to another machine or permanently delete them. Deleting a folder
  includes its contents. ZIP preparation uses temporary space on the source.
  Keep Files open while queuing a folder copy. Each file transfers separately.
  Reselect the original file when asked to resume an upload. Download staging
  uses private browser storage. Inactive transfers expire after seven days;
  cleanup needs access to the original machine. Terminal drops show a
  temporary path without typing it.
- **Agents** uses templates on the selected machine. **Activity** follows
  events while the page is open. Use **Workflows** to save non-secret
  presets and notes or review a run on multiple machines.

On the active server with [invitation mode](#individual-devices-and-access-rules)
enabled, choose **Invite machine**, enter its name and copy the one-use
command. Run it on a machine with herdrd installed that trusts the server's
TLS certificate. Keep the command private: the token can appear in shell
history and process listings. To permanently revoke an endpoint, open its
details and confirm **Revoke access**.

Keep the config file private. Usernames cannot contain `:`. Signing out,
restarting the server or reaching the eight-hour limit ends a session.
**`dashboard: {auth: false}` grants full access to anyone who can reach the
server**, including executing commands, reading and writing files, issuing
invites and revoking machines as the service account. Use it only
behind separate access controls. Omit `dashboard` to remove its routes.
Restart foreground commands after editing.

## Always-on service

Install the binary in a permanent location. Use that same executable for
setup, inspection and removal. Stop any foreground herdrd using
the same identity, then run these as the **hc user**, not root:

```sh
herdrd daemon setup          # register, enable at boot and start
herdrd daemon check          # service, config, active role and mesh
herdrd daemon check --json   # one object, same exit code
```

Setup does not create, copy or edit YAML. It can succeed before a config
exists: the service waits for one. Edit the account's `config.yaml`:

| Platform | Default file | Startup and logs |
|---|---|---|
| Linux | `~/.config/herdrd/config.yaml` | systemd user unit with lingering. Use `journalctl --user -u herdrd`. If denied, ask the administrator to enable lingering for this user. |
| macOS | `~/.config/herdrd/config.yaml` | System LaunchDaemon `dev.herdr.herdrd.<uid>`. Setup and removal use sudo for system operations. In Console, filter by subsystem `dev.herdr.herdrd`. |
| Windows | `%APPDATA%\herdrd\config.yaml` | Automatic Windows service. Use a non-administrator hc account with **Log on as a service**. Approve UAC for registration and enter the hc account password in the Windows dialog. Check Event Viewer → Application → herdrd. |

`XDG_CONFIG_HOME` overrides the config root on all platforms. Windows state
defaults to `%LOCALAPPDATA%\herdrd`. Keep the same `XDG_STATE_HOME`, `HC_SESSION`
and PATH for setup and hc. Use absolute paths to credentials and certificates.
Boot startup requires access to account storage, including FileVault unlock.

Choose one role explicitly. For a peer in shared mode:

```yaml
daemon: {mode: connect, name: alpha}
peer:
  url: https://server:8443
  secret_file: /home/alan/.config/herdrd/mesh
```

For invitation enrollment use `peer.invite_file` **instead of** `peer.secret_file`.
Remove the invitation file after enrollment. For a server, add
`daemon: {mode: server}` to [config.example.yaml](config.example.yaml).
Only `daemon: {mode: server, name: hub}` also runs a peer. Foreground commands
still select their own roles and names.

The service samples the default path every second. Two identical reads of
changed, valid YAML trigger a graceful restart. This can interrupt calls.
An invalid edit, including deleting `daemon`, leaves the previous role and
access rules live. Correct the error or use `daemon remove` to stop access.
Restoring the active bytes does not restart the service. A missing credential
can be restored without saving the YAML again. To apply a change to a
referenced file alone, also change the YAML contents. After a crash or reboot
only the on-disk configuration is available.

Check exits zero only for a boot-enabled, running service using the current
valid config with a healthy mesh. In JSON, use `ready`, `using_previous` and
`issues`. To stop and unregister only this account's service, run
`herdrd daemon remove`. Setup and removal are repeatable. Removal keeps the binary, config,
identity, grants, enrollment, hc sessions, registrations and Linux lingering.

## Individual devices and access rules

For **invitation mode**, see [config.invite.yaml](config.invite.yaml). Set
`server.enrollment: invite` and keep the server secret **only on servers**.
Peers need just `peer.url`, `relays` and the CA setting. For one server omit
`cluster_dir` and `relays` everywhere. Start the server as above. In a second
shell under the same account:

```sh
umask 077
herdrd invite --name alpha --expires 10m > alpha.invite
# Transfer the file privately to alpha. On alpha:
herdrd connect --name alpha --invite-file alpha.invite
# On the active server:
herdrd members --json
herdrd revoke charlie     # enrolled name or full EndpointId
```

Each invitation works once. Durations take `s`, `m`, `h` or `d`. Prefer
`--invite-file` over `--invite` to keep the code out of process listings.
After enrollment remove the file; restart with `herdrd connect --name alpha`.
The credential is bound to the installation key, name and set of trusted
origins. Keep them stable. The server reserves names while devices are
offline. Revoking a device permanently denies that ID; a replacement
needs a new key and invitation.

Without `server.policy` all members can call each other. Enabling a policy
requires name-bound invitations, including for codes already issued.
Only listed `from` → `to` rules allow calls. Use
machine names or quoted `"@group"` selectors. The example allows alpha → bravo
but not bravo → alpha. Both ends enforce the direction, including on direct
connections and ping. Rules restrict tunnels, not commands or roster visibility.

## Connectivity and diagnostics

Serve HTTPS and the relay on TCP and Iroh address discovery (QAD) on UDP at
the same port. QAD can learn the public address behind NAT. If a direct
path fails, Iroh can use the private relay.

```sh
herdrd status             # control, heartbeat, relay, QAD, live paths and RTT
herdrd status --json
herdrd ping bravo         # authenticated echo, no hc command
herdrd doctor --json      # nonzero if degraded, including registry collisions
```

For failover, list both HTTPS origins in `relays` on all hosts. Give each
server its own `public_url`, matching TLS certificate and local identity.
Use the same secret, enrollment mode, policy and optional hub name. Mount
one server-only directory at `server.cluster_dir` with cross-host exclusive
file locks and atomic rename. Keep clocks synchronized. Both relays run;
only the lock holder publishes discovery, handles grants or acts as a hub.
On process failure the standby loads the ledger and accepts fresh joins.
Storage failure or a network partition with the lock still held does not
trigger promotion.

A lost heartbeat expires after 30 seconds. During a control outage a running
peer retains its last authenticated roster in memory. Direct connections can
redial; relay-only connections need a working relay. An explicit revocation
ends active tunnels, but isolated peers can have stale permissions until they
reconnect. Fresh membership replaces access immediately. A broken command is
never replayed and may already have run on the destination.

## Dashboard E2E

For `requirement.browser_e2e`, build the locked release, then use Node,
Python 3, OpenSSL and the pinned hc. On Linux install `libnss3-tools` for the
disposable trust store and `libfaketime` for the session-expiry cases.

```sh
npm --prefix e2e ci
e2e/node_modules/.bin/playwright install --no-shell chromium
npm --prefix e2e test                         # smoke cases only
npm --prefix e2e test -- --grep 'peer PTY'   # select by title
npm --prefix e2e test -- programs.spec.ts:38 # select by file and line
```

Use `--list` with a selector to check the matches without starting the lab.
Run only the affected cases on the current host. Set `HERDRD_TEST_CLOCK`
to the absolute path of `libfaketime.so.1` for Linux clock-expiry cases.
For the network and standby drills only, build a Docker image and set
`HERDRD_MESH_IMAGE` to its tag. The harness uses isolated homes, one Chromium
worker and files up to 100 MB (100,000,000 bytes). It removes its lab on exit. Set
`HERDRD_CAPTURES=1` to keep design captures under `target/design/`.
Tests use loopback ports 37440 and 37441, not the preview.

Only CI/CD runs the OS matrix. It builds the web package once, embeds it
in all six binaries, then tests the Linux x64 GNU, macOS and Windows archives.
Each OS runs five separate labs with one Chromium worker per lab. B08–B11
use two shards and B12 uses three. Without the Linux test clock, another tab
signs out mid-copy to exercise session cancellation. Run on a clean worker with the
matching hc and herdrd binaries in `target/release/`. Windows hc refreshes
the account PATH, so a previously installed herdrd can take precedence.

## Local proof environment

The Compose files and proof drivers below are local development tools,
not included in the public repository or release archives.

Use Docker Compose with Linux containers, interface naming, iptables and kernel
netem support, Python 3.11+, OpenSSL 3 and AEL 0.3. Run from the repository root:

```sh
cargo test --release --locked
python3 proof.py --prepare     # create .mesh once, with a two-day test CA
python3 -u proof.py
python3 -Bu features.py
```

AEL indexes Git-visible files. For the local proof labs, use a separate Git
index with intent-to-add entries. This keeps the four files ignored and
leaves the checkout's staging area alone.

```sh
(
  export GIT_INDEX_FILE="$PWD/target/ael-local.index" AEL_NO_DAEMON=1
  git add --intent-to-add --force -- proof.py features.py compose.yaml compose.features.yaml
  ael pin && ael check
)
```

The first lab uses exactly four services. The second uses two servers and
two NAT gateways on `10.218.0.0/24`, `10.218.1.0/24` and `10.218.2.0/24`.
Each driver removes its own Compose project and volumes, leaving `.mesh/`
for manual use. Network changes use NET_ADMIN inside peer and router containers
only. Daemons and cores run as `member`. To run the four services yourself:

```sh
docker compose up -d --build
docker compose exec -T alpha hc machine ls --json
docker compose exec -T alpha hc exec --on bravo cat /etc/hostname
HUB=hub docker compose up -d --build
docker compose exec -T server hc machine ls --json
docker compose down
```

[Architecture](.ael/system.k)
