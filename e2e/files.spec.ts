import { test, expect } from "./fixtures";
import { open as create, rm, stat, writeFile, readFile, symlink, chmod, mkdir } from "node:fs/promises";
import { randomBytes, randomUUID } from "node:crypto";
import { join } from "node:path";
import { readFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { button, choose, digest, field, hc, lab, open, recorder, selectFile, shot, tab } from "./helpers";
import { json, proxy } from "./proxy";
import type { Page } from "@playwright/test";

const MiB = 1024 ** 2;
// This Playwright worker owns one browser. Count anonymous memory, not disk cache.
function anon(pid: number): number {
  try {
    const status = readFileSync("/proc/"+pid+"/status","utf8");
    const kib = Number(status.match(/RssAnon:\s+(\d+)/)?.[1] || 0);
    const children = readFileSync("/proc/"+pid+"/task/"+pid+"/children","utf8");
    return kib + children.trim().split(" ").filter(Boolean).reduce((n,k) => n+anon(Number(k)),0);
  } catch { return 0; }
}
async function stalledViewer(page:Page) {
  const observer=await page.context().newPage();
  const other=await page.context().newPage();
  const flood=recorder("bravo"), live=recorder("charlie");
  const route=await proxy(observer);
  await flood.attach(observer,true);
  await live.attach(other);
  const viewer=[...route.links].find(l=>l.kind==="viewer")!;
  let bytes=0, dropped=0, slow=false;
  route.fromBrowser=(link,data)=>{
    if(link===viewer && json(data).ack>0) { dropped++;return false; }
    return true;
  };
  route.fromHub=(link,data)=>{
    if(link===viewer && Buffer.isBuffer(data)) bytes+=data.length;
    if(link===viewer && json(data).error?.includes("stopped responding")) slow=true;
    return true;
  };
  return async()=>{
    hc(flood.machine,["keys",flood.terminal,"q"]);
    await expect.poll(flood.bytes).toBe("q");
    await expect.poll(()=>dropped).toBeGreaterThan(0);
    await live.input(other).focus();
    const start=Date.now();
    await other.keyboard.type("during");
    await expect.poll(live.bytes,{timeout:3000}).toBe("during");
    const delay=Date.now()-start;
    await expect.poll(()=>slow,{timeout:25000}).toBe(true);
    expect(bytes).toBeLessThanOrEqual(256*1024+16384);
    console.log("bravo stalled bytes / ACKs withheld / charlie input ms",bytes,dropped,delay);
    await observer.close();
    await other.close();
    flood.kill();live.kill();
  };
}

for (const size of [0,1,MiB-1,MiB,MiB+1,8*MiB-1,8*MiB,8*MiB+1,100_000_000]) {
  test("B11 · binary upload and download · " + size, async ({page,browserName}) => {
    const big = size >= 100_000_000;
    test.setTimeout(big ? 8*60000 : 120000);
    const {root} = lab();
    const name = browserName+"-"+randomUUID().slice(0,8)+".bin";
    const file = join(root,name);
    const remote = join(root, "alpha",name);
    const handle = await create(file,"wx");
    try {
      await handle.truncate(size);
      for (let pos = 0; pos < size; pos += MiB) {
        const len = Math.min(1024, size-pos);
        await handle.write(randomBytes(len),0,len,pos);
      }
      if (size) await handle.write(randomBytes(1),0,1,size-1);
    } finally { await handle.close(); }
    const expected = await digest(file);
    const pageErrors: string[] = [];
    page.on("pageerror", e=>pageErrors.push(e.message));
    let peak = 0, baseline = 0;
    let timer: ReturnType<typeof setInterval> | undefined;
    try {
      await open(page,"Files");
      const stress=big && process.platform==="linux" ? await stalledViewer(page) : undefined;
      if (big) console.log("Storage bytes",browserName,await page.evaluate(async () => (await navigator.storage.estimate()).quota));
      if (big && process.platform === "linux") {
        baseline = anon(process.pid);
        timer = setInterval(()=>{peak = Math.max(peak,anon(process.pid));},1000);
      }
      await selectFile(page,file);
      await button(page,"Start upload").click();
      const row=page.getByRole("group",{name:"Transfer "+name,exact:true});
      if(stress) {
        await expect(row.getByRole("button",{name:"Pause"})).toBeVisible();
        await stress();
      }
      const final = row.getByText("Complete",{exact:true}).or(row.getByRole("alert")).first();
      await final.waitFor({timeout:big ? 3*60000 : 60000});
      await expect(final).toHaveText("Complete");
      expect((await stat(remote)).size).toBe(size);
      expect(await digest(remote)).toBe(expected);
      console.log("Verified upload", browserName,size);
      const downloaded = page.waitForEvent("download",{timeout:big ? 3*60000 : 60000});
      await button(page,"Download "+name).click();
      const download = await downloaded;
      expect(download.suggestedFilename()).toBe(name);
      const result = await download.path();
      expect((await stat(result)).size).toBe(size);
      expect(await digest(result)).toBe(expected);
      await download.delete();
      expect(pageErrors).toEqual([]);
      console.log("Verified download", browserName,size);
      if (timer) {
        console.log("Browser group anonymous memory (baseline,peak) KiB",baseline,peak);
        expect(peak).toBeGreaterThan(0);
        expect(peak-baseline).toBeLessThan(192*1024);
      }
    } finally {
      clearInterval(timer);
      await rm(file,{force:true});
      await rm(remote,{force:true});
    }
  });
}

const unique = () => randomUUID().slice(0,8);
function transfer(page:Page,name:string) {
  return page.getByRole("group",{name:"Transfer "+name,exact:true});
}
async function close(page:Page) {
  await button(page,"Close dialog").click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
}
async function edit(page:Page,name:string,data:string) {
  await button(page,"Preview "+name).click();
  await button(page,"Edit file").click();
  const editor=field(page,"File contents");
  await editor.focus();
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.insertText(data);
}

test("B10 · manage a mixed file selection, ZIP and copy its tree", {tag:"@smoke"},async({page})=>{
  const root=lab().root;
  const folder="release-"+unique();
  const here=join(root,"alpha",folder);
  const there=join(root,"bravo",folder);
  const payload=randomBytes(MiB+13);
  await mkdir(join(here,"build","empty"),{recursive:true});
  await writeFile(join(here,"build","app.bin"),payload);
  await writeFile(join(here,"notes.txt"),"ready");
  await writeFile(join(here,"keep.txt"),"untouched");
  await open(page,"Files");
  await button(page,folder).click();
  const select=(name:string)=>page.getByRole("checkbox",{name:"Select "+name,exact:true});
  const dialog=page.getByRole("dialog");
  const apply=()=>dialog.getByRole("button",{name:"Rename",exact:true}).click();
  await select("notes.txt").click();
  await button(page,"Rename").click();
  await field(page,"New name").fill("keep.txt");
  await apply();
  await expect(dialog.getByRole("alert")).toBeVisible();
  expect(await readFile(join(here,"keep.txt"),"utf8")).toBe("untouched");
  await field(page,"New name").fill("release.txt");
  await apply();
  await expect(dialog).toHaveCount(0);
  await expect(select("release.txt")).toBeVisible();
  await select("build").click();
  await button(page,"Rename").click();
  await field(page,"New name").fill("bundle");
  await apply();
  await expect(dialog).toHaveCount(0);
  const mark=async()=>{
    await select("bundle").click();
    await select("release.txt").click();
    await expect(page.getByText("2 selected",{exact:true})).toBeVisible();
  };
  await mark();
  await shot(page,"files-selected");
  await button(page,"Delete").click();
  await expect(dialog).toContainText("bundle");
  await expect(dialog).toContainText("release.txt");
  await shot(page,"files-delete");
  await close(page);
  const received=page.waitForEvent("download");
  await button(page,"Download ZIP").click();
  const zip=await received;
  expect(zip.suggestedFilename()).toBe("selection.zip");
  const unpacked=join(root,folder);
  execFileSync(process.platform==="win32"?"python":"python3",["-m","zipfile","-e",(await zip.path())!,unpacked]);
  async function checkTree(dir:string) {
    expect(await readFile(join(dir,"release.txt"),"utf8")).toBe("ready");
    expect((await readFile(join(dir,"bundle","app.bin"))).equals(payload)).toBe(true);
    expect((await stat(join(dir,"bundle","empty"))).isDirectory()).toBe(true);
    await expect(stat(join(dir,"keep.txt"))).rejects.toMatchObject({code:"ENOENT"});
  }
  await checkTree(unpacked);
  await mark();
  await button(page,"Copy to").click();
  await choose(page,"Destination machine","bravo");
  await field(page,"Destination folder").fill(folder);
  await button(page,"Copy to bravo").click();
  for(const file of ["release.txt","app.bin"])
    await expect(transfer(page,file).getByText("Complete",{exact:true})).toBeVisible();
  await checkTree(there);
  await mark();
  await button(page,"Delete").click();
  await button(page,"Delete permanently").click();
  await expect(select("bundle")).toHaveCount(0);
  await expect(select("release.txt")).toHaveCount(0);
  for(const file of ["notes.txt","build","release.txt","bundle"])
    await expect(stat(join(here,file))).rejects.toMatchObject({code:"ENOENT"});
  expect(await readFile(join(here,"keep.txt"),"utf8")).toBe("untouched");
});

test("B10 · narrow filtered selection exceeds four slots and rejects a stale delete",async({page})=>{
  const folder="exports-"+unique();
  const home=join(lab().root,"alpha",folder);
  const peer=join(lab().root,"bravo",folder);
  await mkdir(home);
  const files=Array.from({length:5},(_,i)=>folder+"-"+i+".csv");
  for(const file of [...files,"draft.txt"]) await writeFile(join(home,file),file);
  await open(page,"Files");
  await button(page,folder).click();
  const filter=field(page,"Filter files");
  await filter.fill("csv");
  const toggle=page.getByRole("checkbox",{name:"Select all on this page"});
  await toggle.click();
  await expect(page.getByText("5 selected",{exact:true})).toBeVisible();
  for(const width of [1366,820,390,320]) {
    await page.setViewportSize({width,height:width===820?1024:844});
    for(const label of ["Copy to","Download ZIP","Delete","Clear"]) await expect(button(page,label)).toBeInViewport({ratio:1});
    await shot(page,"files-selected-"+width);
  }
  await button(page,"Copy to").click();
  await choose(page,"Destination machine","bravo");
  await field(page,"Destination folder").fill(folder);
  await expect(button(page,"Copy to bravo")).toBeEnabled();
  await shot(page,"files-copy-320");
  await button(page,"Copy to bravo").click();
  for(const file of files) await expect.poll(()=>readFile(join(peer,file),"utf8").catch(()=>"")).toBe(file);
  await expect(stat(join(peer,"draft.txt"))).rejects.toMatchObject({code:"ENOENT"});
  await filter.fill("draft");
  await page.getByRole("checkbox",{name:"Select draft.txt"}).click();
  await button(page,"Delete").click();
  await expect(button(page,"Delete permanently")).toBeInViewport({ratio:1});
  await shot(page,"files-delete-320");
  await writeFile(join(home,"draft.txt"),"new content");
  await button(page,"Delete permanently").click();
  await expect(page.getByText(/Entry changed/)).toBeVisible();
  expect(await readFile(join(home,"draft.txt"),"utf8")).toBe("new content");
});

test("B10 · inert previews, conditional changes, conflicts, empty files, links and paths",async({page,context})=>{
  const folder=join(lab().root,"alpha");
  const prefix=unique();
  const name=prefix+".md";
  const path=join(folder,name);
  const contents="# Example\n<img src=x onerror=alert(1)>";
  await writeFile(path,contents);
  await writeFile(join(folder,prefix+".json"),'{"nested": false}');
  await writeFile(join(folder,prefix+".log"),"a".repeat(490).concat("\n").repeat(570)+"final");
  await writeFile(join(folder,prefix+".txt"),"");
  await writeFile(join(folder,prefix+".png"),Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+nmfoAAAAASUVORK5CYII=","base64"));
  if(process.platform!=="win32") {
    await symlink(path,join(folder,prefix+"-link"));
    await writeFile(join(folder,prefix+"-locked"),"locked",{mode:0});
  }
  let executed=false;
  page.on("dialog",d=>{executed=true;void d.dismiss();});
  await open(page,"Files");
  await expect(button(page,"Upload")).toBeEnabled();
  const sub=join(folder,prefix);
  await mkdir(join(sub,"project"),{recursive:true});
  await button(page,"Refresh").click();
  await button(page,prefix).click();
  await button(page,"project").click();
  await expect(page.getByText(/Empty folder/)).toBeVisible();
  for(let n=100;n<=350;n++) await writeFile(join(sub,"project",n+".log"),"");
  await button(page,"Refresh").click();
  await button(page,"Next").click();
  await expect(button(page,"Preview 350.log")).toBeVisible();
  await button(page,"Previous").click();
  await expect(button(page,"Preview 100.log")).toBeVisible();
  await page.getByRole("button",{name:new RegExp("Open .*"+prefix+"$")}).click();
  await expect(button(page,"project")).toBeVisible();
  await button(page,"New file").click();
  await field(page,"New file path").fill(join(sub,"notes.txt"));
  await field(page,"File contents").focus();
  await page.keyboard.insertText("release notes");
  await button(page,"Create file").click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await button(page,"Preview notes.txt").click();
  await expect(page.getByRole("dialog")).toContainText("release notes");
  await context.grantPermissions(["clipboard-read","clipboard-write"]);
  await button(page,"Copy path").click();
  await expect.poll(()=>page.evaluate(()=>navigator.clipboard.readText())).toContain(join(sub,"notes.txt"));
  const download=page.waitForEvent("download");
  await button(page,"Download").click();
  const notes=await download;
  expect(await readFile(await notes.path(),"utf8")).toBe("release notes");
  await notes.delete();
  await button(page,"Hide transfers").click();
  await expect(button(page,"Show transfers")).toBeVisible();
  await button(page,"Home").click();
  await field(page,"Filter files").fill(prefix);
  await button(page,"Preview "+name).click();
  await expect(page.getByRole("dialog")).toContainText("<img src=x");
  expect(executed).toBe(false);
  await close(page);
  await edit(page,name,"New value");
  await button(page,"Save changes").click();
  await expect(page.getByText("Saved on alpha.",{exact:true})).toBeVisible();
  expect(await readFile(path,"utf8")).toBe("New value");
  await close(page);
  await edit(page,name,"Proposed");
  await writeFile(path,"New value / New value");
  await button(page,"Save changes").click();
  await expect(page.getByText(/File changed · current/)).toBeVisible();
  await expect(page.getByRole("dialog")).toContainText("Proposed");
  await shot(page,"edit-conflict");
  expect(await readFile(path,"utf8")).toBe("New value / New value");
  await button(page,"Save as").click();
  await button(page,"Create file").click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect.poll(()=>readFile(path+".copy","utf8").catch(()=>"")).toBe("Proposed");
  await edit(page,name,"Discard this");
  await writeFile(path,"Current version");
  await button(page,"Save changes").click();
  await button(page,"Reload and discard draft").click();
  await expect(page.getByRole("dialog")).toContainText("Current version");
  await expect(field(page,"File contents")).toHaveCount(0);
  await close(page);
  await edit(page,prefix+".txt","not empty");
  await expect(button(page,"Save changes")).toBeDisabled();
  await button(page,"Replace entire file").click();
  await button(page,"Confirm replacement").click();
  await expect.poll(()=>readFile(join(folder,prefix+".txt"),"utf8")).toBe("not empty");
  await close(page);
  await button(page,"Preview "+prefix+".log").click();
  await button(page,"Next lines").click();
  await expect(page.getByRole("dialog")).toContainText("121–240");
  await button(page,"Previous lines").click();
  await expect(page.getByRole("dialog")).toContainText("1–120");
  await close(page);
  await button(page,"Preview "+prefix+".json").click();
  await expect(page.getByRole("dialog")).toContainText("nested");
  await close(page);
  await button(page,"Preview "+prefix+".png").click();
  await expect(page.getByRole("img",{name:"Preview "+prefix+".png"})).toBeVisible();
  await close(page);
  if(process.platform!=="win32") {
    await expect(button(page,"Preview "+prefix+"-link")).toBeDisabled();
    await button(page,"Preview "+prefix+"-locked").click();
    await expect(page.getByRole("dialog").getByRole("alert")).toBeVisible();
    await chmod(join(folder,prefix+"-locked"),0o600);
    await close(page);
  }
  await button(page,"Go to path").click();
  await field(page,"Folder path").fill(join(folder,"absent-"+prefix));
  await button(page,"Open folder").click();
  await expect(page.getByRole("alert").filter({hasText:/not find|no such file|cannot find/i})).toBeVisible();
});

test("B11 · drop, copy through hub, executable mode and temporary attachment",async({page,context})=>{
  const name="sample-"+unique();
  const bytes="#!/bin/sh\necho copied\n";
  const {root}=lab();
  const alpha=join(root,"alpha",name);
  const bravo=join(root,"bravo",name);
  await open(page,"Files");
  await expect(button(page,"Upload")).toBeEnabled();
  const drag=async()=>page.evaluate(({name,bytes})=>{
    const dataTransfer=new DataTransfer();
    dataTransfer.items.add(new File([bytes],name));
    window.dispatchEvent(new DragEvent("drop",{dataTransfer,cancelable:true}));
  },{name,bytes});
  await drag();
  await button(page,"Start upload").click();
  const row=transfer(page,name);
  await expect(row.getByText("Complete",{exact:true})).toBeVisible();
  expect(await readFile(alpha,"utf8")).toBe(bytes);
  await chmod(alpha,0o755);
  await button(page,"Refresh").click();
  await expect(button(page,"Refresh")).toBeEnabled();
  await button(page,"Copy "+name+" to machine").click();
  await choose(page,"Destination machine","bravo");
  await button(page,"Copy to bravo").click();
  await expect(row.getByText("Complete",{exact:true})).toHaveCount(2);
  expect(await digest(bravo)).toEqual(await digest(alpha));
  if(process.platform!=="win32") {
    expect((await stat(bravo)).mode&0o111).toBe(0o111);
    await tab(page,"Programs").click();
    await choose(page,"Target machine","bravo");
    await button(page,"Quick execution").click();
    await field(page,"Executable").fill(bravo);
    await button(page,"Execute").click();
    await expect(page.getByRole("dialog")).toContainText("copied");
    await close(page);
  } else await tab(page,"Programs").click();
  await button(page,"New terminal").click();
  await expect(button(page,"Send file")).toBeEnabled();
  const chooser=page.waitForEvent("filechooser");
  await button(page,"Send file").click();
  await (await chooser).setFiles(alpha);
  await expect(button(page,"Send temporary file")).toBeVisible();
  await close(page);
  await drag();
  await button(page,"Send temporary file").click();
  await expect(button(page,"Copy path")).toBeVisible();
  const location=await page.getByRole("dialog",{name:/File on /}).locator('[aria-label$="'+name+'"]').getAttribute("aria-label");
  await expect(page.getByRole("dialog")).toHaveCount(1);
  expect(await readFile(location!,"utf8")).toBe(bytes);
  await context.grantPermissions(["clipboard-read","clipboard-write"]);
  await button(page,"Copy path").click();
  await expect.poll(()=>page.evaluate(()=>navigator.clipboard.readText())).toBe(location);
  await close(page);
  await button(page,"History").click();
  await expect(page.getByRole("dialog")).not.toContainText(name);
  await button(page,"Read 1,000 lines").click();
  await expect(page.getByRole("dialog")).toContainText(/Retrieved history|History incomplete/);
  await close(page);
  const address=await page.getByRole("textbox",{name:/Terminal .*\/t/}).getAttribute("aria-label");
  const [machine,terminal]=address!.slice("Terminal ".length).split("/");
  await button(page,"Detach").click();
  hc(machine,["kill",terminal]);
});

test("B12 · pause upload, reload, verify prefix, explicit resume, cancel without final file",async({page})=>{
  const name="resumed-"+unique();
  const {root}=lab();
  const file=join(root,name);
  const dest=join(root,"alpha",name);
  await writeFile(file,randomBytes(4*MiB+1));
  let held=0;
  const route=await proxy(page);
  route.fromHub=(link,data)=>{
    const f=json(data);
    if(link.kind==="transfer" && f.event==="upload" && f.offset===MiB && !held){held++;return false;}
    return true;
  };
  await open(page,"Files");
  await selectFile(page,file);
  await button(page,"Start upload").click();
  await expect.poll(()=>held).toBe(1);
  await shot(page,"upload");
  await button(page,"Pause").click();
  await expect(button(page,"Resume")).toBeEnabled();
  await shot(page,"paused");
  await expect(stat(dest)).rejects.toThrow();
  await open(page,"Files");
  const row=transfer(page,name);
  await expect(row).toContainText("1.0 MiB");
  const [chooseFile]=await Promise.all([page.waitForEvent("filechooser"),button(page,"Reselect and resume").click()]);
  await chooseFile.setFiles(file);
  await expect(row.getByText("Complete",{exact:true})).toBeVisible();
  expect(await digest(dest)).toEqual(await digest(file));
  held=0;
  await selectFile(page,file);
  await field(page,"File name").fill(name+"-cancel");
  await button(page,"Start upload").click();
  await expect.poll(()=>held).toBe(1);
  await button(page,"Cancel transfer").click();
  await expect(transfer(page,name+"-cancel")).toHaveCount(0);
  await expect(stat(dest+"-cancel")).rejects.toThrow();
  expect(await digest(dest)).toBe(await digest(file));
});
