import { cleanup, computed, effect, Scroll, signal, Text, untracked, View, windowSize } from "nsh";
import { page, slice, type Source } from "./browser";
import { id, message, Uncertain, type Workspace, type Target } from "./control";
import { Action, formatBytes, Notice } from "./ui";

export type Remote = { target: Target; path: string };
export type Job = {
  id: string; from?: Remote; to?: Remote; name: string; size: number; modified: number;
  policy: string; offset: number; verified: number; phase: string; error?: string; active?:boolean; expires:number;
  speed?:number; saved?:boolean;
};
type Range = { id: string; offset: number; length: number; digest: string };
type Frame = Range & { event: string; error?: string; job: Job };
const interrupted = Error("Transfer interrupted.");

export async function move(client: Workspace, job: Job, source: Source | undefined, progress: (job: Job) => void, signal: AbortSignal) {
  const ws = client.stream();
  const update = (p: Partial<Job>) => { job = { ...job, ...p }; progress(job); };
  let header: Range | undefined;
  let chain = Promise.resolve();
  const upload = async (frame: Frame) => {
    if (!source) throw Error("Reselect the original source.");
    const bytes = await slice(source.id, frame.offset, frame.length);
    const digest = await page<string>("digest", {}, bytes);
    if (frame.event !== "upload" && frame.digest !== digest) throw Error("Selected file changed.");
    ws.send(JSON.stringify({ event:frame.event, id: frame.id, offset: frame.offset, length: bytes.length, digest }));
    if (frame.event === "upload") ws.send(bytes);
  };
  return new Promise<Job>((resolve, reject) => {
    let deadline: ReturnType<typeof setTimeout>;
    const fail = (e: unknown) => {
      clearTimeout(deadline);
      ws.close();
      reject(e);
    };
    const reset = () => {
      clearTimeout(deadline);
      deadline = setTimeout(() => fail(Error("Transfer stalled. Reconnect and resume.")), 115000);
    };
    reset();
    signal.addEventListener("abort", () => fail(Error("Transfer paused.")), { once: true });
    ws.onopen = () => ws.send(JSON.stringify({ kind: "transfer", id: job.id, size:job.size, modified:source?.modified, offset:job.offset }));
    async function consume(data: string | ArrayBuffer | Blob) {
      if (signal.aborted) throw Error("Transfer paused.");
      reset();
      if (data instanceof ArrayBuffer) {
        if (!header || header.id !== job.id || data.byteLength !== header.length) throw Error("Unexpected download range.");
        const digest = await page<string>("write", { ...header, size: header.length }, new Uint8Array(data));
        ws.send(JSON.stringify({ ...header, digest }));
        header = undefined;
        return;
      }
      if (typeof data !== "string") throw Error("Unexpected browser data.");
      const frame = JSON.parse(data) as Frame;
      if (frame.error) throw Error(frame.error);
      switch (frame.event) {
        case "ready": update({phase: job.offset ? "checking" : "running"}); break;
        case "upload": await upload(frame); break;
        case "download": header = frame; break;
        case "progress": update({phase:"running", offset:frame.offset}); break;
        case "resume": case "verify":
          if (source) await upload(frame);
          else {
            const digest = await page<string>("verify", { ...frame, size: frame.length });
            ws.send(JSON.stringify({ ...frame, digest }));
          }
          if (frame.event==="verify") update({ phase: "verifying", verified: frame.offset + frame.length });
          break;
        case "done":
          clearTimeout(deadline);
          ws.close();
          resolve(frame.job);
          break;
      }
    }
    ws.onmessage = e => { chain = chain.then(() => consume(e.data)).catch(fail); };
    ws.onclose = () => { void chain.then(() => { clearTimeout(deadline); reject(interrupted); }); };
  });
}

