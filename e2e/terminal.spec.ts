import {test,expect} from "./fixtures";
import {button, control, field, hc, lab, recorder, shot, tab} from "./helpers";
import {json, proxy} from "./proxy";

test("B09 · exact byte order, alternate screen, split cursor mode, Unicode, IME and clipboard",async({page,context})=>{
  const r=recorder();
  const {pid,cols,rows}=r.facts();
  const route=await proxy(page);
  let chunks=0;
  const grids:number[][]=[];
  route.fromBrowser=(_,data)=>{
    const frame=json(data);
    if(frame.cols) grids.push([frame.cols,frame.rows]);
    return true;
  };
  route.fromHub=(link,data)=>{
    if(link.kind==="viewer" && Buffer.isBuffer(data) && data.includes("ready ")) {
      for(const b of data) {link.browser.send(Buffer.from([b]));chunks++;}
      return false;
    }
    return true;
  };
  await r.attach(page);
  await r.input(page).focus();
  await page.keyboard.type("123");
  await button(page,"Enter").click();
  await expect.poll(r.bytes).toBe("123\r");
  const initial=r.facts();
  expect(grids).toEqual([[initial.cols,initial.rows]]);
  await page.setViewportSize({width:957,height:691});
  await expect.poll(()=>r.facts().cols).toBeLessThan(initial.cols);
  await expect(r.input(page)).toBeFocused();
  await page.keyboard.type("echo");
  for(const key of ["Tab","Up","Down","Left","Right","Esc","Ctrl+C","Ctrl+D"]) await button(page,key).click();
  await page.keyboard.type("a!");
  const normal="123\recho\t\x1b[A\x1b[B\x1b[D\x1b[C\x1b\x03\x04a!";
  await expect.poll(r.bytes).toBe(normal);
  await expect(page.getByRole("button",{name:/ready 東京/})).toBeVisible();
  expect(chunks).toBeGreaterThan(10);
  for(const key of ["Up","Down","Left","Right"]) await button(page,key).click();
  await context.grantPermissions(["clipboard-read","clipboard-write"],{origin:lab().url});
  await page.evaluate(()=>navigator.clipboard.writeText("paste text"));
  await page.keyboard.press(process.platform==="darwin"?"Meta+v":"Control+Shift+v");
  const cdp=await context.newCDPSession(page);
  await cdp.send("Input.imeSetComposition",{text:"水",selectionStart:1,selectionEnd:1});
  await cdp.send("Input.insertText",{text:"水"});
  await cdp.detach();
  await button(page,"Enter").click();
  await page.keyboard.type("draft");
  const expected=normal+"\x1bOA\x1bOB\x1bOD\x1bOCpaste text水\rdraft";
  await expect.poll(r.bytes).toBe(expected);
  await button(page,"Detach").click();
  await expect.poll(r.facts).toMatchObject({state:"live",pid,cols,rows});
  expect(await r.bytes()).toBe(expected);
  r.kill();
});

test("B08 B09 · Observe and sleeping phone cannot type, scroll or resize until takeover",async({page,context})=>{
  const r=recorder();
  await r.attach(page);
  const phone=await context.newPage();
  await phone.setViewportSize({width:390,height:844});
  let attempted=0, forbidden=0;
  let session:any, historyDenied=false;
  const historyId="ec20bce04b9249508deb6eb713049770";
  const route=await proxy(phone);
  route.fromBrowser=(link,data)=>{
    const v=json(data);
    if(v.kind==="viewer") session=v;
    if((link.kind==="viewer" && v.batch) || (v.action==="read" && v.params.lines>0)) attempted++;
    return true;
  };
  route.fromHub=(link,data)=>{
    if(link.kind==="viewer" && json(data).error?.includes("read-only")) forbidden++;
    if(json(data).id===historyId && json(data).error?.includes("Take control")) historyDenied=true;
    return true;
  };
  const size=r.facts();
  await r.attach(phone,true);
  await button(phone,"History").click();
  await field(phone,"Search loaded history").fill("READY");
  await expect(phone.getByRole("dialog")).toContainText("READY");
  await expect(button(phone,"Read 1,000 lines")).toHaveCount(0);
  await button(phone,"Close dialog").click();
  await phone.keyboard.type("must not arrive");
  await phone.mouse.wheel(0,400);
  await phone.setViewportSize({width:320,height:690});
  expect(attempted).toBe(0);
  const control=[...route.links].find(l=>l.kind==="control")!;
  control.hub.send(JSON.stringify({id:historyId,action:"read",target:session.target,workspace:session.workspace,
    params:{terminal:r.terminal,lines:100}}));
  await expect.poll(()=>historyDenied).toBe(true);
  const view=[...route.links].find(l=>l.kind==="viewer")!;
  view.hub.send(JSON.stringify({data:"forbidden"}));
  await expect.poll(()=>forbidden).toBe(1);
  await expect(button(phone,"Take control")).toBeVisible();
  const next=[...route.links].find(l=>l.kind==="viewer" && l!==view)!;
  next.hub.send(JSON.stringify({cols:10,rows:5}));
  await expect.poll(()=>forbidden).toBe(2);
  await expect(button(phone,"Take control")).toBeVisible();
  await phone.evaluate(()=>document.dispatchEvent(new Event("freeze")));
  await expect(button(phone,"Retry now")).toBeVisible();
  await phone.evaluate(()=>document.dispatchEvent(new Event("resume")));
  await expect(button(phone,"Take control")).toBeVisible();
  expect(r.facts()).toMatchObject({pid:size.pid,cols:size.cols,rows:size.rows});
  expect(await r.bytes()).toBe("");
  await button(phone,"Take control").click();
  await expect(button(phone,"Enter")).toBeEnabled();
  await expect.poll(()=>r.facts().cols).toBeLessThan(size.cols);
  await r.input(phone).focus();
  await phone.keyboard.type("new");
  await expect.poll(r.bytes).toBe("new");
  await phone.reload();
  await expect(button(phone,"Take control")).toBeVisible();
  await expect(phone.getByRole("button",{name:/READY/})).toBeVisible();
  expect(await r.bytes()).toBe("new");
  await phone.close();
  await button(page,"Detach").click();
  r.kill();
});

