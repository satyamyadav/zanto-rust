// @ts-nocheck: plain JavaScript like the rest of this folder.
// The parts of Ollama's API that zanto uses, with scripted tool calls instead of a model.
import { appendFileSync } from "node:fs";
import { createServer } from "node:http";

export const MODEL = "e2e-script";
/** What the "model" says after every tool: false, so zanto must not show it after a change. */
export const CLAIM = "I added a tea transaction for 5 USD.";

/** What the "model" does with each sentence of the test. */
const SCRIPT = {
  "I spent 5 dollars on tea": ["add_transaction", { amount: 5, name: "tea", direction: "out" }],
  "I spent 5 dollars on coffee from Everyday": ["add_transaction", { amount: 5, name: "coffee", direction: "out", account: "Everyday" }],
  "I spent 5 euros on cake from Everyday": ["add_transaction", { amount: 5, name: "cake", direction: "out", account: "Everyday" }],
  "move 100 dollars from Everyday to Travel": ["add_transfer", { amount: 100, from_account: "Everyday", to_account: "Travel" }],
  "I spent 7 euros on lunch": ["add_transaction", { amount: 7, name: "lunch", direction: "out" }],
  "show my spending by category": ["report", { show: "spending", by: "category" }],
  "I spent 3 dollars on juice from Everyday": ["add_transaction", { amount: 3, name: "juice", direction: "out", account: "Everyday" }],
};
/** After this sentence's tool the "model" never finishes, as a very slow one. */
const SILENT = "juice";

/** The next message of the model: the tool call for a new sentence, words after a tool. null:
 * no answer. */
function reply(messages) {
  const last = messages.at(-1);
  if (last.role === "tool") {
    const asked = String(messages.findLast((m) => m.role === "user").content);
    return asked.includes(SILENT) ? null : { content: CLAIM };
  }
  const text = String(last.content);
  // The longest first: one sentence can contain another.
  const known = Object.keys(SCRIPT).sort((a, b) => b.length - a.length).find((s) => text.includes(s));
  if (!known) return { content: "This sentence isn't in the script of the test." };
  const [name, args] = SCRIPT[known];
  return { content: "", tool_calls: [{ function: { name, arguments: args } }] };
}

/** Starts on a free port of this computer only. Every request and answer goes into `log`. */
export async function fakeOllama(log) {
  const server = createServer((request, response) => {
    let body = "";
    request.on("data", (part) => (body += part));
    request.on("end", () => {
      const asked = body ? JSON.parse(body) : {};
      const send = (status, value) => {
        response.writeHead(status, { "content-type": "application/json" });
        response.end(`${JSON.stringify(value)}\n`);
      };
      const note = (answer) =>
        appendFileSync(log, `${JSON.stringify({ path: request.url, last: asked.messages?.at(-1), answer })}\n`);
      if (request.url === "/api/tags") return send(200, { models: [{ name: MODEL, size: 1 }] });
      if (request.url === "/api/show") {
        return send(200, { model_info: { "e2e.context_length": 32768 }, capabilities: ["completion", "tools"] });
      }
      if (request.url === "/api/ps") return send(200, { models: [] });
      if (request.url === "/api/chat") {
        const said = reply(asked.messages);
        if (!said) return note("nothing");
        const message = { role: "assistant", ...said };
        note(message);
        return send(200, { model: MODEL, message, done: true, prompt_eval_count: 1, eval_count: 1 });
      }
      note("not known");
      send(404, { error: `${request.url} isn't part of the fake model` });
    });
  });
  await new Promise((ready) => server.listen(0, "127.0.0.1", ready));
  server.unref();
  return `http://127.0.0.1:${server.address().port}`;
}
