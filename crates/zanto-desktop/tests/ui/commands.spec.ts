import { test, expect } from "@playwright/test";
import { readFileSync } from "node:fs";
import { commands } from "../../src/lib/mock/core";

const inFile = (path: string, pattern: RegExp) =>
  [...new Set([...readFileSync(path, "utf8").matchAll(pattern)].map((m) => m[1]))].sort();
const inWindow = inFile("src/lib/ipc.ts", /invoke<.*>\("(\w+)"/g);

test("the mock answers every command of the window", () => {
  expect(Object.keys(commands).sort()).toEqual(inWindow);
});

test("Rust has the same commands", () => {
  const list = readFileSync("src-tauri/src/lib.rs", "utf8").match(/generate_handler!\[([^\]]*)\]/)![1];
  expect([...list.matchAll(/(\w+)\s*(?:,|$)/g)].map((m) => m[1]).sort()).toEqual(inWindow);
});

test("window and mock agree on commands, the start state and the change event", async ({ page }) => {
  await page.addInitScript(() => {
    (window as any).__mockNew = true;
    (window as any).__mockStart = { state: "damaged", message: "The file can't be read." };
  });
  await page.goto("/");
  const seen = await page.evaluate(async () => {
    const { ipc } = await import(/* @vite-ignore */ "/src/lib/ipc.ts" as string);
    const areas: string[][] = [];
    const stop = await ipc.onDataChanged((a: string[]) => areas.push(a));
    const start = await ipc.startState();
    const early = await ipc.financeQuery("goals").catch((e: unknown) => e);
    await ipc.startEmpty();
    await ipc.setLook({ hideAmounts: true });
    const account = await ipc.financeAction("save_account", { name: "My bank", type: "checking", currency: "EUR" });
    const unpicked = await ipc.previewStatement("/home/user/june.pdf", account.id, {}, null, null).catch((e: unknown) => e);
    const [file] = await ipc.acceptDropped(["/home/user/june.pdf"]);
    const preview = await ipc.previewStatement(file.path, account.id, {}, null, null);
    stop();
    await ipc.setLook({ hideAmounts: false });
    return { start, after: await ipc.startState(), early, areas, unpicked, status: preview.result.status };
  });
  expect(seen.start).toMatchObject({ state: "damaged", message: "The file can't be read.", settings: "ok" });
  expect(seen.after).toMatchObject({ state: "ok", message: null });
  expect(seen.early).toContain("isn't open");
  expect(seen.areas).toEqual([["finance"], ["settings"], ["finance"]]);
  expect(seen.unpicked).toContain("choose this file again");
  expect(seen.status).toBe("verified");
});
