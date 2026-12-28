import ael
import ael.impl
import ael.ref

_app = ref.component("app")
_config = ref.component("config")
_relay = ref.component("relay")
_roster = ref.component("roster")
_discovery = ref.component("discovery")
_tunnel = ref.component("tunnel")
_registry = ref.component("registry")
_proof = ref.component("proof")
_access = ref.component("access")
_admin = ref.component("admin")
_health = ref.component("health")

ael.Requirement("join_once") {
    title = "Join once"
    statement = "A foreground connect --url URL --name NAME --secret SECRET publishes this machine once. Earlier and later members automatically see one another via ordinary hc machine ls, hc ls and hc exec --on, without pairing, reciprocal registration or a peer list."
    description = "Pinned hc 0.1.23 does not accept --on for ls. Use hc exec --on charlie hc ls --json for Charlie's view, not a shim."
}
ael.Requirement("server_roles") {
    title = "Server roles"
    statement = "Foreground server --bind ADDR serves HTTPS discovery and encrypted relay traffic. Unnamed means no machine, wrap socket, hc ALPN or core operations. Explicit installation maintenance may install or update hc without joining the mesh. Only explicit --name NAME enables the same peer facilities as connect, in process, listed exactly once by others and never registered to itself."
}
ael.Requirement("service") {
    title = "Always-on service"
    statement = "daemon setup registers one boot-enabled service for the hc account, separate from configuration. daemon check and check --json are read-only and succeed only for the registered, running PID with boot enabled, current valid YAML and healthy mesh. daemon remove disables, stops and unregisters only the owned job; preserve lingering, configuration, identity, grants, sessions and registrations."
    description = "Use a lingering systemd user service, a system launchd LaunchDaemon with UserName, or an automatic Windows SCM service under the non-administrator hc account. Never silently run as root or LocalSystem. Keep credentials out of registration, arguments and diagnostics; use native Windows input for the service logon. Restart crashes with delay. An intentional stop is not a crash."
}
ael.Requirement("transport") {
    title = "Transport"
    statement = "Verified HTTPS bootstrap and a private embedded Iroh relay share the bind port and public origin. Exchange stable full EndpointIds, direct hints and that relay URL. Iroh selects direct UDP when possible and relays encrypted QUIC packets otherwise."
}
ael.Requirement("membership") {
    title = "Membership"
    statement = "Push complete ordered lists on join, reconnect, departure, expiry and every address change. Keep a briefly disconnected member, expire it after 30 seconds without heartbeat, revoke its routes and managed entries, then restore them automatically on rejoin."
}
ael.Requirement("availability") {
    title = "Availability"
    statement = "Loss of control never empties a peer's authenticated view. Keep existing and allow fresh direct connections for known IDs throughout an outage, even beyond grace. Relay-only pairs cannot dial without the relay. Automatically reconnect and replace authority on the first fresh list."
}
ael.Requirement("coexist") {
    title = "Coexist"
    statement = "Reconcile against actual hc machines, minus self, without altering user entries. Preserve ownership across restarts. Retry failed adds and removals without another membership event. During server rebuild only missing registrations may linger for a grace period, never access."
}
ael.Requirement("transparent") {
    title = "Transparent"
    statement = "Each pinned hc connection request carries opaque bytes through wrap, a private socket, a peer QUIC stream and fixed hc connect. Preserve backpressure, binary stdout, half-closes and pending output. Breaks fail promptly with no replay."
}
ael.Requirement("matrix") {
    title = "Matrix"
    statement = "Build with cargo build --release --locked and run docker compose up -d --build. Exactly server, alpha, bravo, charlie use a private network, separate hostnames and persistent homes, keys and core state. No initialized image, host core mount, preload or mock. Use disposable secret, server certificate and CA trusted by bootstrap and Iroh. Connect with all three flags, redacting the secret."
    description = "Within 90 s of each start or restoration print actual hc machine ls --json on every participant. Assert exact unique other names, via, full ID targets and connected, no self. Require exit zero and real cat /etc/hostname via hc exec for all six directions with unnamed server, twelve with --name hub and hostname hub."
}
ael.Requirement("faults") {
    title = "Faults"
    statement = "Repeat three-peer checks with late charlie, brief isolation retaining registration, isolation past expiry with alpha/bravo still working, direct-only rejection of the expired ID by both, control restoration, and restart with the same key. Stop server past grace, restart alpha's hc server for fresh wrappers and prove six calls before server start and automatic reconciliation."
    description = "Observe selected Iroh paths during real calls: direct, six via relay with only peer UDP blocked, then direct. Apply real loss and jitter to one peer for 30 s (target 5%, 100 ms +/- 30 ms), require repeated successes in both directions during impairment and full matrix after clearing. Confine NET_ADMIN faults to Compose namespaces. Record commands, versions, lists, exit and hostname per direction, path evidence and measured recovery times. Fix and rerun failures; any unexercised case means incomplete."
}
ael.Requirement("devices") {
    title = "Individual device access"
    statement = "Alongside shared mode support invitation-only enrollment. Generate expiring single-use invitations, list devices including offline and revoked identities, and permanently revoke an EndpointId without changing other credentials. Reject a reused or expired invitation and static-secret peer admission in invite mode."
}
ael.Requirement("direction") {
    title = "Directional machine permissions"
    statement = "Allow explicit machine and group source-to-destination edges. No policy preserves full mesh; a configured policy denies unmatched initiators. Enforce in both tunnel directions, on active streams, ping and registry selection. Do not parse or filter hc commands."
}
ael.Requirement("qad") {
    title = "QUIC address discovery"
    statement = "Use Iroh's private relay QUIC address discovery to learn NAT mappings, publish updated hints and prefer direct paths when possible. UDP failure still permits HTTPS relay transport."
}
ael.Requirement("diagnostics") {
    title = "Operator diagnostics"
    statement = "Provide local status and status --json, active peer ping and doctor. Report control health, roster and last heartbeat, selected paths and latency, relay connectivity, QAD addresses and registry failures without payloads or secrets."
    description = "If Iroh reports no selected path, keep the missing observation visible to doctor but label it unknown, not idle or disconnected. During UDP loss after a partition the hub reported no selection while the receiving peer reported relay and an hc command succeeded."
}
ael.Requirement("redundancy") {
    title = "Private relay and discovery failover"
    statement = "Allow multiple explicitly configured private relay origins. Keep a second server ready for automatic discovery promotion after active server failure. Preserve consumed invitations and revocations and accept new machines while the original server is down. Recover relay-dependent hc traffic without manual intervention or replay."
}
ael.Requirement("extension_evidence") {
    title = "Exercise the five additions"
    statement = "Assert successful enrollment and offline restart with the same device, expired and replayed code rejection, denial of shared admission, live and durable revocation, and unrelated devices still working. Assert exact directional registration, permitted and denied calls and ping, group and name matching, and ongoing stream cancellation. Show real QAD observations for peers behind separate translating gateways, a selected direct route and fallback to a selected relay."
    description = "Check status text and JSON, actual echo RTT, heartbeat age, selected path, relay/control availability and registry errors. Require doctor to fail on a live fault and recover. Stop the active server with SIGKILL while peer UDP is blocked. Within 90 seconds require peer control and relay to move, working fresh relay-only hc calls, preserved device grants, consumed codes, revocations and new admission on the promoted server. Check safe former-leader return. Redact all credentials."
}

