import { Buffer } from "buffer";
import { cleanup, computed, effect, resource, signal, Text, untracked, View, windowSize } from "nsh";
import { Button } from "nsh/base";
import { address, id, message, title, Uncertain, type Line, type TerminalRecord, type Workspace } from "./control";
import { Action, Choice, Field, Modal, Notice, Status } from "./ui";
import { labels, live, ProgramDetails, stateLabel } from "./ProgramDetails";
import { AgentLaunch } from "./Agents";

export type Attach = (line: Line, terminal: string, observe: boolean) => void;
export type Exec = { stdout: string; stderr: string; code?: number; signal?: number; truncated: boolean; timed_out: boolean; ms: number };
export const decode = (s: string) => Buffer.from(s, "base64").toString("utf8");

function pairs(input: string) {
  const data: Record<string, string> = Object.create(null);
  for (const row of input.split("\n").filter(Boolean)) {
    const split = row.indexOf("=");
    if (split <= 0 || !row.slice(0,split).trim()) throw Error("Use one name=value per line.");
    data[row.slice(0,split).trim()] = row.slice(split+1);
  }
  return data;
}

export function ExecResult(props: { value: Exec }) {
  return <View selectable class="gap-2">
    <Text role="status" class="text-sm font-medium text-foreground">
      {props.value.timed_out ? "Timed out" : props.value.signal ? "Signal " + props.value.signal : "Exit " + props.value.code}
      {" · " + props.value.ms + " ms" + (props.value.truncated ? " · Output truncated" : "")}
    </Text>
    <Each of={["stdout", "stderr"] as const}>{name => <View class="gap-1">
      <Text class="text-sm font-medium text-muted-foreground">{name()}</Text>
      <Output data={props.value[name()]} />
    </View>}</Each>
  </View>;
}

function Output(props:{data:string}) {
  const value = computed(() => decode(props.data));
  const offset = signal(0);
  const size = 8192;
  return <>
    <Text class="font-mono text-sm leading-5 text-foreground">{value().slice(offset(),offset()+size) || "No output"}</Text>
    {value().length>size && <View class="flex-row gap-2">
      <Action label="Previous" run={()=>offset.update(n=>n-size)} disabled={!offset()} />
      <Action label="Next" run={()=>offset.update(n=>n+size)} disabled={offset()+size>=value().length} />
    </View>}
  </>;
}

