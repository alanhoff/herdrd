import { expect, test } from "./fixtures";
import { peerLinks } from "./helpers";

test("B01 · packaged dashboard and authenticated upgrade", async ({ page }) => {
  await peerLinks();
  const errors: string[] = [];
  page.on("pageerror", e => errors.push(e.message));
  page.on("console", m => {
    if (m.type() === "error") errors.push(new URL(m.location().url, page.url()).pathname + ": " + m.text().slice(0,200));
  });
  await page.goto("/dashboard");
  await expect(page.getByRole("heading", { name: "Machines" })).toBeVisible({timeout:12000});
  const lines = () => page.evaluate(() => new Promise<string[]>((resolve, reject) => {
    const ws = new WebSocket("wss://" + location.host + "/dashboard/api/stream");
    ws.onopen = () => {
      ws.send(JSON.stringify({ kind: "control" }));
      ws.send(JSON.stringify({ id: "a".repeat(32), action: "targets", params: {} }));
    };
    ws.onerror = () => reject(Error("Upgrade failed"));
    ws.onmessage = msg => {
      const answer = JSON.parse(msg.data);
      ws.close();
      if (answer.error) reject(Error(answer.error));
      else resolve(answer.result.map((t: {name:string}) => t.name).sort());
    };
  }));
  await expect.poll(lines,{timeout:35000}).toEqual(["alpha", "bravo", "charlie", "hub"]);
  expect(errors).toEqual([]);
});
