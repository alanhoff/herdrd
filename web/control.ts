import { cleanup, signal } from "nsh";
import { randomUUID } from "crypto";
import { page, pageEvents, type Source } from "./browser";

export type Target = { endpoint: string; core: string; generation: number };
export type Line = { name: string; target: Target; version: string; host: string; persistent?: boolean; local?: boolean; state: string; why?: string };
export type TerminalRecord = {
  address: string; created_ms: number; finished_ms?: number; name?: string; title?: string;
  argv: string[]; cwd: string; cols: number; rows: number; state: "live" | "finished"; pid?: number; keep: boolean;
  reason?: string; parent?: string; labels: Record<string, string>; template?: string; turn: number;
  exit_code?: number; signal?: number; foreground?: { name: string; cwd: string; pid: number; argv: string[] };
  status?: { state: string; kind?: string; title?: string; msg?: string; progress?: number };
  reported?: boolean; first_message?: { sent: boolean; reason?: string };
};
export type News = { seq: number; type: string; status?: string; address?: string; target?: Target; code?: number; turn?: number; when: number;
  labels?:Record<string,string>;title?:string;facts?:News[] };
export type TabRef = { target: Target; terminal: string };
export type Pending = { id: string; target: Target; action: string };
export type Outcome = Pending & { note?: string; result?: unknown; settled?: boolean };
export type Screen = { text: string; complete: boolean; how: string; why?: string };
type Callback = { resolve: (answer: unknown) => void; reject: (error: Error) => void; pending?: Pending };
type Reply = { id: string; pending?: boolean; uncertain?: boolean; result?: unknown; error?: string; end?: boolean };
export class Uncertain extends Error {}
const waiting = Error("Still running. Check again shortly.");
export const id = () => randomUUID().replaceAll("-", "");
export const message = (e: unknown) => e instanceof Error ? e.message : String(e);
export const same = (a: Target, b: Target) => a.endpoint === b.endpoint && a.core === b.core;
export const address = (record: TerminalRecord) => record.address.split("/").pop()!;
export const title = (r: TerminalRecord) => r.name || r.title || r.foreground?.name || r.template || r.argv[0] || "Shell";
export const retryDelay = (attempt: number) => Math.min(15000, 500 * 2 ** Math.min(attempt, 5) * (0.8 + Math.random() * 0.4));
const effects = new Set(["run", "update", "exec", "send", "keys", "interrupt", "kill", "remove", "keep", "label", "put", "edit", "overwrite", "save", "connect", "file.rename", "file.delete", "file.mkdir", "transfer.begin", "transfer.cancel", "transfer.resume", "transfer.pause"]);

