// phases: 6
// 首批备货分批方案（#61）。数据全部是合成样例，种子在 seed/s61.rs。
// 候选和证据由种子写入，参数、成本方案和报价走产品自己的命令；载入默认参数、填写、试算、
// 保存和重新打开都在界面上操作。界面还没有参数编辑页，用命令代替。#68 起定款在选品报告里按候选完成，
// 第 6 阶段的评分、结论、清单和定款走报告页用的命令，再看报告页写的是不是同样的原因；
// 报告页上的填写和提交由 s68 和 s68f 验收。
// 1：空库，列出缺项，载入默认参数（先失败一次），补齐参数和报价。
// 2：重启后不重复载入；Agent 先试算；填写、试算、保存、重新打开，独立核算；出处。
// 3：重启后保留；超过资金上限；参数、售价变化或补录来源后过期，重新保存后恢复。
// 4：读取、刷新、试算和保存失败；填写错误；自定义日销；起订量；未保存的输入。
// 5：只用键盘；Agent 读取方案、提交报告；备份与恢复。
// 6：定款关口的四种情况：没有方案、超过上限、过期、满足；最高占用恰好等于上限和超出一分。

const PAGE = "ops-replenishment";
/** 种子按这两个关键词找任务。 */
const MAIN = "厨房沥水垫";
const GATE = "关口核对";
const TITLE = {
  B0TEST0001: "合成样品 厨房台面硅胶沥水垫 加厚防滑可折叠 灰色两片装",
  B0TEST0002: "合成样品 还缺证据",
  B0TEST0003: "合成样品 关口核对",
  B0TEST0004: "合成样品 后补市场证据",
};
const SAVED = "已保存的方案";
const TRIAL = "试算结果（未保存）";
const STALE = "已过期，需要重新测算";
const UNAVAILABLE = "运营数据暂不可用，请稍后重试。";
const EDITED = "表单已改动，下面仍是改动前的结果，请重新试算。";
const LABELS = {
  orderUnits: "下单件数（件）",
  minimumOrder: "起订量（件）",
  productionDays: "生产天数（天）",
  depositPercent: "定金比例（%）",
  adCostUsd: "单件广告费（USD）",
};
/** 主流程里人工填写的值，下单件数和日销留空。 */
const FILLED = {
  minimumOrder: "100",
  productionDays: "10",
  depositPercent: "40",
  adCostUsd: "2.5",
};
/** 重新打开后，页面列出的上次人工填写的值。 */
const TYPED_ONCE = [
  "起订量 100 件",
  "生产天数 10 天",
  "定金比例 40 %",
  "单件广告费 2.5 USD",
];
const BLANK = Object.fromEntries(Object.keys(LABELS).map((name) => [name, ""]));
/** 独立核算的输入。DEFAULTS 是表单全部留空时应取的值，后两个是改动后的。 */
const DEFAULTS = {
  cap: "50000",
  price: "12.39",
  sales: [
    [0, "10.5"],
    [14, "21"],
    [28, "35"],
  ],
  production: 7,
  deposit: "0.3",
  ad: "2.478",
  minimum: 10,
  safety: 7,
};
const FROM_FORM = {
  ...DEFAULTS,
  production: 10,
  deposit: "0.4",
  ad: "2.5",
  minimum: 100,
};
/** 把资金占用上限调到低于最高占用。 */
const CAPPED = { ...DEFAULTS, cap: "20000" };
/** 第 3 阶段之后：安全天数改为 8，售价改为 12.99，单件广告费录入为 3 美元。 */
const UPDATED = { ...DEFAULTS, price: "12.99", ad: "3", safety: 8 };
/** 第 6 阶段的关口候选：售价没变，单件广告费录入为 1 美元，上限先调到 20,000 元。 */
const GATED = { ...CAPPED, ad: "1", safety: 8 };

// —— 独立核算：按 docs/first-batch-plan.md 的公式从头算一遍 ——
// 件数和金额全部用整数或分数（[分子, 分母]），没有浮点。日期用 1970 年起的天数。

/** 默认的补货参数，抄自文档里的表。安全天数会改，放在每次的输入里。 */
const RULES = {
  receive: 7,
  receivePeak: 14,
  peakMonths: ["10", "11", "12"],
  ownWarehouse: 3,
  qc: 7,
  handover: 1,
  labelsPerDay: 200,
  labelMargin: 1,
  coverDays: 90,
  payoutDays: 14,
  sellOutDays: 90,
  stockMin: 28,
  stockMax: 60,
  stockMaxPeak: 45,
};
/** 合成样例的成本口径，和 parameters() 写入的一致。 */
const GOODS = {
  purchase: "7.99",
  handling: "0.70",
  perCarton: 10,
  cartonKg: "2",
  volumeCm3: "432",
  commission: "0.15",
  fulfillment: "4.20",
  storage: "0.70",
  capital: "0.02",
  fx: "7",
};
const AIR = "示例货代|空运|美西";
const SEA = "示例货代|海运|美西";
const ROUTES = { [AIR]: ["9", 2], [SEA]: ["4", 23] };

const MICRO = 1000000n;
const abs = (n) => (n < 0n ? -n : n);
const whole = (n) => [BigInt(n), 1n];
function dec(text) {
  const [head, part = ""] = String(text).split(".");
  return [BigInt(head + part), 10n ** BigInt(part.length)];
}
const plus = ([a, b], [c, d]) => [a * d + c * b, b * d];
const minus = (x, [c, d]) => plus(x, [-c, d]);
const times = ([a, b], [c, d]) => [a * c, b * d];
const over = (x, [c, d]) => times(x, [d, c]);
const total = (items) => items.reduce(plus, whole(0));
/** 四舍五入到 digits 位小数，返回放大后的整数。 */
function round([n, d], digits) {
  const up = (abs(n) * 10n ** BigInt(digits) * 2n + d) / (2n * d);
  return n < 0n ? -up : up;
}
const dayOf = (date) => Date.parse(date + "T00:00:00Z") / 864e5;
const dateOf = (day) => new Date(day * 864e5).toISOString().slice(0, 10);
const monthOf = (day) => dateOf(day).slice(0, 7);
const monthEnd = (month) =>
  dayOf(monthOf(dayOf(month + "-28") + 4) + "-01") - dayOf(month + "-01");

/** 先进先出卖一批货。left 是前面各批没满足的每日需求，数量单位都是百万分之一件。 */
function sell(left, start, units) {
  const stock = [];
  let rest = BigInt(units) * MICRO;
  for (let day = start; rest > 0n; day++) {
    stock.push(rest);
    const sold = rest < left[day] ? rest : left[day];
    rest -= sold;
    left[day] -= sold;
  }
  return {
    start,
    stock,
    end: start + stock.length,
    left: (day) => stock[Math.max(0, day - start)] ?? 0n,
  };
}

/** 一批货的单件成本（USD）和各月仓储费的扣款日。 */
function unitCost(batch, { start, stock }, launch, price) {
  // 签收到开卖前整批在库，之后按每天开始时的库存。
  const waiting = launch + start - batch.arrive;
  const levels = [
    ...Array(waiting).fill(BigInt(batch.units) * MICRO),
    ...stock,
  ];
  const months = new Map();
  for (const [index, level] of levels.entries()) {
    const month = monthOf(batch.arrive + index);
    months.set(month, (months.get(month) ?? 0n) + level);
  }
  const cubicFeet = over(
    dec(GOODS.volumeCm3),
    times(dec("1728"), times(dec("2.54"), times(dec("2.54"), dec("2.54")))),
  );
  const averages = [...months].map(([month, sum]) => [
    month,
    [sum, MICRO * BigInt(monthEnd(month))],
  ]);
  const fees = averages.map(([month, average]) => [
    dayOf(month + "-01") + monthEnd(month),
    times(times(average, cubicFeet), dec(GOODS.storage)),
  ]);
  const units = whole(batch.units);
  const freight = over([batch.freight, 100n], units);
  const landed = over(
    total([dec(GOODS.purchase), dec(GOODS.handling), freight]),
    dec(GOODS.fx),
  );
  const storage = over(total(fees.map(([, fee]) => fee)), units);
  const held = over(total(averages.map(([, average]) => average)), units);
  const capital = times(times(landed, dec(GOODS.capital)), held);
  const commission = times(dec(price), dec(GOODS.commission));
  const complete = [
    landed,
    commission,
    dec(GOODS.fulfillment),
    storage,
    capital,
  ];
  return { complete: total(complete), storage, fees };
}

/** 整数部分加千分位。 */
const grouped = (value) => {
  const [head, tail] = String(value).split(".");
  const whole = head.replace(/\B(?=(\d{3})+$)/g, ",");
  return tail ? `${whole}.${tail}` : whole;
};

/** 两位小数的文本，末尾的 0 不写。up 为真时向上进位，否则舍去。 */
const twoPlaces = ([n, d], up = false) =>
  fromCents((n * 100n + (up ? d - 1n : 0n)) / d).replace(/\.?0+$/, "");

/**
 * 拆法和每批渠道取自被核对的方案，其余只用上面的数和这次的输入。
 * 乐观、保守倍数 = 情景系数 ÷ 目标系数，不取整；乘出来的每天件数保留六位小数。
 */