export function transfers(client: Workspace) {
  const jobs = signal<Job[]>([]);
  const error = signal("");
  const controllers = new Map<string,AbortController>();
  const handles = new Map<string,Source>();
  const rates = new Map<string,{bytes:number;when:number}>();
  const revision = signal(0);
  const expanded = signal<boolean>();
  const committing = signal(false);
  const busy = computed(()=>committing() || jobs().filter(j=>j.active).length>=4);
  let polling=false;
  let disposed=false;
  void page("expire").catch(()=>{});
  const show=(job:Job) => {
    const bytes=job.offset+job.verified;
    const origin=rates.get(job.id);
    if(!origin) rates.set(job.id,{bytes,when:Date.now()});
    if(origin && Date.now()>origin.when+500) job.speed=(bytes-origin.bytes)*1000/(Date.now()-origin.when);
    return job;
  };
  function update(job:Job) {
    jobs.set([show(job),...jobs().filter(j=>j.id!==job.id)]);
  }
  function release(id:string) {
    const file=handles.get(id);
    if(file) void page("release",{id:file.id});
    handles.delete(id);
    rates.delete(id);
  }
  const labels=(r?:Remote)=>r ? (client.find(r.target)?.name || r.target.endpoint.slice(0,8))+" · "+r.path : "This browser";
  const target=(j:Job)=>client.find((j.from || j.to)!.target)?.target;
  async function refresh() {
    if(polling || disposed || !client.online()) return;
    polling=true;
    try {
      const result=await client.call<Job[]>("transfer.list");
      if(disposed) return;
      const current=jobs();
      let published=false;
      const next=result.map(j=>{
        const previous=current.find(o=>o.id===j.id);
        if(j.phase==="blocked") { controllers.get(j.id)?.abort(); release(j.id);return j; }
        if(previous && controllers.has(j.id)) return previous;
        if(previous && previous.phase!==j.phase && j.phase==="complete") {
          published=true;
          release(j.id);
        }
        if(previous?.saved) j.saved=true;
        return show(j);
      });
      for(const job of current) {
        if(controllers.has(job.id) && !next.some(j=>j.id===job.id)) next.push(job);
        else if(!next.some(j=>j.id===job.id)) release(job.id);
      }
      jobs.set(next);
      if(published) revision.update(n=>n+1);
    } catch(e) { if(client.online()) error.set(message(e)); }
    finally {polling=false;}
  }
  async function resume(job:Job, initial=false) {
    if(controllers.has(job.id)) return;
    const route=target(job);
    if(!route) {error.set("Wait for the original machine.");return;}
    const controller=new AbortController();
    expanded.set(true);
    controllers.set(job.id,controller);
    rates.delete(job.id);
    error.set("");
    update({...job,phase:"checking",active:true,error:""});
    try {
      let file=handles.get(job.id);
      if(!job.from && !file) {
        const files=await page<Source[]>("pick");
        const first=files[0];
        if(files.length!==1 || first.size!==job.size || first.modified!==job.modified) {
          for(const f of files) void page("release",{id:f.id});
          throw Error("Reselect the original file, unchanged.");
        }
        file=first;
        handles.set(job.id,file);
      }
      if(job.from && job.to) {
        const answer=await client.call<Job>("transfer.resume",route,{id:job.id});
        update(answer);
        return;
      }
      if(!initial && !job.to) await page("prepare",job);
      if(controller.signal.aborted) return;
      const done=await move(client,job,file,j=>update({...j,active:true,error:""}),controller.signal);
      update(done);
      if(!done.to) {
        await page("save",done);
        update({...done,saved:true});
      } else revision.update(n=>n+1);
      release(job.id);
    } catch(e) {
      if(!controller.signal.aborted) {
        // The hub's checkpoint, not a lost final reply, decides whether we finished.
        if(e!==interrupted) error.set(message(e));
        if(!job.from && /changed|original file/.test(message(e))) release(job.id);
      }
      if(!job.to) await page("close",{id:job.id}).catch(()=>{});
    } finally {
      controllers.delete(job.id);
      await refresh();
    }
  }
  async function start(from: Remote | null, to: Remote | null, name: string, size: number, file?: Source, policy = "cancel",
    selection?:{archive?:{name:string;stamp?:string}[];stamp?:string}) {
    if (busy()) {error.set("Pause a transfer to free a slot.");return;}
    committing.set(true);
    expanded.set(true);
    error.set("");
    const operation=id();
    let job:Job;
    try {
      if(!to && !selection?.archive) await page("prepare",{id:operation,offset:0,size});
      job=await client.call<Job>("transfer.begin",(from || to)!.target,
        { from,to,name,policy,size,modified:file?.modified,...selection },operation);
      if(file) handles.set(operation,file);
      update(job);
    } catch(e) {
      error.set(message(e));
      if(!to) await page("discard",{id:operation}).catch(()=>{});
      if(file) await page("release",{id:file.id});
      if(e instanceof Uncertain) await refresh();
      return;
    } finally {committing.set(false);}
    if(!from || !to) await resume(job,!selection?.archive);
    return job.id;
  }
  async function stop(job:Job,cancel:boolean) {
    const route=target(job);
    if(!route) return;
    error.set("");
    controllers.get(job.id)?.abort();
    try {
      const result=await client.call<Job>(cancel?"transfer.cancel":"transfer.pause",route,{id:job.id});
      if(cancel) {
        release(job.id);
        if(!job.to) await page("discard",{id:job.id}).catch(()=>{});
        jobs.set(jobs().filter(j=>j.id!==job.id));
      } else update(result);
    } catch(e) { error.set(message(e)); }
    finally {await refresh();}
  }
  async function save(job:Job) {
    error.set("");
    try {
      await page("save",job);
      update({...job,saved:true});
    } catch {error.set("The browser’s staged file is unavailable. Download again.");}
  }
  effect(()=>{
    const online=client.online();
    client.lines();
    untracked(()=>{
      if(online) void refresh();
      else for(const controller of controllers.values()) controller.abort();
    });
  });
  const timer=setInterval(()=>{
    if(jobs().some(j=>j.active && !controllers.has(j.id) || j.expires*1000<=Date.now() && j.phase!=="blocked")) void refresh();
  },1200);
  cleanup(()=>{
    disposed=true;
    clearInterval(timer);
    for(const controller of controllers.values()) controller.abort();
    for(const key of handles.keys()) release(key);
  });
  return {start,jobs,busy,error,refresh,resume,save,stop,labels,revision,expanded,has:(id:string)=>handles.has(id),online:client.online};
}
export type Transfers = ReturnType<typeof transfers>;