ael.Constraint("distribution") {
    title = "Distribution"
    category = "platform"
    scope = [_app, _proof]
    statement = "Preserve PROMPT.md. Ship one stable Rust 2024 MIT binary, Cargo.lock, license, private-state ignores, short README with example YAML paths and reproducible Dockerfile/compose.yaml. Use Tokio, clap, Serde, serde-saphyr and matching Iroh and iroh-relay 1.7.0 (server), no second QUIC stack."
    description = "Keep herdrd 0.4.0 aligned in Cargo.toml, Cargo.lock and the embedded Native Shell app. A version increase on main releases that commit through GitHub Actions after all six native builds and the Chromium matrix pass. Reduce push-to-publication time by at least 70% against the 38 min 05 s push-to-end-of-checks baseline (run 52271821357, publication blocked). Target at most 685 s from workflow creation to published release. Count runner queues, cache work, packaging and checks. Publish the archives and SHA256SUMS under the matching v-prefixed tag."
}
ael.Constraint("development_isolation") {
    title = "Keep production accounts untouched"
    category = "policy"
    scope = [_app, _proof, ref.component("installer"), ref.component("templates")]
    statement = "Use disposable account directories, labs and processes for development and captures. Do not install over, update, restart, register or edit the user's live binaries, PATH, services, core sessions or templates."
}
ael.Constraint("gates") {
    title = "Gates"
    category = "policy"
    scope = [_app, _proof]
    statement = "AEL 0.3: independent seven-row APPROVED design before implementation. Bind actual code, retain spec and pins, pass ael pin and ael check, repeat full independent rubric against finished Rust. No waivers, unresolved findings or substitutes for Compose evidence."
}
ael.Constraint("pinned_core") {
    title = "Pinned core"
    category = "compatibility"
    scope = [_tunnel, _registry, _proof, ref.component("web")]
    statement = "Pin unmodified herdr-core 0.1.23 in the reproducible labs. Install the latest stable platform build after published SHA-256 verification and delegate upgrades to hc without forcing a protocol generation change. hc, herdr-core and herdrd stay on the core's noninteractive PATH. Use the same local user, environment and core session. Never fork or shim hc, modify its internal state, or implement its commands, terminal, file or session protocols. The native user template directory is editable configuration."
}
ael.Constraint("private_mesh") {
    title = "Private mesh"
    category = "security"
    scope = [_config, _relay, _discovery, _app]
    statement = "Use high-entropy shared credentials among mutually trusted accounts only. Reject missing or empty credentials at bootstrap, relay and Join, independent of stored records. No public relay, public discovery, wildcard advertisement, unverified TLS, token in URL, secrets in logs, roster or via target. Only the encrypted join request carries a secret inside QUIC."
}
ael.Assumption("trust") {
    title = "Trust"
    statement = "Trust all authorized initiators with the destination account, including its local processes and onward access. Trust each declared server and its administrators to authenticate, distribute membership and enforce the same settings. Do not place an administrative socket under an account exposed to untrusted hc users."
    if_broken = "A member can exercise hc access including command execution. This is not a sandbox."
}
ael.Assumption("shared_storage") {
    title = "Server-only shared storage"
    statement = "Cluster nodes have independent identities, matching admission and policy, synchronized clocks and one private reliable storage directory supporting cross-node exclusive locks and atomic rename. Never share machine state or identity directories."
    if_broken = "Storage loss or a partition that leaves the leader holding its lock does not permit promotion. This protects against process or server failure, not loss of the storage service or split-brain filesystems."
}
ael.Assumption("registry_writer") {
    title = "Registry writer"
    statement = "Users do not replace registrations manually between observation and name-based dispatch or removal by the registry worker."
    if_broken = "hc has no conditional name-based dispatch or deletion. Replacements outside the worker could receive work or be removed."
}
ael.Invariant("identity") {
    title = "Identity"
    category = "security"
    scope = [_config, _relay, _discovery, _tunnel, _registry, ref.component("web")]
    statement = "UNIQUE_ID is the persisted key's 64 hex digit EndpointId, not name, IP, shared secret or core ID. Completed QUIC remote_id identifies callers. Every incoming and outgoing stream requires current authorization for its ID, even on direct paths. A local machine entry is never authority."
    assumes = [ref.assumption("trust")]
}
ael.Invariant("single_session") {
    title = "Single session"
    category = "consistency"
    scope = [_roster, _discovery]
    statement = "One live owner per name and one current session per ID. Only that generation refreshes hints or lease, or explicitly withdraws its ID. An obsolete handler ending never removes a replacement."
}
ael.Invariant("owned_only") {
    title = "Owned only"
    category = "safety"
    scope = [_registry]
    statement = "Remove only an entry recorded after successful local add and still matching name, via=true and exact target. Neither adopt a stranger's correct entry nor overwrite a collision."
    assumes = [ref.assumption("registry_writer")]
}
ael.Invariant("no_replay") {
    title = "No replay"
    category = "safety"
    scope = [_tunnel, _registry]
    statement = "Retry control and registry convergence only. Never evaluate the appended shell string, replay bytes, retry a user command or prompt. Only hc redials existing registrations. Diagnostics go to stderr or the native service log, not the hc stream."
}
ael.Invariant("route_first") {
    title = "Route first"
    category = "liveness"
    scope = [_app, _discovery, _registry, _tunnel]
    statement = "Peer listener and private IPC are ready before announcement. Publish routes before any hc machine add probe. No registry operation or network write holds a membership lock or blocks acceptance."
}

