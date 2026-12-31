// phases: 3
// prepare 1: s170up-old
// prepare 3: s170up-newer
// 商品档案（#170）的升级。旧库是 v0.2.0 的 schema 21，各业务都有合成数据。
// 第一阶段：升级中途失败时还原，重试后先备份再升级，再从空档案建档。第二阶段：重启不再升级，
// 升级前备份可以恢复。第三阶段：更高版本的库被拒绝打开。

/** 旧库的结构版本，v0.2.0 发布时的。 */
const OLD = 21;
/** 当前应用的结构版本，由应用给出：#168 先合并时会再高一级。 */
let CURRENT;
const REFUSED = "无法打开本地工作区：";
const FAILED =
  "业务数据升级失败。请保留原数据库和备份，若重试仍失败，请联系维护者。";
const NEWER = "数据由更新版本的 TradeQuill 创建，请升级应用后再打开。";
const ADDED = [
  "ops_factories",
  "ops_factory_codes",
  "ops_store_skus",
  "ops_stores",
  "ops_styles",
  "ops_variants",
];
const STYLE = "SAMPLE-UP";
const VARIANT = "SAMPLE-UP-ONE";

const compare = async (name) => JSON.parse(await mark("compare-" + name));
/** 安全备份目录里的备份，文件名带时间，按先后排序。 */
const backups = async () => JSON.parse(await mark("seed-s170up-backups"));
const upgradeBackups = async () =>
  (await backups()).filter(({ name }) => name.startsWith("升级前-"));
const archive = () => region("商品档案");
/**
 * 旧库的每一行、每一列都还在，商品档案的六张表已建好。dropped 是备份按设计不收的表。
 * 与旧库结构不同的表记在 notes.txt，其他升级重建的表也会列在里面。
 */
async function keepsOldRows(tag, dropped = []) {
  const { version, lost, added } = await compare("old");
  await mark("compared-" + tag, JSON.stringify({ version, lost, added }));
  const missing = JSON.parse(await mark("seed-s170up-missing"));
  await check(
    version === CURRENT &&
      missing.join() === dropped.join() &&
      ADDED.every((table) => added.includes(table)),
    tag,
  );
}

async function enter(title, values) {
  const form = await wait(() => region(title), "form-open");
  for (const [label, value] of Object.entries(values)) {
    const control = await wait(() => field(label, form), "form-field");
    if (control.tagName === "BUTTON") await selectOption(control, value);
    else fill(control, value);
  }
  return form;
}
async function submit(name, notice, tag, form) {
  await click(name, tag, form);
  await wait(() => visible(notice, archive()), tag + "-done");
}

async function failedUpgrade() {
  await wait(() => visible(REFUSED + FAILED), "upgrade-failed");
  const untouched = async () => {
    const { identical, version } = await compare("blocked");
    return identical && version === OLD && !(await backups()).length;
  };
  await check(await untouched(), "failed-upgrade-rolls-back");
  await shots("upgrade-failed");
  await nav("ops-products");
  await check(
    !archive() && visible(REFUSED + FAILED),
    "failed-upgrade-blocks-archive",
  );
  await click("重试", "upgrade-retry-fails");
  await wait(() => visible(REFUSED + FAILED), "upgrade-fails-again");
  await check(await untouched(), "failed-retry-rolls-back");
}

async function upgrade() {
  await mark("seed-s170up-unblock");
  await click("重试", "upgrade-retry");
  await wait(() => visible("还没有款式"), "upgraded");
  await keepsOldRows("upgrade-keeps-every-old-row");
  const status = await invoke("workspace_status");
  await check(status.schemaVersion === CURRENT, "app-reports-new-version");
  await snap("upgraded");
  const found = await backups();
  const [{ name, schemaVersion, content }] = found;
  await check(
    found.length === 1 && /^升级前-\d{8}-\d{6}\.tqbackup$/.test(name),
    "one-backup-before-upgrade",
  );
  // 待确认的导入预览按设计不进备份，其余内容与旧库逐列相同，也没有新表。
  await check(
    schemaVersion === OLD &&
      content.version === OLD &&
      content.lost.join() === "knowledge_import_previews" &&
      !content.added.length,
    "backup-holds-the-old-library",
  );
}

/** 旧数据在各自的页面里仍能看到。 */
async function oldDataShown(name) {
  await nav("customers");
  await wait(() => visible("Legacy Buyer"), "old-customer");
  await nav("business");
  await click("产品、报价与订单", "old-commerce");
  await click("产品档案", "old-products");
  await wait(() => visible("SYN-71 · Widget"), "old-product");
  await snap("old-product-" + name);
  await click("供应商", "old-suppliers");
  await wait(
    () => find("main button").some((el) => el.textContent.includes("Factory")),
    "old-supplier",
  );
  await click("订单与成本", "old-orders");
  await wait(() => visible("SO-000083"), "old-order");
  await nav("ops-board");
  await wait(() => visible("文件夹", region("任务看板")), "old-task");
  await check(true, "old-data-shown-" + name);
}

