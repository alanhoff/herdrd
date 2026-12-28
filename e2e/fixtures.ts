import { test as base, expect, type BrowserContextOptions } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtemp, mkdir, readFile, rm } from "node:fs/promises";
import { createHash, X509Certificate } from "node:crypto";
import { join } from "node:path";
import { lab, labURL, reachable } from "./helpers";

export { expect };

export const test = base.extend({
  context: async ({ playwright, viewport, hasTouch }, use) => {
    // The HTTPS endpoint can answer before Compose finishes starting the peers.
    if (process.env.HERDRD_MESH_IMAGE) await expect(() => lab()).toPass({timeout:85000});
    const { root } = lab();
    const profile = await mkdtemp(join(root,"profile-"));
    const env = { ...process.env };
    const args:string[]=[];
    try {
      if (process.platform === "linux") {
        env.HOME = profile;
        const db = join(profile,".pki/nssdb");
        await mkdir(db, {recursive:true});
        execFileSync("certutil",["-N","--empty-password","-d","sql:"+db]);
        execFileSync("certutil",["-A","-d","sql:"+db,"-n","herdrd lab","-t","C,,","-i",join(root,"ca.crt")]);
      } else {
        // Trust just the disposable server key, never edit a user's system keychain.
        const cert=new X509Certificate(await readFile(join(root,"server.crt")));
        const key=cert.publicKey.export({format:"der",type:"spki"});
        args.push("--ignore-certificate-errors-spki-list="+createHash("sha256").update(key).digest("base64"));
      }
      const opts: BrowserContextOptions = { baseURL: labURL, viewport, hasTouch, acceptDownloads:true };
      if (process.env.HERDRD_MESH_IMAGE) {
        const port = Number(new URL(labURL).port);
        args.push("--no-proxy-server", "--host-resolver-rules=MAP server 127.0.0.1:"+port+", MAP backup 127.0.0.1:"+(port+1));
        opts.baseURL = "https://server:8443";
      }
      const context = await playwright.chromium.launchPersistentContext(profile, { ...opts, env,args,channel:"chromium" });
      try { await use(context); }
      finally { await context.close(); }
    } finally { await rm(profile, {recursive:true,force:true}); }
  },
  page: async ({context}, use) => {
    const page=context.pages()[0] || await context.newPage();
    if (process.env.HERDRD_LAB_URL) await reachable(page);
    await use(page);
  },
});
