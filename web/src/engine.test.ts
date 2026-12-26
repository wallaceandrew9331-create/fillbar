import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { Example, initSync, Lab, Switches } from "./wasm/fillbar_wasm";

const wasm = new URL("./wasm/fillbar_wasm_bg.wasm", import.meta.url);

/**
 * The same four numbers are checked against the native build in
 * python/tests/test_api.py. Exact equality: the page and the Python package
 * must be the same engine, not nearly the same.
 */
test("WebAssembly gives bit-identical results to the native engine", () => {
  initSync({ module: readFileSync(wasm) });
  const lab = new Lab(1);
  const honest = new Switches(true, true, true, true, true);
  const naive = new Switches(false, false, false, false, false);
  expect(lab.backtest(Example.Pullback, honest).net_pnl).toBe(-6244.565377854029);
  expect(lab.backtest(Example.Pullback, naive).net_pnl).toBe(3300.000000000029);
  expect(lab.backtest(Example.Breakout, honest).net_pnl).toBe(-2058.6379469130916);
  expect(lab.backtest(Example.Breakout, naive).net_pnl).toBe(27.255214081451413);
});