test("B09 · hub refuses a five-second delayed batch, duplicate sequence and trailing Enter",async({page,context})=>{
  const r=recorder();
  const route=await proxy(page);
  const held:string[]=[];
  let hold="X", rejected=0;
  route.fromBrowser=(link,data)=>{
    const packet=json(data);
    if(hold && link.kind==="viewer" && packet.batch && (held.length || packet.data===hold)) {
      held.push(String(data));return false;
    }
    return true;
  };
  route.fromHub=(_,data)=>{if(json(data).error?.includes("Input interrupted")) rejected++;return true;};
  await r.attach(page);
  await r.input(page).focus();
  await page.keyboard.type("X");
  await button(page,"Enter").click();
  await expect.poll(()=>held.map(v=>json(v).data).filter(Boolean)).toEqual(["X","\r"]);
  const view=[...route.links].find(l=>l.kind==="viewer")!;
  const start=Date.now();
  await expect.poll(()=>Date.now()-start,{intervals:[5000]}).toBeGreaterThanOrEqual(5000);
  for (const frame of held) view.hub.send(frame);
  await expect.poll(()=>rejected).toBe(1);
  await expect(page.getByText(/Input interrupted/)).toBeVisible();
  await expect(button(page,"Take control")).toBeVisible();
  expect(await r.bytes()).toBe("");
  console.log("alpha stale rejection ms",Date.now()-start);
  held.length=0;
  hold="y";
  await button(page,"Take control").click();
  await expect(button(page,"Enter")).toBeEnabled();
  await r.input(page).focus();
  await page.keyboard.type("y");
  await expect.poll(()=>held.length).toBeGreaterThan(0);
  hold="";
  const current=[...route.links].find(l=>l.kind==="viewer")!;
  current.hub.send(held[0]);
  await expect.poll(r.bytes).toBe("y");
  current.hub.send(held[0]);
  await expect.poll(()=>rejected).toBe(2);
  await expect(button(page,"Take control")).toBeVisible();
  expect(await r.bytes()).toBe("y");
  if(process.platform==="linux") {
    // Fill the PTY, not the network. Enter reaches the hub in time but expires behind the paste.
    await button(page,"Take control").click();
    await expect(button(page,"Enter")).toBeEnabled();
    await context.grantPermissions(["clipboard-read","clipboard-write"],{origin:lab().url});
    await page.evaluate(()=>navigator.clipboard.writeText("x".repeat(60000)));
    await r.input(page).focus();
    let sent="",ticks=0;
    route.fromBrowser=(_,data)=>{sent+=json(data).data||"";return true;};
    route.fromHub=(_,data)=>{
      const frame=json(data);
      if(frame.error?.includes("Input interrupted")) rejected++;
      if(sent.endsWith("\r") && frame.token) ticks++;
      return true;
    };
    await control("viewer","stop");
    try {
      await page.keyboard.press("Control+Shift+v");
      await expect.poll(()=>sent.length).toBe(60000);
      await button(page,"Enter").click();
      await expect.poll(()=>ticks).toBeGreaterThanOrEqual(3);
      expect(rejected).toBe(2);
    } finally {await control("viewer","resume");}
    await expect.poll(()=>rejected).toBe(3);
    await expect(button(page,"Take control")).toBeVisible();
    await expect(page.getByText(/Input interrupted/)).toBeVisible();
    expect(await r.bytes()).toMatch(/^yx+$/);
  }
  r.kill();
});

