# <img src="web/mark.svg" width="36" height="36" alt=""> herdrd

**herdrd** connects [herdr-core](https://github.com/herdrdev/herdr-core) machines over encrypted links, directly or through your private relay. Join once, then run commands, follow agents and move files from `hc`, the dashboard or an MCP client.

**Linux and macOS** · Install or update

```sh
curl -fsSL https://github.com/alanhoff/herdrd/releases/latest/download/install.sh | sh
```

**Windows** · 64-bit PowerShell

```powershell
Invoke-RestMethod https://github.com/alanhoff/herdrd/releases/latest/download/install.ps1 | Invoke-Expression
```

[First connection](#connect-two-machines) · [Dashboard](#use-the-dashboard) · [SSO](#use-cloudflare-access-or-another-jwt-gateway) · [MCP](#connect-an-mcp-client) · [Templates](#share-agent-templates) · [Services](#run-at-boot) · [Updates](#update-one-machine)

![The herdrd dashboard showing an active hub and its connected machines](docs/dashboard.png)

The installers verify SHA-256 checksums and install `herdrd` and `hc` for your account. Open a new login shell if your PATH changed. From v0.3.0 onward, run `herdrd update` to update both.

[Inspect the shell installer](install.sh) · [Inspect the PowerShell installer](install.ps1) · [Download binaries and checksums](https://github.com/alanhoff/herdrd/releases/latest) for Linux x64 or ARM64 (glibc or musl), Apple silicon, or Windows x64.

## Connect two machines

Use one machine as the server. It needs a reachable HTTPS name, certificate chain and private key. Open TCP and UDP on the same port. TCP carries HTTPS and the private relay. UDP lets Iroh discover direct paths.

**Choose the account carefully.** A permitted caller can run commands, control terminals and change files as the destination user, including using that account’s onward access. Use a dedicated account if needed. [Review the hc trust model](https://github.com/herdrdev/herdr-core/blob/v0.1.23/docs/security.md).

1. **On the server**, create a private secret and save this configuration as `~/.config/herdrd/config.yaml`. Replace the hostname and paths. On Windows use `%APPDATA%\herdrd\config.yaml`.

   ```sh
   mkdir -p ~/.config/herdrd
   (set -C; umask 077; openssl rand -hex 32 > ~/.config/herdrd/secret)
   ```

   ```yaml
   server:
     bind: "0.0.0.0:8443"
     public_url: https://mesh.example.com:8443
     enrollment: invite
     secret_file: /home/me/.config/herdrd/secret
     tls_cert: /path/to/fullchain.pem
     tls_key: /path/to/privkey.pem
   ```

2. **Start the hub.** In another shell under the same account, issue a one-use invitation. Send the file privately to the laptop, not the server secret.

   ```sh
   herdrd server --name hub
   ```

   ```sh
   (umask 077; herdrd invite --name laptop --expires 10m > laptop.invite)
   ```

3. **On the laptop**, run the installer, then join. Leave this process running.

   ```sh
   herdrd connect --url https://mesh.example.com:8443 --name laptop --invite-file laptop.invite
   ```

4. **From another laptop shell**, list machines and run a command on the hub.

   ```sh
   hc machine ls
   hc exec --on hub hostname
   ```

Delete the invitation after enrollment. Next time, omit `--invite-file`. A private CA needs `ca_cert: /path/to/ca.crt` at the top level on every machine. CLI settings override YAML. Keep the daemon and core on the same account, home, state directory and `HC_SESSION`.

Run **`herdrd server` without a name** to keep the server itself off the machine list. It still handles membership, the relay and shared templates. Only an active named hub can run programs or access files through the dashboard and MCP.

## Use the dashboard

Add this top-level block to the server configuration. Choose a unique password, keep the file private and restart a foreground server. Open **`https://mesh.example.com:8443/dashboard`**.

```yaml
dashboard:
  auth: {username: admin, password: "replace-with-a-long-random-password"}
```

| To do this | Open |
| --- | --- |
| Search, invite, revoke or ping a machine | **Machines**. Open a machine for core details, routing, CPU, memory, disks, processes and updates. |
| Start or inspect a process | **Programs**. Run an executable with arguments, select a shell explicitly, or use **Quick execution** for captured output. |
| Work in a terminal | **Attach** to type and resize or **Observe** to watch. Detach with `Ctrl+Shift+Space` and leave the process running. |
| Edit or move files | **Files**. Preview, edit, rename, upload, download a ZIP or copy between machines. Reselect the original file to resume an upload. |
| Run an agent | **Templates** publishes the shared library. **Agents** launches a template on the selected machine with your task. |
| Follow work or repeat a command | **Activity** follows events and notifications. **Workflows** saves notes, favorites and presets and lets you review a run across machines. |
| Diagnose or update the server | **Health** shows the running version, active role, relay connections, UDP discovery and issues. |

After a lost reply, use **Check outcomes** before repeating an action. A command may already have run. After reconnecting, inspect the terminal before taking control.

<details>
<summary>File transfers and storage</summary>

Keep Files open while queuing a folder copy. Each file transfers separately. ZIP creation needs temporary space on the source. Downloads stage in browser storage. Inactive transfers expire after seven days and cleanup requires access to the original machine. Dropping a file into a terminal gives you a temporary path without typing it. Deleting a folder also deletes its contents.

</details>

Password sessions end at sign-out, after eight hours or on server restart. Usernames cannot contain `:`. Omit `dashboard` to disable it. **`dashboard: {auth: false}` gives anyone who can reach the dashboard full operator access**, including command execution.

### Use Cloudflare Access or another JWT gateway

Replace the entire password block. Put the dashboard behind the gateway and restrict its application policy to administrators. Keep mesh traffic on the direct server origin. Forward WebSocket upgrades and the signed assertion on every dashboard request.

```yaml
dashboard:
  origin: https://ops.example.com
  auth:
    sso:
      issuer: https://team.cloudflareaccess.com
      audience: "application-AUD-from-Cloudflare-Access"
```

`origin` is the HTTPS address seen by the browser. It defaults to `server.public_url`. The [Cloudflare Access configuration](https://developers.cloudflare.com/cloudflare-one/access-controls/applications/http-apps/authorization-cookie/validating-json/) uses `Cf-Access-Jwt-Assertion` and the issuer’s `/cdn-cgi/access/certs` endpoint.

For another signed gateway, set its exact issuer and audience and add `jwks_url: https://id.example.com/keys` and `header: X-Identity-JWT` under `sso`. Set `header: Authorization` for a Bearer assertion. herdrd verifies RS256 or ES256 signatures, key ID, issuer, audience, subject, expiration and any not-before time. Each subject has separate receipts and transfer state. All approved subjects have operator access. Sign in and out at the gateway. Plain identity headers and local password fallback are not accepted.

## Connect an MCP client

Add a separate top-level block on the server. Generate a dedicated random token. Do not reuse the mesh secret.

```yaml
mcp:
  auth: {token: "replace-with-a-separate-random-token"}
```

Use [Streamable HTTP](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http) at `https://mesh.example.com:8443/mcp` with `Authorization: Bearer <token>`. Use a client that supports **2026-07-28** and per-request metadata. There is no legacy initialization handshake. If the client sends an Origin, it must match the server’s public HTTPS origin.

To keep MCP off the public relay, set `http_bind: "127.0.0.1:8080"` under `mcp`. Only `http://127.0.0.1:8080/mcp` serves MCP now. The HTTPS port returns 404 for `/mcp` and still serves the relay and dashboard. HTTP carries the token and results **without encryption**. Use loopback or a private network restricted to your gateway. If the bind fails, the server stops rather than exposing MCP on HTTPS.

Read the [herdrd skill](skills/herdrd/SKILL.md) on demand at `skill://herdrd/SKILL.md`. It includes arguments, examples, paging and lost-reply handling. The server advertises it through `skills/list` and `resources/list`.

| Tools | Scope |
| --- | --- |
| `mesh`, `template`, `update` | Health, members, invitations, revocation, ping, shared templates and one-machine upgrades |
| `machine`, `program`, `terminal` | Pinned targets, metrics, programs, agents, terminal output and input |
| `file`, `transfer`, `workflow`, `outcome` | Inline edits, resumable copies, dashboard documents and action receipts |

Start with `mesh` action `status`, then `machine` action `targets`. Pass the selected target object back unchanged. Supply a fresh 32-digit lowercase hexadecimal `operation_id` for machine mutations. Use `outcome` with that ID after an interruption, not another launch.

Omit `mcp` to disable it. Dashboard cookies and SSO do not grant MCP access. **`mcp: {auth: false}` grants full operator access to anyone who can reach `/mcp`**, including command execution on authorized machines.

## Share agent templates

Publish native [hc templates](https://github.com/herdrdev/herdr-core/blob/v0.1.23/crates/herdr-core/src/templates.rs) in **Templates**, via MCP or from the active server’s CLI. A template is Markdown with a shell command in the frontmatter and a first message in the body.

```sh
herdrd templates put review <<'TEMPLATE'
---
command: claude
description: Review local changes
---
Review the staged changes. Report concrete defects with file names and lines.
TEMPLATE
herdrd templates list
herdrd templates get review
```

**The server wins.** Publishing replaces same-name files, even local edits, on every joined account including a named hub. `herdrd templates remove review` deletes those managed copies. Offline machines catch up on reconnect. Unrelated files stay local and are never imported. Sync does not run commands. Review a template before launching it in **Agents**.

Sync writes to `herdr-core/templates` under the account’s configuration directory. Use a real directory, not a symlink, for managed templates.

Use names without the `.md` suffix, up to 64 ASCII letters, digits, dots, hyphens or underscores, starting with a letter or digit. Names must be unique ignoring case. The limit is 64 KiB per template and 1 MiB for the encoded library.

## Run at boot

Add one role to the same configuration file. For a hub, keep the `server` settings above and add `daemon: {mode: server, name: hub}`. For the enrolled laptop:

```yaml
daemon: {mode: connect, name: laptop}
peer:
  url: https://mesh.example.com:8443
```

Stop the foreground process. Run these commands as the hc user from a permanent installation:

```sh
herdrd daemon setup
herdrd daemon check
```

Setup registers and starts the service. It can wait for a configuration file but never writes one. Both setup and `herdrd doctor` install missing `hc` on the account PATH. An unrelated `hc` is not replaced. `daemon check --json` is read-only and reports `ready`, `using_previous` and `issues`.

| Platform | Startup and logs |
| --- | --- |
| Linux | systemd user unit with lingering. Use `journalctl --user -u herdrd`. If needed, have an administrator enable lingering. |
| macOS | System LaunchDaemon `dev.herdr.herdrd.<uid>`. Setup and removal use sudo for system operations. Filter Console by `dev.herdr.herdrd`. |
| Windows | Automatic Windows service. Use a non-administrator account with **Log on as a service**. Approve UAC for registration and enter the account password in the Windows dialog. See Event Viewer → Application → herdrd. |

The service restarts after two identical reads of changed, valid YAML. **An invalid edit leaves the previous role and permissions active.** For changes to referenced files alone, change the YAML too. `herdrd daemon remove` unregisters the service and keeps your configuration, identity, grants and sessions.

## Update one machine

```sh
herdrd update
```

This checks stable releases for both binaries, skips downgrades and uses `hc update` to preserve running terminals. A managed service restarts when its executable changes. Restart foreground processes yourself. Never force a core protocol generation change.

In **Health**, choose **Update server**. For one authorized peer choose **Machines → Open machine → Update machine**. The peer runs the command in a retained terminal. Read its output, then check the running version after reconnecting. For an older installation without `update`, use the installer above and restart the old process.

## Manage access and connectivity

```sh
herdrd members --json
herdrd status --json
herdrd ping hub
herdrd doctor --json
```

- **Invitations.** Durations use `s`, `m`, `h` or `d`. A name stays reserved while offline. To permanently revoke access, run `herdrd revoke <name-or-full-endpoint-id>` on the server. A replacement needs a new identity and invitation.
- **Direction.** Without a policy members can call each other. [Invitation mode with groups](config.invite.yaml) allows only listed source → destination pairs. Both ends enforce connections and ping. Rules do not filter the roster, individual commands or template distribution.
- **Shared secret.** [Shared mode](config.example.yaml) gives all members mutual access. Use matching private `secret_file` contents rather than a command-line secret.
- **Paths.** `XDG_CONFIG_HOME` and `XDG_STATE_HOME` override the configuration and state roots. Keep `~/.local/state/herdrd` (Windows: `%LOCALAPPDATA%\herdrd`) private to one installation. Never clone the identity or manually replace a managed hc registration.
- **Outages.** Membership expires after 30 seconds without a heartbeat. Isolated peers retain the last authenticated roster and can redial direct paths. Revocations may be stale until reconnect. Relay-only connections need a working relay.

<details>
<summary>Run a standby server</summary>

List both HTTPS origins in `relays` everywhere. Give each server a distinct `public_url`, matching certificate and local identity. Use the same secret, enrollment mode, policy and optional hub name. Mount a shared server-only `server.cluster_dir` with cross-host exclusive file locks and atomic rename. Synchronize the clocks.

Both relays run. Only the lock holder publishes discovery, edits grants and templates or acts as a hub. A standby loads the durable state on promotion. A storage failure or network partition that leaves the lock held does not trigger promotion.

</details>

<details>
<summary>Build from source and release</summary>

Use [Rust 1.100.0](rust-toolchain.toml) with `wasm32-unknown-unknown`, clang, llvm-ar and [Native Shell 0.11.1](https://nsh.dev/docs/installation/) with its web runtime. Cargo embeds the dashboard.

```sh
cargo install wasm-bindgen-cli --version 0.2.130 --locked
cargo build --release --locked
```

Keep `hc`, `herdr-core` and `herdrd` on the core’s noninteractive PATH. The [release workflow](.github/workflows/release.yml) builds six targets and exercises Chromium on Linux, Windows and macOS. A version increase on main publishes the commit, installers, archives and checksums after the gates pass.

The Docker Compose proof labs are local development tools, not release files. If you have the four local files, give AEL 0.3 a separate Git index so it can resolve the proof references without staging them for commit:

```sh
(
  export GIT_INDEX_FILE="$PWD/target/ael-local.index" AEL_NO_DAEMON=1
  git read-tree HEAD
  git add --intent-to-add --force -- proof.py features.py compose.yaml compose.features.yaml
  ael check
)
```

[System](.ael/system.k) · [Dashboard](.ael/web.k) · [Operators](.ael/operators.k)

</details>
