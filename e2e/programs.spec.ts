import { test, expect } from "./fixtures";
import { button, choose, field, hc, lab, open, shot, tab } from "./helpers";
import type { Page } from "@playwright/test";
import { join } from "node:path";
import { randomUUID } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";
import { json } from "./proxy";

test("B07 · structured 15 s execution leaves control responsive", async ({page}) => {
  let active = false, replies = 0;
  page.on("websocket", ws => ws.on("framereceived", ({payload}) => {
    if (active && typeof payload==="string" && payload.includes('"local":true')) ++replies;
  }));
  const marker = "once-"+randomUUID();
  await open(page,"Programs");
  await button(page,"Quick execution").click();
  await field(page,"Executable").fill("sh");
  await field(page,"Arguments").fill(JSON.stringify(["-c","echo yes >> "+marker+"; sleep 15; cat; echo diagnostic >&2; exit 7"]));
  await button(page,"More options").click();
  await field(page,"Standard input").fill("literal $argument");
  const start = Date.now();
  await button(page,"Execute").click();
  await expect(page.getByRole("status")).toHaveText(/Waiting for alpha/);
  active = true;
  await expect.poll(()=>replies,{timeout:9000}).toBeGreaterThan(0);
  await shot(page,"executing");
  await expect(page.getByRole("status")).toHaveText(/Exit 7 · \d+ ms/,{timeout:25000});
  active = false;
  expect(Date.now()-start).toBeGreaterThanOrEqual(15000);
  await expect(page.getByRole("dialog")).toContainText("literal $argument");
  await expect(page.getByRole("dialog")).toContainText("diagnostic");
  await shot(page,"execution-result");
  await expect(page.getByRole("dialog").getByText("Attach")).toHaveCount(0);
  expect(await readFile(join(lab().root,"alpha",marker),"utf8")).toBe("yes\n");
  console.log("alpha exec ms, concurrent replies",Date.now()-start,replies);
});

test("B08 · peer PTY, resize, detach and observe the same process", {tag:"@smoke"}, async ({page}) => {
  let typed="";
  const grids:number[][]=[];
  page.on("websocket",socket=>socket.on("framesent",({payload})=>{
    const frame=json(payload);
    if(frame.cols) grids.push([frame.cols,frame.rows]);
    if(frame.batch && frame.data) typed+=frame.data;
  }));
  await open(page,"Programs");
  await button(page,"New terminal").click();
  await expect(button(page,"Enter")).toBeEnabled();
  const input = page.getByRole("textbox",{name:/Terminal alpha\/t/});
  const id = (await input.getAttribute("aria-label"))!.split("/")[1];
  const facts = () => hc("alpha",["get",id]);
  const first = facts();
  const marker = "pty-"+randomUUID().slice(0,8);
  const written = join(lab().root, "alpha",marker);
  const command=process.platform==="win32"?"set /a 13*17":"echo $((13*17))";
  await input.focus();
  await page.keyboard.type(command+" > "+marker);
  await button(page,"Enter").click();
  await expect.poll(()=>readFile(written,"utf8").catch(()=>"")).toMatch(/^221(?:\r?\n)?$/);
  expect(grids).toEqual([[first.cols,first.rows]]);
  await page.setViewportSize({width:957,height:691});
  await expect.poll(()=>facts().cols).toBeLessThan(first.cols);
  await expect(input).toBeFocused();
  typed="";
  await page.keyboard.type(command);
  await button(page,"Enter").click();
  await expect.poll(()=>typed).toBe(command+"\r");
  await expect(page.getByRole("button",{name:/221/})).toBeVisible();
  const lines=Array.from({length:640},(_,n)=>"sample-"+(1000+n)+" "+".".repeat(36));
  await writeFile(written,lines.join("\r\n")+"\r\n");
  await input.focus();
  await page.keyboard.type((process.platform==="win32"?"type ":"cat ")+marker);
  await button(page,"Enter").click();
  const screen=page.getByRole("button",{name:/sample-1639/});
  await expect(screen).toBeVisible();
  await button(page,"Detach").click();
  expect(facts()).toMatchObject({state:"live",pid:first.pid});
  await field(page,"Search programs and labels").fill("alpha/"+id);
  await button(page,"Observe").click();
  await expect(button(page,"Take control")).toBeVisible();
  await expect(screen).toBeVisible();
  expect(facts().pid).toBe(first.pid);
  const frames=await screen.evaluateHandle(el=>{
    let count=0;
    const flashes:string[]=[];
    function sample(){
      if(el.clientHeight) {
        count++;
        const text=el.textContent || "";
        if(!text.includes("sample-1639") || text.includes("sample-1300")) {
          flashes.push([count,el.clientHeight,text.match(/sample-\d+/g)?.at(-1)||"empty"].join(":"));
        }
      }
      frame=requestAnimationFrame(sample);
    }
    let frame=requestAnimationFrame(sample);
    return ()=>{cancelAnimationFrame(frame);return {count,flashes};};
  });
  await tab(page,"Programs").click();
  await tab(page,"Terminal 1").click();
  await expect(button(page,"Take control")).toBeVisible();
  for(const mode of ["Observe","Take control"]) {
    if(mode==="Take control"){
      await button(page,mode).click();
      await expect(button(page,"Enter")).toBeEnabled();
    }
    await expect(screen).toBeVisible();
    await button(page,"History").click();
    const dialog=page.getByRole("dialog");
    await expect(dialog).toContainText("sample-1639");
    const loaded=(await dialog.innerText()).match(/sample-\d+/g) || [];
    console.log(mode,"history lines",loaded.length,"distinct",new Set(loaded).size);
    expect(loaded.length).toBeGreaterThanOrEqual(500);
    expect(loaded).toEqual(lines.slice(-loaded.length).map(line=>line.split(" ")[0]));
    await button(page,"Close dialog").click();
  }
  const paint=await frames.evaluate(stop=>stop());
  console.log("paint",paint);
  expect(paint.count).toBeGreaterThan(0);
  expect(paint.flashes).toEqual([]);
  await button(page,"Detach").click();
  expect(facts()).toMatchObject({state:"live",pid:first.pid});
  hc("alpha",["kill",id]);
});

