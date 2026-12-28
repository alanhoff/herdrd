import { cleanup, computed, effect, signal, Text, untracked, View, windowSize } from "nsh";
import { address, id, message, same, Uncertain, type Line, type Screen, type Target, type TerminalRecord, type Workspace } from "./control";
import type { Attach } from "./Programs";
import { Action, Choice, Field, Modal, Notice, Status } from "./ui";

type Link = {endpoint:string;core:string;name:string;path?:string;terminal?:string};
type Preset = {name:string;argv:string[];cwd:string;keep:boolean};
type Project = {notes?:string;presets?:Preset[];favorites?:Link[]};
type Document = {version:number;value:Project|null};
const label=(link:Link)=>link.name+(link.path?" · "+link.path:link.terminal?"/"+link.terminal:"");
const hub=(client:Workspace)=>client.lines().find(l=>l.local);
const load=(client:Workspace,t:Target)=>client.call<Document>("document",t);
const save=(client:Workspace,t:Target,version:number,value:Project)=>client.call<{version:number}>("save",t,{version,value});

export function Favorite(props:{client:Workspace;line:Line;path?:string;terminal?:string}) {
  const busy=signal(false);
  const notice=signal("");
  async function add() {
    const local=hub(props.client);
    if(!local) return;
    const {endpoint,core}=props.line.target;
    const link={name:props.line.name,endpoint,core,path:props.path,terminal:props.terminal};
    busy.set(true);
    try {
      const {version,value}=await load(props.client,local.target);
      const links=value?.favorites||[];
      if(!links.some(l=>l.endpoint===endpoint && l.core===core && l.terminal===link.terminal && l.path===link.path))
        await save(props.client,local.target,version,{...value,favorites:[...links,link]});
      notice.set("Saved in Workflows");
    } catch(e){notice.set(message(e));}
    finally {busy.set(false);}
  }
  return <View class="items-start gap-1">
    <Action label="Add favorite" kind="quiet" disabled={!hub(props.client) || !props.client.online()} run={add} busy={busy()} />
    {notice() && <Text role="status" class="text-sm text-muted-foreground">{notice()}</Text>}
  </View>;
}

export function Favorites(props:{client:Workspace;open:(link:Link)=>void}) {
  const doc=signal<Document>();
  const error=signal("");
  const busy=signal(false);
  const local=computed(()=>hub(props.client));
  const target=(link:Link)=>props.client.lines().find(l=>l.target.endpoint===link.endpoint && l.target.core===link.core);
  async function reload() {
    const line=local();
    if(!line) return;
    try {doc.set(await load(props.client,line.target));} catch(e){error.set(message(e));}
  }
  effect(()=>{if (props.client.online() && !!local() && !doc()) untracked(reload);});
  async function remove(link:Link) {
    const d=doc(),line=local();
    if(!d || !line) return;
    busy.set(true);
    error.set("");
    try {
      const value={...d.value,favorites:d.value!.favorites!.filter(l=>l!==link)};
      const res=await save(props.client,line.target,d.version,value);
      doc.set({...res,value});
    } catch(e){error.set(message(e));await reload();}
    finally {busy.set(false);}
  }
  return <View class="gap-2">
    <Text class="text-base font-semibold text-foreground">Favorites</Text>
    <Notice error={error()} text={doc() && !doc()!.value?.favorites?.length?"Add a favorite from a machine, folder or program.":""} />
    <Each of={doc()?.value?.favorites||[]}>{link=><View class="flex-row flex-wrap items-center gap-2 border-b border-border py-1">
      <Text class="grow shrink text-sm text-foreground">{label(link())}</Text>
      <Action label="Open" name={"Open "+label(link())} disabled={!target(link())} run={()=>props.open(link())}/>
      <Action label="Remove" name={"Remove "+label(link())} kind="quiet" disabled={!props.client.online() || busy()} run={()=>remove(link())}/>
    </View>}</Each>
  </View>;
}

