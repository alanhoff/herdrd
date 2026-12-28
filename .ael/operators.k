import ael
import ael.impl
import ael.ref

_web = ref.component("web")
_app = ref.component("app")
_admin = ref.component("admin")
_templates = ref.component("templates")
_installer = ref.component("installer")

ael.Requirement("mcp") {
    title = "Agent access"
    statement = "An opt-in /mcp endpoint serves the current MCP revision on exactly one listener. Operators can isolate it on a private network without exposing it on the relay. Require an explicit false or an Authorization Bearer token. No dashboard, cookie, mesh credential or URL token is needed or accepted as an alternative."
    description = "Offer concise schemas for mesh health, membership, invitations, revocation, ping, machine and core facts, programs, execution, terminal interaction and outcomes, files, agents, workflows, shared templates and updates. Expose a packaged skill on demand. Apply the same authority, boundedness and exact binding checks as the dashboard. No unrestricted IPC passthrough."
}
ael.Interface("mcp") {
    title = "Streamable HTTP"
    mechanism = "wire"
    compatibility = "2026-07-28"
    description = "Accept absent Origin or the exact configured public HTTPS server origin, otherwise 403. For tracked machine mutations callers provide a fresh 32-character lower-case hex operation ID. Use outcome with the same ID and target to look up a receipt. A lost request cancels pending work where possible; a dispatched effect may have occurred. Finish its receipt or return unknown, never issue it again. Inline file I/O is bounded to 64 KiB; use the transfer worker for machine copies."
    statement = "One UTF-8 JSON-RPC 2.0 POST of at most 1 MiB per request at /mcp. Use the server's TLS origin unless mcp.http_bind selects a dedicated HTTP listener. Then /mcp returns 404 on TLS, even with the token, and all other paths return 404 on HTTP. Authenticate and check Origin before processing. Match protocol, method and applicable name headers to body metadata. Name the required version on missing metadata. No sessions. Return JSON results or protocol errors, never cache private output."
    delivery = "server/discover, tools/list, tools/call, resources/list and read, resource templates listing and skills/list and get. Stable discovery order, concise results and explicit truncation. One skill://herdrd/SKILL.md with manifest, size and SHA-256. Program indexes expose exit facts and operation IDs for reconciliation. Tool failures distinguish execution errors from unknown outcomes. Never replay an action."
    preserves = [ref.invariant("identity")]
}
ael.Operation(_web, "mcp") {
    title = "Serve agent tools"
    interface = ref.interface("mcp")
    statement = "Check the listener, path and independent MCP gate before any effect. Share live operator dispatch and pinned core actions. Only the active named hub addresses machines. Keep operation IDs and results separate from all browser principals. Omitted MCP and connect mode serve no endpoint. The dedicated HTTP worker bounds header reads, isolates connection errors and stops accepting and reaps connections on cancellation."
    description = "Accept versioned workflow documents with text notes, named argv presets with cwd and keep, and favorites bound to a named endpoint and core. Reject malformed collections before storing a document that the dashboard cannot open. For text beyond the inline limit request fewer lines or use byte ranges."
    calls = [_admin.operation("dispatch"), _web.operation("control"), _web.operation("transfer"), _installer.operation("update")]
    reads = [_web.state("receipts"), _web.state("transfers")]
    writes = [_web.state("receipts"), _web.state("transfers")]
    effects = ["io"]
    satisfies = [ref.requirement("mcp")]
}
ael.Requirement("sso") {
    title = "Gateway identity"
    statement = "Replace dashboard sign-in entirely with verified Cloudflare Access or configured upstream signed JWT assertions in SSO mode. Reject mixed, incomplete or invalid settings. No password routes or fallback in this mode. Do not change relay, device or MCP auth."
}
ael.Operation(_web, "sso") {
    title = "Verify the operator"
    statement = "Check one assertion per dashboard request including assets and WebSocket upgrades. Default to Cf-Access-Jwt-Assertion and the issuer's /cdn-cgi/access/certs. Verify RS256 or ES256 bound to the matching key type, kid and declared key algorithm. Check issuer, audience, subject, expiry and not-before. Cache keys for a bounded time; rate-limit refresh on unknown kid. Close live access at expiry."
    calls = [_web.operation("claims")]
    description = "Scope receipts and transfer state to the configured SSO realm and signed subject, not display email or a shared gateway user. Use the browser origin for socket and write checks and the mesh origin for enrollment. Deny unavailable or invalid verification without revealing assertions or accepting spoofable identity headers."
    effects = ["io"]
    satisfies = [ref.requirement("sso")]
}
ael.Operation(_web, "claims") {
    title = "Identify one principal"
    statement = "Given the assertion, configured realm, signing key and time, reject invalid signatures or claims and derive the principal and remaining lifetime independently of gateway I/O."
    effects = { forbids = ["blocking", "io"] }
}
ael.Decision("operator_http") {
    title = "Separate MCP by port when the relay is public"
    statement = "Keep the dashboard on Iroh's TLS listener. Use the same asynchronous Hyper MCP handler there or exclusively on mcp.http_bind. Bind before serving, never fall back on error. Keep Iroh's relay upgrades, deadlines and mesh routes. Dispatch bounded body reads and gateway key fetches outside synchronous handlers. Keep full examples in the skill instead of resending them in discovery."
    rationale = "A separate port lets network policy admit only the gateway without a proxy or access to relay TLS keys. HTTP carries the token and results in cleartext, so the operator must isolate that listener on a trusted network. A dedicated MCP principal and independently verified SSO subjects keep workspaces separate. The operator trusts every configured application user as an administrator."
    assumes = [ref.assumption("trust")]
    rejected_alternatives = { shared_port_only = "A network policy cannot distinguish /mcp from relay traffic on the same port.", forward_email = "An origin caller can invent unsigned headers.", shared_auth = "A browser session must not authorize a tool call.", generic_rpc = "An arbitrary method or address bypasses target validation.", legacy = "Only the current sessionless protocol was requested." }
    motivated_by = [ref.requirement("mcp"), ref.requirement("sso")]
    governs = [_web, ref.component("relay").operation("serve")]
}

