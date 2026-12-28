import { expect, test } from "@playwright/test";
import { load } from "./app";

const HOSTILE = `<style>p{color:red}</style><meta http-equiv="refresh" content="0;url=https://example.com">
<p onclick="alert(1)">Hello page</p><script>parent.document.title = "owned"</script>
<a href="https://example.com">away</a><img src="https://example.com/x.png" onerror="alert(1)">
<form action="https://example.com"><button>send</button></form><iframe src="https://example.com"></iframe>
<svg><a xlink:href="https://example.com"><text>s</text></a></svg>`;

test("saved things are listed, opened, renamed, deleted and brought back", async ({ page }) => {
  await page.goto("/");
  await load(page);
  await page.evaluate(() => (window as any).app.nav.go({ kind: "library" }));
  await expect(page.getByRole("button", { name: /Trips/ })).toBeVisible();
  await page.getByRole("searchbox", { name: "Search the Library" }).fill("grocer");
  await expect(page.getByRole("button", { name: /Trips/ })).toHaveCount(0);
  await page.getByRole("searchbox", { name: "Search the Library" }).fill("");
  await page.getByRole("button", { name: /Trips/ }).click();
  await expect(page.getByRole("cell", { name: "Lisbon" })).toBeVisible();
  await page.getByRole("textbox", { name: "Title" }).fill("Journeys");
  await page.getByRole("textbox", { name: "Title" }).press("Enter");
  await expect(page.getByRole("heading", { name: "Journeys" })).toBeVisible();
  await page.getByRole("button", { name: "Delete" }).click();
  await expect(page.getByRole("button", { name: /Journeys/ })).toHaveCount(0);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(page.getByRole("button", { name: /Journeys/ })).toBeVisible();
});

test("a page from the model can't run scripts or lead anywhere", async ({ page }) => {
  const asked: string[] = [];
  page.on("request", (r) => r.url().includes("example.com") && asked.push(r.url()));
  await page.goto("/");
  await load(page);
  await page.evaluate(async (content) => {
    const app = (window as any).app;
    const item = await app.ipc.saveLibrary({ title: "Bad", kind: "html", content, origin: "assistant", asOf: null, chatId: null });
    app.nav.go({ kind: "library", itemId: item.id });
  }, HOSTILE);
  const frame = page.locator("iframe[title=Bad]");
  await expect(frame).toHaveAttribute("sandbox", "");
  const source = (await frame.getAttribute("srcdoc"))!;
  for (const bad of ["<script", "onclick", "onerror", "example.com", "<form", "<iframe", "refresh"]) expect(source).not.toContain(bad);
  await expect(page.frameLocator("iframe[title=Bad]").getByText("Hello page")).toBeVisible();
  await page.frameLocator("iframe[title=Bad]").getByText("away").click();
  await expect(page).not.toHaveTitle("owned");
  expect(asked).toEqual([]);
});

test("each kind of card is drawn", async ({ page }) => {
  await page.goto("/");
  await load(page);
  const cards = [
    ["chart", { type: "bar", labels: ["May"], series: [{ name: "Spent", values: [3] }] }, "img"],
    ["chart", { type: "pie", labels: ["Food"], series: [{ name: "Spent", values: [3] }] }, "img"],
    ["metric", { items: [{ label: "Left", value: "12" }] }, "12"],
    ["facts", { items: [{ label: "Bank", value: "Sample" }] }, "Sample"],
    ["list", { items: ["Milk"] }, "Milk"],
    ["text", "Some words", "Some words"],
    ["table", { columns: [{ key: "a", label: "A" }], rows: [] }, "No rows"],
    ["table", { nothing: true }, "This item can't be shown."],
  ] as const;
  for (const [i, [kind, content, seen]] of cards.entries()) {
    await page.evaluate(async ([kind, content, title]) => {
      const app = (window as any).app;
      const item = await app.ipc.saveLibrary({ title, kind, content, origin: "assistant", asOf: null, chatId: null });
      app.nav.go({ kind: "library", itemId: item.id });
    }, [kind, content, `Card ${i}`] as const);
    await expect(page.getByRole("heading", { name: `Card ${i}` })).toBeVisible();
    await expect(seen === "img" ? page.getByRole("img", { name: `Card ${i}` }) : page.getByRole("main").getByText(seen, { exact: true })).toBeVisible();
  }
});