export function Launch(props: {
  client: Workspace; line: Line; attach: Attach; close: () => void; refresh: () => void;
  mode: "run" | "exec"; previous?: TerminalRecord;
}) {
  const shell = signal(false);
  const command = signal(props.previous?.argv[0] || "");
  const args = signal(props.previous ? JSON.stringify(props.previous.argv.slice(1)) : "");
  const cwd = signal(props.previous?.cwd || "");
  const env = signal("");
  const name = signal("");
  const labels = signal("");
  const keep = signal(false);
  const stdin = signal("");
  const timeout = signal("60");
  const more = signal(false);
  const busy = signal(false);
  const uncertain = signal(false);
  const error = signal("");
  const result = signal<Exec>();
  const program = signal<TerminalRecord>();
  const quick = () => props.mode === "exec";
  const selected = props.line;
  let operation = "";
  cleanup(()=>{if(busy()) props.client.track(operation);});
  async function send() {
    if (busy() || uncertain() || program() || result()) return;
    error.set("");
    busy.set(true);
    operation = id();
    try {
      const argv: unknown = args().trim() && !shell() ? JSON.parse(args()) : [];
      if (!Array.isArray(argv) || !argv.every(v => typeof v === "string")) throw Error("Arguments must be a JSON list of strings.");
      const params = {
        ...(shell() ? { line: command() } : { argv: [command(), ...argv] }),
        cwd: cwd() || undefined, env: pairs(env()),
      };
      if (quick()) {
        const seconds = Number(timeout());
        if (!(seconds > 0 && seconds <= 600)) throw Error("Choose a timeout up to 600 seconds.");
        result.set(await props.client.call<Exec>("exec",selected.target,{
          ...params, input: stdin() ? Buffer.from(stdin()).toString("base64") : undefined, timeout: seconds,
        },operation));
      } else {
        const row = await props.client.call<TerminalRecord>("run",selected.target,{
          ...params, name: name() || undefined, labels: pairs(labels()), keep: keep(),
        },operation);
        program.set(row);
        props.refresh();
      }
    } catch (e) {
      uncertain.set(e instanceof Uncertain);
      error.set(uncertain() ? "Outcome unknown. Close this dialog and check outcomes before trying again." : message(e));
      props.refresh();
    }
    finally { busy.set(false); }
  }
  return <Modal title={(quick() ? "Quick execution on " : "Run on ") + selected.name} close={props.close}>
    <If when={!program() && !result()}>
      {props.previous && <Notice text="Review the command for a new launch. Re-enter any environment values and secrets." />}
      <Choice label="Command type" value={shell() ? "shell" : "literal"} set={v => shell.set(v === "shell")}
        items={[{value:"literal",title:"Executable and arguments"},{value:"shell",title:"Shell command"}]} />
      <Field label={shell() ? "Shell command" : "Executable"} value={command()} set={command.set} />
      {!shell() && <Field label="Arguments" value={args()} set={args.set} hint={'JSON array, for example ["--version"]'} />}
      {!quick() && <Field label="Program name (optional)" value={name()} set={name.set} />}
      <Field label="Working directory (optional)" value={cwd()} set={cwd.set} />
      <View class="items-start"><Action label={more() ? "Hide options" : "More options"} run={() => more.set(!more())} kind="quiet" icon={more() ? "up" : "down"} /></View>
      {more() && <>
        <Field label="Environment" value={env()} set={env.set} multiline hint="One name=value per line. Not saved in presets." />
        {quick() ? <>
          <Field label="Standard input" value={stdin()} set={stdin.set} multiline />
          <Field label="Timeout in seconds" hint="Maximum 600 seconds" value={timeout()} set={timeout.set} />
        </> : <>
          <Field label="Labels" value={labels()} set={labels.set} multiline hint="One name=value per line" />
          <Choice label="Recovery" value={keep() ? "keep" : "stop"} set={v => keep.set(v === "keep")}
            items={[{value:"stop",title:"No recovery"},{value:"keep",title:"Recover app or shell after loss"}]} />
        </>}
      </>}
      <Notice error={error()} text={busy() ? "Waiting for " + selected.name + "…" : ""} />
      <Action label={quick() ? "Execute" : "Run program"} icon="play" kind="primary" disabled={uncertain() || !command().trim() || !props.client.connected(selected.target)} busy={busy()} run={send} />
    </If>
    <If when={program()}>{r => <>
      <Text class="text-foreground">{title(r()) + " · " + selected.name+"/"+address(r())+" · "+stateLabel(r())}</Text>
      {r().reason==="spawn_pending" && <Notice text="Waiting for start. Do not launch again. Check the program list." />}
      {live(r()) && <Action label="Attach" kind="primary" run={() => { const term=address(r()); props.close(); props.attach(selected,term,false); }} />}
    </>}</If>
    <If when={result()}>{r => <ExecResult value={r()} />}</If>
  </Modal>;
}

