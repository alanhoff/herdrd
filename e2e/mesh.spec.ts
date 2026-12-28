import {test,expect} from "./fixtures";
import {button,field,lab,navigate,selectFile,signIn,tab} from "./helpers";
import {execFileSync} from "node:child_process";
import {writeFile} from "node:fs/promises";
import {join} from "node:path";
import type {Page} from "@playwright/test";

function compose(...args:string[]) {
  return execFileSync("docker",["compose",...args],{cwd:lab().root,timeout:30000,encoding:"utf8",stdio:"pipe"}).trim();
}
function remote(machine:string,...args:string[]) {
  return compose("exec","-T",machine,...args);
}
function network(...args:string[]) {
  return compose("exec","-T","-u","root","alpha",...args);
}
function isolate(add:boolean,udp=false) {
  for (const [chain,flag] of [["OUTPUT","-o"],["INPUT","-i"]])
    network("iptables",add?"-I":"-D",chain,flag,"eth0",...(udp?["-p","udp"]:[]),"-j","DROP");
}
const status=(name:string)=>JSON.parse(remote(name,"herdrd","status","--json"));
const members=(name:string)=>JSON.parse(remote(name,"herdrd","members","--json")) as {id:string;name:string;state:string}[];
const deadline={timeout:90000,intervals:[750,1500,2500]};
async function elapsed(start:number,ms:number) {
  await expect.poll(()=>Date.now()-start,{timeout:ms+5000,intervals:[500]}).toBeGreaterThanOrEqual(ms);
}
async function enter(page:Page,who:string) {
  await navigate(page,"Programs");
  await button(page,"Select "+who).click({timeout:90000});
  await expect(button(page,"Run program")).toBeEnabled(deadline);
}
async function begin(page:Page) {
  await button(page,"Run program").click();
  await field(page,"Executable").fill("sh");
  await field(page,"Arguments").fill(JSON.stringify(["-c","echo READY; while read answer; do echo $answer >> inputs; echo ok; done"]));
  await field(page,"Program name (optional)").fill("survivor");
  await page.getByRole("dialog").getByRole("button",{name:"Run program"}).click();
  await page.getByRole("dialog").getByRole("button",{name:"Attach",exact:true}).click();
  await expect(button(page,"Enter")).toBeEnabled();
  await expect(page.getByRole("button",{name:/READY/})).toBeVisible();
}
async function type(page:Page,value:string) {
  await page.getByRole("textbox",{name:/Terminal alpha/}).focus();
  await page.keyboard.type(value);
  await button(page,"Enter").click();
}

