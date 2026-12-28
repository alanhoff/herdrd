import { Buffer } from "buffer";
import { computed, Image, signal, Text, View, windowSize } from "nsh";
import { page, type Source } from "./browser";
import { message, type Line, type Workspace } from "./control";
import { Action, CopyButton, Field, formatBytes, Modal, Notice } from "./ui";
import type { Transfers } from "./Transfers";

export type Entry = { name:string; path:string; kind:string; size:number; modified?:number; stamp?:string };
type Lines = { text:string; first:number; last:number; lines:number };
const editLimit=256*1024;

export function FilePreview(props:{
  client:Workspace;line:Line; file:Entry; transfers:Transfers; close:()=>void; refresh:()=>void;
}) {
  const file=props.file;
  const target=props.line.target;
  const creating=file.kind==="new";
  const name=props.line.name;
  const loading=signal(false);
  const error=signal("");
  const info=signal("");
  const text=signal("");
  const lines=signal<Lines>();
  const draft=signal("");
  const editing=signal(creating);
  const conflict=signal<string>();
  const overwrite=signal(false);
  const image=signal("");
  const saveAs=signal(creating);
  const path=signal(file.path);
  const ready=()=>props.client.connected(target) && !loading();
  const large=()=>file.size>editLimit;
  const read=(offset=1)=>props.client.call<Lines>("file",target,{path:file.path,offset,limit:large()?120:undefined});
  const syntax = /\.json$/i.test(file.name) ? "json" : /\.md$/i.test(file.name) ? "markdown" : undefined;
  async function load(offset=1) {
    loading.set(true);error.set("");info.set("");
    try {
      if(/\.(png|jpe?g|webp|gif)$/i.test(file.name)) {
        const meta=await props.client.call<{size:number;version:string}>("stat",target,{path:file.path});
        if(meta.size>1024*1024) throw Error("Download to view images larger than 1 MiB.");
        const result=await props.client.call<{data:string}>("preview",target,{path:file.path,offset:0,length:meta.size,version:meta.version});
        const type=result.data.startsWith("iVBORw0KGgo")?"png":result.data.startsWith("/9j/")?"jpeg":
          result.data.startsWith("R0lGOD")?"gif":result.data.startsWith("UklGR")?"webp":"";
        if(!type) throw Error("Not a supported image.");
        image.set("data:image/"+type+";base64,"+result.data);
        return;
      }
      const contents=await read(offset);
      if(contents.text.includes("\0")) throw Error("Binary file. Use Download.");
      lines.set(contents);
      text.set(contents.text);
      draft.set(contents.text);
      editing.set(false);
      conflict.set(undefined);
      overwrite.set(false);
      saveAs.set(false);
    } catch(e) { error.set(message(e)); }
    finally {loading.set(false);}
  }
  if(!creating) void load();
  const changes=computed(()=>{
    const old=(conflict()||"").split("\n");
    const next=draft().split("\n");
    let i=0;
    while(i<Math.min(old.length,next.length) && old[i]===next[i]) i++;
    let a=old.length,b=next.length;
    while(a>i && b>i && old[a-1]===next[b-1]) {a--;b--;}
    return "Line "+(i+1)+"\n"+old.slice(i,a).map(v=>"- "+v).concat(next.slice(i,b).map(v=>"+ "+v)).join("\n").slice(0,8192);
  });
  async function save() {
    if(!ready()) return;
    loading.set(true);
    info.set("");error.set("");
    const bytes=Buffer.from(draft());
    try {
      if(bytes.length>editLimit) throw Error("Use Upload for text over 256 KiB.");
      if(saveAs()) {
        const filename=path().split(/[\\/]/).pop();
        if(!filename || filename==="." || filename==="..") throw Error("Enter a file name.");
        const source=await page<Source>("draft",{name:filename},bytes);
        const operation=await props.transfers.start(null,{target,path:path()},filename,source.size,source);
        if(!operation || props.transfers.jobs().find(j=>j.id===operation)?.phase!=="complete")
          throw Error(props.transfers.error() || "Check the transfer queue.");
        props.refresh();
        props.close();
        return;
      }
      if(overwrite()) await props.client.call("overwrite",target,{path:file.path,data:bytes.toString("base64")});
      else {
        if(!text()) throw Error("An empty original has no match. Save as a new file or confirm replacement.");
        await props.client.call("edit",target,{path:file.path,edits:[{old:text(),new:draft()}]});
      }
      await load();
      if(!error()) info.set("Saved on "+name+".");
      props.refresh();
    } catch(e) {
      error.set(message(e));
      if(!saveAs() && !overwrite() && text()) {
        try {
          const current=await read();
          if(current.text!==text()) conflict.set(current.text);
        } catch { /* Keep the original save error and the draft. */ }
      }
    } finally {loading.set(false);}
  }
  return <Modal title={(creating?"New file":file.name)+" · "+name} busy={loading()} close={props.close}>
    {!creating && <View selectable class="gap-1">
      <Text class="font-mono text-xs text-muted-foreground">{file.path}</Text>
      <Text class="text-xs text-muted-foreground">{formatBytes(file.size)+(file.modified?" · "+new Date(file.modified).toLocaleString():"")}</Text>
    </View>}
    {saveAs() && <Field label="New file path" value={path()} set={path.set} hint="Existing files won’t be replaced." />}
    <If when={image()}>{src=><Image role="image" src={src()} accessibilityLabel={"Preview "+file.name} style={{height:Math.min(360,windowSize().height/2),objectFit:"contain"}} />}</If>
    <If when={editing()} else={<>
      <If when={lines()}>{v=><>
        {large() && <View class="flex-row flex-wrap items-center gap-2">
          <Action label="Previous lines" disabled={v().first<=1 || !ready()} run={()=>load(Math.max(1,v().first-120))} />
          <Text class="text-xs text-muted-foreground">{v().first+"–"+v().last+" of "+v().lines}</Text>
          <Action label="Next lines" disabled={v().last>=v().lines || !ready()} run={()=>load(v().last+1)} />
        </View>}
        {text() ? <View selectable><Text class="font-mono text-sm text-foreground">{text().slice(0,32768)}</Text></View> : <Notice text="Empty file."/>}
        {text().length>32768 && <Notice text="Showing the first 32,768 characters in this page. Download for the full text." />}
        {!large() && v().last>=v().lines && <Action label="Edit file" disabled={!ready()} run={()=>{editing.set(true);info.set("");}} />}
      </>}</If>
    </>}>
      <Field label="File contents" multiline tall value={draft()} set={draft.set} language={syntax} />
      {conflict()!==undefined && <View selectable class="gap-2">
        <Text class="text-sm font-medium text-warning">File changed · current (−) and proposed (+)</Text>
        <Text class="font-mono text-xs text-foreground">{changes()}</Text>
        <Action label="Reload and discard draft" run={()=>load()} />
      </View>}
      {!text() && !saveAs() && <Notice text="An empty file has no text to match. Use Save as or confirm replacement." />}
      {overwrite() && <Text class="text-sm text-warning">This will replace all contents on {name}, including changes made since you opened the file.</Text>}
      <View class="flex-row flex-wrap gap-2">
        <Action label={saveAs()?"Create file":overwrite()?"Confirm replacement":"Save changes"} kind={overwrite()?"danger":"primary"}
          disabled={!ready() || (saveAs() ? !path() || props.transfers.busy() : !overwrite() && (!text() || conflict()!==undefined || text()===draft()))} run={save} />
        {!saveAs() && <>
          <Action label="Save as" run={()=>{saveAs.set(true);overwrite.set(false);path.set(file.path+".copy");}} />
          {!overwrite() && (!text() || conflict()!==undefined) && <Action label="Replace entire file" kind="danger" run={()=>overwrite.set(true)} />}
        </>}
      </View>
    </If>
    <Notice error={error()} text={loading()?"Working on "+name+"…":info()} />
    {!creating && !editing() && <View class="flex-row flex-wrap gap-2">
      <CopyButton label="Copy path" text={file.path} />
      <Action label="Download" disabled={!ready() || props.transfers.busy()} run={()=>{
        void props.transfers.start({target,path:file.path},null,file.name,file.size);props.close();
      }} />
    </View>}
  </Modal>;
}