export function workspace(origin: string, hub:string, refresh: () => void, blocked: (line: Line) => boolean, restored:()=>void) {
  const workspaceId = id();
  const url = new URL("/dashboard/api/stream", origin);
  url.protocol = "wss:";
  const lines = signal<Line[]>([]);
  const online = signal(false);
  const problem = signal("");
  const unknown = signal<Outcome[]>([]);
  const programs = new Map<string,TerminalRecord[]>();
  const news = signal<News[]>([]);
  const alerts=signal(false);
  const watching=signal(false);
  const known=new Map<string,News>();
  const eventKey=(n:News)=>n.target!.endpoint+"/"+n.target!.core+"/"+n.address;
  const received = signal(0);
  const tabs = signal<TabRef[]>([]);
  const currentTab = signal("");
  const epoch = signal(0);
  const paused = signal(false);
  const pending = new Map<string, Callback>();
  const saved = new Map<string, Pending>();
  const listeners = new Set<(items: Source[]) => void>();
  let socket: WebSocket | undefined;
  let feed: WebSocket | undefined;
  let stopped = false;
  let attempts = 0;
  let scheduled: ReturnType<typeof setTimeout> | undefined;
  let last = 0;
  let hb = 0;
  let refreshing = false;
  let active = false;
  let stored = false;
  let feedClock = 0;
  let feedAttempt = 0;
  let nextFeed = 0;
  const stream = () => {
    const ws = new WebSocket(url.href);
    ws.binaryType = "arraybuffer";
    return ws;
  };
  const find = (target: Target) => lines().find(l => same(l.target, target));
  const connected = (target: Target) => online() && find(target)?.state === "connected";
  const attached = (target: Target, terminal: string) => tabs().some(tab => same(tab.target, target) && tab.terminal === terminal);
  function remember() {
    if (stopped || !stored) return;
    const value = JSON.stringify({ hub, tabs: tabs(), currentTab: currentTab(), pending: Array.from(saved.values()) });
    void page("store", { value }).catch(() => {});
  }
  function setTabs(value: TabRef[]) { tabs.set(value); remember(); }
  function selectTab(key:string) { currentTab.set(key); remember(); }

  function forget(id: string) {
    saved.delete(id);
    if (unknown().some(o => o.id === id)) unknown.set(unknown().filter(o => o.id !== id));
    remember();
  }
  function track(operation: string) {
    const item = saved.get(operation);
    if (item && !unknown().some(o=>o.id===operation)) unknown.set([...unknown(),item]);
  }
  function call<T>(action: string, target?: Target, params: object = {}, operation = id()): Promise<T> {
    const ws = socket;
    if (!active || !ws || ws.readyState !== 1 || paused()) return Promise.reject(Error("Disconnected. Reconnect before sending."));
    if (pending.has(operation)) return Promise.reject(Error("Operation is already pending"));
    const mutation = target && effects.has(action) ? { id: operation, action, target } : undefined;
    return new Promise((resolve, reject) => {
      pending.set(operation, { resolve: v => resolve(v as T), reject, pending: mutation });
      if (mutation) { saved.set(operation, mutation); remember(); }
      try {
        ws.send(JSON.stringify({ id: operation, action, target, params, workspace:workspaceId }));
      } catch (e) {
        pending.delete(operation);
        if (mutation) forget(operation);
        reject(e);
      }
    });
  }
  function receive(reply: Reply) {
    const task = pending.get(reply.id);
    if (!task) return;
    if (reply.pending && task.pending) return;
    pending.delete(reply.id);
    if (reply.pending) { task.reject(waiting); return; }
    if (task.pending) {
      if (reply.uncertain || unknown().some(o=>o.id===reply.id)) track(reply.id);
      else forget(reply.id);
    }
    if (reply.uncertain) task.reject(new Uncertain(reply.error));
    else if (reply.error) task.reject(Error(reply.error));
    else task.resolve(reply.result);
  }
  const checking = new Set<string>();
  async function reconcile(item: Outcome) {
    const line = find(item.target);
    if (!line || line.state !== "connected" || item.settled || checking.has(item.id) || pending.has(item.id)) return;
    checking.add(item.id);
    const show = (note:string, settled = false, result?:unknown) => {
      if (online() && find(item.target)?.target.generation === line.target.generation)
        unknown.set(unknown().map(o => o.id === item.id ? {...o,note,settled,result} : o));
    };
    try {
      const result = await call<TerminalRecord>("receipt",line.target,{},item.id);
      if ((item.action === "run" || item.action === "update") && result.reason === "spawn_pending") throw new Uncertain();
      show("Receipt recovered",true,result);
    } catch(e) {
      if (e === waiting) show("Waiting for the result");
      else if ((item.action === "run" || item.action === "update") && e instanceof Uncertain) {
        try {
          const list = await call<TerminalRecord[]>("list",line.target);
          const matches = list.filter(t => t.labels?.herdrd_op === item.id);
          if (matches.length === 1 && matches[0].reason !== "spawn_pending") show("Launch found",true,matches[0]);
          else if (matches.length === 1) show("Start pending. Waiting for the program.");
          else show("Outcome unknown. Inspect Programs before starting again.");
        } catch { show("Waiting for a fresh program list"); }
      } else if (e instanceof Uncertain) {
        show(["send","keys","interrupt","kill"].includes(item.action) ? "May have been delivered. Inspect the screen." : "Outcome unknown. Check the machine.",true);
      } else show(message(e),true);
    } finally { checking.delete(item.id); }
  }
  function restrict() {
    const denied = lines().filter(blocked);
    if (!denied.length) return;
    const allowed = (t:Target) => !denied.some(l => same(l.target,t));
    for (const line of denied) programs.delete(line.target.endpoint);
    lines.set(lines().filter(l=>allowed(l.target)));
    setTabs(tabs().filter(t=>allowed(t.target)));
    news.set(news().filter(e=>!e.target || allowed(e.target)));
    for(const [k,v] of known) if(v.target && !allowed(v.target)) known.delete(k);
    for (const v of saved.values()) if (!allowed(v.target)) forget(v.id);
  }
  async function targets() {
    if (refreshing || socket?.readyState !== 1) return;
    refreshing = true;
    const current = socket;
    try {
      const next = await call<Line[]>("targets");
      if (current !== socket) return;
      for (const previous of lines()) {
        const replacement = next.find(n => n.target.endpoint === previous.target.endpoint || n.name===previous.name);
        if (!replacement) next.push({...previous,state:"stale",why:"No current core connection."});
        else if (!same(previous.target,replacement.target)) {
          programs.delete(previous.target.endpoint);
          setTabs(tabs().filter(t=> !same(t.target,previous.target)));
          news.set(news().filter(e=> !e.target || !same(e.target,previous.target)));
          for (const item of saved.values()) if (same(previous.target,item.target)) forget(item.id);
        }
      }
      if (JSON.stringify(next) !== JSON.stringify(lines())) lines.set(next);
      restrict();
      online.set(true);
      problem.set("");
      attempts = 0;
      for (const item of unknown()) void reconcile(item);
      if (!feed && Date.now() >= nextFeed) subscribe();
    } catch (e) {
      if (current === socket) disconnect(message(e));
    } finally { refreshing = false; }
  }
  function subscribe() {
    const events = stream();
    feed = events;
    feedClock = Date.now();
    let seq = -1;
    events.onopen = () => events.send('{"kind":"events"}');
    events.onmessage = e => {
      if (feed !== events || typeof e.data !== "string") return;
      feedClock = Date.now();
      if (e.data === "pong") return;
      const item = JSON.parse(e.data) as News;
      if (item.type === "sync" || item.type === "missed") {
        seq = item.seq;
        feedAttempt = 0;
        watching.set(true);
        known.clear();
        for(const fact of item.facts || []) known.set(eventKey(fact),fact);
        delete item.facts;
      } else if (item.seq > seq) seq = item.seq;
      else return;
      if (item.target && item.address) {
        const key=eventKey(item);
        const previous=known.get(key);
        item.labels??=previous?.labels;
        if (item.type==="removed") known.delete(key);
        else {
          if(!["status","turn","restarted","created","finished","lost"].includes(item.type)) item.status=previous?.status;
          if(alerts() && connected(item.target)) {
            const state=item.status;
            const reason=item.type==="finished" && !["done","error"].includes(previous?.status||"") ?
              (item.code===0?"finished":"ended") :
              item.type==="status" && state && state!==previous?.status && ["done","blocked","error"].includes(state) ? state:"";
            if(reason) void page("notify",{title:find(item.target)!.name+"/"+item.address.split("/").at(-1)+" · "+reason}).catch(()=>alerts.set(false));
          }
          known.set(key,item);
        }
      }
      if (item.type !== "sync") {
        const latest=news().filter(n=>item.type!=="created" || n.type!=="created" || n.address!==item.address ||
          n.target?.endpoint!==item.target?.endpoint || n.target?.core!==item.target?.core);
        news.set([{...item,when:Date.now()},...latest].slice(0,200));
      }
      received.update(n => n + 1);
    };
    events.onclose = () => {
      if (feed !== events) return;
      feed = undefined;
      watching.set(false);
      nextFeed = Date.now() + retryDelay(feedAttempt++);
      news.set([{ seq, type: "disconnected", when: Date.now() }, ...news()].slice(0, 200));
    };
  }
  function disconnect(reason: string, retry = true) {
    const old = socket;
    socket = undefined;
    old?.close();
    if (watching()) news.set([{seq:-1,type:"disconnected",when:Date.now()},...news()].slice(0,200));
    watching.set(false);
    feed?.close();
    feed = undefined;
    if (scheduled) clearTimeout(scheduled);
    online.set(false);
    epoch.update(n => n + 1);
    for (const task of pending.values()) task.reject(task.pending ? new Uncertain("Outcome unknown. Check the receipt before trying again.") : Error(reason));
    pending.clear();
    for (const op of saved.keys()) track(op);
    problem.set(reason);
    if (retry && active && !stopped && !paused()) scheduled = setTimeout(connect, retryDelay(attempts++));
  }
  function connect() {
    if (stopped || !active || paused() || socket) return;
    last = hb = Date.now();
    const ws = stream();
    socket = ws;
    let fragments = "";
    const decoder = new TextDecoder();
    ws.onopen = () => {
      if (ws !== socket) return;
      ws.send('{"kind":"control"}');
      void targets();
    };
    ws.onmessage = event => {
      if (ws !== socket) return;
      last = Date.now();
      if (event.data === "pong") return;
      if (typeof event.data !== "string") {
        if (event.data instanceof ArrayBuffer) fragments += decoder.decode(new Uint8Array(event.data), { stream: true });
        return;
      }
      const answer = JSON.parse(event.data) as Reply;
      if (answer.end) {
        receive(JSON.parse(fragments + decoder.decode()));
        fragments = "";
      } else receive(answer);
    };
    ws.onclose = () => {
      if (socket !== ws) return;
      disconnect("Reconnecting to the hub…");
      refresh();
    };
  }
  function retry() {
    if (!active || stopped) return;
    paused.set(false);
    disconnect("Reconnecting…", false);
    connect();
  }
  function enable(value: boolean) {
    if (active === value) return;
    active = value;
    if (active) connect();
    else {
      disconnect("Requires an active named hub", false);
      lines.set([]);
      news.set([]);
      known.clear();
      setTabs([]);
    }
  }
  async function restore() {
    try {
      const previous = await page<string | null>("state");
      if (previous && !stopped) {
        const state = JSON.parse(previous) as { hub:string; tabs: TabRef[]; currentTab:string; pending: Pending[] };
        if (state.hub === hub) {
          tabs.set(state.tabs || []);
          currentTab.set(state.currentTab);
          if (tabs().length) restored();
          for (const item of state.pending || []) saved.set(item.id,item);
          unknown.set(Array.from(saved.values()));
        }
      }
    } catch { /* Session storage may be disabled. */ }
    stored = true;
  }
  void restore();
  const pulse = setInterval(() => {
    const now = Date.now();
    if (socket && now - last >= 20000) disconnect("Lost contact with the hub. Reconnecting…");
    if (now - hb >= 10000) {
      hb = now;
      if (socket?.readyState === 1) socket.send("ping");
      if (feed?.readyState === 1) feed.send("ping");
      if (feed && now - feedClock >= 20000) feed.close();
    }
  }, 500);
  const poll = setInterval(() => { void targets(); }, 3000);
  const pageTimer = setInterval(() => {
    for (const event of pageEvents()) {
      if (event.type === "drop") {
        for (const listener of listeners) listener(event.files);
      } else if (event.type === "pause") {
        paused.set(true);
        disconnect("Paused while the page is inactive", false);
      } else if (paused()) { refresh(); retry(); }
    }
  }, 150);
  function drop(fn: (files: Source[]) => void) {
    listeners.add(fn);
    void page("drop", { active: true });
    cleanup(() => {
      listeners.delete(fn);
      void page("drop", { active: listeners.size > 0 });
    });
  }
  cleanup(() => {
    stopped = true;
    disconnect("Signed out", false);
    for (const timer of [pulse, poll, pageTimer]) clearInterval(timer);
  });
  return { lines, online, problem, unknown, news, received, epoch, paused, tabs, setTabs, currentTab, selectTab, find, call, stream,
    workspaceId, enable, retry, drop, forget, targets, track, restrict, programs, connected, attached, alerts, watching };
}

export type Workspace = ReturnType<typeof workspace>;
