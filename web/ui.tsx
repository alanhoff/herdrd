import { Clipboard, Image, Scroll, signal, Text, token, View, windowSize, type JSX, type Tokens } from "nsh";
import { Button, Dialog, Editor, Input, Select, type SelectItem } from "nsh/base";

const paths = {
  programs: "M4 4h16a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2Zm2 5 3 3-3 3m6 0h5",
  files: "M3 19V5a1 1 0 0 1 1-1h5l3 3h8a1 1 0 0 1 1 1v11a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1ZM3 10h18",
  file: "M5 3a1 1 0 0 1 1-1h8l5 5v14a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1ZM14 2v6h5M8 12h7m-7 4h5",
  activity: "M3 6h2m4 0h12M3 12h2m4 0h9M3 18h2m4 0h12",
  agents: "M6 8a3 3 0 1 0 0-6 3 3 0 0 0 0 6ZM6 8v8a2 2 0 0 0 2 2h6m0 0a3 3 0 1 0 6 0 3 3 0 0 0-6 0ZM6 11h8m0 0a3 3 0 1 0 6 0 3 3 0 0 0-6 0Z",
  download: "M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4",
  upload: "M12 16V4m-5 5 5-5 5 5M4 16v4h16v-4",
  back: "m14 6-6 6 6 6",
  down: "m6 9 6 6 6-6",
  play: "M6 4v16l13-8Z",
  up: "m6 15 6-6 6 6",
  menu: "M4 6h16M4 12h16M4 18h16",
  mark: "M4 4v16m0-5 8-5v10m0-10 8-5v15",
  monitor: "M4 4h16a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2ZM12 18v3m-4 0h8",
  pulse: "M2 12h5l3-9 4 18 3-9h5",
  server: "M4 3h16a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1Zm0 11h16a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1v-5a1 1 0 0 1 1-1ZM7 6.5h.5m-.5 11h.5",
  logout: "M10 4H5a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h5M9 12h12m-5-5 5 5-5 5",
  plus: "M5 12h14M12 5v14",
  search: "M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0Zm-2 5 6 6",
  next: "m9 6 6 6-6 6",
  close: "M6 6l12 12M6 18 18 6",
  refresh: "M20 10a8.5 8.5 0 0 0-14-4L3.5 9m0-5v5h5M4 14a8.5 8.5 0 0 0 14 4l2.5-3m0 5v-5h-5",
  copy: "M10 8h9a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-9a2 2 0 0 1-2-2v-9a2 2 0 0 1 2-2ZM15 5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2",
  check: "m4 12 5 5L20 6",
  workflow: "M3 3h6v6H3zM15 15h6v6h-6zM6 9v5a4 4 0 0 0 4 4h5",
};

