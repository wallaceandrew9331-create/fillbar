import { signedDollars } from "./format";
import { el, path } from "./svg";
import type { Misread } from "./wasm/fillbar_wasm";

const HEIGHT = 280;

export function describeMisread(m: Misread): string {
  const later = m.bars_later === 1 ? "one bar later" : `${m.bars_later} bars later`;
  return (
    `On bar ${m.bar} the price fell to a Pullback buy order and kept falling through its stop. ` +
    `That trade lost ${signedDollars(m.real_pnl).slice(1)}. My harness only looked for exits from ` +
    `the next bar on, so it missed the stop, saw the price reach the target ${later}, and ` +
    `reported ${signedDollars(m.reported_pnl)}.`
  );
}

/** The fill bar twice: as a backtest sees it, and as it was traded. */
export function drawMisread(host: HTMLElement, m: Misread): void {
  const width = host.clientWidth;
  const ticks = m.ticks;
  const first = ticks[0] ?? 0;
  const last = ticks[ticks.length - 1] ?? 0;
  const high = ticks.reduce((a, b) => Math.max(a, b), -Infinity);
  const low = ticks.reduce((a, b) => Math.min(a, b), Infinity);

  const top = 28;
  const bottom = HEIGHT - 14;
  const labels = 104;
  const candleX = 44;
  const left = 100;
  const right = width - labels;
  const y = (p: number) => bottom - ((p - low) / (high - low)) * (bottom - top);
  const x = (i: number) => left + (i / (ticks.length - 1)) * (right - left);

  const filled = ticks.findIndex((p) => p <= m.entry);
  const stopped = ticks.findIndex((p, i) => i >= filled && p <= m.stop);

  const svg = el("svg", {
    viewBox: `0 0 ${width} ${HEIGHT}`,
    height: HEIGHT,
    role: "img",
    "aria-label":
      `Bar ${m.bar}: opened at ${first.toFixed(2)}, bought at ${m.entry.toFixed(2)}, ` +
      `then hit the stop at ${m.stop.toFixed(2)}.`,
  });
  svg.append(
    el("text", { x: candleX, y: 14, "text-anchor": "middle" }, "The bar"),
    el("text", { x: left, y: 14 }, "Inside it, tick by tick"),
  );

  // Keep the two labels readable when entry and stop are close together.
  const entryY = y(m.entry);
  const stopY = y(m.stop);
  const spread = Math.max(0, 16 - (stopY - entryY)) / 2;
  for (const [name, price, at, labelY] of [
    ["Buy", m.entry, entryY, entryY - spread],
    ["Stop", m.stop, stopY, stopY + spread],
  ] as const) {
    svg.append(
      el("line", { class: "reference", x1: 12, x2: right + 6, y1: at, y2: at }),
      el("text", { x: right + 12, y: labelY + 4 }, `${name} ${price.toFixed(2)}`),
    );
  }

  const body = Math.max(1, Math.abs(y(first) - y(last)));
  svg.append(
    el("line", { class: "candle", x1: candleX, x2: candleX, y1: y(high), y2: y(low) }),
    el("rect", {
      class: "candle",
      x: candleX - 9,
      y: Math.min(y(first), y(last)),
      width: 18,
      height: body,
      rx: 2,
    }),
    el("path", {
      class: "line truth",
      d: path(Array.from(ticks, (p, i) => [x(i), y(p)] as const)),
    }),
  );
  for (const [i, price] of [
    [filled, m.entry],
    [stopped, m.stop],
  ] as const) {
    if (i >= 0) svg.append(el("circle", { class: "dot truth", cx: x(i), cy: y(price), r: 6 }));
  }
  host.replaceChildren(svg);
}
