import {expect,test} from "./fixtures";
import {button,choose,configure,control,digest,lab,navigate,open,peerLinks,selectFile,shot,signIn} from "./helpers";
import {json,proxy} from "./proxy";
import {execFileSync} from "node:child_process";
import {randomBytes,randomUUID} from "node:crypto";
import {dirname,join} from "node:path";
import {chmodSync,existsSync,writeFileSync} from "node:fs";
import {open as create,readFile,readdir,rename,rm,stat,writeFile} from "node:fs/promises";
import type {Page} from "@playwright/test";

const MiB=1024*1024;
const row=(page:Page,name:string)=>page.getByRole("group",{name:"Transfer "+name,exact:true});
const action=(page:Page,name:string,label:string)=>row(page,name).getByRole("button",{name:label,exact:true});
async function source(size=2*MiB+1,machine="") {
  const name="range-"+randomUUID().slice(0,8)+".bin";
  const file=join(lab().root,machine,name);
  const f=await create(file,"wx");
  try {
    await f.truncate(size);
    for(let i=0;i<size;i+=MiB) await f.write(randomBytes(Math.min(256,size-i)),0,Math.min(256,size-i),i);
  } finally {await f.close();}
  return {file,name,dest:join(lab().root,machine?"bravo":"alpha",name)};
}
async function start(page:Page,file:string) {
  await selectFile(page,file);
  await button(page,"Start upload").click();
}
async function resume(page:Page,name:string,file:string) {
  const [chooser]=await Promise.all([page.waitForEvent("filechooser"),action(page,name,"Reselect and resume").click()]);
  await chooser.setFiles(file);
}
async function manifest(name:string) {
  const dir=join(lab().root,"hub/state/herdrd/sessions");
  for(const item of await readdir(dir,{recursive:true})) {
    if(item.endsWith(".json") && item.includes("transfers")) {
      const job=JSON.parse(await readFile(join(dir,item),"utf8"));
      if(job.name===name) return {...job,dir:dirname(join(dir,item))};
    }
  }
}

test("B12 · lose peer create and publish replies, preserve a later edit on cancel",async({page})=>{
  test.skip(process.platform!=="linux","Controls only the disposable hc bridges via /proc.");
  const {file,name}=await source(17);
  const peer=join(lab().root,"bravo");
  const dest=join(peer,name);
  const route=await proxy(page);
  let release: (()=>void)|undefined;
  route.fromBrowser=(link,data)=>{
    if(link.kind==="transfer" && json(data).event==="verify") {
      release=()=>link.hub.send(data);
      return false;
    }
    return true;
  };
  await open(page,"Files","bravo");
  try {
    await selectFile(page,file);
    await control("bridge","bravo","hold");
    await button(page,"Start upload").click();
    await expect.poll(async()=>typeof (await manifest(name))?.stage).toBe("string");
    const job=await manifest(name);
    const stage=join(peer,".herdrd-"+job.id+".part");
    await control("bridge","hub","hold");
    await control("bridge","bravo","release");
    await expect.poll(()=>readFile(stage,"utf8").catch(()=>"")).toBe(job.stage);
    await control("bridge","hub","drop");
    await expect(button(page,"Check outcomes (1)")).toBeVisible();
    expect((await manifest(name)).stage).toBe(job.stage);
    await expect(row(page,name)).toContainText("Paused");
    await open(page,"Files","bravo");
    await resume(page,name,file);
    await expect.poll(()=>!!release).toBe(true);
    await control("bridge","bravo","hold");
    release!();
    await expect.poll(async()=>(await manifest(name)).phase).toBe("publishing");
    await control("bridge","hub","hold");
    await control("bridge","bravo","release");
    await expect.poll(()=>existsSync(dest)).toBe(true);
    expect(await digest(dest)).toBe(await digest(file));
    await control("bridge","hub","drop");
    await expect.poll(async()=>(await manifest(name)).error).toContain("Outcome unknown");
    expect((await manifest(name)).phase).toBe("publishing");
    await writeFile(dest,"edited after publication");
    await action(page,name,"Cancel transfer").click();
    await expect(row(page,name)).toHaveCount(0);
    expect(await manifest(name)).toBeUndefined();
    expect(await readFile(dest,"utf8")).toBe("edited after publication");
    expect(existsSync(stage)).toBe(false);
  } finally {
    await control("bridge","hub","release");
    await control("bridge","bravo","release");
    await peerLinks();
  }
});

