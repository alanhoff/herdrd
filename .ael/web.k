import ael
import ael.impl
import ael.ref

ael.Requirement("web_development") {
    title = "Web development"
    statement = "Developers can run and package the Native Shell web client from the repository root without building the daemon."
}

ael.Requirement("dashboard") {
    title = "Opt-in dashboard"
    statement = "A top-level dashboard mapping enables the bundled dark-only dashboard at /dashboard on the existing HTTPS server. Omission or the connect role exposes no dashboard. Require auth: false, username and password, or signed SSO exclusively."
    description = "Operate: the operator signs in with two labeled fields and one primary action in the existing dark Native Shell layout. Use default theme tokens, masked password entry, keyboard submission, focus and press feedback, inline errors and a busy state. Offer sign out only for an authenticated session."
}

ael.Requirement("dashboard_operations") {
    title = "Manage the server from the browser"
    statement = "List real online, offline and revoked machines. Show endpoint identity and heartbeat, issue expiring name-bound invites with a copyable connect command, confirm permanent revocation by full endpoint ID and inspect live server health. Allow a named hub to ping authorized online peers."
    description = "Operate: open on Machines with a searchable roster, compact status and a primary Invite machine action. Keep Health in the same navigation with room for future views. Preserve the dark Native Shell controls and sign-in. Keep field hints at 4.5:1 contrast or higher. On small screens keep identity and state in each row and move secondary fields to details. Refresh every ten seconds without losing keyboard focus or the selection by ID. Keep commands and endpoint IDs selectable when clipboard access is unavailable. Use native focus, press feedback and dialog transitions, not page-load animation."
}

ael.Component("web") {
    title = "Native Shell dashboard"
    statement = "Serve the embedded Native Shell client and sessions. Dispatch a fixed set of operator actions in process without exposing the local IPC protocol or mesh credentials."
    description = "Run herdrd server with dashboard enabled for the full application. Run nsh package --target web to build .nsh/out/herdrd/."
    uses = [ref.component("config"), ref.component("admin"), ref.component("registry"), ref.component("roster"), ref.component("templates"), ref.component("installer")]
    implements = [ref.interface("browser_stream"), ref.interface("mcp")]
    preserves = [ref.invariant("identity"), ref.invariant("browser_no_replay")]
    satisfies = [ref.requirement("web_development"), ref.requirement("dashboard"), ref.requirement("dashboard_operations"), ref.requirement("browser_design"), ref.requirement("operator_guide")]
}

ael.Operation(ref.component("web"), "serve") {
    title = "Serve dashboard"
    statement = "Serve the shell and assets under /dashboard. Require a valid password session or verified SSO identity for operator data and actions unless dashboard.auth is explicitly false. False grants full dashboard access to everyone who can reach it."
    description = "Only password mode exposes /dashboard/api/session. POST accepts Basic credentials over TLS, independent of relay bearer tokens. Throttle failed attempts without identifying the wrong field. Issue a random HttpOnly, Secure, SameSite=Strict cookie scoped to the dashboard API, check expiry on the server and revoke it on DELETE. SSO checks signed assertions instead, including assets and upgrades. Do not cache API responses."
    effects = ["io"]
    calls = [ref.component("admin").operation("dispatch"), ref.component("web").operation("control"), ref.component("web").operation("view"), ref.component("web").operation("transfer"), ref.component("web").operation("sso"), ref.component("installer").operation("update")]
    satisfies = [ref.requirement("dashboard"), ref.requirement("dashboard_operations")]
}

ael.Decision("dashboard_operator") {
    title = "Use the live operator behind fixed dashboard routes"
    statement = "GET state shares status and members with the CLI. POST invite, revoke and ping require action-specific request headers and use the existing operator checks. Issue a token only in the uncached invite response. Build the connect command from the configured HTTPS origin, validated name and one-use token. Keep the token out of URLs, logs and persistent browser storage."
    rationale = "The live operator owns health and membership, including active-server and access policy decisions. Async HTTPS dispatch lets Hyper keep driving request bodies and relay upgrades while awaiting actions."
    description = """POST /dashboard/api/templates takes {action: list|get|put|remove, name?: string, content?: string}. POST /dashboard/api/update takes {} for this server. Both work on named and unnamed servers. Require application/json and the exact browser Origin (dashboard.origin or the public server HTTPS origin) before reading either request or producing effects, otherwise 403. Bound JSON bodies to 1 MiB and template text to 64 KiB. Return uncached JSON results or errors. A remote update uses the action stream with a pinned peer and the literal shell line herdrd update, without caller-supplied arguments or template expansion.
Only the named active hub offers typed, explicitly targeted hc actions including launching programs and bounded commands. Require deliberate shell interpretation. Disabling sign-in grants full execution and file access. Relay, discovery and tunnel handlers never execute user commands."""
    rejected_alternatives = { generic_rpc = "An arbitrary RPC or IPC proxy would expose unrelated commands and bypass per-target policy.", mock_roster = "Machine actions and health must reflect the running installation." }
    motivated_by = [ref.requirement("dashboard_operations"), ref.requirement("devices"), ref.requirement("diagnostics")]
    governs = [ref.component("web")]
}

ael.Decision("dashboard_sessions") {
    title = "Keep dashboard sessions in memory"
    statement = "In password mode an opaque browser cookie identifies an eight-hour server-side session. Signed gateway requests expire with their assertion. Expire on the earlier of wall and monotonic deadlines, including sleep. Stopping the dashboard discards all sessions."
    description = "The hub and configured operator identity own receipts and manifests independently of session tokens. Sign-in disabled means one distinct shared owner. Recheck authority on every lookup and resume; never inherit jobs across a principal, authentication mode or hub change."
    rationale = "Server-side sessions support sign-out and credential changes without persistent storage or credentials in browser storage. SSO clients instead depend on their upstream gateway for sign-in and sign-out."
    rejected_alternatives = { separate_listener = "The operator wants one hostname, port and certificate.", client_only = "A client-only screen would leave the dashboard content public." }
    motivated_by = [ref.requirement("dashboard")]
    governs = [ref.component("web")]
}

ael.Decision("web_toolchain") {
    title = "Embed the dashboard"
    statement = "Embed the same Native Shell web package in each herdrd executable. Cargo packages it locally; release builds use the current run's dashboard artifact."
    description = "Package the tab icon under /dashboard/ and allow page zoom. The listener root belongs to the relay. Use a browser-only Rust/WASM extension for File slices, disk-backed saves, drops, notifications and tab-scoped reconnect references. Provide wasm32-unknown-unknown, clang, llvm-ar and matching wasm-bindgen in source, Docker and release builds. In CI package once on Linux with a checksum-pinned wasm-bindgen CLI. Cache the extension runtime by source, toolchain and lock inputs, then bundle the current web sources. Pass the extracted site to Cargo via HERDRD_DASHBOARD_DIR. Source and Docker builds still invoke nsh themselves. No data or credentials in reconnect references."
    rationale = "NSH 0.11.1 whole-file APIs do not provide bounded file slices or tab isolation. The web target is platform independent. Compiling the same site on six hosts put a 3 min 14 s tool installation and a 20 min 05 s build on the Windows critical path. Separate native compilation from browser checks so failed tests no longer discard the Rust dependency cache. Source builds pay the toolchain cost; deployed services need neither another web server nor an assets directory."
    motivated_by = [ref.requirement("web_development"), ref.requirement("dashboard"), ref.constraint("distribution")]
    governs = [ref.component("web")]
}