ael.Interface("origin") {
    title = "Origin"
    mechanism = "wire"
    statement = "GET /bootstrap over verified HTTPS with Authorization: Bearer credential, no redirects. On the leader return 200 with plain hex ID and X-Herdrd-Relay naming its current home relay (origin if no home selected). Accept the header only from the local allowlist. Invalid credentials receive 401, known revoked credentials 403. Standby returns 503. Same TLS listener serves Iroh's WebSocket relay with native bearer access hook. The configured server-only infrastructure secret authenticates control endpoints to all cluster relays but never admits a peer to managed bootstrap or Join."
    description = "Advertise configured HTTPS public_url and an authorized home relay. In invite mode match device token digest for bootstrap, and bind to the handshake ID for relay. Control endpoints use a domain-separated keyed BLAKE3 tag for the server ID, not the raw infrastructure secret, at managed relays. A revoked device receives no authorization. Iroh QAD on the same UDP port uses the TLS certificate and returns only the observed address. Neither QAD nor /ping grants relay access. Close failed handshakes; on shutdown stop both listeners."
}
ael.Interface("control") {
    title = "Control"
    mechanism = "stream"
    compatibility = "herdrd/control/1"
    delivery = "One bidirectional membership stream per completed control connection, one ordered UTF-8 JSON value per line (1 MiB read limit). Serde external tags: Join, Heartbeat and Roster are single-key objects; Leave, Pong, Rejected and Revoked are JSON strings. Only after admission, a separate server-to-member unidirectional stream carries the managed template catalog."
    statement = "Dial the bootstrapped ID through the trusted private relay. Join carries bearer, name and hints (direct SocketAddr list and home relay), never a claimed ID. Use verified remote_id, require shared secret or matching active device credential and enrolled name. Reply with full roster (active origin, rebuilding flag, revocations, policy and members with ID, name and hints) or rejection. Validate self, unique IDs and names, policy and every origin against local trust."
    description = "Client sends Heartbeat with current hints every 5 s and on address change. Server replies with Pong and pushes each change in order. Leave on clean client shutdown withdraws immediately. EOF, timeout, malformed, oversize or out-of-order data, supersession, slow or lagged subscriber: end that stream, not a Leave. Retry from bootstrap with last accepted view intact. Server shutdown is control loss, not an empty push. A verified Revoked or bootstrap 403 is definitive: withdraw all local routes, remove relays and stop control retries; the operator socket remains available."
}
ael.Interface("local_pipe") {
    title = "Local pipe"
    mechanism = "stream"
    compatibility = "herdr-core generation 1, exact 0.1.23 Unix and Windows via request, default remote session"
    statement = "hc appends one connection shell-line argument to the via target. Match the exact pinned Unix request on either platform; never execute or forward it. wrap writes 32 raw EndpointId bytes to the account and session Unix socket or local Windows named pipe. After a route check on Windows the daemon creates another private pipe, writes a random 16-byte raw nonce on the first pipe and waits for wrap to open the second using the nonce's lowercase hex suffix. Both pipes are local-only, scoped to the account SID and session, with owner verification."
    description = "Within the same setup deadline the daemon dials the peer and rechecks authorization. Only after remote readiness return byte 0x02 on the original connection. Invalid request, denied route or setup error closes without success; wrap exits nonzero. After READY only opaque hc bytes: stdin on the Windows second pipe or Unix write half, stdout on the original connection. Input EOF closes only the input direction; drain replies to stdout. Output EOF ends wrap. A broken pipe ends that request."
}
ael.Interface("peer_pipe") {
    title = "Peer pipe"
    mechanism = "stream"
    compatibility = "herdrd/hc/1"
    delivery = "One bidirectional QUIC stream per dial, reliable and ordered in each direction, never retried by herdrd."
    statement = "Source verifies roster ID, dials its EndpointAddr, opens stream and sends open byte 0x01. Destination checks remote_id against its own current roster, checks marker, spawns fixed hc connect and returns ready byte 0x02. Only then do opaque hc bytes begin in both directions."
    description = "Bound setup. Reject unknown, withdrawn or malformed requests without a child. Revoke streams on removal. On EOF finish only the corresponding writer, drain the other direction and finish delivery. Normal QUIC application close (code 0) may precede the final ACK. Stop monitoring silence on normal close and finish draining buffered data through the local writer. On error, reset, revocation or shutdown abort the stream and stop the child. Always reap. No shell or arbitrary command field."
}
ael.Interface("machines") {
    title = "Machines"
    description = "Publish line state and reason, core ID, host, version and logout persistence only for authorized, exactly owned wrapper targets. The published generation invalidates on line or identity loss."
    mechanism = "api"
    statement = "Local argv only: hc machine ls --json returns machines[]; compare name, via and target. hc machine add --name NAME --via TARGET passes one target argument: 'herdrd wrap HEX_ID' on Unix or 'herdrd.exe wrap HEX_ID' on Windows. hc machine rm NAME forgets it. Nonzero, timeout or invalid output is not success; list failure is never an empty registry."
}
ael.Interface("enroll") {
    title = "Enrollment"
    mechanism = "wire"
    statement = "POST /enroll on verified HTTPS, no redirects. Authorization bearer invitation plus headers for the device ID, name, device bearer digest and Ed25519 proof over a domain-separated claim binding the invitation digest, name and credential digest. Verify before atomic consumption; 204 after durable success only, non-success on bad token, proof, name, expiry, replay or storage failure. No invite in URL, discovery, stored plaintext or log."
    description = "Standby returns 503 without redeeming. Before enrollment, probe bootstrap with the deterministic device credential: a success recovers a lost prior response. On 401 present the invitation to that origin. Rotate through trusted origins on standby, timeout or transport loss. Confirmed credentials persist across restart without a code. An invitation alone is not valid for bootstrap, joining or relay admission."
}
ael.Interface("operator") {
    title = "Local operator"
    mechanism = "stream"
    description = "Active server templates list/get/put/remove use the same operator dispatch. Put accepts up to 64 KiB of native Markdown via stdin. Allow up to 1 MiB for the JSON-escaped request. Bound server catalog storage separately. Doctor installs a missing hc on the CLI side before querying the live operator."
    statement = "Separate from wrap: Unix socket under the locked mode-0700 installation directory or SID-scoped local-only named pipe. Keep the service PID and config condition available even when the service is waiting without a mesh. One bounded newline-delimited JSON request and one JSON result or error then close. Same-account CLI only. Authoritative server alone issues invites, reports membership and revokes. Only an explicit invite prints a fresh token. Operational errors and unhealthy doctor return nonzero."
}
ael.Interface("echo") {
    title = "Authenticated ping"
    mechanism = "stream"
    compatibility = "herdrd/ping/1"
    statement = "Only a peer accepts this ALPN. Authenticate both endpoint IDs and apply the same directional permission as an hc dial. One bounded bidirectional QUIC stream carries a random 16-byte challenge followed by FIN and its exact echo followed by FIN. Measure elapsed time and report selected path. Fail on mismatch, denial or timeout. Never launch hc."
}

ael.Component("app") {
    title = "App"
    statement = "CLI and task supervisor. Compose discovery, relay and optional peer at the entry point. Own native service registration, the config watcher, one Iroh accept loop and dispatch of completed ALPNs. At startup choose stderr or the native service log as the sink for herdrd diagnostics. Workers emit through the log crate without importing the application."
    uses = [_config, _relay, _roster, _discovery, _registry, _tunnel, _admin, _access, _health, ref.component("web"), ref.component("templates"), ref.component("installer")]
    satisfies = [ref.requirement("server_roles"), ref.requirement("join_once"), ref.requirement("service")]
}
ael.Component("config") {
    title = "Config"
    statement = "Resolve boot settings, account and session paths, private local IPC, credentials and persistent installation identity. No network or core access."
    preserves = [ref.invariant("identity")]
    uses = [_roster]
}
ael.Component("relay") {
    title = "Relay"
    statement = "Own verified TLS bootstrap client and server, relay access hook, listener and private endpoint construction. Route encrypted packets, never inspect core bytes."
    uses = [_config, _access]
    forbids = [ael.Forbid(_registry) { per = [ref.decision("core_boundary")] }, ael.Forbid(_tunnel) { per = [ref.decision("core_boundary")] }, ref.component("web"), _discovery, _app]
    implements = [ref.interface("origin"), ref.interface("enroll")]
    satisfies = [ref.requirement("transport"), ref.requirement("qad")]
}
ael.Component("roster") {
    title = "Roster"
    statement = "Pure shared model and policy for names, snapshots, route lookup, leases, sessions and retry delays. Inputs include time and jitter samples; no sockets, subprocesses, globals or sleeps."
    forbids = [_registry, _tunnel, _discovery, _relay, _app, _config]
    preserves = [ref.invariant("single_session")]
}
ael.Component("discovery") {
    title = "Discovery"
    statement = "Serve and consume the ordered membership protocol. Own the server directory and the writer publishing an authenticated route view to local peer readers. No registration or execution."
    uses = [_roster, _relay, _config, _access, _health, ref.component("templates")]
    forbids = [ael.Forbid(_registry) { per = [ref.decision("core_boundary")] }, ael.Forbid(_tunnel) { per = [ref.decision("core_boundary")] }, ref.component("web"), _app]
    implements = [ref.interface("control")]
    consumes = [ref.interface("origin")]
    satisfies = [ref.requirement("membership"), ref.requirement("availability")]
}
ael.Component("tunnel") {
    title = "Tunnel"
    statement = "Peer data plane owns the session listener, wrap process, QUIC byte pumps, per-stream authorization, path observations and hc connect children."
    uses = [_roster, _config, _health, ael.Use(_discovery) { parts = [_discovery.state("routes")] }]
    forbids = [_registry, _app]
    implements = [ref.interface("local_pipe"), ref.interface("peer_pipe"), ref.interface("echo")]
    satisfies = [ref.requirement("transparent")]
}
ael.Component("registry") {
    title = "Registry"
    statement = "One peer worker owns hc registration, private ownership persistence and observed generations for authorized dashboard dispatch."
    description = "Serialize name reuse with active dispatches without holding shared locks across I/O. Do not implement transport or authorize from a registration alone."
    uses = [_roster, _health, ael.Use(_discovery) { parts = [_discovery.state("routes")] }]
    forbids = [_tunnel, _app]
    implements = [ref.interface("machines")]
    satisfies = [ref.requirement("coexist")]
}
ael.Component("proof") {
    title = "Proof"
    statement = "Keep the original four-service Compose lab intact. A separate disposable lab adds the redundant server and private NAT gateways for the five new capabilities. Own certificates, scoped network faults, bounded observations and redacted evidence."
    satisfies = [ref.requirement("matrix"), ref.requirement("faults"), ref.requirement("extension_evidence"), ref.requirement("browser_e2e")]
}
ael.Component("access") {
    title = "Admission and leadership"
    statement = "Own durable device authorization, invitation claims, revocation and the exclusive discovery writer lock. Load the template library under this same lock on promotion. Expose current authorization to relay and discovery, no hc or network handling."
    uses = [_config, _roster, ref.component("templates")]
    forbids = [_registry, _tunnel, _relay, _discovery, _admin, _app]
    satisfies = [ref.requirement("devices"), ref.requirement("redundancy")]
}
ael.Component("health") {
    title = "Runtime observations"
    statement = "Explicit per-process control liveness, registry errors and weak live connection observations. Inspect Iroh paths, relay and network reports without owning connections or granting access."
    satisfies = [ref.requirement("diagnostics")]
}
ael.Component("admin") {
    title = "Local commands"
    statement = "Resolve same-account requests against the live daemon. Own local IPC and CLI formatting. Share operator dispatch with the dashboard, delegating mutations to the authoritative server and ping to the peer."
    uses = [_config, _health, _discovery, _access, _roster, _tunnel, ref.component("templates")]
    implements = [ref.interface("operator")]
}