type Result = {line:Line;operation:string;state:"Starting"|"Running"|"Success"|"Failed"|"Unavailable"|"Unknown";row?:TerminalRecord;output?:string;reason?:string};
export function Workflows(props:{client:Workspace;line:Line;attach:Attach}) {
  const client=props.client;
  const doc=signal<Document>();
  const conflict=signal<Document>();
  const error=signal("");
  const notice=signal("");
  const saving=signal(false);
  const online=()=>client.connected(props.line.target);
  const notes=signal("");
  const name=signal("");
  const command=signal("");
  const args=signal("");
  const cwd=signal("");
  const keep=signal(false);
  const targets=signal<Line[]>([props.line]);
  const review=signal<{preset:Preset;lines:Line[];retry?:boolean}>();
  const batch=signal<Preset>();
  const results=signal<Result[]>([]);
  const presets=()=>doc()?.value?.presets||[];
  const working=()=>results().some(r=>r.state==="Starting");
  effect(()=>{
    const present=(line:Line)=>!!client.find(line.target);
    if(review()?.lines.some(l=>!present(l))) review.set(undefined);
    if(targets().some(l=>!present(l))) targets.set(targets().filter(present));
    if(results().some(r=>!present(r.line))) results.set(results().filter(r=>present(r.line)));
  });
  let closed=false;
  async function read() {
    try {
      const d=await load(client,props.line.target);
      doc.set(d);
      notes.set(d.value?.notes||"");
      error.set("");
    } catch(e){error.set(message(e));}
  }
  effect(()=>{if(online() && !doc()) untracked(read);});
  async function update(change:Project) {
    const d=doc();
    if(!d || saving() || conflict()) return;
    const value={...d.value,...change};
    saving.set(true);
    error.set("");notice.set("");
    try {
      const res=await save(client,props.line.target,d.version,value);
      doc.set({...res,value});
      notice.set("Saved on "+props.line.name+" · version "+res.version);
    } catch(e) {
      error.set(message(e));
      const now=await load(client,props.line.target).catch(()=>undefined);
      if(now && now.version!==d.version) conflict.set(now);
    } finally {saving.set(false);}
  }
  const editable=()=>!!doc() && online() && !saving() && !conflict();
  function fill(p:Preset) {
    name.set(p.name);command.set(p.argv[0]);args.set(JSON.stringify(p.argv.slice(1)));cwd.set(p.cwd);keep.set(p.keep);
  }
  function prepare(persist:boolean) {
    error.set("");notice.set("");
    try {
      const argv:unknown=args().trim()?JSON.parse(args()):[];
      if(!Array.isArray(argv) || !argv.every(a=>typeof a==="string")) throw Error("Arguments must be a JSON list of strings.");
      const p={name:name().trim(),argv:[command(),...argv],cwd:cwd(),keep:keep()};
      if(!persist) review.set({preset:p,lines:targets()});
      else if(presets().some(v=>v.name===p.name)) error.set("Choose a new name or remove the existing preset.");
      else void update({presets:[...presets(),p]});
    } catch(e){error.set(message(e));}
  }
  function toggle(line:Line) {
    const prev=targets();
    targets.set(prev.some(l=>same(l.target,line.target))?prev.filter(l=>!same(l.target,line.target)):[...prev,line]);
  }
  const patch=(r:Result,change:Partial<Result>)=>results.set(results().map(v=>v.operation===r.operation?{...v,...change}:v));
  const reading=new Set<string>();
  async function refresh(r:Result) {
    const line=client.find(r.line.target);
    if(!line || !client.connected(line.target) || !r.row || reading.has(r.operation)) return;
    reading.add(r.operation);
    try {
      const terminal=address(r.row);
      const row=await client.call<TerminalRecord>("get",line.target,{terminal});
      const screen=await client.call<Screen>("read",line.target,{terminal,lines:0});
      patch(r,{row,output:screen.text.trimEnd(),reason:row.state==="finished"?row.reason:"",
        state:row.reason==="spawn_pending" || row.state==="live"?"Running":row.exit_code===0?"Success":"Failed"});
    } catch(e){patch(r,{state:"Unknown",reason:message(e)});}
    finally {reading.delete(r.operation);}
  }
  async function start(r:Result,p:Preset) {
    const line=client.find(r.line.target);
    if(!line || !client.connected(line.target) || line.target.generation!==r.line.target.generation) {
      patch(r,{state:"Unavailable",reason:"Machine connection changed before launch."});return;
    }
    try {
      const row=await client.call<TerminalRecord>("run",line.target,{argv:p.argv,cwd:p.cwd||undefined,keep:p.keep},r.operation);
      patch(r,{state:"Running",row});
      if(!closed) await refresh({...r,row});
    } catch(e){patch(r,{state:e instanceof Uncertain?"Unknown":"Failed",reason:message(e)});}
  }
  function run() {
    const selection=review();
    if(!selection || working()) return;
    review.set(undefined);
    batch.set(selection.preset);
    const added=selection.lines.map(line=>({line,operation:id(),state:"Starting" as const}));
    results.set(selection.retry?results().map(old=>added.find(r=>same(r.line.target,old.line.target))||old):added);
    for(const r of added) void start(r,selection.preset);
  }
  const poll=setInterval(()=>{
    for(const r of results()) if(r.state==="Running" || (r.state==="Unknown" && r.row)) void refresh(r);
  },3000);
  cleanup(()=>{closed=true;clearInterval(poll);for(const r of results()) if(r.state==="Starting") client.track(r.operation);});
  const narrow=()=>windowSize().width<960;
  return <View class="gap-5">
    <View class="gap-3 border-t border-border pt-4">
      <Text class="text-base font-semibold text-foreground">Launch presets</Text>
      <Text class="text-sm text-muted-foreground">{"Shared on "+props.line.name+". Save only non-secret commands. Environment values are never saved."}</Text>
      <Each of={presets()}>{p=><View class="flex-row flex-wrap items-center gap-2">
        <View class="grow shrink gap-1">
          <Text class="text-sm font-medium text-foreground">{p().name}</Text>
          <Text class="font-mono text-xs text-muted-foreground">{JSON.stringify(p().argv)}</Text>
        </View>
        <Action label="Use preset" name={"Use "+p().name} run={()=>fill(p())}/>
        <Action label="Remove" kind="quiet" name={"Remove "+p().name} disabled={!editable()} run={()=>update({presets:presets().filter(v=>v.name!==p().name)})}/>
      </View>}</Each>
      <View class={narrow()?"gap-3":"flex-row gap-3"}>
        <View class="flex-1"><Field label="Executable" value={command()} set={command.set} /></View>
        <View class="flex-1"><Field label="Arguments" hint="JSON array of strings" value={args()} set={args.set} /></View>
      </View>
      <Field label="Working directory (optional)" value={cwd()} set={cwd.set} />
      <View class="flex-row flex-wrap items-end gap-2">
        <Choice label="Recovery" value={keep()?"keep":"stop"} set={v=>keep.set(v==="keep")}
          items={[{value:"stop",title:"No recovery"},{value:"keep",title:"Recover app or shell"}]}/>
        <View class="grow"><Field label="Preset name" value={name()} set={name.set} /></View>
        <Action label="Save preset" run={()=>prepare(true)} disabled={!command().trim() || !name().trim() || !editable()} />
      </View>
    </View>
    <Notice error={error()} text={notice()}/>
    <If when={conflict()}>{d=><View class="gap-2">
      <Notice text={"Project changed on "+props.line.name+". Review version "+d().version+" before saving again."}/>
      <Text class="font-mono text-sm text-foreground">{JSON.stringify({notes:d().value?.notes,presets:d().value?.presets},null,2)}</Text>
      <View class="flex-row flex-wrap gap-2">
        <Action label="Load latest" run={()=>{notes.set(d().value?.notes||"");doc.set(d());conflict.set(undefined);error.set("");}} />
        <Action label="Keep my draft" run={()=>{doc.set(d());conflict.set(undefined);error.set("");}} />
      </View>
    </View>}</If>
    <View class="gap-3 border-t border-border pt-4">
      <Text class="text-base font-semibold text-foreground">Run on machines</Text>
      <View class="flex-row flex-wrap gap-2">
        <Each of={client.lines()} key={l=>l.target.endpoint+l.target.core}>{l=>
          <Action label={l().name} name={"Include "+l().name} icon={targets().some(t=>same(l().target,t.target))?"check":"plus"} run={()=>toggle(l())} />
        }</Each>
      </View>
      <View class="items-start">
        <Action label={"Review run ("+targets().length+")"} kind="primary" run={()=>prepare(false)}
          disabled={!command().trim() || !targets().length || !client.online() || working()} />
      </View>
    </View>
    {!!results().length && <View class={narrow()?"gap-3":"flex-row flex-wrap gap-4"}>
      <Each of={results()} key={r=>r.operation}>{r=><View class={(narrow()?"":"w-[265px] grow ")+ "items-start gap-2 border-t border-border py-3"}>
        <Text class="text-base font-medium text-foreground">{r().line.name}</Text>
        <Status label={r().state} tone={r().state==="Success"?"healthy":r().state==="Running"?"muted-foreground":"warning"} />
        {r().row && <Text class="text-sm text-muted-foreground">{address(r().row!)+(r().row!.finished_ms?
          " · "+(r().row!.finished_ms!-r().row!.created_ms)+" ms · exit "+(r().row!.exit_code??r().row!.reason):"")}</Text>}
        {r().reason && <Text class="text-sm text-muted-foreground">{r().reason}</Text>}
        {r().output && <Text class="font-mono text-xs text-foreground">{r().output}</Text>}
        {r().row && <Action label="Inspect output" name={"Inspect "+r().line.name} disabled={!client.connected(r().line.target)}
          run={()=>props.attach(client.find(r().line.target)!,address(r().row!),true)} />}
        {r().state==="Failed" && <Action label="Retry failed" name={"Retry "+r().line.name} disabled={!client.connected(r().line.target) || working()}
          run={()=>review.set({preset:batch()!,lines:[client.find(r().line.target)!],retry:true})}/>}
      </View>}</Each>
    </View>}
    <View class="items-start gap-3 border-t border-border pt-4">
      <View class="w-full"><Field label="Project notes" value={notes()} set={notes.set} multiline hint={"Shared on "+props.line.name+". Don’t include secrets."} /></View>
      <Action label="Save notes" disabled={!editable() || notes()===(doc()?.value?.notes||"")} run={()=>update({notes:notes()})} />
    </View>
    <If when={review()}>{s=><Modal title={s().retry?"Retry failed run":"Review run"} close={()=>review.set(undefined)}>
      <Text class="font-mono text-sm text-foreground">{JSON.stringify(s().preset.argv)}</Text>
      <Text class="text-sm text-muted-foreground">{(s().preset.cwd||"Default directory")+" · "+(s().preset.keep?"Recovery on":"No recovery")}</Text>
      <Each of={s().lines}>{l=><View class="gap-1 border-t border-border pt-2">
        <Text class="font-medium text-foreground">{l().name+" · "+l().state}</Text>
        <Text class="font-mono text-xs text-muted-foreground">{l().target.endpoint}</Text>
      </View>}</Each>
      <Action label={"Run on "+s().lines.length+(s().lines.length===1?" machine":" machines")} kind="primary" run={run} />
    </Modal>}</If>
  </View>;
}
