// 后台任务换阶段时，键盘焦点应当一直留在「停止」上（#70 第三个 PR，清单第 5 条）。
// 每次换阶段前都先把焦点放在「停止」上，卡片换列 1 秒后再看。
// 前三个任务照常运行，看板分别有 5、35 和 95 个任务。
// 最后一个任务让看板数据正好在渲染之后、effect 执行之前读到。照常运行时偶尔会这样，
// 这里让每次换阶段都这样。
// phases: 1
// prepare 1: s70c-base
// uses: agent.js
const STAGES = {
  pricing: "待补价",
  shortlisted: "简化表完成",
  reporting: "报告生成中",
};
const seen = [];

async function watch(number, kind) {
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
    const name = `${kept ? "kept" : "lost"}-${kind}-${stage}`;
    seen.push(name);
    await mark("focus-" + name, "焦点在 " + document.activeElement.tagName);
    if (!kept) await snap("focus-" + name, false);
  }
  await open("reviewing-" + number);
  await ended(title, "focus-" + number);
}

/** 看到换阶段时先读好看板。看板随后来读，就在它下一次渲染完成的那一刻给出。 */
function answerRightAfterRendering() {
  const send = window.fetch;
  const type = { headers: { "Content-Type": "application/json" } };
  const rendered = () =>
    new Promise((resolve) => {
      const observer = new MutationObserver(() => {
        observer.disconnect();
        resolve();
      });
      const all = { attributes: true, childList: true, characterData: true };
      observer.observe(document.body, { ...all, subtree: true });
    });
  let stage;
  let board;
  window.fetch = async (url, options) => {
    const command = String(url).split("/").pop();
    if (command === "list_ops_board" && board) {
      const cards = board;
      board = undefined;
      await rendered();
      const headers = new Headers({ ...type.headers, "Tauri-Response": "ok" });
      return { headers, json: async () => cards };
    }
    const response = await send(url, options);
    if (command !== "list_agent_jobs") return response;
    const { running } = await response.clone().json();
    if (stage && running && running.stage !== stage)
      board = await invoke("list_ops_board");
    stage = running?.stage;
    return response;
  };
}

run(async () => {
  await large();
  await readIds();
  await enableAi();
  await openUsage("setup");
  await savePrices();
  await saveCap("20", "setup-cap");
  await watch("300", "5-cards");
  await mark("seed-s70c-crowd-30");
  await watch("301", "35-cards");
  await mark("seed-s70c-crowd-60");
  await watch("302", "95-cards");
  await snap("board", false);
  answerRightAfterRendering();
  await watch("303", "right-after-rendering");
  await mark("focus-results", seen.join("\n"));
  await check(
    seen.length === 12 && seen.every((name) => name.startsWith("kept")),
    "focus-stays-on-stop-when-the-stage-changes",
  );
});
