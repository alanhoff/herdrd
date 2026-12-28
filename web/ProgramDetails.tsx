import { cleanup, effect, signal, Text, untracked, View } from "nsh";
import { address, id, message, title, type Line, type Screen, type TerminalRecord, type Workspace } from "./control";
import type { Attach } from "./Programs";
import { Favorite } from "./Workflows";
import { Action, CopyButton, Detail, Field, Modal, Notice } from "./ui";

export const labels = (r: TerminalRecord) => Object.entries(r.labels || {}).filter(([key])=>key !== "herdrd_op");
export const stateLabel = (r: TerminalRecord) => r.reason === "spawn_pending" ? "Start pending" :
  r.state === "finished" ? r.reason === "exited" ? "Exit " + (r.exit_code ?? "unknown") : r.reason || "Finished" :
  !r.pid ? "Recovering" : r.status?.state || "Live";
export const live = (r: TerminalRecord) => r.state === "live" && !!r.pid && r.reason !== "spawn_pending";

export function ScreenText(props:{screen:Screen}) {
  return <View selectable class="gap-2">
    {!props.screen.complete && <Notice text={"Incomplete history. " + (props.screen.why || "")} />}
    <Text class="font-mono text-xs text-foreground">{props.screen.text.trimEnd() || "Screen is blank."}</Text>
  </View>;
}

type ActionName = "send"|"keys"|"wait"|"label"|"interrupt"|"keep"|"kill"|"remove"|"read";

