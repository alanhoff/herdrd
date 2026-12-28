import { computed, signal, Text, View, windowSize } from "nsh";
import { Button, Input, Tab, Tabs } from "nsh/base";
import type { Machine, Snapshot } from "./Dashboard";
import { Invite, MachineDetails } from "./MachineDialogs";
import { ghost, Icon, machineStatus, primary, Status } from "./ui";

const filters = ["All", "Online", "Offline", "Revoked"] as const;

function heartbeat(machine: Machine, local: boolean) {
  if (local) return "This server";
  if (machine.last_heartbeat_secs == null) return "Unknown";
  const seconds = Math.floor(machine.last_heartbeat_secs);
  return seconds < 1 ? "Just now" : `${seconds}s ago`;
}

export function Machines(props: { data: Snapshot; refresh: () => void; signOut: () => void; open?: (id: string) => void }) {
  const search = signal("");
  const filter = signal<typeof filters[number]>("All");
  const inviting = signal(false);
  const selected = signal("");
  const small = computed(() => windowSize().width < 740);
  const narrow = computed(() => windowSize().width < 460);
  const members = () => props.data.members ?? [];
  const managed = () => props.data.enrollment === "invite" && props.data.status.role === "leader";
  const current = computed(() => members().find((m) => m.id === selected()));
  const visible = computed(() => {
    const query = search().toLowerCase().trim();
    return members()
      .filter((m) => (filter() === "All" || machineStatus[m.state].label === filter())
        && (m.name.includes(query) || m.id.includes(query)))
      .sort((a, b) => a.name.localeCompare(b.name));
  });

  return (
    <View class="gap-6">
      <View class="flex-row items-center justify-between gap-2">
        <View class="flex-row items-center gap-2">
          <Text role="header" accessibilityLevel={1} class="text-2xl font-semibold text-foreground">Machines</Text>
          {props.data.members && <Text class="text-base text-muted-foreground">{members().length}</Text>}
        </View>
        <If when={managed()}>
          <Button class={primary} onPress={() => inviting.set(true)}>
            <Icon name="plus" tone="primary-foreground" />
            <Text class="text-sm font-semibold text-primary-foreground">{narrow() ? "Invite" : "Invite machine"}</Text>
          </Button>
        </If>
      </View>
      <If when={members().length > 0}>
        <View class={small() ? "gap-4" : "flex-row items-center justify-between gap-4"}>
          <View class="h-10 flex-row items-center gap-2 rounded-(--radius) border border-input bg-card px-3 focus-within:border-ring"
            style={{ width: small() ? "100%" : 264 }}>
            <Icon name="search" size={16} />
            <Input
              class="h-full flex-1 text-sm text-foreground placeholder:text-muted-foreground"
              accessibilityLabel="Search machines"
              placeholder="Search by name or ID"
              autoCapitalize="none"
              autoCorrect={false}
              autoComplete="off"
              value={search()}
              onChange={({ value }) => search.set(value)}
            />
            {search() && (
              <Button accessibilityLabel="Clear search" hitSlop={8} onPress={() => search.set("")}>
                <Icon name="close" size={16} />
              </Button>
            )}
          </View>
          <Tabs accessibilityLabel="Machine status" class="flex-row items-center gap-1">
            {filters.map((option) => (
              <Tab
                class={narrow()
                  ? "h-9 items-center justify-center rounded-lg px-2 hover:bg-accent/60 selected:bg-accent focus-visible:ring-2 focus-visible:ring-ring"
                  : "h-9 items-center justify-center rounded-lg px-3 hover:bg-accent/60 selected:bg-accent focus-visible:ring-2 focus-visible:ring-ring"}
                selected={option === filter()}
                onPress={() => filter.set(option)}
              >
                <Text class={option === filter() ? "text-sm font-medium text-foreground" : "text-sm text-muted-foreground"}>{option}</Text>
              </Tab>
            ))}
          </Tabs>
        </View>
      </If>

      <If when={visible().length > 0} else={
        <View class="items-center justify-center gap-3 rounded-xl border border-border px-6 py-14">
          <Icon name="monitor" size={30} />
          <Text class="text-base font-semibold text-foreground">
            {props.data.members === null ? "Standby server" : members().length ? "No matching machines" : "No machines yet"}
          </Text>
          <Text class="max-w-[360px] text-center text-sm text-muted-foreground">
            {props.data.members === null ? "Open the active server to manage machines."
              : members().length ? "Try another name, ID or status."
              : managed() ? "Invite a machine to connect it to this server."
              : "Machines appear here when they connect with the shared secret."}
          </Text>
          <If when={members().length > 0}>
            <Button class={ghost} onPress={() => { search.set(""); filter.set("All"); }}>
              <Text class="text-sm font-medium text-foreground">Clear filters</Text>
            </Button>
          </If>
        </View>
      }>
        <View class="overflow-hidden rounded-xl border border-border">
          <View class="h-11 flex-row items-center bg-card px-4">
            <Text class="flex-1 text-xs font-medium text-muted-foreground">Machine</Text>
            <Text class="w-24 text-xs font-medium text-muted-foreground">Status</Text>
            {!small() && <Text class="w-40 text-xs font-medium text-muted-foreground">Endpoint ID</Text>}
            {!small() && <Text class="w-32 text-xs font-medium text-muted-foreground">Last heartbeat</Text>}
            <View class="w-5" />
          </View>
          <Each of={visible()} key={(m) => m.id}>
            {(machine) => (
              <Button
                class="min-h-16 flex-row items-center border-t border-border px-4 py-3 hover:bg-card active:bg-muted focus-visible:bg-accent"
                accessibilityLabel={`${machine().name}, ${machineStatus[machine().state].label}. View details`}
                onPress={() => selected.set(machine().id)}
              >
                <View class="min-w-0 flex-1 flex-row items-center gap-3 pr-3">
                  {!narrow() && <Icon name={machine().id === props.data.status.id ? "server" : "monitor"} size={18} />}
                  <View class="min-w-0 flex-1 gap-1">
                    <Text class="text-sm font-medium text-foreground" style={{ numberOfLines: 1 }}>{machine().name}</Text>
                    {small() && <Text class="font-mono text-xs text-muted-foreground">{machine().id.slice(0, 10)}…</Text>}
                  </View>
                </View>
                <View class="w-24">
                  <Status label={machineStatus[machine().state].label} tone={machineStatus[machine().state].tone} />
                </View>
                {!small() && <Text class="w-40 font-mono text-xs text-muted-foreground">{machine().id.slice(0, 8)}…{machine().id.slice(-6)}</Text>}
                {!small() && <Text class="w-32 text-sm tabular-nums text-muted-foreground">{heartbeat(machine(), machine().id === props.data.status.id)}</Text>}
                <View class="w-5 items-end"><Icon name="next" size={16} /></View>
              </Button>
            )}
          </Each>
        </View>
      </If>
      {props.data.enrollment === "shared" && props.data.members !== null && (
        <Text class="text-sm text-muted-foreground">To issue invites or revoke machines, set server.enrollment: invite.</Text>
      )}

      <If when={inviting()}>
        <Invite origin={props.data.origin} close={() => inviting.set(false)} signOut={props.signOut} />
      </If>
      <If when={current()}>
        {(machine) => (
          <MachineDetails
            machine={machine()}
            heartbeat={heartbeat(machine(), machine().id === props.data.status.id)}
            local={machine().id === props.data.status.id}
            managed={managed()}
            peer={props.data.status.peers.find((peer) => peer.id === machine().id)}
            open={props.open}
            close={() => selected.set("")}
            refresh={props.refresh}
            signOut={props.signOut}
          />
        )}
      </If>
    </View>
  );
}