ael.Config(_config, "settings") {
    title = "Settings"
    description = "Dashboard and MCP each require explicit independent auth. dashboard.auth selects false, a nonempty username without a colon and nonempty password, or sso with HTTPS issuer, audience and optional HTTPS JWKS URL and assertion header. Optional dashboard.origin selects the gateway's HTTPS browser origin, not the enrollment origin. mcp.auth selects false or a dedicated nonempty token. Optional mcp.http_bind is a socket address that moves /mcp from HTTPS to a private HTTP listener. Reject unknown fields, mixed methods and invalid secrets without quoting input."
    statement = "Read YAML from XDG_CONFIG_HOME/herdrd/config.yaml or ~/.config/herdrd/config.yaml (APPDATA/herdrd/config.yaml on Windows). CLI bind, url and credentials override file settings. Resolve server.bind, public_url, secret_file, tls_cert, tls_key, enrollment, policy and cluster_dir, peer.url and either secret_file or invite_file, optional ca_cert and additional relays. Only a service uses daemon.mode and daemon.name. Require a connect name; only an explicit server name enables a hub. Validate every origin, require invitation mode for policy and reject invalid selectors."
}
ael.State(_config, "key") {
    title = "Key"
    form = "store"
    persistence = "disk"
    concurrency = "immutable"
    statement = "An exclusive installation lock protects a private state directory and a generated 32-byte Iroh key reused on every restart. A corrupt key is fatal, not a reason to rotate."
}
ael.State(_discovery, "directory") {
    title = "Directory"
    form = "model"
    concurrency = "mutex"
    statement = "Per-server in-memory leases by EndpointId include session generation, name, addresses and last heartbeat. Optional named local member is unique and never expires. Serialize mutations and enqueue complete broadcasts under one short lock, never await I/O there."
}
ael.State(_discovery, "routes") {
    title = "Routes"
    form = "cache"
    access = "shared_read"
    concurrency = "single_owner"
    statement = "A watch channel for this server starts unauthenticated, then shares immutable latest full snapshots with tunnel and registry. Named server receives the same view locally, no self-dial."
    invalidation = "Replace on every authenticated snapshot. Clear on affirmative device revocation, never on control loss alone. Never seed authority from disk, core IDs or names."
}
ael.State(_registry, "owned") {
    title = "Owned"
    form = "store"
    persistence = "disk"
    concurrency = "single_owner"
    statement = "Per-user, per-session private name to exact wrapper target map. Persist successful mutations by atomic rename. Missing file starts empty; invalid state is not trusted. A missing or changed actual entry loses ownership."
}
ael.State(_access, "book") {
    title = "Device ledger"
    form = "store"
    persistence = "disk"
    concurrency = "single_owner"
    statement = "Server-private digests, absolute expiry and optional name per invite; device name, credential digest and permanent revoked bit by full EndpointId. Atomic replacement under the single writer, reload on promotion. No active leases on disk. Missing initial book is empty; invalid storage is not authorization."
    description = "Access owns a watch channel of immutable committed books. Writer replaces it on commit; standby independently reloads the atomic file at most one second apart and before promoting. Discovery subscribes to drop revoked leases and publish. Each relay subscribes and disconnects revoked endpoint clients on change and rechecks periodically to close admission races. The watch does not call consumers."
}

