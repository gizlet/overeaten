import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { performance } from "node:perf_hooks";

const module = await WebAssembly.compile(await readFile(process.argv[2]));
assert.deepEqual(WebAssembly.Module.imports(module), []);
const { exports: game } = await WebAssembly.instantiate(module, {});
function frame(buttons, leftX = 0, delta = 1 / 60) {
  const address = game.gizlet_frame_v1(buttons, leftX, 0, 0, 0, 0, 0, delta);
  return new Uint8Array(game.memory.buffer, address, 320 * 240 * 4);
}
function visitorX(pixels) {
  let sum = 0;
  let count = 0;
  for (let offset = 0; offset < pixels.length; offset += 4) {
    if (pixels[offset] !== 0x57 || pixels[offset + 1] !== 0xd4 || pixels[offset + 2] !== 0xbb) continue;
    sum += (offset / 4) % 320;
    count++;
  }
  return count ? sum / count : null;
}
const confirm = 1 << 4;
const back = 1 << 5;
assert.equal(visitorX(frame(0)), null);
assert.equal(visitorX(frame(back)), null);
const start = visitorX(frame(confirm));
assert.ok(start !== null);
for (let index = 0; index < 12; index++) frame(0, 0.9);
const afterStick = visitorX(frame(0));
assert.ok(afterStick > start);
for (let index = 0; index < 12; index++) frame(1 << 3, -0.01);
assert.ok(visitorX(frame(0)) > afterStick);
assert.equal(visitorX(frame(back)), null);
assert.equal(visitorX(frame(0)), null);
frame(confirm);
const elapsed = [];
for (let index = 0; index < 600; index++) {
  const before = performance.now();
  frame(0);
  elapsed.push(performance.now() - before);
}
elapsed.sort((left, right) => left - right);
console.log(`600 guest simulation + draw frames, p50 ${elapsed[300].toFixed(3)} ms, p95 ${elapsed[570].toFixed(3)} ms`);
for (let index = 0; index < 1200; index++) frame(0, 0, 0.1);
const closing = frame(0);
const center = (120 * 320 + 160) * 4;
assert.deepEqual([...closing.slice(center, center + 4)], [0xca, 0x5b, 0x50, 255]);
assert.equal(visitorX(frame(confirm)), null);
frame(0);
assert.equal(visitorX(frame(confirm)), start);
