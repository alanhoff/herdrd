import { cleanup, computed, effect, resource, Scroll, signal, Text, untracked, View, windowSize } from "nsh";
import { Button, Checkbox } from "nsh/base";
import { page, type Source } from "./browser";
import { message, same, type Line, type Workspace } from "./control";
import { FilePreview, type Entry } from "./FilePreview";
import { Progress, type Transfers } from "./Transfers";
import { Favorite } from "./Workflows";
import { Action, Choice, Field, formatBytes, ghost, Icon, Modal, Notice } from "./ui";

type Directory = { path: string; parents: string[]; entries: Entry[]; total: number; separator: string };
const selectable = (f:Entry) => !!f.path && !!f.stamp && (f.kind==="file" || f.kind==="folder");
const reference = (f:Entry) => ({name:f.name,stamp:f.stamp});

function Select(props:{label:string;checked:boolean;mixed?:boolean;disabled?:boolean;toggle:()=>void}) {
  return <Checkbox accessibilityLabel={props.label} checked={props.checked} indeterminate={props.mixed}
    onChange={props.toggle} disabled={props.disabled} class="h-11 w-10 items-center justify-center rounded-md focus-visible:ring-2 focus-visible:ring-ring hover:bg-accent"
    indicatorClass="size-5 items-center justify-center rounded border border-muted-foreground checked:bg-primary checked:border-primary"
    indicator={props.mixed ? <View class="h-0.5 w-2.5 bg-foreground" /> : props.checked ? <Icon name="check" size={16} tone="primary-foreground" /> : null} />;
}

function Conflict(props:{value:string;set:(v:string)=>void}) {
  return <View class="gap-2">
    <Text class="text-sm text-foreground">If the name already exists</Text>
    <Choice label="Name conflict" items={[{value:"cancel",title:"Cancel transfer"},{value:"both",title:"Keep both"},{value:"replace",title:"Replace existing file"}]}
      value={props.value} set={props.set} />
    {props.value==="replace" && <Text class="text-sm text-warning">This replaces any file at the destination, including newer changes.</Text>}
  </View>;
}