ael.Operation(_config, "load") {
    title = "Load"
    statement = "Before starting a mesh resolve config, validate required fields and nonempty credentials, reject non-HTTPS or wildcard origins and URL userinfo, query or fragment. Create or reopen protected key. wrap resolves only session socket path and needs neither config nor secret."
    writes = [_config.state("key")]
    effects = ["io", "blocking"]
    errors = { Invalid = "Do not start an invalid mesh or echo secrets or YAML contents." }
}
ael.Operation(_app, "service") {
    title = "Supervise the configured role"
    statement = "Under the installation lock serve local diagnostics and read the default YAML by path once a second. Compare two stable content digests, not timestamps. Validate role, names, URLs, admission policy, credentials and TLS before stopping. A bad or missing file leaves the last live configuration in use or waits on cold start. Keep checking failed validation, even when only a referenced file was restored."
    description = "No persistent config copy. Ignore identical content and clear degradation when the active bytes return. On a valid change or installed executable replacement coordinate shutdown and request a new process through the native manager. Retry startup errors with bounded backoff. Existing control retries handle outages; do not replay calls or override revocation."
    calls = [_config.operation("load"), _app.operation("run"), _admin.operation("dispatch")]
    effects = ["io", "blocking"]
}
ael.Operation(_app, "run") {
    title = "Run"
    statement = "Dispatch local commands without starting a daemon. Compose per-process health observations, private admin socket, roles, endpoint and peer listeners. Bind any dedicated MCP socket before starting the relay; failure stops startup. Run admin, relay with QAD, optional MCP listener, accept loop, discovery and registry in independent supervised tasks. Directory maintenance owns the leadership loop; observations update in the owning workers, not detached monitors. Never await a probe in acceptance."
    description = "Report isolated connection errors without killing listeners. Fatal worker failure or INT/TERM triggers coordinated cancellation: stop admission, election and IPC, attempt Leave for connected clients, close endpoint and relays, end pumps, kill and reap outstanding children and join tasks. Hold the writer lock through shutdown. Run blocking storage outside async executor threads, including blocking regions for synchronous Iroh HTTP callbacks."
    calls = [_relay.operation("serve"), _relay.operation("endpoint"), _discovery.operation("accept"), _discovery.operation("follow"), _discovery.operation("maintain"), _registry.operation("sync"), _tunnel.operation("listen"), _tunnel.operation("receive"), _admin.operation("dispatch"), ref.component("web").operation("serve"), ref.component("web").operation("mcp"), ref.component("templates").operation("sync")]
    effects = { forbids = ["blocking"] }
}
ael.Operation(_relay, "serve") {
    title = "Serve"
    interface = ref.interface("origin")
    statement = "Bind TLS with configured cert/key; expose server key's public ID on authenticated bootstrap and Iroh RelayService at public_url. Require native Authorization bearer header at AccessControl. Bound incoming handshakes."
    effects = ["io"]
    errors = { Bind = "Invalid TLS or bind failure stops startup.", Denied = "Deny bad credentials without divulging secret or bootstrap ID." }
}
ael.Operation(_relay, "endpoint") {
    title = "Endpoint"
    statement = "Build with Minimal preset, installation key and a custom relay map containing only trusted origins with native bearer tokens, verified CA TLS and QAD on each HTTPS port. One origin by default. Connect control through the private relay. No public lookup. Bound QUIC idle failure."
    effects = ["io"]
}
ael.Operation(_relay, "bootstrap") {
    title = "Bootstrap"
    interface = ref.interface("origin")
    statement = "Use bounded authenticated HTTPS GET with CA verification, return the validated server EndpointId only on success."
    effects = ["io"]
}
ael.Operation(_roster, "change") {
    title = "Change"
    description = "Keep the pinned compact terminal grammar in one pure roster predicate shared by machine-name validation and the dashboard. Accept up to 32 compact ID characters after t; machine names still allow at most 32 characters overall."
    statement = "Apply joins, hint refresh, leave and expiry by ID, session and supplied monotonic time. Validate hc names: 1-32 lowercase ASCII letters, digits, dash, underscore or dot, first alphanumeric, excluding terminal IDs starting t[1-9] followed only by core ID symbols. Reject reserved self ID and conflicting live names. Same ID replaces its session. Produce full view on membership or address change."
    effects = { forbids = ["blocking", "io"] }
    preserves = [ref.invariant("single_session")]
}
ael.Operation(_roster, "retry") {
    title = "Retry"
    statement = "Compute capped exponential delay with jitter from attempt and supplied entropy. Reset on accepted fresh roster, never on mere socket open."
    effects = { forbids = ["blocking", "io"] }
}
ael.Operation(_roster, "allows") {
    title = "Authorize one direction"
    statement = "Require distinct, authenticated current IDs. Resolve their enrolled names in the view. Without policy allow all such pairs. Otherwise match a from and to rule, each a name or @group of explicit names. Only the initiator's direction is required for replies. Do not expose an unapproved target in the managed registry. Withdraw authorization even if a registration still exists."
    effects = { forbids = ["blocking", "io"] }
    satisfies = [ref.requirement("direction")]
}
ael.Operation(_access, "issue") {
    title = "Grant and revoke"
    statement = "Active invitation-mode server creates random 256-bit one-use tokens with positive finite expiry. Require name binding both at issue and redemption under the current access policy, even for older persisted invitations. Serialize consumption, reject wrong names, duplicate active names, empty-credential digests and revoked IDs. Record the credential digest only. Revoke by name or ID, persist before acknowledgment. Permanent denial at bootstrap, relay and join. Relay drops registered clients, discovery removes the lease and pushes a fresh view, invalidating live streams and managed registrations. Partitioned peers learn revocations on fresh contact, not via a local timer."
    writes = [_access.state("book")]
    effects = ["io"]
}
ael.Operation(_access, "elect") {
    title = "Select discovery writer"
    statement = "All configured servers run authenticated relays and QAD independently. One process holds a nonblocking exclusive lock in the shared directory, or operates standalone. Only that process serves bootstrap and membership mutations. A standby refreshes grants, refuses authority and retries election. On promotion reload committed state, start a fresh in-memory table, then admit clients. Release leadership on process exit. Keep blocking storage work off the async executor."
    description = "A configured hub belongs to the active role. A named standby keeps the peer listener ready but has no authorized routes, no local publication and no registry work until promotion. On promotion publish its own local identity once, never self-register. A returning standby cannot create a duplicate hub."
    reads = [_access.state("book")]
    effects = ["io"]
}
ael.Operation(_admin, "dispatch") {
    title = "Serve operator requests"
    interface = ref.interface("operator")
    calls = [ref.component("templates").operation("manage")]
    statement = "Handle invite --expires, members, revoke, status, ping, doctor and private service inspection on local IPC independently of network acceptance. Query real path and heartbeat data, expose registration problems and distinguish impaired control from functioning direct paths. Reject requests for roles not running. Cancel workers on shutdown."
    effects = ["io"]
}
ael.Operation(_tunnel, "ping") {
    title = "Measure a peer"
    interface = ref.interface("echo")
    statement = "Use the authorized route and a separate authenticated echo stream; never retry or run a user command. Respond only to an authorized initiator."
    reads = [_discovery.state("routes")]
    effects = ["io"]
}
ael.Operation(_discovery, "accept") {
    title = "Accept"
    interface = ref.interface("control")
    description = "Race the entire admitted membership loop with the entire template feed. Keep polling both through every directory lock wait: suspending a queued feed inside a roster or heartbeat handler can strand the fair mutex ahead of that handler. Check current session and grant before each snapshot. Drop both on exit or stalled send. A member not reading the feed cannot block the membership loop."
    statement = "Bound first stream and Join, authenticate before mutation. Subscribe and join under the directory lock. Send full lists in order, acknowledge heartbeats and apply only current updates. A stale generation loses its stream. Explicit Leave removes only that session. Abrupt loss retains the lease."
    calls = [_roster.operation("change")]
    writes = [_discovery.state("directory"), _discovery.state("routes")]
    effects = ["io"]
    errors = { Reject = "Invalid name, conflicting name or unauthorized join: reject and close.", Lag = "On lag or stalled send close for resync; never silently skip a delta." }
}
ael.Operation(_discovery, "maintain") {
    title = "Maintain"
    statement = "Track server endpoint hints for optional hub, remove revoked IDs and expire silent leases, publish reduced lists. Mark snapshots rebuilding only during first 30 seconds of discovery leadership and push a fresh non-rebuilding list when grace ends even without another event."
    calls = [_roster.operation("change")]
    writes = [_discovery.state("directory"), _discovery.state("routes")]
    effects = ["io"]
}
ael.Operation(_discovery, "follow") {
    title = "Follow"
    interface = ref.interface("control")
    description = "After joining, consume the ordered server uni stream of JSON maps, one line per snapshot up to 1 MiB, concurrently with membership. New snapshots replace the pending value for the peer worker. Missing feed means no change, never deletion. On invalid, oversized or broken frames reconnect without publishing partial state. Heartbeats and cancellation remain responsive while awaiting bytes."
    statement = "Rotate through the configured HTTPS origins on loss or standby, bootstrap the active server and dial its ID via its trusted home relay. Confirm remote_id after handshake, send Join and replace local routes on a validated full response. Watch address and home relay changes and heartbeat every 5 s. Detect unresponsive control, keep last view through failure, sleep with cancellable jittered backoff and rejoin."
    calls = [_relay.operation("bootstrap"), _roster.operation("retry")]
    writes = [_discovery.state("routes")]
    effects = ["io"]
    errors = { Lost = "Connection loss does not revoke local authorization or remove registrations.", Invalid = "Never publish an invalid roster or a rejected join." }
}
ael.Operation(_registry, "diff") {
    title = "Diff"
    statement = "From permitted outbound targets, self, ownership and actual machines choose no-op, collision, forget ownership, remove or add. Skip exact matches regardless of connection state, never adopt. Defer absent names while rebuilding, not explicit revocations, denied edges or route withdrawal. Report unowned conflicts; replace only verified managed stale targets."
    effects = { forbids = ["blocking", "io"] }
    preserves = [ref.invariant("owned_only")]
}
ael.Operation(_registry, "sync") {
    title = "Sync"
    interface = ref.interface("machines")
    statement = "After publication, and on changes and periodic retry, list actual registry asynchronously, compute actions against latest view, check freshness before mutation. Serialize bounded hc mutations without a shell. Record success before proceeding and re-evaluate after changes in flight."
    reads = [_discovery.state("routes"), _registry.state("owned")]
    writes = [_registry.state("owned"), _registry.state("bindings")]
    description = "Continue the 3 s read-only observations during a slow add or removal. Only the sync worker mutates ownership. Invalidate before removal and defer managed mutation of a pinned name until old requests can no longer resolve it. A pin never delays withdrawal of tunnel authorization."
    calls = [_registry.operation("diff")]
    effects = ["io"]
    errors = { Command = "Report and retry against fresh actual state even without new events.", Storage = "Stop on corrupt or unwritable ownership. A crash after add before recording may leave an unowned exact entry, never assume authority over it." }
}
ael.Operation(_tunnel, "listen") {
    title = "Listen"
    interface = ref.interface("local_pipe")
    statement = "Under installation lock bind a stable user/session endpoint, replacing stale Unix sockets in a mode 0700 directory or creating account-only Windows pipes. Serve concurrent wrap requests after lookup in published routes, excluding self. One bounded setup per request."
    reads = [_discovery.state("routes")]
    calls = [_tunnel.operation("pump")]
    effects = ["io"]
}
ael.Operation(_tunnel, "wrap") {
    title = "Wrap"
    interface = ref.interface("local_pipe")
    statement = "Standalone foreground wrapper validates the pinned request and hex ID and bridges unbuffered stdio to private IPC. Synchronous pipe forwarding runs outside daemon runtime; remote failure must not wait on blocked stdin."
    effects = ["blocking", "io"]
}
ael.Operation(_tunnel, "receive") {
    title = "Receive"
    interface = ref.interface("peer_pipe")
    statement = "Authorize each stream via completed caller ID and current view before spawning the fixed child, independently of registration. Own piped child through shutdown and wait."
    calls = [_tunnel.operation("pump")]
    reads = [_discovery.state("routes")]
    effects = ["io"]
}
ael.Operation(_tunnel, "pump") {
    title = "Pump"
    interface = ref.interface("peer_pipe")
    statement = "Run bounded-buffer copies concurrently with revocation and cancellation. Drain half-closes, finish QUIC delivery, fail on break without retry. Three consecutive 5 s samples without incoming QUIC packets (including keepalives) end a silent stream despite multipath timer extensions. Record selected path from Iroh during transfer without recording payload."
    reads = [_discovery.state("routes")]
    effects = ["io"]
    preserves = [ref.invariant("identity"), ref.invariant("no_replay")]
}
ael.Operation(_proof, "exercise") {
    title = "Exercise"
    statement = "Drive the release image and live Compose matrices and fault sequence. Fail on missing, stale or duplicate machines, wrong targets, exits, hostnames, paths, unexpected admission, deadline or missing observations."
    satisfies = [ref.requirement("matrix"), ref.requirement("faults")]
    effects = ["io"]
}
ael.Operation(_proof, "extensions") {
    title = "Assert real feature outcomes"
    statement = "In a separate private Compose project, measure both translated IPv4 mappings against actual gateway addresses and direct data. Force relay, kill the leader and check active authority, relay-only calls, grants, denials, recovery and new joins. Check device, ACL and diagnostics outcomes in requirement.extension_evidence using real commands and bounded observations; no substitutions."
    satisfies = [ref.requirement("extension_evidence")]
    effects = ["io"]
}
ael.Flow("enrollment") {
    title = "Enroll an installation"
    mode = "pipeline"
    trigger = "connect with an invitation"
    statement = "Derive a private bearer via keyed BLAKE3 over the machine name and canonical trusted origin set using the installation key. Prove possession using a signed enrollment request, never a claimed ID for a control session."
    steps = ["Look for the private enrollment marker or a new invitation.", "Try verified device bootstrap first, rotating through trusted servers.", "On 401 send the signed claim to the leader, which serializes consumption with revocation.", "On a lost reply recheck device bootstrap before retrying. Mark the credential locally only after confirmation.", "Run ordinary authenticated relay and control Join under the registered identity. Reject expired or conflicting claims."]
    satisfies = [ref.requirement("devices")]
}

