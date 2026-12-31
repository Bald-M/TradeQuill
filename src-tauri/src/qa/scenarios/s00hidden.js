// 探测场景：窗口不可见时（锁屏、合盖）页面照常运行。
// WebKit 默认约 7 到 30 秒后挂起不可见的页面，脚本停住，场景一直等到超时；
// qa/tauri.json 用 backgroundThrottling 关掉它，去掉那一行这里会停在 hide。
// WebView2 没有这个选项，Windows 上只截一张图。

run(async () => {
  if (QA.os === "macos") {
    await mark("hide");
    await wait(() => document.hidden, "page-hidden");
    // 这期间不调用应用，调用会把页面唤醒。
    const start = Date.now();
    await pause(60000);
    await check(Date.now() - start < 90000, "hidden-page-keeps-running");
    await mark("show");
  }
  await snap("after-hidden");
});
