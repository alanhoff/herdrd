// This module runs in the page, not the TSX sandbox. Only handles cross turns.
const sources = new Map();
const events = [];
let storage = "herdrd";
const sessionKey = () => storage + ".workspace";
const limit = 1024 * 1024;
const remember = file => {
    const id = crypto.randomUUID();
    sources.set(id, file);
    return { id, name: file.name, size: file.size, modified: file.lastModified };
};

let accepting = false;
let change = 0;
for (const type of ["offline", "online", "pageshow", "pagehide", "freeze", "resume", "visibilitychange"]) {
    const target = ["visibilitychange", "freeze", "resume"].includes(type) ? document : window;
    target.addEventListener(type, () => {
        const paused = type === "pagehide" || type === "freeze" || document.hidden || !navigator.onLine;
        events.push({ type: paused ? "pause" : "wake", generation: ++change });
    });
}
for (const type of ["dragover", "drop"]) {
    window.addEventListener(type, e => {
        if (!e.dataTransfer?.types.includes("Files")) return;
        e.preventDefault();
        e.stopImmediatePropagation();
        e.dataTransfer.dropEffect = accepting ? "copy" : "none";
        if (type === "drop" && accepting) {
            events.push({ type: "drop", files: Array.from(e.dataTransfer.files, remember) });
        }
    }, true);
}

export function browser_events() {
    return events.length ? JSON.stringify(events.splice(0)) : "";
}

export async function file_slice(id, offset, length) {
    const file = sources.get(id);
    if (!file || offset < 0 || length > limit || offset + length > file.size) throw "Select the original file again.";
    try {
        return new Uint8Array(await file.slice(offset, offset + length).arrayBuffer());
    } catch {
        throw "The selected file changed or is no longer available.";
    }
}

function pick() {
    const input = document.createElement("input");
    input.type = "file";
    input.multiple = true;
    return new Promise(resolve => {
        input.oncancel = () => resolve([]);
        input.onchange = () => resolve(Array.from(input.files, remember));
        input.click();
    });
}

// Sync access handles can flush each range without copying the whole partial
// file on every commit. They are available only in dedicated workers.
function storageWorker() {
    const open = new Map();
    self.onmessage = async ({ data: { n, action, id, offset, bytes, digest, size, storage } }) => {
        try {
            const root = await navigator.storage.getDirectory();
            const dir = await root.getDirectoryHandle(storage, { create: true });
            if (action === "expire") {
                for await (const [name, item] of dir) {
                    if (item.kind !== "file" || open.has(name) || !/^[a-f0-9]{32}$/.test(name)) continue;
                    if (Date.now() - (await item.getFile()).lastModified > 7 * 86400000) await dir.removeEntry(name);
                }
                self.postMessage({ n, result: true });
                return;
            }
            if (!/^[a-f0-9]{32}$/.test(id)) throw Error("Invalid transfer ID");
            let file = open.get(id);
            let result = null;
            if (action === "prepare") {
                if (!file) {
                    const entry = await dir.getFileHandle(id, { create: offset === 0 });
                    file = await entry.createSyncAccessHandle();
                    open.set(id, file);
                }
                if (file.getSize() < offset) throw Error("The partial download is missing. Start again.");
                if (file.getSize() !== offset) file.truncate(offset);
                file.flush();
                result = file.getSize();
            } else if (action === "write" || action === "verify") {
                if (!file || size > 1048576 || !Number.isSafeInteger(offset) || offset < 0) throw Error("Download not open");
                if (action === "write") {
                    if (file.getSize() !== offset || bytes.length !== size || file.write(bytes, { at: offset }) !== size)
                        throw Error("Could not write a complete range.");
                    file.flush();
                }
                const saved = new Uint8Array(size);
                if (file.read(saved, { at: offset }) !== size) throw Error("Incomplete range");
                const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", saved));
                result = Array.from(hash, b => b.toString(16).padStart(2, "0")).join("");
                if (result !== digest) throw Error("Saved bytes do not match.");
            } else {
                file?.close();
                open.delete(id);
                if (action === "discard") await dir.removeEntry(id);
            }
            self.postMessage({ n, result });
        } catch (e) {
            self.postMessage({ n, error: e.message || "Disk-backed downloads are unavailable." });
        }
    };
}

let worker;
let next = 0;
const pending = new Map();
function disk(options) {
    if (!worker) {
        const url = URL.createObjectURL(new Blob(["(", storageWorker.toString(), ")()"], { type: "text/javascript" }));
        worker = new Worker(url);
        URL.revokeObjectURL(url);
        worker.onmessage = ({ data }) => {
            const task = pending.get(data.n);
            pending.delete(data.n);
            if (data.error) task.reject(data.error);
            else task.resolve(data.result);
        };
        worker.onerror = () => {
            for (const task of pending.values()) task.reject("Could not open browser storage.");
            pending.clear();
            worker.terminate();
            worker = null;
        };
    }
    return new Promise((resolve, reject) => {
        const n = ++next;
        pending.set(n, { resolve, reject });
        worker.postMessage({ ...options, n, storage });
    });
}

async function call(action, opts, bytes) {
    switch (action) {
        case "origin": return location.origin;
        case "operator":
            storage = opts.id ? "herdrd." + opts.id : "herdrd";
            return true;
        case "state": return sessionStorage.getItem(sessionKey());
        case "store": sessionStorage.setItem(sessionKey(), opts.value); return true;
        case "reset":
            sources.clear();
            accepting = false;
            if (worker) { worker.terminate(); worker = null; }
            for (const task of pending.values()) task.reject("Signed out");
            pending.clear();
            sessionStorage.removeItem(sessionKey());
            return true;
        case "drop": accepting = opts.active; return true;
        case "pick": return pick();
        case "draft": return remember(new File([bytes], opts.name, { type: "text/plain" }));
        case "release": sources.delete(opts.id); return true;
        case "digest": {
            const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
            return Array.from(hash, b => b.toString(16).padStart(2, "0")).join("");
        }
        case "prepare":
            if (!navigator.storage?.getDirectory || !globalThis.Worker) throw Error("This browser cannot save large files.");
            const { quota, usage } = await navigator.storage.estimate();
            if (quota && quota - usage < opts.size - opts.offset) throw Error("Not enough browser storage.");
            return disk({ ...opts, action });
        case "expire": case "write": case "verify": case "discard": case "close":
            return disk({ ...opts, action, bytes });
        case "save": {
            await disk({ action: "close", id: opts.id });
            const dir = await (await navigator.storage.getDirectory()).getDirectoryHandle(storage);
            const file = await (await dir.getFileHandle(opts.id)).getFile();
            if (file.size !== opts.size) throw Error("Incomplete download.");
            const a = document.createElement("a");
            a.href = URL.createObjectURL(file);
            a.download = opts.name;
            document.body.append(a);
            a.click();
            a.remove();
            setTimeout(() => URL.revokeObjectURL(a.href), 60000);
            return true;
        }
        case "notifications":
            return globalThis.Notification ? Notification.requestPermission() : "unavailable";
        case "notify":
            if (globalThis.Notification?.permission === "granted") new Notification(opts.title);
            return true;
        default: throw Error("Unknown browser operation.");
    }
}

export async function browser_call(action, options, data) {
    try {
        return JSON.stringify(await call(action, JSON.parse(options), data));
    } catch (e) {
        throw String(e.message || e);
    }
}
