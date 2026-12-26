import { expect, test } from "vitest";
import { niceTicks, signedDollars } from "./format";

test("dollars carry an explicit sign", () => {
  expect(signedDollars(6548.4)).toBe("+$6,548");
  expect(signedDollars(-2894)).toBe("−$2,894");
  expect(signedDollars(-0.2)).toBe("$0");
});

test("ticks are round numbers inside the range", () => {
  expect(niceTicks(93_400, 107_900, 4)).toEqual([95_000, 100_000, 105_000]);
  expect(niceTicks(100_000, 100_000, 4)).toEqual([100_000]);
  for (const t of niceTicks(-3.7, 12.1, 5)) {
    expect(t).toBeGreaterThanOrEqual(-3.7);
    expect(t).toBeLessThanOrEqual(12.1);
  }
});
