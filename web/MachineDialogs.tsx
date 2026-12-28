import { Scroll, signal, Text, View, windowSize, type InputRef } from "nsh";
import { Button, Dialog, Input, Tab, Tabs } from "nsh/base";
import type { Machine, Snapshot } from "./Dashboard";
import { CopyButton, field, ghost, machineStatus, primary, secondary, Status } from "./ui";

async function action(
  operation: "invite" | "revoke" | "ping",
  headers: Record<string, string>,
  signOut: () => void,
) {
  const response = await fetch(`/dashboard/api/${operation}`, { method: "POST", headers, redirect: "error" })
    .catch(()=>{throw Error(operation==="ping"?"Couldn’t reach the server.":"Outcome unknown. Check membership before trying again.");});
  if (response.status === 401) {
    signOut();
    throw new Error("Session expired. Sign in again.");
  }
  if (response.status === 503) throw new Error("Server is starting. Try again shortly.");
  const result = await response.json();
  if (!response.ok) throw new Error(result.error);
  return result;
}

const durations = [
  { label: "10 minutes", value: "10m" },
  { label: "1 hour", value: "1h" },
  { label: "24 hours", value: "1d" },
];
const dialogStyle = () => ({
  width: Math.min(468, windowSize().width - 32),
  maxHeight: windowSize().height - 32,
});
const panel = "m-auto rounded-xl border border-border bg-popover";
const title = "text-xl font-semibold text-popover-foreground";

export function Invite(props: { origin: string; close: () => void; signOut: () => void }) {
  const name = signal("");
  const duration = signal(durations[0]);
  const busy = signal(false);
  const error = signal("");
  const command = signal("");
  let input: InputRef | undefined;

  async function issue() {
    const machine = name().trim();
    if (busy() || command()) return;
    if (!/^[a-z0-9][a-z0-9._-]{0,31}$/.test(machine)) {
      error.set(machine ? "Start with a lowercase letter or number. Use up to 32 lowercase letters, numbers, dots, hyphens or underscores." : "Enter a machine name.");
      input?.focus();
      return;
    }
    busy.set(true);
    error.set("");
    try {
      const code = await action("invite", {
        "x-herdrd-name": machine,
        "x-herdrd-expires": duration().value,
      }, props.signOut);
      const origin = props.origin.replaceAll("'", "'\\''");
      command.set(`herdrd connect --url '${origin}' --name ${machine} --invite ${code}`);
    } catch (e) {
      error.set(e instanceof Error ? e.message : "Invite outcome unknown.");
    } finally {
      busy.set(false);
    }
  }

  return (
    <Dialog
      accessibilityLabel="Invite machine"
      animation="fade"
      backdropClass="bg-background/75"
      class={panel}
      style={dialogStyle()}
      closeOnBackdropPress={!command() && !busy()}
      closeOnEscape={!busy()}
      onOpenChange={({ open }) => { if (!open) props.close(); }}
    >
      <Scroll class="shrink" contentClass="gap-5 p-6">
        <If when={command()} else={
          <>
            <Text role="header" class={title}>Invite machine</Text>
            <View class="gap-2">
              <Text class="text-sm font-medium text-foreground">Machine name</Text>
              <Input
                ref={input}
                class={field}
                accessibilityLabel="Machine name"
                accessibilityState={{ invalid: !!error() }}
                value={name()}
                placeholder="e.g. build-server"
                autoCapitalize="none"
                autoCorrect={false}
                autoComplete="off"
                readonly={busy()}
                onChange={({ value }) => { name.set(value); error.set(""); }}
                returnKeyType="done"
                onSubmit={issue}
              />
              {error() && <Text role="alert" class="text-sm text-destructive">{error()}</Text>}
            </View>
            <View class="gap-2">
              <Text class="text-sm font-medium text-foreground">Invite expires in</Text>
              <Tabs accessibilityLabel="Invite expires in" class="flex-row items-center gap-1 rounded-(--radius) border border-input p-1">
                {durations.map((choice) => (
                  <Tab
                    class="h-9 flex-1 items-center justify-center rounded-md hover:bg-accent/60 selected:bg-accent focus-visible:ring-2 focus-visible:ring-ring"
                    selected={duration().value === choice.value}
                    onPress={() => duration.set(choice)}
                    disabled={busy()}
                  >
                    <Text class="text-sm text-foreground">{choice.label}</Text>
                  </Tab>
                ))}
              </Tabs>
              <Text class="text-sm text-muted-foreground">This invite works once, for this machine name only.</Text>
            </View>
            <View class="mt-1 flex-row items-center justify-end gap-2">
              <Button class={ghost} disabled={busy()} onPress={props.close}>
                <Text class="text-sm text-foreground">Cancel</Text>
              </Button>
              <Button class={primary} busy={busy()} disabled={busy()} onPress={issue}>
                <Text class="text-sm font-semibold text-primary-foreground">{busy() ? "Creating…" : "Create invite"}</Text>
              </Button>
            </View>
          </>
        }>
          <View class="gap-2">
            <Text role="header" class={title}>Connect {name().trim()}</Text>
            <Text class="text-sm text-muted-foreground">Run this command on the new machine within {duration().label}. It needs herdrd and must trust the server’s TLS certificate.</Text>
          </View>
          <View class="gap-3">
            <View selectable class="rounded-(--radius) border border-border bg-background p-4">
              <Text class="font-mono text-sm leading-6 text-foreground">{command()}</Text>
            </View>
            <CopyButton primary text={command()} label="Copy command" />
          </View>
          <Text class="text-sm text-muted-foreground">Keep this one-time command private. It contains an invite token and may remain in shell history. You can’t retrieve it after closing.</Text>
          <Button class={secondary} onPress={props.close}><Text class="text-sm font-medium text-foreground">Done</Text></Button>
        </If>
      </Scroll>
    </Dialog>
  );
}

