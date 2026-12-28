import { computed, signal, Text, View, windowSize } from "nsh";
import { Button } from "nsh/base";
import { page } from "./browser";
import { message, type News, type Target, type TerminalRecord, type Workspace } from "./control";
import { Action, Choice, Field, Icon, Notice, Status } from "./ui";
import { ProgramDetails } from "./ProgramDetails";
import type { Attach } from "./Programs";

const transitions:Record<string,string>={created:"Started",lost:"Process lost",restarted:"Process replaced",finished:"Finished",
  removed:"Removed",status:"Status",turn:"Turn",title:"Title changed",labels:"Labels changed",keep:"Recovery changed"};
function detail(item:News) {
  switch (item.type) {
    case "status": return item.status || "Cleared";
    case "turn": return [item.turn,item.status].filter(Boolean).join(" · ");
    case "finished": return item.code!=null?"Exit "+item.code:"";
    case "title": return item.title || "Cleared";
    case "labels": return Object.entries(item.labels||{}).filter(([k])=>k!=="herdrd_op").map(([k,v])=>k+"="+v).join(" · ") || "Cleared";
    default:return "";
  }
}
export function Activity(props:{client:Workspace;attach:Attach}) {
  const client=props.client;
  const search=signal("");
  const machine=signal("all");
  const error=signal("");
  const selected=signal<{target:Target;row:TerminalRecord}>();
  const events=computed(()=>client.news().filter(item=>{
    if (!item.target) return true;
    if (machine()!=="all" && item.target.endpoint!==machine()) return false;
    const labels=Object.entries(item.labels||{}).filter(([k])=>k!=="herdrd_op").map(pair=>pair.join("="));
    return [item.address,item.title,item.status,transitions[item.type],...labels].join(" ").toLowerCase().includes(search().trim().toLowerCase());
  }));
  const label=(e:News)=>(client.find(e.target!)?.name || "Unavailable")+"/"+e.address?.split("/").at(-1);
  async function inspect(event:News) {
    const line=client.find(event.target!);
    if(!line) return;
    error.set("");
    try {
      const row=await client.call<TerminalRecord>("get",line.target,{terminal:event.address!.split("/").at(-1)});
      selected.set({row,target:line.target});
    } catch(e){error.set(message(e));}
  }
  async function notify() {
    error.set("");
    if(client.alerts()) {client.alerts.set(false);return;}
    try {
      const permission=await page<string>("notifications");
      if(permission!=="granted") throw Error("Notifications are off. Check the browser’s site permissions.");
      client.alerts.set(true);
    } catch(e){error.set(message(e));}
  }
  return <View class="gap-4">
    <View class="flex-row flex-wrap items-center justify-between gap-3">
      <Text role="header" accessibilityLevel={1} class="text-2xl font-semibold text-foreground">Activity</Text>
      <Status label={client.watching()?"Following events":"Monitoring interrupted"} tone={client.watching()?"healthy":"warning"} />
    </View>
    <View class={windowSize().width<820?"gap-3":"flex-row flex-wrap items-end gap-3"}>
      <View class={windowSize().width<820?"":"w-[260px]"}>
        <Field label="Filter by terminal or label" value={search()} set={search.set}/>
      </View>
      <Choice label="Filter machine" value={machine()} set={machine.set}
        items={[{title:"All machines",value:"all"},...client.lines().map(l=>({title:l.name,value:l.target.endpoint}))]} />
      <Action label={client.alerts()?"Disable notifications":"Enable notifications"} run={notify}/>
    </View>
    <Notice error={error()} text="Notifications cover completion, errors and input requests while this dashboard is open." />
    <View class="border-t border-border">
      {!events().length && <Text class="py-5 text-sm text-muted-foreground">{search()?"No matches in recent activity.":"No events since you opened the dashboard."}</Text>}
      <Each of={events()}>{n=><If when={n().target} else={
        <Text class="border-b border-border py-3 text-sm text-warning">{"Monitoring gap at "+new Date(n().when).toLocaleTimeString()+". Some events may be missing."}</Text>
      }>
        <Button class="flex-row items-center gap-3 rounded-md border-b border-border px-1 py-3 hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring"
          disabled={n().type==="removed" || !client.connected(n().target!)} onPress={()=>inspect(n())}>
          <View class="flex-1 gap-1">
            <Text class="font-mono text-sm text-foreground" style={{numberOfLines:1}}>{label(n())}</Text>
            <Text class="text-sm text-muted-foreground">{[transitions[n().type]||n().type,detail(n())].filter(Boolean).join(" · ")}</Text>
          </View>
          <Text class="text-xs tabular-nums text-muted-foreground">{new Date(n().when).toLocaleTimeString()}</Text>
          {n().type!=="removed" && <Icon name="next"/>}
        </Button>
      </If>}</Each>
    </View>
    <If when={selected()}>{s=><If when={client.find(s().target)}>{line=>
      <ProgramDetails initial={s().row} line={line()} client={client} attach={(l,t,observe)=>{selected.set(undefined);props.attach(l,t,observe);}}
        close={()=>selected.set(undefined)} screen refresh={()=>{}} />
    }</If>}</If>
  </View>;
}
