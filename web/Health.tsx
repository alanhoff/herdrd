import { computed, Text, View, windowSize } from "nsh";
import { Button } from "nsh/base";
import type { Snapshot } from "./Dashboard";
import { Update } from "./Update";
import { CopyButton, Icon, secondary, Status } from "./ui";

function Fact(props: { label: string; value: string }) {
  return (
    <View class="flex-row items-center gap-4 border-t border-border py-4">
      <Text class="w-28 text-sm text-muted-foreground">{props.label}</Text>
      <Text class="flex-1 text-sm text-foreground">{props.value}</Text>
    </View>
  );
}

export function Health(props: { data: Snapshot; refresh: () => void; loading: boolean }) {
  const status = () => props.data.status;
  const qad = () => status().network.qad;
  const small = computed(() => windowSize().width < 660);
  return (
    <View class="gap-8">
      <View class="flex-row items-center justify-between">
        <Text role="header" accessibilityLevel={1} class="text-2xl font-semibold text-foreground">Health</Text>
        <Button class={secondary} onPress={props.refresh} disabled={props.loading} busy={props.loading}>
          <Icon name="refresh" size={16} tone="foreground" />
          <Text class="text-sm font-medium text-foreground">{props.loading ? "Checking…" : "Check now"}</Text>
        </Button>
      </View>
      <View class="gap-3">
        <View class="flex-row items-center justify-between gap-2">
          <Status label={status().healthy ? "Healthy" : "Degraded"} tone={status().healthy ? "healthy" : "warning"} />
          <Text class="text-sm text-muted-foreground">Checked {new Date(props.data.checked).toLocaleTimeString()}</Text>
        </View>
        <Each of={status().issues}>
          {(issue) => <Text role="alert" class="text-sm text-warning">{issue()}</Text>}
        </Each>
      </View>
      <View>
        <View class="mb-3 flex-row flex-wrap items-center justify-between gap-3">
          <Text role="header" accessibilityLevel={2} class="text-base font-semibold text-foreground">Server</Text>
          <Update refresh={props.refresh} />
        </View>
        <Fact label="herdrd" value={status().version} />
        <Fact label="Origin" value={props.data.origin} />
        <Fact label="Role" value={status().role === "leader" ? "Leader" : "Standby"} />
        <Fact label="Enrollment" value={props.data.enrollment === "invite" ? "Invite only" : "Shared secret"} />
        <View selectable class={small() ? "items-start gap-3 border-t border-border pt-4" : "flex-row items-center gap-4 border-t border-border pt-4"}>
          <Text class="w-28 text-sm text-muted-foreground">Endpoint ID</Text>
          <Text class={small() ? "w-full font-mono text-xs text-foreground" : "flex-1 font-mono text-xs text-foreground"}>{status().id}</Text>
          <CopyButton text={status().id} label="Copy ID" />
        </View>
      </View>
      <View>
        <Text role="header" accessibilityLevel={2} class="mb-3 text-base font-semibold text-foreground">Relays</Text>
        <Each of={status().network.relays} key={(relay) => relay.url}>
          {(relay) => (
            <View class="flex-row items-center gap-3 border-t border-border py-4">
              <Icon name="server" />
              <Text class="flex-1 text-sm text-foreground">{relay().url}</Text>
              <Status
                label={relay().connected ? "Connected" : relay().denied ? "Denied" : relay().incompatible ? "Incompatible" : "Disconnected"}
                tone={relay().connected ? "healthy" : "warning"}
              />
            </View>
          )}
        </Each>
        {!status().network.relays.length && <Text class="text-sm text-muted-foreground">No relay connection reported.</Text>}
      </View>
      <View>
        <Text role="header" accessibilityLevel={2} class="mb-3 text-base font-semibold text-foreground">UDP address discovery</Text>
        <Fact label="IPv4" value={qad()?.ipv4 ?? "Not detected"} />
        <Fact label="IPv6" value={qad()?.ipv6 ?? "Not detected"} />
      </View>
    </View>
  );
}