/** 升级后的库可以建档和关联。档案还是空的，没有名单和候选时，各处要写明原因和下一步。 */
async function newArchive() {
  const section = (name) => click(name, "section-open", region("商品档案分区"));
  const variant = () => region("子款 " + VARIANT);
  await nav("ops-products");
  await section("店铺与厂家");
  await wait(() => visible("还没有店铺。"), "no-owners");
  await check(visible("还没有厂家。"), "empty-owner-lists");
  await shots("no-owners");
  await section("编码查询");
  const add = (name) => `还没有${name}，请先在「店铺与厂家」中添加。`;
  await wait(() => visible(add("店铺")), "no-store-to-ask");
  await shots("lookup-no-store");
  await enter("编码查询", { 编码类型: "厂家款号" });
  await wait(() => visible(add("厂家")), "no-factory-to-ask");
  await check(!visible(add("店铺")), "lookup-says-which-list-is-empty");
  await snap("lookup-no-factory");

  await section("商品");
  await click("新建款式", "style-open");
  let form = await enter("新建款式", {
    款式编号: STYLE,
    款式名称: "升级后新建",
  });
  await submit("保存款式", "已新建款式。", "style-save", form);
  await click("新建子款", "variant-open");
  form = await enter("新建子款", { 子款编号: VARIANT });
  await submit("保存子款", "已新建子款。", "variant-save", form);
  await click(`为 ${VARIANT} 关联厂家款号`, "factory-open");
  await wait(() => visible("还没有厂家，请先添加。"), "no-factory");
  await check(
    Boolean(button("去添加厂家")) && !region("关联厂家款号"),
    "binding-needs-a-factory",
  );
  await snap("bind-no-factory");
  await click("返回款式", "factory-back");
  await wait(variant, "factory-left");
  await click(`为 ${VARIANT} 关联店铺 SKU`, "store-open");
  await wait(() => visible("还没有店铺，请先添加。"), "no-store");
  await check(
    Boolean(button("去添加店铺")) && !region("关联店铺 SKU"),
    "binding-needs-a-store",
  );
  await shots("bind-no-store");
  await click("去添加店铺", "store-add");
  form = await enter("添加店铺", { 店铺名称: "示例一店" });
  await submit("添加店铺", "已添加店铺。", "owner-save", form);

  await section("编码查询");
  form = await enter("编码查询", { 店铺: "示例一店", SKU: "SAMPLE-UP-1" });
  await click("查询", "ask", form);
  await wait(() => visible("查询结果"), "asked");
  await check(
    visible(
      "没有映射，也没有可参考的子款。请在「商品」中打开对应子款后关联。",
    ) && !button("选择此子款 " + VARIANT),
    "lookup-without-candidates",
  );
  await shots("no-candidates", () =>
    find("h2", form)[0].scrollIntoView({ block: "center" }),
  );
  await section("商品");
  await click(STYLE, "style-again");
  await wait(variant, "variant-again");
  await click(`为 ${VARIANT} 关联店铺 SKU`, "bind-open");
  form = await enter("关联店铺 SKU", {
    店铺: "示例一店",
    SKU: "SAMPLE-UP-1",
    来源: "合成样例",
  });
  await submit("保存关联", "已保存关联。", "bind-save", form);
  await check(
    visible("示例一店 · SAMPLE-UP-1", variant()) &&
      (await mark("count-ops_store_skus")) === "1",
    "archive-works-after-upgrade",
  );
  await snap("archive-after-upgrade");
}

async function restart() {
  await nav("ops-products");
  await click(STYLE, "style-kept");
  await wait(() => region("子款 " + VARIANT), "variant-kept");
  const { version, lost, added } = await compare("upgraded");
  await check(
    version === CURRENT &&
      !lost.length &&
      !added.length &&
      visible("示例一店 · SAMPLE-UP-1"),
    "restart-keeps-everything",
  );
  await check((await upgradeBackups()).length === 1, "restart-makes-no-backup");
  await oldDataShown("after-restart");
}

/** 选文件由驱动代替，选中的是升级前备份的副本。其余都走产品代码。 */
async function restoreUpgradeBackup() {
  await mark("seed-s170up-choose");
  const send = window.fetch;
  window.fetch = async (url, options) => {
    if (!String(url).endsWith("/prepare_restore")) return send(url, options);
    const headers = {
      "Content-Type": "application/json",
      "Tauri-Response": "ok",
    };
    return new Response(await mark("restore"), { headers });
  };
  await nav("data");
  await click("从备份恢复", "restore-open");
  await wait(
    () => dialog()?.innerText.includes("将升级到 schema " + CURRENT),
    "restore-confirm",
  );
  await check(visible("schema " + OLD, dialog()), "restore-shows-old-version");
  await snap("restore-confirm");
  await click("替换为此备份", "restore-apply", dialog());
  await wait(
    () => visible("备份恢复成功") && visible("工作空间已重新连接"),
    "restored",
  );
  await keepsOldRows("upgrade-backup-restores-old-data", [
    "knowledge_import_previews",
  ]);
  await nav("ops-products");
  await wait(() => visible("还没有款式"), "restored-archive-empty");
  await oldDataShown("after-restore");
}

async function newerLibrary() {
  const refused = () => visible(REFUSED + NEWER);
  const kept = (await backups()).length;
  await wait(refused, "newer-refused");
  await shots("newer-refused");
  await click("重试", "newer-retry");
  await wait(refused, "newer-refused-again");
  for (const id of ["ops-products", "customers", "business"]) {
    await nav(id);
    await check(refused() && !archive(), "newer-blocks-" + id);
  }
  const { identical, version } = await compare("newer");
  await check(identical && version === CURRENT + 1, "newer-library-unchanged");
  await check((await backups()).length === kept, "newer-makes-no-backup");
}

run(async () => {
  CURRENT = Number(await mark("seed-s170up-schema"));
  await mark(`schema-${OLD}-to-${CURRENT}`);
  if (PHASE === 1) {
    await failedUpgrade();
    await upgrade();
    await oldDataShown("after-upgrade");
    inspect = measureText;
    await newArchive();
    await textContrast("ops-products");
    await mark("keep-upgraded");
  } else if (PHASE === 2) {
    await restart();
    await restoreUpgradeBackup();
  } else {
    await newerLibrary();
  }
});
