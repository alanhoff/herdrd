import { test, expect } from "./fixtures";
import { button, choose, field, hc, lab, open, shot, tab } from "./helpers";
import { json, proxy } from "./proxy";
import { join } from "node:path";
import { randomUUID } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";

test("B15 · shared presets, edit collision, three launches and a selective retry",async({page,context})=>{
  const name="build-"+randomUUID().slice(0,7);
  const {root}=lab();
  const other=await context.newPage();
  const script="echo ran >> "+name+"; echo result-$(basename \"$HOME\"); test -f "+name+".ok";
  for(const m of ["alpha","bravo"]) await writeFile(join(root,m,name+".ok"),"");
  const attempts=(m:string)=>readFile(join(root,m,name),"utf8");
  await open(page,"Workflows");
  await field(page,"Executable").fill("sh");
  await field(page,"Arguments").fill(JSON.stringify(["-c",script]));
  await field(page,"Preset name").fill(name);
  await choose(page,"Recovery","Recover app or shell");
  await button(page,"Save preset").click();
  await expect(button(page,"Use "+name)).toBeVisible();
  await open(other,"Workflows");
  await expect(button(other,"Use "+name)).toBeVisible();
  await field(other,"Project notes").fill("waiting for review");
  await field(page,"Project notes").fill("already reviewed");
  await button(page,"Save notes").click();
  await expect(button(page,"Save notes")).toBeDisabled();
  await expect(page.getByText(/^Saved on alpha · version 2$/)).toBeVisible();
  await button(other,"Save notes").click();
  await expect(button(other,"Keep my draft")).toBeVisible();
  await expect(other.getByText(/already reviewed/)).toBeVisible();
  if(process.env.HERDRD_CAPTURES) {
    await button(other,"Keep my draft").scrollIntoViewIfNeeded();
    await shot(other,"conflict");
  }
  await button(other,"Keep my draft").click();
  await expect(button(other,"Save notes")).toBeEnabled();
  await field(page,"Project notes").fill("ready to run");
  await button(page,"Save notes").click();
  await expect(page.getByText(/^Saved on alpha · version 3$/)).toBeVisible();
  await button(other,"Save notes").click();
  await button(other,"Load latest").click();
  await expect(button(other,"Save notes")).toBeDisabled();
  await expect(other.getByText("ready to run",{exact:true})).toBeVisible();
  await other.close();
  const route=await proxy(page);
  await open(page,"Workflows");
  await button(page,"Use "+name).click();
  await expect(field(page,"Executable")).toHaveValue("sh");
  await expect(page.getByRole("combobox",{name:"Recovery"})).toContainText("Recover app or shell");
  await choose(page,"Recovery","No recovery");
  for(const m of ["bravo","charlie"]) await button(page,"Include "+m).click();
  await button(page,"Review run (3)").click();
  const dialog=page.getByRole("dialog");
  for(const m of ["alpha","bravo","charlie"]) await expect(dialog).toContainText(m);
  await expect(dialog).toContainText(name);
  await button(page,"Run on 3 machines").click();
  await expect(page.getByText("Success",{exact:true})).toHaveCount(2);
  await expect(button(page,"Retry charlie")).toBeVisible();
  for(const m of ["alpha","bravo","charlie"]) await expect(page.getByText("result-"+m,{exact:true})).toBeVisible();
  if(process.env.HERDRD_CAPTURES) {
    await button(page,"Retry charlie").scrollIntoViewIfNeeded();
    await shot(page,"partial");
  }
  await writeFile(join(root,"charlie",name+".ok"),"");
  // Have the hub reject one launch before dispatch, then one status lookup.
  const reject=["run","get"];
  route.fromBrowser=(link,data)=>{
    const request=json(data);
    if(!reject.length || request.action!==reject[0]) return true;
    reject.shift();
    request.params.invalid=true;
    link.hub.send(JSON.stringify(request));
    return false;
  };
  await button(page,"Retry charlie").click();
  await expect(page.getByRole("dialog",{name:"Retry failed run"})).not.toContainText("alpha");
  await button(page,"Run on 1 machine").click();
  await expect(page.getByText(/Invalid action fields/)).toBeVisible();
  await expect(dialog).toHaveCount(0);
  await button(page,"Retry charlie").click();
  await button(page,"Run on 1 machine").click();
  await expect(page.getByText("Success",{exact:true})).toHaveCount(3);
  expect(reject).toHaveLength(0);
  expect(await attempts("alpha")).toBe("ran\n");
  expect(await attempts("bravo")).toBe("ran\n");
  expect(await attempts("charlie")).toBe("ran\nran\n");
  console.log("alpha / bravo / charlie executions 1 / 1 / 2");
  await button(page,"Remove "+name).click();
  await expect(button(page,"Use "+name)).toHaveCount(0);
  await button(page,"Inspect alpha").click();
  await expect(page.getByText(/result-alpha/).first()).toBeVisible();
});

test("B15 · reopen a machine, directory and terminal favorite on the pinned core",async({page})=>{
  const name="saved-"+randomUUID().slice(0,6);
  const r=hc("bravo",["run","--bg","--name",name,"--","sleep","180"]);
  const home=join(lab().root,"bravo");
  await page.goto("/dashboard");
  await page.getByRole("button",{name:/bravo, Online/}).click();
  await button(page,"Open machine").click();
  for(const section of ["Machines","Files","Programs"]) {
    if(section==="Files") await button(page,"Files").click();
    if(section==="Programs") {
      await tab(page,section).click();
      await field(page,"Search programs and labels").fill(name);
      await page.getByRole("button",{name:new RegExp(name)}).click();
    }
    await button(page,"Add favorite").click();
    await expect(page.getByText("Saved in Workflows")).toBeVisible();
    if(section==="Programs") await button(page,"Close dialog").click();
  }
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.reload();
  await tab(page,"Workflows").click();
  await button(page,"Open bravo").click();
  await expect(button(page,"New terminal")).toBeVisible();
  await tab(page,"Workflows").click();
  await button(page,"Open bravo · "+home).click();
  await button(page,"Go to path").click();
  await expect(field(page,"Folder path")).toHaveValue(home);
  await button(page,"Close dialog").click();
  await tab(page,"Workflows").click();
  await button(page,"Open bravo/"+r.address).click();
  await expect(button(page,"Take control")).toBeVisible();
  await button(page,"Detach").click();
  await tab(page,"Workflows").click();
  await button(page,"Remove bravo/"+r.address).click();
  await expect(button(page,"Open bravo/"+r.address)).toHaveCount(0);
  await expect(button(page,"Open bravo")).toBeEnabled();
  expect(hc("bravo",["get",r.address]).state).toBe("live");
  hc("bravo",["kill",r.address]);
});
