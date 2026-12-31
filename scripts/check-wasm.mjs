// Exercise the compiled fixture module in a standards-compatible WASM engine.
// This is a runtime test of the module, not a browser layout test.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';

const path = process.argv[2] ?? new URL('../lab/target/wasm32-unknown-unknown/web/spanvisor_web.wasm', import.meta.url);
const { instance } = await WebAssembly.instantiate(await readFile(path), {});
const wasm = instance.exports;
assert.equal(wasm.spanvisor_contract_probe(), 1, "early stop + serial fallback + shared budget");
function run(end, cap, mode) {
    const length = wasm.spanvisor_demo(end, cap, mode);
    assert.ok(length > 0 && length < 4096);
    return new TextDecoder().decode(Uint8Array.from({length}, (_, index) => wasm.spanvisor_result_byte(index)));
}
const full = run(22528, 512, 1).split('|');
assert.deepEqual(full.slice(0, 3), ['22528', '333', '365']);
assert.deepEqual(full.slice(5), ['image/bmp', '96 × 64', 'windows-1251', 'true', 'Passed']);
const preview = run(576, 512, 0).split('|');
assert.equal(preview[0], '576');
assert.equal(preview[1], '64');
assert.equal(preview[5], 'image/bmp');
assert.match(preview[7], /WouldExtend/);
assert.equal(preview[8], 'WouldCheck');
const limited = run(22528, 32, 1).split('|');
assert.equal(limited[1], '32');
assert.match(limited[6], /Limit/);
assert.equal(run(22528, 512, 2), 'failed');
assert.equal(run(0, 512, 0).split('|')[1], '0');
assert.equal(wasm.spanvisor_result_byte(0xffffffff), 0);
console.log('WASM fixture runtime: PASS (Node.js; not browser UI)');
