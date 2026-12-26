import { drawEquity } from "./equity";
import { dollars, signedDollars } from "./format";
import { describeMisread, drawMisread } from "./misread";
import init, { Example, Lab, type Outcome, Switches } from "./wasm/fillbar_wasm";

const START = 100_000;
const SAMPLE_SIZE = 100;

const RULES = [
  {
    key: "fillBar",
    name: "Fill-bar stops",
    help: "Check the stop on the bar that filled the order, not just from the next bar on.",
  },
  {
    key: "gaps",
    name: "Gaps fill at the open",
    help: "When the open jumps past an order, fill at the open, not at the order’s price.",
  },
  {
    key: "splits",
    name: "Split adjustment",
    help: "A 10:1 split is not a 90% crash.",
  },
  {
    key: "ties",
    name: "Pessimistic ties",
    help: "If a bar could have hit stop or target first, assume the stop.",
  },
  {
    key: "slippage",
    name: "Slippage",
    help: "Market and stop orders fill 5 bps worse than quoted.",
  },
] as const;

type RuleKey = (typeof RULES)[number]["key"];
type State = Record<RuleKey, boolean>;

const HONEST: State = { fillBar: true, gaps: true, splits: true, ties: true, slippage: true };
const PRESETS: Record<string, State> = {
  honest: HONEST,
  bug: { ...HONEST, fillBar: false, gaps: false, slippage: false },
  naive: { fillBar: false, gaps: false, splits: false, ties: false, slippage: false },
};

function byId<T extends HTMLElement>(id: string): T {
  const node = document.getElementById(id);
  if (!node) throw new Error(`#${id} is missing`);
  return node as T;
}

function statRows(backtest: Outcome, truth: Outcome): HTMLTableRowElement[] {
  const factor = (o: Outcome) =>
    Number.isFinite(o.profit_factor) ? o.profit_factor.toFixed(2) : "no losses";
  const rows: [string, (o: Outcome) => string][] = [
    ["Net P&L", (o) => signedDollars(o.net_pnl)],
    ["Trades", (o) => String(o.trades)],
    ["Win rate", (o) => `${(o.win_rate * 100).toFixed(1)}%`],
    ["Profit factor", factor],
    ["Max drawdown", (o) => dollars(o.max_drawdown)],
  ];
  return rows.map(([name, value]) => {
    const row = document.createElement("tr");
    const head = document.createElement("th");
    head.scope = "row";
    head.textContent = name;
    const cells = [backtest, truth].map((o) => {
      const cell = document.createElement("td");
      cell.textContent = value(o);
      return cell;
    });
    row.append(head, ...cells);
    return row;
  });
}

async function main(): Promise<void> {
  await init();

  let seed = 1;
  let state: State = { ...PRESETS.bug! };
  const lab = new Lab(seed);
  const strategy = byId<HTMLSelectElement>("strategy");
  const example = () => (strategy.value === "Breakout" ? Example.Breakout : Example.Pullback);
  const switches = () =>
    new Switches(state.fillBar, state.gaps, state.splits, state.ties, state.slippage);

  const inputs = new Map<RuleKey, HTMLInputElement>();
  for (const rule of RULES) {
    const label = document.createElement("label");
    label.className = "switch";
    const input = document.createElement("input");
    input.type = "checkbox";
    input.setAttribute("role", "switch");
    input.setAttribute("aria-describedby", `${rule.key}-help`);
    input.addEventListener("change", () => {
      state = { ...state, [rule.key]: input.checked };
      renderBacktest();
    });
    const name = document.createElement("span");
    name.textContent = rule.name;
    const help = document.createElement("small");
    help.id = `${rule.key}-help`;
    help.textContent = rule.help;
    label.append(name, input, help);
    byId("switches").append(label);
    inputs.set(rule.key, input);
  }
  const presets = [...document.querySelectorAll<HTMLButtonElement>("[data-preset]")];
  for (const button of presets) {
    button.addEventListener("click", () => {
      state = { ...PRESETS[button.dataset.preset!]! };
      renderBacktest();
    });
  }

  let sampled = 0;
  let truth = lab.truth(example());

  function renderSample(): void {
    if (sampled === 0) return;
    const s = switches();
    byId("sample-label").textContent = `Average over ${sampled} random markets, this backtest says`;
    byId("hero").textContent = signedDollars(lab.sample_backtest(example(), s));
    byId("sample-truth").textContent =
      `The truth is ${signedDollars(lab.sample_truth(example()))}: ` +
      `nothing gained, and slippage paid.`;
    s.free();
  }

  function renderBacktest(): void {
    for (const [key, input] of inputs) input.checked = state[key];
    for (const button of presets) {
      const preset = PRESETS[button.dataset.preset!]!;
      const active = RULES.every(({ key }) => preset[key] === state[key]);
      button.setAttribute("aria-pressed", String(active));
    }
    const s = switches();
    const backtest = lab.backtest(example(), s);
    s.free();
    drawEquity(byId("chart"), {
      backtest: backtest.equity,
      truth: truth.equity,
      start: START,
      splitBar: lab.split_bar(),
    });
    byId("stats").replaceChildren(...statRows(backtest, truth));
    backtest.free();
    renderSample();
  }

  function renderMarket(): void {
    byId("market").textContent = `Market ${seed}: 750 bars, one 10:1 split`;
    truth.free();
    truth = lab.truth(example());
    const misread = lab.first_misread();
    byId("misread").hidden = misread === undefined;
    if (misread) {
      byId("misread-text").textContent = describeMisread(misread);
      drawMisread(byId("misread-chart"), misread);
      misread.free();
    }
    renderBacktest();
  }

  strategy.addEventListener("change", renderMarket);
  byId("next-market").addEventListener("click", () => {
    seed += 1;
    lab.open_market(seed);
    renderMarket();
  });

  let width = window.innerWidth;
  window.addEventListener("resize", () => {
    // Phones fire resize when the address bar hides; only the width matters.
    if (window.innerWidth === width) return;
    width = window.innerWidth;
    renderMarket();
  });

  renderMarket();

  // Fill the sample a few markets at a time so the page stays responsive.
  const grow = () => {
    const deadline = performance.now() + 12;
    while (sampled < SAMPLE_SIZE && performance.now() < deadline) sampled = lab.grow_sample();
    if (sampled === SAMPLE_SIZE || sampled % 10 === 0) renderSample();
    if (sampled < SAMPLE_SIZE) setTimeout(grow);
  };
  grow();
}

main().catch((error: unknown) => {
  console.error(error);
  byId("hero").textContent = "The demo could not start";
  byId("sample-truth").textContent = "This page needs a browser with WebAssembly.";
});
