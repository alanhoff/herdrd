import { appInfo, cleanup, mount, resource, Scroll, signal, Text, View, type InputRef } from "nsh";
import { Button, Input } from "nsh/base";
import { Head } from "nsh/web";
import { Dashboard, session, type Snapshot } from "./Dashboard";
import { field, secondary } from "./ui";
import { page } from "./browser";

function SignIn(props: { onSuccess: () => void }) {
  const username = signal("");
  const password = signal("");
  const busy = signal(false);
  const usernameError = signal("");
  const error = signal("");
  let userInput: InputRef | undefined;
  let passwordInput: InputRef | undefined;

  async function submit() {
    if (busy()) return;
    if (!username().trim() || username().includes(":")) {
      usernameError.set(!username().trim() ? "Enter your username." : "Usernames can’t contain a colon.");
      userInput?.focus();
      return;
    }
    if (!password()) {
      error.set("Enter your password.");
      passwordInput?.focus();
      return;
    }
    busy.set(true);
    error.set("");
    try {
      const bytes = new TextEncoder().encode(`${username()}:${password()}`);
      const response = await fetch(session, {
        method: "POST",
        headers: { Authorization: "Basic " + btoa(String.fromCharCode(...bytes)) },
        redirect: "error",
      });
      if (response.ok) {
        password.set("");
        props.onSuccess();
      } else if (response.status === 401) {
        error.set("Incorrect username or password.");
        password.set("");
        passwordInput?.focus();
      } else if (response.status === 429) {
        error.set("Too many attempts. Try again in 30 seconds.");
      } else {
        error.set("Couldn’t sign in. Try again.");
      }
    } catch {
      error.set("Couldn’t reach herdrd. Check your connection and try again.");
    } finally {
      busy.set(false);
    }
  }

  return (
    <View class="w-full max-w-[344px] gap-5">
      <Head title={`Sign in · ${appInfo().name}`} />
      <Text role="header" accessibilityLevel={1} class="mb-2 text-2xl font-semibold text-foreground">
        Sign in to {appInfo().name}
      </Text>
      <View class="gap-2">
        <Text class="text-sm font-medium text-foreground">Username</Text>
        <Input
          ref={userInput}
          class={field}
          accessibilityLabel="Username"
          accessibilityState={{ invalid: !!usernameError() }}
          autoComplete="username"
          autoCapitalize="none"
          autoCorrect={false}
          value={username()}
          onChange={({ value }) => {
            username.set(value);
            usernameError.set("");
            error.set("");
          }}
          returnKeyType="next"
          onSubmit={() => passwordInput?.focus()}
        />
        {usernameError() && <Text role="alert" class="text-sm text-destructive">{usernameError()}</Text>}
      </View>
      <View class="gap-2">
        <Text class="text-sm font-medium text-foreground">Password</Text>
        <Input
          ref={passwordInput}
          class={field}
          accessibilityLabel="Password"
          autoComplete="current-password"
          masked
          value={password()}
          onChange={({ value }) => {
            password.set(value);
            error.set("");
          }}
          returnKeyType="go"
          onSubmit={submit}
        />
        {error() && <Text role="alert" class="text-sm text-destructive">{error()}</Text>}
      </View>
      <Button
        class="mt-1 h-11 items-center justify-center rounded-(--radius) bg-primary hover:opacity-90 active:opacity-80 disabled:opacity-60 focus-visible:ring-2 focus-visible:ring-ring"
        onPress={submit}
        busy={busy()}
        disabled={busy()}
      >
        <Text class="font-semibold text-primary-foreground">{busy() ? "Signing in…" : "Sign in"}</Text>
      </Button>
    </View>
  );
}

function App() {
  const denied = signal(false);
  let operator: string | undefined;
  const dashboard = resource(async ({ signal }) => {
    const response = await fetch("/dashboard/api/state", { signal, redirect: "error" });
    if (response.status === 401 || response.status === 403) {
      denied.set(response.headers.get("x-herdrd-login") !== "password");
      await page("reset").catch(() => {});
      return null;
    }
    if (!response.ok) throw new Error("Dashboard unavailable");
    const data = { ...await response.json(), checked: Date.now() } as Snapshot;
    if (operator !== data.sso) {
      await page("reset").catch(() => {});
      await page("operator", {id: data.sso});
      operator = data.sso;
    }
    denied.set(false);
    return data;
  });

  const refresh = () => {
    if (!dashboard.loading()) dashboard.refetch();
  };
  const timer = setInterval(() => {
    if (dashboard() !== null || dashboard.error()) refresh();
  }, 10000);
  cleanup(() => clearInterval(timer));

  return (
    <View web={{element:"main"}} class="flex-1 bg-background">
      <If when={dashboard()} else={
        <Scroll class="flex-1" contentClass="grow items-center justify-center gap-4 p-6">
          {dashboard.error() ? (
            <View class="items-center gap-3">
              <Text role="alert" class="text-foreground">Waiting for the server. Retrying…</Text>
              <Button onPress={refresh} class={secondary}>
                <Text class="text-foreground">Try again</Text>
              </Button>
            </View>
          ) : denied() ? (
            <View class="items-center gap-3">
              <Text role="alert" class="text-foreground">Access denied. Sign in at your gateway, then retry.</Text>
              <Button onPress={refresh} class={secondary}><Text class="text-foreground">Retry access</Text></Button>
            </View>
          ) : dashboard() === null ? (
            <SignIn onSuccess={refresh} />
          ) : <Text role="status" class="text-muted-foreground">Loading dashboard…</Text>}
        </Scroll>
      }>
        {(data) => (
          <Each of={[data()]} key={d => d.sso || "local"}>{snapshot => <Dashboard
            data={snapshot()}
            refresh={refresh}
            loading={dashboard.loading()}
            stale={!!dashboard.error()}
            signOut={() => { void page("reset").catch(() => {}); denied.set(!!snapshot().sso); dashboard.mutate(null); }}
          />}</Each>
        )}
      </If>
    </View>
  );
}

mount(App);