test("B09 · browser refuses an expired token before transmission and explains it in Observe",async({page})=>{
  await page.clock.install();
  const r=recorder();
  const route=await proxy(page);
  await r.attach(page);
  await r.input(page).focus();
  let sent=0;
  route.fromBrowser=(_,data)=>{if(json(data).data) sent++;return true;};
  route.fromHub=(_,data)=>{const v=json(data);return !v.token || v.observe;};
  await page.clock.pauseAt(Date.now()+500);
  await page.clock.setSystemTime(Date.now()+5000);
  await page.keyboard.press("Enter");
  await page.clock.resume();
  await expect(button(page,"Take control")).toBeVisible();
  await expect(page.getByText(/Input interrupted/)).toBeVisible();
  expect(sent).toBe(0);
  expect(await r.bytes()).toBe("");
  await shot(page,"interrupted");
  route.fromHub=()=>true;
  await button(page,"Take control").click();
  await expect(button(page,"Enter")).toBeEnabled();
  await expect(page.getByText(/Input interrupted/)).toHaveCount(0);
  r.kill();
});

for(const outage of [5000,60000]) test("B08 · restore Observe after socket loss "+outage+" ms without replay",async({page})=>{
  test.setTimeout(120000);
  const r=recorder();
  const route=await proxy(page);
  await r.attach(page);
  const {pid}=r.facts();
  await r.input(page).focus();
  await page.keyboard.type("once");
  await expect.poll(r.bytes).toBe("once");
  const start=Date.now();
  route.interrupt(outage);
  let repaint="";
  route.fromHub=(link,data)=>{
    if(link.kind==="viewer" && Buffer.isBuffer(data)) repaint+=data.toString();
    return true;
  };
  await expect(button(page,"Retry now")).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(button(page,"Take control")).toBeVisible({timeout:outage+30000});
  await expect(page.getByRole("button",{name:/READY/})).toBeVisible().catch(error=>{
    const {cols,rows}=r.facts();
    const {text}=hc(r.machine,["read",r.terminal,"--lines","0"]);
    console.log("Missing READY",{cols,rows,core:text.includes("READY"),viewer:repaint.includes("READY"),length:repaint.length});
    throw error;
  });
  const restored=Date.now()-route.until;
  console.log("alpha disconnected / attempts / restored ms",outage,route.refused,restored);
  expect(route.refused).toBeGreaterThan(0);
  expect(restored).toBeLessThan(30000);
  expect(Date.now()-start).toBeGreaterThanOrEqual(outage);
  expect(await r.bytes()).toBe("once");
  expect(r.facts().pid).toBe(pid);
  r.kill();
});

test("B08 · silent control failure and tab isolation",async({page})=>{
  const r=recorder();
  const second=recorder("bravo");
  const route=await proxy(page);
  let viewing="";
  route.fromBrowser=(_,frame)=>{
    const request=json(frame);
    if(request.kind==="viewer") viewing=request.target.endpoint+"/"+request.terminal;
    return true;
  };
  await r.attach(page);
  const alpha=viewing;
  await tab(page,"Programs").click();
  await page.getByRole("combobox",{name:"Target machine"}).click();
  await page.getByRole("option",{name:"bravo",exact:true}).click();
  await field(page,"Search programs and labels").fill(second.name);
  await button(page,"Attach").click();
  await expect(button(page,"Enter")).toBeEnabled();
  await second.input(page).focus();
  await page.keyboard.type("other");
  await expect.poll(second.bytes).toBe("other");
  const bravo=viewing;
  expect(bravo).not.toBe(alpha);
  await button(page,"alpha/"+r.terminal).click();
  await expect(button(page,"Take control")).toBeVisible();
  await page.reload();
  await expect(button(page,"Take control")).toBeVisible();
  expect(viewing).toBe(alpha);
  const control=[...route.links].filter(l=>l.kind==="control").at(-1)!;
  const start=Date.now();
  let dropped=0, heartbeats=0;
  route.fromHub=(link,frame)=>{
    if(link!==control) return true;
    if(frame==="pong") heartbeats++;
    dropped++;
    return false;
  };
  await expect.poll(()=>button(page,"Retry now").isVisible(),{intervals:[100],timeout:22000}).toBe(true);
  const elapsed=Date.now()-start;
  expect(elapsed).toBeLessThan(21500);
  expect(heartbeats).toBeGreaterThan(0);
  expect(dropped).toBeGreaterThan(1);
  await expect(button(page,"Take control")).toBeVisible();
  console.log("alpha silent control elapsed ms / packets dropped",elapsed,dropped);
  await button(page,"Detach").click();
  await expect.poll(()=>viewing).toBe(bravo);
  await expect(button(page,"Take control")).toBeVisible();
  await expect(page.getByText("bravo/"+second.terminal,{exact:true}).first()).toBeVisible();
  expect(await r.bytes()).toBe("");
  expect(await second.bytes()).toBe("other");
  r.kill();second.kill();
});
