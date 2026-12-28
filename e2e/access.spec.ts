import {test,expect} from "./fixtures";
import {button,configure,control,field,hc,lab,open,reachable,selectFile,shot,signIn,tab} from "./helpers";
import {json,proxy} from "./proxy";
import {join} from "node:path";
import {readFile,writeFile,mkdir,stat} from "node:fs/promises";
import type {Page} from "@playwright/test";

const state="/dashboard/api/state";
test.afterEach(async({page})=>{
  await page.goto("about:blank");
  await configure(page,"shared");
});

async function foreign(page:Page) {
  const reply=await page.request.get("/dashboard/api/stream",{
    headers:{Origin:"https://127.0.0.1:"+new URL(lab().url).port},ignoreHTTPSErrors:true,
  });
  expect(reply.status()).toBe(403);
  await reply.dispose();
}

test("B01 · omitted dashboard, unnamed hub and shared network access",async({page})=>{
  await configure(page,"disabled");
  for(const path of [state,"/dashboard/api/stream","/dashboard/"]) {
    const r=await page.request.get(path,{ignoreHTTPSErrors:true});
    expect(r.status()).toBe(404);
  }
  await configure(page,"unnamed");
  await page.goto("/dashboard");
  await expect(tab(page,"Machines")).toBeVisible();
  await expect(tab(page,"Programs")).toHaveCount(0);
  await expect(button(page,"Sign out")).toHaveCount(0);
  await expect(page.getByText("Sign-in off")).toBeVisible();
  await expect(page.getByText("Full access for everyone")).toBeInViewport({ratio:1});
  await expect(button(page,"Invite machine")).toHaveCount(0);
  await configure(page,"shared");
  await foreign(page);
  await page.reload();
  await tab(page,"Programs").click({timeout:35000});
  await button(page,"Select hub").click();
  await expect(button(page,"Run program")).toBeEnabled();
});

test("B01 · invalid credentials, throttling, restart, sign-in, refresh and live logout",async({page,context})=>{
  const route=await proxy(page);
  await configure(page,"auth");
  await page.goto("/dashboard");
  await foreign(page);
  const protectedStatus=async()=>page.evaluate(async path=>(await fetch(path)).status,state);
  expect(await protectedStatus()).toBe(401);
  const pw=page.locator('input[aria-label="Password"]');
  await field(page,"Username").fill("tester");
  for(let i=0;i<6;i++){
    await pw.fill("invalid");
    await pw.press("Enter");
    if(i<5) {
      await expect(page.getByRole("alert")).toContainText("Incorrect username or password.");
      await expect(pw).toHaveValue("");
    } else await expect(page.getByRole("alert")).toContainText("Too many attempts");
  }
  await control("restart","hub");
  await reachable(page);
  await page.reload();
  await signIn(page);
  const cookie=(await context.cookies()).find(c=>c.name==="__Secure-herdrd")!;
  expect({secure:cookie.secure,httpOnly:cookie.httpOnly,path:cookie.path,sameSite:cookie.sameSite}).toEqual({
    secure:true,httpOnly:true,path:"/dashboard/api/",sameSite:"Strict"});
  expect(Math.abs(cookie.expires-Date.now()/1000-28800)).toBeLessThan(15);
  expect(await protectedStatus()).toBe(200);
  await page.reload();
  await expect(button(page,"Sign out")).toBeVisible();
  await tab(page,"Programs").click({timeout:35000});
  await button(page,"Select hub").click();
  await button(page,"New terminal").click();
  await expect(button(page,"Enter")).toBeEnabled();
  const terminal=await page.getByRole("textbox",{name:/Terminal hub\/t/}).getAttribute("aria-label");
  const old=Array.from(route.links);
  expect(old.some(l=>l.kind==="viewer")).toBe(true);
  await button(page,"Sign out").click();
  await expect(button(page,"Sign in")).toBeVisible();
  await expect.poll(()=>old.some(l=>route.links.has(l))).toBe(false);
  hc("hub",["kill",terminal!.split("/")[1]]);
  expect(await protectedStatus()).toBe(401);
  expect(await page.evaluate(()=>sessionStorage.getItem("herdrd.workspace"))).toBeNull();
  await context.addCookies([cookie]);
  expect(await protectedStatus()).toBe(401);
  await signIn(page);
  await control("restart","hub");
  await reachable(page);
  await expect(button(page,"Sign in")).toBeVisible({timeout:20000});
  expect(await protectedStatus()).toBe(401);
});

