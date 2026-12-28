import {test,expect} from "./fixtures";
import {button,choose,control,field,hc,lab,navigate,open,peerLinks,reachable,recorder,tab} from "./helpers";
import {execFileSync} from "node:child_process";
import {randomUUID} from "node:crypto";
import {join} from "node:path";
import {existsSync} from "node:fs";
import {readFile} from "node:fs/promises";
import {json} from "./proxy";

test("B03 · identical terminal numbers, explicit hub and qualified peer addresses",async({page})=>{
  const machines=["alpha","bravo","hub"];
  const live=new Map<string,string>();
  const name="scope-"+randomUUID().slice(0,7);
  try {
    // Keep at most one waiting process on each machine while matching the local IDs.
    function next(m:string) {
      const prev=live.get(m);
      if(prev) hc(m,["kill",prev]);
      live.set(m,hc(m,["run","--bg","--name",name+"-"+m+"-"+randomUUID().slice(0,4),"--","sh","-c","echo "+name+"-"+m+"; read answer; echo \"$answer\" >> "+name]).address);
    }
    machines.forEach(next);
    for(let i=0;i<30 && new Set(live.values()).size>1;i++) {
      const [m]=Array.from(live).sort(([,a],[,b])=>a.length-b.length || a.localeCompare(b))[0];
      next(m);
    }
    expect(new Set(live.values()).size).toBe(1);
    const terminal=live.get("alpha")!;
    await open(page,"Programs","alpha");
    for(const m of machines) {
      if(m!=="alpha") await choose(page,"Target machine",m==="hub"?"hub (hub)":m);
      await field(page,"Search programs and labels").fill(name);
      await page.getByRole("button",{name:new RegExp("\\b"+terminal+"\\b")}).first().click();
      const dialog=page.getByRole("dialog",{name:new RegExp(m+"/"+terminal+"$")});
      await expect(dialog).toBeVisible();
      await button(page,"Read screen").click();
      await expect(dialog).toContainText(name+"-"+m);
      for(const other of machines.filter(n=>n!==m)) await expect(dialog).not.toContainText(name+"-"+other);
      await button(page,"Send text").click();
      await field(page,"Text").fill("for-"+m);
      await button(page,"Send with Enter").click();
      await expect.poll(()=>readFile(join(lab().root,m,name),"utf8").catch(()=>"")).toBe("for-"+m+"\n");
      await button(page,"Close dialog").click();
      await expect(dialog).toHaveCount(0);
    }
  } finally {
    for(const [m,t] of live) if(hc(m,["get",t]).state==="live") hc(m,["kill",t]);
  }
});

test("B03 · a manual same-name route stays untouched and invisible",async({page})=>{
  test.setTimeout(165000);
  const machines=()=>hc("hub",["machine","ls"]).machines;
  await peerLinks();
  const manual=machines().find((m:any)=>m.name==="bravo").target;
  await control("stop","hub");
  hc("hub",["machine","rm","alpha"]);
  hc("hub",["machine","rename","bravo","alpha"]);
  try {
    await control("start","hub");
    await reachable(page);
    await page.goto("/dashboard");
    await navigate(page,"Health");
    await expect(page.getByText(/registry collision: leaving user machine for alpha/).first()).toBeVisible({timeout:45000});
    await tab(page,"Programs").click();
    await expect(button(page,"Select charlie")).toBeVisible({timeout:45000});
    await expect(button(page,"Select alpha")).toHaveCount(0);
    expect(machines().find((m:any)=>m.name==="alpha").target).toBe(manual);
  } finally {
    await control("stop","hub");
    hc("hub",["machine","rm","alpha"]);
    await control("start","hub");
    await reachable(page);
    await peerLinks();
  }
});

test("B04 · health, ping, real OS and core facts",{tag:"@smoke"},async({page,context})=>{
  await page.goto("/dashboard");
  await navigate(page,"Health");
  for(const value of ["Leader","Shared secret","UDP address discovery","IPv4","IPv6"]) await expect(page.getByText(value,{exact:true}).first()).toBeVisible();
  await button(page,"Check now").click();
  await context.grantPermissions(["clipboard-read","clipboard-write"]);
  await button(page,"Copy ID").click();
  const hub=hc("alpha",["machine","ls"]).machines.find((m:any)=>m.name==="hub");
  await expect.poll(()=>page.evaluate(()=>navigator.clipboard.readText())).toBe(hub.target.split(" ").pop());
  await tab(page,"Machines").click();
  await tab(page,"Offline").click();
  await expect(page.getByRole("button",{name:/alpha, Online/})).toHaveCount(0);
  await tab(page,"All").click();
  await page.getByRole("button",{name:/alpha, Online/}).click();
  await button(page,"Ping").click();
  await expect(page.getByText(/Last ping: [\d.]+ ms/)).toBeVisible();
  await button(page,"Open machine").click();
  const actual=hc("hub",["machine","ls"]).machines.find((m:any)=>m.name==="alpha");
  for (const fact of ["Mesh online","Core connected",actual.id,actual.version,"Core uptime","Last heartbeat","Path"]) {
    await expect(page.getByText(fact,{exact:true}).first()).toBeVisible();
  }
  const persistence=hc("alpha",["server","status"]).keeps_running_after_logout;
  const label=persistence==null?"Unknown":persistence?"Keeps running":"May stop on account logout";
  await expect(page.getByText(label,{exact:true}).first()).toBeVisible();
  console.log("alpha core and dashboard logout indicator",label);
  await button(page,"Check usage").click();
  await expect(page.getByText("Processes by memory",{exact:true})).toBeVisible();
  await expect(page.getByText("CPU",{exact:true})).toBeVisible();
  await expect(page.getByText("Memory",{exact:true})).toBeVisible();
  await expect(page.getByText("Disks",{exact:true})).toBeVisible();
  await expect(page.getByText(/PID \d+/).first()).toBeVisible();
  await button(page,"Refresh usage").click();
  await expect(button(page,"Refresh usage")).toBeEnabled();
  await button(page,"Programs").click();
  await expect(button(page,"Run program")).toBeEnabled();
});