impl.Bind(ref.component("web")) {
    owns = [impl.glob("web/**"), impl.glob("build.rs"), impl.glob("src/dashboard.rs"), impl.glob("src/dashboard/**"), impl.glob("ext/herdr-browser/src/**")]
    code = [impl.file("nsh.json"), impl.file("web/App.tsx"), impl.file("web/Dashboard.tsx"), impl.file("web/Machines.tsx"), impl.file("web/MachineDialogs.tsx"), impl.file("web/Health.tsx"), impl.file("build.rs")]
}
impl.Bind(ref.component("web").operation("serve")) { code = [impl.file("src/dashboard.rs")] }

_web = ref.component("web")
_reg = ref.component("registry")
_stream = ref.interface("browser_stream")
_safe = [ref.invariant("browser_no_replay"), ref.invariant("identity")]

ael.Requirement("browser_programs") {
    title = "Machine-scoped programs"
    statement = "Operators inspect and control programs and execute bounded commands only on the selected authorized machine."
    description = "List live and finished programs per binding. Reconcile a lost launch by operation label, including pending spawns. A missing match never justifies a retry. Quick execution has no terminal."
}
ael.Measure("browser_delay") {
    title = "Browser recovery timing"
    statement = "Each workload measures elapsed seconds between its triggering event and the specified dashboard response."
    unit = "s"
    scope = [_web]
}
ael.Requirement("browser_terminal") {
    title = "Live terminal access"
    statement = "Operators attach, observe, send input and recover a surviving terminal without starting another program. Opening the terminal view or attaching must not flash a cleared screen or reflow the grid when input becomes available."
    description = "Probe idle streams every 10 s. Detect a silent control stream after 20 s. Independently freeze interactive input after 2 s without fresh evidence; reconnect silent Observe streams after 20 s. The foreground Chromium measurement allows the 500 ms polling tick and 1 s for browser scheduling and observation (under 21.5 s total). Report elapsed time separately from the 90 s mesh window."
    bounds = [
        ael.Bound { measure = ref.measure("browser_delay"), op = "<=", limit = 20, workload = "Silent loss to foreground stale state, excluding scheduler delay" }
        ael.Bound { measure = ref.measure("browser_delay"), op = "<=", limit = 30, workload = "Restored connectivity, authorization and peer health to fresh Observe paint or specific failure" }
    ]
}
ael.Requirement("browser_files") {
    title = "Verified file transfers"
    statement = "Operators browse folders, preview and edit files, rename or delete files and folders, and transfer files between browsers and machines with verified resumable progress."
    description = "Support directory navigation, paged inert text, raster images, JSON, Markdown and log previews. Use a unique nonempty original as file.edit precondition and show conflicts with diffs. Stage new files and Save as without clobbering; require explicit confirmation for unconditional replacement. Handle picker, drop, download, hub-mediated copies and temporary terminal puts without typing the path. Keep a selection in one machine and folder, including across pages. Let operators rename one item, confirm permanent recursive deletion by machine and name, download one ZIP or copy a selection including nested and empty folders to another machine. Report partial results. Do not replace a different entry during rename. Report verified progress. Partial files are never the requested destination."
}
ael.Requirement("browser_workflows") {
    title = "Agents and workflows"
    statement = "Operators manage agents, monitor events, reuse presets and review multi-machine actions independently per target."
    description = "Use templates in the selected machine context and report first delivery. Never answer blocked prompts automatically. Keep progress, turns, relationships and attention visible. Surface readiness, monitoring gaps and opt-in notifications once per transition. Save only operator-reviewed non-secret presets, favorites and notes under the versioned herdrd-dashboard document on each core. Preview every target and the exact command before multi-machine launch, show outcomes separately and retry only selected known failures."
}
ael.Requirement("browser_design") {
    title = "Reviewed operator interface"
    statement = "Impeccable guides and reviews responsive Native Shell workflows including disconnection, recovery and partial failure. When sign-in is off the shared navigation explicitly warns that everyone has full access."
    description = """Operate: extend the existing dark Native Shell workspace for the administrator who opens Machines, chooses a build node, runs once, detaches, recovers after signal loss and downloads an artifact. Preserve Machines and Health. Use the same target chooser and endpoint identity in global Programs and Files and machine detail. Give the terminal the working area. Keep Agents and Activity adjacent, keep destructive actions outside typing controls. One clear primary action per context. Reuse the existing mark, monochrome hierarchy, status tones and native focus ring. Use fixed-width type for literal paths, addresses, bytes and commands. Keep the qualified terminal address in the program dialog heading and in destructive confirmations, not in a duplicate row immediately below the heading.
    On narrow screens collapse navigation, not identity or recovery state. Wrap file actions inside the pane: at 320 px the selected-items row clipped Clear. Show a shared source path once rather than repeating it for every file in a copy. Keep labels readable at 320 px, keyboard and IME usable, targets reachable and secondary detail on demand. Group the terminal keys so Enter stays in view, inset text from the terminal edge and reset the main pane to the top on section changes, not roster refreshes. Expose main and navigation landmarks and label missing facts as unknown. Open transfer progress on start or resume; fold completed work when returning to Files so history does not obscure the directory. Normal text and field hints require 4.5:1 contrast. Motion inventory: native hover, focus, press and selected feedback; native dialog opening and dismissal with focus return; immediate pane and target changes, status text, progress and terminal paint without entrance motion. Preserve reduced motion. Shape each slice and obtain a scoped Impeccable ship verdict on real packaged views. Visual review does not replace browser evidence."""
}
ael.Requirement("browser_e2e") {
    title = "Browser acceptance evidence"
    statement = "Chromium exercises every shipped workflow and failure case against isolated peers with independently observed effects."
    description = """B01 · Access: Omitted dashboard, connect role, valid/invalid login, throttling, refresh, expiry, logout, restart, foreign Origin and stale sockets. Repeat with auth: false. No disabled routes or unauthorized data. Live access ends with the session. With sign-in off, the network has full access and the UI says so.
    B02 · Enrollment: Search, filter, inspect, copy ID, generate each duration, copy and use an invite, attempt reuse and expiry, cancel then confirm revocation. Real membership changes once. Revoked identity stays blocked after restart. Shared and standby roles show no invalid controls.
    B03 · Targeting: Switch between the hub and two peers with equal terminal numbers. Deny one direction, introduce a manual collision and race managed removal/re-addition under the same name during dispatch. The original endpoint receives the action once or it fails closed. No work reaches its replacement, an unrelated registration or a local fallback.
    B04 · Machines and Health: Inspect role, enrollment, relay, QAD, path, latency, uptime and metrics. Ping or deny it. Interrupt only the hc line with a terminal open. Reconnect. Compare logout-persistence indicators with a real account logout in the lab. Mesh and core states differ correctly. Programs stay visible but stale while disconnected, input freezes and the old viewer closes. Reported persistence agrees with actual survival or is explicitly unknown.
    B05 · Programs: Run with literal arguments, cwd, environment, name and labels. Add, change and remove labels on a live program. Filter live/finished lists. Inspect a terminal started outside the dashboard. Exact target, argument boundaries, environment effect, directory and foreground process. Filters react to label changes. Sensitive values are not in hub CLI arguments.
    B06 · Lifecycle: Interrupt cooperative and unresponsive programs, confirm termination, toggle keep, simulate loss, remove a finished record and run again. No interrupt escalation. Kill is final. A replacement shell is not labeled as the original process. Rerun creates one new address.
    B07 · Quick execution: A 15 s command with structured stdin while another action runs, nonzero exit, stderr, signal, timeout, truncation and lost final reply. Result survives the listener's 10 s establishment window. Show correct facts or uncertainty, never an attach button or automatic second execution.
    B08 · Terminal: Shell, existing peer terminal, tabs, detach, full-screen ANSI, split Unicode, resize, history, clipboard, IME and reload. Reconnect a sleeping phone while a laptop controls the program. Same program, correct paint and grid. Leave and return to a shell that has printed more than 500 lines, then take control. The available history appears once. No replay or blank screen between live frames. The laptop's size stays unchanged until explicit Take control on the phone.
    B09 · Inputs: Alternate fast typing and mobile Tab, arrows in both cursor modes, Enter, Esc, Ctrl+C/D and paste. Test pending sends separately. Search history from Observe with a full-screen input recorder; try sending or resizing, then take control. Ordered bytes once; waiting state for deferred sends. Observer generates no keys, scroll events, replies or resize. Only fresh input after takeover reaches the program.
    B10 · Files: Browse, drag files into Files, preview images/text/Markdown/JSON/logs and edit. Change matching text between read and save. Exercise empty files, ambiguous matches, permissions, symlinks and invalid paths. Correct path and contents. Concurrent overlapping change prompts comparison, no blind save, unintended destination or active markup. Verify file and folder renames, non-overwriting collisions, cancelled and confirmed deletion, a mixed ZIP, and a cross-machine copy including empty folders. Select a filtered page on a narrow screen with every action in bounds, queue more files than the simultaneous limit, and refuse to delete a replaced entry.
    B11 · Transfers: Picker and drop, upload, download, hub-mediated copy and terminal drop. Exercise zero and one byte, chunk and hc limits ±1 byte, exact multiples, binary content, 100 MB and executable copies. Independent length and whole-file hashes match. Copied executable runs with intended permissions on supported targets. No automatic path typing. Bounded memory and correct progress.
    B12 · Recovery: Pause, resume, cancel, reload, expire a session, sign in again and restart the hub mid-copy. Repeat restart with auth off and an unreadable neighboring record. Keep valid jobs available without modifying the unreadable entry. Lose final acknowledgement, corrupt a range, change source, fill disk, revoke a peer. Interrupt verification taking over 60 s in total. Race creation just before publish for cancel, keep both and replace. Only the authorized owner resumes verified ranges. No single unbounded exec. Conflicts preserve the competing file absent explicit overwrite. No duplicate bytes, partial final file, silent permission loss or unrelated cleanup.
    B13 · Agents: Launch a template and task, watch parent/child and state changes, send a follow-up, inspect a blocked prompt, interrupt and handle failed first delivery. Correct agent receives the task once. No forced answer, silent resend or false “done” state.
    B14 · Activity: Filter events, wait for readiness, trigger exit/error, grant or deny notifications, miss events, reconnect and restart hc. One record per terminal, current status, no repeated notifications or false readiness. Sequence baseline resets after restart.
    B15 · Workflows: Reopen favorites, presets, notes and project data. Race two edits. Launch on three targets with one failure and retry only it. Distinguish a rejected launch from an uncertain one. Recover a failed status lookup without relaunching. Version conflicts surface. No stored secrets. Correct per-target results and one execution on each successful machine.
    B16 · Responsive UX: Complete the main workflow by keyboard and on a narrow touch screen. Exercise focus, zoom, long labels, banners and mobile keyboard. No unreachable action, clipped confirmation or retargeting. Focus and selection survive roster refresh. Capture Impeccable evidence after the core reports its new grid and output is painted.
    B17 · Operator surfaces: In the disposable hub compare dashboard edits with the library seen through MCP and actual hc files on the peers. Include conflicting local content, an unrelated file and deletion while offline. Distinguish server and peer upgrades by the reported versions and peer terminal. With signed gateway identity open the dashboard and Programs, reject unsigned headers and cross-origin writes, and verify password sign-in is absent.
    Exercise Chromium, including packaged 100 MB upload and download in slice 0. Run only scoped cases on the current host locally. In CI/CD cover B08-B09 per hub OS and B08-B12 per peer OS on Linux, macOS and Windows. Run the native cases once per OS, using the x64 GNU build for Linux rather than repeating on every archive target. Prove actual holds, drops, lost replies, isolation, failover and saturation. Compare target, execution counts, captured input and file digests. Record gaps rather than infer passes."""
}
ael.Invariant("browser_no_replay") {
    title = "No implicit resubmission"
    category = "safety"
    scope = [_web]
    statement = "A stale viewer cannot send input, change targets or repeat an uncertain command during reconnection."
    description = "Issue viewer tokens every second. At hub handoff reject expired tokens, old generations, duplicate or unordered batches. On expiry or a gap freeze trailing input including Enter. Already handed-off bytes cannot be recalled."
    bounds = [ael.Bound { measure = ref.measure("browser_delay"), op = "<=", limit = 2, workload = "Hub monotonic time from token issue to interactive input acceptance" }]
    assumes = [ref.assumption("registry_writer")]
}
ael.Interface("browser_stream") {
    title = "Dashboard action stream"
    mechanism = "stream"
    statement = "The dashboard accepts only authorized, typed actions and bounded streams from the permitted browser origin."
    description = """GET /dashboard/api/stream validates exact HTTPS Origin, upgrade and session policy before 101. Handle work only after handoff. Separate control and events from viewer and bulk connections. The first JSON object selects the stream. Correlate finite JSON actions by ID, target endpoint and core. Return a receipt, result or scoped error. Reject unknown methods, malformed or oversized messages. Send raw PTY output and bounded file chunks as binary frames. Label input with viewer generation, freshness token and batch sequence. Acknowledge consumed output; cap queues and terminate lagging viewers for a fresh paint.
    Recheck access per action and close affected streams on loss. Ignore stale replies. No credentials, paths, keys, file or command payloads in logs or URLs. Drop unsent input and clear protected content on sign-out. Stop and reap PTY viewers on detach without killing programs. Bound children by call deadlines and hub shutdown. Retain an authorized quick execution through browser-only loss. Rebuild event baselines on missed notifications; filter every list and event on the hub.
    A pending reply carries pending:true. Errors carry display text and uncertain:true when the effect cannot be established. Keep that flag in the receipt. A missing receipt after restart is also uncertain. Never infer certainty from a translated message or treat a failed lookup as proof of failed execution."""
    delivery = "Ordered per connection. Reconnect by lookup, never by automatic resubmission."
    preserves = _safe
}
ael.State(_reg, "bindings") {
    title = "Observed machine bindings"
    form = "model"
    persistence = "memory"
    concurrency = "mutex"
    statement = "The registry binds a managed name to its endpoint, exact wrapper target, connected core, line state and generation."
    description = "List at 3 s intervals even while a different name is changing. Expire an observation after 7 s without a refresh. A 10 s tunnel setup or a registry command lasting up to 25 s must not itself expire healthy lines. Failed listings are stale. Line loss, replacement or policy withdrawal invalidates old viewers independently of hc redial."
    preserves = [ref.invariant("identity")]
}
ael.Operation(_reg, "pin") {
    title = "Pin dispatch target"
    statement = "The worker validates and pins a current authorized binding against managed name reuse during dispatch."
    description = "Validate the latest route, direction and exact endpoint as well as ownership and line generation. Only the explicitly selected local endpoint of the current active named hub can omit the remote wrapper; verify its local core directly. Share a per-name guard with sync until the request cannot resolve a replacement. Never hold a global lock across I/O or delay tunnel revocation."
    reads = [_reg.state("bindings"), ref.component("discovery").state("routes")]
    errors = { Changed = "Reject stale, conflicting, unauthorized or unknown bindings without local fallback." }
    preserves = [ref.invariant("identity")]
}
ael.State(_web, "receipts") {
    title = "Operation receipts"
    form = "store"
    persistence = "memory"
    concurrency = "single_owner"
    statement = "The hub records a bounded receipt before dispatch for each owner, operation ID, action, exact target and request."
    description = "Return the prior receipt for an identical submission and reject ID reuse with different data. After loss, reconcile current facts or report outcome unknown. Never persist raw input."
    preserves = _safe
}
ael.State(_web, "transfers") {
    title = "Transfer checkpoints"
    form = "store"
    persistence = "disk"
    concurrency = "single_owner"
    statement = "The original hub durably records verified byte ranges and publication state for each authorized owner's transfer."
    description = "Atomically persist endpoints, source version, size, paths, staging identity, range size, conflict choice, verified offsets and digests, phase and expiry under a private hub/principal directory. Show an unreadable record as blocked without exposing paths, deleting it or blocking other records. Limit active transfers to four with one outstanding range each. Pause on session expiry and stop on logout. Coalesce completed jobs in one queue reply into at most one folder refresh. Initial history is not a new publication. On reconnection, 26 jobs triggered concurrent directory reads that exhausted both the hub and hc. Refresh the queue after an uncertain start so a provisional job is visible. Resume explicitly after checking owner, both endpoints, source and staging. Expire after seven days without progress. Clean only owned staging under current authorization; report deferred cleanup."
    preserves = _safe
}
ael.Operation(_web, "control") {
    title = "Control programs"
    statement = "Resolve an authorized endpoint and perform one explicit operator action through the named hub's core."
    description = "Use structured local hc connect requests, not command-line payloads. Verify the returned machine listing against the pinned line before treating absence as authoritative. Keep events separate. Reconcile by receipt or a unique launch label after connection loss, never repeat a launch, send, prompt or interrupt. Bind viewers to a browser workspace for send exclusion, not for authorization. Only the interactive viewer may request live history beyond the visible screen. After handoff classify hc unavailable, missing or malformed replies, an invalidated binding or a deadline as uncertain. For multi-machine runs offer explicit retry of a definite rejection. When a known terminal's refresh fails, retry only its status and output, never its launch. Keep the uncertain operation for Check outcomes, look up the original launch label on the same core and disable resubmission of an uncertain launch from the same dialog."
    interface = _stream
    calls = [_reg.operation("pin")]
    reads = [_web.state("receipts")]
    writes = [_web.state("receipts")]
    preserves = _safe
    effects = ["io"]
    satisfies = [ref.requirement("browser_programs"), ref.requirement("browser_workflows")]
}
ael.Operation(_web, "view") {
    title = "View a terminal"
    statement = "The authorized viewer reconnects to the same terminal in Observe without taking control or changing its size."
    description = "Use hc attach in a sized PTY. On Windows restore the running hub's PATH before the PTY resolves hc. The PTY library takes PATH from the registry, which misses process-local installations and can select a different core from hc connect. Measure the intended mode's layout before attaching. Enabling input must not add rows of controls or send a redundant resize. Preserve the prior picture until fresh display data: console setup is not a screen. On attach, return or takeover, clear only scrollback (ED 3) with the first repaint. hc resends up to 500 lines before drawing the main screen. Combine the opening burst from the local PTY into one WebSocket message, up to one display interval (16 ms) or the output window. Stream subsequent output normally. Complete the Windows host console cursor handshake locally before attaching; never forward it or a reply to the remote program. Wait for hc to accept the attachment before granting input, not the first byte of host console initialization. Observe rejects input, deep history reads and resize. Let the user pan a remote grid larger than the viewport: after detach the headless grid may be 200 by 120, scrolling a full-screen redraw off a small emulator. When Observe needs a larger grid, wait for Native Shell's resize notification before opening its stream. An immediate Windows repaint arrived with READY present at the core and on the wire but missing from the display after both outages. Do not use a fixed delay or send a resize to the peer. Explicit takeover opens interactive mode with local dimensions. Order typing, paste and mode-aware key-bar input on one stream; reserve deferred sends for detached programs. Provide keyboard detach without typing into the program. For explicit temporary attachments use a separate bounded upload to terminal.put (at most 8 MB). Return the path but never paste or submit it. Track the local attach child independently of its writer. Cancellation must terminate and reap it even if PTY input is backpressured; never kill the managed program on detach. Wait for that child to exit before releasing the writer. On Unix the PTY writer sends newline and EOF on drop; an early drop reached a live shell during B08 and made it exit. Detaching or losing a viewer must send no additional bytes. Treat reader EOF as the end of display bytes, not proof of success. Check the PTY worker outcome before reporting a normal end so a stale queued input is reported as interrupted."
    interface = _stream
    calls = [_reg.operation("pin")]
    preserves = _safe
    effects = ["io"]
    satisfies = [ref.requirement("browser_terminal")]
}
ael.Operation(_web, "transfer") {
    title = "Move file data"
    statement = "The hub moves bounded ranges between authorized endpoints and acknowledges only flushed, verified, checkpointed bytes."
    description = "Start with one 1 MiB range per job. Each binary range is paired with transfer ID, offset, byte length and SHA-256. Reject gaps and digest mismatches. Return the prior acknowledgement for the same verified range, conflict on changed data. Acknowledge the next confirmed offset only after flushing, checking the bytes and persisting progress. File utility calls have a 90 s machine deadline and a 105 s hub wait, within the 600 s core limit. On a ZIP timeout tell the operator to cancel the unfinished job and select fewer items. Retry only missing ranges after reconciliation. Use original unique text for conditional file edits. Use typed failures: pause on interruption or uncertain delivery, keep publication pending until reconciled, distinguish file conflicts from ordinary I/O failures. Prepare a ZIP on the source as a private, versioned transfer source. Record its random ownership token before invoking the utility. Reuse the verified download path and release that archive after staging, cancellation or expiry. For a selection copied to another machine, recreate folders and dispatch individual file jobs within the existing concurrency limit. Cancel and expire by checking only the owned staging entry, never the current contents of the published file."
    interface = _stream
    calls = [_reg.operation("pin")]
    reads = [_web.state("transfers"), _web.state("receipts")]
    writes = [_web.state("transfers"), _web.state("receipts")]
    preserves = _safe
    effects = ["io"]
    satisfies = [ref.requirement("browser_files")]
}
ael.Decision("browser_hc_client") {
    title = "Use the named hub"
    statement = "The browser requests explicit dashboard actions while the named hub delegates execution and terminal semantics to hc."
    rationale = "The hub already has authorized machine routes. Recovery can replace a viewer without recreating the user's job."
    description = "Use a local hc connect child for plain JSON-RPC 2.0 messages, one per line after checking hello. Use an independent subscription for events and a separate hc attach PTY for each viewer. The same tab keeps its emulator while away. Each attach supplies a new history snapshot, not a continuation of the old one. Favor the latest snapshot over guessing how many old lines overlap. Group its initial PTY reads at the hub rather than guessing network gaps or parsing arbitrary program output. The small initial delay avoids presenting the scrollback as the live screen. An exceptional repaint larger or slower than the local batch may still span messages. Never accept a browser-supplied method or address prefix. Only an explicitly selected local endpoint may omit on. Verify peer identity and permission against the latest roster and owned generation, before and during use. Refresh connected facts rather than treating the events stream as a registry."
    rejected_alternatives = { error_text = "An unavailable peer can lose a reply after acting. The hc message is for display; it does not classify delivery.", generic_proxy = "Exposes unrelated core methods and bypasses dashboard targeting.", polling = "Screen reads cannot carry live interactive terminal streams." }
    motivated_by = [ref.constraint("pinned_core"), ref.requirement("server_roles"), ref.requirement("direction")]
    governs = [_web.operation("control"), _web.operation("view"), _web.operation("transfer")]
}
ael.Flow("browser_reconnect") {
    title = "Recover the viewer"
    mode = "recovery"
    trigger = "Stream loss, stale liveness or tab wake"
    recovers = [_web.operation("view")]
    statement = "Recovery reconstructs authorized views from current core facts and never treats an unknown outcome as a failed action."
    description = "Allow one reconnect at a time with jittered backoff from 0.5 to 15 s. Mark disconnected rows stale until an authoritative connected listing or removal confirms absence. Keep the last screen through setup, then replace the picture and available scrollback just as on first attach. Show the interruption reason with the last screen time, then clear the connectivity warning on successful reattach. Keep input rejection visible through Observe until explicit takeover, whether the browser rejected the input locally or the hub stopped a stale queued batch. Stop on explicit detach, finished terminal, expiry, denial or revocation. On lost access clear protected content and references."
    steps = ["Freeze input and discard unsent keys.", "Reauthorize and repin the original target.", "On denial or identity replacement, remove that target's workflow output and selection and close any affected review. Late replies cannot repopulate removed entries. Preserve stale rows on mere disconnection.", "Refresh per-machine facts and look up receipts.", "Reopen a surviving terminal with hc attach --observe or show its actual state."]
    preserves = [ref.invariant("browser_no_replay"), ref.invariant("no_replay"), ref.invariant("identity")]
    satisfies = [ref.requirement("browser_terminal"), ref.requirement("browser_programs")]
}
ael.Decision("browser_transfer") {
    title = "Stage bounded ranges"
    statement = "The dashboard coordinates verified ranges through hc instead of treating a terminal upload as durable storage."
    rationale = "Whole-file limits and connection-scoped puts cannot resume arbitrary binary files after a dropped connection."
    description = """Use hc machine.exec with fixed argv for a single local filesystem operation in the shipped herdrd executable on the selected machine. Pass paths and bytes through stdin, never shell interpolation. Match the core's HOME for relative paths and breadcrumbs even when Windows refreshes USERPROFILE. Require the local utility capability before accepting transfers. Bound each call below the 8 MB input/output and 600 s timeout limits. No additional listener, daemon or mesh transport.
    Verify stable identity, offsets, length, SHA-256 and destination bytes after flush. Track partial verification per range. Stage privately beside the destination, refuse substituted staging files, set safe modes before exclusive publication, require consent to replace, and reconcile identity after a lost acknowledgement. On Windows create with a protected user and SYSTEM DACL, flush with a writable handle and use ReplaceFile for explicit replacement to retain the existing ACL. Reconcile by volume and file ID, not creation time: replacement can inherit the old timestamp. Cancel or expire only owned staging. Machine copies run on the hub; browser jobs need reselected sources or proven local partials. Terminal puts are not durable jobs.
    Persist a private random claim in a provisional manifest before creating staging. Write the claim into the new empty stage. If the reply is lost, recover on explicit resume or discard only after verifying the claim. Persist file identity before truncating the marker and writing any payload. The extra checkpoint avoids an untracked file without trusting the name alone. A crash before the full claim is written can leave an unprovable stage. Report the conflict instead of deleting a possibly unrelated file.
    Use a source-local ZIP writer and the standard transfer queue instead of accumulating file bodies in the browser or sending shell commands. This costs temporary disk space on the source. Interruptions before the archive is ready require cancellation and a new selection. From that point the verified download can resume; cleanup after a completed download must not revert the staged result. Reject symbolic links and special entries rather than following them into unrelated data. Reject non-UTF-8 names, backslashes and colons in ZIP path components so a downloaded archive cannot introduce alternate separators or drive paths. Keep ordinary machine copies as files: the operator should not need to extract a remote archive."""
    rejected_alternatives = { filename_only = "A substituted .part file is not proof of ownership.", append = "A lost acknowledgement can duplicate data.", whole_file = "Memory and request size grow with the file.", shell = "Parsing command output or interpolating paths breaks on host differences and arbitrary filenames." }
    motivated_by = [ref.requirement("browser_files")]
    governs = [_web.operation("transfer")]
}
ael.Flow("browser_transfer") {
    title = "Publish a verified file"
    mode = "pipeline"
    trigger = "An authorized upload, download, copy or explicit resume"
    statement = "A transfer advances only from proven destination progress for the same source and authorized endpoints."
    description = "Pause when browser data or permission is lost. A hub copy continues through browser loss only while authorized. Revocation stops work and forbids resume. Invalidate evidence on source or staging change. Reauthorize both endpoints before explicit same-owner resume. A rejected exclusive publication reports the OS error and whether the destination already exists. Only AlreadyExists denotes a name conflict. Other link failures are failed jobs. An uncertain publication keeps its publishing phase until reconciled."
    steps = ["Check owner, endpoints and source.", "Inspect or create private staging.", _web.operation("transfer"), "Verify exact coverage in checkpointed ranges and set final permissions.", "Publish without clobbering unless overwrite was confirmed. Reconcile a lost reply before further writes.", "Release owned staging."]
    preserves = [ref.invariant("identity"), ref.invariant("browser_no_replay")]
    satisfies = [ref.requirement("browser_files")]
}