test("B01 · hub clock expires an active session and its open streams",async({page})=>{
  test.skip(!process.env.HERDRD_TEST_CLOCK,"A private libfaketime for this hub is required.");
  await configure(page,"expiry");
  const route=await proxy(page);
  await page.goto("/dashboard");
  await signIn(page);
  await tab(page,"Programs").click({timeout:35000});
  await button(page,"Select hub").click();
  await expect.poll(()=>route.links.size).toBeGreaterThanOrEqual(2);
  await control("clock","+9h");
  await expect(button(page,"Sign in")).toBeVisible({timeout:18000});
  await expect.poll(()=>route.links.size).toBe(0);
  expect(await page.evaluate(async path=>(await fetch(path)).status,state)).toBe(401);
});

const ledger=()=>join(lab().root,"hub/state/herdrd/directory/devices.json");
async function book() {return JSON.parse(await readFile(ledger(),"utf8"));}
async function issue(page:Page,name:string,duration:string) {
  await button(page,"Invite machine").click();
  await field(page,"Machine name").fill(name);
  await tab(page,duration).click();
  await button(page,"Create invite").click();
  await button(page,"Copy command").click();
  const prefix="herdrd connect --url '"+new URL(lab().url).href+"' --name "+name+" --invite ";
  await expect.poll(()=>page.evaluate(async p=>(await navigator.clipboard.readText()).startsWith(p),prefix)).toBe(true);
  const command=await page.evaluate(async()=>{const c=await navigator.clipboard.readText();await navigator.clipboard.writeText("");return c;});
  await button(page,"Done").click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  return command.slice(prefix.length);
}
async function enroll(member:string,token:string,alias=member) {
  const home=join(lab().root,member);
  await mkdir(home,{recursive:true,mode:0o700});
  await writeFile(join(home,"token"),token,{mode:0o600});
  await control("enroll",member,alias);
}
async function denied(member:string) {
  await expect.poll(async()=>{
    const output=await readFile(join(lab().root,member,"daemon.log"),"utf8");
    return /forbidden|rejected|enrollment failed|invitation|denied|unauthorized|403/i.test(output);
  }).toBe(true);
  await control("stop",member);
}
test("B02 B03 · invitation lifetime, reuse, permitted direction, revoke despite a lost reply and restart",async({page,context})=>{
  test.setTimeout(150000);
  await context.grantPermissions(["clipboard-read","clipboard-write"],{origin:lab().url});
  await configure(page,"policy");
  await page.goto("/dashboard");
  const tokens:Record<string,string>={};
  for(const [member,duration,sec] of [["delta","10 minutes",600],["echo","1 hour",3600],["golf","24 hours",86400]] as const) {
    tokens[member]=await issue(page,member,duration);
    const entry=Object.values((await book()).invitations).find((i:any)=>i.name===member) as {expires_ms:number};
    expect(Math.abs(entry.expires_ms-Date.now()-sec*1000)).toBeLessThan(10000);
  }
  const state=await book();
  const old=Object.values(state.invitations).find((i:any)=>i.name==="golf") as {expires_ms:number};
  old.expires_ms=Date.now()-1000;
  await control("stop","hub");
  await writeFile(ledger(),JSON.stringify(state));
  await control("start","hub");
  await reachable(page);
  await enroll("golf",tokens.golf);
  await denied("golf");
  await enroll("delta",tokens.delta);
  await enroll("echo",tokens.echo);
  await page.reload();
  const active=page.getByRole("button",{name:/delta, Online/});
  await expect(active).toBeVisible({timeout:35000});
  await enroll("foxtrot",tokens.delta,"delta");
  await denied("foxtrot");
  expect(Object.keys((await book()).devices)).toHaveLength(2);
  await field(page,"Search machines").fill("delt");
  await tab(page,"Online").click();
  await active.click();
  await button(page,"Copy ID").click();
  await expect.poll(()=>page.evaluate(async()=> (await navigator.clipboard.readText()).length)).toBe(64);
  const id=await page.evaluate(()=>navigator.clipboard.readText());
  expect((await book()).devices[id].name).toBe("delta");
  await button(page,"Revoke access").click();
  await button(page,"Cancel").click();
  expect((await book()).devices[id].revoked).toBe(false);
  await button(page,"Close").click();
  await button(page,"Clear search").click();
  await page.getByRole("button",{name:/echo, Online/}).click();
  await expect(page.getByText(/Policy blocks/)).toBeVisible();
  await shot(page,"denied");
  await expect(button(page,"Open machine")).toHaveCount(0);
  await button(page,"Close").click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await tab(page,"Programs").click();
  await expect(button(page,"Select delta")).toBeVisible({timeout:35000});
  await expect(button(page,"Select echo")).toHaveCount(0);
  const batch=await context.newPage();
  await open(batch,"Workflows","hub");
  await field(batch,"Executable").fill("sh");
  await field(batch,"Arguments").fill(JSON.stringify(["-c",'echo result-$(basename "$HOME")']));
  await button(batch,"Include delta").click();
  await button(batch,"Review run (2)").click();
  await button(batch,"Run on 2 machines").click();
  await expect(batch.getByRole("dialog")).toHaveCount(0);
  for(const m of ["hub","delta"]) await expect(batch.getByText("result-"+m,{exact:true})).toBeVisible();
  await button(batch,"Review run (2)").click();
  await expect(button(batch,"Run on 2 machines")).toBeVisible();
  const sending=await context.newPage();
  const route=await proxy(sending);
  let held=0;
  route.fromHub=(link,data)=>{
    const frame=json(data);
    if(link.kind==="transfer" && frame.event==="upload" && frame.offset>0) {held++;return false;}
    return true;
  };
  const pending=join(lab().root,"revoked-transfer");
  await writeFile(pending,Buffer.alloc(1024*1024+1));
  await open(sending,"Files","delta");
  await selectFile(sending,pending);
  await button(sending,"Start upload").click();
  await expect.poll(()=>held).toBe(1);
  const running=await context.newPage();
  await open(running,"Programs","delta");
  await button(running,"Quick execution").click();
  await field(running,"Executable").fill("sh");
  await field(running,"Arguments").fill(JSON.stringify(["-c","echo ran >> original-run; sleep 30"]));
  await button(running,"Execute").click();
  const executions=(m:string)=>readFile(join(lab().root,m,"original-run"),"utf8").catch(()=>"");
  await expect.poll(()=>executions("delta")).toBe("ran\n");
  await tab(page,"Machines").click();
  await active.click();
  let revoked=0;
  await page.route("**/dashboard/api/revoke",async route=>{
    const reply=await page.request.post(route.request().url(),{headers:route.request().headers(),ignoreHTTPSErrors:true});
    if(reply.ok()) revoked++;
    await route.abort();
  });
  await page.getByRole("dialog",{name:"delta"}).getByRole("button",{name:"Revoke access"}).click();
  await button(page,"Revoke").click();
  await expect.poll(()=>revoked).toBe(1);
  await expect(page.getByRole("alert")).toContainText("Outcome unknown");
  await expect.poll(()=>[...route.links].some(l=>l.kind==="transfer")).toBe(false);
  await expect(stat(join(lab().root,"delta","revoked-transfer"))).rejects.toThrow();
  await expect(button(running,"Execute")).toHaveCount(0);
  await expect(batch.getByRole("dialog")).toHaveCount(0);
  await expect(button(batch,"Review run (1)")).toBeVisible();
  await expect(batch.getByText("result-delta",{exact:true})).toHaveCount(0);
  await expect(batch.getByText("result-hub",{exact:true})).toBeVisible();
  await batch.close();
  await page.reload();
  await tab(page,"Revoked").click();
  await expect(page.getByRole("button",{name:/delta, Revoked/})).toBeVisible();
  await enroll("foxtrot",await issue(page,"delta","1 hour"),"delta");
  await tab(page,"Online").click();
  await expect(active).toBeVisible({timeout:30000});
  await tab(page,"Programs").click();
  await button(page,"Select delta").click({timeout:45000});
  await expect(button(page,"Quick execution")).toBeEnabled();
  await expect.poll(()=>executions("delta")).toBe("ran\n");
  expect(await executions("foxtrot")).toBe("");
  expect(await executions("hub")).toBe("");
  await open(sending,"Files","hub");
  await button(sending,"Show transfers").click();
  await expect(sending.getByText("Access unavailable").first()).toBeVisible();
  await expect(button(sending,"Resume")).toHaveCount(0);
  await sending.close();
  await running.close();
  await control("restart","hub");
  await reachable(page);
  await page.reload();
  await expect(page.getByRole("button",{name:/delta, Revoked/})).toBeVisible({timeout:30000});
  expect((await book()).devices[id].revoked).toBe(true);
  expect(revoked).toBe(1);
  for(const name of ["delta","echo","foxtrot"]) await control("stop",name);
});
