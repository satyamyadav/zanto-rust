import { test, expect } from "@playwright/test";
import { readFileSync } from "node:fs";
import { financeAction, financeQuery, importStatement, readStatement } from "../../src/lib/mock/finance";

// The Rust test `responses_match_the_fixture_the_mock_is_checked_against` proves the
// fixture has the real backend's shapes. The mock may leave fields out, but may not
// invent or change any: an invented `balance` once hid a bug that reset real accounts.
const real = JSON.parse(readFileSync("contract/fixtures/finance_queries.json", "utf8")).response;

function differences(mock: any, real: any, path: string): string[] {
  if (Array.isArray(mock) && Array.isArray(real)) {
    // Goals differ by kind, so compare with a real item of the same kind.
    return mock.flatMap((m, i) =>
      differences(m, real.find((r) => r?.kind === m?.kind) ?? real[0], `${path}[${i}]`),
    );
  }
  if (mock && real && typeof mock === "object" && typeof real === "object") {
    return Object.keys(mock).flatMap((k) =>
      k in real ? differences(mock[k], real[k], `${path}.${k}`) : [`${path}.${k} is not in the real response`],
    );
  }
  return typeof mock === typeof real ? [] : [`${path} is ${typeof mock}, really ${typeof real}`];
}

for (const query of ["accounts", "overview", "list_transactions"]) {
  test(`mock finance "${query}" matches the real backend`, async () => {
    expect(differences(await financeQuery(query, {}), real[query], query)).toEqual([]);
  });
}

test("mock statements match the real backend", async () => {
  const args = (path: string) => ({ path, accountId: 1, choices: {}, password: null });
  const same = (mock: any, name: string) => expect(differences(mock, real[name], name)).toEqual([]);
  same(await readStatement(args("/scan.pdf")), "import_refused");
  same(await readStatement(args("/unclear.csv")), "import_asks");
  const held = await importStatement(args("/broken.csv"));
  same(held, "import_held");
  same(await financeQuery("statements", {}), "statements");
  same(await financeQuery("statement", { id: held.statement_id }), "statement");
  await importStatement(args("/overlap.csv"));
  same(await financeQuery("reviews", {}), "reviews");
  await financeAction("save_rate", { from: "INR", rate: 0.04 });
  same(await financeQuery("accounts", {}), "accounts");
  const changes = await financeQuery("changes", {});
  same(changes, "changes");
  same(await financeAction("undo", { id: changes.changes[0].id }), "undone");
});