async function details(page:Page,name:string) {
  await field(page,"Search programs and labels").fill(name);
  await page.getByRole("button",{name:new RegExp(name)}).first().click();
  await expect(page.getByRole("dialog")).toContainText(name);
}
async function close(p:Page) {
  await button(p,"Close dialog").click();
  await expect(p.getByRole("dialog")).toHaveCount(0);
}

test("B05 · literal arguments, environment, labels and outside records",async ({page,context})=>{
  const dir = join(lab().root,"bravo");
  const token = randomUUID();
  const name = "compiler-"+token.slice(0,8);
  const external = hc("bravo",["run","--bg","--name","external-"+name,"--","sleep","120"]);
  await open(page,"Programs","bravo");
  await button(page,"Refresh").click();
  await details(page,"external-"+name);
  await expect(page.getByRole("dialog")).toContainText(external.address);
  await context.grantPermissions(["clipboard-read","clipboard-write"]);
  await button(page,"Copy address").click();
  await expect.poll(()=>page.evaluate(()=>navigator.clipboard.readText())).toBe("bravo/"+external.address);
  await close(page);
  hc("bravo",["kill",external.address]);
  await button(page,"Run program").click();
  await field(page,"Executable").fill("sh");
  const script = 'printf "%s\\n" "$PWD" "$1" "$VALUE" > '+name+'; exec sleep 150';
  const literal = "quoted space; $PATH *";
  await field(page,"Arguments").fill(JSON.stringify(["-c",script,"sh",literal]));
  await field(page,"Program name (optional)").fill(name);
  await field(page,"Working directory (optional)").fill(dir);
  await button(page,"More options").click();
  await field(page,"Labels").fill("job=build");
  await field(page,"Environment").fill("VALUE="+token);
  await choose(page,"Recovery","Recover app or shell after loss");
  await button(page,"Hide options").click();
  await expect(field(page,"Labels")).toHaveCount(0);
  await page.getByRole("dialog").getByRole("button",{name:"Run program"}).click();
  await expect(page.getByRole("dialog")).toContainText("bravo/t");
  const id = (await page.getByRole("dialog").innerText()).match(/bravo\/(t\w+)/)![1];
  const facts = () => hc("bravo",["get",id]);
  await expect.poll(()=>readFile(join(dir,name),"utf8").catch(()=>"")).toBe(dir+"\n"+literal+"\n"+token+"\n");
  expect(facts().argv.at(-1)).toBe(literal);
  expect(facts().labels.job).toBe("build");
  expect(facts().keep).toBe(true);
  await close(page);
  await field(page,"Search programs and labels").fill("job=build");
  await page.getByRole("button",{name:new RegExp(name)}).click();
  await expect(page.getByRole("dialog")).toContainText("sleep");
  await button(page,"Add label").click();
  await field(page,"Label name").fill("team");
  await field(page,"Label value").fill("red");
  await button(page,"Save label").click();
  await expect(button(page,"Edit label team")).toBeVisible();
  expect(facts().labels.team).toBe("red");
  await button(page,"Edit label job").click();
  await field(page,"Label value").fill("test");
  await button(page,"Save label").click();
  await expect(page.getByRole("dialog")).toContainText("job=test");
  await button(page,"Edit label team").click();
  await field(page,"Label value").fill("");
  await button(page,"Remove label").click();
  await expect.poll(()=>facts().labels.team).toBeUndefined();
  await close(page);
  await expect(page.getByRole("button",{name:new RegExp(name)})).toHaveCount(0);
  hc("bravo",["kill",id]);
});