function recompute({ orderOn, split, channels }, input) {
  const { price, sales, production, deposit, ad, minimum, safety } = input;
  const demand = (share) => {
    let [sold, counted] = [0n, 0n];
    return Array.from({ length: 730 }, (_, day) => {
      const [, daily] = sales.filter(([from]) => from <= day).at(-1);
      sold += round(dec(daily), 6);
      const upto = round(times([sold, MICRO], share), 6);
      const units = upto - counted;
      counted = upto;
      return units;
    });
  };
  const factor = (text) => over(dec(text), dec("1.05"));
  const need = {
    expected: demand(whole(1)),
    optimistic: demand(factor("1.3")),
    conservative: demand(factor("0.7")),
  };
  // 每排一批，就从里面扣掉这批能满足的。
  const left = Object.fromEntries(
    Object.entries(need).map(([line, days]) => [line, [...days]]),
  );
  const needed = need.expected
    .slice(0, RULES.coverDays)
    .reduce((sum, units) => sum + units);
  const inCartons = (units) =>
    Math.ceil(units / GOODS.perCarton) * GOODS.perCarton;
  /** 90 天销量向上凑满整箱的件数。 */
  const enough = inCartons(Number((needed + MICRO - 1n) / MICRO));
  const cartons =
    inCartons(Math.max(input.wanted ?? enough, minimum)) / GOODS.perCarton;
  const ordered = dayOf(orderOn);
  const produced = ordered + production;
  const ready = produced + RULES.ownWarehouse + RULES.qc;

  const batches = [];
  let [share, done, launch] = [whole(0), 0, null];
  for (const [index, part] of split.entries()) {
    share = plus(share, dec(part));
    const until = Math.min(
      Math.max(Number(round(times(whole(cartons), share), 0)), done + 1),
      cartons - (split.length - index - 1),
    );
    const boxes = until - done;
    done = until;
    const [perKg, transit] = ROUTES[channels[index]];
    const labelled = Math.ceil((done * GOODS.perCarton) / RULES.labelsPerDay);
    const earliest = ready + labelled + RULES.labelMargin + RULES.handover;
    const shelf = (ship) => {
      const peak = RULES.peakMonths.includes(monthOf(ship + transit).slice(5));
      return ship + transit + (peak ? RULES.receivePeak : RULES.receive);
    };
    let latest = null;
    if (index) {
      // 前面各批按乐观销量卖完的前几天要上架，从那天往回找最晚发出日。
      const soldOut = Math.max(...batches.map((b) => b.optimistic.end));
      const shelfBy = launch + soldOut - safety;
      latest = shelfBy;
      while (shelf(latest) > shelfBy) latest--;
    }
    const ship = Math.max(earliest, latest ?? earliest);
    launch ??= shelf(ship);
    const start = Math.max(0, shelf(ship) - launch);
    const units = boxes * GOODS.perCarton;
    const cents = (each) => round(times(whole(units), dec(each)), 2);
    const kg = times(whole(boxes), dec(GOODS.cartonKg));
    const batch = {
      channel: channels[index],
      units,
      cartons: boxes,
      kg,
      earliest,
      latest,
      ship,
      labelBy: ship - RULES.handover,
      arrive: ship + transit,
      shelf: shelf(ship),
      purchase: cents(GOODS.purchase),
      handling: cents(GOODS.handling),
      freight: round(times(kg, dec(perKg)), 2),
      expected: sell(left.expected, start, units),
      optimistic: sell(left.optimistic, start, units),
      conservative: sell(left.conservative, start, units),
    };
    batch.soldOut = launch + batch.expected.end;
    batch.cost = unitCost(batch, batch.expected, launch, price);
    batches.push(batch);
  }

  const units = batches.reduce((sum, batch) => sum + batch.units, 0);
  /** 上架当天全部可售库存按这条销量还能卖几天。 */
  const cover = (batch, line) => {
    const day = batch[line].start;
    let stock = batches
      .filter((other) => other[line].start <= day)
      .reduce((sum, other) => sum + other[line].left(day), 0n);
    for (let index = 0; ; index++) {
      const sold = need[line][day + index];
      if (stock <= sold) return plus(whole(index), [stock, sold]);
      stock -= sold;
    }
  };
  /** 开卖到最后一批上架之间，当天开始时没有库存的天数。 */
  const stockOut = (line) => {
    const days = Math.max(...batches.map((batch) => batch[line].start));
    return Array.from({ length: days }, (_, day) => day).filter((day) =>
      batches.every(({ [line]: { start, end } }) => day < start || day >= end),
    ).length;
  };
  const average = (name) =>
    over(
      total(batches.map((b) => times(b.cost[name], whole(b.units)))),
      whole(units),
    );
  const cash = (line) => {
    const goods = batches.reduce((sum, batch) => sum + batch.purchase, 0n);
    const paid = round(times([goods, 100n], dec(deposit)), 2);
    const events = [
      [ordered, "采购定金", -paid],
      [produced, "采购尾款", paid - goods],
      ...batches.flatMap(({ ship, handling, freight }, index) => [
        [ship, `第 ${index + 1} 批国内处理费`, -handling],
        [ship, `第 ${index + 1} 批头程`, -freight],
      ]),
    ];
    // 每件到账 = 售价 − 佣金 − 配送费 − 广告费；月仓储费从次月起的第一次结算里扣。
    const taken = [
      times(dec(price), dec(GOODS.commission)),
      dec(GOODS.fulfillment),
      dec(ad),
    ];
    const net = minus(dec(price), total(taken));
    let unpaid = batches.flatMap(
      (batch) => unitCost(batch, batch[line], launch, price).fees,
    );
    const end = Math.max(...batches.map((batch) => batch[line].end));
    for (let from = 0, number = 1; from < end; number++) {
      const to = from + RULES.payoutDays;
      const on = launch + to;
      const sold = batches.reduce(
        (sum, batch) => sum + batch[line].left(from) - batch[line].left(to),
        0n,
      );
      const due = unpaid.filter(([day]) => to >= end || day <= on);
      unpaid = unpaid.filter((fee) => !due.includes(fee));
      const income = minus(
        times([sold, MICRO], net),
        total(due.map(([, fee]) => fee)),
      );
      events.push([
        on,
        `第 ${number} 次结算`,
        round(times(income, dec(GOODS.fx)), 2),
      ]);
      from = to;
    }
    const dated = events
      .filter(([, , amount]) => amount)
      .sort(([a], [b]) => a - b);
    const curve = [];
    let [occupied, peak, peakOn] = [0n, 0n, ordered];
    for (const day of new Set(dated.map(([on]) => on))) {
      const before = occupied;
      for (const [on, , amount] of dated) if (on === day) occupied -= amount;
      if (occupied !== before) curve.push([day, occupied]);
      if (occupied > peak) [peak, peakOn] = [occupied, day];
    }
    return { events: dated, curve, peak, peakOn };
  };
  const normal = cash("expected");
  const slow = cash("conservative").peak;
  const cap = round(dec(input.cap), 2);
  const emptyDays = stockOut("expected");

  // 检查项按文档「检查项」一节的条件，顺序和文字与页面一致。
  // 合成样例的报价没有起运量、长期有效，箱子也没有超限，这几种提醒不会出现。
  const issues = [];
  const block = (code, batch, message) =>
    issues.push({ code, blocking: true, batch, message });
  const remind = (code, batch, message) =>
    issues.push({ code, blocking: false, batch, message });
  if (normal.peak > cap) block("funding_cap", null, overBy(normal.peak, cap));
  if (slow > cap)
    remind(
      "conservative_peak",
      null,
      `保守销量下资金占用最高 ${yuan(slow)} 元，超过上限 ${yuan(cap)} 元`,
    );
  for (const [index, batch] of batches.entries()) {
    const number = index + 1;
    const name = `第 ${number} 批`;
    const daysToSell = (line) => launch + batch[line].end - batch.shelf;
    const limit = RULES.sellOutDays;
    const days = daysToSell("expected");
    if (days > limit) {
      // 默认件数凑满整箱后一次发出，会比 90 天多卖几天，页面要说明原因。
      const rounded =
        batches.length === 1 &&
        !input.wanted &&
        enough === units &&
        needed < BigInt(units) * MICRO;
      const why = rounded
        ? `（首单按 ${RULES.coverDays} 天销量 ${grouped(twoPlaces([needed, MICRO]))} 件向上凑满整箱到 ${grouped(units)} 件，多卖 ${days - RULES.coverDays} 天）`
        : "";
      block(
        "sell_out",
        number,
        `${name}上架后 ${days} 天才卖完，超过 ${limit} 天${why}`,
      );
    }
    if (daysToSell("conservative") > limit)
      remind(
        "conservative_sell_out",
        number,
        `保守销量下${name}上架后 ${daysToSell("conservative")} 天才卖完，超过 ${limit} 天`,
      );
    const quick = cover(batch, "optimistic");
    if (number < batches.length && minus(quick, whole(RULES.stockMin))[0] < 0n)
      remind(
        "cover_low",
        number,
        `${name}上架当天按乐观销量只够卖 ${twoPlaces(quick)} 天，低于 ${RULES.stockMin} 天，容易断货`,
      );
    const most = RULES.peakMonths.includes(monthOf(batch.shelf).slice(5))
      ? RULES.stockMaxPeak
      : RULES.stockMax;
    const lasting = cover(batch, "conservative");
    if (minus(lasting, whole(most))[0] > 0n)
      remind(
        "cover_high",
        number,
        `${name}上架当天按保守销量够卖 ${twoPlaces(lasting, true)} 天，高于 ${most} 天，容易压货`,
      );
    if (batch.latest !== null && batch.latest < batch.earliest)
      remind(
        "ship_late",
        number,
        `${name}最晚应在 ${dateOf(batch.latest)} 发出，最早只能在 ${dateOf(batch.earliest)} 发出，晚 ${batch.earliest - batch.latest} 天`,
      );
    batch.cover = cover(batch, "expected");
  }
  if (emptyDays)
    remind("stock_out", null, `正常销量下预计断货 ${emptyDays} 天`);
  if (!input.wanted && enough < minimum)
    remind(
      "minimum_order",
      null,
      `按销量只需 ${grouped(enough)} 件，不足起订量 ${grouped(minimum)} 件，已提高到 ${grouped(units)} 件`,
    );

  return {
    units,
    ready,
    batches,
    complete: average("complete"),
    storage: average("storage"),
    ...normal,
    conservativePeak: slow,
    stockOut: {
      expected: emptyDays,
      optimistic: stockOut("optimistic"),
      conservative: stockOut("conservative"),
    },
    issues,
  };
}

// —— 页面 ——

const main = () => document.querySelector("main");
const pane = () => region("首批备货方案");
const list = () => region("候选产品，可左右滚动");
const form = () => region("首批方案输入");
const shownPlan = () => region(SAVED) ?? region(TRIAL);
const row = (asin) =>
  list() && find("tbody tr", list()).find((el) => el.innerText.includes(asin));
const says = (...texts) =>
  texts.every((text) => clean(pane().innerText).includes(text));
/** 列表里这个候选的结论：可定款、不可定款、已过期或尚未测算。 */
const verdict = (asin) =>
  clean(find("td", row(asin))[1].innerText).split(" ")[0];
const rowSays = (asin, ...texts) =>
  texts.every((text) => clean(row(asin).innerText).includes(text));
/** 结果里的一节：提醒、分批发货计划、资金占用曲线、方案对比。 */
const part = (title) =>
  find("h4", shownPlan()).find((el) => clean(el.textContent).startsWith(title))
    .parentElement;
/** 指标卡里的数值和说明。 */
const figure = (label) =>
  find(
    "dd",
    find("dt", shownPlan()).find((el) => clean(el.textContent) === label)
      .parentElement,
  ).map((el) => clean(el.innerText));
const notice = () => clean(find('[role="status"]', form())[0]?.innerText);
const problem = () => clean(find('[role="alert"]', main())[0]?.innerText);
/** 缺项清单，资料齐全时为空。 */
const gaps = () =>
  says("资料不全，暂时不能测算首批方案")
    ? find("li", pane()).map((el) => clean(el.innerText))
    : [];
const input = (name) => form().querySelector(`[name="${name}"]`);
/** 表单里填了的项。 */
const values = () =>
  Object.fromEntries(
    [...form().querySelectorAll("input")]
      .filter((el) => el.value)
      .map((el) => [el.name, el.value]),
  );
/** 上次人工填写、还没有填回的值。填回的只是隐藏，innerText 为空。 */
const unfilled = () =>
  find("li", region("上次人工填写的值"))
    .map((el) => clean(el.innerText))
    .filter(Boolean);
const noteOf = (el) =>
  document.getElementById(el.getAttribute("aria-describedby"));
/** 每个填错的项和它的提示。 */
const errors = () =>
  Object.fromEntries(
    [...form().querySelectorAll('[aria-invalid="true"]')].map((el) => [
      el.name,
      clean(noteOf(el).firstElementChild.innerText),
    ]),
  );
function enter(entries) {
  for (const [name, value] of Object.entries(entries))
    fill(field(LABELS[name], form()), value);
}
const count = async (table) => Number(await mark("count-" + table));
const current = (id) => navButton(id).getAttribute("aria-current") === "page";

