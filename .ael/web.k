import ael
import ael.impl
import ael.ref

ael.Requirement("web_development") {
    title = "Web development"
    statement = "Developers can run and package the Native Shell web client from the repository root without building the daemon."
}

ael.Requirement("dashboard") {
    title = "Opt-in dashboard"
    statement = "A top-level dashboard mapping enables the bundled dark-only dashboard at /dashboard on the existing HTTPS server. Omission or the connect role exposes no dashboard. Require either auth: false or auth with a nonempty username and password."
    description = "Operate: the operator signs in with two labeled fields and one primary action in the existing dark Native Shell layout. Use default theme tokens, masked password entry, keyboard submission, focus and press feedback, inline errors and a busy state. Offer sign out only for an authenticated session."
}

ael.Component("web") {
    title = "Native Shell dashboard"
    statement = "Serve the embedded Native Shell client, dashboard content and dashboard sessions independently of mesh credentials and administrative IPC."
    description = "Run herdrd server with dashboard enabled for the full application. Run nsh package --target web to build .nsh/out/herdrd/."
    uses = [ref.component("config")]
    satisfies = [ref.requirement("web_development"), ref.requirement("dashboard")]
}

ael.Operation(ref.component("web"), "serve") {
    title = "Serve dashboard"
    statement = "Register the sign-in shell and assets under /dashboard. GET /dashboard/api/hello returns the greeting only for a valid session or explicit auth: false. Never embed the greeting or credentials in the public client."
    description = "Only POST /dashboard/api/session accepts Basic credentials over TLS, independent of relay bearer tokens. Throttle failed attempts without identifying the wrong field. Issue a random HttpOnly, Secure, SameSite=Strict cookie scoped to the dashboard API, check expiry on the server and revoke it on DELETE /dashboard/api/session. Do not cache API responses."
    effects = ["io"]
    satisfies = [ref.requirement("dashboard")]
}

ael.Decision("dashboard_sessions") {
    title = "Keep dashboard sessions in memory"
    statement = "An opaque browser cookie identifies an eight-hour server-side session. Stopping the dashboard discards all sessions."
    rationale = "The relay's synchronous HTTPS handlers can verify a sign-in header without blocking on a request body. Server-side sessions support sign-out and credential changes without persistent storage or credentials in browser storage."
    rejected_alternatives = { separate_listener = "The operator wants one hostname, port and certificate.", client_only = "A client-only screen would leave the dashboard content public." }
    motivated_by = [ref.requirement("dashboard")]
    governs = [ref.component("web")]
}

ael.Decision("web_toolchain") {
    title = "Embed the dashboard"
    statement = "Cargo packages the Native Shell web target and embeds the static output in the herdrd executable."
    rationale = "Source builds need the NSH CLI, but deployed services need neither a separate web server nor a directory of assets."
    motivated_by = [ref.requirement("web_development"), ref.requirement("dashboard"), ref.constraint("distribution")]
    governs = [ref.component("web")]
}

impl.Bind(ref.component("web")) {
    owns = [impl.glob("web/**"), impl.glob("build.rs"), impl.glob("src/dashboard.rs")]
    code = [impl.file("nsh.json"), impl.file("web/App.tsx"), impl.file("build.rs")]
}
impl.Bind(ref.component("web").operation("serve")) { code = [impl.file("src/dashboard.rs")] }