export function MachineDetails(props: {
  machine: Machine;
  heartbeat: string;
  local: boolean;
  managed: boolean;
  peer?: Snapshot["status"]["peers"][number];
  open?: (id: string) => void;
  refresh: () => void;
  close: () => void;
  signOut: () => void;
}) {
  const confirming = signal(false);
  const pending = signal("");
  const result = signal("");
  const error = signal("");

  async function run(operation: "revoke" | "ping") {
    if (pending()) return;
    pending.set(operation);
    error.set("");
    result.set("");
    try {
      if (operation === "revoke") {
        await action("revoke", { "x-herdrd-id": props.machine.id }, props.signOut);
        props.close();
        props.refresh();
      } else {
        const ping = await action("ping", { "x-herdrd-name": props.machine.name }, props.signOut);
        result.set(`Last ping: ${ping.rtt_ms.toFixed(2)} ms (${ping.path.selected})`);
      }
    } catch (e) {
      if(operation==="revoke") props.refresh();
      error.set(e instanceof Error ? e.message : "Couldn’t reach the server. Try again.");
    } finally {
      pending.set("");
    }
  }

  return (
    <Dialog
      accessibilityLabel={props.machine.name}
      animation="fade"
      backdropClass="bg-background/75"
      class={panel}
      style={dialogStyle()}
      closeOnEscape={!pending()}
      closeOnBackdropPress={!pending()}
      onOpenChange={({ open }) => { if (!open) props.close(); }}
    >
      <Scroll class="shrink" contentClass="gap-5 p-6">
        <Text role="header" class={title}>{confirming() ? "Revoke access?" : props.machine.name}</Text>
        <If when={confirming()} else={
          <>
            <View class="flex-row items-center justify-between">
              <Status label={machineStatus[props.machine.state].label} tone={machineStatus[props.machine.state].tone} />
              <Text class="text-sm text-muted-foreground">{props.local ? "This server" : props.machine.state === "online" ? `Heartbeat: ${props.heartbeat}` : ""}</Text>
            </View>
            <View selectable class="gap-2">
              <Text class="text-sm font-medium text-foreground">Endpoint ID</Text>
              <Text class="font-mono text-sm leading-5 text-muted-foreground">{props.machine.id}</Text>
            </View>
            <View class="flex-row flex-wrap gap-2">
              {props.open && (props.local || props.peer?.can_dial) && props.machine.state === "online" &&
                <Button class={primary} onPress={() => { const id = props.machine.id; props.close(); props.open?.(id); }}>
                  <Text class="text-sm font-semibold text-primary-foreground">Open machine</Text>
                </Button>}
              <CopyButton text={props.machine.id} label="Copy ID" />
              <If when={props.peer?.can_dial && props.machine.state === "online"}>
                <Button class={secondary} onPress={() => run("ping")} disabled={!!pending()}>
                  <Text class="text-sm text-foreground">{pending() === "ping" ? "Pinging…" : "Ping"}</Text>
                </Button>
              </If>
            </View>
            {result() && <Text role="status" class="text-sm text-healthy">{result()}</Text>}
            {props.peer && !props.peer.can_dial && <Text class="text-sm text-muted-foreground">Policy blocks outbound connections to this machine.</Text>}
          </>
        }>
          <Text class="text-sm leading-6 text-foreground">This permanently blocks {props.machine.name} and cancels its pending invites. It will need a new identity and invite to rejoin.</Text>
          <Text class="font-mono text-xs text-muted-foreground">{props.machine.id}</Text>
        </If>
        {error() && <Text role="alert" class="text-sm text-destructive">{error()}</Text>}
        <View class="flex-row items-center justify-between gap-3 border-t border-border pt-4">
          <Button class={secondary} disabled={!!pending()} onPress={() => {
            if (confirming()) { confirming.set(false); error.set(""); }
            else props.close();
          }}>
            <Text class="text-sm text-foreground">{confirming() ? "Cancel" : "Close"}</Text>
          </Button>
          <If when={props.managed && !props.local && props.machine.state !== "revoked"}>
            <Button
              class={confirming() ? "h-10 justify-center rounded-(--radius) bg-destructive px-3 hover:opacity-90 focus-visible:ring-2 focus-visible:ring-ring" : ghost}
              disabled={!!pending()}
              onPress={() => {
                if (confirming()) run("revoke");
                else { confirming.set(true); error.set(""); }
              }}
            >
              <Text class={confirming() ? "text-sm font-semibold text-background" : "text-sm font-medium text-destructive"}>
                {pending() === "revoke" ? "Revoking…" : confirming() ? "Revoke" : "Revoke access"}
              </Text>
            </Button>
          </If>
        </View>
      </Scroll>
    </Dialog>
  );
}