test("B12 · repeated final range and lost publish acknowledgement do not append or overwrite twice",async({page})=>{
  test.setTimeout(150000);
  const {file,name,dest}=await source(MiB+17);
  const route=await proxy(page);
  let header="",doubled=0,dropped=0,commits=0;
  route.fromBrowser=(link,data)=>{
    const v=json(data);
    if(v.action==="transfer.begin") commits++;
    if(link.kind==="transfer" && v.event==="upload" && v.offset===MiB) header=String(data);
    if(header && Buffer.isBuffer(data) && !doubled) {
      link.hub.send(data);
      link.hub.send(header);
      doubled++;
    }
    return true;
  };
  route.fromHub=(link,data)=>{
    if(json(data).event==="done" && existsSync(dest)) {
      dropped++;
      route.cut(link);return false;
    }
    return true;
  };
  await open(page,"Files");
  await start(page,file);
  await expect.poll(()=>dropped).toBe(1);
  await expect(row(page,name)).toContainText("Complete");
  expect([commits,doubled]).toEqual([1,1]);
  expect((await stat(dest)).size).toBe(MiB+17);
  expect(await digest(dest)).toBe(await digest(file));
  const job=await manifest(name);
  expect(job.verified).toBe(MiB+17);
  await page.goto("about:blank");
  const broken=join(job.dir,randomBytes(16).toString("hex")+".json");
  await writeFile(broken,"{");
  await configure(page,"shared");
  await open(page,"Files");
  await button(page,"Show transfers").click();
  await expect(row(page,name)).toContainText("Complete");
  await expect(page.getByText("This transfer record could not be read.")).toBeVisible();
  expect(await readFile(broken,"utf8")).toBe("{");
  await rm(broken);
  expect(await digest(dest)).toBe(await digest(file));
  expect(commits).toBe(1);
  await action(page,name,"Dismiss").click();
  await expect(row(page,name)).toHaveCount(0);
});

test("B12 · corrupt wire range, reject changed source and substituted staging",async({page})=>{
  const {file,name,dest}=await source();
  const route=await proxy(page);
  let sent=0,fault=0,cancel="",rejection="";
  route.fromBrowser=(link,data)=>{
    const request=json(data);
    if(request.action==="transfer.cancel") cancel=request.id;
    if(link.kind==="transfer" && Buffer.isBuffer(data) && ++sent===2) {
      data[0]^=1;fault++;
    }
    return true;
  };
  route.fromHub=(_,data)=>{
    const reply=json(data);
    if(cancel && reply.id===cancel) rejection=reply.error;
    return true;
  };
  await open(page,"Files");
  await start(page,file);
  await expect(row(page,name)).toContainText("digest mismatch");
  await shot(page,"transfer-error");
  expect(fault).toBe(1);
  const checkpoint=await manifest(name);
  expect(checkpoint.offset).toBe(MiB);
  const stage=join(lab().root,"alpha",".herdrd-"+checkpoint.id+".part");
  const staged=await stat(stage);
  expect(staged.size).toBe(MiB);
  if(process.platform==="win32") {
    const protectedAcl=execFileSync("powershell.exe",["-NoProfile","-Command",
      "(Get-Acl -LiteralPath $env:STAGE).AreAccessRulesProtected"],{encoding:"utf8",env:{...process.env,STAGE:stage}});
    expect(protectedAcl.trim()).toBe("True");
  } else expect(staged.mode&0o777).toBe(0o600);
  await open(page,"Files");
  const changed=file+"-changed";
  await writeFile(changed,randomBytes(67));
  await resume(page,name,changed);
  await expect(page.getByText(/original file, unchanged/).first()).toBeVisible();
  await rename(stage,stage+".held");
  await writeFile(stage,"unrelated");
  await resume(page,name,file);
  await expect(row(page,name)).toContainText(/Staging file changed/);
  await action(page,name,"Cancel transfer").click();
  await expect.poll(()=>rejection).toContain("Staging file changed");
  await expect(page.getByText(/Staging file changed/).first()).toBeVisible();
  expect(await readFile(stage,"utf8")).toBe("unrelated");
  expect(existsSync(dest)).toBe(false);
  await rm(stage);
  await rename(stage+".held",stage);
  await action(page,name,"Cancel transfer").click();
  await expect(row(page,name)).toHaveCount(0);
  expect(existsSync(stage)).toBe(false);
});