function today() {
  const now = new Date();
  const pad = (n) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

/** 断言内容相同，不同时把两边写进 notes.txt。对象不看字段顺序。 */
async function equal(actual, wanted, tag) {
  const text = (value) =>
    JSON.stringify(value, (_, item) =>
      item && typeof item === "object" && !Array.isArray(item)
        ? Object.fromEntries(
            Object.entries(item).sort(([a], [b]) => (a < b ? -1 : 1)),
          )
        : item,
    );
  if (text(actual) !== text(wanted))
    await mark("differs-" + tag, `${text(actual)}\n应为\n${text(wanted)}`);
  await check(text(actual) === text(wanted), tag);
}

async function refresh(tag) {
  await click("刷新", tag, pane());
  await wait(() => button("刷新", pane()), tag + "-done");
}
async function open(asin, tag) {
  await press(await wait(() => find("button", row(asin))[0], tag + "-row"));
  await wait(
    () =>
      find("h2", pane()).some((el) => clean(el.textContent) === TITLE[asin]) &&
      button("刷新", pane()),
    tag + "-open",
  );
}
async function back(tag) {
  await click("返回列表", tag, pane());
  await wait(() => list() && button("刷新", pane()), tag + "-list");
}
/** 从任何页面回到候选列表。 */
async function openList(tag) {
  await nav(PAGE);
  await wait(() => button("刷新", pane()), tag + "-page");
  if (button("返回列表", pane())) await back(tag);
  else await refresh(tag);
}
async function openPlan(asin, tag) {
  await openList(tag);
  await open(asin, tag);
}
/** 点「试算」或「保存方案」，等到给出结论。 */
async function calculate(action, finalizable, tag) {
  await click(action, tag, form());
  const start = action === "试算" ? "试算完成，" : "方案已保存，";
  await wait(() => notice().startsWith(start), tag + "-done");
  await equal(
    notice(),
    `${start}${finalizable}。结果在下方${action === "试算" ? "，尚未保存" : ""}。`,
    tag + "-verdict",
  );
}

/** 超出容器的元素。带名称的表格容器本来就可以左右滚动，不算。 */
const overflowing = () =>
  find("*", dialog() ?? main()).filter((el) => {
    const { left, right } = el.getBoundingClientRect();
    return (
      !el.closest('.sr-only, [role="region"]') &&
      (left < -1 ||
        right > innerWidth + 1 ||
        (el.clientWidth > 0 && el.scrollWidth > el.clientWidth + 1))
    );
  });
/** 大窗口浅色和小窗口深色。FOUR 是两种窗口 × 两种主题。 */
const TWO = ["large-light", "small-dark"];
const FOUR = ["large-light", "large-dark", "small-dark", "small-light"];
/** 同一状态在几种窗口和主题下各截一张，并检查内容没有超出容器。 */
async function views(name, target, modes = TWO) {
  const wide = new Set();
  const scrolled = new Set();
  const bars = [];
  let shape = "large";
  for (const mode of modes) {
    const [wanted, colour] = mode.split("-");
    if (wanted !== shape) await size(wanted === "small");
    shape = wanted;
    await theme(colour === "dark");
    window.scrollTo(0, 0);
    // 弹窗顶部有固定的标题，目标放中间才不会被挡住。
    target?.()?.scrollIntoView({ block: dialog() ? "center" : "start" });
    for (const el of overflowing())
      wide.add(`${innerWidth} ${el.tagName} ${clean(el.innerText)}`);
    for (const el of find('[role="region"]', dialog() ?? main()))
      if (el.scrollWidth > el.clientWidth + 1)
        scrolled.add(
          `${innerWidth} ${nameOf(el)}：内容 ${el.scrollWidth}，可见 ${el.clientWidth}`,
        );
    // 滚动条按 color-scheme 取色，截图不一定画出滚动条，所以读计算后的样式。
    for (const el of find('[role="region"]', main()))
      if (nameOf(el).endsWith("可左右滚动"))
        bars.push(
          (getComputedStyle(el).colorScheme === "dark") === (colour === "dark"),
        );
    await snap(`${name}-${mode}`, false);
  }
  await theme(false);
  if (shape === "small") await size(false);
  if (scrolled.size) await mark("scrolls-" + name, [...scrolled].join("\n"));
  if (wide.size) await mark("overflow-" + name, [...wide].join("\n"));
  await check(!wide.size, "fits-" + name);
  if (bars.length)
    await check(bars.every(Boolean), "scrollbars-match-the-theme-" + name);
}
/**
 * 加载中和忙碌的状态只在锁住业务库时出现：先调好窗口和主题，再触发一次、截一张。
 * begin 触发，text 是页面这时的文字，done 等到结束。
 */
async function caught(name, begin, text, done, modes = TWO) {
  for (const mode of modes) {
    const [shape, colour] = mode.split("-");
    await size(shape === "small");
    await theme(colour === "dark");
    await held(async () => {
      await begin();
      const el = await wait(
        () =>
          find("p, button", main()).find((el) => clean(el.innerText) === text),
        name,
        3000,
      );
      el.scrollIntoView({ block: "center" });
      await snap(`${name}-${mode}`, false);
    });
    await done();
  }
  await theme(false);
  await size(false);
}
/** 把方案滚到顶部再截图。 */
async function snapPlan(name) {
  shownPlan().scrollIntoView({ block: "start" });
  await snap(name, false);
}
/** 把出错说明滚到中间再截图。 */
async function snapProblem(name) {
  find('[role="alert"]', main())[0].scrollIntoView({ block: "center" });
  await snap(name, false);
}
/** 记下 read 在页面变化期间出现过的每个值，交回停止并取出记录的函数。 */
function watching(read) {
  const seen = new Set();
  const look = () => seen.add(read());
  const observer = new MutationObserver(look);
  observer.observe(document.body, {
    childList: true,
    subtree: true,
    characterData: true,
  });
  return () => {
    observer.disconnect();
    return [...seen];
  };
}
async function changed(name) {
  const { lost, added } = JSON.parse(await mark("compare-" + name));
  return [...new Set([...lost, ...added])];
}

/** 等未保存的确认框出现，焦点应默认停在「继续编辑」。 */
const asked = (tag) =>
  wait(
    () =>
      dialog()?.innerText.includes("有未保存的内容") &&
      focused(button("继续编辑", dialog())) &&
      dialog(),
    tag + "-asked",
  );
async function leave(choice, tag) {
  await click(choice, tag, await asked(tag));
  await wait(() => !dialog(), tag + "-closed");
}
/**
 * 窗口被挡住时系统会停发动画帧，「保存后离开」要等到一帧才保存。半秒没有等到就用定时器补上，
 * 并在日志里留下 frames-replaced；窗口可见时用的仍是浏览器自己的。
 */
const nativeFrame = window.requestAnimationFrame.bind(window);
const cancelNative = window.cancelAnimationFrame.bind(window);
const waitingFrames = new Map();
let framesReplaced = false;
window.requestAnimationFrame = (work) => {
  const finish = (time) => {
    if (!waitingFrames.has(id)) return;
    clearTimeout(waitingFrames.get(id));
    waitingFrames.delete(id);
    work(time);
  };
  const id = nativeFrame(finish);
  const late = () => {
    cancelNative(id);
    if (!framesReplaced) void mark("frames-replaced");
    framesReplaced = true;
    finish(performance.now());
  };
  waitingFrames.set(id, setTimeout(late, 500));
  return id;
};
window.cancelAnimationFrame = (id) => {
  clearTimeout(waitingFrames.get(id));
  waitingFrames.delete(id);
  cancelNative(id);
};

// —— 平台数据 ——

async function entry(asin = "B0TEST0001") {
  const { entries } = await invoke("list_ops_first_batches", { page: 1 });
  return entries.find((item) => item.asin === asin);
}
/** `get_ops_first_batch` 返回的最近保存的方案。 */
const saved = async (asin) =>
  (
    await invoke("get_ops_first_batch", {
      candidateId: (await entry(asin)).candidateId,
    })
  ).latest;
const preview = async (options = {}) =>
  invoke("preview_ops_first_batch", {
    candidateId: (await entry()).candidateId,
    options: {
      orderUnits: null,
      productionDays: null,
      minimumOrder: null,
      depositShare: null,
      adCostUsd: null,
      sales: null,
      ...options,
    },
  });
/** 用登记的 Agent 对主候选发一次真实的 MCP 请求。 */
const tool = async (name) => JSON.parse(await mark("seed-s61-" + name));

/** 参数换一个新版本，没有就新建。 */
async function setParam(table, key, value) {
  const [latest] = (await invoke("list_ops_params"))
    .filter((item) => item.table === table && item.key === key)
    .sort((a, b) => b.version - a.version);
  const numeric = typeof value === "string" && /^\d+(\.\d+)?$/.test(value);
  await invoke("save_ops_param", {
    input: {
      id: latest?.id ?? null,
      version: (latest?.version ?? 0) + 1,
      table,
      key,
      content: { kind: numeric ? "number" : "json", value },
      effectiveFrom: "2026-01-01",
      effectiveTo: null,
      status: "active",
      document: "合成样例",
    },
  });
}
const setCap = (value) => setParam("replenish_rule", "funding_cap_cny", value);

/** 成本方案、淡旺季、汇率等没有录入页面的参数。 */
async function parameters() {
  const plan = {
    channels: [AIR, SEA],
    feeGroup: "general",
    category: "sample",
    boxingCny: "0.20",
    labelingAndPackingCny: "0.50",
    factoryLabeled: false,
    cartons: [
      {
        count: 1,
        units: GOODS.perCarton,
        dimensionsCm: ["40", "30", "20"],
        grossWeightG: "2000",
      },
    ],
    placement: "optimized",
    seller: {
      professional: true,
      firstReceivedOn: null,
      dailyVolumeFt3: "0",
      utilizationWeeks: "0",
      supplyDays30: "0",
      supplyDays90: "0",
    },
    holdDays: 10,
    dailySales: "2",
    turnoverDays: 40,
  };
  const standard = {
    name: "standard",
    max_in: ["18", "14", "8"],
    max_lb: "20",
    actual_only: false,
    storage_class: "standard",
  };
  const cartons = { max_lb: "50", max_units: 150, max_side_in: "36" };
  const free = [{ max_lb: "20", usd: "0" }];
  const low = { exempt_days: 365, bands: [{ below_days: "28", usd: "0.50" }] };
  for (const [table, key, value] of [
    ["selection.costPlan", "US/B0TEST0001", plan],
    ["selection.costPlan", "US/B0TEST0003", plan],
    ["selection.costPlan", "US/B0TEST0004", plan],
    ["exchange_rate", "USD_CNY", GOODS.fx],
    ["cost_rule", "season", "off_peak"],
    ["cost_rule", "low_price_below_usd", "10"],
    ["cost_rule", "high_price_above_usd", "50"],
    ["cost_rule", "fuel_rate", "0"],
    ["cost_rule", "purchase_share", "0.55"],
    ["cost_rule", "capital_monthly_rate", GOODS.capital],
    ["cost_rule", "carton_limits", cartons],
    ["referral_rate", "sample", GOODS.commission],
    ["fba_size", "us", [standard]],
    ["inbound_placement", "standard/optimized_usd", free],
    ["low_inventory", "standard_usd", low],
  ])
    await setParam(table, key, value);
}

/** 头程报价、配送费和仓储费走费率库：提交原文和草稿，再由负责人逐条确认。 */
async function rates() {
  const freight = (channel, [rate, days]) => ({
    kind: "freight",
    forwarder: "示例货代",
    contact: "SAMPLE-CONTACT",
    channel,
    destination: "美西",
    period: "both",
    quote: {
      billing: "actual_kg",
      minimum: "0",
      bands: [{ from: "0", rate }],
      currency: "CNY",
      extra_flat: "0",
      extra_per_carton: "0",
      extra_rate: "0",
      transit_days: days,
      tax_included: true,
    },
  });
  const usd = {
    low_usd: "3.90",
    regular_usd: GOODS.fulfillment,
    high_usd: "5.00",
  };
  const months = {};
  for (let year = 2026; year <= 2030; year++)
    for (let month = 1; month <= 12; month++)
      months[`${year}-${String(month).padStart(2, "0")}`] = GOODS.storage;
  const details = [
    freight("空运", ROUTES[AIR]),
    freight("海运", ROUTES[SEA]),
    {
      kind: "fulfillment",
      group: "general",
      tier: "standard",
      period: "both",
      bands: [{ max_lb: "20", ...usd }],
    },
    {
      kind: "storage",
      storageClass: "standard",
      schedule: {
        per_ft3_usd: months,
        utilization: {
          after_seller_days: 365,
          min_ft3: "25",
          after_stock_days: 30,
          bands: [],
        },
        assessment_day: 15,
        aged: [],
      },
    },
  ];
  await invoke("bind_ops_rate_owner", {});
  const drafts = await invoke("submit_ops_rates", {
    original: {
      kind: "text",
      text: "合成样例：示例货代到美西，空运每公斤 9 元 2 天，海运每公斤 4 元 23 天。",
    },
    drafts: details.map((detail) => ({
      detail,
      effectiveFrom: "2026-01-01",
      effectiveTo: "2030-12-31",
    })),
  });
  for (const { id, version } of drafts)
    await invoke("confirm_ops_rate", { revision: { id, version } });
}

// —— 核对 ——

/** 界面上的数字写法：千分位，补足两位小数；超过四位小数写成约数。 */
function shown(text) {
  const [head, tail = ""] = text.split(".");
  if (tail.length <= 4) return `${grouped(head)}.${tail.padEnd(2, "0")}`;
  const digits = String(round(dec(text), 4)).padStart(5, "0");
  const rest = digits.slice(-4).replace(/0+$/, "");
  return `≈${grouped(digits.slice(0, -4))}${rest && "." + rest}`;
}
const money = ({ amount, currency }) => `${shown(amount)} ${currency}`;
const pieces = (units) => `${units.toLocaleString("en-US")} 件`;
/** 分换成元的文本。 */
const fromCents = (cents) =>
  `${cents / 100n}.${String(cents % 100n).padStart(2, "0")}`;
/** 结论文字里的金额，整数元不带小数。 */
const yuan = (cents) => shown(fromCents(cents)).replace(/\.00$/, "");
const overBy = (peak, cap) =>
  `资金占用最高 ${yuan(peak)} 元，超过上限 ${yuan(cap)} 元，超出 ${yuan(peak - cap)} 元`;

/** 检查项写成文字比较，平台返回的和独立核算的用同一种写法。 */
const written = (issues) =>
  issues
    .map(({ code, blocking, batch, message }) =>
      [code, blocking ? "阻止" : "提醒", batch ?? "整体", message].join(" "),
    )
    .join("；");
const stockOuts = ({ expected, optimistic, conservative }) =>
  `正常 ${expected}，乐观 ${optimistic}，保守 ${conservative}`;

/**
 * 平台返回的方案逐项和独立核算比较，全部写进 notes.txt。
 * 金额比到分，单件成本比到小数点后 12 位（平台保留 28 位有效数字）。
 */
async function recomputed(data, given, tag) {
  const { plan } = data;
  const shape = {
    orderOn: data.orderOn,
    split: plan.split,
    channels: plan.batches.map(({ channel }) => channel),
  };
  const mine = recompute(shape, given);
  const table = [];
  const is = (name, theirs, ours) =>
    table.push([name, String(theirs), String(ours)]);
  const cents = (name, text, ours) => is(name, round(dec(text), 2), ours);
  const exact = (name, text, ours) =>
    is(name, round(dec(text), 12), round(ours, 12));
  const latestOn = ({ latest }) => (latest === null ? null : dateOf(latest));
  is("总件数", plan.units, mine.units);
  is("备齐日", data.readyOn, dateOf(mine.ready));
  cents("资金占用上限", data.cap.amount, round(dec(given.cap), 2));
  for (const [index, theirs] of plan.batches.entries()) {
    const ours = mine.batches[index];
    const batch = (name, a, b) => is(`第 ${index + 1} 批${name}`, a, b);
    batch("件数", theirs.units, ours.units);
    batch("箱数", theirs.cartons, ours.cartons);
    batch("最晚发出", theirs.latestShipOn, latestOn(ours));
    batch("贴完标", theirs.labelBy, dateOf(ours.labelBy));
    batch("发出", theirs.shipOn, dateOf(ours.ship));
    batch("签收", theirs.arriveOn, dateOf(ours.arrive));
    batch("上架", theirs.shelfOn, dateOf(ours.shelf));
    batch("售罄", theirs.soldOutOn, dateOf(ours.soldOut));
    batch("卖完天数", theirs.daysToSell, ours.soldOut - ours.shelf);
    batch("够卖天数", round(dec(theirs.coverDays), 2), round(ours.cover, 2));
    batch("计费量", round(dec(theirs.billable.value), 2), round(ours.kg, 2));
    const costs = [
      ["货款", theirs.purchase, ours.purchase],
      ["国内处理", theirs.handling, ours.handling],
      ["头程", theirs.freight, ours.freight],
      // 合成报价含税，入库配置费为零。
      ["关税", theirs.duty, 0n],
      ["入库配置", theirs.placement, 0n],
    ];
    for (const [name, { amount }, mine] of costs)
      cents(`第 ${index + 1} 批${name}`, amount, mine);
    const funds = costs.reduce((sum, [, , amount]) => sum + amount, 0n);
    cents(`第 ${index + 1} 批资金`, theirs.funds.amount, funds);
    const each = `第 ${index + 1} 批单件`;
    exact(each + "完整成本", theirs.completePerUnit.amount, ours.cost.complete);
    exact(each + "仓储费", theirs.storagePerUnit.amount, ours.cost.storage);
  }
  exact("单件完整成本", plan.completePerUnit.amount, mine.complete);
  exact("单件仓储费", plan.storagePerUnit.amount, mine.storage);
  cents("资金占用最高点", plan.peak.amount, mine.peak);
  is("最高点日期", plan.peakOn, dateOf(mine.peakOn));
  cents("保守销量最高点", plan.conservativePeak.amount, mine.conservativePeak);
  is("断货天数", stockOuts(plan.stockOutDays), stockOuts(mine.stockOut));
  is("检查项", written(plan.issues), written(mine.issues));
  is(
    "可以定款",
    data.finalizable,
    mine.issues.every(({ blocking }) => !blocking),
  );
  is("没有比较的渠道或拆法", data.skipped.join("；"), "");
  is(
    "每笔进出",
    data.events
      .map((item) => `${item.on} ${item.label} ${round(dec(item.amount), 2)}`)
      .join("；"),
    mine.events
      .map(([on, label, amount]) => `${dateOf(on)} ${label} ${amount}`)
      .join("；"),
  );
  is(
    "资金曲线",
    data.cash
      .map(({ on, occupied }) => `${on} ${round(dec(occupied), 2)}`)
      .join("；"),
    mine.curve.map(([on, amount]) => `${dateOf(on)} ${amount}`).join("；"),
  );
  const lines = table.map(([name, theirs, ours]) =>
    theirs === ours
      ? `${name}：${ours}`
      : `不一致 ${name}：平台 ${theirs}；核算 ${ours}`,
  );
  await mark("recomputed-" + tag, lines.join("\n"));
  await check(
    table.every(([, theirs, ours]) => theirs === ours),
    tag + "-matches-the-independent-figures",
  );
  // 对比表里的其它方案和「一次全部发出」也逐个核算。
  const others = [...data.alternatives, data.baseline];
  await equal(
    others.map((plan) => [
      plan.split.join("/"),
      plan.units,
      String(round(dec(plan.completePerUnit.amount), 12)),
      String(round(dec(plan.storagePerUnit.amount), 12)),
      String(round(dec(plan.peak.amount), 2)),
      plan.peakOn,
      stockOuts(plan.stockOutDays),
      written(plan.issues),
    ]),
    others.map(({ split, batches }) => {
      const channels = batches.map(({ channel }) => channel);
      const mine = recompute({ orderOn: data.orderOn, split, channels }, given);
      return [
        split.join("/"),
        mine.units,
        String(round(mine.complete, 12)),
        String(round(mine.storage, 12)),
        String(mine.peak),
        dateOf(mine.peakOn),
        stockOuts(mine.stockOut),
        written(mine.issues),
      ];
    }),
    tag + "-others-match-the-independent-figures",
  );
  return mine;
}

const planName = ({ split }) =>
  split.length === 1
    ? "一次全部发出"
    : `分 ${split.length} 批（${split.map((share) => `${round(dec(share), 2)}%`).join(" / ")}）`;

/** 界面上的指标卡、提醒、分批表、曲线说明和对比表与平台返回的方案一致。 */
async function onScreen(data, tag) {
  const { plan, cash, events } = data;
  const total = plan.batches.length;
  await equal(
    ["总件数", "批次", "资金占用最高点", "单件完整成本"].map(figure),
    [
      [pieces(plan.units), `${data.orderOn} 下单，${data.readyOn} 备齐`],
      [`${total} 批`, planName(plan)],
      [
        money(plan.peak),
        `${plan.peakOn}，上限 ${money(data.cap)} 保守销量下最高 ${money(plan.conservativePeak)}`,
      ],
      [
        money(plan.completePerUnit),
        `含预计在库仓储费 ${money(plan.storagePerUnit)}`,
      ],
    ],
    tag + "-figures",
  );
  const messages = ({ issues }, stops) =>
    issues
      .filter(({ blocking }) => blocking === stops)
      .map(({ message }) => message);
  const reminders = messages(plan, false);
  await equal(
    find("li, p", part("提醒")).map((el) => clean(el.innerText)),
    reminders.length ? reminders : ["没有需要留意的提醒。"],
    tag + "-reminders",
  );
  // 两种 WebView 在格子里各段文字之间给出的空白不一样，只比文字。
  const packed = (text) => text.replace(/\s+/g, "");
  const rowsOf = (name) =>
    find("tbody tr", region(name)).map((el) => packed(el.innerText));
  await equal(
    rowsOf("分批发货计划，可左右滚动"),
    [
      `采购下单 ${data.orderOn} — — ${pieces(plan.units)} 先到自己仓库 — — ${events[0].label} ${shown(events[0].amount.slice(1))} CNY`,
      ...plan.batches.map((batch) =>
        [
          `第 ${batch.number} 批 ${batch.shipOn} ${batch.labelBy} 前贴完标 ${batch.latestShipOn ?? "备齐即发"} ${batch.channel}`,
          `${pieces(batch.units)} ${batch.cartons} 箱 · 计费 ${Number(batch.billable.value).toLocaleString("en-US")} ${batch.billable.unit} ${batch.shelfOn} ${batch.arriveOn} 签收`,
          `够卖 ${Number(Number(batch.coverDays).toFixed(1))} 天 上架后 ${batch.daysToSell} 天卖完 ${batch.soldOutOn} 售罄`,
          `${money(batch.funds)} 货款 ${shown(batch.purchase.amount)} 国内处理 ${shown(batch.handling.amount)} 头程 ${shown(batch.freight.amount)} 关税 ${shown(batch.duty.amount)} 入库配置 ${shown(batch.placement.amount)}`,
        ].join(" "),
      ),
    ].map(packed),
    tag + "-batches",
  );
  // 推荐方案和「一次全部发出」也在各拆法的最佳方案里，页面上同一方案只列一行。
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  const { alternatives, baseline } = data;
  const compared = [
    plan,
    ...alternatives.filter(
      (item) => !same(item, plan) && !same(item, baseline),
    ),
    ...(same(plan, baseline) ? [] : [baseline]),
  ];
  const badge = (item) =>
    item === plan
      ? [data.finalizable ? "推荐" : "相对最优"]
      : item === baseline
        ? ["对比"]
        : [];
  await equal(
    rowsOf("方案对比，可左右滚动"),
    compared.map((item) => {
      const stops = messages(item, true);
      const kinds = new Set(
        item.issues.filter(({ blocking }) => !blocking).map(({ code }) => code),
      ).size;
      const { expected, optimistic, conservative } = item.stockOutDays;
      return [
        planName(item),
        ...badge(item),
        ...item.batches.map(
          ({ units, channel }) => `${pieces(units)} · ${channel}`,
        ),
        money(item.completePerUnit),
        money(item.storagePerUnit),
        `${money(item.peak)} ${item.peakOn}`,
        `正常 ${expected} 天 乐观 ${optimistic} 天 · 保守 ${conservative} 天`,
        ...(stops.length
          ? [`${stops.length} 项阻止定款`, ...stops]
          : ["没有阻止项"]),
        kinds ? `${kinds} 种提醒` : "没有提醒",
      ]
        .map(packed)
        .join("");
    }),
    tag + "-comparison",
  );
  await equal(
    nameOf(find('[role="img"]', part("资金占用曲线"))[0]),
    `资金占用曲线：${cash[0].on} 至 ${cash.at(-1).on}，最高 ${money(plan.peak)}（${plan.peakOn}），上限 ${money(data.cap)}`,
    tag + "-curve",
  );
}

/** 简化表里主候选的到岸成本金额。 */
const landed = () =>
  find("button", main()).find((el) =>
    /^≈?[\d.,]+ (USD|CNY)/.test(
      nameOf(el).split(TITLE.B0TEST0001 + " 淡季 到岸成本 ")[1],
    ),
  );
/** 用键盘点开到岸成本的出处，交回首批方案那一组。 */
async function costSource(tag) {
  await nav("ops-shortlist");
  (await wait(landed, tag + "-open")).focus();
  await key("Enter");
  return wait(
    () =>
      find('[role="group"]', dialog()).find(
        (el) => nameOf(el) === "首批方案单件完整成本（含预计在库仓储费）",
      ),
    tag + "-group",
  );
}
async function closeSource(tag) {
  await escapeKey();
  await wait(() => !dialog(), tag + "-closed");
  await check(focused(landed()), tag + "-escape-returns-focus-to-the-amount");
}

// —— 第 1 阶段：空库、缺项、载入默认参数、补齐参数和报价 ——

const NO_RULES = [
  "缺少首批补货参数",
  "缺少选品规则参数：screen_rule/top5_target_factor、screen_rule/scenario_upside_factor、screen_rule/scenario_conservative_factor",
];
const NO_PLAN =
  "缺少已生效的成本方案（装箱、渠道和日销），或内容需要负责人核对";
const noSeason = () => `${today()} 没有已生效的参数 cost_rule/season`;

async function emptyLibrary() {
  await caught(
    "list-loading",
    () => nav(PAGE),
    "正在读取候选产品…",
    async () => {
      await wait(() => button("刷新", pane()), "list-loaded");
      await nav("overview");
    },
  );
  await openList("empty");
  await check(
    !list() &&
      says(
        "还没有可以测算的候选产品。请先在「任务看板」建立选品任务，由 Agent 提交候选和成本证据后再回到这里。",
      ),
    "empty-library-points-to-the-task-board",
  );
  await views("list-empty");
}

/** 本机 MCP 服务随应用启动，稍后才就绪。 */
const agentReady = () =>
  wait(
    async () => (await invoke("agent_overview")).service.kind === "running",
    "mcp-running",
  );

/** 登记 Agent，建两个任务，再由它提交候选。看板把新建的排在前面，主流程的任务后建。 */
async function candidates() {
  await agentReady();
  // 返回值里有令牌，不能写进备注或日志。
  await invoke("create_agent", {
    input: { name: "示例 Agent", client: "codex", permission: "read-submit" },
  });
  for (const value of [GATE, MAIN])
    await invoke("create_ops_task", {
      input: {
        module: "selection",
        title: "",
        input: { source: "keyword", value },
        assignee: null,
        agent: null,
      },
    });
  await mark("seed-s61-evidence");
  await openList("candidates");
  await check(
    Object.entries(TITLE).every(
      ([asin, title]) => rowSays(asin, title) && verdict(asin) === "尚未测算",
    ),
    "candidates-are-listed-as-not-planned",
  );
}

async function allGaps() {
  await openPlan("B0TEST0002", "gaps");
  await check(focused(pane()), "opening-moves-focus-to-the-detail");
  await equal(
    gaps(),
    [
      "缺少商品重量证据",
      "缺少商品长度证据",
      "缺少商品宽度证据",
      "缺少商品高度证据",
      "缺少采购价证据",
      ...NO_RULES,
      NO_PLAN,
      noSeason(),
    ],
    "every-gap-is-listed-at-once",
  );
  await check(!form() && !shownPlan(), "gaps-hide-the-form");
  await views("gaps");
  await openPlan("B0TEST0001", "evidence");
  await equal(
    gaps(),
    [...NO_RULES, NO_PLAN, noSeason()],
    "with-evidence-only-parameters-are-missing",
  );
}

/** 全程用键盘：先失败一次，再成功。 */
async function defaultRules() {
  const defaults = () => button("载入默认参数", pane());
  const before = await count("ops_params");
  await click("载入默认参数", "rules-ask", pane());
  await wait(() => focused(button("取消", pane())), "rules-cancel-first");
  await check(
    says("以「已生效」写入参数表，自今天起长期有效，只补还没有的参数") &&
      (await count("ops_params")) === before,
    "loading-rules-asks-before-writing",
  );
  await key("Tab");
  await check(focused(button("确认载入", pane())), "confirm-is-next-to-cancel");
  await mark("failsave-ops_params");
  const load = () => key("Enter");
  await caught(
    "rules-busy",
    load,
    "正在载入…",
    () => wait(() => problem().startsWith("载入失败："), "rules-failed"),
    ["small-dark"],
  );
  await mark("rules-error", problem());
  await check(
    gaps().length === 4 && (await count("ops_params")) === before,
    "failed-loading-writes-nothing-and-can-be-retried",
  );
  await views("rules-failed", () => find("li", pane()).at(-1));
  await mark("savesok-ops_params");

  await caught(
    "rules-busy",
    load,
    "正在载入…",
    () => wait(() => gaps().length === 2, "rules-loaded"),
    ["large-light"],
  );
  await equal(gaps(), [NO_PLAN, noSeason()], "default-rules-fill-two-gaps");
  const rules = (await invoke("list_ops_params")).filter(({ table }) =>
    ["replenish_rule", "screen_rule"].includes(table),
  );
  await check(
    (await count("ops_params")) - before === rules.length &&
      rules.filter(({ table }) => table === "replenish_rule").length === 21 &&
      rules.every(
        (rule) =>
          rule.version === 1 &&
          rule.status === "active" &&
          rule.effectiveFrom === today() &&
          rule.effectiveTo === null &&
          rule.document,
      ),
    "default-rules-are-first-versions-from-today",
  );
  // 载入按钮已经没有了，结果的提示留在页面上并接住焦点。
  await equal(
    [clean(document.activeElement.innerText), Boolean(defaults())],
    [`已载入 ${rules.length} 条默认规则。`, false],
    "the-result-stays-and-takes-focus",
  );
  await views("gaps-fewer", pane);
}

async function restOfInputs() {
  await parameters();
  await refresh("parameters");
  await equal(
    [gaps(), says("已载入")],
    [[`缺少有效的头程报价（${AIR}、${SEA}）`], false],
    "then-only-the-quotes-are-missing",
  );
  await rates();
  await refresh("rates");
  await check(
    !gaps().length &&
      form() &&
      !shownPlan() &&
      says("还没有保存过方案。点「试算」查看"),
    "complete-inputs-show-the-form",
  );
  await mark("keep-rules");
}

// —— 第 2 阶段：Agent 先试算；填写、试算、保存、重新打开；独立核算；出处 ——

async function rulesOnce() {
  await openPlan("B0TEST0001", "rules-kept");
  await check(
    form() && !button("载入默认参数"),
    "restart-keeps-the-parameters",
  );
  await check(
    (await invoke("load_ops_default_rules")) === 0 &&
      !(await changed("rules")).includes("ops_params"),
    "loading-rules-again-writes-nothing",
  );
}

/** 真实的 MCP 请求。Agent 的试算会存下来供报告引用，但不算人保存的方案。 */
async function agentFirst() {
  await agentReady();
  const none = await tool("plan");
  await equal(
    [none.ok, none.error?.code],
    [false, "plan_unavailable"],
    "mcp-plan-get-says-when-nothing-is-saved",
  );
  const { ok, data } = await tool("simulate");
  await check(
    ok &&
      data.calculationId &&
      data.calculatedBy.startsWith("agent:") &&
      data.breakdownCount > 0 &&
      !("lines" in data),
    "mcp-simulate-returns-a-recorded-trial",
  );
  await recomputed(data, DEFAULTS, "mcp-simulate");
  const { plan, events, cash, cap } = await preview();
  await equal(
    [data.plan, data.events, data.cash, data.cap],
    [plan, events, cash, cap],
    "mcp-and-desktop-calculate-the-same",
  );
  const few = await tool("simulate-few");
  await equal(
    [few.data?.plan.units, few.data?.events[0].amount],
    [310, "-1238.45"],
    "mcp-simulate-takes-options",
  );
  await equal(
    [(await tool("plan")).error?.code, await saved()],
    ["plan_unavailable", null],
    "agent-trials-do-not-count-as-saved",
  );
  await openList("agent-trials");
  await check(
    rowSays("B0TEST0001", "尚未测算"),
    "the-list-ignores-agent-trials",
  );
}

async function costBefore() {
  const group = await costSource("cost-none");
  await check(
    group.innerText.includes("尚未测算首批方案") &&
      !button("查看方案出处", group),
    "cost-source-says-not-planned",
  );
  await views("cost-none", () => group);
  await closeSource("cost-none");
}

async function fillTrySave() {
  await openPlan("B0TEST0001", "main");
  await equal(
    Object.keys(LABELS).map((name) => clean(noteOf(input(name)).innerText)),
    ["2,620 件", "10 件", "7 天", "30%", "2.478 USD"].map(
      (value) => "留空用默认值 " + value,
    ),
    "empty-fields-show-the-defaults",
  );
  await check(
    says(
      "默认：上架当天起每天 10.5 件，第 14 天起每天 21 件，第 28 天起每天 35 件。",
      "依据：第 5 名月销 1000 件 × 目标系数 1.05 ÷ 30 = 每天 35 件，再按上架后的爬坡比例分段。",
    ),
    "default-sales-say-where-they-come-from",
  );
  enter(FILLED);
  await equal(
    [values(), clean(noteOf(input("orderUnits")).innerText)],
    [FILLED, "留空由平台按预测销量计算"],
    "the-form-takes-the-input-and-drops-the-default-units",
  );
  const before = [
    await count("ops_calculations"),
    await count("ops_audit_log"),
  ];
  await calculate("试算", "可定款", "try");
  await check(shownPlan() === region(TRIAL), "a-trial-is-marked-unsaved");
  await equal(
    [await count("ops_calculations"), await count("ops_audit_log")],
    before,
    "a-trial-writes-nothing",
  );
  await views("form", form, FOUR);
  await calculate("保存方案", "可定款", "save");
  await equal(
    [await count("ops_calculations"), await count("ops_audit_log")],
    before.map((rows) => rows + 1),
    "saving-writes-one-plan-and-one-audit-entry",
  );
  await check(
    shownPlan() === region(SAVED) && says("本机保存"),
    "a-saved-plan-says-who-saved-it",
  );
  await equal(values(), FILLED, "saving-keeps-the-form");
}

async function reopened() {
  await openList("saved");
  const latest = await saved();
  await check(
    verdict("B0TEST0001") === "可定款" &&
      rowSays(
        "B0TEST0001",
        `${pieces(latest.plan.units)} · ${latest.plan.batches.length} 批`,
        `资金最高占用 ${money(latest.plan.peak)}`,
        `单件完整成本 ${money(latest.plan.completePerUnit)}`,
      ),
    "the-list-shows-the-saved-plan",
  );
  await views("list-saved");
  await open("B0TEST0001", "reopened");
  await equal(
    [values(), unfilled(), notice()],
    [
      {},
      TYPED_ONCE,
      "上次人工填写的值还有 4 项没有填回，留空的项会按默认值计算。",
    ],
    "reopening-says-which-values-were-typed",
  );
  await recomputed(latest, FROM_FORM, "saved-plan");
  await onScreen(latest, "saved-plan");
  await views("result", shownPlan, FOUR);
  await views("batches", () => part("分批发货计划"));
  await views("curve", () => part("资金占用曲线"));
  await views("compare", () => part("方案对比"));
  // 首单按 90 天销量凑满整箱，一次全部发出会略超 90 天。
  const atOnce = find("tbody tr", region("方案对比，可左右滚动")).find((el) =>
    clean(el.innerText).startsWith("一次全部发出"),
  );
  const [reason] = latest.baseline.issues.filter(({ blocking }) => blocking);
  await check(
    reason.code === "sell_out" &&
      clean(atOnce.innerText).includes(`1 项阻止定款 ${reason.message}`),
    "one-big-shipment-breaks-the-90-day-limit",
  );
}

/** 每日进出和每个数的出处。 */
async function traceable() {
  const latest = await saved();
  const daily = find("details", part("资金占用曲线"))[0];
  await press(find("summary", daily)[0]);
  const table = await wait(
    () => daily.open && region("每日资金进出，可左右滚动"),
    "daily-open",
  );
  const days = [...latest.cash, ...latest.events].map(({ on }) => on);
  await equal(
    find("tbody tr", table).map((el) => clean(el.innerText)),
    [...new Set(days)].sort().map((on) => {
      const items = latest.events.filter((item) => item.on === on);
      const point = latest.cash.find((item) => item.on === on);
      return [
        on,
        ...items.map(({ label }) => label),
        ...items.map(({ amount }) =>
          amount.startsWith("-") ? shown(amount) : "+" + shown(amount),
        ),
        point ? shown(point.occupied) : "不变",
      ].join(" ");
    }),
    "the-daily-table-lists-every-payment",
  );
  await views("daily", () => daily);

  const toggle = find("button", shownPlan()).find((el) =>
    clean(el.textContent).startsWith("输入与来源（"),
  );
  await equal(
    clean(toggle.textContent),
    `输入与来源（${latest.inputs.length} 项输入，${latest.lines.length} 行计算明细）`,
    "sources-count-inputs-and-lines",
  );
  await press(toggle);
  const group = await wait(() => region("输入数据"), "sources-open");
  await wait(
    () =>
      ["sellersprite · asin_list", "1688 · price_1688_submit"].every((text) =>
        group.innerText.includes(text),
      ) && !group.innerText.includes("正在读取出处…"),
    "sources-loaded",
  );
  const text = clean(toggle.parentElement.innerText);
  const wanted = [
    "售价：12.39 USD · 证据",
    "电脑 SAMPLE-DEVICE",
    "生产天数：10 天 · 人工填写",
    "定金比例：40 % · 人工填写",
    "单件广告费：2.5 USD · 人工填写",
    "起订量：100 件 · 人工填写",
    "乐观销量倍数：≈1.2381 倍 · 按规则推算",
    "保守销量倍数：≈0.6667 倍 · 按规则推算",
    "replenish_rule/funding_cap_cny 第 1 版",
    ...latest.plan.batches.map(
      ({ channel }) => `freight_quote/${channel}/off_peak 第 1 版`,
    ),
  ];
  await equal(
    wanted.filter((source) => !text.includes(source)),
    [],
    "sources-name-evidence-typed-values-and-parameter-versions",
  );
  await views("sources", () => toggle);
}

async function costReady() {
  const latest = await saved();
  const group = await costSource("cost-ready");
  await check(
    clean(group.innerText).includes(
      `${latest.plan.completePerUnit.amount} USD ${pieces(latest.plan.units)}，分 ${latest.plan.batches.length} 批`,
    ) && !["已过期", "不可定款"].some((text) => group.innerText.includes(text)),
    "cost-source-shows-the-complete-unit-cost",
  );
  await views("cost-ready", () => group);
  await click("查看方案出处", "cost-ready-source", group);
  const origin = `平台计算（replenish.firstBatch，${latest.orderOn}）· 本机`;
  await wait(
    () => clean(group.innerText).includes(origin),
    "cost-ready-source-open",
  );
  await check(
    clean(group.innerText).includes("replenish_rule/funding_cap_cny 第 1 版"),
    "cost-source-names-the-calculation-and-its-parameters",
  );
  await views("cost-ready-source", () => button("查看方案出处", group));
  await closeSource("cost-ready");
  await mark("keep-saved");
}

// —— 第 3 阶段：重启后保留；超过资金上限；参数和证据变化 ——

async function kept() {
  await openList("kept");
  const latest = await saved();
  await check(
    verdict("B0TEST0001") === "可定款" &&
      !(await changed("saved")).includes("ops_calculations"),
    "restart-keeps-the-saved-plan",
  );
  await open("B0TEST0001", "kept");
  await recomputed(latest, FROM_FORM, "plan-after-restart");
  await onScreen(latest, "plan-after-restart");
  await snap("restarted");
  await snapPlan("restarted-plan");
  // 逐项填回，提醒跟着减少。表单和方案不对应时提示重新试算。
  enter({ minimumOrder: "100", depositPercent: "4" });
  await equal(
    [unfilled(), says(EDITED)],
    [TYPED_ONCE.slice(1), true],
    "typing-a-value-again-ticks-it-off",
  );
  await snap("refilling");
  enter(FILLED);
  await check(
    !unfilled().length &&
      says("上次保存时人工填写的值都已重新填写。") &&
      notice().startsWith("试算不写入记录。"),
    "typing-every-value-again-ends-the-reminder",
  );
  enter(BLANK);
}

/** 列表和详情都标为已过期，并写明原因。 */
async function stale(reason, tag, asin = "B0TEST0001") {
  await openList(tag);
  await check(verdict(asin) === "已过期", tag + "-list-says-stale");
  await snap(tag + "-list");
  await open(asin, tag);
  await check(
    says(STALE, reason, "保存时的结论：可定款。") &&
      !says("没有阻止定款的问题"),
    tag + "-detail-gives-the-reason",
  );
}
/** 重新保存后，列表和详情都恢复。 */
async function recovered(given, tag, asin = "B0TEST0001") {
  await calculate("保存方案", "可定款", tag);
  await recomputed(await saved(asin), given, tag);
  await check(
    !says(STALE) && says("没有阻止定款的问题。是否定款仍由人决定。"),
    tag + "-detail-is-current-again",
  );
  await back(tag + "-back");
  await check(verdict(asin) === "可定款", tag + "-list-is-current-again");
}

async function capLowered() {
  await setCap("20000");
  await stale(
    "所用参数已更新或失效：replenish_rule/funding_cap_cny。",
    "cap-changed",
  );
  await views("cap-changed", shownPlan);
  const group = await costSource("cost-stale");
  await check(
    group.innerText.includes(
      "方案已过期，请到「补货计划」查看原因并重新测算。",
    ),
    "cost-source-says-stale",
  );
  await views("cost-stale", () => group);
  await closeSource("cost-stale");
}

async function overCap() {
  await openPlan("B0TEST0001", "over");
  await calculate("试算", "不可定款", "over-try");
  await calculate("保存方案", "不可定款", "over-save");
  const latest = await saved();
  const { peak } = await recomputed(latest, CAPPED, "over-cap-plan");
  await check(
    peak > 2000000n &&
      !latest.finalizable &&
      latest.suggestions[0].startsWith(
        `减少首批：${pieces(latest.affordableUnits)}分 `,
      ) &&
      says(
        overBy(peak, 2000000n),
        "可以这样调整：",
        ...latest.suggestions,
        `不超上限最多可下 ${pieces(latest.affordableUnits)}。`,
      ),
    "over-the-cap-gives-the-reason-and-the-affordable-units",
  );
  await onScreen(latest, "over-cap-plan");
  await views("over-cap", shownPlan, FOUR);
  await back("over-back");
  await check(
    verdict("B0TEST0001") === "不可定款",
    "the-list-says-not-finalizable",
  );
  await snap("over-cap-list");
  const source = await costSource("cost-over");
  await check(
    source.innerText.includes("这个方案不可定款，原因见「补货计划」。"),
    "cost-source-says-not-finalizable",
  );
  await views("cost-over", () => source);
  await closeSource("cost-over");
}

async function withinCap() {
  await openPlan("B0TEST0001", "fill");
  const {
    affordableUnits: units,
    plan: { units: wanted },
  } = await saved();
  await calculate("试算", "不可定款", "fill-try");
  await click(`填入 ${pieces(units)}`, "fill-in", shownPlan());
  await check(
    input("orderUnits").value === String(units) &&
      notice() === `已填入 ${pieces(units)}，请重新试算。` &&
      focused(button("试算", form())) &&
      says(EDITED),
    "filling-in-asks-for-a-new-trial",
  );
  await snap("filled-in", false);
  await key("Enter");
  await wait(() => notice().startsWith("试算完成，可定款。"), "fill-again");
  const trial = await preview({ orderUnits: units });
  const mine = await recomputed(
    trial,
    { ...CAPPED, wanted: units },
    "affordable-plan",
  );
  await onScreen(trial, "affordable-plan");
  // 逐箱试到原来的件数，没有更大的件数也不超上限。
  const larger = [];
  for (
    let next = units + GOODS.perCarton;
    next <= wanted;
    next += GOODS.perCarton
  )
    if ((await preview({ orderUnits: next })).finalizable) larger.push(next);
  await equal(larger, [], "no-larger-order-stays-within-the-cap");
  const more = await preview({ orderUnits: units + 1 });
  await check(
    mine.units === units && mine.peak <= 2000000n && trial.finalizable,
    "the-affordable-units-stay-within-the-cap",
  );
  await check(
    more.plan.units === units + GOODS.perCarton && !more.finalizable,
    "one-more-carton-goes-over-the-cap",
  );
  await calculate("保存方案", "可定款", "fill-save");
  await views("within-cap", shownPlan);
}

async function changedInputs() {
  await setCap("50000");
  await setParam("replenish_rule", "safety_days", "8");
  await stale(
    "所用参数已更新或失效：replenish_rule/funding_cap_cny、replenish_rule/safety_days。",
    "rule-changed",
  );
  await recovered({ ...DEFAULTS, safety: 8 }, "rule-changed-again");
  await mark("seed-s61-price");
  await stale("所用证据已更新或失效：售价。", "evidence-changed");
  await views("evidence-changed", shownPlan);
  // 广告费还按售价的两成。
  await recovered({ ...UPDATED, ad: "2.598" }, "evidence-changed-again");
  // 保存时还没有的来源也让方案过期，重新保存后用上它。
  await setParam("selection.microPlan", "US/B0TEST0001", {
    netSalesUsd: "11",
    adCostUsd: UPDATED.ad,
    returnRate: "0.01",
    lossPerReturnUsd: "1",
    paybackDays: "55",
    investmentCny: "15000",
  });
  await stale(
    "保存后有了新的来源：selection.microPlan/US/B0TEST0001。",
    "new-source",
  );
  await snapPlan("new-source");
  await recovered(UPDATED, "new-source-again");
}

/** 保存时没有市场销量证据，按成本方案的日销算。后来补录，方案同样过期。 */
async function lateEvidence() {
  await openPlan("B0TEST0004", "late");
  await check(
    says(
      "依据：缺市场证据，按成本方案的日销每天 2 件，再按上架后的爬坡比例分段。",
    ),
    "without-market-evidence-sales-come-from-the-cost-plan",
  );
  await calculate("保存方案", "可定款", "late-save");
  const latest = await saved("B0TEST0004");
  const sales = [
    [0, "0.6"],
    [14, "1.2"],
    [28, "2"],
  ];
  const given = { ...DEFAULTS, safety: 8 };
  await recomputed(latest, { ...given, sales }, "without-market-evidence");
  await onScreen(latest, "without-market-evidence");
  await mark("seed-s61-market");
  await stale(
    "保存后有了新的来源：Top100 月销量、第 5 名月销量。",
    "market-added",
    "B0TEST0004",
  );
  await snapPlan("market-added");
  await recovered(given, "market-added-again", "B0TEST0004");
}

// —— 第 4 阶段：失败与重试、填写错误、未保存的输入 ——

async function listFailures() {
  await mark("break-ops_candidates");
  await nav(PAGE);
  await wait(() => problem().startsWith("读取候选产品失败："), "list-failed");
  await check(
    problem().includes(UNAVAILABLE) && !list(),
    "a-failed-first-read-says-why",
  );
  await views("list-failed");
  await mark("heal-ops_candidates");
  await click("重试", "list-retry", pane());
  await wait(() => row("B0TEST0001"), "list-retried");
  await check(!problem(), "retry-loads-the-list");
  await check(focused(pane()), "retrying-the-list-keeps-focus-in-the-view");

  const before = clean(list().innerText);
  await mark("break-ops_candidates");
  await click("刷新", "list-stale", pane());
  await wait(() => problem().startsWith("刷新失败："), "list-refresh-failed");
  await equal(
    [problem(), clean(list().innerText)],
    [`刷新失败：${UNAVAILABLE}下面是上次读取的内容。`, before],
    "a-failed-refresh-keeps-the-list",
  );
  await views("list-refresh-failed");
  await mark("heal-ops_candidates");
  await refresh("list-again");
  await check(!problem(), "the-next-refresh-clears-the-error");
}

async function detailFailures() {
  const start = () => press(find("button", row("B0TEST0001"))[0]);
  await caught("detail-loading", start, "正在读取首批方案…", async () => {
    await wait(() => form() && shownPlan(), "detail-loaded");
    await back("detail-back");
  });

  await mark("break-ops_candidates");
  await start();
  await wait(() => problem().startsWith("读取首批方案失败："), "detail-failed");
  await check(
    problem().includes(UNAVAILABLE) && !form() && !shownPlan(),
    "a-failed-detail-read-says-why",
  );
  await views("detail-failed");
  await mark("heal-ops_candidates");
  await click("重试", "detail-retry", pane());
  await wait(() => form() && shownPlan(), "detail-retried");
  await check(!problem(), "retry-loads-the-detail");
  await check(focused(pane()), "retrying-the-detail-keeps-focus-in-the-view");

  const before = clean(shownPlan().innerText);
  await mark("break-ops_candidates");
  await click("刷新", "detail-stale", pane());
  await wait(() => problem().startsWith("刷新失败："), "detail-refresh-failed");
  await equal(
    [problem(), clean(shownPlan().innerText)],
    [`刷新失败：${UNAVAILABLE}下面是上次读取的内容。`, before],
    "a-failed-refresh-keeps-the-plan",
  );
  await views("detail-refresh-failed");
  await mark("heal-ops_candidates");
  await refresh("detail-again");
  await check(!problem(), "refreshing-the-detail-clears-the-error");
}

async function workFailures() {
  enter(FILLED);
  await mark("break-ops_candidates");
  await click("试算", "try-failing", form());
  await wait(() => problem().startsWith("试算失败："), "try-failed");
  await equal(
    [problem(), values()],
    [`试算失败：${UNAVAILABLE}`, FILLED],
    "a-failed-trial-keeps-the-input",
  );
  await views("try-failed", form);
  await mark("heal-ops_candidates");
  await calculate("试算", "可定款", "try-again");
  await check(!problem(), "a-new-trial-clears-the-error");

  const rows = await count("ops_calculations");
  await mark("failsave-ops_calculations");
  await click("保存方案", "save-failing", form());
  await wait(() => problem().startsWith("保存失败："), "save-failed");
  await equal(
    [problem(), values(), await count("ops_calculations")],
    ["保存失败：运营数据暂不可用，请稍后重试。输入已保留。", FILLED, rows],
    "a-failed-save-keeps-the-input-and-writes-nothing",
  );
  await views("save-failed", form);
  await mark("savesok-ops_calculations");

  const locked = () =>
    find('button[aria-disabled="true"]', form()).map((el) =>
      clean(el.textContent),
    );
  const startTrial = async () => {
    await press(button("试算", form()));
    await wait(() => locked().length, "try-started", 3000);
    await equal(locked(), ["正在试算…"], "a-running-trial-can-be-saved");
  };
  await caught("try-busy", startTrial, "正在试算…", () =>
    wait(() => notice().startsWith("试算完成，"), "try-busy-done"),
  );
  // 试算还没有结果就保存：试算的结果一次也不出现，只显示保存的结果。
  let told;
  const saveOverTrial = async () => {
    await startTrial();
    told = watching(notice);
    await press(button("保存方案", form()));
    await wait(() => locked().length === 2, "save-started", 3000);
    await equal(locked(), ["试算", "正在保存…"], "saving-locks-both-buttons");
  };
  await caught("save-busy", saveOverTrial, "正在保存…", async () => {
    await wait(() => notice().startsWith("方案已保存，"), "save-busy-done");
    await pause(1000);
    await check(
      !told().some((text) => text.startsWith("试算完成")),
      "a-trial-overtaken-by-a-save-is-never-shown",
    );
  });
  await equal(
    [
      notice(),
      shownPlan() === region(SAVED),
      await count("ops_calculations"),
      problem(),
    ],
    ["方案已保存，可定款。结果在下方。", true, rows + TWO.length, ""],
    "each-save-writes-one-plan",
  );

  // 保存后表单还留着填写的值。这时刷新失败，方案和输入都不变。
  const plan = clean(shownPlan().innerText);
  await mark("break-ops_candidates");
  await click("刷新", "refresh-failing", pane());
  await wait(() => problem().startsWith("刷新失败："), "refresh-failed");
  await equal(
    [values(), clean(shownPlan().innerText)],
    [FILLED, plan],
    "a-failed-refresh-keeps-the-input-too",
  );
  await views("refresh-failed-with-input");
  await mark("heal-ops_candidates");
  await refresh("refresh-healed");
  await equal(
    [problem(), values()],
    ["", FILLED],
    "refreshing-keeps-the-input",
  );
}

async function fieldErrors() {
  enter({
    orderUnits: "0",
    minimumOrder: "1.5",
    productionDays: "366",
    depositPercent: "100.01",
    adCostUsd: "-1",
  });
  await click("试算", "errors", form());
  await equal(
    errors(),
    {
      orderUnits: "请填写大于 0 的整数件数。",
      minimumOrder: "请填写大于 0 的整数件数。",
      productionDays: "请填写 0 到 365 之间的整数天数。",
      depositPercent: "请填写 0 到 100 之间的比例，最多两位小数。",
      adCostUsd: "请填写不小于 0 的金额，最多四位小数。",
    },
    "each-wrong-field-says-why",
  );
  await check(
    focused(input("orderUnits")) && says(EDITED),
    "the-first-wrong-field-gets-focus-and-the-old-result-is-marked",
  );
  await views("field-errors", form);
  enter(BLANK);
}

async function customSales() {
  await click("自定义日销", "sales-open", form());
  await equal(
    [values(), document.activeElement.name],
    [
      {
        "units-0": "10.5",
        "day-1": "14",
        "units-1": "21",
        "day-2": "28",
        "units-2": "35",
      },
      "units-0",
    ],
    "custom-sales-start-from-the-defaults",
  );
  await click("添加一段", "sales-add", form());
  await check(focused(input("day-3")), "a-new-phase-gets-focus");
  const type = (entries) => {
    for (const [name, value] of Object.entries(entries))
      fill(input(name), value);
  };
  type({ "units-1": "0", "day-2": "14", "day-3": "730", "units-3": "5.1234" });
  await click("试算", "sales-errors", form());
  await equal(
    errors(),
    {
      "units-1": "请填写大于 0 的日销，最多三位小数。",
      "day-2": "要晚于上一段的起始天数。",
      "day-3": "请填写不超过 729 的整数天数。",
      "units-3": "请填写大于 0 的日销，最多三位小数。",
    },
    "each-wrong-phase-says-why",
  );
  await check(focused(input("units-1")), "the-first-wrong-phase-gets-focus");
  await views("sales-errors", () => input("units-0").closest("fieldset"));
  await click("移除第 4 段", "sales-remove", form());
  await check(
    focused(button("添加一段", form())),
    "removing-a-phase-keeps-focus-in-the-form",
  );
  await click("移除第 3 段", "sales-remove-more", form());
  // 卖得太快：一次发完超上限，分批又赶不上，出现断货和发晚的提醒。
  enter({ orderUnits: "5400" });
  type({ "units-0": "300", "day-1": "7", "units-1": "400" });
  await calculate("试算", "可定款", "sales-try");
  const trial = await preview({
    orderUnits: 5400,
    sales: [
      { fromDay: 0, dailyUnits: "300" },
      { fromDay: 7, dailyUnits: "400" },
    ],
  });
  const sales = [
    [0, "300"],
    [7, "400"],
  ];
  const { issues } = await recomputed(
    trial,
    { ...UPDATED, wanted: 5400, sales },
    "custom-sales",
  );
  await check(
    ["cover_low", "ship_late", "stock_out"].every((wanted) =>
      issues.some(({ code }) => code === wanted),
    ),
    "selling-too-fast-warns-about-late-batches-and-stock-outs",
  );
  await onScreen(trial, "custom-sales");
  await views("custom-sales", shownPlan);
  await views("custom-sales-compare", () => part("方案对比"));
  await click("恢复默认日销", "sales-reset", form());
  await check(
    focused(button("自定义日销", form())) && says(EDITED),
    "going-back-to-the-default-sales-asks-for-a-new-trial",
  );
  enter(BLANK);
}

/** 默认件数不足起订量时提高并提醒，人填的件数低于起订量时拒绝。 */
async function minimumOrder() {
  enter({ minimumOrder: "3000" });
  await calculate("试算", "可定款", "minimum-try");
  const trial = await preview({ minimumOrder: 3000 });
  await recomputed(trial, { ...UPDATED, minimum: 3000 }, "minimum-order");
  await onScreen(trial, "minimum-order");
  await check(
    says("按销量只需 2,620 件，不足起订量 3,000 件，已提高到 3,000 件"),
    "too-few-units-are-raised-to-the-minimum-order-with-a-reminder",
  );
  await snapPlan("minimum-order");
  const typed = { orderUnits: "500", minimumOrder: "1000" };
  enter(typed);
  await click("试算", "minimum-refused", form());
  await wait(() => problem().startsWith("试算失败："), "minimum-refused-done");
  await equal(
    [problem(), values()],
    ["试算失败：下单 500 件，低于起订量 1,000 件", typed],
    "typed-units-below-the-minimum-order-are-refused",
  );
  await snapProblem("minimum-refused");
  enter(BLANK);
}

async function unsavedInput() {
  const edited = { ...FILLED, orderUnits: "800" };
  enter(edited);
  await press(navButton("ops-board"));
  await check(
    focused(button("继续编辑", await asked("leaving"))),
    "leaving-with-input-asks-and-suggests-staying",
  );
  await views("unsaved");
  await leave("继续编辑", "stay");
  await equal(
    [current(PAGE), values()],
    [true, edited],
    "staying-keeps-the-input",
  );
  await click("刷新", "refresh-unsaved", pane());
  await leave("继续编辑", "refresh-stay");
  await equal(values(), edited, "refreshing-asks-before-dropping-the-input");
  await click("返回列表", "discard-back", pane());
  await leave("放弃并离开", "discard");
  await wait(() => list() && button("刷新", pane()), "discarded");
  await open("B0TEST0001", "after-discard");
  await equal(values(), {}, "discarding-clears-the-form");

  const rows = await count("ops_calculations");
  enter({ orderUnits: "500" });
  await mark("failsave-ops_calculations");
  await press(navButton("ops-board"));
  await leave("保存后离开", "leave-failing");
  await wait(() => problem().startsWith("保存失败："), "leave-failed");
  await equal(
    [current(PAGE), values(), await count("ops_calculations")],
    [true, { orderUnits: "500" }, rows],
    "a-failed-save-does-not-leave",
  );
  await mark("savesok-ops_calculations");
  await press(navButton("ops-board"));
  await leave("保存后离开", "leave-saving");
  await wait(() => current("ops-board"), "leave-saved");
  await equal(
    [await count("ops_calculations"), (await entry()).latest.units],
    [rows + 1, 500],
    "save-and-leave-saves-once",
  );
}

// —— 第 5 阶段：只用键盘；Agent 读取方案、提交报告；备份与恢复 ——

/** 按 Tab 走到目标，最多 60 次。 */
async function tabTo(target, tag, step = "Tab") {
  for (let presses = 0; presses < 60; presses++) {
    if (focused(target())) return;
    await mark("key-" + step);
    await pause(60);
  }
  stage = tag;
  throw Error("unreachable");
}
/** 键盘流程保存的方案。 */
const TYPED = { ...UPDATED, production: 12, deposit: "0.5" };

async function keyboardOnly() {
  await size(true);
  await theme(true);
  await tabTo(() => navButton(PAGE), "kb-nav");
  await key("Enter");
  await wait(() => row("B0TEST0001"), "kb-list");
  await tabTo(() => find("button", row("B0TEST0001"))[0], "kb-open");
  await snap("kb-list", false);
  await key("Enter");
  await wait(() => form() && focused(pane()), "kb-detail");
  await equal(
    unfilled(),
    ["下单件数 500 件"],
    "the-last-typed-value-is-listed",
  );
  await tabTo(() => input("productionDays"), "kb-days");
  for (const digit of "12") await key(digit);
  await tabTo(() => input("depositPercent"), "kb-deposit");
  for (const digit of "50") await key(digit);
  await equal(
    values(),
    { productionDays: "12", depositPercent: "50" },
    "real-keys-fill-the-form",
  );

  // 未保存时离开：默认停在「继续编辑」，Escape 关闭后焦点回到原按钮。
  await tabTo(() => button("返回列表", pane()), "kb-back", "ShiftTab");
  await key("Enter");
  await check(
    focused(button("继续编辑", await asked("kb-leaving"))),
    "keyboard-leaving-asks-first",
  );
  await escapeKey();
  await wait(() => !dialog() && focused(button("返回列表", pane())), "kb-stay");
  await check(
    values().productionDays === "12",
    "escape-keeps-the-input-and-returns-focus",
  );

  await tabTo(() => input("depositPercent"), "kb-deposit-again");
  await key("Enter");
  await wait(() => notice().startsWith("试算完成，可定款。"), "kb-tried");
  await tabTo(() => button("保存方案", form()), "kb-save");
  await key("Space");
  await wait(() => notice().startsWith("方案已保存，可定款。"), "kb-saved");
  await check(!region("上次人工填写的值"), "saving-again-ends-the-reminder");
  await snap("kb-saved", false);

  const batches = () => region("分批发货计划，可左右滚动");
  await tabTo(batches, "kb-batches");
  await check(
    batches().scrollLeft === 0 && batches().scrollWidth > batches().clientWidth,
    "the-batch-table-is-wider-than-the-small-window",
  );
  for (let presses = 0; presses < 4; presses++) await key("Right");
  await pause(500);
  await check(batches().scrollLeft > 0, "arrow-keys-scroll-the-wide-table");
  await snap("kb-batches", false);
  const daily = () => find("details", part("资金占用曲线"))[0];
  await tabTo(() => find("summary", daily())[0], "kb-daily");
  await check(
    !daily().open && !region("输入数据"),
    "daily-cash-and-sources-start-closed",
  );
  await key("Enter");
  await wait(() => daily().open, "kb-daily-open");
  await tabTo(
    () =>
      find("button", shownPlan()).find((el) =>
        clean(el.textContent).startsWith("输入与来源（"),
      ),
    "kb-sources",
  );
  await key("Enter");
  await wait(() => region("输入数据"), "kb-sources-open");
  await check(
    region("每日资金进出，可左右滚动").innerText.includes("采购定金") &&
      region("输入数据"),
    "keyboard-opens-daily-cash-and-sources",
  );
  await snap("kb-sources", false);
  await tabTo(() => button("返回列表", pane()), "kb-return", "ShiftTab");
  await key("Enter");
  await wait(() => list() && button("刷新", pane()), "kb-returned");
  await check(
    focused(pane()) && verdict("B0TEST0001") === "可定款",
    "going-back-moves-focus-to-the-list",
  );
  await theme(false);
  await size(false);
}

async function agentReads() {
  await agentReady();
  const latest = await saved();
  const { lines, ...fields } = latest;
  const { data } = await tool("plan");
  await equal(
    data,
    { ...fields, breakdownCount: lines.length },
    "mcp-plan-get-returns-the-plan-saved-by-a-person",
  );
  const trial = await tool("simulate");
  await check(
    trial.ok && trial.data.calculationId !== latest.calculationId,
    "mcp-simulate-records-another-trial",
  );
  await equal(
    [(await tool("plan")).data.calculationId, (await saved()).calculationId],
    [latest.calculationId, latest.calculationId],
    "an-agent-trial-does-not-replace-the-saved-plan",
  );
  const cost = {
    label: "首批方案单件完整成本（含预计在库仓储费）",
    status: "ready",
    plan: (await entry()).latest,
  };
  await equal(
    await tool("report"),
    cost,
    "the-report-cost-section-carries-the-complete-unit-cost",
  );
  await setCap("30000");
  const old = await tool("plan");
  await equal(
    [old.data.stale, old.data.staleReason],
    [true, "所用参数已更新或失效：replenish_rule/funding_cap_cny。"],
    "mcp-plan-get-says-when-the-plan-is-stale",
  );
  await setCap("50000");
  const audit = (await invoke("agent_overview")).audit
    .filter(({ tool: name }) => name.startsWith("replenish_"))
    .map(({ tool: name, result }) => `${name} ${result}`);
  await mark("mcp-audit", audit.join("\n"));
  await check(
    ["replenish_simulate ok", "replenish_plan_get ok"].every((line) =>
      audit.includes(line),
    ),
    "mcp-calls-are-audited",
  );
  await nav("ops-agents");
  const log = await wait(
    () => region("最近调用（最近 20 条）"),
    "mcp-audit-open",
  );
  await check(
    ["replenish_simulate", "replenish_plan_get"].every((name) =>
      find("tbody tr", log).some((el) =>
        clean(el.innerText).includes(`示例 Agent ${name} 成功`),
      ),
    ),
    "the-agent-page-lists-both-tools",
  );
  log.scrollIntoView({ block: "start" });
  await snap("mcp-audit", false);
}

/** 系统文件对话框点不了：选文件的步骤换成固定路径，备份和恢复用产品自己的函数。 */
function chooseFiles() {
  const send = window.fetch;
  const steps = { create_backup: "backup", prepare_restore: "restore" };
  window.fetch = async (url, options) => {
    const step = steps[String(url).split("/").pop()];
    if (!step) return send(url, options);
    let [body, status] = [undefined, "ok"];
    try {
      body = await mark(step);
    } catch (error) {
      [body, status] = [JSON.stringify(error.message), "error"];
    }
    return new Response(body, {
      headers: { "Content-Type": "application/json", "Tauri-Response": status },
    });
  };
}

async function backupAndRestore() {
  // 上限换过两次版本，先重新保存一份有效的方案。
  await openPlan("B0TEST0001", "backup");
  enter({ productionDays: "12", depositPercent: "50" });
  await calculate("保存方案", "可定款", "backup-save");
  const before = await saved();
  await mark("keep-backup");
  chooseFiles();
  await nav("data");
  await click("创建备份", "backup-create");
  await wait(() => visible("备份已完成"), "backup-created");
  await snap("backup-created");

  await setCap("20000");
  await openPlan("B0TEST0001", "after-backup");
  enter({ depositPercent: "50" });
  await calculate("保存方案", "不可定款", "after-backup-save");
  const { calculationId, affordableUnits } = await saved();
  await check(
    calculationId !== before.calculationId,
    "the-plan-changes-after-the-backup",
  );
  // 可下件数是按上次填写的定金比例算的，重新打开后填入时要提醒先填回。
  await openPlan("B0TEST0001", "fill-typed");
  const fits = pieces(affordableUnits);
  await click(`填入 ${fits}`, "fill-typed", shownPlan());
  await equal(
    [values(), notice(), unfilled()],
    [
      { orderUnits: String(affordableUnits) },
      `已填入 ${fits}。这个件数是按上次人工填写的值算出的，请先填回表单上方列出的值，再试算。`,
      ["定金比例 50 %"],
    ],
    "filling-in-reminds-of-the-typed-values",
  );
  await snap("filled-in-typed", false);
  enter(BLANK);

  await nav("data");
  await click("从备份恢复", "restore-choose");
  await wait(
    () => dialog()?.innerText.includes("确认恢复备份"),
    "restore-asked",
  );
  await snap("restore-asked", false);
  await click("替换为此备份", "restore-confirm", dialog());
  await wait(
    () => visible("备份恢复成功") && visible("工作空间已重新连接"),
    "restored",
  );
  await snap("restore-done");
  await equal(await saved(), before, "restore-brings-back-the-plan");
  await check(
    !(await changed("backup")).some((table) => table.startsWith("ops_")),
    "restore-brings-back-every-ops-table",
  );
  await openPlan("B0TEST0001", "after-restore");
  await recomputed(before, TYPED, "restored-plan");
  await onScreen(before, "restored-plan");
  await snap("restored");
  await snapPlan("restored-plan");
}

// —— 第 6 阶段：定款关口和资金上限的边界 ——

/** 六个维度的得分，合计 87。 */
const SCORES = ["18", "13", "13", "17", "17", "9"];
const handoff = () => region("定款交接");

/**
 * 关口任务走到排雷中：Agent 补齐证据、写完报告，平台生成第 1 版，再由人评分、选「留」、勾完清单。
 * 交回读取这一版报告的函数。
 */
async function vetted() {
  await agentReady();
  // 财务假设要在生成报告之前录入，之后再录报告会过期。方案的单件广告费也从这里取。
  await setParam("selection.microPlan", "US/B0TEST0003", {
    netSalesUsd: "11",
    adCostUsd: GATED.ad,
    returnRate: "0.01",
    lossPerReturnUsd: "1",
    paybackDays: "55",
    investmentCny: "15000",
  });
  await mark("seed-s61-review");
  const { taskId } = await entry("B0TEST0003");
  const { candidates } = await invoke("get_ops_report_overview", { taskId });
  const reportId = candidates[0].versions[0].id;
  const report = () => invoke("get_ops_report", { reportId });

  const { dimensions } = await report();
  const scores = dimensions.map(({ code }, index) => ({
    code,
    score: SCORES[index],
    reason: "按报告数字判断",
  }));
  await invoke("score_ops_report", { input: { reportId, scores } });
  await invoke("conclude_ops_report", {
    input: {
      reportId,
      decision: "keep",
      reason: "数字都达标。",
      taskVersion: (await report()).task.version,
      ownerConfirmed: true,
    },
  });
  for (const { id, version } of (await report()).vetting)
    await invoke("update_ops_vetting_item", {
      input: { id, version, done: true, note: "已核对第 1 版" },
    });
  return report;
}

/** 从看板的卡片打开关口任务的报告。 */
async function openReport(tag) {
  await nav("ops-board");
  const card = await wait(
    () =>
      find('[role="group"]').find((el) =>
        nameOf(el).startsWith(`操作：关键词：${GATE}（`),
      ),
    tag + "-card",
  );
  await click("打开报告", tag + "-open-report", card);
  await wait(() => handoff() && button("刷新"), tag + "-report-read");
}
async function snapHandoff(name) {
  handoff().scrollIntoView({ block: "start" });
  await snap(name + "-report", false);
}
/** 报告页写着同样的原因，「定款」按不下去。 */
async function onReport(reasons, tag) {
  const submit = find("button", handoff()).find(
    (el) => clean(el.textContent) === "定款",
  );
  await equal(
    [
      find("li", handoff()).map((el) => clean(el.innerText)),
      submit?.getAttribute("aria-disabled"),
    ],
    [reasons, "true"],
    "the-report-agrees-" + tag,
  );
  await snapHandoff(tag);
}
/** 用报告页的按钮打开这个候选的方案。 */
async function planFromReport(name, tag) {
  await click(name, tag + "-to-plan", handoff());
  await wait(
    () =>
      current(PAGE) &&
      pane() &&
      find("h2", pane()).some(
        (el) => clean(el.textContent) === TITLE.B0TEST0003,
      ) &&
      button("刷新", pane()),
    tag + "-plan-read",
  );
}

async function gate() {
  const report = await vetted();
  /** 和报告页提交的内容一样。被拒绝时原因要相同，也不能留下定款记录。 */
  const attempt = async (wanted, tag) => {
    const { version, task, content } = await report();
    const competitors = content.sample.competitors
      .filter(({ asin }) => asin !== "B0TEST0003")
      .slice(0, 3)
      .map(({ asin }) => ({ asin, reason: "同款同价位" }));
    const outcome = await invoke("finalize_ops_candidate", {
      input: {
        reportId: version.id,
        taskVersion: task.version,
        competitors,
        reason: "首批小单试卖",
        ownerConfirmed: true,
      },
    }).then(
      () => "ok",
      ({ message }) => message,
    );
    await equal(
      [outcome, await count("ops_finalizations")],
      [wanted, wanted === "ok" ? 1 : 0],
      tag,
    );
  };
  const refused = (reason) => `还不能定款：${reason}。`;
  await attempt(
    refused("还没有人保存过首批方案"),
    "finalizing-needs-a-saved-plan",
  );
  await openReport("gate-none");
  await onReport(["还没有人保存过首批方案。"], "gate-none");

  await setCap("20000");
  await planFromReport("去补货计划测算", "gate-none");
  await calculate("保存方案", "不可定款", "gate-over");
  const { peak } = await recomputed(
    await saved("B0TEST0003"),
    GATED,
    "gate-plan",
  );
  await snapPlan("gate-over");
  const over = overBy(peak, 2000000n);
  await attempt(
    refused(`首批方案有阻止项：${over}`),
    "finalizing-is-refused-over-the-cap",
  );
  await openReport("gate-over");
  await onReport(["首批方案有阻止项，原因见下方。", over], "gate-over");

  await setCap("50000");
  const reason = "所用参数已更新或失效：replenish_rule/funding_cap_cny";
  await attempt(
    refused(`首批方案已过期（${reason}）`),
    "finalizing-is-refused-when-stale",
  );
  await click("刷新", "gate-stale-refresh");
  await wait(() => handoff() && button("刷新"), "gate-stale-report-read");
  await onReport(["首批方案已过期，原因见下方。", reason], "gate-stale");
  await planFromReport("打开补货计划", "gate-stale");
  await check(
    says(STALE, reason + "。", "保存时的结论：不可定款。"),
    "the-page-agrees-that-the-plan-is-stale",
  );
  await snapPlan("gate-stale");
  await calculate("保存方案", "可定款", "gate-ready");
  await snapPlan("gate-ready");
  await attempt("ok", "finalizing-works-with-a-current-plan");

  await click("保存方案", "gate-closed", form());
  await wait(() => problem().startsWith("保存失败："), "gate-closed-refused");
  await equal(
    problem(),
    "保存失败：任务已定款或已淘汰，不能再保存首批方案。输入已保留。",
    "a-finalized-task-takes-no-more-plans",
  );
  await snapProblem("gate-closed");
  await back("gate-back");
  await check(
    !row("B0TEST0003") && row("B0TEST0001"),
    "a-finalized-candidate-leaves-the-list",
  );
  await openReport("gate-done");
  await check(
    clean(handoff().innerText).includes("已定款 · 按第 1 版 · 本机 · "),
    "the-report-shows-the-finalized-plan",
  );
  await snapHandoff("gate-done");
}

/** 最高占用等于上限时允许，超出一分就阻止。 */
async function exactCap() {
  await setCap("20000");
  const peak = round(dec((await preview()).plan.peak.amount), 2);
  await setCap(fromCents(peak));
  await openPlan("B0TEST0001", "cap-equal");
  await calculate("试算", "可定款", "cap-equal-try");
  const amount = `${shown(fromCents(peak))} CNY`;
  const [value, note] = figure("资金占用最高点");
  await check(
    value === amount && note.includes(`上限 ${amount}`),
    "a-peak-equal-to-the-cap-is-allowed",
  );
  await snapPlan("cap-equal");
  await setCap(fromCents(peak - 1n));
  await calculate("试算", "不可定款", "cap-below-try");
  await check(
    says(overBy(peak, peak - 1n)) &&
      overBy(peak, peak - 1n).endsWith("超出 0.01 元"),
    "one-cent-over-the-cap-is-refused",
  );
  await snapPlan("cap-below");
}

const phases = {
  1: [emptyLibrary, candidates, allGaps, defaultRules, restOfInputs],
  2: [
    rulesOnce,
    agentFirst,
    costBefore,
    fillTrySave,
    reopened,
    traceable,
    costReady,
  ],
  3: [kept, capLowered, overCap, withinCap, changedInputs, lateEvidence],
  4: [
    listFailures,
    detailFailures,
    workFailures,
    fieldErrors,
    customSales,
    minimumOrder,
    unsavedInput,
  ],
  5: [keyboardOnly, agentReads, backupAndRestore],
  6: [gate, exactCap],
};
run(async () => {
  for (const work of phases[PHASE]) await work();
});