ael.Requirement("templates") {
    title = "Server-owned agent templates"
    statement = "List, read, create, replace and remove native hc Markdown templates by CLI, dashboard or MCP on the active server, even when unnamed. Every joined machine, including a named hub, converges on join, reconnect and change. The server always wins same-name conflicts, including local edits. Never import local files, prune unrelated names or launch a template while syncing."
}
ael.Component("templates") {
    title = "Agent template library"
    statement = "Own the durable library under the single server writer and the peer's installed-name ledger. Keep filesystem work independent of membership and hc execution."
    uses = [ref.component("config"), ref.component("health")]
    satisfies = [ref.requirement("templates")]
}
ael.State(_templates, "catalog") {
    title = "Managed names and content"
    form = "store"
    persistence = "disk"
    concurrency = "mutex"
    statement = "Load the private catalog after obtaining leadership in the directory used for grants. No initial file means an empty library. Publish immutable replacements only after atomic commit. Never interpret corrupt storage or lost control as an empty catalog."
}
ael.State(_templates, "installed") {
    title = "Managed files"
    form = "store"
    persistence = "disk"
    concurrency = "single_owner"
    statement = "Persist managed names separately on each receiving account to reconcile offline deletion. Record ownership before installation, retain it through failed removals and drop it only after deleting the corresponding file. Reject invalid ledgers without deleting files."
}
ael.Operation(_templates, "diff") {
    title = "Choose managed file changes"
    statement = "For each managed name compare the desired content, previous ownership and observed local file. Install if absent, replace if different, delete only when formerly owned and now absent, otherwise leave the file alone."
    effects = { forbids = ["blocking", "io"] }
}
ael.Operation(_templates, "manage") {
    title = "Publish template edits"
    statement = "Accept only portable single-component names unique ignoring case and up to 64 KiB of native Markdown with a command per template. Bound the complete JSON catalog to one MiB. Serialize active-writer edits and notify subscribers only after persistence. No file paths supplied by network clients."
    reads = [_templates.state("catalog")]
    writes = [_templates.state("catalog")]
    effects = ["io"]
    satisfies = [ref.requirement("templates")]
}
ael.Operation(_templates, "sync") {
    title = "Apply the latest library"
    statement = "On a current admitted control connection the server sends an initial and each changed full catalog as bounded newline-delimited JSON on one ordered uni stream. Gate consumption on the first validated roster. Drop the feed with the session. A named leader consumes the same watch value locally."
    description = "Use a single cancellable peer worker. If the catalog is empty and there is no ownership ledger, do not require a writable, unlinked template directory. Otherwise recheck names and sizes, atomically replace differing regular files in the native account template directory without writing through links. Delete only formerly managed names missing from a fresh catalog. Retry I/O failures and drift outside the control loop. Show local errors in health."
    calls = [_templates.operation("diff")]
    reads = [_templates.state("catalog"), _templates.state("installed")]
    writes = [_templates.state("installed")]
    effects = ["io"]
    satisfies = [ref.requirement("templates")]
}
ael.Decision("template_authority") {
    title = "Send catalog state, not editing commands"
    statement = "Trust the active server to supply executable configuration to all joined accounts independently of directional hc access. An isolated machine retains its last installed files. Server ownership of a name supersedes even an existing local copy."
    rationale = "A complete catalog repairs offline deletions and converges through failover without a history or a hub-to-peer execution edge. It costs one catalog transfer per change and deliberately discards conflicting local edits."
    assumes = [ref.assumption("trust"), ref.assumption("shared_storage")]
    rejected_alternatives = { merge = "Different local commands under the same agent name violate server authority.", push_hc = "An unnamed control server cannot run hc; directional policies can deny peer calls." }
    motivated_by = [ref.requirement("templates")]
    governs = [_templates, ref.interface("control")]
}