test("B12 · name creation races cancel, keep both and explicit replacement",async({page})=>{
  const route=await proxy(page);
  await open(page,"Files");
  for(const policy of ["Cancel transfer","Keep both","Replace existing file"]) {
    const {file,dest,name}=await source(16000);
    let writer=0;
    route.fromHub=(link,data)=>{
      if(link.kind==="transfer" && json(data).event==="verify" && !writer) {
        writeFileSync(dest,"competitor",{flag:"wx",mode:0o640});writer++;
      }
      return true;
    };
    await selectFile(page,file);
    await choose(page,"Name conflict",policy);
    const replace=policy.startsWith("Replace");
    await button(page,replace?"Upload and replace":"Start upload").click();
    await expect(row(page,name)).toContainText(replace?"Complete":"Conflict");
    expect(writer).toBe(1);
    if(replace) {
      expect(await digest(dest)).toBe(await digest(file));
      if(process.platform!=="win32") expect((await stat(dest)).mode&0o777).toBe(0o640);
    } else {
      expect(await readFile(dest,"utf8")).toBe("competitor");
      await action(page,name,"Cancel transfer").click();
      await expect(row(page,name)).toHaveCount(0);
      expect(await readFile(dest,"utf8")).toBe("competitor");
    }
  }
  const {file,dest,name}=await source(1100);
  await writeFile(dest,"original");
  await selectFile(page,file);
  await choose(page,"Name conflict","Keep both");
  await button(page,"Start upload").click();
  await expect(row(page,name)).toContainText("Complete");
  expect(await digest(dest.replace(".bin"," (1).bin"))).toBe(await digest(file));
  expect(await readFile(dest,"utf8")).toBe("original");
  if(process.platform!=="win32") {
    const denied=await source(16000);
    const folder=join(lab().root,"alpha");
    const mode=(await stat(folder)).mode&0o777;
    let blocked=false;
    route.fromHub=(link,data)=>{
      if(link.kind==="transfer" && json(data).event==="verify" && !blocked) {
        chmodSync(folder,0o500);
        blocked=true;
      }
      return true;
    };
    try {
      await selectFile(page,denied.file);
      await choose(page,"Name conflict","Cancel transfer");
      await button(page,"Start upload").click();
      await expect(row(page,denied.name)).toContainText("Failed");
      await expect(row(page,denied.name)).toContainText(/permission denied/i);
      expect(blocked).toBe(true);
      expect(existsSync(denied.dest)).toBe(false);
    } finally {chmodSync(folder,mode);}
    await action(page,denied.name,"Cancel transfer").click();
    await expect(row(page,denied.name)).toHaveCount(0);
  }
});

