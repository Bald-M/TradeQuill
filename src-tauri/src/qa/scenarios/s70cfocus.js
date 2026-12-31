// 后台任务换阶段时，键盘焦点应当一直留在「停止」上（#70 第三个 PR，清单第 5 条）。
// 看板分别有 5、35 和 95 个任务，各跑一个任务，每次换阶段前都先把焦点放在「停止」上。
// phases: 1
// prepare 1: s70c-base
// uses: agent.js
const STAGES = {
  pricing: "待补价",
  shortlisted: "简化表完成",
  reporting: "报告生成中",
};
const seen = [];

async function watch(number, cards) {
  const title = "类目节点：100:200:" + number;
  const at = (stage, ...calls) =>
    gated(`${stage}-${number}`, say(...calls, to(stage)));
  await jobScript(
    say(tool("rules_get"), lookup(number)),
    say(SUBMIT),
    at("pricing", ...RULES.map(evaluate)),
    at("shortlisted", price()),
    at("reporting", estimate()),
    at("reviewing", ...SECTIONS.map(section)),
  );
  // 任务是直接写进数据库的，离开再回来才会重读。
  await nav("overview");
  await openBoard(title);
  await start(title, "focus-" + number, { notes: NOTES });
  for (const [stage, label] of Object.entries(STAGES)) {
    stopButton().focus();
    await open(`${stage}-${number}`);
    await wait(() => columnOf(title) === label, `${stage}-${number}`);
    await pause(1000);
    const kept = focused(stopButton());
    const name = `${kept ? "kept" : "lost"}-${cards}-cards-${stage}`;
    seen.push(name);
    await mark("focus-" + name);
    if (!kept) await snap("focus-" + name, false);
  }
  await open("reviewing-" + number);
  await ended(title, "focus-" + number);
}

run(async () => {
  await large();
  await readIds();
  await enableAi();
  await openUsage("setup");
  await savePrices();
  await saveCap("20", "setup-cap");
  await watch("300", 5);
  await mark("seed-s70c-crowd-30");
  await watch("301", 35);
  await mark("seed-s70c-crowd-60");
  await watch("302", 95);
  await watch("303", 95);
  await snap("board", false);
  await mark("focus-results", seen.join("\n"));
  await check(
    seen.length === 12 && seen.every((name) => name.startsWith("kept")),
    "focus-stays-on-stop-when-the-stage-changes",
  );
});
