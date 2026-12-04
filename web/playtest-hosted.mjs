// Overeaten as the gizlet.io player runs it: the page in a frame sandboxed without
// allow-same-origin, on another origin than the host page, which reads the keys through gizlet-input
// and keeps the game's saves. Run after ./scripts/dev.sh web.
import { chromium } from "playwright";
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { extname, join } from "node:path";

// gizlet-input, which the page loads from /sdk/input/ on its own host: gizlet/device-input's web/src
// (./scripts/dev.sh test-web passes the copy Cargo.lock pins).
const sdk = process.env.GIZLET_INPUT_SDK;
if (!sdk) throw Error("Set GIZLET_INPUT_SDK to gizlet/device-input's web/src, or run ./scripts/dev.sh test-web");

/** A page built for a site without /sdk/ loads gizlet-input from gizlet.io: answered from GIZLET_INPUT_SDK too. */
async function routeSdk(page) {
  await page.route("https://gizlet.io/sdk/input/**", async route => {
    const file = new URL(route.request().url()).pathname.replace(/^\/sdk\/input\/(?:\d+\.\d+\.\d+\/)?/, "");
    const body = await readFile(join(sdk, file === "1.js" ? "index.js" : file));
    await route.fulfill({ body, contentType: "text/javascript", headers: { "access-control-allow-origin": "*" } });
  });
}

const types = { ".html": "text/html", ".css": "text/css", ".js": "text/javascript", ".wasm": "application/wasm", ".data": "application/octet-stream" };
const HOST = `<!doctype html><meta charset="utf-8"><title>player</title>
<style>html,body{margin:0;height:100%;background:#000}iframe{width:100%;height:100%;border:0;display:block}</style>
<script type="importmap">{ "imports": { "gizlet-input": "/sdk/input/1.js" } }</script>
<iframe id="game" sandbox="allow-scripts" tabindex="-1"></iframe>
<script type="module">
  import { connectFrame } from "gizlet-input";
  const iframe = document.getElementById("game");
  window.saved = {};
  window.host = connectFrame(iframe, { storage: { load: () => window.saved, save: (k, v) => { if (v === null) delete window.saved[k]; else window.saved[k] = v; } } });
  iframe.src = new URL("/overeaten/", location.href.replace("127.0.0.1", "localhost")).href;
</script>`;