test("B02 B04 B08 B09 B12 · isolation, netem, relay fallback, standby promotion and return",async({page,context})=>{
  test.setTimeout(11*60000);
  await page.goto("/dashboard");
  await signIn(page);
  await expect(button(page,"Invite machine")).toBeVisible();
  compose("up","-d","backup");
  // Start this core in a real PAM login session, never the host user's account.
  compose("exec","-d","-T","-u","root","alpha","sh","-ec",
    "su --login member -c '/usr/local/bin/hc server start && touch logged-in && until test -e logout; do sleep .2; done' && touch logged-out");
  await expect.poll(()=>remote("alpha","sh","-c","test ! -f logged-in || echo ready")).toBe("ready");
  for(const peer of ["alpha","bravo","charlie"]) {
    // Pass the token through the pipe, not the argument list, log or test report.
    const token=remote("server","herdrd","invite","--name",peer,"--expires","10m");
    execFileSync("docker",["compose","exec","-T",peer,"sh","-ec","umask 077; cat >invite; touch ready"],
      {cwd:lab().root,input:token,timeout:10000,stdio:"pipe"});
  }
  await expect.poll(()=>members("server").filter(m=>m.state==="online").length,deadline).toBe(4);
  const granted=members("server");
  const original=granted.find(m=>m.name==="alpha")!.id;
  const hub=granted.find(m=>m.name==="hub")!.id;
  const selected=()=>status("server").peers.find((p:any)=>p.id===original)?.outbound?.selected;
  const received=()=>remote("alpha","sh","-c","if test -f inputs; then cat inputs; fi").split("\n").filter(Boolean);
  const facts=()=>JSON.parse(remote("alpha","hc","get","survivor","--json"));
  await page.reload();
  await page.getByRole("button",{name:/charlie, Online/}).click({timeout:30000});
  await button(page,"Revoke access").click();
  await button(page,"Revoke").click();
  await expect.poll(()=>members("server").find(m=>m.name==="charlie")?.state).toBe("revoked");
  await page.reload();
  await page.getByRole("button",{name:/alpha, Online/}).click({timeout:30000});
  await button(page,"Open machine").click();
  await expect(page.getByText("Core uptime",{exact:true})).toBeVisible({timeout:35000});
  expect(JSON.parse(remote("alpha","hc","server","status","--json")).keeps_running_after_logout==null).toBe(true);
  await expect(page.getByText("Unknown",{exact:true}).first()).toBeVisible();
  await button(page,"Programs").click();
  await begin(page);
  const pid=facts().pid;
  remote("alpha","touch","logout");
  await expect.poll(()=>remote("alpha","sh","-c","test ! -f logged-out || echo closed")).toBe("closed");
  expect(facts().pid).toBe(pid);
  console.log("alpha PAM login ended; no logind, persistence Unknown; same PID");
  await expect.poll(selected,deadline).toBe("direct");
  isolate(true,true);
  try {
    await expect.poll(selected,deadline).toBe("relay");
    await expect(button(page,"Take control").or(button(page,"Enter"))).toBeVisible({timeout:30000});
    if(await button(page,"Take control").isVisible()) await button(page,"Take control").click();
    await type(page,"first");
    await expect.poll(received).toEqual(["first"]);
    expect(network("iptables","-nvL","OUTPUT")).toMatch(/[1-9]\d*\s+\S+\s+DROP\s+udp/);
  } finally { isolate(false,true); }
  await expect.poll(selected,deadline).toBe("direct");
  console.log("alpha direct → relay with terminal input → direct");
  isolate(true);
  const short=Date.now();
  try {
    await type(page,"inflight");
    await elapsed(short,5000);
    expect(received()).toEqual(["first"]);
  } finally { isolate(false); }
  await expect.poll(()=>status("server").peers.some((p:any)=>p.id===original),deadline).toBe(true);
  const second=await context.newPage();
  await second.goto("/dashboard");
  await enter(second,"bravo");
  isolate(true);
  const cut=Date.now();
  try {
    await expect(button(page,"Retry now")).toBeVisible(deadline);
    console.log("alpha partition to stale ms",Date.now()-cut);
    await expect(button(page,"Enter")).toHaveCount(0);
    await page.keyboard.type("stale");
    await page.keyboard.press("Enter");
    await tab(page,"Programs").click();
    await expect(page.getByText("Stale",{exact:true}).first()).toBeVisible();
    await expect(page.getByText("survivor",{exact:true}).first()).toBeVisible();
    await second.getByRole("button",{name:"Quick execution"}).click();
    await field(second,"Executable").fill("hostname");
    await button(second,"Execute").click();
    await expect(second.getByRole("dialog").getByText("bravo",{exact:true})).toBeVisible();
    await second.close();
    await elapsed(cut,33000);
    expect(network("iptables","-nvL","OUTPUT")).toMatch(/[1-9]\d*\s+\S+\s+DROP/);
    await page.getByRole("tab",{name:/Terminal/}).click();
  } finally { isolate(false); }
  const restored=Date.now();
  await expect.poll(()=>JSON.parse(remote("server","hc","machine","ls","--json")).machines.find((m:any)=>m.name==="alpha")?.state,deadline).toBe("connected");
  const healthy=Date.now();
  await expect(button(page,"Take control")).toBeVisible({timeout:30000});
  await expect(page.getByRole("button",{name:/READY/})).toBeVisible();
  await expect(page.getByText("Machine disconnected",{exact:true})).toHaveCount(0);
  expect(facts().pid).toBe(pid);
  const handoffs=received();
  expect(handoffs.filter(v=>v==="inflight").length).toBeLessThanOrEqual(1);
  expect(handoffs.every(v=>v==="first"||v==="inflight")).toBe(true);
  console.log("alpha mesh / fresh paint ms / previously handed off",healthy-restored,Date.now()-healthy,handoffs.length-1);

  await expect.poll(()=>{
    const peer=status("alpha");
    return [peer.control.connected,peer.network.relay_connected,selected()];
  },deadline).toEqual([true,true,"direct"]);
  console.log("alpha control, home relay and direct path ready ms",Date.now()-restored);
  await expect(button(page,"Take control")).toBeVisible({timeout:30000});
  await button(page,"Take control").click();
  await expect(button(page,"Enter")).toBeEnabled();
  network("tc","qdisc","replace","dev","eth0","root","netem","delay","100ms","30ms","loss","5%");
  const impaired=Date.now();
  try {
    const accepted:string[]=[];
    for(let i=0;i<5;i++) {
      await elapsed(impaired,i*5500);
      if(await button(page,"Take control").isVisible()) await button(page,"Take control").click();
      await expect(button(page,"Enter")).toBeEnabled();
      const key="packet"+i;
      await type(page,key);
      accepted.push(key);
      await expect.poll(received).toEqual([...handoffs,...accepted]);
    }
    await elapsed(impaired,30000);
    const drops=Number(network("tc","-s","qdisc","show","dev","eth0").match(/dropped (\d+)/)?.[1]);
    expect(drops).toBeGreaterThan(0);
    console.log("alpha netem ms / drops / handoffs",Date.now()-impaired,drops,accepted.length);
  } finally {network("tc","qdisc","del","dev","eth0","root");}

  await button(page,"Detach").click();
  await tab(page,"Files").click();
  const path=join(lab().root,"leader-only");
  await writeFile(path,Buffer.alloc(12*1024*1024));
  await selectFile(page,path);
  await button(page,"Start upload").click();
  await button(page,"Pause").click();
  await expect(button(page,"Resume")).toBeVisible();
  const backup=await context.newPage();
  await backup.goto("https://backup:8443/dashboard");
  await signIn(backup);
  await expect(tab(backup,"Programs")).toHaveCount(0);
  await expect(button(backup,"Invite machine")).toHaveCount(0);
  await tab(backup,"Health").click();
  await expect(backup.getByText("Standby",{exact:true})).toBeVisible();
  await button(backup,"Sign out").click();
  await expect(button(backup,"Sign in")).toBeVisible();
  isolate(true,true);
  try {
    const inbound=()=>status("alpha").peers.find((p:any)=>p.id===hub)?.inbound?.selected;
    await expect.poll(()=>selected() ?? inbound(),deadline).toBe("relay");
    await page.reload();
    await enter(page,"alpha");
    await expect(page.getByText("survivor",{exact:true}).first()).toBeVisible();
    expect(network("iptables","-nvL","OUTPUT")).toMatch(/[1-9]\d*\s+\S+\s+DROP\s+udp/);
    console.log("restored alpha program over blocked UDP, hub outbound / alpha inbound",selected(),inbound());
    compose("stop","-t","5","server");
    const start=Date.now();
    await expect.poll(()=>status("backup").role,deadline).toBe("leader");
    await expect.poll(()=>members("backup").some(m=>m.id===original && m.state==="online"),deadline).toBe(true);
    expect(members("backup").find(m=>m.name==="charlie")?.state).toBe("revoked");
    await signIn(backup);
    await enter(backup,"alpha");
    await expect(backup.getByText("survivor",{exact:true}).first()).toBeVisible();
    await tab(backup,"Files").click();
    await expect(button(backup,"Upload")).toBeEnabled();
    await expect(button(backup,"Refresh queue")).toHaveCount(0);
    remote("alpha","test","!","-e","leader-only");
    console.log("promotion with UDP blocked through usable backup ms",Date.now()-start);
    compose("start","server");
    await expect.poll(()=>{try{return status("server").role;}catch{return "";}},deadline).toBe("standby");
    await expect(button(page,"Sign in")).toBeVisible({timeout:30000});
    await signIn(page);
    await expect(tab(page,"Programs")).toHaveCount(0);
    await expect(button(page,"Invite machine")).toHaveCount(0);
    expect(facts().pid).toBe(pid);
    expect(received()).toHaveLength(handoffs.length+5);
  } finally {isolate(false,true);}
});