ael.Operation(ref.component("proof"), "browser") {
    title = "Exercise browser workflows"
    statement = "The disposable browser lab compares real operator actions against independent peer observations through disconnects and restarts."
    description = """Use the embedded release with a scoped CA, Playwright and separate machine homes. Before queue implementation prove the 15 s structured request, real peer viewer attach, resize, detach, reattach and 100 MB upload and download in Chromium. Per slice record scoped Impeccable evidence at desktop, tablet, 390 and 320 px with focus, zoom, IME and reconnect. Observe fault onset and recovery independently. Never log credentials or personal data.
    Run only the relevant cases on the development host, one at a time. The default Chromium smoke selection covers a machine check, a peer terminal and files. Allow exact case selection. Keep cross-OS matrices in CI, not local development. Use one disposable Chromium profile and one worker per isolated lab. Bound the large-file test at 100,000,000 bytes. Run B08–B12 on the actual Linux x64 GNU, macOS and Windows release archives. Chromium took 13 min 48 s in one Windows lab. Split B08–B11 into two shards and the longer B12 cases into three, each on an isolated runner with one worker. Preserve the real 60 s outages, 100 MB round trip, platform checks and all 36 cases without duplicate execution. Do not publish if any shard fails. The lab owns the test process there because forced Windows process termination bypasses the server's cleanup. Remove profiles, generated files and lab processes on completion or interruption. For local POSIX runs, run the managed lab as a direct child of Playwright and stop if that parent exits: a terminated runner left the shell and its isolated mesh alive without a shutdown signal. When a Chromium run failed, Playwright reached its 30 s shutdown deadline with four detached lab cores still running. Give all daemons one shared shutdown deadline and stop their isolated cores before that deadline expires. For B04 log out only a disposable Compose login session, compare the core's report with the browser and observe the surviving PID. No logind means unknown, not a general promise of persistence.
    Keep both hc and herdr-core on each native release worker's PATH. Extract the pinned Windows core ZIP with the lab's Python runtime. Git Bash on the Windows worker has no unzip command. The Compose HTTPS endpoint can answer while the other containers still start. Require the lab's published state as well as the endpoint before opening a profile. Revoke a secondary batch target with prior output and another confirmation open; only authorized results may remain. In the isolated Linux lab, suspend the attach child, paste more than the PTY buffer and detach. Check child exit and program survival. Revoke publication permission after the final range to distinguish an I/O error from a name conflict.
    On Linux, advance only the test hub's private clock to expire a live session during a copy. Replace the clock file atomically: libfaketime terminated a test hub after observing an empty timestamp during a write. Without a private clock, end the same session from another tab. Both must pause the copy and require fresh login and explicit resume. Only the former exercises elapsed time; do not change the system clock or shorten production sessions.
    Detach an interactive viewer with unfinished input. Wait for the managed terminal to return to its headless size, then compare the raw input log and live state with the pre-detach values. A matching PID alone is insufficient: hc retains the PID after exit. In B09 hold the attach process until an already queued Enter loses freshness, then release the writer. Verify the rejected input warning survives Observe and no Enter reaches the program. Exercise local refusal before transmission as well.
    Cut the real bravo core line during a program launch, quick execution and agent start, with the browser still connected. Compare uncertain receipts, counts and launch labels after reconnect. Keep an alpha terminal interactive through a bravo registration delayed beyond 7 s. For B12 hold the isolated bravo bridge until the hub journals creation or publication. Stop the hub client before releasing the bridge. After the peer acts, drop the reply, recover the private claim and cancel after an in-place edit without touching the final file.
    Include the secondary controls in the operator walkthrough: explicit shell versus literal arguments, history after exit, outcome inspection and dismissal, folder navigation and creating a new file, saving a staged download again, keeping a draft, and removing favorites and presets. Compare results with the core and disk rather than counting enabled buttons. Wait for Upload to be enabled before dropping files: a cold lab exposed the button before the first folder listing arrived. Refresh the listing after changing permissions outside the dashboard. For B12 open the source listing after a hub restart with completed transfers saved. Count the directory requests when the queue reconnects. Do not hide a stalled list behind another refresh or a longer timeout.
    For Impeccable review include each changed workspace and additional packaged states from these same cases: denied access, running and finished execution, conflicting changes, transfer progress, pause and errors, blocked agents, failed delivery and event gaps. Use lab data only, never an active invite or the local shell prompt. Wait for dialog dismissal before reloading saved work: the B15 reload was aborted with the closing dialog still present.
    For a new shell and an existing terminal, compare the first viewer dimensions with the live grid and count any resize before a viewport change. Check terminal focus and the typed bytes sent after a resize against the live shell's output and an independent raw input recorder. Sample the visible shell across a return and Take control, checking the final line stays in view and no historical batch is painted. Compare numbered lines in loaded history for duplicates. Run B08 with a native shell on each OS. Use cmd /d on Windows to avoid profile effects. Git Bash displayed a truncated command in two of three post-resize trials despite the full browser frame sequence; the Windows raw recorder received the full input in all three matching trials. Do not replay a keystroke to compensate for shell behavior.
    Hold live-socket input for 5 s without closing it. Separately break the socket for 5 s and 60 s, sleep the device, change networks and reload. The hub rejects delayed batches and trailing Enter, even before the 20 s stale window. No replay of prior handoffs. The same surviving terminal reopens read-only.
    Drop a reply after a launch, prompt, exec, key, revoke or final chunk takes effect. Repeat across a hub restart. Independent markers show no duplicate side effects. Reconcile, resume verified ranges or show uncertainty.
    Run the UDP-only drill on a healthy mesh before disrupting all connectivity. Observe direct → relay → direct and check a terminal input while the UDP filter counts drops. A recovered viewer alone does not certify a usable relay path after total isolation. Isolate one peer with a viewer open, briefly and beyond the 30 s grace period. Disconnected rows are stale, not finished. The hub rejects input after invalidation. Record what hc does with bytes already handed off. Require control, a connected home relay and a direct path again before applying 5% loss and 100 ± 30 ms delay for 30 s. Other peers remain usable.
    Restart the core, lose a kept program, stop the active hub with UDP blocked, promote the standby and return the former leader. Before stopping the original hub, require a selected relay at the hub or the corresponding inbound connection on alpha, actual UDP drops and a fresh browser read of the surviving program after partition and packet loss. Separate sign-in from mesh recovery. Verify grants, revocation and identities. Check the promoted hub's queue even when collapsed. No silent job migration or replay.
    Flood a terminal, stall an observer and transfer a large file while using another terminal. Bounded queues, responsive input, no memory growth proportional to the file, and clean repaint or explicit disconnect for the slow viewer.

    B17, 2026-12-28, scoped manual observations on Linux during 0.3.0 development. Packaged dashboard, Chrome and hc 0.1.23 in four separate homes. A CLI template appeared on all machines. A dashboard edit replaced an edited peer file, retained personal.md and MCP removal reached an offline peer after reconnect. MCP discovery, skill, agent launch, terminal, exec, outcome, copy, conditional edit and workflow save used the live hub. A local HTTPS JWKS issuer with an RS256 assertion opened Machines and Programs without password controls. The password endpoint returned 404, an unsigned email header and foreign Origin returned 403. A signed same-origin library request returned 200.
    Health and a peer update showed current installations. With a template named herdrd, a peer update still exited 0 with the installed versions and no template. In a separate empty account doctor installed the verified core and created the login path. A waiting supervisor noticed executable replacement and requested restart. This did not change a live installation, register a system service, exercise a real Cloudflare account or demonstrate an upgrade from an earlier release.

    Release run 52284428838: 18 min 04 s with cold Native Shell and Windows dependency caches. The longest Chromium shard was 4 min 14 s. All Linux and macOS shards passed. Windows failed only on the two larger-grid Observe repaints. After gating the viewer on the resize event, Linux passed the 5 s outage, phone takeover and shell reattachment with no flashes across 223 frames.

    Review corrections, 2026-12-28, Linux, one Chromium worker and the packaged HTTPS dashboard. These are separate targeted observations on the affected builds, not a full-suite rerun.
    B01: the private clock expiry case passed with atomic timestamp replacement. B04: a delayed registration exceeded the 7 s binding limit while an alpha viewer kept control and delivered input after 7,875 ms. B05, B07 and B13: the previous build failed all three live line-loss cases. Each corrected case reported uncertainty, disabled resubmission and left one external marker. Both launches were found by their original label. Quick execution remained unknown.
    B08–B09: on first open of a shell and attachment to an existing recorder, the old view requested 127 by 36 twice, then 127 by 34. Both corrected runs sent one grid matching the live terminal before user resize. Focus, exact input and Observe takeover on an emulated phone passed. On a 640-line shell, prior reattachment and takeover showed 1,621 numbered rows for 619 unique lines with four frames missing the last line. The batched repaint showed 619 distinct lines in Observe, 527 distinct lines after takeover on the smaller grid and no missing or replayed lines in 128 sampled frames. Alternate screen and phone takeover also passed.
    B10–B11: mixed file and folder renames, refusal to overwrite, cancelled and confirmed deletion, a single ZIP and the machine copy passed. Extracted and copied trees matched the source including an empty folder and 1 MiB plus 13 binary bytes. Five filtered files exceeded the four simultaneous slots without losing a copy. A changed file survived deletion of its stale listing. Selection actions fit at 1366, 820, 390 and 320 px. Drop, direct machine copy, executable mode and temporary attachment passed.
    B12: lost staging and publication replies recovered by claim and cancellation preserved a later final-file edit. In a separate run a complete transfer and its digest survived restart beside malformed JSON. The queue flagged that record and left it intact. B15: the hub rejected an invalid launch before dispatch and one subsequent status lookup. After waiting for the first retry dialog to close, the focused test recovered by status polling. Explicit selective retry left execution counts at 1, 1 and 2. An isolated restart and sign-out sequence passed but did not reproduce the release failure. With 26 real prior copies, one queue reply exhausted the hub's 24 request permits and hc's 16 concurrent execs. Coalescing complete-job updates reduced the directory reads on reconnect to two, including initial load. The changed-source case then passed without an explicit refresh or extended wait. On macOS the old resume error satisfied the cancel assertion before discard replied. The focused Linux case passed after matching the failed cancel by request ID before restoring the original staging file. The authenticated owner-isolation case passed on Linux with peer links established after restart before checking the other account's upload and empty queue. The owner's scoped-test policy superseded a wider run in progress. CI results and platform evidence remain separate.

    Earlier build before these corrections, 2026-12-28, packaged HTTPS dashboard, Chromium and hc 0.1.23. These are historical measurements from disposable labs, not latency guarantees or evidence for later edits.
    B01–B03 Linux: omitted and unnamed modes, sign-in off, throttling, live logout, clock expiry, restart and foreign Origin passed. All invite lifetime choices, single use and revocation passed. B02 forced expiry by backdating the stored invitation expiry in the isolated lab. Reusing a revoked name during execution and upload put no work on the replacement. A manual collision stayed untouched. The same terminal number on three cores resolved separately.
    B04 Linux: the mesh remained online through independent core line loss. Health, ping, system facts and stale program recovery passed. A Compose PAM login ended on alpha: unchanged PID and input still worked. With no logind, the UI correctly reported Unknown.
    B05–B07 Linux: argument boundaries, environment, labels, external records, cooperative and ignored interrupts, kept shell replacement, kill, run again, removal, truncation, timeout, signal and stderr passed. Alpha replied after 15,339 ms with five concurrent replies. Each lost launch, exec, text and key result on charlie, with and without hub restart, had one original request and one observed effect.
    B08–B09 Linux: real PTY resize, detach, reload, two viewers, alternate screen, split UTF-8 and cursor changes, ordered input, clipboard and IME passed. The hub rejected input held for five seconds, duplicate sequence and trailing Enter. Observe repainted the same program 2,942 and 1,594 ms after 5 and 60 s outages (3 and 7 attempts). Silent control loss froze the view at 19,741 ms after two withheld replies. No observer input or resize reached the program. The PTY writer originally submitted a newline and EOF during B08 detach. After ordering cleanup, the native shell remained live and the raw recorder returned to its original grid with exactly the unfinished input and no trailing bytes.
    B10–B11 Linux: inert previews, conditional and conflicting edits, permissions, links, invalid paths, terminal files and executable peer copy passed. Both directions matched independent byte counts and SHA-256 from zero to 100,000,000 bytes including both limits ±1. During the largest transfer, 65 withheld display acknowledgements stalled bravo at 262,290 bytes; the viewer disconnected while charlie received fresh input in 132 ms. The Chromium worker group measured 592,360 KiB anonymous memory at baseline and 689,820 KiB peak.
    B12 Linux: browser storage quota, pause, cancel, prefix checks, changed sources, substituted staging, corruption, competing creation, repeated range and lost final reply passed. A 61,181 ms verification interruption resumed at byte 2,097,152. Alpha to bravo resumed from 2,097,152 after a hub restart with or without sign-in; a different owner could not resume. After login expiry the original operator resumed at 2,097,152. Revocation blocked the transfer.
    B13–B15 Linux: peer templates, tasks, blocked input, failed delivery, notifications, readiness, event gaps, new event sequence, saved projects, conflicts and favorites passed. Retrying just the failed target produced 1, 1 and 2 executions.
    B16 Linux: keyboard focus retention and return, detached process survival, 320/390/820/1366 px views, reduced keyboard height, IME, long paths, 2× zoom, Observe recovery and file download passed. Impeccable required explicit full-access disclosure, then verified that fix in six recaptures. The final independent finish verdict was ship for all changed operator slices across 62 packaged captures and the interaction record: auth, shell, targeting, Machines, Overview, Health, Programs, execution, Terminal, Files, Transfers, Agents, Activity and Workflows. A scoped follow-up also returned ship for interrupted input in Observe. No material design findings remained. This is visual approval, not functional or OS parity certification. Both first-viewport actions succeeded. Separate Compose matrix and feature proofs passed.
    Packaged Linux: all 58 Chromium cases passed together in 19.6 minutes with one worker, no retries and no skips. These include both interrupted-input paths, attachment and detach, and both B15 cases after waiting for dialog dismissal before reload. The lab removed the transfer directory and stopped its peers and Chromium. Captures do not include the local shell prompt.
    Compose browser: direct → relay with confirmed terminal input → direct. Alpha went stale in 12,990 ms under total isolation; after restoration its line reconnected in 1,053 ms and painted fresh output in 3,150 ms more. One prior handoff arrived once. Bravo stayed usable. All five inputs arrived in order under 30,319 ms of impairment with 19 drops. On a second UDP block both endpoints reported a relay and a fresh browser listing found the same live program. An earlier run had only the inbound relay on alpha while the hub had no selection. The promoted standby was usable after 6,813 ms with grants and revocation intact, no queue migration; the original returned as standby.
    B02–B04 and B12 targeted checks on Linux: revoking the secondary target removed its output and confirmation while preserving the hub result. With hc attach stopped and a 60,000-character paste outstanding, Detach reaped that child without changing the program PID. Denied publication reported the permission error, not a conflict, and left no final file. Without a test clock, a second tab signed out mid-copy and the original operator resumed at 1,048,576 bytes. B09: with the Linux attach process stopped, Enter queued behind a paste and aged out. The hub returned Input interrupted rather than a normal end. A separate browser clock jump prevented transmission entirely. Both warnings remained after reattachment; explicit takeover cleared the local warning.
    B08–B09 Windows: 12 Chromium terminal cases passed with one worker on a native Windows host and peers, including cmd, a raw input recorder and actual ConPTY. After 5 and 60 s outages, Observe returned in 2,492 and 15,369 ms (3 and 8 attempts). With two replies withheld, silent loss was visible at 20,058 ms. Detach preserved an unfinished draft with no trailing input. Separate native cmd and raw recorder resize checks each passed three times. Windows browser B11 failed before a one-byte upload: the core selected a previously installed herdrd. The dashboard reported the machine and PATH mismatch. Direct NTFS evidence only: the utility staged, verified and published 100,000,000 bytes in 96 chunks with matching SHA-256. Protected staging, competing name preservation and replacement reconciliation passed."""
    effects = ["io"]
    satisfies = [ref.requirement("browser_e2e")]
}
ael.Operation(ref.component("app"), "local_utility") {
    title = "Dispatch local utility"
    statement = "The CLI dispatches a single local operation on stdin before daemon startup, without listening or creating an identity."
    calls = [_web.operation("local_file")]
    effects = ["io", "blocking"]
}
ael.Operation(_web, "local_file") {
    title = "Access local files"
    statement = "The selected account lists, inspects, stages or publishes a bounded filesystem range in an independent child process."
    description = "Read one bounded JSON header and optional raw stdin. Check the selected entry against its listing before rename or permanent deletion. Accept only a single new name. Create copy directories without following a link. For ZIP preparation include the selected top-level names, nested regular files and empty folders. Return metadata or raw file bytes on stdout and exit status. No service, network, secrets or arbitrary command evaluation. The hub invokes this only via authorized machine.exec. If the installed executable rejects the fixed utility arguments, name the machine and direct the operator to its core PATH. A Windows account resolved another installation before the lab copy. Do not retry through another executable. Exit 3 reports a changed source, staging identity or content conflict, distinct from an I/O failure."
    effects = ["io", "blocking"]
    satisfies = [ref.requirement("browser_files")]
}