const server = createServer(async (request, response) => {
  const path = new URL(request.url, "http://localhost").pathname;
  const sdkFile = /^\/sdk\/input\/(?:\d+\.\d+\.\d+\/)?([\w.-]+\.js)$/.exec(path)?.[1];
  if (sdkFile) {
    try {
      const body = await readFile(join(sdk, sdkFile === "1.js" ? "index.js" : sdkFile));
      response.writeHead(200, { "Content-Type": "text/javascript", "Access-Control-Allow-Origin": "*" });
      return response.end(body);
    } catch {
      return response.writeHead(404).end();
    }
  }
  if (path === "/host.html") {
    response.writeHead(200, { "Content-Type": "text/html" });
    return response.end(HOST);
  }
  const name = path === "/overeaten/" ? "index.html" : /^\/overeaten\/([\w.-]+)$/.exec(path)?.[1];
  try {
    if (!name || !types[extname(name)]) throw Error();
    let bytes = await readFile(new URL(`../dist/web/${name}`, import.meta.url));
    // As a web package has it, whatever the build was for: gizlet-input from /sdk/ on the same host.
    if (name === "index.html") bytes = Buffer.from(bytes.toString().replace(/"gizlet-input": "[^"]*"/, '"gizlet-input": "/sdk/input/1.js"'));
    // As gizlet.io serves them under /play/... (gizlet/gizlet src/play.ts): a sandbox CSP allowing this host.
    const headers = { "Content-Type": types[extname(name)], "Access-Control-Allow-Origin": "*" };
    const self = `http://${request.headers.host}`;
    if (name.endsWith(".html")) headers["Content-Security-Policy"] = `sandbox allow-scripts allow-pointer-lock; default-src ${self} data: blob:; script-src ${self} blob: 'unsafe-inline' 'unsafe-eval' 'wasm-unsafe-eval'; style-src ${self} 'unsafe-inline'; base-uri 'none'; form-action 'none'`;
    response.writeHead(200, headers);
    response.end(bytes);
  } catch {
    response.writeHead(404).end();
  }
});
await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
const port = server.address().port;
const browser = await chromium.launch({ args: ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });
try {
  const page = await browser.newPage({ viewport: { width: 1024, height: 576 } });
  await routeSdk(page);
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.addInitScript(() => { globalThis.oveReplay = true; });
  await page.goto(`http://127.0.0.1:${port}/host.html`);
  const game = page.frameLocator("#game");
  const screen = name => game.locator(`canvas[data-screen="${name}"]`).waitFor({ timeout: name === "Result" ? 300_000 : 60_000 });
  const press = async key => {
    await page.keyboard.down(key);
    await page.waitForTimeout(350);
    await page.keyboard.up(key);
    await page.waitForTimeout(350);
  };
  await screen("Title");
  // The host page keeps the focus; the frame only gets the state.
  await page.evaluate(() => { document.activeElement?.blur(); window.focus(); });
  if (await game.locator("html.hosted").count() !== 1) throw Error("The page did not see the player");
  if (await game.locator(".grip").first().isVisible()) throw Error("The case's buttons show inside the player");
  const savedLanguage = () => page.evaluate(() => window.saved["io.gizlet.overeaten.progress.v1"]?.match(/^lang (\w+)/m)?.[1]);
  await press("KeyO");
  const first = await savedLanguage();
  if (!first) throw Error("The language change was not saved by the host");
  // Reloading the frame restores the save from the host.
  const reloaded = page.waitForEvent("framenavigated", (f) => f !== page.mainFrame());
  await page.evaluate(() => { const f = document.getElementById("game"); f.src = f.src; });
  await reloaded;
  await screen("Title");
  await page.waitForTimeout(500);
  await press("KeyO");
  if (await savedLanguage() === first) throw Error("The language was not restored from the host's save");
  // Escape and Tab belong to the browser: they do not act as B or Select.
  await press("KeyK");
  await screen("Heroes");
  await press("Escape");
  await press("Tab");
  await page.waitForTimeout(500);
  if (await game.locator('canvas[data-screen="Heroes"]').count() !== 1) throw Error("Escape or Tab acted in the game");
  await press("KeyJ");
  await screen("Title");
  // The on-screen buttons of the player's case.
  await page.evaluate(() => window.host.press("touch", "a"));
  await page.waitForTimeout(200);
  await page.evaluate(() => window.host.release("touch"));
  await screen("Heroes");
  for (const next of ["Levels", "Dining"]) {
    await press("Enter");
    await screen(next);
    console.log(next);
  }
  await press("ArrowUp");
  await press("Enter");
  await screen("Result");
  if (errors.length) throw Error(`Page errors: ${errors.join("; ")}`);
  console.log("Played inside the sandboxed player frame through to the bill");

  // A real meal, without the replay: the frame never has the focus, and the game must not pause
  // for that; it pauses when the player page goes to the background.
  // One game at a time: software WebGL on CI is slow with two.
  await page.close();
  const live = await browser.newPage({ viewport: { width: 1024, height: 576 } });
  await routeSdk(live);
  live.on("pageerror", error => errors.push(error.message));
  await live.goto(`http://127.0.0.1:${port}/host.html`);
  const liveGame = live.frameLocator("#game");
  const liveScreen = name => liveGame.locator(`canvas[data-screen="${name}"]`).waitFor({ timeout: 120_000 });
  const livePress = async key => { await live.keyboard.down(key); await live.waitForTimeout(350); await live.keyboard.up(key); await live.waitForTimeout(350); };
  await liveScreen("Title");
  for (const next of ["Heroes", "Levels", "Dining"]) {
    await livePress("Enter");
    await liveScreen(next);
  }
  await live.waitForTimeout(1500);
  if (await liveGame.locator('canvas[data-paused="true"]').count()) throw Error("The meal paused while the player was in front");
  await live.evaluate(() => { Object.defineProperty(document, "hidden", { value: true, configurable: true }); });
  await liveGame.locator('canvas[data-paused="true"]').waitFor({ timeout: 5_000 });
  if (errors.length) throw Error(`Page errors: ${errors.join("; ")}`);
  console.log("The meal ran while the player was in front, and paused when it went to the background");
} finally {
  await browser.close();
  server.close();
}
