// 后台任务的费用和厂商错误：运行中用完每月上限、剩下的不够再开始、调高以后继续，
// 厂商中途返回 401 和 500，以及有请求没有用量时卡片写「未知」（#70 第三个 PR）。
// prepare 1: s70c-base
// uses: agent.js
const CAPPED = "类目节点：100:200:300";
const UNKNOWN = "类目节点：100:200:303";

async function setUp() {
  await enableAi();
  await openUsage("setup");
  await savePrices();
  await saveCap("1", "setup-cap");
}

/** 第一轮花掉 $0.968，剩下的不够再发一次：停下，写明原因，任务放回。 */
async function capUsedUp() {
  await jobScript({
    ...say(tool("rules_get"), lookup("300")),
    end: "ok-480000-1000",
  });
  await openBoard(CAPPED);
  await start(CAPPED, "cap", { notes: NOTES });
  const text = await ended(CAPPED, "cap");
  const job = await jobOf(CAPPED);
  await mark("cap-job", JSON.stringify(job));
  await check(
    text.endsWith("：失败：每月费用上限不够下一次请求。" + RELEASED) &&
      job.status === "failed" &&
      job.errorCode === "MODEL_BUDGET_EXCEEDED" &&
      job.rounds === 1 &&
      job.costUsd === "0.968" &&
      (await posts()) === 1,
    "run-stops-when-the-cap-is-used-up",
  );
  await cardShots(CAPPED, "cap-used-up", pair);
}

/** 剩下的不够：确认框写着剩余额度，点「开始」时由平台拒绝并写明金额。 */
async function capTooLow() {
  await openDialog(CAPPED, "cap-again");
  await check(
    visible("本月剩余 $0.032 · 上限 $1 · 估算已用 $0.968", dialog()) &&
      canStart(),
    "dialog-shows-what-is-left",
  );
  fill(notesField(), NOTES);
  await click("开始", "cap-again-start", dialog());
  await wait(
    () =>
      /没有开始：这次请求最多可能花费 \$0\.\d+，每月上限只剩 \$0\.032。请在设置页核对用量或调高上限。/.test(
        clean(dialog().innerText),
      ),
    "cap-refused",
  );
  await check(
    notesField().value === NOTES && !running() && (await posts()) === 1,
    "cannot-start-without-enough-budget",
  );
  await pair("cap-refused");
  await goFix("settings", "cap-fix");
  await openUsage("cap-raise");
  await saveCap("5", "cap-raised");

  await jobScript(
    say(tool("rules_get"), lookup("300")),
    gated("cap-next", say(SUBMIT)),
  );
  await openBoard(CAPPED);
  await start(CAPPED, "cap-raised", { notes: NOTES });
  await received(3, "cap-raised-second-request");
  await check(
    (await jobOf(CAPPED)).status === "running",
    "task-runs-again-after-raising-the-cap",
  );
  await press(stopButton());
  await ended(CAPPED, "cap-stopped");
  await open("cap-next");
}

/** 中途厂商拒绝密钥，这一次不计费；厂商出错，不知道有没有计费，按预留金额留作待核实。 */
async function providerFails() {
  for (const [end, number, provider, status, cost] of [
    ["401", "301", "anthropic", "released", "0.0048"],
    ["500", "302", "openai", "unknown", null],
  ]) {
    const title = "类目节点：100:200:" + number;
    const tag = "provider-" + end;
    const before = await posts();
    await jobScript(say(tool("rules_get"), lookup(number)), { end });
    await openBoard(title);
    await start(title, tag, { notes: NOTES, provider });
    const text = await ended(title, tag);
    const job = await jobOf(title);
    const [last] = await everyRequest();
    await mark(tag + "-records", JSON.stringify({ job, last }));
    await check(
      text.endsWith("：失败：模型厂商返回错误。" + RELEASED) &&
        job.status === "failed" &&
        job.errorCode === "PROVIDER_ERROR" &&
        job.rounds === 1 &&
        job.costUsd === cost &&
        last.status === status &&
        (await posts()) === before + 2 &&
        Boolean(button("交给内置 Agent", tile(title))),
      tag + "-ends-the-run-and-says-why",
    );
    await cardShots(title, tag, pair);
  }
}

/** 有一次请求没有用量：运行中的卡片不写成 0，写「未知」和原因。 */
async function costUnknown() {
  const before = await posts();
  await jobScript(
    { ...say(tool("rules_get"), lookup("303")), end: "nousage" },
    gated("unknown", say(SUBMIT)),
  );
  await openBoard(UNKNOWN);
  await start(UNKNOWN, "unknown", { notes: NOTES });
  await received(before + 2, "unknown-second-request");
  await wait(
    () =>
      shows({
        轮数: "已完成 1 轮",
        费用: "未知（有请求没有单价或用量待核实）",
      }),
    "running-card-says-the-cost-is-unknown",
  );
  await cardShots(UNKNOWN, "cost-unknown", views);
  await press(stopButton());
  await ended(UNKNOWN, "unknown");
  await open("unknown");
}

/** 每个 POST 都记了账，没有计费和待核实的各写明原因。 */
async function usageSaysWhy() {
  await usageMatches("end");
  const shown = await recentCalls("end");
  await mark("recent-calls", shown.join("\n"));
  await check(
    shown.some((row) => row.includes("未计费：没有连上服务，或被服务商拒绝")) &&
      shown.some((row) => /待核实，暂按 \$0\.\d+ 计入/.test(row)) &&
      /\d 次请求待核实：没有收到完整用量，按预留金额计入，不会自动退回。/.test(
        clean(month().innerText),
      ),
    "usage-page-says-what-was-not-charged",
  );
  await pair("usage", () => month().scrollIntoView({ block: "start" }));
}

run(async () => {
  await large();
  await readIds();
  await each(
    setUp,
    capUsedUp,
    capTooLow,
    providerFails,
    costUnknown,
    usageSaysWhy,
  );
});