export function Programs(props: { client: Workspace; line: Line; attach: Attach; shell: () => void; agents?:boolean }) {
  const query = signal("");
  const filter = signal("live");
  const launch = signal<"run" | "exec">();
  const selected = signal<TerminalRecord>();
  const repeatAgent = signal<TerminalRecord>();
  const previous = signal<TerminalRecord>();
  const narrow = () => windowSize().width < 720;
  const connected = () => props.client.online() && props.line.state === "connected";
  const endpoint = props.line.target.endpoint;
  const cache = props.client.programs;
  const list = resource(() => connected() && props.line.target, async target => {
    const rows = await props.client.call<TerminalRecord[]>("list",target);
    if (props.client.find(target)?.target.generation === target.generation) cache.set(endpoint,rows);
    return rows;
  });
  const rows = () => list() || cache.get(endpoint);
  const stale = () => !connected() || !!list.error();
  let timer: ReturnType<typeof setTimeout> | undefined;
  const refresh = () => { if (connected()) list.refetch(); };
  const poll = setInterval(refresh, 10000);
  effect(() => {
    props.client.received();
    if (!timer) timer = setTimeout(() => { timer = undefined; untracked(refresh); }, 200);
  });
  cleanup(() => {clearInterval(poll); clearTimeout(timer);});
  const attention = (r:TerminalRecord)=>r.status?.state==="blocked" || r.status?.state==="error";
  const visible = computed(() => (rows() || []).filter(r =>
    (!props.agents || r.template || r.status || r.reported) &&
    (filter() === "all" || (filter()==="attention" && attention(r)) || (r.reason==="spawn_pending" ? "live" : r.state) === filter()) && [r.name, r.title, r.address, r.template, ...(r.argv || []),
      ...labels(r).map(([k,v]) => k+"="+v)].join(" ").toLowerCase().includes(query().trim().toLowerCase())
  ).sort((a,b) => (props.agents && Number(attention(b))-Number(attention(a))) || b.created_ms - a.created_ms));
  function inspect(r:TerminalRecord) {repeatAgent.set(undefined);selected.set(r);refresh();}
  return <View class="gap-4">
    <If when={props.agents && !repeatAgent()}><AgentLaunch client={props.client} line={props.line} inspect={inspect} /></If>
    <If when={repeatAgent()}>{r=><AgentLaunch client={props.client} line={props.line} again={r()} inspect={inspect} cancel={()=>repeatAgent.set(undefined)} />}</If>
    {!props.agents && <View class="flex-row flex-wrap gap-2">
      <Action label="Run program" icon="play" kind="primary" disabled={!connected()} run={() => {previous.set(undefined);launch.set("run");}} />
      <Action label="New terminal" icon="programs" disabled={!connected()} run={props.shell} />
      <Action label="Quick execution" disabled={!connected()} run={() => {previous.set(undefined);launch.set("exec");}} />
    </View>}
    <View class={narrow() ? "gap-3" : "flex-row items-end gap-3"}>
      <View class={narrow() ? "" : "w-[290px]"}><Field label={props.agents?"Search agents":"Search programs and labels"} value={query()} set={query.set} /></View>
      <View class="flex-row flex-wrap items-center gap-2">
        <Choice label="Program state" items={[{value:"live",title:"Live"},...(props.agents?[{value:"attention",title:"Needs attention"}]:[]),
          {value:"finished",title:"Finished"},{value:"all",title:props.agents?"All agents":"All programs"}]}
          value={filter()} set={filter.set} />
        <Action label="Refresh" icon="refresh" kind="quiet" run={refresh} disabled={list.loading() || !connected()} />
      </View>
    </View>
    <Notice error={list.error() ? message(list.error()) : ""}
      text={!connected() ? "Disconnected. Showing the last known programs." : !list() && list.loading() ? "Loading programs…" : ""} />
    <View class="border-t border-border">
      <Each of={visible()} key={r => r.address}>{row => (
        <View class={narrow() ? "gap-2 border-b border-border py-3" : "flex-row items-center gap-3 border-b border-border py-3"}>
          <Button class="grow shrink gap-1 rounded-md px-2 py-2 hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring" onPress={() => selected.set(row())}>
            <View class="flex-row items-center gap-3">
              <Text class="shrink text-base font-medium text-foreground" style={{numberOfLines:1}}>{title(row())}</Text>
              <Text class="font-mono text-xs text-muted-foreground">{address(row())}</Text>
            </View>
            <Text class="font-mono text-xs text-muted-foreground" style={{numberOfLines:1}}>{props.agents?row().status?.msg || row().template || row().cwd:row().argv?.join(" ") || row().cwd}</Text>
            {row().parent && <Text class="text-xs text-muted-foreground">{"Child of "+row().parent}</Text>}
            {row().status?.progress!=null && <Text class="text-sm text-foreground">{row().status!.progress+"%"}</Text>}
            {!!labels(row()).length && <Text class="text-xs text-foreground" style={{numberOfLines:1}}>{labels(row()).map(pair=>pair.join("=")).join(" · ")}</Text>}
          </Button>
          <View class="flex-row flex-wrap items-center gap-2">
            <Status label={stale() ? "Stale" : stateLabel(row())} tone={stale() || attention(row()) ? "warning" : row().state==="finished"?"muted-foreground":"healthy"} />
            {live(row()) && <>
              <Action label="Observe" kind="quiet" disabled={!connected()} run={() => props.attach(props.line, address(row()), true)} />
              <Action label="Attach" disabled={!connected()} run={() => props.attach(props.line, address(row()), false)} />
            </>}
          </View>
        </View>
      )}</Each>
    </View>
    {!stale() && list() && !visible().length && <Text class="text-sm text-muted-foreground">
      {props.agents ? (filter()==="attention"?"No agents need attention.":"No matching agents on "+props.line.name+".") :
        query() ? "No programs match the search." : "No " + (filter() === "all" ? "" : filter() + " ") + "programs on " + props.line.name + "."}
    </Text>}
    <If when={launch()}>{mode => <Launch client={props.client} line={props.line} mode={mode()} previous={previous()} attach={props.attach} refresh={refresh} close={() => launch.set(undefined)} />}</If>
    <If when={selected()}>{r => <ProgramDetails client={props.client} line={props.line} initial={r()} screen={props.agents}
      attach={props.attach} refresh={refresh} close={()=>selected.set(undefined)}
      rerun={row=>{selected.set(undefined);if(row.template)repeatAgent.set(row);else{previous.set(row);launch.set("run");}}} />}</If>
  </View>;
}