ael.Flow("supervision") {
    title = "Service lifecycle"
    mode = "pipeline"
    trigger = "daemon setup, boot or native restart"
    statement = "Registration contains an absolute executable and launch environment, never role flags or mesh settings. Keep service availability distinct from configuration validity and mesh connectivity."
    steps = [_app.operation("service"), "Observe stable YAML and validate the selected role.", _app.operation("run"), "Keep observing the default path until an explicit stop or a valid change."]
    satisfies = [ref.requirement("service")]
}
ael.Flow("startup") {
    title = "Startup"
    mode = "pipeline"
    trigger = "server or connect"
    statement = "Load private identity first. Only server starts relay. Set up the local peer before any publication, including hub. Only connect goes through network join."
    steps = [_config.operation("load"), "Bind private operator and optional peer endpoints.", _app.operation("run"), "Bind the Iroh endpoint. Servers start TLS, relay and QAD and wait for relay connectivity. New devices complete enrollment.", "Enable concurrent peer acceptance and IPC if named.", "Start discovery election with optional active hub or follow remote control.", "Publish routes; peer registry can now probe."]
    preserves = [ref.invariant("route_first")]
    satisfies = [ref.requirement("server_roles"), ref.requirement("join_once")]
}
ael.Flow("converge") {
    title = "Converge"
    mode = "reconcile"
    watches = [_discovery.state("routes")]
    statement = "Every join, reconnect, hint update, leave or expiry publishes a full replacement before any probe. A timer rechecks drift and retries failures independently of new joins."
    steps = ["Directory serializes updates and broadcast.", "Remote follow or local hub replaces the watch value, revoking missing routes immediately.", _registry.operation("sync"), "hc add probes via the already running tunnel. No reciprocal wait."]
    satisfies = [ref.requirement("coexist"), ref.requirement("membership")]
}
ael.Flow("forward") {
    title = "Forward"
    mode = "pipeline"
    trigger = "hc add probe or hc dial"
    statement = "One stream attempt per wrapper invocation, with destination authorization before any hc bytes."
    steps = [_tunnel.operation("wrap"), _tunnel.operation("listen"), _tunnel.operation("receive"), _tunnel.operation("pump"), "Drain or abort, reap child. Only hc may start an independent redial."]
    satisfies = [ref.requirement("transparent")]
}
ael.Flow("partition") {
    title = "Partition"
    mode = "recovery"
    recovers = [_discovery.state("directory"), _discovery.state("routes"), _registry.state("owned")]
    statement = "Differentiate loss of a member from loss of the server. A peer isolated from control may retain old routes, but cannot bypass the other endpoint's fresh view."
    steps = ["Without Leave keep a lease until 30 s since last heartbeat.", _discovery.operation("maintain"), "Connected peers revoke expired ID and reconcile. The disconnected side keeps its last list, including direct hints, with no outage timeout.", _discovery.operation("follow"), "On first fresh roster discard absent authorization even if registration deletion waits for server rebuild.", _registry.operation("sync")]
    satisfies = [ref.requirement("availability"), ref.requirement("membership")]
}
ael.Flow("failover") {
    title = "Handle server crash"
    mode = "recovery"
    recovers = [_discovery.state("directory"), _discovery.state("routes")]
    statement = "Standby relay stays available while waiting for the discovery lock. Authority is rebuilt from committed grants and fresh authenticated joins, never cached routes."
    steps = ["Leader process exits and releases the lock.", _access.operation("elect"), _discovery.operation("maintain"), "Clients rotate origins and Iroh home relays.", _discovery.operation("follow"), "Authorized peers reconnect; new invitations, joins and revocation use the same book. Returning former leader is standby."]
    satisfies = [ref.requirement("redundancy")]
}
ael.Decision("single_writer") {
    title = "Single discovery writer, independent relays"
    statement = "Use an exclusive server-only file lock and atomic device ledger for a small private HA deployment. Each relay runs independently. Admission changes are durable, heartbeat leases are rebuilt."
    rationale = "Single consumption and permanent revocations survive one server failure without conflicting rosters. Requires reliable shared storage with locks, equal settings and bounded clock skew. A live but network-isolated lock holder prevents promotion. A fresh roster may interrupt service until reconnect."
    governs = [_access, _relay, _discovery]
    motivated_by = [ref.requirement("devices"), ref.requirement("redundancy")]
    rejected_alternatives = { independent = "Independent writers could redeem a token twice or accept a revoked device after failover." }
}
ael.Decision("grant_boundary") {
    title = "Authenticate membership and authorize streams separately"
    statement = "Use device-bound enrollment for selective admission. Apply directional rules at the tunnel, independent of hc registration. The default shared-secret mode is for a fully trusted mesh only."
    rationale = "Persisting a name-to-ID grant prevents a later join from claiming privilege after lease expiry. A permitted client retains all rights of the remote account. Metadata and direct-peer policy cannot sandbox commands or prevent onward account access."
    governs = [_access, _roster, _tunnel, _registry]
    motivated_by = [ref.requirement("direction"), ref.requirement("devices")]
    rejected_alternatives = { local = "Hiding registrations alone would not block direct peer streams." }
}