const phases:Record<string,string> = {preparing:"Preparing ZIP",ready:"Queued",running:"Transferring",checking:"Checking partial file",
  verifying:"Verifying",publishing:"Checking publication",complete:"Complete",staged:"Staged in this browser",
  paused:"Paused",failed:"Failed",blocked:"Access unavailable",conflict:"Conflict"};

export function Progress(props: { model: Transfers }) {
  const model=props.model;
  const finished=(job:Job)=>job.phase==="complete" || job.phase==="staged";
  const open=()=>model.expanded() ?? model.jobs().some(j=>!finished(j) && j.phase!=="blocked");
  cleanup(()=>model.expanded.set(undefined));
  return <View class="gap-2">
    <Notice error={model.error()} />
    <If when={model.jobs().length>0}>
      <View class="flex-row flex-wrap items-center justify-between gap-2">
        <Action label={"Transfers · "+model.jobs().length} name={open()?"Hide transfers":"Show transfers"}
          kind="quiet" icon={open()?"up":"down"} run={()=>model.expanded.set(!open())} />
        <Action label="Refresh queue" icon="refresh" kind="quiet" run={model.refresh} disabled={!model.online()} />
      </View>
      <If when={open()}>
        <Scroll style={{maxHeight:Math.max(300,windowSize().height*0.42)}}>
          <Each of={model.jobs()} key={j=>j.id}>{item=>{
            const j=()=>item();
            const checking=()=>j().phase==="verifying";
            const done=()=>checking()?j().verified:j().offset;
            const remaining=()=>Math.max(0,j().size-done());
            const control=()=>j().active && model.online();
            return <View role="group" accessibilityLabel={"Transfer "+j().name} class="gap-2 border-t border-border py-3">
              <View class="flex-row flex-wrap items-center gap-2">
                <Text class="grow shrink text-sm font-medium text-foreground">{j().name}</Text>
                <Text role="status" class="text-sm font-medium text-foreground">{j().saved?"Download requested":phases[j().phase] || j().phase}</Text>
              </View>
              <If when={j().phase!=="blocked"}>
                <Text class="font-mono text-xs text-muted-foreground">{model.labels(j().from)+" → "+model.labels(j().to)}</Text>
                {!finished(j()) && <>
                  <View class="h-1 rounded-full bg-muted">
                    <View class="h-1 rounded-full bg-primary" style={{width:`${j().size ? 100*done()/j().size : 0}%`}} />
                  </View>
                  <Text class="text-xs tabular-nums text-muted-foreground">
                    {formatBytes(done())+" of "+formatBytes(j().size)+" · "+formatBytes(remaining())+" left"+
                    (control() && (j().speed||0)>0 ? " · "+formatBytes(j().speed!)+"/s · ~"+Math.ceil(remaining()/j().speed!)+" s" : "")}
                  </Text>
                </>}
                <View class="flex-row flex-wrap gap-2">
                  {j().phase==="staged" && <Action label="Save download" run={()=>model.save(j())} disabled={!model.online()} />}
                  {!finished(j()) && j().phase!=="preparing" && (control() ?
                    <Action label="Pause" run={()=>model.stop(j(),false)} /> :
                    <Action label={!j().from && !model.has(j().id)?"Reselect and resume":"Resume"} run={()=>model.resume(j())} disabled={model.busy() || !model.online()} />)}
                  <Action label={finished(j())?"Dismiss":"Cancel transfer"} run={()=>model.stop(j(),true)} kind="quiet" disabled={!model.online() || j().phase==="preparing" && !!j().active} />
                </View>
              </If>
              <Notice error={j().error} />
            </View>;
          }}</Each>
        </Scroll>
        <Text class="text-xs text-muted-foreground">Transfers expire after seven days without progress. Dismissing a download clears its staged copy.</Text>
      </If>
    </If>
  </View>;
}
