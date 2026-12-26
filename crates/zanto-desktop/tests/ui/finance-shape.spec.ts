import { test, expect } from "@playwright/test";
import { readFileSync } from "node:fs";
import { financeQuery } from "../../src/lib/mock/finance";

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