ael.Decision("core_boundary") {
    title = "Core boundary"
    statement = "Only the peer owns local machines. The CLI composes independent discovery and relay with optional registry and tunnel. Leave command semantics and redial to the pinned core."
    rationale = "Discovery needs identity and leases, not access to a local account or a blocking add probe. Separate workers avoid reciprocal deadlock. Each dial costs wrapper and connect processes and requires a stable PATH."
    governs = [_app, _relay, _discovery, _registry, _tunnel]
    motivated_by = [ref.requirement("server_roles"), ref.requirement("transparent")]
    rejected_alternatives = { central_registry = "Cannot safely manage another user's local entries and would require hc even on an unnamed server.", shell = "Evaluating remote text adds a second execution API." }
}
ael.Decision("full_views") {
    title = "Full views"
    statement = "Broadcast complete ordered snapshots, closing a lagged session for rejoin."
    rationale = "One fresh list repairs missed events without a durable log. Each push costs roster-sized bytes per recipient."
    governs = [_discovery, _roster]
    motivated_by = [ref.requirement("membership")]
    rejected_alternatives = { deltas = "A dropped removal would require gap detection, replay and retained history." }
}
ael.Decision("offline_authority") {
    title = "Offline authority"
    statement = "Keep a server-scoped in-memory allowlist through control loss, then revoke absent IDs on the first fresh snapshot independently of delayed cleanup."
    rationale = "New and existing direct dials remain usable, at the cost of stale revocation during isolation. Authorization starts empty at daemon boot; a rebuilding server can temporarily interrupt access but does not churn registrations."
    governs = [_discovery, _tunnel, _registry]
    motivated_by = [ref.requirement("availability"), ref.requirement("coexist")]
    rejected_alternatives = { local_ttl = "Would cut off trusted peers after grace in a server outage.", trust_registry = "User-controlled entries and deferred deletions would accidentally authorize strangers." }
}

impl.Bind(_app) { owns = [impl.glob("src/main.rs"), impl.glob("src/daemon.rs"), impl.glob("src/daemon/*.rs")] }
impl.Bind(_config) { owns = [impl.glob("src/config.rs"), impl.glob("src/ipc.rs"), impl.glob("src/windows.rs")] }
impl.Bind(_relay) { owns = [impl.glob("src/relay.rs")] }
impl.Bind(_roster) {
    owns = [impl.glob("src/roster.rs")]
    code = [impl.symbol("Table"), impl.symbol("Lease"), impl.symbol("Member"), impl.symbol("Roster"), impl.symbol("Hints")]
}
impl.Bind(_access) {
    owns = [impl.glob("src/access.rs")]
    code = [impl.symbol("Authority::manage_templates")]
}
impl.Bind(_admin) { owns = [impl.glob("src/admin.rs")] }
impl.Bind(_health) {
    owns = [impl.glob("src/health.rs")]
    code = [
        impl.symbol("Health"), impl.symbol("Health::control"), impl.symbol("Health::heartbeat"),
        impl.symbol("Health::lost"), impl.symbol("Health::track"), impl.symbol("Health::link"),
        impl.symbol("network"), impl.symbol("path", file="src/health.rs")
    ]
}
impl.Bind(_discovery) { owns = [impl.glob("src/discovery.rs")] }
impl.Bind(_registry) { owns = [impl.glob("src/registry.rs")] }
impl.Bind(_tunnel) { owns = [impl.glob("src/tunnel.rs")] }
impl.Bind(_proof) {
    owns = [impl.glob("proof.py"), impl.glob("features.py"), impl.glob("Dockerfile"), impl.glob("compose.yaml"), impl.glob("compose.features.yaml"), impl.glob("e2e/**")]
}

impl.Bind(_app.operation("service")) {
    code = [
        impl.symbol("command", file="src/daemon.rs"), impl.symbol("supervise"), impl.symbol("check", file="src/daemon.rs"), impl.symbol("prepare", file="src/daemon.rs"),
        impl.symbol("setup", file="src/daemon/linux.rs"), impl.symbol("inspect", file="src/daemon/linux.rs"), impl.symbol("remove", file="src/daemon/linux.rs"),
        impl.symbol("setup", file="src/daemon/macos.rs"), impl.symbol("inspect", file="src/daemon/macos.rs"), impl.symbol("remove", file="src/daemon/macos.rs"),
        impl.symbol("setup", file="src/daemon/windows.rs"), impl.symbol("inspect", file="src/daemon/windows.rs"), impl.symbol("remove", file="src/daemon/windows.rs"),
        impl.symbol("service_main"), impl.symbol("restart", file="src/daemon/windows.rs")
    ]
}
impl.Bind(_app.operation("run")) {
    code = [impl.symbol("Cli"), impl.symbol("main"), impl.symbol("Daemon::prepare"), impl.symbol("drive"), impl.symbol("run", file="src/main.rs"), impl.symbol("accept", file="src/main.rs")]
}
impl.Bind(_config.config("settings")) {
    code = [impl.symbol("Settings"), impl.symbol("Mcp"), impl.symbol("Selector"), impl.symbol("Enrollment"), impl.file("config.example.yaml"), impl.file("config.invite.yaml")]
}
impl.Bind(_config.state("key")) { code = [impl.symbol("identity", file="src/config.rs")] }
impl.Bind(_config.operation("load")) {
    code = [
        impl.symbol("load"), impl.symbol("origins"), impl.symbol("credential"), impl.symbol("valid_bearer"), impl.symbol("digest"),
        impl.symbol("Mesh::primary"), impl.symbol("Mesh::device"), impl.symbol("Mesh::marker"),
        impl.symbol("Server::tls"), impl.symbol("session_dir"), impl.symbol("path", file="src/config.rs"), impl.symbol("parse", file="src/config.rs"),
        impl.symbol("bind", file="src/ipc.rs"), impl.symbol("bind", file="src/windows.rs"), impl.symbol("upload", file="src/windows.rs"), impl.symbol("private_dir", file="src/windows.rs")
    ]
}
impl.Bind(_access.state("book")) {
    code = [impl.symbol("Book"), impl.symbol("Device"), impl.symbol("Invitation"), impl.symbol("Authority::commit"), impl.symbol("Authority::subscribe")]
}
impl.Bind(_access.operation("issue")) {
    code = [
        impl.symbol("Authority::invite"), impl.symbol("Authority::enroll"), impl.symbol("Authority::revoke"), impl.symbol("Authority::relay_token"),
        impl.symbol("Book::redeem"), impl.symbol("Book::authorized"), impl.symbol("Book::by_token"), impl.symbol("Book::revoked")
    ]
}
impl.Bind(_access.operation("elect")) {
    code = [impl.symbol("Authority::open"), impl.symbol("Authority::elect"), impl.symbol("Authority::activate"), impl.symbol("Authority::active")]
}
impl.Bind(ref.interface("enroll")) {
    code = [impl.symbol("claim"), impl.symbol("enroll"), impl.symbol("redeem")]
}
impl.Bind(ref.interface("operator")) {
    code = [impl.symbol("Request", file="src/admin.rs"), impl.symbol("Reply", file="src/admin.rs"), impl.symbol("call", file="src/admin.rs"), impl.symbol("query", file="src/admin.rs"), impl.symbol("Live::handle")]
}
impl.Bind(_admin.operation("dispatch")) {
    code = [impl.symbol("Live::serve"), impl.symbol("Live::dispatch"), impl.symbol("Operator::dispatch"), impl.symbol("Operator::status"), impl.symbol("print_status"), impl.symbol("expiry")]
}
impl.Bind(_relay.operation("serve")) {
    code = [impl.symbol("serve"), impl.symbol("handlers"), impl.symbol("bearer"), impl.symbol("Gate::on_connect")]
}
impl.Bind(_relay.operation("endpoint")) { code = [impl.symbol("endpoint")] }
impl.Bind(_relay.operation("bootstrap")) { code = [impl.symbol("bootstrap")] }