test("B06 · no escalation, explicit kill, review a new launch, remove finished",async ({page})=>{
  const name = "handler-"+randomUUID().slice(0,8);
  const command = ["sh","-c","trap '' INT; echo ready; while true; do sleep 1; done"];
  const external = hc("bravo",["run","--bg","--name",name,"--",...command]);
  const facts = () => hc("bravo",["get",external.address]);
  await open(page,"Programs","bravo");
  await details(page,name);
  await button(page,"Enable recovery").click();
  await expect(button(page,"Disable recovery")).toBeEnabled();
  expect(facts().keep).toBe(true);
  await button(page,"Interrupt").click();
  await expect(page.getByRole("status",{name:/No termination/})).toBeVisible();
  expect(facts().state).toBe("live");
  await button(page,"Terminate").click();
  await button(page,"Cancel").click();
  expect(facts().state).toBe("live");
  await button(page,"Terminate").click();
  await button(page,"Confirm termination").click();
  await expect(button(page,"Remove record")).toBeEnabled();
  expect(facts().reason).toBe("killed");
  await close(page);
  await choose(page,"Program state","Finished");
  await details(page,name);
  await button(page,"Read history").click();
  await expect(page.getByRole("dialog").getByText("ready",{exact:true})).toBeVisible();
  await button(page,"Run again").click();
  await expect(page.getByRole("dialog",{name:"Run on bravo"})).toContainText("Review the command");
  await expect(page.getByRole("dialog")).toHaveCount(1);
  await field(page,"Program name (optional)").fill(name+"-new");
  await page.getByRole("dialog").getByRole("button",{name:"Run program"}).click();
  await expect(page.getByRole("dialog")).toContainText("bravo/t");
  const rerun = (await page.getByRole("dialog").innerText()).match(/bravo\/(t\w+)/)![1];
  expect(rerun).not.toBe(external.address);
  expect(hc("bravo",["get",rerun]).argv).toEqual(command);
  await close(page);
  await details(page,name);
  await button(page,"Remove record").click();
  await button(page,"Confirm removal").click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(()=>facts()).toThrow();
  hc("bravo",["kill",rerun]);
});

test("B06 · cooperative interrupt and a kept terminal whose process dies",async ({page})=>{
  const suffix=randomUUID().slice(0,8);
  const name="cooperative-"+suffix;
  const row=hc("bravo",["run","--bg","--name",name,"--","sh","-c","trap 'exit 42' INT; read answer"]);
  await open(page,"Programs","bravo");
  await details(page,name);
  await button(page,"Interrupt").click();
  await expect.poll(()=>hc("bravo",["get",row.address]).exit_code).toBe(42);
  await expect(page.getByRole("dialog")).toContainText("Exit 42");
  await close(page);

  const kept="kept-"+suffix;
  const loss=hc("bravo",["run","--bg","--name",kept,"--","sh","-c","read answer; kill -KILL $$"]);
  const facts=()=>hc("bravo",["get",loss.address]);
  const original=facts().pid;
  await details(page,kept);
  await button(page,"Enable recovery").click();
  await expect(button(page,"Disable recovery")).toBeEnabled();
  await button(page,"Send keys").click();
  await field(page,"Key names").fill("enter");
  await page.getByRole("dialog").getByRole("button",{name:"Send keys"}).click();
  await expect.poll(()=>facts().pid||original,{timeout:35000}).not.toBe(original);
  await expect(page.getByRole("dialog")).toContainText("new process in a recovered terminal");
  expect(facts().argv).not.toContain("read answer; kill -KILL $$");
  await button(page,"Disable recovery").click();
  await expect(button(page,"Enable recovery")).toBeEnabled();
  expect(facts().keep).toBe(false);
  hc("bravo",["kill",loss.address]);
});

test("B07 · timeout, signal and truncated output",async ({page})=>{
  await open(page,"Programs");
  for(const [command,expected] of [
    ["sleep 30",/Timed out/],
    ["kill -TERM $$",/Signal 15/],
    ["head -c 8388609 /dev/zero | tr '\\000' z",/Exit 0 .*Output truncated/],
  ] as const) {
    await button(page,"Quick execution").click();
    await choose(page,"Command type","Shell command");
    await field(page,"Shell command").fill(command);
    if (command.startsWith("sleep")) {
      await button(page,"More options").click();
      await field(page,"Timeout in seconds").fill("1");
    }
    await button(page,"Execute").click();
    await expect(page.getByRole("dialog").getByRole("status")).toHaveText(expected,{timeout:25000});
    if(command.startsWith("head")) {
      await button(page,"Next").click();
      await button(page,"Previous").click();
      await expect(button(page,"Previous")).toBeDisabled();
    }
    await close(page);
  }
});
