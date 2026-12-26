import { chromium } from "playwright-core";
import assert from "node:assert/strict";

const mode = process.argv[2];
const delay = ms => new Promise(r => setTimeout(r, ms));
const endpoint = "http://127.0.0.1:39186";
let browser;
try {
  for (let attempt = 0; attempt < 40; attempt++) {
    try { browser = await chromium.connectOverCDP(endpoint, { timeout: 3000 }); break; }
    catch (error) { if (attempt === 39) console.log(error.message.slice(0,180)); await delay(500); }
  }
  assert(browser, "No isolated WebView2 session");
  let page;
  for (let attempt = 0; attempt < 30; attempt++) {
    page = browser.contexts().flatMap(context => context.pages()).find(tab =>
      /^https?:\/\/tauri\.localhost\//.test(tab.url()));
    if (page) break;
    await delay(500);
  }
  assert(page, "Packaged TradeQuill document missing");
  page.setDefaultTimeout(15000);
  const button = name => page.getByRole('button', {name, exact:true});
  const has = async (text) => (await page.locator("body").innerText()).includes(text);
  if (mode === 'home' || mode === 'legacy') {
    const skip = button('跳过');
    await page.locator("aside").getByText("业务管理", {exact:true}).waitFor({state:"visible"});
    if (await skip.isVisible()) await skip.click();
    if (await button('跳过').isVisible()) await button('跳过').click();
    await button("业务管理").first().waitFor({state:"visible"});
    await page.getByText("工作台", {exact:true}).first().waitFor();
    assert(await has('工作台') && await has('本地模式') && await has('客户管理'));
    assert(!(await has('需要桌面环境')));
    console.log("Home, workspace and native WebView2 visible", await page.title());
  } else {
    if (await button('跳过').isVisible()) await button('跳过').click();
    const nav = page.locator("aside").getByRole("button",{name:"业务管理",exact:true});
    await nav.click();
    await button("跟进日历").waitFor();
    await page.getByText("今日待办", {exact:true}).first().waitFor();
    const status = page.locator("main [role=status]");
    const readStatus = async () => (await status.allInnerTexts()).join(" / ");
    if (mode === "retry" || mode === "recovered") {
      await page.evaluate(() => window.dispatchEvent(new Event("focus")));
      await delay(1300);
    }
    console.log("Follow-ups", mode, (await readStatus()).slice(0,250));
    if (mode !== 'preflight') {
      assert(await has("QA186-TODAY"), "Missing task in app");
      const expected = {disabled:"系统通知已关闭", failed:"记录失败", retry:"已补记", recovered:"已提交今日提醒", submitted:"已提交今日提醒", transient:"系统提醒发送失败"}[mode];
      if (expected) await page.getByText(expected, {exact:false}).first().waitFor();
      if (mode === "restart") assert(!(await has("已提交今日提醒")));
    }
  }
  await page.screenshot({path:'evidence/'+mode+'.png'});
  console.log("Verified desktop", mode);
} finally { if (browser) await browser.close(); }