test("B04 · a slow bravo registration does not interrupt alpha",async({page})=>{
  test.skip(process.platform!=="linux","Stalls only the disposable bravo daemon.");
  await peerLinks();
  const r=recorder("alpha");
  await r.attach(page);
  await control("stall","on");
  try {
    const hub=await readFile(join(lab().root,"hub.pid"),"utf8");
    const adding=()=>execFileSync("ps",["--ppid",hub,"-o","pid=,args="],{encoding:"utf8"})
      .match(/(\d+)\s+\S+ machine add --name bravo /)?.[1];
    hc("hub",["machine","rm","bravo"]);
    await expect.poll(adding,{intervals:[100]}).toBeTruthy();
    const pid=adding();
    const began=Date.now();
    await expect.poll(()=>Date.now()-began,{intervals:[150]}).toBeGreaterThan(7800);
    expect(adding()).toBe(pid);
    await expect(button(page,"Enter")).toBeEnabled({timeout:1000});
    await r.input(page).focus();
    await page.keyboard.type("live");
    await expect.poll(r.bytes).toBe("live");
    console.log("alpha input during bravo registration ms",Date.now()-began);
  } finally {
    await control("stall","off");
    r.kill();
    await peerLinks();
  }
});

test("B04 · hc line failure keeps mesh online and programs stale, reconnect without replay",async({page,context})=>{
  test.skip(process.platform!=="linux","Isolates only the disposable peer's hc bridge via /proc.");
  test.setTimeout(145000);
  const name="stable-"+randomUUID().slice(0,6);
  const r=hc("bravo",["run","--bg","--name",name,"--","sh","-c","echo STABLE; read answer"]);
  const pid=hc("bravo",["get",r.address]).pid;
  let pasted=0,heartbeat=false;
  page.on("websocket",ws=>{
    ws.on("framesent",({payload})=>{
      const frame=json(payload);
      if(frame.batch && frame.data) pasted+=frame.data.length;
    });
    ws.on("framereceived",({payload})=>{if(pasted && json(payload).token) heartbeat=true;});
  });
  await open(page,"Programs","bravo");
  await field(page,"Search programs and labels").fill(name);
  await button(page,"Attach").click();
  await expect(button(page,"Enter")).toBeEnabled();
  try {
    await control("line","off");
    await expect(button(page,"Retry now")).toBeVisible({timeout:30000});
    await button(page,"Retry now").click();
    await expect(button(page,"Enter")).toHaveCount(0);
    await page.keyboard.press("Enter");
    await tab(page,"Programs").click();
    await expect(page.getByText("Stale",{exact:true}).first()).toBeVisible();
    await expect(page.getByText(name,{exact:true}).first()).toBeVisible();
    await expect(button(page,"Run program")).toBeDisabled();
    await tab(page,"Machines").click();
    await page.getByRole("button",{name:/bravo, Online/}).click();
    await button(page,"Open machine").click();
    await expect(page.getByText("Mesh online",{exact:true})).toBeVisible();
    await expect(page.getByText("Core connected",{exact:true})).toHaveCount(0);
  } finally {await control("line","on");}
  if(await button(page,"Reconnect machine").isVisible()) await button(page,"Reconnect machine").click();
  await expect(page.getByText("Core connected",{exact:true})).toBeVisible({timeout:90000});
  await page.getByRole("tab",{name:/Terminal/}).click();
  await expect(button(page,"Take control")).toBeVisible();
  await expect(page.getByRole("button",{name:/STABLE/})).toBeVisible();
  await expect(page.getByText("Machine disconnected",{exact:true})).toHaveCount(0);
  expect(hc("bravo",["get",r.address]).pid).toBe(pid);
  await button(page,"Take control").click();
  await expect(button(page,"Enter")).toBeEnabled();
  await context.grantPermissions(["clipboard-read","clipboard-write"],{origin:lab().url});
  await page.evaluate(()=>navigator.clipboard.writeText("x".repeat(60000)));
  await page.getByRole("textbox",{name:"Terminal bravo"}).focus();
  await control("viewer","stop");
  try {
    const proc="/proc/"+await readFile(join(lab().root,"viewer.pid"),"utf8");
    await expect.poll(()=>readFile(join(proc,"status"),"utf8")).toMatch(/^State:\s+T/m);
    await page.keyboard.press("Control+Shift+v");
    await expect.poll(()=>pasted).toBe(60000);
    await expect.poll(()=>heartbeat).toBe(true);
    await button(page,"Detach").click();
    await expect.poll(()=>existsSync(proc)).toBe(false);
    expect(hc("bravo",["get",r.address])).toMatchObject({state:"live",pid});
  } finally {await control("viewer","resume");}
  hc("bravo",["kill",r.address]);
});
