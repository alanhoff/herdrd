import {test,expect} from "./fixtures";
import {button,configure,field,hc,lab,navigate,open,shot,tab} from "./helpers";
import {proxy} from "./proxy";
import type {Page, Locator} from "@playwright/test";
import {join} from "node:path";
import {randomUUID} from "node:crypto";
import {readFile,writeFile} from "node:fs/promises";

const capture=!!process.env.HERDRD_CAPTURES;
const desktop={width:1366,height:850};
const phone={width:390,height:844};
const narrow={width:320,height:680};
const tablet={width:820,height:1024};
async function widths(page:Page,label:string,terminal?:string) {
  for(const size of [desktop,tablet,phone,narrow]) {
    const previous=terminal && hc("alpha",["get",terminal]).cols;
    await page.setViewportSize(size);
    await expect(page.getByRole("combobox",{name:"Dashboard views"})).toHaveCount(size.width<880?1:0);
    await expect(page.getByText("Full access for everyone")).toBeInViewport({ratio:1});
    if(terminal) {
      if(size!==desktop) await expect.poll(()=>hc("alpha",["get",terminal]).cols).not.toEqual(previous);
      const cols=hc("alpha",["get",terminal]).cols;
      await expect(page.getByRole("button",{name:new RegExp("Tests passed. "+cols+" columns")})).toBeVisible();
      await expect(button(page,"Enter")).toBeInViewport({ratio:1});
    }
    await shot(page,label+"-"+size.width);
  }
  await page.setViewportSize(desktop);
  await expect(tab(page,"Machines")).toBeVisible();
}
async function focus(page:Page,control:Locator) {
  await expect(control).toBeEnabled();
  for(let i=0;i<35;i++) {
    if(await control.evaluate(el=>el.contains(document.activeElement))) return;
    await page.keyboard.press("Tab");
  }
  await expect(control).toBeFocused();
}
async function press(page:Page,control:Locator) {
  await focus(page,control);
  await page.keyboard.press("Enter");
}

test("B16 · keyboard-only selection, refresh, launch, type and detach",async({page})=>{
  const path="keyboard-"+randomUUID().slice(0,6);
  await page.goto("/dashboard");
  const search=field(page,"Search machines");
  await focus(page,search);
  await page.keyboard.type("alp");
  await shot(page,"focus");
  const machine=page.getByRole("button",{name:/alpha, Online/});
  await focus(page,machine);
  await page.waitForResponse(r=>r.url().endsWith("/api/state") && r.ok(),{timeout:15000});
  await expect(machine).toBeFocused();
  await expect(search).toHaveValue("alp");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog",{name:"alpha"})).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(machine).toBeFocused();
  await page.keyboard.press("Enter");
  await press(page,button(page,"Open machine"));
  await press(page,button(page,"New terminal"));
  await expect(button(page,"Enter")).toBeEnabled();
  const input=page.getByRole("textbox",{name:/Terminal alpha/});
  const terminal=(await input.getAttribute("aria-label"))!.split("/")[1];
  await expect(input).toBeFocused();
  await page.keyboard.type("echo proof > "+path);
  await page.keyboard.press("Enter");
  await expect.poll(()=>readFile(join(lab().root,"alpha",path),"utf8").catch(()=>"")).toBe("proof\n");
  await page.keyboard.press("Control+Shift+Space");
  await expect(button(page,"Run program")).toBeVisible();
  expect(hc("alpha",["get",terminal]).state).toBe("live");
  hc("alpha",["kill",terminal]);
});

