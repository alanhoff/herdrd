import { expect, type Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import { delimiter, join, resolve } from "node:path";
import { execFileSync } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import { readFile } from "node:fs/promises";
import { createReadStream } from "node:fs";

export const labURL = process.env.HERDRD_LAB_URL || "https://localhost:37440";
export async function shot(page:Page,name:string) {
  if(process.env.HERDRD_CAPTURES) await page.screenshot({path:"../target/design/"+name+".png",animations:"disabled"});
}
export function lab(url=labURL): { root: string; password: string; url: string } {
  const origin = new URL(url);
  if (origin.hostname !== "localhost" || !origin.port) throw Error("Not an isolated lab");
  const state = JSON.parse(readFileSync(resolve(__dirname,"../target/browser-" + origin.port + ".json"),"utf8"));
  if (state.url !== origin.origin) throw Error("Lab origin changed");
  return state;
}
export const button = (page: Page, name: string) => page.getByRole("button", {name,exact:true});
export const field = (page: Page, name: string) => page.getByRole("textbox", {name,exact:true});
export const tab = (page: Page, name: string) => page.getByRole("tab", {name,exact:true});
export function hc(machine: string, args: string[], url = labURL) {
  const {root} = lab(url);
  const home = join(root,machine);
  const env = { PATH:resolve(__dirname,"../target/release")+delimiter+process.env.PATH,
    SystemRoot:process.env.SystemRoot, WINDIR:process.env.WINDIR, USERNAME:process.env.USERNAME, COMSPEC:process.env.COMSPEC, PATHEXT:process.env.PATHEXT,
    TMP:process.env.TMP, TEMP:process.env.TEMP, HOME:home, USERPROFILE:home, APPDATA:home, LOCALAPPDATA:home,
    XDG_RUNTIME_DIR:join(home,"run"), XDG_STATE_HOME:join(home,"state"), XDG_CONFIG_HOME:join(home,"config"),
    HC_SESSION: root.slice(-4)+machine[0] };
  return JSON.parse(execFileSync("hc", ["--json", ...args], {env, cwd: home, encoding:"utf8", stdio:"pipe"}));
}
export async function choose(page: Page, name: string, item: string) {
  await page.getByRole("combobox",{name,exact:true}).click();
  await page.getByRole("option",{name:item,exact:true}).click();
}
export async function navigate(page:Page,section:string) {
  const nav=page.getByRole("combobox",{name:"Dashboard views"});
  await expect(tab(page,section).or(nav)).toBeVisible({timeout:35000});
  if(await nav.isVisible()) await choose(page,"Dashboard views",section);
  else await tab(page, section).click();
}
export async function open(page: Page, section: string, machine="alpha") {
  await page.goto("/dashboard");
  await navigate(page,section);
  await button(page, "Select "+machine).click({timeout:90000});
  await expect(page.getByRole("combobox",{name:"Target machine"})).toContainText(machine);
}
export async function digest(file: string) {
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(file)) hash.update(chunk);
  return hash.digest("hex");
}
export async function selectFile(page: Page, file: string) {
  const [chooser] = await Promise.all([page.waitForEvent("filechooser"),button(page,"Upload").click()]);
  await chooser.setFiles(file);
  await expect(button(page,"Start upload")).toBeVisible();
}

export async function control(...parts:string[]) {
  const {writeFile,rename,access}=await import("node:fs/promises");
  const path=join(lab().root,"control.json");
  await writeFile(path+".part",JSON.stringify(parts));
  await rename(path+".part",path);
  await expect.poll(()=>access(path).then(()=>false,()=>true),{timeout:30000}).toBe(true);
}
export async function reachable(page:Page,code=200) {
  await expect.poll(async()=>{
    const res=await page.request.get("/dashboard",{ignoreHTTPSErrors:true,timeout:2000}).catch(()=>null);
    const status=res?.status();
    await res?.dispose();
    return status;
  },{timeout:35000}).toBe(code);
}
export async function configure(page:Page,mode:string) {
  await control("mode",mode);
  await reachable(page,mode==="disabled"?404:200);
  if(!["auth","expiry","other","disabled"].includes(mode)) {
    await expect.poll(async()=>{
      const res=await page.request.get("/dashboard/api/state",{ignoreHTTPSErrors:true});
      const status=res.ok()?(await res.json()).status:null;
      await res.dispose();
      return status?.role==="leader" && (mode==="unnamed" || status?.name==="hub");
    },{timeout:45000}).toBe(true);
  }
  if(mode==="shared") await peerLinks();
}
export async function peerLinks() {
  const connected=()=>hc("hub",["machine","ls"]).machines.filter((m:any)=>m.state==="connected").map((m:any)=>m.name).sort();
  await expect.poll(connected,{timeout:90000,intervals:[500,1000,2000]}).toEqual(["alpha","bravo","charlie"]);
}
export async function signIn(page:Page,user="tester") {
  await field(page,"Username").fill(user);
  await page.locator('input[aria-label="Password"]').fill(lab().password);
  const response=page.waitForResponse(r=>r.url().endsWith("/api/session"),{timeout:12000});
  await button(page,"Sign in").click();
  expect((await response).status()).toBe(204);
  await expect(button(page,"Sign out")).toBeVisible({timeout:25000});
}

export function recorder(machine="alpha") {
  const name="record-"+randomUUID().slice(0,8);
  const path=join(lab().root,machine,name);
  const row=hc(machine,["run","--bg","--name",name,"--",process.platform==="win32"?"python":"python3","-u",resolve(__dirname,"record.py"),path]);
  const terminal=row.address as string;
  const facts=()=>hc(machine,["get",terminal]);
  const bytes=()=>readFile(path,"utf8").catch(()=>"not started");
  const attach=async (page:Page,observe=false)=>{
    await open(page,"Programs",machine);
    await field(page,"Search programs and labels").fill(name);
    await button(page,observe?"Observe":"Attach").click();
    await expect(button(page,observe?"Take control":"Enter")).toBeEnabled();
    await expect(page.getByRole("button",{name:/READY/})).toBeVisible();
  };
  return {name,machine,terminal,bytes,attach,facts,kill:()=>hc(machine,["kill",terminal]),
    input:(page:Page)=>field(page,"Terminal "+machine+"/"+terminal)};
}
