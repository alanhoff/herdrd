import { resource, signal, Text, View } from "nsh";
import type { Snapshot } from "./Dashboard";
import type { Attach } from "./Programs";
import { Update } from "./Update";
import { message, type Line, type Workspace } from "./control";
import { Action, Detail, formatBytes, Notice, Status } from "./ui";

type Health = { uptime_ms:number; live:number; finished:number; version:string; keeps_running_after_logout?:boolean };
type Metrics = { cpu:number; total:number; used:number; os:string; uptime?:number;
  disks:{size:number;free:number;path:string}[]; processes:{name:string;pid:number;memory:number;cpu:number}[] };

function duration(seconds:number) {
  if(seconds<60) return Math.floor(seconds)+" s";
  if(seconds<3600) return Math.floor(seconds/60)+" min";
  return Math.floor(seconds/3600)+" h "+Math.floor(seconds%3600/60)+" min";
}

export function Overview(props:{data:Snapshot;client:Workspace;line:Line;attach:Attach}) {
  const target=()=>props.line.target;
  const connected=()=>props.client.connected(target());
  const member=()=>props.data.members?.find(m=>m.id===target().endpoint);
  const peer=()=>props.data.status.peers.find(p=>p.id===target().endpoint);
  const path=()=>peer()?.outbound || peer()?.inbound;
  const status=resource(()=>connected() && target(),t=>props.client.call<Health>("status",t));
  const inspect=signal(false);
  const metrics=resource(()=>inspect() && connected() && target(),t=>props.client.call<Metrics>("metrics",t));
  const persistent=()=>status()?.keeps_running_after_logout??props.line.persistent;
  return <>
    <View class="gap-1 border-t border-border pt-4">
      <View class="flex-row flex-wrap items-center gap-3 pb-2">
        <Text class="text-lg font-semibold text-foreground">{props.line.name}</Text>
        <Status label={"Mesh "+(member()?.state || "unknown")} tone={member()?.state==="online"?"healthy":"warning"} />
        <Status label={"Core "+props.line.state} tone={connected()?"healthy":"warning"} />
      </View>
      <Detail label="Hostname" value={props.line.host || "Unavailable"} />
      <Detail label="Last heartbeat" value={props.line.local?"This server":member()?.last_heartbeat_secs==null?"Unavailable":duration(member()!.last_heartbeat_secs!)+" ago"} />
      {!props.line.local && <Detail label="Path" value={path()?path()!.selected+" · "+path()!.rtt_ms.toFixed(2)+" ms":"Unknown"} />}
      <Detail label="Endpoint ID" value={target().endpoint} literal />
      <Detail label="Core ID" value={target().core} literal />
      <Detail label="Core version" value={status()?.version || props.line.version || "Unavailable"} />
      <Detail label="After sign-out" value={persistent()==null?"Unknown":persistent()?"Keeps running":"May stop on account logout"} />
      {status() && !status.error() && <>
        <Detail label="Core uptime" value={duration(status()!.uptime_ms/1000)} />
        <Detail label="Programs" value={status()!.live+" live · "+status()!.finished+" finished"} />
      </>}
      <Notice error={status.error()?message(status.error()):""} />
      {!props.line.local && <View class="mt-3">
        <Update peer={{ client: props.client, line: props.line, attach: props.attach }} refresh={() => status.refetch()} />
      </View>}
    </View>
    <View class="gap-2 border-t border-border pt-4">
      <View class="flex-row flex-wrap items-center justify-between gap-2">
        <Text class="text-base font-semibold text-foreground">Resource usage</Text>
        <Action label={inspect()?"Refresh usage":"Check usage"} icon="refresh" disabled={!connected()} busy={metrics.loading()}
          run={()=>{status.refetch();if(inspect())metrics.refetch();else inspect.set(true);}} />
      </View>
      <Notice error={metrics.error()?message(metrics.error()):""} />
      <If when={metrics()}>{m=><>
        <Detail label="System" value={m().os || "Unavailable"} />
        <Detail label="CPU" value={m().cpu==null?"Unavailable":m().cpu.toFixed(1)+"%"} />
        <Detail label="Memory" value={m().total?formatBytes(m().used)+" of "+formatBytes(m().total):"Unavailable"} />
        <Text class="text-sm font-medium text-foreground">Disks</Text>
        <Each of={m().disks}>{d=><Detail label={d().path} value={formatBytes(d().free)+" free of "+formatBytes(d().size)} />}</Each>
        {!m().disks.length && <Notice text="Disk information unavailable." />}
        <Text class="text-sm font-medium text-foreground">Processes by memory</Text>
        <Each of={m().processes} key={p=>p.pid}>{p=>
          <View class="flex-row items-center gap-3 border-t border-border py-2">
            <Text class="flex-1 font-mono text-xs text-foreground" style={{numberOfLines:1}}>{p().name}</Text>
            <Text class="text-xs tabular-nums text-muted-foreground">{"PID "+p().pid}</Text>
            <Text class="text-xs tabular-nums text-foreground">{formatBytes(p().memory)}</Text>
          </View>}
        </Each>
        {!m().processes.length && <Notice text="No process data available." />}
      </>}</If>
    </View>
  </>;
}
