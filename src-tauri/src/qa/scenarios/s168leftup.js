// phases: 2
// prepare 1: s168up-old
// prepare 1: s168up-left
// 旧版本写到一半被强制结束，然后直接打开新版本。#168 验收时发现的缺陷，产品修复之前不会通过。
// 升级前要先备份，留下的 SQLite 日志文件让备份被拒绝，升级也就不再进行，重试和重启都一样。

const seed = (step) => mark("seed-s168up-" + step);
const refused = () => visible("无法打开本地工作区：");
const connecting = () => visible("正在连接本地工作区…");

/** 等连接有结果，返回工作区有没有打开。 */
async function opened(name) {
  await wait(() => refused() || !connecting(), name, 60000);
  const ok = !refused();
  await mark(
    `outcome-${name}-${ok ? "opened" : "refused"}`,
    document.querySelector("main").innerText,
  );
  await snap(name);
  return ok;
}

run(async () => {
  const ok = await opened(PHASE === 1 ? "first-launch" : "second-launch");
  if (PHASE === 1) return;
  if (!ok) {
    await click("重试", "retry");
    await pause(1500);
    await wait(() => refused() && !connecting(), "retry-refused");
    const { identical, version } = JSON.parse(await mark("compare-old"));
    await check(identical && version === 21, "refused-upgrade-changes-nothing");

    // 手工删掉日志文件，同一份库就能升级。
    await seed("unleave");
    await click("重试", "retry-without-the-journal");
    await wait(() => !refused() && !connecting(), "upgraded", 60000);
    await check(
      JSON.parse(await mark("compare-old")).version ===
        Number(await seed("schema")),
      "upgrade-without-the-journal",
    );
    await snap("upgraded-without-the-journal");
  }
  await check(ok, "upgrade-after-a-kill");
});
