import { cleanup, effect, keymap, Scroll, signal, Text, token, untracked, View, windowSize } from "nsh";
import { Terminal, type TerminalRef } from "nsh/base";
import { id, message, retryDelay, type Screen, type Target, type Workspace, type TabRef, type TerminalRecord } from "./control";
import { Action, CopyButton, Field, formatBytes, Modal, Notice, Status } from "./ui";
import { page, slice, type Source } from "./browser";

const keys = [
  [["Esc","\x1b"],["Tab","\t"],["Ctrl+C","\x03"],["Ctrl+D","\x04"]],
  [["Left","D"],["Up","A"],["Down","B"],["Right","C"],["Enter","\r"]],
];

function put(client: Workspace, target: Target, terminal:string, file:Source) {
  const socket = client.stream();
  const operation = id();
  return new Promise<string>((resolve,reject)=>{
    const timeout = setTimeout(()=>socket.close(),120000);
    const finish = (error?:unknown) => {
      clearTimeout(timeout);
      socket.close();
      if (error) reject(error);
    };
    socket.onopen = ()=>socket.send(JSON.stringify({kind:"attachment",id:operation,workspace:client.workspaceId,
      target,terminal,name:file.name,size:file.size}));
    socket.onmessage = async event=>{
      try {
        const frame=JSON.parse(String(event.data));
        if(frame.error) throw Error(frame.error);
        if(frame.id!==operation) throw Error("Wrong attachment");
        if(frame.pending) return;
        if(frame.result) {
          if(frame.result.bytes!==file.size) throw Error("Incomplete file");
          resolve(frame.result.path);
          finish();return;
        }
        const bytes = await slice(file.id,frame.offset,frame.length);
        const digest=await page<string>("digest",{},bytes);
        socket.send(JSON.stringify({id:operation,offset:frame.offset,digest}));
        socket.send(bytes);
      } catch(e) { finish(e); }
    };
    socket.onclose=()=>{clearTimeout(timeout);reject(Error("Attachment interrupted. Outcome unknown."));};
  });
}

