import { cleanup, signal, Text, View } from "nsh";
import { address, id, message, type Line, type TerminalRecord, type Workspace } from "./control";
import type { Attach } from "./Programs";
import { Action, Modal, Notice } from "./ui";

type Release = { version: string; changed: boolean };
type Result = { herdrd: Release; hc: Release; restart: string };

export function Update(props: {
  peer?: { line: Line; client: Workspace; attach: Attach };
  refresh: () => void;
}) {
  const open = signal(false);
  const busy = signal(false);
  const error = signal("");
  const note = signal("");
  const terminal = signal("");
  const available = () => !props.peer || props.peer.client.connected(props.peer.line.target);
  let operation = "";
  cleanup(() => { if (busy() && operation) props.peer?.client.track(operation); });

  async function update() {
    if (busy() || !available()) return;
    error.set("");
    note.set("");
    terminal.set("");
    busy.set(true);
    try {
      if (props.peer) {
        operation = id();
        const row = await props.peer.client.call<TerminalRecord>("update", props.peer.line.target, {}, operation);
        terminal.set(address(row));
        note.set("Update requested in " + row.address + ". Read the terminal for the result.");
      } else {
        const response = await fetch("/dashboard/api/update", {
          method: "POST", headers: { "Content-Type": "application/json" }, body: "{}", redirect: "error",
        }).catch(() => { throw Error("Connection lost. Check the running version before updating again."); });
        if (response.status === 401 || response.status === 403) throw Error("Access expired. Sign in again.");
        if (!response.ok) throw Error((await response.json()).error || "Check the server logs.");
        const result = await response.json() as Result;
        const versions = "herdrd " + result.herdrd.version + " and hc " + result.hc.version;
        note.set(result.herdrd.changed ? "Installed " + versions + ". " + result.restart + "." :
          result.hc.changed ? "Installed hc " + result.hc.version + ". herdrd is current." : versions + " are current.");
      }
    } catch (e) {
      error.set(message(e));
    } finally {
      open.set(false);
      busy.set(false);
      props.refresh();
    }
  }

  return <View class="items-start gap-2">
    <Action label={props.peer ? "Update machine" : "Update server"} icon="download"
      disabled={!available()} busy={busy()} run={() => open.set(true)} />
    <Notice text={note()} error={error()} />
    {terminal() && props.peer && <Action label="View update output" disabled={!available()}
      run={() => props.peer!.attach(props.peer!.line, terminal(), true)} />}
    {open() && <Modal title={"Update " + (props.peer?.line.name || "this server") + "?"} busy={busy()} close={() => open.set(false)}>
      <Text class="text-sm leading-5 text-foreground">
        Install the latest stable herdrd and hc on this machine only. Services may restart and connections may drop briefly.
      </Text>
      <Action label={busy() ? "Updating…" : "Update herdrd and hc"} kind="primary" busy={busy()} disabled={!available()} run={update} />
    </Modal>}
  </View>;
}