impl.Bind(_reg.state("bindings")) {
    code = [impl.symbol("Bindings"), impl.symbol("Bindings::observe"), impl.symbol("Bindings::mutation")]
}
impl.Bind(_reg.operation("pin")) {
    code = [impl.symbol("Bindings::pin"), impl.symbol("Pin::valid"), impl.symbol("Pin::invalidated")]
}
impl.Bind(_stream) {
    code = [impl.symbol("upgrade", file="src/dashboard/stream.rs"), impl.symbol("Workspace::serve"), impl.file("web/control.ts")]
}
impl.Bind(_web.state("receipts")) {
    code = [impl.symbol("Receipts"), impl.symbol("Receipts::lookup"), impl.symbol("Receipts::finish")]
}
impl.Bind(_web.state("transfers")) {
    code = [impl.symbol("Job", file="src/dashboard/transfer.rs"), impl.symbol("Jobs::load"), impl.symbol("Jobs::save")]
}
impl.Bind(_web.operation("control")) {
    code = [impl.symbol("Workspace::dispatch"), impl.symbol("Workspace::control"), impl.symbol("Core::request"), impl.symbol("Core::call"), impl.symbol("Core::action"), impl.symbol("Workspace::events"),
        impl.file("web/Programs.tsx"), impl.file("web/ProgramDetails.tsx"), impl.file("web/Agents.tsx"), impl.file("web/Activity.tsx"), impl.file("web/Workflows.tsx")]
}
impl.Bind(_web.operation("view")) {
    code = [impl.symbol("view", file="src/dashboard/terminal.rs"), impl.symbol("Viewer::run"), impl.file("web/Terminal.tsx")]
}
impl.Bind(_web.operation("transfer")) {
    code = [impl.symbol("Job::begin"), impl.symbol("remove", file="src/dashboard/transfer.rs"), impl.symbol("Job::run"), impl.symbol("Job::restore"), impl.symbol("Job::publish"), impl.symbol("Core::utility"),
        impl.file("web/Files.tsx"), impl.file("web/FilePreview.tsx"), impl.file("web/Transfers.tsx"), impl.file("ext/herdr-browser/src/browser.js")]
}
impl.Bind(ref.component("app").operation("local_utility")) {
    code = [impl.symbol("main", file="src/main.rs")]
}
impl.Bind(_web.operation("local_file")) {
    code = [impl.symbol("local_file"), impl.symbol("operate", file="src/dashboard/local.rs"), impl.file("src/dashboard/local/entries.rs")]
}
impl.Bind(ref.component("proof").operation("browser")) {
    code = [impl.file("e2e/playwright.config.ts"), impl.file("e2e/fixtures.ts"), impl.file("e2e/lab.py"), impl.file("e2e/mesh.py"), impl.file("e2e/proxy.ts")]
}