export function Viewer(props: { client: Workspace; tab: TabRef; active:boolean; interactive: ()=>boolean; detach: () => void }) {
  const client = props.client;
  const tab = props.tab;
  const line = () => client.find(tab.target);
  const label = () => (line()?.name || tab.target.endpoint.slice(0,8)) + "/" + tab.terminal;
  const state = signal("Connecting");
  const info = signal("");
  const error = signal("");
  // Reserve the key bar before measuring the PTY. Only a live token enables input.
  const interactive = signal(false);
  const control = signal(false);
  const observed = signal<{cols:number;rows:number}>();
  const compact = () => windowSize().width < 480;
  const fontSize = () => compact() ? 12 : 14;
  const lineHeight = () => compact() ? 16 : 20;
  const history = signal<string>();
  const query = signal("");
  const incomplete = signal("");
  const attachment = signal<Source>();
  const sent = signal("");
  const busy = signal(false);
  const release = (file?:Source) => { if(file) void page("release",{id:file.id}); };
  function offer(files:Source[]) {
    if (!files.length) return;
    if (!control() || files.length!==1 || files[0].size>8_000_000 || busy()) {
      files.forEach(release);
      error.set("Take control and choose one file of up to 8 MB. Use Files for larger uploads.");
      return;
    }
    release(attachment());
    error.set("");
    attachment.set(files[0]);
  }
  async function upload() {
    const file=attachment();
    if(!file || busy() || !control()) return;
    busy.set(true);
    try { sent.set(await put(client,line()!.target,tab.terminal,file)); }
    catch(e) {error.set(message(e));}
    finally { busy.set(false);release(file);attachment.set(undefined); }
  }
  let terminal: TerminalRef | undefined;
  let cols = 0, rows = 0;
  let display = {cols:0,rows:0};
  let tokenValue = "", last = 0, batch = 0, generation = 0;
  let cursorMode = false, tail = "";
  let ws: WebSocket | undefined;
  let wait: ReturnType<typeof setTimeout> | undefined;
  let attempts = 0;
  let ended = false;
  let opening = false;
  let pid = 0;
  let visible = false;
  let closed = false;
  let round = 0;

  function stop() {
    round++;
    opening = false;
    const current = ws;
    ws = undefined;
    current?.close();
    tokenValue = "";
    control.set(false);
    if (wait) clearTimeout(wait);
    wait = undefined;
  }
  function lost(reason: string) {
    stop();
    if (closed || ended || !visible) return;
    if (/^(Input interrupted|Paste too large)/.test(reason)) error.set(reason);
    state.set("Reconnecting");
    info.set(reason + " Last screen: " + new Date().toLocaleTimeString());
    interactive.set(false);
    if (client.online() && line()?.state === "connected") {
      wait = setTimeout(() => { wait = undefined; void open(); },retryDelay(attempts++));
    }
  }
  function input(value: { data: string } | { cols: number; rows: number }) {
    if (!visible || !control() || !ws || ws.readyState !== 1) return;
    if (!tokenValue || Date.now() - last >= 2000 || ws.bufferedAmount > 65536 ||
        !client.online() || line()?.target.generation !== generation) {
      lost("Input interrupted. Inspect the screen."); return;
    }
    ws.send(JSON.stringify({ ...value, token: tokenValue, generation, batch: ++batch }));
  }
  async function open() {
    const machine = line();
    if (!visible || !machine || machine.state !== "connected" || !cols || !rows || !terminal || !client.online() || ws || opening || wait || closed || ended) return;
    opening = true;
    const attempt = ++round;
    state.set(attempts ? "Reconnecting" : "Connecting");
    try {
      const record = await client.call<TerminalRecord>("get",machine.target,{terminal:tab.terminal});
      if (attempt !== round) return;
      if (record.reason==="spawn_pending") {lost("Waiting for program start.");return;}
      if (record.state === "finished") {
        ended = true;
        interactive.set(false);
        state.set("Finished");
        info.set(record.exit_code != null ? "Exit " + record.exit_code : record.signal ? "Signal "+record.signal : record.reason || "Program ended");
        const screen = await client.call<Screen>("read",machine.target,{terminal:tab.terminal,lines:0});
        if (attempt===round && screen.text) { terminal.reset();terminal.write(screen.text.replaceAll("\n","\r\n")); }
        return;
      }
      if (!record.pid) { lost("Waiting for program recovery."); return; }
      const replaced = !!pid && record.pid!==pid;
      if(replaced) interactive.set(false);
      pid=record.pid;
      observed.set(interactive() ? undefined : {cols:record.cols,rows:record.rows});
      // Native Shell applies a larger grid asynchronously. A full repaint on the old grid scrolls away the first rows.
      if (!interactive() && (display.cols < record.cols || display.rows < record.rows)) return;
      const session = client.stream();
      ws = session;
      last = Date.now();
      const decoder = new TextDecoder();
      let initial: {cols:number;rows:number};
      cursorMode = false;
      tail = "";
      batch = 0;
      session.onopen = () => {
        if (ws !== session) return;
        initial = {cols,rows};
        session.send(JSON.stringify({kind:"viewer", workspace:client.workspaceId, target:machine.target, terminal:tab.terminal, observe:!interactive(), ...initial}));
      };
      session.onmessage = e => {
        if (ws !== session) return;
        if (e.data instanceof ArrayBuffer) {
          const data = decoder.decode(new Uint8Array(e.data), {stream:true});
          // hc sends probes before its full repaint. Don't clear the last screen for a probe.
          const sequences = tail + data;
          for (const match of sequences.matchAll(/\x1bc|\x1b\[\?([\d;]*)([hl])/g)) {
            if (!match[1] || match[1].split(";").includes("1")) cursorMode = match[2] === "h";
          }
          tail = sequences.match(/\x1b(?:\[\??[\d;]{0,80})?$/)?.[0] || "";
          terminal?.write(data);
          session.send(JSON.stringify({ack:e.data.byteLength}));
          return;
        }
        if (typeof e.data !== "string") return;
        const frame = JSON.parse(e.data);
        if (frame.error || frame.ended) {
          lost(frame.error || "Viewer disconnected.");
          return;
        }
        if (!frame.token) return;
        last = Date.now();
        const first = !tokenValue;
        tokenValue = frame.token;
        generation = frame.generation;
        session.send('{"ack":0}');
        if (!first) return;
        attempts = 0;
        control.set(!frame.observe);
        state.set(frame.observe ? "Observing" : "Interactive");
        info.set(replaced ? "New process in a recovered terminal: "+(record.foreground?.name || record.argv[0] || "shell") : "");
        if (!frame.observe) {
          if (initial.cols !== cols || initial.rows !== rows) input({cols,rows});
          setTimeout(() => { if (session === ws) terminal?.focus(); },0);
        }
      };
      session.onclose = () => { if (session === ws) lost("Connection closed."); };
    } catch (e) {
      if (attempt !== round) return;
      if (/not_found|revoked|denied/.test(message(e))) {
        ended = true;
        interactive.set(false);
        state.set("Unavailable");
        error.set(message(e));
      } else lost(message(e));
    } finally { if (round === attempt) opening = false; }
  }
  function resize(grid: {cols:number;rows:number}) {
    if (!grid.cols || !grid.rows) return;
    display = grid;
    if (observed()) { void open(); return; }
    if (cols === grid.cols && rows === grid.rows) return;
    cols = grid.cols;
    rows = grid.rows;
    if (control()) input(grid);
    else void open();
  }
  function takeControl() {
    stop();
    error.set("");
    interactive.set(true);
    observed.set(undefined);
    void open();
  }
  const shortcut = "ctrl+shift+space";
  effect(() => {
    if (props.active && control() && history()===undefined && !attachment() && !sent()) {
      cleanup(keymap.bind(shortcut,props.detach,{when:"always"}));
    }
  });
  effect(() => {
    const active = props.active;
    if(active) client.drop(offer);
    untracked(()=>{
      visible=active;
      if (!active) {
        stop();interactive.set(false);
        history.set(undefined);
        if(!busy()) {release(attachment());attachment.set(undefined);}
      } else {
        interactive.set(props.interactive() && !ended);
        void open();
      }
    });
  });
  effect(() => {
    const available = client.online() && line()?.state === "connected";
    const current = line()?.target.generation;
    untracked(() => {
      if(!visible) return;
      if (!available || (tokenValue && current !== generation)) {
        if (control() || ws || opening || state()!=="Reconnecting") lost("Machine unavailable.");
      }
      else void open();
    });
  });
  const clock = setInterval(() => {
    if (ws && Date.now() - last > (control() ? 2000 : 20000)) lost("Signal lost. Input stopped.");
  },250);
  cleanup(() => { closed = true; clearInterval(clock); stop(); });

  return <View class="flex-1 flex-col gap-2" style={{display:props.active?"flex":"none"}}>
    <View class="flex-row flex-wrap items-center justify-between gap-2">
      <View class="flex-row flex-wrap items-center gap-3">
        <Text class="shrink font-mono text-sm font-medium text-foreground" style={{ numberOfLines:1 }}>{label()}</Text>
        <Status label={state()} tone={control() ? "healthy" : state() === "Observing" ? "muted-foreground" : "warning"} />
      </View>
      <View class="flex-row flex-wrap items-center gap-1">
        {state() === "Observing" && <Action label="Take control" kind="primary" run={takeControl} />}
        {state() === "Reconnecting" && <Action label="Retry now" run={() => { stop(); client.retry(); }} />}
        {interactive() && <Action label="Send file" kind="quiet" disabled={!control() || busy()} run={()=>{void page<Source[]>("pick").then(offer).catch(e=>error.set(message(e)));}} />}
        <Action label="History" kind="quiet" run={async () => {incomplete.set("");history.set(await terminal?.text() || "");}} />
        <Action label="Detach" run={props.detach} />
        {interactive() && windowSize().width>=880 && <Text class="pl-1 text-xs text-muted-foreground">{keymap.label(shortcut)}</Text>}
      </View>
    </View>
    <Notice text={info()} error={error()} />
    <If when={attachment()}>{file=><Modal title={"Send file to "+label()} busy={busy()}
      close={()=>{release(file());attachment.set(undefined);}}>
      <Text class="text-foreground">{file().name+" · "+formatBytes(file().size)}</Text>
      <Notice text="Removed with this terminal. The path won’t be typed or submitted." />
      <Action label="Send temporary file" busy={busy()} kind="primary" run={upload} disabled={!control()} />
    </Modal>}</If>
    {sent() && props.active && <Modal title={"File on "+label()} close={()=>sent.set("")}>
      <View selectable><Text class="font-mono text-sm text-foreground">{sent()}</Text></View>
      <CopyButton label="Copy path" text={sent()} primary />
    </Modal>}
    <Scroll class="flex-1 rounded-lg border border-border bg-background focus-within:border-ring" contentClass="grow p-2">
      <Scroll horizontal class="grow" contentClass="grow" style={{minHeight:(observed()?.rows || 0)*lineHeight()}}>
        <Terminal ref={r => { terminal = r; void open(); }} class="grow"
          style={{minWidth:Math.ceil((observed()?.cols || 0)*fontSize()*0.68)}}
          accessibilityLabel={"Terminal " + label()} scrollback={3000} readOnly={!control()}
          palette={{foreground:token("foreground"),background:token("background")}}
          fontSize={fontSize()} lineHeight={lineHeight()}
          onResize={resize} onData={e => input({data:e.data})} />
      </Scroll>
    </Scroll>
    <If when={interactive()}>
      <View class="flex-row flex-wrap gap-1">
        {keys.map(row => <View class="flex-row gap-1">
          {row.map(([name, key]) => <Action label={name} disabled={!control()} run={() => {
            const data = /^[ABCD]$/.test(key) ? (cursorMode ? "\x1bO" : "\x1b[") + key : key;
            input({data});
            if (name === "Enter") terminal?.clearInput();
            terminal?.focus();
          }} />)}
        </View>)}
      </View>
    </If>
    <If when={history() !== undefined}>
      <Modal title={"History · " + label()} close={() => history.set(undefined)}>
        <Field label="Search loaded history" value={query()} set={query.set} />
        <Notice text={incomplete() || "Only the lines already loaded in this tab are shown."} />
        {(control() || state()==="Finished") && <View class="gap-1">
          {control() && <Text class="text-sm text-warning">Reading older history may scroll a full-screen program.</Text>}
          <Action label="Read 1,000 lines" busy={busy()} run={async ()=>{
            busy.set(true);
            try {
              const data=await client.call<Screen>("read",line()!.target,{terminal:tab.terminal,lines:1000});
              history.set(data.text);
              incomplete.set(data.complete ? "Retrieved history." : "History incomplete. "+(data.why || ""));
            } catch(e) {incomplete.set(message(e));}
            finally {busy.set(false);}
          }} />
        </View>}
        <View selectable><Text class="font-mono text-xs text-foreground">{(history() || "").split("\n")
          .filter(s => s.toLowerCase().includes(query().toLowerCase())).join("\n") || "No matching lines."}</Text></View>
      </Modal>
    </If>
  </View>;
}