export function ProgramDetails(props:{
  initial:TerminalRecord; client:Workspace; line:Line; attach:Attach; close:()=>void;
  refresh:()=>void; rerun?:(r:TerminalRecord)=>void; screen?:boolean;
}) {
  const client = props.client;
  const r = signal(props.initial);
  const terminal = address(props.initial);
  const connected = () => client.connected(props.line.target);
  const loaded = signal(false);
  const pending = signal<ActionName>();
  const mode = signal<ActionName>();
  const info = signal("");
  const error = signal("");
  const screen = signal<Screen>();
  const recovered = signal(false);
  let pid = props.initial.pid;
  const key = signal("");
  const draft = signal("");
  const canAct = () => connected() && loaded() && !pending();
  const attached = () => client.attached(props.line.target,terminal);
  let closed = false, reading = false, operation = "";
  async function refresh() {
    if (closed || reading || !connected()) return;
    reading = true;
    const target = props.line.target;
    try {
      const row = await client.call<TerminalRecord>("get",target,{terminal});
      if (closed || !connected() || props.line.target.generation !== target.generation) return;
      if (row.pid && pid && row.pid !== pid) {
        recovered.set(true);
        screen.set(undefined);
        mode.set(undefined);
      }
      if (row.pid) pid = row.pid;
      if(!row.first_message && r().first_message) row.first_message=r().first_message;
      r.set(row);
      loaded.set(true);
    } catch(e) {
      loaded.set(false);
      error.set(message(e));
    } finally { reading = false; }
  }
  function edit(action?:ActionName, name="", value="") {
    error.set(""); info.set(""); draft.set(value); key.set(name); mode.set(action);
  }
  async function act(action:ActionName, lines=0) {
    if (pending() || !connected()) return;
    const target = props.line.target;
    pending.set(action);
    operation = id();
    error.set(""); info.set("");
    const current = client.epoch();
    try {
      const params = action === "send" ? {text:draft()} : action === "keys" ? {keys:draft().trim().split(/\s+/)} :
        action === "label" ? {labels:{[key().trim()]:draft()}} : action === "keep" ? {keep:!r().keep} :
        action === "read" ? {lines} : action === "wait" ? {output:draft() || undefined,timeout:60} : {};
      const answer = await client.call<Screen & {outcome:string; reason:string; turn:number}>(
        action,target,{terminal,...params},operation);
      if (closed || target.generation!==props.line.target.generation) return;
      edit();
      if (action === "remove") { props.refresh(); props.close(); return; }
      if (action === "read") screen.set(answer);
      if (action === "interrupt") info.set("Interrupt: " + answer.outcome.replaceAll("_"," ") + ". No termination requested.");
      if (action === "send" || action === "keys") {
        info.set("Sent to " + props.line.name + "/" + terminal + ". Check the screen for the response.");
        screen.set(await client.call<Screen>("read",target,{terminal,lines:0}));
      }
      if (action === "wait") info.set(answer.reason === "timeout" ? "No match yet. The program was not stopped." :
        answer.reason === "output" ? "Readiness text matched." : "Wait ended: " + answer.reason);
      if (action !== "read") { await refresh(); props.refresh(); }
    } catch(e) {
      if (action==="wait" && current!==client.epoch()) error.set("Monitoring gap. The expected output may have been missed.");
      else error.set(message(e) + (action==="send" || action==="keys" ? " May have been delivered. Check the screen." : ""));
    } finally { pending.set(undefined); }
  }
  effect(()=>{
    const online = connected();
    client.received();
    if (online) untracked(()=>{void refresh();});
    else loaded.set(false);
  });
  if (props.screen) void act("read");
  const clock = setInterval(refresh,5000);
  cleanup(()=>{closed=true;clearInterval(clock);if (pending()) client.track(operation);});
  const label = () => props.line.name + "/" + terminal;
  const confirm = () => mode()==="kill" || mode()==="remove";
  const elapsed = () => {
    const seconds = Math.max(0,Math.floor(((r().finished_ms || Date.now())-r().created_ms)/1000));
    return seconds < 60 ? seconds+" s" : seconds<3600 ? Math.floor(seconds/60)+" min" : Math.floor(seconds/3600)+" h "+Math.floor(seconds%3600/60)+" min";
  };
  return <Modal title={title(r())+" · "+label()} close={props.close}>
    {recovered() && <Notice text="This is a new process in a recovered terminal." />}
    {r().template && <Notice text={r().first_message?.sent ? "First message delivered." : ""}
      error={!r().first_message?.sent ? "First delivery not confirmed. Check the screen. "+(r().first_message?.reason || ""):""} />}
    {r().status?.state==="blocked" && <Text class="text-sm text-warning">Waiting for your input. Inspect the prompt before taking control.</Text>}
    <Notice error={error()} text={!connected() ? "Stale. Machine disconnected." :
      pending()==="keys" || pending()==="send" ? "Waiting for program. Closing this view won’t cancel delivery." :
      pending()==="wait" ? "Waiting for a future match or a program change…" : info()} />
    <If when={mode()} else={<>
      <View class="flex-row flex-wrap gap-2">
        {live(r()) && <>
          <Action label="Attach" kind="primary" disabled={!canAct()} run={()=>props.attach(props.line,terminal,false)} />
          <Action label="Observe" disabled={!canAct()} run={()=>props.attach(props.line,terminal,true)} />
        </>}
        <Action label="Read screen" disabled={!canAct()} run={()=>act("read")} />
        <Favorite client={client} line={props.line} terminal={terminal}/>
        {r().state === "finished" && r().reason!=="spawn_pending" &&
          <Action label="Read history" disabled={!canAct()} run={()=>act("read",1000)} />}
      </View>
      <If when={screen()}>{s=><ScreenText screen={s()} />}</If>
      {live(r()) && <View class="gap-2">
        <View class="flex-row flex-wrap gap-2">
          <Action label="Send text" disabled={!canAct() || attached() || r().status?.state==="blocked"} run={()=>edit("send")} />
          <Action label="Send keys" disabled={!canAct() || attached()} run={()=>edit("keys")} />
          <Action label="Wait" disabled={!canAct()} run={()=>edit("wait")} />
          <Action label="Interrupt" disabled={!canAct()} run={()=>act("interrupt")} />
        </View>
        {attached() && <Notice text="Detach the open viewer to send delayed input." />}
      </View>}
      <View class="border-t border-border pt-3">
        <Detail label="State" value={stateLabel(r())} />
        {!!r().template && <Detail label="Template" value={r().template!} />}
        {!!r().turn && <Detail label="Turn" value={String(r().turn)} />}
        {r().status && <Detail label="Report" value={[r().status?.title,r().status?.msg,r().status?.progress!=null ? r().status!.progress+"%" : ""].filter(Boolean).join(" · ") || r().status!.state} />}
        <Detail label="Command" value={JSON.stringify(r().argv)} literal />
        <Detail label="Directory" value={r().cwd} literal />
        {r().title && <Detail label="Title" value={r().title!} />}
        <Detail label={r().finished_ms?"Duration":"Age"} value={elapsed()} />
        {r().pid!=null && <Detail label="PID" value={String(r().pid)} literal />}
        <If when={r().foreground}>{f=><>
          <Detail label="Foreground" value={f().name+" · PID "+f().pid} />
          <Detail label="Current directory" value={f().cwd} literal />
        </>}</If>
        {r().parent && <Detail label="Parent" value={r().parent!} literal />}
        {r().reason && <Detail label="Reason" value={r().reason!} />}
        {r().exit_code!=null && <Detail label="Exit code" value={String(r().exit_code)} />}
        {r().signal!=null && <Detail label="Signal" value={String(r().signal)} />}
      </View>
      <View class="gap-2 border-t border-border pt-3">
        <Text class="text-sm font-medium text-foreground">Labels</Text>
        <Each of={labels(r())} key={entry=>entry[0]}>{item=>
          <View class="flex-row flex-wrap items-center gap-2">
            <Text class="flex-1 font-mono text-sm text-foreground">{item().join("=")}</Text>
            <Action label="Edit" name={"Edit label "+item()[0]} disabled={!canAct()} run={()=>edit("label",...item())} />
          </View>}
        </Each>
        <View class="flex-row flex-wrap gap-2">
          <Action label="Add label" disabled={!canAct()} run={()=>edit("label")} />
          {live(r()) && <Action label={r().keep?"Disable recovery":"Enable recovery"} disabled={!canAct()} run={()=>act("keep")} />}
        </View>
        {r().keep && <Notice text="Recovery may open a replacement shell. It doesn’t rerun the original command." />}
      </View>
      <View class="flex-row flex-wrap gap-2 border-t border-border pt-4">
        <CopyButton label="Copy address" text={r().address} />
        {props.rerun && <Action label="Run again" disabled={!canAct() || r().reason==="spawn_pending"} run={()=>props.rerun?.(r())} />}
        {live(r()) && <Action label="Terminate" kind="danger" disabled={!canAct()} run={()=>edit("kill")} />}
        {r().state==="finished" && r().reason!=="spawn_pending" &&
          <Action label="Remove record" kind="danger" disabled={!canAct()} run={()=>edit("remove")} />}
      </View>
    </>}>{action=><>
      {confirm() ? <Text class="text-base text-foreground">
        {action()==="kill" ? "Terminate "+label()+"? This stops the program for every viewer." :
          "Remove "+label()+"? Its history and terminal files will be deleted."}</Text> :
        action()==="label" ? <>
          <Field label="Label name" value={key()} set={key.set} />
          <Field label="Label value" value={draft()} set={draft.set} hint="An empty value removes this label." />
        </> :
        <Field label={action()==="send"?"Text":action()==="keys"?"Key names":"Readiness text (optional)"}
          value={draft()} set={draft.set} multiline={action()==="send"} hint={
            action()==="send" ? "Includes Enter. May wait up to 60 seconds for a draft. Blocked prompts require manual input." :
            action()==="keys" ? "Space-separated, for example tab up ctrl+c. Waits for about 3 seconds of quiet." :
            "Matches new output only. Leave blank to wait for a status change or exit. Checks in after 60 seconds."} />}
      <View class="flex-row flex-wrap gap-2">
        <Action label={action()==="kill"?"Confirm termination":action()==="remove"?"Confirm removal":
          action()==="label" ? draft() ? "Save label":"Remove label" : action()==="wait"?"Start waiting":action()==="keys"?"Send keys":"Send with Enter"}
          kind={confirm()?"danger":"primary"} busy={!!pending()} disabled={!canAct() ||
          (action()==="label" ? !key().trim() || key().includes("=") : ["keys","send"].includes(action()) && !draft().trim())}
          run={()=>act(action())} />
        <Action label="Cancel" disabled={!!pending()} run={()=>edit()} />
      </View>
    </>}</If>
  </Modal>;
}