ael.Requirement("maintenance") {
    title = "Account installation and upgrades"
    statement = "Provide one copyable install or update command per shell. During daemon setup or doctor install missing hc for this account and make it discoverable by the login shell and service. Never overwrite an unrelated hc. Keep daemon check read-only."
    description = "herdrd update upgrades both local binaries to their latest stable releases. From the dashboard or MCP update exactly the server or one explicitly authorized machine. Reload changed services, preserve state and use hc's planned upgrade for running terminals. Report current, changed, pending restart or failure rather than success on dispatch."
}
ael.Component("installer") {
    title = "Account installer"
    statement = "Own platform-specific release selection, checksum verification, user PATH and executable replacement. No mesh credentials, service registration, privilege escalation or configuration changes."
    uses = [ref.component("config")]
    satisfies = [ref.requirement("maintenance")]
}
ael.Operation(_app, "maintenance") {
    title = "Dispatch installation commands"
    statement = "CLI daemon setup installs missing hc before registration, doctor before local operator inspection, and update explicitly upgrades this pair. Use the account bin directory in both the login PATH and service search path, including when doctor restores a missing executable after registration."
    calls = [_installer.operation("install"), _installer.operation("update")]
    effects = ["io", "blocking"]
    satisfies = [ref.requirement("maintenance")]
}
ael.Operation(_installer, "install") {
    title = "Supply a missing core"
    statement = "If hc is absent use the official platform release in the account bin directory. Do not replace an unrelated executable. Keep the executable directory visible to the account's shell and native supervisor. Notify the Windows shell after changing the user PATH so newly opened terminals inherit the new directory."
    effects = ["io"]
}
ael.Operation(_installer, "select") {
    title = "Choose an archive"
    statement = "Compare installed and stable versions and select the matching platform asset and checksum from metadata, independently of network and filesystem access. An incompatible hc generation is an error."
    effects = { forbids = ["blocking", "io"] }
}
ael.Operation(_installer, "update") {
    title = "Install verified releases"
    statement = "Use the official HTTPS release sources and published SHA-256 checksums. Stage matching builds before installing; never downgrade. Delegate core upgrades and adoption of a restored binary by a still-running older core to hc update. Report partial failure explicitly. A managed supervisor detects binary replacement and uses its native restart path. A foreground process requires explicit restart."
    calls = [_installer.operation("install"), _installer.operation("select")]
    effects = ["io"]
    satisfies = [ref.requirement("maintenance")]
}
ael.Flow("upgrade") {
    title = "Adopt a release"
    mode = "pipeline"
    trigger = "Explicit CLI, dashboard or MCP update for one installation"
    statement = "Serialize maintenance under one account lock. Verify staged executables run and report the expected version before replacing files. An invalid build leaves the installed binary untouched. On Windows retire the running image in the updater's private directory, restore on failed replacement and clean up on the next upgrade once unlocked."
    steps = [_installer.operation("update"), "The service observes executable replacement and requests a native restart. Core restart belongs to hc.", "After a lost reply inspect running version and health after reconnect or read the peer terminal. If the installed peer lacks update use the README installer. A broken replacement is visible via native service logs and daemon check, not silent success."]
    satisfies = [ref.requirement("maintenance")]
}
ael.Assumption("core_generation") {
    title = "Supported hc contract"
    statement = "Stable herdr-core generation 1 retains its 0.1.23 via request and JSON-RPC semantics. Reject another release generation rather than forcing a change."
    if_broken = "The exact wrap check rejects an unexpected connection line. Doctor exposes the disconnected registration. Never evaluate the supplied command to work around incompatibility."
}
ael.Decision("upgrade_account") {
    title = "Let each account upgrade its own installation"
    statement = "Use the running installation path and account. Run a remote upgrade as a fixed program on a pinned peer, returning its terminal rather than assuming the control link survives a restart."
    rationale = "Updating the core can break its own reply path. A persistent program gives the operator a place to inspect the result without automatic retries. Permissions and externally managed installations can prevent replacement."
    rejected_alternatives = { fleet = "Restarting unrelated peers interrupts other work.", force = "A forced protocol change risks live sessions.", fixed_version = "Reproducible proof pins must not freeze production updates.", argv = "hc terminal.run expands argv[0] as a template before resolving an executable. A template named herdrd must not intercept maintenance." }
    motivated_by = [ref.requirement("maintenance"), ref.constraint("pinned_core")]
    assumes = [ref.assumption("core_generation")]
    governs = [_installer, _app.operation("service")]
}
ael.Requirement("operator_guide") {
    title = "Read and operate"
    statement = "Read: for developers managing their own machines, lead the GitHub README with the existing mark, one line per shell, a real dashboard capture and the first remote action. Organize all features by task, including access boundaries and examples. Reserve fixed-width type for literals and use native headings, links and whitespace for scanning without decorative cards."
    description = "Operate: keep the dark shell and existing status colors, primary action, focus and press feedback for continuity. Place Templates immediately before Agents so Activity stays adjacent to Agents. Group server maintenance with Health and peer updates with machine details. Distinguish a saved catalog from a local launch. Warn before overwrites, deletions and restarts. Keep labels, controls and errors reachable at 320 px. Motion: native hover, press, focus return and dialog transitions only; status changes immediately. Energy 1, rhythm 2, motion 1."
}