export function Files(props: { client: Workspace; line: Line; transfers: Transfers; folder?:string }) {
  const client = props.client;
  const model = props.transfers;
  const path = signal(props.folder||"~");
  const start = signal(0);
  const target = () => props.line.target;
  const connected=()=>client.connected(target());
  const dir = resource(() => connected() && ({ path: path(), offset: start(), target: target() }),
    q => client.call<Directory>("browse", q.target, { path: q.path, offset: q.offset }));
  effect(()=>{ if(model.revision()) untracked(()=>{if (connected()) dir.refetch();}); });
  const query = signal("");
  const entries = computed(() => dir()?.entries.filter(f => f.name.toLowerCase().includes(query().toLowerCase())) ?? []);
  const editing = signal(false);
  const draft = signal("");
  const error = signal("");
  const source = signal<Source[]>();
  const preview=signal<Entry>();
  const selection=signal<Entry[]>([]);
  const marked=(f:Entry)=>selection().some(item=>item.path===f.path);
  const visible=computed(()=>entries().filter(selectable));
  const count=computed(()=>visible().filter(marked).length);
  const change=signal<"rename"|"delete">();
  const busy=signal(false);
  const work=signal("");
  const report=signal("");
  const copy=signal<Entry[]>();
  const single=()=>copy()?.length===1 && copy()![0].kind==="file";
  const destination=signal<Line>();
  const output=signal("");
  const name = signal("");
  const policy = signal("cancel");
  const small = () => windowSize().width < 680;
  const join = (name: string) => {
    const root = dir()!;
    return root.path + (root.path.endsWith(root.separator) ? "" : root.separator) + name;
  };

  function go(dest: string) {
    selection.set([]);
    report.set("");
    error.set("");
    path.set(dest);
    query.set("");
    start.set(0);
    editing.set(false);
  }
  function offer(files: Source[]) {
    if (!files.length) return;
    if (!connected() || !dir() || preview() || source() || copy() || change() || editing() || model.busy() || work()) {
      for (const file of files) void page("release",{id:file.id});
      error.set("Finish the current action before dropping files.");return;
    }
    error.set("");
    name.set(files[0].name);
    policy.set("cancel");
    source.set(files);
  }
  client.drop(offer);
  function clear() {
    for(const file of source()||[]) void page("release",{id:file.id});
    source.set(undefined);
  }
  cleanup(clear);

  async function upload() {
    const files = source();
    if (!files || !name() || !dir() || !connected()) return;
    const line=target(),folder=join(""),choice=policy();
    source.set(undefined);
    for(const file of files) {
      if(!client.connected(line)) {void page("release",{id:file.id});continue;}
      const filename=files.length===1?name():file.name;
      await model.start(null,{target:line,path:folder+filename},filename,file.size,file,choice);
    }
    dir.refetch();
  }

  const destinations=()=>client.lines().filter(l=>l.state==="connected" && !same(l.target,target()));
  function toggle(items:Entry[]) {
    const rest=selection().filter(f=>!items.some(item=>item.path===f.path));
    selection.set(items.every(marked)?rest:[...rest,...items]);
    report.set("");
    error.set("");
  }
  async function applyChange() {
    if(busy() || !change() || !dir()) return;
    const line=target(), folder=dir()!.path, items=selection(), action=change()!;
    busy.set(true);
    error.set("");
    let done=0;
    try {
      for(const item of items) {
        await client.call("file."+action,line,{path:folder,entry:reference(item),name:name()});
        done++;
      }
      report.set(action==="rename"?"Renamed to "+name()+".":"Deleted "+done+(done===1?" item.":" items."));
      selection.set([]);
      change.set(undefined);
      query.set("");
      if(start() && action==="delete" && dir()!.total-done<=start()) start.set(Math.max(0,start()-250));
    } catch(e) {
      error.set((done?"Deleted "+done+" of "+items.length+". ":"")+items[done].name+": "+message(e));
      if(action==="delete") { change.set(undefined); selection.set([]); }
    } finally {
      busy.set(false);
      dir.refetch();
    }
  }
  async function archive(items:Entry[]) {
    const folder=dir()!.path;
    const zip=(items.length===1?items[0].name:"selection")+".zip";
    work.set("Preparing "+zip+"…");
    try {
      if(await model.start({target:target(),path:folder},null,zip,0,undefined,"cancel",{archive:items.map(reference)}))
        selection.set([]);
    } finally {work.set("");}
  }
  function offerCopy(items:Entry[]) {
    destination.set(undefined);
    policy.set("cancel");
    copy.set(items);
    output.set(single()?items[0].name:"~");
  }
  let alive=true;
  cleanup(()=>{alive=false;});
  async function duplicate(items:Entry[]) {
    const from=target(), to=destination()?.target, path=output(), choice=policy(), one=single();
    if(!to || !client.connected(to)) return;
    copy.set(undefined);
    report.set("");
    error.set("");
    let queued=0;
    function check() {
      if(!alive || !client.connected(from) || !client.connected(to!)) throw Error("Copy interrupted. Check the transfers already queued.");
    }
    async function send(item:Entry, dest:string) {
      check();
      if(!selectable(item) || (!one && /[\\/:]/.test(item.name))) throw Error("Cannot copy "+item.name+". Select regular files and folders.");
      if(item.kind==="folder") {
        const out=await client.call<Directory>("file.mkdir",to,{path:dest});
        let offset=0;
        do {
          check();
          const page=await client.call<Directory>("browse",from,{path:item.path,offset,stamp:item.stamp});
          for(const child of page.entries) await send(child,out.path+out.separator+child.name);
          offset+=page.entries.length;
          if(offset>=page.total || !page.entries.length) break;
        } while(true);
      } else {
        while(model.busy()) {await new Promise(resolve=>setTimeout(resolve,250));check();}
        if(!await model.start({target:from,path:item.path},{target:to!,path:dest},item.name,item.size,undefined,choice,{stamp:item.stamp}))
          throw Error(model.error() || "Could not queue "+item.name);
        work.set("Queued "+(++queued)+" files…");
      }
    }
    work.set("Preparing copy…");
    try {
      if(one) await send(items[0],path);
      else {
        const root=await client.call<Directory>("file.mkdir",to,{path});
        for(const item of items) await send(item,root.path+root.separator+item.name);
        report.set(queued?"Queued "+queued+(queued===1?" file.":" files."):"Copied empty folders.");
      }
      selection.set([]);
    } catch(e) { error.set((queued?"Queued "+queued+" files. ":"")+message(e)); }
    finally {work.set("");}
  }

  return <View class="gap-4">
    <View class="flex-row flex-wrap items-center gap-2">
      <Action label="Upload" icon="upload" kind="primary" disabled={!connected() || !dir() || model.busy()}
        run={() => { void page<Source[]>("pick").then(offer).catch(e => error.set(message(e))); }} />
      <Action label="Go to path" run={() => { draft.set(dir()?.path || path()); editing.set(true); }} />
      <Action label="New file" disabled={!connected() || !dir()} run={()=>preview.set({kind:"new",path:join(""),name:"",size:0})} />
      <Action label="Refresh" kind="quiet" run={() => {selection.set([]);error.set("");dir.refetch();}} disabled={dir.loading()} />
      <If when={dir()}>{d=><Favorite client={client} line={props.line} path={d().path}/>}</If>
    </View>
    {editing() && <Modal title={"Open folder on " + props.line.name} close={() => editing.set(false)}>
      <Field label="Folder path" value={draft()} set={draft.set} submit={() => go(draft())} />
      <Action label="Open folder" kind="primary" run={() => go(draft())} disabled={!draft()} />
    </Modal>}
    <If when={preview()}>{f=><FilePreview client={client} line={props.line} file={f()} transfers={model}
      close={()=>preview.set(undefined)} refresh={()=>dir.refetch()} />}</If>
    <If when={change()}>{action=><Modal title={(action()==="rename"?"Rename on ":"Delete from ")+props.line.name}
      busy={busy()} close={()=>{change.set(undefined);error.set("");}}>
      <Text class="font-mono text-sm text-muted-foreground">{dir()?.path}</Text>
      <Each of={selection()} key={f=>f.path}>{item=><Text class="font-medium text-foreground">{item().name+(item().kind==="folder"?"/":"")}</Text>}</Each>
      <If when={action()==="rename"} else={<>
        <Text class="text-sm text-warning">This permanently deletes the selected items, including everything inside selected folders.</Text>
        <Action label="Delete permanently" kind="danger" disabled={!connected()} busy={busy()} run={applyChange} />
      </>}>
        <Field label="New name" value={name()} set={name.set} />
        <Action label="Rename" kind="primary" busy={busy()} run={applyChange}
          disabled={!connected() || !name() || name()===selection()[0]?.name || /[\\/]/.test(name()) || name()==="." || name()===".."} />
      </If>
      <Notice error={error()} />
    </Modal>}</If>
    <If when={copy()}>{items=><Modal title={"Copy from "+props.line.name} close={()=>copy.set(undefined)}>
      <Text class="font-mono text-sm text-muted-foreground">{dir()?.path}</Text>
      <Scroll style={{maxHeight:144}} contentClass="gap-1">
        <Each of={items()} key={f=>f.path}>{f=><Text class="text-sm text-foreground">{f().name+(f().kind==="file"?" · "+formatBytes(f().size):"/")}</Text>}</Each>
      </Scroll>
      <Text class="text-sm text-muted-foreground">Destination machine</Text>
      <Choice label="Destination machine" items={destinations().map(l=>({title:l.name,value:l.target.endpoint}))}
        value={destination()?.target.endpoint||""} set={v=>destination.set(destinations().find(l=>l.target.endpoint===v))} />
      <Field label={single()?"Destination path":"Destination folder"} hint="Relative paths start in the destination account’s home folder." value={output()} set={output.set} />
      <Conflict value={policy()} set={policy.set} />
      <Notice text={single()?"The hub continues the copy if you close the page. Signing out pauses it.":"Folders keep their structure. Stay here until all files are queued. Signing out pauses copies."} />
      <Action label={(policy()==="replace"?"Replace on ":"Copy to ")+(destination()?.name || "machine")} kind="primary"
        disabled={!connected() || !output() || model.busy() || !destination() || !client.connected(destination()!.target)} run={()=>duplicate(items())} />
    </Modal>}</If>
    <If when={source()}>{files => (
      <Modal title={"Upload to " + props.line.name} close={clear}>
        <Text class="font-mono text-sm text-muted-foreground">{dir()?.path}</Text>
        {files().length===1 ? <Field label="File name" value={name()} set={name.set} hint={formatBytes(files()[0].size)} /> :
          <Each of={files()} key={file=>file.id}>{f=><Text class="text-sm text-foreground">{f().name+" · "+formatBytes(f().size)}</Text>}</Each>}
        <Conflict value={policy()} set={policy.set} />
        <Action label={policy() === "replace" ? "Upload and replace" : "Start upload"} kind="primary"
          disabled={!connected() || !name() || /[\\/]/.test(name()) || name() === "." || name() === ".."} run={upload} />
      </Modal>
    )}</If>
    <Notice error={(!change() && error()) || (dir.error() ? message(dir.error()) : "")} text={work() || (dir.loading() ? "Reading folder…" : report())} />
    <Progress model={model} />
    <If when={dir()}>{folder => (
      <View class="gap-4">
        <View class="flex-row flex-wrap items-center">
          <Action label="Home" run={() => go("~")} kind="quiet" />
          <Each of={[...folder().parents].reverse()}>{p => (
            <View class="flex-row items-center shrink">
              <Icon name="next" size={14} />
              <Button accessibilityLabel={"Open " + p()} class={ghost + " shrink"} onPress={() => go(p())}>
                <Text class="font-mono text-sm text-foreground" style={{ numberOfLines: 1 }}>{p().split(folder().separator).pop() || p()}</Text>
              </Button>
            </View>
          )}</Each>
        </View>
        <View class="max-w-[360px]"><Field label="Filter files" value={query()} set={query.set} /></View>
        <View>
          <View class="min-h-12 flex-row flex-wrap items-center gap-1 border-b border-border py-1">
            <View class="grow flex-row items-center gap-2">
              <Select label="Select all on this page" checked={!!count() && count()===visible().length} mixed={!!count() && count()<visible().length}
                disabled={!visible().length || !!work()} toggle={()=>toggle(visible())} />
              <Text class="text-sm font-medium text-muted-foreground">{selection().length?selection().length+" selected":"Select items"}</Text>
              {selection().length>0 && <Action label="Clear" kind="quiet" disabled={!!work()} run={()=>selection.set([])} />}
            </View>
            <If when={selection().length>0}>
              {selection().length===1 && <Action label="Rename" kind="quiet" disabled={!connected() || !!work()} run={()=>{name.set(selection()[0].name);change.set("rename");}} />}
              <Action label="Download ZIP" icon="download" kind="quiet" disabled={!connected() || !!work() || model.busy()} run={()=>archive(selection())} />
              <Action label="Copy to" kind="quiet" disabled={!connected() || !!work() || !destinations().length || model.busy()} run={()=>offerCopy(selection())} />
              <Action label="Delete" kind="danger" disabled={!connected() || !!work()} run={()=>change.set("delete")} />
            </If>
          </View>
          <Each of={entries()} key={f => f.name}>
            {entry => (
              <View class={small() ? "gap-2 border-b border-border py-2" : "min-h-14 flex-row items-center gap-3 border-b border-border py-1.5"}>
                <View class={small()?"flex-row items-center gap-1":"flex-1 flex-row items-center gap-2"}>
                  <Select label={"Select "+entry().name} checked={marked(entry())} disabled={!selectable(entry()) || !!work()} toggle={()=>toggle([entry()])} />
                  {entry().kind === "folder" ? (
                    <Button class="h-11 flex-1 flex-row items-center gap-3 rounded-md px-2 hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring"
                      onPress={() => go(entry().path)} disabled={!entry().path}>
                      <Icon name="files" />
                      <Text class="flex-1 text-sm font-medium text-foreground" style={{ numberOfLines: 1 }}>{entry().name}</Text>
                    </Button>
                  ) : <Button class="flex-1 flex-row items-center gap-3 rounded-md px-2 py-2 hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring"
                    accessibilityLabel={"Preview "+entry().name} onPress={()=>preview.set(entry())} disabled={entry().kind!=="file" || !entry().path}>
                    <Icon name="file" />
                    <View class="flex-1 gap-1">
                      <Text class="text-sm text-foreground" style={{ numberOfLines: small()?3:1 }}>{entry().name}</Text>
                      <Text class="text-xs text-muted-foreground">{entry().kind === "file" ? formatBytes(entry().size) : entry().kind}</Text>
                    </View>
                  </Button>}
                </View>
                {!small() && <Text class="w-44 text-sm text-muted-foreground">{entry().modified ? new Date(entry().modified!).toLocaleString() : "Unknown date"}</Text>}
                {entry().kind === "file" && <View class="flex-row gap-1">
                  <Action label="Copy to" name={"Copy "+entry().name+" to machine"} kind="quiet" disabled={!entry().path || !destinations().length || model.busy() || !!work()}
                    run={()=>offerCopy([entry()])} />
                  <Action label="Download" name={"Download " + entry().name} kind="quiet" icon="download"
                    disabled={model.busy() || !entry().path || !!work()} run={() => model.start({target: target(),path:entry().path},null,entry().name,entry().size)} />
                </View>}
              </View>
            )}
          </Each>
        </View>
        {!entries().length && <Text class="text-sm text-muted-foreground">{folder().entries.length
          ? "No matching files on this page." : "Empty folder. Upload a file or drop one here."}</Text>}
        {folder().total > 250 && <View class="flex-row gap-2">
          <Action label="Previous" run={() => start.set(start()-250)} disabled={!start()} />
          <Action label="Next" run={() => start.set(start()+250)} disabled={start()+250 >= folder().total} />
        </View>}
      </View>
    )}</If>
  </View>;
}