impl.Bind(_roster.operation("allows")) {
    code = [impl.symbol("Rule"), impl.symbol("Policy"), impl.symbol("Policy::validate"), impl.symbol("Policy::allows"), impl.symbol("Roster::allows")]
}
impl.Bind(_roster.operation("change")) {
    code = [
        impl.symbol("valid_name"), impl.symbol("terminal_id", file="src/roster.rs"), impl.symbol("Table::join"), impl.symbol("Table::current"),
        impl.symbol("Table::heartbeat"), impl.symbol("Table::leave"), impl.symbol("Table::maintain"),
        impl.symbol("Table::snapshot"), impl.symbol("Roster::validate"), impl.symbol("Roster::route")
    ]
}
impl.Bind(_roster.operation("retry")) { code = [impl.symbol("retry")] }
impl.Bind(_discovery.state("directory")) { code = [impl.symbol("Directory"), impl.symbol("Directory::members")] }
impl.Bind(_discovery.state("routes")) { code = [impl.symbol("Routes"), impl.symbol("Publisher")] }
impl.Bind(ref.interface("control")) {
    code = [impl.symbol("ALPN", file="src/discovery.rs"), impl.symbol("Frame", file="src/discovery.rs"), impl.symbol("input"), impl.symbol("read"), impl.symbol("send", file="src/discovery.rs")]
}
impl.Bind(_discovery.operation("accept")) {
    code = [impl.symbol("Directory::accept"), impl.symbol("Directory::publish")]
    verified_by = [impl.symbol("catalog_waiter_does_not_block_roster", purpose="Queue a template delivery and then a roster behind the same lease lock on an admitted connection. Releasing it unblocks both streams.")]
}
impl.Bind(_discovery.operation("maintain")) { code = [impl.symbol("Directory::maintain"), impl.symbol("Directory::new")] }
impl.Bind(_discovery.operation("follow")) {
    code = [impl.symbol("follow"), impl.symbol("join"), impl.symbol("session"), impl.symbol("hints"), impl.symbol("revoke_self")]
}

impl.Bind(_registry.state("owned")) { code = [impl.symbol("Owned"), impl.symbol("save")] }
impl.Bind(_registry.operation("diff")) { code = [impl.symbol("diff"), impl.symbol("Action")] }
impl.Bind(_registry.operation("sync")) { code = [impl.symbol("sync"), impl.symbol("machine")] }
impl.Bind(_tunnel.operation("listen")) { code = [impl.symbol("Peer::listen"), impl.symbol("Peer::dial")] }
impl.Bind(_tunnel.operation("wrap")) { code = [impl.symbol("wrap"), impl.symbol("forward"), impl.symbol("REQUEST")] }
impl.Bind(_tunnel.operation("receive")) { code = [impl.symbol("Peer::receive"), impl.symbol("Peer::route"), impl.symbol("Peer::authorize")] }
impl.Bind(_tunnel.operation("ping")) { code = [impl.symbol("Peer::ping"), impl.symbol("Peer::echo"), impl.symbol("PING_ALPN")] }
impl.Bind(_tunnel.operation("pump")) { code = [impl.symbol("Peer::pump"), impl.symbol("broken"), impl.symbol("clean_close")] }
impl.Bind(ref.interface("peer_pipe")) { code = [impl.symbol("ALPN", file="src/tunnel.rs"), impl.symbol("OPEN"), impl.symbol("READY")] }

impl.Bind(_proof.operation("exercise")) {
    code = [impl.symbol("exercise"), impl.file("Dockerfile"), impl.file("compose.yaml")]
}
impl.Bind(_proof.operation("extensions")) {
    code = [impl.symbol("extensions"), impl.file("compose.features.yaml")]
}
impl.Bind(ref.requirement("devices")) {
    verified_by = [
        impl.symbol("admission", purpose="Requires expiry, name binding, one-time redemption and refusal of shared admission at both bootstrap and relay."),
        impl.symbol("policy_change_revalidates_persisted_invites", purpose="Reopens the real ledger with a policy, rejects a previously unbound invitation and signed empty-credential digest, and redeems a properly bound invitation."),
        impl.symbol("empty_credentials_never_authorize", purpose="Denies empty bootstrap, relay and control credentials even with a matching stored digest."),
        impl.symbol("missing_and_empty_bearers_are_not_tokens", purpose="Rejects absent and empty bearer headers at the HTTP authentication boundary."),
        impl.symbol("revocation", purpose="Interrupts a live call, removes the revoked peer's relay and routes and checks surviving access.")
    ]
}
impl.Bind(ref.requirement("direction")) {
    verified_by = [
        impl.symbol("nat_and_access", purpose="Asserts exact one-way registration, real successful and denied calls, manual probe denial and ping."),
        impl.symbol("destination_enforces_direction", purpose="Dials the forbidden direction over native loopback QUIC without wrap; both hc and echo must reject the known caller.")
    ]
}
impl.Bind(ref.requirement("qad")) {
    verified_by = [impl.symbol("nat_and_access", purpose="Compares observed external mappings, exchanged hints, NAT counters and active direct traffic behind two gateways.")]
}
impl.Bind(ref.requirement("diagnostics")) {
    verified_by = [
        impl.symbol("connection", purpose="Checks reported control liveness, heartbeat age, real selected address, RTT and relay connectivity."),
        impl.symbol("diagnostics", purpose="Forces a real registry collision, observes a nonzero doctor result and checks automatic repair after removal."),
        impl.symbol("offline", purpose="Demonstrates control degradation while direct paths still work.")
    ]
}
impl.Bind(ref.requirement("redundancy")) {
    verified_by = [impl.symbol("failover", purpose="Kills the active server with peer UDP blocked. Requires new relay traffic and fresh wrappers within 90 seconds, stable grants, revocations, new admission and a single leader on return.")]
}
impl.Bind(ref.requirement("extension_evidence")) {
    verified_by = [impl.symbol("extensions", purpose="Exercises all five additions with private origins, independent cores and two translating networks.")]
}
impl.Bind(ref.requirement("matrix")) {
    verified_by = [
        impl.symbol("matrix", purpose="Requires the exact connected registry on each participant and executes every ordered pair."),
        impl.symbol("matches", purpose="Checks unique names, via and exact install IDs against actual machine JSON."),
        impl.symbol("call", file="proof.py", purpose="Requires successful exit, destination hostname and, for path runs, a timestamped selected-path sample during the invocation.")
    ]
}
impl.Bind(ref.requirement("faults")) {
    verified_by = [
        impl.symbol("offline", purpose="Forces fresh wrappers past grace and completes the matrix before server restart."),
        impl.symbol("paths", purpose="Blocks only inter-peer UDP and requires selected relay then selected direct for all six calls."),
        impl.symbol("impairment", purpose="Requires actual packet drops and repeated bidirectional calls with delay and loss, then the full matrix.")
    ]
}
impl.Bind(ref.invariant("identity")) {
    verified_by = [impl.symbol("outage_peer", purpose="Requires two explicit ID rejections over restored direct links and identical EndpointId after restart.")]
}
impl.Bind(ref.invariant("owned_only")) {
    verified_by = [impl.symbol("outage_peer", purpose="Requires removal of the expired registration while preserving the other exact target and restoring the dropped peer on rejoin.")]
}
impl.Bind(ref.invariant("no_replay")) {
    verified_by = [impl.symbol("outage_peer", purpose="Interrupts an in-flight remote program after its first append and requires exactly one marker after rejoin.")]
}
impl.Bind(ref.invariant("route_first")) {
    unverified = [impl.Gap { reason = "Convergence proves eventual reachability, not the exact ordering of the first route publication, listener readiness and first add probe, or membership lock duration." }]
}
impl.Bind(ref.invariant("single_session")) {
    unverified = [impl.Gap { reason = "Restart and lease drills do not race a stale heartbeat or Leave against a newer session for the same ID." }]
}