impl.Bind(_templates) { owns = [impl.glob("src/templates.rs")] }
impl.Bind(_installer) { owns = [impl.glob("src/update.rs"), impl.glob("install.sh"), impl.glob("install.ps1")] }
impl.Bind(_web.operation("mcp")) {
    code = [impl.symbol("Site::serve_mcp"), impl.symbol("Site::handle"), impl.symbol("handle",file="src/dashboard/mcp.rs"), impl.symbol("call",file="src/dashboard/mcp/tools.rs"), impl.symbol("Workspace::invoke"), impl.file("skills/herdrd/SKILL.md")]
}
impl.Bind(_web.operation("sso")) {
    code = [impl.symbol("Gateway::verify"), impl.symbol("Gateway::key"), impl.symbol("Site::handle"), impl.symbol("Site::workspace"), impl.file("web/App.tsx")]
}
impl.Bind(_web.operation("claims")) { code = [impl.symbol("claims",file="src/dashboard/sso.rs")] }
impl.Bind(_templates.operation("manage")) {
    code = [impl.symbol("manage",file="src/templates.rs"), impl.symbol("check_content",file="src/templates.rs"), impl.file("web/Templates.tsx")]
}
impl.Bind(_templates.operation("diff")) { code = [impl.symbol("diff",file="src/templates.rs")] }
impl.Bind(_templates.operation("sync")) {
    code = [impl.symbol("sync",file="src/templates.rs"), impl.symbol("reconcile",file="src/templates.rs")]
}
impl.Bind(_app.operation("maintenance")) { code = [impl.symbol("maintain",file="src/update.rs"), impl.symbol("environment",file="src/daemon.rs")] }
impl.Bind(_installer.operation("install")) { code = [impl.symbol("core",file="src/update.rs"), impl.file("install.ps1"), impl.file("install.sh")] }
impl.Bind(_installer.operation("select")) { code = [impl.symbol("select",file="src/update.rs")] }
impl.Bind(_installer.operation("update")) { code = [impl.symbol("update",file="src/update.rs"), impl.symbol("stage",file="src/update.rs"), impl.file("web/Update.tsx")] }
impl.Bind(ref.requirement("mcp")) {
    verified_by = [impl.symbol("mcp_binds_the_token_and_call_to_one_header_set", purpose="Rejects cookie fallback, duplicate credentials and mismatched tool names including encoded headers."),
        impl.symbol("private_mcp_is_exclusive_to_its_listener", purpose="Confirms only the dedicated port serves authenticated discovery and that it refuses dashboard requests.")]
}
impl.Bind(ref.requirement("sso")) {
    verified_by = [impl.symbol("signed_subjects_are_bound_to_the_configured_gateway",purpose="Checks signed subject isolation, expiry, audience and rejection of mixed login configuration.")]
}
impl.Bind(ref.requirement("templates")) {
    verified_by = [impl.symbol("server_wins_but_unmanaged_templates_survive",purpose="Replaces preexisting and edited files, removes a managed template and retains an unrelated one."),
        impl.symbol("unused_template_link_needs_no_sync", purpose="An empty unmanaged library leaves a linked directory healthy but sync will not write through it.")]
}
impl.Bind(ref.requirement("maintenance")) {
    verified_by = [impl.symbol("stable_core_selection_never_forces_a_generation_or_downgrade",purpose="Selects a platform release and rejects incompatible generation changes and downgrades.")]
}