export function Icon(props: { name: keyof typeof paths; size?: number; tone?: Exclude<keyof Tokens, "radius"> }) {
  const src = () => {
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="${token(props.tone ?? "muted-foreground")}" stroke-width="${props.name === "mark" ? 3.4 : 1.8}" stroke-linecap="round" stroke-linejoin="round"><path d="${paths[props.name]}"/></svg>`;
    return "data:image/svg+xml," + encodeURIComponent(svg);
  };
  return <Image src={src()} accessibilityElementsHidden style={{ width: props.size ?? 17, height: props.size ?? 17 }} />;
}

export const primary = "h-10 flex-row items-center justify-center gap-2 rounded-(--radius) bg-primary px-4 hover:opacity-90 active:opacity-80 focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60";
export const secondary = "h-10 flex-row items-center justify-center gap-2 rounded-(--radius) border border-input px-3 hover:bg-accent active:bg-muted focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60";
export const ghost = "h-10 flex-row items-center justify-center gap-2 rounded-(--radius) px-3 hover:bg-accent active:bg-muted focus-visible:ring-2 focus-visible:ring-ring";
export const field = "h-11 rounded-(--radius) border border-input bg-card px-3 text-base text-foreground placeholder:text-muted-foreground hover:border-ring focus:border-foreground";

export function Action(props: {
  label: string; name?: string; icon?: keyof typeof paths; run: () => void;
  kind?: "primary" | "quiet" | "danger"; disabled?: boolean; busy?: boolean;
}) {
  const tone = () => props.kind === "primary" ? "primary-foreground" : props.kind === "danger" ? "destructive" : "foreground";
  return (
    <Button accessibilityLabel={props.name ?? props.label} class={props.kind === "primary" ? primary : props.kind === "quiet" ? ghost : secondary}
      disabled={props.disabled || props.busy} busy={props.busy} onPress={props.run}>
      {props.icon && <Icon name={props.icon} tone={tone()} size={16} />}
      <Text class="text-sm font-medium" style={{ color: token(tone()), numberOfLines: 1 }}>{props.label}</Text>
    </Button>
  );
}

export function Field(props: {
  label: string; value: string; set: (v: string) => void; hint?: string;
  submit?: () => void; multiline?: boolean; tall?: boolean; readonly?: boolean; language?: string;
}) {
  return (
    <View class="gap-1.5">
      <Text class="text-sm font-medium text-foreground">{props.label}</Text>
      {props.multiline ? (
        <Editor accessibilityLabel={props.label} value={props.value} onChange={e => props.set(e.value)}
          readOnly={props.readonly} language={props.language} softWrap lineNumbers={!!props.tall}
          class="rounded-(--radius) border border-input bg-card font-mono text-sm text-foreground focus-within:border-ring"
          style={{ height: props.tall ? Math.max(250, windowSize().height * 0.5) : 92 }} />
      ) : (
        <Input accessibilityLabel={props.label} class={field} value={props.value} onChange={e => props.set(e.value)}
          onSubmit={() => props.submit?.()} autoComplete="off" autoCorrect={false} autoCapitalize="none" />
      )}
      {props.hint && <Text class="text-xs text-muted-foreground">{props.hint}</Text>}
    </View>
  );
}

export function Choice(props: { label: string; value: string; items: SelectItem[]; set: (v: string) => void; disabled?: boolean }) {
  return (
    <Select accessibilityLabel={props.label} items={props.items} value={props.value} disabled={props.disabled}
      onChange={({ value }) => { if (value != null) props.set(value); }}
      class="h-10 shrink rounded-(--radius) border border-input hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring"
      popupClass="rounded-lg border border-border bg-popover p-1" listClass="max-h-72"
      itemClass="h-10 justify-center rounded-md px-3 text-sm text-foreground hover:bg-accent selected:bg-accent focus:bg-accent"
      trigger={<View class="h-10 flex-row items-center justify-between gap-2 px-3">
        <Text class="shrink text-sm font-medium text-foreground" style={{ numberOfLines: 1 }}>
          {props.items.find(i => i.value === props.value)?.title ?? props.label}
        </Text>
        <Icon name="down" size={15} />
      </View>} />
  );
}

export function Modal(props: { title: string; close: () => void; busy?: boolean; children?: JSX.Element }) {
  return (
    <Dialog accessibilityLabel={props.title} animation="fade" backdropClass="bg-background/75"
      class="m-auto rounded-xl border border-border bg-popover"
      style={{ width: Math.min(540, windowSize().width - 24), maxHeight: windowSize().height - 32 }}
      closeOnEscape={!props.busy} closeOnBackdropPress={!props.busy}
      onOpenChange={e => { if (!e.open) props.close(); }}>
      <Scroll class="shrink" contentClass={windowSize().width < 460 ? "gap-4 p-4" : "gap-5 p-6"}>
        <View class="flex-row items-center justify-between gap-2">
          <Text role="header" class="shrink text-xl font-semibold text-foreground">{props.title}</Text>
          <Button accessibilityLabel="Close dialog" disabled={props.busy} onPress={props.close} class={ghost}><Icon name="close" /></Button>
        </View>
        {props.children}
      </Scroll>
    </Dialog>
  );
}

export function Notice(props: { error?: string; text?: string }) {
  return <If when={props.error || props.text}>
    <Text role={props.error ? "alert" : "status"} class={props.error ? "text-sm text-destructive" : "text-sm text-muted-foreground"}>{props.error || props.text}</Text>
  </If>;
}

export function Detail(props: { label: string; value: string; literal?: boolean }) {
  return <View selectable class={windowSize().width < 540 ? "gap-1 py-1" : "flex-row gap-4 py-1.5"}>
    <Text class="w-36 text-sm text-muted-foreground">{props.label}</Text>
    <Text class={props.literal ? "shrink font-mono text-sm text-foreground" : "shrink text-sm text-foreground"}>{props.value}</Text>
  </View>;
}

export function formatBytes(bytes: number) {
  if (bytes < 1024) return bytes + " B";
  const unit = Math.min(4, Math.floor(Math.log2(bytes) / 10));
  return (bytes / (1024 ** unit)).toFixed(1) + " " + ["B", "KiB", "MiB", "GiB", "TiB"][unit];
}

export function CopyButton(props: { text: string; label: string; primary?: boolean }) {
  const feedback = signal("");
  async function copy() {
    try {
      const result = await Clipboard.writeText(props.text);
      feedback.set(result === "written" ? "Copied" : result === "requested" ? "Copy requested" : "Select text to copy");
    } catch {
      feedback.set("Select text to copy");
    }
    setTimeout(() => feedback.set(""), 2200);
  }
  return (
    <Button onPress={copy} class={props.primary ? primary : secondary}>
      <Icon name={feedback() === "Copied" ? "check" : "copy"} size={15} tone={props.primary ? "primary-foreground" : "foreground"} />
      <Text accessibilityLiveRegion="polite" class={props.primary ? "text-sm font-semibold text-primary-foreground" : "text-sm font-medium text-foreground"}>
        {feedback() || props.label}
      </Text>
    </Button>
  );
}

export const machineStatus = {
  online: { label: "Online", tone: "healthy" },
  offline: { label: "Offline", tone: "muted-foreground" },
  revoked: { label: "Revoked", tone: "destructive" },
} as const;

export function Status(props: { label: string; tone: "healthy" | "warning" | "destructive" | "muted-foreground" }) {
  return (
    <View class="flex-row items-center gap-2">
      <View class="h-2 w-2 rounded-full" style={{ backgroundColor: token(props.tone) }} />
      <Text class="text-sm text-foreground">{props.label}</Text>
    </View>
  );
}
