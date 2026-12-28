import { resource, signal, Text, View, windowSize } from "nsh";
import { message } from "./control";
import { Action, Field, Icon, Modal, Notice } from "./ui";

async function library<T>(request: object): Promise<T> {
  const response = await fetch("/dashboard/api/templates", {
    method: "POST", headers: { "Content-Type": "application/json" },
    body: JSON.stringify(request), redirect: "error",
  }).catch(() => { throw Error("Lost contact with the server. Refresh the library before trying again."); });
  if (response.status === 401 || response.status === 403) throw Error("Access expired. Sign in again.");
  if (response.status === 503) throw Error("The server is starting. Try again shortly.");
  const result = await response.json();
  if (!response.ok) throw Error(result.error);
  return result;
}

const blank = "---\ncommand: \ndescription: \n---\n";

export function Templates() {
  const names = resource(() => library<string[]>({ action: "list" }));
  const editing = signal(false);
  const name = signal("");
  const original = signal("");
  const content = signal("");
  const confirming = signal<"put" | "remove">();
  const busy = signal(false);
  const error = signal("");
  const notice = signal("");

  async function edit(value: string) {
    busy.set(true);
    notice.set("");
    error.set("");
    try {
      const text = value ? await library<string>({ action: "get", name: value }) : "";
      name.set(value);
      original.set(text);
      content.set(text || blank);
      editing.set(true);
    } catch (e) {
      error.set(message(e));
    } finally {
      busy.set(false);
    }
  }

  async function publish() {
    const action = confirming();
    if (!action || busy()) return;
    busy.set(true);
    error.set("");
    try {
      await library({ action, name: name(), content: action === "put" ? content() : undefined });
      editing.set(false);
      notice.set((action === "put" ? "Published " : "Removed ") + name() + ". Offline machines sync when they reconnect.");
      names.refetch();
    } catch (e) {
      error.set(message(e));
    } finally {
      busy.set(false);
      confirming.set(undefined);
    }
  }

  return <View class="gap-5">
    <View class="flex-row flex-wrap items-center justify-between gap-3">
      <Text role="header" accessibilityLevel={1} class="text-2xl font-semibold text-foreground">Templates</Text>
      {!editing() && <View class="flex-row flex-wrap gap-2">
        <Action label="Refresh" icon="refresh" kind="quiet" busy={names.loading()} disabled={busy()}
          run={() => { error.set(""); notice.set(""); names.refetch(); }} />
        <Action label="New template" icon="plus" kind="primary" disabled={busy()} run={() => edit("")} />
      </View>}
    </View>
    <If when={editing()} else={<>
      <Text class="max-w-[580px] text-sm leading-5 text-muted-foreground">
        Publish an hc template here to sync it to every joined machine. Launch it from Agents on the machine where you want it to run.
      </Text>
      <Notice text={busy() ? "Opening template…" : notice()} error={error() || (names.error() ? message(names.error()) : "")} />
      {names() && !names()!.length && <Text class="border-t border-border pt-5 text-sm text-foreground">
        No shared templates yet. Local templates stay on their machines.
      </Text>}
      <View>
        <Each of={names() || []} key={item => item}>{item => (
          <View class="flex-row items-center gap-3 border-t border-border py-3">
            <Icon name="file" />
            <Text class="min-w-0 flex-1 font-mono text-sm text-foreground">{item() + ".md"}</Text>
            <Action label="Edit" name={"Edit " + item()} disabled={busy()} run={() => edit(item())} />
          </View>
        )}</Each>
      </View>
    </>}>
      {original() ? <Text role="header" accessibilityLevel={2} class="font-mono text-lg text-foreground">{name() + ".md"}</Text> :
        <Field label="Template name" value={name()} set={name.set} hint="Use the file name without .md, for example review." />}
      <Field multiline tall language="markdown" label="Template Markdown" value={content()} set={content.set}
        hint="Set command in the frontmatter. The text below the second --- is the agent’s first message. Limit: 64 KiB." />
      <Notice error={error()} />
      <View class={windowSize().width < 490 ? "gap-3" : "flex-row items-center justify-between gap-2"}>
        <View class="flex-row flex-wrap gap-2">
          <Action label="Publish" kind="primary" disabled={!name().trim() || !content() || original() === content()}
            run={() => confirming.set("put")} />
          <Action label="Cancel" run={() => { editing.set(false); error.set(""); }} />
        </View>
        {!!original() && <Action label="Remove template" kind="danger" run={() => confirming.set("remove")} />}
      </View>
    </If>
    <If when={confirming()}>{action => <Modal title={(action() === "put" ? "Publish " : "Remove ") + name() + "?"}
      busy={busy()} close={() => confirming.set(undefined)}>
      <Text class="text-sm leading-5 text-foreground">{action() === "put"
        ? "This replaces the same file on every joined machine, including local edits. The command runs only when someone starts the agent."
        : "This deletes the managed file from every joined machine, including local edits. Offline machines remove it when they reconnect."}</Text>
      <Action label={action() === "put" ? "Publish to all machines" : "Remove from all machines"}
        kind={action() === "put" ? "primary" : "danger"} busy={busy()} run={publish} />
    </Modal>}</If>
  </View>;
}