test("B12 · browser disk full, loss, reopen and resume browser storage",async({page,context})=>{
  const {file,name}=await source(3*MiB+3,"alpha");
  const route=await proxy(page);
  const dev=await context.newCDPSession(page);
  await open(page,"Files");
  const origin=lab().url;
  await dev.send("Storage.overrideQuotaForOrigin",{origin,quotaSize:MiB});
  await button(page,"Download "+name).click();
  await expect(page.getByText(/Not enough browser storage|No space available/)).toBeVisible();
  // Chromium may round the storage estimate; the first disk write is authoritative.
  const failed=await manifest(name);
  if(failed) {
    expect(failed.offset).toBe(0);
    await action(page,name,"Cancel transfer").click();
    await expect(row(page,name)).toHaveCount(0);
  }
  await dev.send("Storage.overrideQuotaForOrigin",{origin});
  await dev.detach();
  let lost=0,offset=0;
  route.fromHub=(link,data)=>{
    const msg=json(data);
    if(msg.event==="progress" && !lost) {lost++;route.cut(link);return false;}
    if(msg.event==="resume") offset+=msg.length;
    return true;
  };
  await button(page,"Download "+name).click();
  await expect.poll(()=>lost).toBe(1);
  await expect(action(page,name,"Resume")).toBeEnabled();
  await open(page,"Files");
  const download=page.waitForEvent("download",{timeout:25000});
  await action(page,name,"Resume").click();
  const result=await download;
  expect(offset).toBe(MiB);
  expect(await digest(await result.path())).toBe(await digest(file));
  await result.delete();
  const again=page.waitForEvent("download");
  await action(page,name,"Save download").click();
  const staged=await again;
  expect(await digest(await staged.path())).toBe(await digest(file));
  await staged.delete();
  await action(page,name,"Dismiss").click();
  await expect(row(page,name)).toHaveCount(0);
});

test("B12 · verification longer than 60 seconds restarts at first unverified offset",async({page})=>{
  test.setTimeout(140000);
  const {file,dest,name}=await source(4*MiB+1);
  const route=await proxy(page);
  const offsets:number[]=[];
  const waits=new Set<ReturnType<typeof setTimeout>>();
  let begin=0,loss=0;
  route.fromHub=(link,data)=>{
    const v=json(data);
    if(v.event!=="verify")return true;
    if(!begin) begin=Date.now();
    offsets.push(v.offset);
    if(v.offset===2*MiB && !loss) {
      loss=Date.now();
      route.cut(link);
      return false;
    }
    if(v.offset<2*MiB) {
      const timer=setTimeout(()=>{waits.delete(timer);link.browser.send(data);},30500);
      waits.add(timer);return false;
    }
    return true;
  };
  try {
    await open(page,"Files");
    await start(page,file);
    await expect.poll(()=>loss,{timeout:95000}).toBeGreaterThan(0);
    expect(loss-begin).toBeGreaterThan(60000);
    await expect(action(page,name,"Resume")).toBeEnabled();
    expect((await manifest(name)).verified).toBe(2*MiB);
    expect(existsSync(dest)).toBe(false);
    await action(page,name,"Resume").click();
    await expect(row(page,name)).toContainText("Complete");
    expect(offsets).toEqual([0,MiB,2*MiB,2*MiB,3*MiB,4*MiB]);
    expect(await digest(dest)).toBe(await digest(file));
    console.log("alpha verification interruption ms / resume offset",loss-begin,offsets[3]);
  } finally {for(const timer of waits) clearTimeout(timer);}
});

async function copy(page:Page,name:string) {
  await peerLinks();
  await button(page,"Copy "+name+" to machine").click();
  await page.getByRole("combobox",{name:"Destination machine"}).click();
  await page.getByRole("option",{name:"bravo",exact:true}).click({timeout:20000});
  await button(page,"Copy to bravo").click();
  await expect.poll(async()=> (await manifest(name))?.offset || 0,{intervals:[100,200]}).toBeGreaterThan(0);
}

