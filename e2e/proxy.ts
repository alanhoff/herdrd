import type { Page, WebSocketRoute } from "@playwright/test";

type Frame = string|Buffer;
export type Link = {kind:string; browser:WebSocketRoute; hub:WebSocketRoute};
export function json(data:Frame) {
  return typeof data==="string" && data.startsWith("{") ? JSON.parse(data) : {};
}

export async function proxy(page:Page) {
  const links = new Set<Link>();
  const control = {
    links, until:0, refused:0,
    fromBrowser: (_:Link, frame:Frame) => true,
    fromHub: (_:Link, frame:Frame) => true,
    cut(link:Link) {
      links.delete(link);
      void link.hub.close();
      void link.browser.close();
    },
    interrupt(ms:number) {
      control.until = Date.now()+ms;
      for (const link of links) control.cut(link);
    },
  };
  await page.routeWebSocket("**/dashboard/api/stream", browser => {
    if (Date.now() < control.until) {
      ++control.refused;
      void browser.close();
      return;
    }
    const hub = browser.connectToServer();
    const link:Link = {kind:"",browser,hub};
    links.add(link);
    browser.onMessage(data=>{
      if (!link.kind) link.kind = json(data).kind;
      if (control.fromBrowser(link,data)) hub.send(data);
    });
    hub.onMessage(data=>{ if (control.fromHub(link,data)) browser.send(data); });
    browser.onClose(()=>{links.delete(link);void hub.close();});
    hub.onClose(()=>{links.delete(link);void browser.close();});
  });
  return control;
}
