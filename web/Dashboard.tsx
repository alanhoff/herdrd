import { appInfo, computed, effect, Scroll, signal, Text, untracked, View, windowSize, type ScrollRef } from "nsh";
import { Button, Tab, Tabs } from "nsh/base";
import { Head } from "nsh/web";
import { Health } from "./Health";
import { Templates } from "./Templates";
import { Machines } from "./Machines";
import { Action, Choice, ghost, Icon, machineStatus, Modal, Notice, Status } from "./ui";
import { Overview } from "./Overview";
import { Activity } from "./Activity";
import { Favorite, Favorites, Workflows } from "./Workflows";
import { address, message, same, workspace, type Line, type TabRef, type TerminalRecord } from "./control";
import { ExecResult, Programs, type Exec } from "./Programs";
import { Viewer } from "./Terminal";
import { Files } from "./Files";
import { transfers } from "./Transfers";

export const session = "/dashboard/api/session";

export type Machine = {
  id: string;
  name: string;
  state: keyof typeof machineStatus;
  last_heartbeat_secs?: number | null;
};

export type Snapshot = {
  authenticated: boolean;
  sso?: string;
  origin: string;
  browser_origin: string;
  enrollment: "invite" | "shared";
  checked: number;
  members: Machine[] | null;
  status: {
    id: string;
    version: string;
    name?: string;
    role: "leader" | "standby";
    healthy: boolean;
    issues: string[];
    peers: { id:string; can_dial:boolean; outbound?:{selected:string;rtt_ms:number};inbound?:{selected:string;rtt_ms:number} }[];
    network: {
      relays: { url: string; connected: boolean; denied: boolean; incompatible: boolean }[];
      qad: { ipv4: string | null; ipv6: string | null } | null;
    };
  };
};

const views = [
  { name: "Machines", icon: "monitor" },
  { name: "Programs", icon: "programs" },
  { name: "Files", icon: "files" },
  { name: "Terminal", icon: "programs" },
  { name: "Templates", icon: "file" },
  { name: "Agents", icon: "agents" },
  { name: "Activity", icon: "activity" },
  { name: "Workflows", icon: "workflow" },
  { name: "Health", icon: "pulse" },
] as const;

type ViewName = typeof views[number]["name"] | "Overview";
const tabKey = (tab: TabRef) => tab.target.endpoint + "/" + tab.target.core + "/" + tab.terminal;

