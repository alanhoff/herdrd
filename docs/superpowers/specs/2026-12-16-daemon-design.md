# herdrd daemon: always-on services

**Decision requested:** approve the service lifecycle below for Linux, macOS and Windows.

## Intent

Install once, close the terminal and still be reachable after logout, reboot or
a crash. Editing the account's normal `config.yaml` is how an operator changes
the running role. Installing a service is not enrollment or configuration.

The chosen behavior is always-on operation, automatic restart on a valid
configuration change and continued use of the running configuration after a
bad edit. The CLI details, YAML fields and platform mechanics below are proposed.

## Commands

| Command | Effect |
|---|---|
| `herdrd daemon setup` | Register the installed executable, enable boot startup and start the service. Safe to repeat. No mesh arguments, prompts for mesh values, config writes or copies. |
| `herdrd daemon check` | Report registration, boot readiness, running account, config path and condition, active role, mesh health and any actionable error. Read-only, including when the service is absent. |
| `herdrd daemon check --json` | Same observations and exit status, as one JSON object for automation. |
| `herdrd daemon remove` | Disable, stop and unregister only this account's herdrd service. Already absent is success. Leave the binary, configuration, identity, grants, enrollment, `hc` sessions and registrations alone. |

Setup succeeds when supervision is active, even if it reports **waiting for
configuration**. It must not report boot readiness if the OS denied it. Check
exits zero only when installed, boot-enabled, running with the current valid
configuration and healthy. Otherwise it exits nonzero and names the problem.
For example, after an invalid edit:

```text
service   running  ·  enabled at boot  ·  account alan
config    invalid  ·  /home/alan/.config/herdrd/config.yaml
active    connect alpha  ·  using previous configuration
mesh      healthy
issue     peer.url must be an HTTPS origin
```

Check combines the native manager's view with the service's private operator
endpoint. It must not mistake an unrelated foreground instance for the service.
Keep `status` and `doctor` focused on the live mesh.

## Configuration belongs to the account

Use the existing config loader. Resolve `$XDG_CONFIG_HOME/herdrd/config.yaml`
when set; otherwise `~/.config/herdrd/config.yaml` on Linux and macOS or
`%APPDATA%\herdrd\config.yaml` on Windows. Resolve paths as the service owner,
not the administrator installing it. Do not bake a config path into the service.

Both existing examples contain server and peer sections. Never infer a role from
their presence. Add a service-only selector:

```yaml
daemon:
  mode: connect
  name: alpha
peer:
  url: https://server:8443
  secret_file: /home/alan/.config/herdrd/mesh
```

- `connect` requires a machine name and the existing peer settings. Use the
  existing enrollment marker and identity on restart. For initial invitation
  enrollment, allow `peer.invite_file` instead of `peer.secret_file`. After
  successful enrollment the invitation file is no longer needed. Never store
  a credential in the service definition or command line.
- `daemon: {mode: server}` uses the existing server settings and never runs
  `hc`. Only an explicit `daemon.name` in server mode requests a participating
  hub. Foreground `server` still requires its own explicit `--name` to become a
  peer; `connect` and `server` remain independent of the service selector.
- A missing `daemon` section or `daemon.mode` is invalid for the service, not a
  stop command. At cold start it waits without a mesh. If already running it
  retains the last valid role and access rules and reports the missing selector.
  Use `herdrd daemon remove` to disable the service, not a file edit.

## Restart and recovery

Use one internal entry point in the same binary. Keep the account lock, service
control and local diagnostics available while waiting for configuration.
Use the existing role startup, network retry and coordinated shutdown paths.

| Event | Service behavior |
|---|---|
| First start with missing, unreadable or invalid settings | Wait without starting a mesh or repeatedly exiting. Start automatically when valid. |
| File saved or atomically replaced | Reopen the default path. Coalesce rapid writes and compare stable contents, not just timestamps. No restart for identical contents. |
| Invalid edit or file disappears during operation | Retain the running instance, including its current access rules. Report degraded configuration without echoing secrets. Recheck automatically. |
| Valid change | Gracefully stop the old service and have the native manager start a fresh instance. Read the default path again. Never overlap instances. Reverting to the active contents clears an error without a restart. |
| Crash | Native manager restarts with a delay to limit crash loops. An intentional stop or removal must not trigger recovery. |
| Network unavailable | Let the existing reconnect logic run. Report degraded connectivity, not a service crash. |

