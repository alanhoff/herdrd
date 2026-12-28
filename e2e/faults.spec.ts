import { test, expect } from "./fixtures";
import { button, choose, control, field, hc, lab, open, peerLinks, reachable, recorder, shot } from "./helpers";
import { json, proxy } from "./proxy";
import { join } from "node:path";
import { randomUUID } from "node:crypto";
import { mkdir, readFile, rm, writeFile } from "node:fs/promises";

for (const action of ["run","exec","agent"]) test("B05 B07 B13 · peer line lost during "+action,async({page})=>{
  test.skip(process.platform!=="linux","Uses the isolated bravo hc bridge.");
  test.setTimeout(130000);
  const home=join(lab().root,"bravo");
  const tag="slow-"+randomUUID().slice(0,8);
  const templates=join(home,"config/herdr-core/templates");
  const template=join(templates,tag+".md");
  const effect=()=>readFile(join(home,tag),"utf8").catch(()=>"");
  // A template keeps terminal.run pending until the program accepts its first message.
  const cmd="echo started >> "+tag+"; sleep 6";
  if(action!=="exec") {
    await mkdir(templates,{recursive:true});
    await writeFile(template,"---\ncommand: "+cmd+"\n---\n");
  }
  const ids:string[]=[];
  let uncertain=false;
  const route=await proxy(page);
  route.fromBrowser=(_,frame)=>{
    const v=json(frame);
    if(v.action===(action==="exec"?"exec":"run")) ids.push(v.id);
    return true;
  };
  route.fromHub=(_,frame)=>{
    const v=json(frame);
    if(ids.includes(v.id) && v.uncertain) uncertain=true;
    return true;
  };
  try {
    await open(page,action==="agent"?"Agents":"Programs","bravo");
    const submit=action==="agent"?"Start with task":action==="exec"?"Execute":"Run program";
    if(action==="agent") {
      await button(page,"Start agent").click();
      await choose(page,"Agent template",tag);
      await field(page,"Task").fill("once");
    } else {
      await button(page,action==="exec"?"Quick execution":"Run program").click();
      await field(page,"Executable").fill(action==="exec"?"sh":tag);
      await field(page,"Arguments").fill(JSON.stringify(action==="exec"?["-c",cmd]:["once"]));
    }
    const dialog=page.getByRole("dialog");
    const launch=dialog.getByRole("button",{name:submit,exact:true});
    await launch.click();
    await expect.poll(effect,{intervals:[20,50]}).toBe("started\n");
    await control("line","off");
    try {
      await expect(dialog).toContainText("Outcome unknown");
      expect(uncertain).toBe(true);
    } finally {await control("line","on");}
    await peerLinks();
    await expect(launch).toBeDisabled();
    if(action==="agent") await shot(page,"agent-uncertain");
    await button(page,"Close dialog").click();
    await button(page,"Check outcomes (1)").click();
    await expect(page.getByRole("dialog",{name:"Action outcomes"})).toContainText(action==="exec"?"Outcome unknown":"Launch found",{timeout:35000});
    expect(ids).toHaveLength(1);
    expect(await effect()).toBe("started\n");
    if(action!=="exec") expect(hc("bravo",["ls","--all","--label","herdrd_op="+ids[0]]).terminals).toHaveLength(1);
  } finally {if(action!=="exec") await rm(template);}
});

for (const action of ["run","exec","send","keys"]) for(const restart of [false,true]) {
  const input=action==="send" || action==="keys";
  test((input?"B09":"B05 B07")+" · lose "+action+" reply after effect"+(restart?" and restart hub":""),async ({page})=>{
    test.setTimeout(150000);
    const path = "effect-"+randomUUID();
    const route = await proxy(page);
    let request = "", dispatches = 0, lost = 0, lookups = 0;
    route.fromBrowser = (_,data)=>{
      const msg = json(data);
      if (msg.action===action) {request=msg.id;dispatches++;}
      if (msg.action==="receipt" && msg.id===request) lookups++;
      return true;
    };
    route.fromHub = (link,data)=>{
      const reply=json(data);
      if (request && !lost && reply.id===request && "result" in reply) {
        if(restart) route.until=Date.now()+90000;
        ++lost;route.cut(link);return false;
      }
      return true;
    };
    const r=input?recorder("charlie"):null;
    await open(page,"Programs","charlie");
    if(r) {
      await field(page,"Search programs and labels").fill(r.name);
      await page.getByRole("button",{name:new RegExp(r.name)}).first().click();
      await button(page,action==="keys"?"Send keys":"Send text").click();
      await field(page,action==="keys"?"Key names":"Text").fill(action==="keys"?"tab enter":"ticket");
      await button(page,action==="keys"?"Send keys":"Send with Enter").click();
      await expect(page.getByText(/Waiting for program/)).toBeVisible();
    } else {
      await button(page,action==="run"?"Run program":"Quick execution").click();
      await field(page,"Executable").fill("sh");
      await field(page,"Arguments").fill(JSON.stringify(["-c","echo ok >> "+path+"; echo finished"]));
      await page.getByRole("dialog").getByRole("button",{name:action==="run"?"Run program":"Execute"}).click();
    }
    await expect.poll(()=>lost).toBe(1);
    await expect(page.getByRole("dialog")).toContainText(/Outcome unknown/);
    await button(page,"Close dialog").click();
    if(restart) {
      await control("restart","hub");
      await reachable(page);
      await peerLinks();
      route.until=0;
    }
    await expect.poll(()=>lookups,{timeout:35000}).toBeGreaterThan(0);
    await button(page,"Check outcomes (1)").click();
    const expected=!restart?"Receipt recovered":r?"May have been delivered":action==="run"?"Launch found":"Outcome unknown";
    await expect(page.getByRole("dialog",{name:"Action outcomes"})).toContainText(expected);
    if (action==="exec" && !restart) await expect(page.getByText("finished",{exact:true})).toBeVisible();
    if(action==="run") {
      await button(page,"Inspect output").click();
      await expect(page.getByRole("dialog")).toHaveCount(0);
      await expect(page.getByText("Finished",{exact:true})).toBeVisible();
      await expect(page.getByRole("button",{name:/finished/})).toBeVisible();
      await button(page,"Detach").click();
      await button(page,"Check outcomes (1)").click();
    }
    await button(page,"Dismiss").click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(button(page,"Check outcomes (1)")).toHaveCount(0);
    expect(dispatches).toBe(1);
    if(r) {
      if(action==="keys") expect(await r.bytes()).toBe("\t\r");
      else expect((await r.bytes()).match(/ticket/g)).toHaveLength(1);
      r.kill();
    } else expect(await readFile(join(lab().root,"charlie",path),"utf8")).toBe("ok\n");
    if(action==="run") expect(hc("charlie",["ls","--all","--label","herdrd_op="+request]).terminals).toHaveLength(1);
    console.log("charlie requests / lost / lookups",dispatches,lost,lookups);
  });
}