for(const auth of [false,true]) test("B12 · same-hub copy restart, owner isolation, auth "+auth,async({page})=>{
  test.setTimeout(180000);
  const {name,file,dest}=await source(12*MiB+1,"alpha");
  async function enter() {
    if(auth) {
      await page.goto("/dashboard");
      await signIn(page);
      await navigate(page,"Files");
      await button(page,"Select alpha").click({timeout:45000});
    } else await open(page,"Files");
  }
  try {
    if(auth) await configure(page,"auth");
    await enter();
    await copy(page,name);
    await control("stop","hub");
    expect(existsSync(dest)).toBe(false);
    const job=await manifest(name);
    expect(job.offset).toBeGreaterThanOrEqual(MiB);
    await page.goto("about:blank");
    if(auth) {
      await configure(page,"other");
      await page.goto("/dashboard");
      await signIn(page,"other");
      await peerLinks();
      await navigate(page,"Files");
      await button(page,"Select alpha").click({timeout:45000});
      await expect(button(page,"Upload")).toBeEnabled();
      await expect(row(page,name)).toHaveCount(0);
      await button(page,"Sign out").click();
    }
    await configure(page,auth?"auth":"shared");
    await enter();
    await expect(action(page,name,"Resume")).toBeEnabled({timeout:35000});
    expect((await manifest(name)).offset).toBe(job.offset);
    await action(page,name,"Resume").click();
    await page.goto("about:blank");
    await expect.poll(()=>existsSync(dest),{timeout:65000}).toBe(true);
    expect(await digest(dest)).toEqual(await digest(file));
    console.log("alpha to bravo verified from",job.offset,"bytes; auth",auth);
  } finally {
    await page.goto("about:blank");
    await configure(page,"shared");
    await rm(file,{force:true});
    await rm(dest,{force:true});
  }
});

const clock=!!process.env.HERDRD_TEST_CLOCK;
const sessionEnd=clock?"session expiry":"sign out in another tab";
test("B12 · "+sessionEnd+" pauses a copy, sign in and explicitly resume",async({page})=>{
  test.setTimeout(155000);
  const {name,file,dest}=await source(15*MiB+1,"alpha");
  async function enter() {
    await signIn(page);
    await navigate(page,"Files");
    await button(page,"Select alpha").click({timeout:45000});
  }
  try {
    await configure(page,clock?"expiry":"auth");
    await page.goto("/dashboard");
    await enter();
    const other=clock?undefined:await page.context().newPage();
    if(other) {
      await other.goto("/dashboard");
      await expect(button(other,"Sign out")).toBeVisible();
    }
    await copy(page,name);
    if(other) await button(other,"Sign out").click();
    else await control("clock","+9h");
    await expect(button(page,"Sign in")).toBeVisible({timeout:20000});
    const job=await manifest(name);
    expect(job.phase).toBe("paused");
    expect(existsSync(dest)).toBe(false);
    if(other) await other.close();
    else await control("clock","+0");
    await enter();
    await expect(action(page,name,"Resume")).toBeEnabled({timeout:35000});
    expect((await manifest(name)).offset).toBe(job.offset);
    await action(page,name,"Resume").click();
    await expect(row(page,name)).toContainText("Complete",{timeout:60000});
    expect(await digest(dest)).toEqual(await digest(file));
    console.log("alpha to bravo resumed after",sessionEnd,"at",job.offset);
  } finally {
    await page.goto("about:blank");
    await configure(page,"shared");
    await rm(file,{force:true});
    await rm(dest,{force:true});
  }
});

test("B12 · reject a changed machine source and release only owned staging",async({page})=>{
  const {name,file,dest}=await source(12*MiB+33,"alpha");
  let listings=0;
  page.on("websocket",socket=>socket.on("framesent",({payload})=>{
    if(json(payload).action==="browse") listings++;
  }));
  await open(page,"Files");
  await copy(page,name);
  await action(page,name,"Pause").click();
  console.log("Source folder reads on reconnect",listings);
  expect(listings).toBeLessThanOrEqual(2);
  await expect(action(page,name,"Resume")).toBeEnabled();
  const checkpoint=await manifest(name);
  const stage=join(lab().root,"bravo",".herdrd-"+checkpoint.id+".part");
  expect(existsSync(stage)).toBe(true);
  await writeFile(file,"changed");
  await action(page,name,"Resume").click();
  await expect(row(page,name)).toContainText("Source changed");
  await action(page,name,"Cancel transfer").click();
  await expect(row(page,name)).toHaveCount(0);
  expect(existsSync(stage)).toBe(false);
  expect(existsSync(dest)).toBe(false);
  expect(await readFile(file,"utf8")).toBe("changed");
});