Sample the YAML by path about once a second; two identical reads after a change
avoid restarting on a partial write. Validate the selected role, names, origins,
policy, required credentials and TLS material before stopping. Retry failed
validation even if only a missing referenced file was restored. Editing a
referenced file alone is not a separate restart trigger in this design.

The last valid configuration lives in the running process only. No backup
file. After a reboot or crash with bad YAML, the service waits for correction.
Validation cannot guarantee a successful bind or remote admission. Report
those failures separately and retry recoverable startup errors with backoff.
Revocation remains authoritative. Restart can interrupt calls; never replay
them or terminate independently managed core sessions.

## Native integration

Register one service per account using the absolute installed executable, not
a shell. Retain the account's home, state directory, `HC_SESSION` and a
noninteractive PATH that finds the pinned core and wrapper. Keep the installer
and runtime identities separate when elevation is needed. Never silently run
the mesh as root or LocalSystem. Reject a conflicting foreign registration.

| Platform | Boot, recovery and logs |
|---|---|
| Linux | Enable a systemd user unit with [lingering](https://www.freedesktop.org/software/systemd/man/latest/loginctl.html) for startup before login. Use [systemd restart policy](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html) and the journal. Removal leaves account-wide lingering alone. |
| macOS | Register a system [LaunchDaemon](https://developer.apple.com/library/archive/documentation/MacOSX/Conceptual/BPSystemStartup/Chapters/CreatingLaunchdJobs.html) in `/Library/LaunchDaemons`, not a login-only LaunchAgent. Use a root-owned plist with the target `UserName`, home, `KeepAlive` and launch throttling. Use unified logging. Unload the job before deleting its plist. |
| Windows | Register an automatic native service with the [Service Control Manager](https://learn.microsoft.com/en-us/windows/win32/services/service-programs). Run under the [hc account](https://learn.microsoft.com/en-us/windows/win32/services/service-user-accounts), use SCM recovery actions and Event Log. Handle STOP and shutdown. Obtain required service-logon credentials through protected OS input, never YAML, arguments or logs. Report denied logon rights; do not switch accounts. |

Boot means once the OS and account storage are available, not before disk
unlock. In particular, [FileVault](https://support.apple.com/guide/security/volume-encryption-with-filevault-sec4c6dc1b6e/web)
can require credentials before macOS finishes booting. No desktop session is
otherwise required.

Windows also needs native support in herdrd itself. Replace Unix-only signal,
directory permission, locking, standard-handle and local socket operations on
Windows. Use private, local-only named pipes for operator and wrapper traffic,
scoped to the account and relevant session. Preserve binary streams and
independent EOF in each direction. Use the pinned core's [Windows via
rules](https://github.com/herdrdev/herdr-core/blob/v0.1.23/docs/machines.md#use-another-way-in)
and [account boundary](https://github.com/herdrdev/herdr-core/blob/v0.1.23/docs/security.md).
Do not elevate the core beyond its normal user's reach. Keep QUIC and the
fixed `hc connect` request unchanged.

## Approaches and boundaries

- **Native boot services, selected.** They work without interactive login and
  recover after failure. Login tasks and LaunchAgents are simpler to install
  but leave unattended machines unavailable.
- **Keep running after an invalid edit, selected.** A typo cannot disconnect
  an otherwise working machine. Stopping instead would prevent old rules from
  staying active, at the cost of losing remote access. Until corrected, check
  must surface this discrepancy even when all peer paths work.
- **Read the default file directly, selected.** Installer-generated role flags
  or a copied configuration could diverge from the user's edits.

No new configuration wizard, external watchdog, background fork, second
distributed executable, custom task scheduler or changes to core protocols.
The builder chooses the Rust platform APIs, OS-specific planned-restart
mechanism, service identifiers and exact retry intervals. A configuration
restart is intentional, not a crash. Avoid permanent extra watcher services.
