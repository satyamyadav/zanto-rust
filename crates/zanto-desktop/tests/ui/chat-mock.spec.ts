import { test, expect, type Page } from "@playwright/test";
import { load } from "./app";

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => ((window as any).__mockDelay = 0));
  await page.goto("/");
  await load(page);
});

/** Send one message and answer each question. What came is returned, and what was saved. */
const talk = (page: Page, text: string, answers: unknown[] = [], stopAfter = 0) =>
  page.evaluate(
    async ([text, answers, stopAfter]) => {
      const { ipc } = (window as any).app;
      const events: any[] = [];
      const asks: any[] = [];
      let ended = () => {};
      const end = new Promise<void>((r) => (ended = r));
      await ipc.onAsk((ask: any) => {
        asks.push(ask);
        void ipc.answer(ask.id, answers[asks.length - 1]);
      });
      await ipc.onTurn((e: any) => {
        events.push(e);
        if (events.length === stopAfter) void ipc.stopTurn(e.chatId);
        if (e.type === "turn_ended") ended();
      });
      const { chatId, turnId } = await ipc.sendMessage(null, text);
      await end;
      const { messages } = await ipc.readChat(chatId, null, 50);
      const { chats } = await ipc.listChats({ archived: false, offset: 0, limit: 10 });
      const own = events.every((e) => e.chatId === chatId && e.turnId === turnId);
      return { events, asks, messages, state: chats[0].state, own };
    },
    [text, answers, stopAfter] as const,
  );

test("an answer streams with steps and cards, and is saved as it was shown", async ({ page }) => {
  const { events, messages, state, own } = await talk(page, "What did I buy? And what next?");
  const types = [...new Set(events.map((e) => e.type))];
  expect(types).toEqual([
    "turn_started", "turn_thinking", "turn_text", "turn_tool", "turn_block", "turn_tool_done", "turn_next_steps", "turn_ended",
  ]);
  expect([own, state]).toEqual([true, "idle"]);
  const [question, steps, answer] = messages;
  expect(question).toMatchObject({ role: "user", text: "What did I buy? And what next?" });
  expect(steps).toMatchObject({ text: "Let me look.", tools: [{ name: "find_transactions", ok: true }] });
  expect(steps.blocks[0].data.rows.length).toBeGreaterThan(0);
  expect(answer.nextSteps.map((s: any) => s.from)).toEqual(["app", "app", "assistant"]);
  const streamed = events.filter((e) => e.type === "turn_text").map((e) => e.text).join("");
  expect(streamed).toBe(steps.text + answer.text);
});

test("an error and Stop keep the text so far", async ({ page }) => {
  const failed = await talk(page, "bad key please");
  expect(failed.events.at(-1)).toMatchObject({ state: "failed", error: { code: "bad_key" } });
  expect(failed.messages.at(-1)).toMatchObject({ text: "Let me think about", state: "failed" });
  expect(failed.state).toBe("failed");
  const stopped = await talk(page, "a slow one", [], 6);
  expect(stopped.events.at(-1)).toMatchObject({ state: "stopped" });
  expect(stopped.messages.at(-1)).toMatchObject({ state: "stopped" });
  expect(stopped.messages.at(-1).text).toContain("This is");
});

for (const [text, answers, kinds, ok] of [
  ["read a file", ["chat"], ["file"], [true]],
  ["delete them", ["no"], ["confirm"], [false]],
  ["two questions", ["once", "always"], ["file", "site"], [true, true]],
  ["a form", [{ account: "Everyday" }], ["form box"], [true]],
  // A skipped form is no failed step, as in Rust.
  ["an inline form", ["no"], ["form inline"], [true]],
] as const) {
  test(`the assistant asks: ${text}`, async ({ page }) => {
    const { asks, messages, state } = await talk(page, text, [...answers]);
    expect(asks.map((a) => [a.kind, a.place].filter(Boolean).join(" "))).toEqual(kinds);
    expect(messages.flatMap((m: any) => m.tools.map((t: any) => t.ok))).toEqual(ok);
    expect(state).toBe("idle");
  });
}