export function Dashboard(props: {
  data: Snapshot;
  refresh: () => void;
  loading: boolean;
  stale: boolean;
  signOut: () => void;
}) {
  const view = signal<ViewName>("Machines");
  const receipts = signal(false);
  const client = workspace(props.data.browser_origin, props.data.status.id, props.refresh, line => {
    const endpoint = line.target.endpoint;
    return props.data.members?.some(m=>m.id===endpoint && m.state==="revoked") ||
      props.data.status.peers.some(p=>p.id===endpoint && !p.can_dial);
  },()=>view.set("Terminal"));
  effect(() => { props.data.checked; untracked(() => client.restrict()); });
  const jobs = transfers(client);
  const named = () => props.data.status.role === "leader" && !!props.data.status.name;
  const target = signal("");
  let pane: ScrollRef | undefined;
  let folder:string|undefined;
  const selected = computed(() => client.lines().find(l => l.target.endpoint === target()));
  const problem = signal("");
  const spawning = signal(false);
  const active = computed(() => client.tabs().find(t => tabKey(t) === client.currentTab()) || client.tabs().at(-1));
  effect(() => {
    if (!client.tabs().length && view()==="Terminal") view.set("Programs");
    if (!client.unknown().length) receipts.set(false);
  });
  let interactive = false;
  const navigation = computed(() => views.filter(v => v.name === "Machines" || v.name === "Health"
    || (v.name === "Templates" && props.data.status.role === "leader")
    || (named() && (v.name !== "Terminal" || client.tabs().length))));
  effect(() => {
    const allow = named();
    untracked(() => client.enable(allow));
  });
  function navigate(name: ViewName, path?:string) {
    folder=path;
    problem.set("");
    interactive = false;
    if (view() !== name && view() !== "Terminal") pane?.scrollTo({y:0,animated:false});
    view.set(name);
  }
  function select(endpoint: string) {
    folder=undefined;
    target.set(endpoint);
    problem.set("");
  }
  function attach(line: Line, terminal: string, observe: boolean) {
    const tab = {target: line.target, terminal};
    const key = tabKey(tab);
    interactive = !observe;
    if (!client.tabs().some(t => tabKey(t) === key)) client.setTabs([...client.tabs(),tab]);
    client.selectTab(key);
    view.set("Terminal");
  }
  function detach(tab: TabRef) {
    interactive = false;
    client.setTabs(client.tabs().filter(t => tabKey(t) !== tabKey(tab)));
    if (!client.tabs().length) navigate("Programs");
  }
  async function shell() {
    const line = selected();
    if (!line || spawning()) return;
    spawning.set(true);
    problem.set("");
    try {
      const r = await client.call<TerminalRecord>("run",line.target,{});
      if (r.reason==="spawn_pending" || !r.pid) problem.set("Waiting for start. Check the Programs list before starting another shell.");
      else if (selected() && same(selected()!.target,line.target) && (view()==="Programs" || view()==="Overview")) attach(line,address(r),false);
    } catch(e) { problem.set(message(e)); }
    finally { spawning.set(false); }
  }
  const compact = computed(() => windowSize().width < 880 || windowSize().height < 660);
  const signingOut = signal(false);
  const logoutError = signal(false);

  async function signOut() {
    signingOut.set(true);
    try {
      const response = await fetch(session, { method: "DELETE", redirect: "error" });
      if (!response.ok) throw new Error();
      props.signOut();
    } catch {
      logoutError.set(true);
      signingOut.set(false);
    }
  }

  const account = () => (
    <If when={props.data.authenticated} else={
      <View class={compact() ? "items-end" : "px-3"}>
        {props.data.sso ? <Text class="text-sm text-muted-foreground">Single sign-on</Text> : <>
          <Text class="text-sm font-medium text-warning">Sign-in off</Text>
          <Text class="text-sm text-warning">Full access for everyone</Text>
        </>}
      </View>
    }>
      <Button onPress={signOut} disabled={signingOut()} class={ghost}>
        <Icon name="logout" />
        <Text class="text-sm text-muted-foreground">{signingOut() ? "Signing out…" : "Sign out"}</Text>
      </Button>
    </If>
  );

  return (
    <View class={compact() ? "flex-1" : "flex-1 flex-row"}>
      <Head title={`${view()} · ${appInfo().name}`} />
      <View web={{element:"nav"}} class={compact()
        ? "gap-2 border-b border-border bg-sidebar px-4 py-3"
        : "w-[220px] gap-8 border-r border-border bg-sidebar px-3 py-6"}>
        <View class="flex-row items-center justify-between">
          <View class="flex-row items-center gap-2 px-2">
            <Icon name="mark" size={26} tone="foreground" />
            <Text class="text-xl font-semibold text-foreground">{appInfo().name}</Text>
          </View>
          {compact() && account()}
        </View>
        <If when={!compact()} else={
          <Choice label="Dashboard views" value={view() === "Overview" ? "Machines" : view()}
            items={navigation().map(v => ({value:v.name,title:v.name}))} set={name => navigate(name as ViewName)} />
        }>
          <Tabs accessibilityLabel="Dashboard views" orientation="vertical" class="gap-1">
            <Each of={navigation()} key={v=>v.name}>{item => (
              <Tab selected={view() === item().name || view() === "Overview" && item().name === "Machines"}
                onPress={() => navigate(item().name)}
                class="h-10 flex-row items-center gap-3 rounded-(--radius) px-3 hover:bg-accent/60 selected:bg-accent focus-visible:ring-2 focus-visible:ring-ring">
                <Icon name={item().icon} size={18} tone={view() === item().name ? "foreground" : "muted-foreground"} />
                <Text class={view() === item().name ? "text-sm font-semibold text-foreground" : "text-sm font-medium text-muted-foreground"}>
                  {item().name}
                </Text>
                {item().name === "Terminal" && <Text class="text-xs text-muted-foreground">{client.tabs().length}</Text>}
              </Tab>
            )}</Each>
          </Tabs>
        </If>
        {client.unknown().length>0 && <Action label={"Check outcomes ("+client.unknown().length+")"} run={()=>receipts.set(true)} />}
        {receipts() && <Modal title="Action outcomes" close={()=>receipts.set(false)}>
          <Each of={client.unknown()} key={v=>v.id}>{item=>(
            <View class="gap-2 border-t border-border pt-3">
              <Text class="font-medium text-foreground">{item().action+" · "+(client.find(item().target)?.name || item().target.endpoint.slice(0,10))}</Text>
              <Notice text={item().note || "Checking the original request. It won’t be repeated."} />
              {item().action==="exec" && !!item().result && <ExecResult value={item().result as Exec} />}
              {(item().action==="run" || item().action==="update") && !!item().result && <View class="items-start gap-1">
                <Text class="font-mono text-sm text-foreground">{(item().result as TerminalRecord).address}</Text>
                <Action label="Inspect output" disabled={!client.connected(item().target)} run={()=>{
                  const line=client.find(item().target);
                  if(line) { attach(line,address(item().result as TerminalRecord),true);receipts.set(false); }
                }} />
              </View>}
              <View class="items-start"><Action label="Dismiss" kind="quiet" run={()=>client.forget(item().id)} /></View>
            </View>
          )}</Each>
        </Modal>}
        {!compact() && (
          <View class="flex-1 justify-end gap-3">
            <View class="gap-1.5 border-b border-border px-3 pb-5">
              <Text class="text-sm font-medium text-foreground" style={{ numberOfLines: 1 }}>{new URL(props.data.origin).host}</Text>
              <View class="flex-row items-center gap-2">
                <View class={props.data.status.healthy && !props.stale ? "h-2 w-2 rounded-full bg-healthy" : "h-2 w-2 rounded-full bg-warning"} />
                <Text class="text-xs text-muted-foreground">{props.stale ? "Not connected" : props.data.status.healthy ? "Healthy" : "Degraded"}</Text>
              </View>
            </View>
            <View class="items-start">{account()}</View>
          </View>
        )}
      </View>
      <If when={view() !== "Terminal"}>
        <Scroll ref={pane} class="flex-1" contentClass="grow items-center">
          <View class={compact() ? "w-full gap-5 px-4 py-5" : "w-full max-w-[1240px] gap-7 px-10 py-10"}>
            <Notice error={logoutError() ? "Couldn’t sign out. Try again." : props.stale ? "Can’t reach the server. Showing the last update. Retrying…" : problem()} />
            <If when={view() === "Machines"}>
              <Machines data={props.data} refresh={props.refresh} signOut={props.signOut}
                open={named() ? endpoint => { select(endpoint); navigate("Overview"); } : undefined} />
            </If>
            <If when={view() === "Health"}>
              <Health data={props.data} refresh={props.refresh} loading={props.loading} />
            </If>
            <If when={view() === "Templates"}><Templates /></If>
            <If when={view()==="Activity"}><Activity client={client} attach={attach} /></If>
            <If when={view() !== "Machines" && view() !== "Health" && view() !== "Templates" && view()!=="Activity"}>
              <View class="flex-row flex-wrap items-center justify-between gap-3">
                <Text role="header" accessibilityLevel={1} class="text-2xl font-semibold text-foreground">{view()}</Text>
                <If when={selected()}>
                  <View class="shrink" style={{maxWidth: Math.min(320,windowSize().width-32)}}>
                    <Choice label="Target machine" items={client.lines().map(l => ({title:l.name+(l.local ? " (hub)" : ""),value:l.target.endpoint}))}
                      value={target()} set={select} />
                  </View>
                </If>
              </View>
              <If when={view()==="Workflows"}><Favorites client={client} open={link=>{
                const line=client.lines().find(l=>l.target.endpoint===link.endpoint && l.target.core===link.core);
                if(!line) return;
                select(link.endpoint);
                if(link.terminal) attach(line,link.terminal,true);
                else navigate(link.path?"Files":"Overview",link.path);
              }}/></If>
              <If when={!client.online()}><View class="items-start gap-2">
                <Notice text={client.problem() || "Connecting to the hub…"} />
                <Action label="Retry now" run={client.retry} />
              </View></If>
              <If when={!selected() && client.online()}>
                <Text class="text-sm text-muted-foreground">{target() ? "This machine is unavailable. Choose another machine." : "Choose a machine."}</Text>
                <View class="border-t border-border">
                  <Each of={client.lines()} key={l => l.target.endpoint}>{l => (
                    <Button onPress={() => select(l().target.endpoint)} accessibilityLabel={"Select " + l().name}
                      class="h-16 flex-row items-center gap-3 border-b border-border px-2 hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring">
                      <Icon name={l().local ? "server" : "monitor"} />
                      <Text class="flex-1 text-base font-medium text-foreground" style={{numberOfLines:1}}>{l().name}</Text>
                      <Status label={l().local ? "This hub" : l().state} tone={l().state === "connected" ? "healthy" : "warning"} />
                      <Icon name="next" />
                    </Button>
                  )}</Each>
                </View>
              </If>
              <Each of={client.lines().filter(l => l.target.endpoint === target())} key={l=>l.target.endpoint + l.target.core}>{line => (
                <View class="gap-5">
                  <If when={line().state !== "connected"}>
                    <View class="items-start gap-2">
                      <Notice error={line().why || line().state} />
                      <Action label="Reconnect machine" run={() => {void client.call("connect",line().target).then(client.targets).catch(e => problem.set(message(e)));}} />
                    </View>
                  </If>
                  <If when={view() === "Overview"}>
                    <View class="flex-row flex-wrap gap-2">
                      <Action label="Programs" kind="primary" icon="programs" run={() => navigate("Programs")} />
                      <Action label="Files" icon="files" run={() => navigate("Files")} />
                      <Action label="New terminal" run={shell} disabled={line().state !== "connected" || !client.online()} busy={spawning()} />
                      <Favorite client={client} line={line()} />
                    </View>
                    <Overview client={client} line={line()} data={props.data} attach={attach} />
                  </If>
                  <If when={view() === "Programs"}>
                    <Programs client={client} line={line()} attach={attach} shell={shell} />
                  </If>
                  <If when={view()==="Agents"}>
                    <Programs agents client={client} line={line()} attach={attach} shell={shell} />
                  </If>
                  <If when={view() === "Files"}>
                    <Files client={client} line={line()} transfers={jobs} folder={folder} />
                  </If>
                  <If when={view()==="Workflows"}><Workflows client={client} line={line()} attach={attach}/></If>
                </View>
              )}</Each>
            </If>
          </View>
        </Scroll>
      </If>
        <View class={compact() ? "flex-1 flex-col gap-2 p-3" : "flex-1 flex-col gap-3 p-6"} style={{display:view()==="Terminal"?"flex":"none"}}>
          <If when={client.tabs().length > 1}>
            <View class="h-11">
              <Scroll horizontal contentClass="flex-row items-center gap-1">
                <Each of={client.tabs()} key={tabKey}>{tab => (
                  <Action label={(client.find(tab().target)?.name || tab().target.endpoint.slice(0,8)) + "/" + tab().terminal}
                    kind={active() && tabKey(active()!) === tabKey(tab()) ? undefined : "quiet"}
                    run={() => { interactive = false; client.selectTab(tabKey(tab())); }} />
                )}</Each>
              </Scroll>
            </View>
          </If>
          <Each of={client.tabs()} key={tabKey}>
            {tab => <Viewer client={client} tab={tab()} interactive={()=>interactive}
              active={view()==="Terminal" && !!active() && tabKey(active()!)===tabKey(tab())} detach={() => detach(tab())} />}
          </Each>
        </View>
    </View>
  );
}