_auth_proof = impl.file("e2e/access.spec.ts", purpose="B01-B03 B15: check session, policy, membership and batch output after a lost revoke reply and same-name replacement during a command and upload.")
_machines = impl.file("e2e/machines.spec.ts", purpose="B03-B04 B08: compare terminal numbers and endpoints, refuse manual collisions, distinguish a stale core line from a live mesh, type during a stalled add, and detach a blocked viewer.")
_programs = impl.file("e2e/programs.spec.ts", purpose="B05-B08: compare literal argv, exit facts, PID changes, unique reattached history after closing each history dialog, sampled paint and first and resized grid sizes against the selected core.")
_lost = impl.file("e2e/faults.spec.ts", purpose="B05 B07 B09 B13: interrupt the core line during launch, quick execution and agent start; drop committed run, exec, text and key results. Count actual requests, operation labels, markers and bytes with and without hub restart.")
_terminal = impl.file("e2e/terminal.spec.ts", purpose="B08-B09: compare exact bytes, initial grid and resize count. Hold batches for five seconds, repeat one, measure silent failure and fresh Observe paint after two outages. Sample Retry every 100 ms: the first reconnect can start after 400 ms, before the default 500 ms visibility check.")
_files = impl.file("e2e/files.spec.ts", purpose="B10-B12: check edits, renames, recursive deletion, ZIP contents, uploads, downloads and tree copies against disk. Compare lengths and SHA-256 through 100 MB while stalling an observer and typing on another peer.")
_ranges = impl.file("e2e/recovery.spec.ts", purpose="B12: inspect checkpoints and file identities across lost creation and publication replies, interruption, repeated ranges, conflict, corruption, refusal of the specific cancel request before restoring a substituted stage, a malformed neighboring record, folder reads on queue recovery, quota, expiry and restart. Establish peer connectivity before checking that another owner can browse but cannot see the first owner's job.")
_agents = impl.file("e2e/agents.spec.ts", purpose="B13-B14: compare task markers, parent ID, status, readiness, notification counts and post-restart event baseline.")
_saved = impl.file("e2e/workflows.spec.ts", purpose="B15: race two edits, reopen favorites and count per-peer effects through a rejected launch, a failed lookup and selective retry.")
_views = impl.file("e2e/responsive.spec.ts", purpose="B16: drive keyboard and touch workflows, focus, narrow layouts, loss and zoom on the packaged UI.")
_mesh = impl.file("e2e/mesh.spec.ts", purpose="B02 B04 B08-B09 B12: observe stale and recovery timings, UDP fallback, measured netem loss, grant continuity, role change and no job migration in Compose.")
impl.Bind(ref.requirement("dashboard")) {
    verified_by = [_auth_proof, impl.file("e2e/integration.spec.ts", purpose="B01: require the embedded UI and actual authenticated upgrade on the one HTTPS origin.")]
}
impl.Bind(ref.requirement("dashboard_operations")) { verified_by = [_auth_proof, _machines, _mesh] }
impl.Bind(ref.requirement("browser_programs")) { verified_by = [_machines, _programs, _lost] }
impl.Bind(ref.requirement("browser_terminal")) { verified_by = [_programs, _terminal, _mesh, _machines] }
impl.Bind(ref.measure("browser_delay")) { verified_by = [_terminal, _mesh] }
impl.Bind(ref.requirement("browser_files")) { verified_by = [_files, _ranges, _auth_proof] }
impl.Bind(ref.requirement("browser_workflows")) { verified_by = [_agents, _lost, _saved, _auth_proof] }
impl.Bind(ref.requirement("browser_design")) { verified_by = [_views, _saved] }
impl.Bind(ref.invariant("browser_no_replay")) { verified_by = [_auth_proof, _lost, _terminal, _ranges, _mesh] }
impl.Bind(ref.requirement("browser_e2e")) {
    verified_by = [_auth_proof, _machines, _programs, _lost, _terminal, _files, _ranges, _agents, _saved, _views, _mesh,
        impl.file("e2e/lab.py", purpose="B17 manual isolated HTTPS and four-account lab. Results in operation.proof::browser; not an automated browser case.")]
    unverified = [impl.Gap { reason = "No native macOS worker or physical touch device here. Windows browser file operations require a clean worker: the local core resolves an older installed herdrd on its account PATH. Direct NTFS utility evidence does not establish browser parity. Native CI is configured, not a local result." },
        impl.Gap { reason = "B01 exercises disabled and unnamed servers but not an HTTPS request to a connect-only process. B02 backdates the invite on disk instead of waiting for its configured lifetime." },
        impl.Gap { reason = "B08–B09 inject browser freeze and socket outages. No hardware sleep or physical network handoff was exercised. B12 exhausts Chromium storage quota, not the peer or hub filesystem. Neither a crash partway through writing a staging claim nor a ZIP reaching its 90 s limit was injected." }]
}