test.describe("touch",()=>{
  test.use({hasTouch:true,viewport:narrow});
  test("B16 · compact controls, long labels, touch keyboard, recovery, zoom and file download",async({page,context})=>{
    const name="browser-build-linux-long-"+randomUUID().slice(0,6);
    const title=name+"-with-a-very-long-file-name-and-unbroken-identifier-"+randomUUID()+".log";
    const route=await proxy(page);
    const commands=JSON.stringify(["-c","echo ready; while read line; do echo \"$line\" >> "+title+"; echo Saved; done"]);
    await page.emulateMedia({reducedMotion:"reduce"});
    await open(page,"Programs");
    await button(page,"Run program").tap();
    const exec=field(page,"Executable");
    await exec.tap();
    await exec.fill("sh");
    await field(page,"Arguments").fill(commands);
    await field(page,"Program name (optional)").fill(name);
    await shot(page,"launch-320");
    await page.getByRole("dialog").getByRole("button",{name:"Run program"}).tap();
    await page.getByRole("dialog").getByRole("button",{name:"Attach",exact:true}).tap();
    await expect(button(page,"Enter")).toBeEnabled();
    const input=page.getByRole("textbox",{name:/Terminal alpha/});
    const id=(await input.getAttribute("aria-label"))!.split("/")[1];
    const facts=()=>hc("alpha",["get",id]);
    const {pid,rows}=facts();
    await page.setViewportSize({width:390,height:455});
    await expect.poll(()=>facts().rows).toBeLessThan(rows);
    await expect(button(page,"Enter")).toBeInViewport({ratio:1});
    await expect(page.getByRole("button",{name:/ready/})).toBeVisible();
    await shot(page,"touch-keyboard");
    await input.focus();
    const cdp=await context.newCDPSession(page);
    await cdp.send("Input.imeSetComposition",{text:"水",selectionStart:1,selectionEnd:1});
    await cdp.send("Input.insertText",{text:"水"});
    await button(page,"Enter").tap();
    const path=join(lab().root,"alpha",title);
    await expect.poll(()=>readFile(path,"utf8").catch(()=>"")).toBe("水\n");
    const width=facts().cols;
    await page.setViewportSize({width:844,height:390});
    await expect.poll(()=>facts().cols).toBeGreaterThan(width);
    await expect(page.getByRole("button",{name:/Saved/})).toBeVisible();
    await shot(page,"landscape");
    await page.setViewportSize(narrow);
    route.interrupt(3500);
    await expect(button(page,"Retry now")).toBeVisible();
    await shot(page,"reconnecting-320");
    await expect(button(page,"Take control")).toBeVisible({timeout:30000});
    await expect(page.getByRole("button",{name:/Saved/})).toBeVisible();
    await shot(page,"observe-320");
    expect(facts().pid).toBe(pid);
    await button(page,"History").tap();
    await field(page,"Search loaded history").fill("Saved");
    await expect(page.getByRole("dialog")).toContainText("Saved");
    await shot(page,"history-320");
    await button(page,"Close dialog").tap();
    await button(page,"Detach").tap();
    await field(page,"Search programs and labels").fill(name);
    const record=page.getByRole("button",{name:new RegExp(name)}).first();
    await record.tap();
    await button(page,"Terminate").tap();
    await button(page,"Confirm termination").scrollIntoViewIfNeeded();
    await expect(button(page,"Confirm termination")).toBeInViewport({ratio:1});
    await shot(page,"confirm-320");
    await button(page,"Cancel").tap();
    await button(page,"Close dialog").tap();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await navigate(page,"Files");
    await field(page,"Filter files").fill(name);
    await button(page,"Download "+title).scrollIntoViewIfNeeded();
    await expect(button(page,"Download "+title)).toBeInViewport({ratio:1});
    await shot(page,"long-path");
    const download=page.waitForEvent("download");
    await button(page,"Download "+title).tap();
    const saved=await download;
    expect(await readFile(await saved.path(),"utf8")).toBe("水\n");
    await saved.delete();
    await page.setViewportSize(phone);
    await cdp.send("Emulation.setPageScaleFactor",{pageScaleFactor:2});
    expect(await page.evaluate(()=>window.visualViewport!.scale)).toBe(2);
    await shot(page,"zoom");
    await cdp.detach();
    hc("alpha",["kill",id]);
  });
});

test("B16 · scoped packaged design captures",async({page})=>{
  test.skip(!capture,"Capture for the design review.");
  test.setTimeout(170000);
  try {
    await configure(page,"auth");
    await page.goto("/dashboard");
    await expect(button(page,"Sign in")).toBeVisible();
    await shot(page,"login");
    await page.setViewportSize(narrow);
    await shot(page,"login-320");
  } finally {
    await configure(page,"shared");
    await page.setViewportSize(desktop);
  }
  const name="dashboard-build-"+randomUUID().slice(0,5);
  const report="import os,signal\ndef draw(*args): print('\\033[2J\\033[HCompiling client…\\nTests passed.',os.get_terminal_size().columns,'columns')\nsignal.signal(signal.SIGWINCH, draw)\ndraw()\ninput()";
  const r=hc("alpha",["run","--bg","--name",name,"--","python3","-u","-c",report]);
  const artifact="build-report.log";
  await writeFile(join(lab().root,"alpha",artifact),"Build completed\n12 checks passed\n");
  await page.goto("/dashboard");
  const row=page.getByRole("button",{name:/alpha, Online/});
  await expect(row).toBeVisible();
  await widths(page,"machines");
  await row.click();
  await button(page,"Open machine").click();
  await expect(page.getByText("Core uptime",{exact:true})).toBeVisible();
  await widths(page,"overview");
  await navigate(page,"Programs");
  await expect(page.getByText(name,{exact:true})).toBeVisible();
  await field(page,"Search programs and labels").fill(name);
  await widths(page,"programs");
  await button(page,"Run program").click();
  await field(page,"Executable").fill("cargo");
  await field(page,"Arguments").fill('["build","--release"]');
  await shot(page,"launch");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await button(page,"Attach").click();
  await expect(button(page,"Enter")).toBeEnabled();
  await expect(page.getByRole("button",{name:/Tests passed/})).toBeVisible();
  await widths(page,"terminal",r.address);
  await button(page,"Detach").click();
  await navigate(page,"Files");
  await expect(button(page,"Upload")).toBeEnabled();
  await widths(page,"files");
  await button(page,"Preview "+artifact).click();
  await expect(page.getByRole("dialog")).toContainText("Build completed");
  await shot(page,"preview");
  await button(page,"Close dialog").click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await navigate(page,"Workflows");
  await expect(page.getByRole("heading",{name:"Workflows"})).toBeInViewport({ratio:1});
  await field(page,"Executable").fill("cargo");
  await field(page,"Arguments").fill('["test"]');
  await widths(page,"workflows");
  await navigate(page,"Agents");
  await expect(button(page,"Refresh templates")).toBeEnabled();
  await widths(page,"agents");
  await navigate(page,"Activity");
  hc("alpha",["label",r.address,"build=release"]);
  await expect(page.getByText(/Labels changed/).first()).toBeVisible();
  await widths(page,"activity");
  await navigate(page,"Health");
  await widths(page,"health");
  hc("alpha",["kill",r.address]);
});
