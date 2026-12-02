import { chromium } from "playwright";
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { extname } from "node:path";

const types = { ".html": "text/html", ".css": "text/css", ".js": "text/javascript", ".wasm": "application/wasm", ".data": "application/octet-stream" };
const server = createServer(async (request, response) => {
  const path = new URL(request.url, "http://localhost").pathname;
  const name = path === "/overeaten/" ? "index.html" : /^\/overeaten\/([\w.-]+)$/.exec(path)?.[1];
  try {
    if (!name || !types[extname(name)]) throw Error();
    const bytes = await readFile(new URL(`../dist/web/${name}`, import.meta.url));
    response.writeHead(200, { "Content-Type": types[extname(name)], "Access-Control-Allow-Origin": "*" });
    response.end(bytes);
  } catch {
    response.writeHead(404).end();
  }
});
await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
const browser = await chromium.launch({ args: ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });
try {
  const page = await browser.newPage();
  if (!process.argv[2]) await page.addInitScript(() => { globalThis.oveReplay = true; });
  page.on("pageerror", error => console.error(error.message));
  page.on("console", message => { if (["error", "warning"].includes(message.type())) console.error(message.text()); });
  const address = process.argv[2] ?? `http://127.0.0.1:${server.address().port}/overeaten/`;
  await page.goto(address);
  const context = page;
  const screen = name => context.locator(`canvas[data-screen="${name}"]`).waitFor({ timeout: name === "Result" ? 300_000 : 60_000 });
  const press = async key => {
    await page.keyboard.down(key);
    await page.waitForTimeout(350);
    await page.keyboard.up(key);
    await page.waitForTimeout(350);
  };
  await screen("Title");
  await context.locator("canvas").click();
  const confirm = page.getByRole("button", { name: "A", exact: true });
  await confirm.click({ delay: 350 });
  await screen("Heroes");
  await page.getByRole("button", { name: "B", exact: true }).click({ delay: 350 });
  await screen("Title");
  for (const next of ["Heroes", "Levels", "Dining"]) {
    await press("Enter");
    await screen(next);
    console.log(next);
  }
  await press("ArrowUp");
  await press("Enter");
  await screen("Result");
  console.log("Played through the closing bell to the bill");
} finally {
  await browser.close();
  server.close();
}
