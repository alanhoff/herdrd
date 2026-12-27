import { appInfo, mount, resource, Scroll, signal, Text, View, type InputRef } from "nsh";
import { Button, Input } from "nsh/base";
import { Head } from "nsh/web";

const session = "/dashboard/api/session";
const field = "h-11 rounded-(--radius) border border-input bg-card px-3 text-base text-foreground hover:border-ring focus:border-foreground";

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
  const dashboard = resource(async () => {
    const response = await fetch("/dashboard/api/hello");
    if (response.status === 401) return null;
    if (!response.ok) throw new Error("Dashboard unavailable");
    return (await response.json()) as { message: string; authenticated: boolean };
  });
  const signingOut = signal(false);
  const logoutError = signal(false);

  async function signOut() {
    signingOut.set(true);
    try {
      const response = await fetch(session, { method: "DELETE" });
      if (!response.ok) throw new Error("Sign out failed");
      logoutError.set(false);
      dashboard.mutate(null);
    } catch {
      logoutError.set(true);
    } finally {
      signingOut.set(false);
    }
  }

  return (
    <View class="flex-1 bg-background">
      {dashboard() && (
        <View class="flex-row items-center gap-3 border-b border-border px-6 py-3">
          <Text class="font-semibold text-foreground">{appInfo().name}</Text>
          <Text class="flex-1 text-sm text-muted-foreground">Dashboard</Text>
          {dashboard()?.authenticated && (
            <Button
              onPress={signOut}
              disabled={signingOut()}
              class="rounded-(--radius) px-3 py-2 hover:bg-accent active:bg-muted focus-visible:ring-2 focus-visible:ring-ring"
            >
              <Text class="text-sm font-medium text-foreground">{signingOut() ? "Signing out…" : "Sign out"}</Text>
            </Button>
          )}
        </View>
      )}
      <Scroll class="flex-1" contentClass="grow items-center justify-center gap-4 p-6">
        {dashboard.error() ? (
          <View class="items-center gap-3">
            <Text role="alert" class="text-foreground">Couldn’t load the dashboard.</Text>
            <Button onPress={dashboard.refetch} class="rounded-(--radius) bg-secondary px-4 py-3 hover:bg-accent">
              <Text class="text-secondary-foreground">Try again</Text>
            </Button>
          </View>
        ) : dashboard() === null ? (
          <SignIn onSuccess={dashboard.refetch} />
        ) : dashboard() ? (
          <Text role="header" accessibilityLevel={1} class="text-3xl font-semibold text-foreground">
            {dashboard()?.message}
          </Text>
        ) : null}
        {logoutError() && <Text role="alert" class="text-destructive">Couldn’t sign out. Try again.</Text>}
      </Scroll>
    </View>
  );
}

mount(App);
