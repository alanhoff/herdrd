import { Browser } from "herdr-browser";

export type Source = { id: string; name: string; size: number; modified: number };
export type PageEvent = { type: "wake" | "pause" } | { type: "drop"; files: Source[] };

export async function page<T>(action: string, options: object = {}, data = new Uint8Array(0) as Uint8Array): Promise<T> {
  return JSON.parse(await Browser.call(action, JSON.stringify(options), data)) as T;
}

export function pageEvents(): PageEvent[] {
  const pending = Browser.events();
  return pending ? JSON.parse(pending) : [];
}

export const slice = (id: string, offset: number, length: number) => Browser.read(id, offset, length);
