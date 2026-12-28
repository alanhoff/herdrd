import { cleanup, resource, signal, Text, View } from "nsh";
import { id, message, Uncertain, type Line, type TerminalRecord, type Workspace } from "./control";
import { Action, Choice, Field, Modal, Notice } from "./ui";

type Template = { name:string; description:string; command?:string; error?:string };

export function AgentLaunch(props:{
  client:Workspace; line:Line; inspect:(row:TerminalRecord)=>void; again?:TerminalRecord; cancel?:()=>void;
}) {
  const client=props.client;
  const selected=signal(props.again?.template || "");
  const open=signal(!!props.again);
  const busy=signal(false);
  const uncertain=signal(false);
  const error=signal("");
  const task=signal("");
  const cwd=signal(props.again?.cwd || "");
  const online=()=>client.connected(props.line.target);
  const templates=resource(()=>online() && props.line.target,t=>client.call<{templates:Template[]}>("templates",t));
  const choice=()=>templates()?.templates.find(t=>t.name===selected());
  let operation="";
  cleanup(()=>{if (busy()) client.track(operation);});
  async function launch() {
    if(!online() || !choice() || busy() || uncertain()) return;
    busy.set(true);
    error.set("");
    operation=id();
    try {
      const result=await client.call<TerminalRecord>("run",props.line.target,{argv:[selected(),task()],cwd:cwd()||undefined},operation);
      task.set("");
      open.set(false);
      props.inspect(result);
    } catch(e) {
      uncertain.set(e instanceof Uncertain);
      error.set(uncertain()?"Outcome unknown. Close this dialog and check outcomes before starting another agent.":message(e));
    }
    finally {busy.set(false);}
  }
  return <View class="gap-3">
    <View class="flex-row flex-wrap items-center gap-2">
      <Action label="Start agent" kind="primary" icon="play" disabled={!online() || !templates()?.templates.length}
        run={()=>{if(uncertain()) task.set("");uncertain.set(false);selected.set(templates()!.templates[0].name);error.set("");open.set(true);}} />
      <Action label="Refresh templates" kind="quiet" icon="refresh" busy={templates.loading()} disabled={!online()} run={()=>templates.refetch()} />
    </View>
    <Notice error={templates.error()?message(templates.error()):""} text={templates() && !templates()!.templates.length?
      "No templates on "+props.line.name+". Install an hc template on this machine to start an agent.":""} />
    {open() && <Modal title={"Start agent on "+props.line.name} close={()=>{open.set(false);props.cancel?.();}}>
      <View class="gap-2">
        <Text class="text-sm font-medium text-foreground">Agent template</Text>
        <Choice label="Agent template" value={selected()} set={selected.set}
          items={(templates()?.templates||[]).map(t=>({value:t.name,title:t.name}))} />
        {choice()?.description && <Text class="text-sm text-muted-foreground">{choice()!.description}</Text>}
        {choice()?.command && <Text class="font-mono text-xs text-muted-foreground">{choice()!.command!}</Text>}
      </View>
      <Field label="Task" value={task()} set={task.set} multiline />
      <Field label="Working directory (optional)" value={cwd()} set={cwd.set} />
      <Notice error={error() || choice()?.error} text={busy()?"Waiting for the agent to accept the first message…":""} />
      <Action label="Start with task" kind="primary" disabled={uncertain() || !online() || !task().trim() || !choice() || !!choice()?.error} busy={busy()} run={launch} />
    </Modal>}
  </View>;
}
