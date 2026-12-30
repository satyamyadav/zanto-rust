// @ts-nocheck: the globals of WebdriverIO have no types without another package.
// The real app under WebdriverIO, started by scripts/e2e.sh, which sets the variables.
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { fakeOllama, MODEL } from "./fake-ollama.js";

const { E2E_APP, E2E_EVIDENCE, E2E_MODEL, ZANTO_HOME } = process.env;
if (!E2E_APP || !E2E_EVIDENCE || !ZANTO_HOME) throw new Error("Start this with scripts/e2e.sh.");

export const config = {
  runner: "local",
  specs: [E2E_MODEL ? "./model.e2e.js" : "./flow.e2e.js"],
  maxInstances: 1,
  capabilities: [{ browserName: "tauri", "tauri:options": { application: E2E_APP } }],
  services: [["@wdio/tauri-service", { driverProvider: "embedded", captureBackendLogs: true }]],
  framework: "mocha",
  reporters: ["spec"],
  logLevel: "warn",
  outputDir: E2E_EVIDENCE,
  // A local model can take minutes for one sentence. A step builds on the one before it.
  mochaOpts: { bail: true, timeout: E2E_MODEL ? 1_800_000 : 120_000 },
  waitforTimeout: E2E_MODEL ? 600_000 : 15_000,

  // Before the service starts the app: the assistant is on, set up as a user would have it.
  async onPrepare() {
    // The one file the test can "drop" (lib.rs).
    process.env.ZANTO_E2E_DROPPED = fileURLToPath(new URL("./rent.csv", import.meta.url));
    const address = E2E_MODEL ? undefined : await fakeOllama(join(E2E_EVIDENCE, "model.log"));
    const settings = {
      version: 1,
      assistant: { on: true, provider: "ollama", model: E2E_MODEL || MODEL },
      providers: address ? { ollama: { address } } : {},
    };
    writeFileSync(join(ZANTO_HOME, "settings.json"), JSON.stringify(settings, null, 2));
  },

  // Else the service looks for tauri-plugin-wdio before each look-up, 5 s each time. zanto has one
  // window and only the server plugin; choosing the window switches that look-up off.
  async before() {
    await browser.switchToWindow(await browser.getWindowHandle());
    // A window that is covered or minimized draws no frames: a sheet would never finish
    // closing, and the test would fail because somebody used the Mac meanwhile.
    await $("main").waitForExist();
    await browser.execute(() => {
      window.requestAnimationFrame = (draw) => setTimeout(() => draw(performance.now()), 16);
      window.cancelAnimationFrame = (id) => clearTimeout(id);
      const still = document.createElement("style");
      still.textContent = "*, *::before, *::after { transition: none !important; animation: none !important; }";
      document.head.append(still);
    });
  },
};
