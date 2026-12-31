// 真实运行时，数据可能在渲染提交之后、useEffect 执行之前读到。act 会紧接着执行 effect，
// 没有这一刻，所以下面两个函数都用在 act 之外触发的渲染上。

/** 下一次渲染提交后马上完成，这时它的 useEffect 还没执行。 */
export function rendered() {
  return new Promise<void>((resolve) => {
    const observer = new MutationObserver(() => {
      observer.disconnect();
      resolve();
    });
    observer.observe(document.body, {
      attributes: true,
      characterData: true,
      childList: true,
      subtree: true,
    });
  });
}

// 用例会换成假的定时器，先留下真的。
const nextTurn = globalThis.setTimeout;

/** 等渲染和 effect 都执行完。它们只占几轮事件循环，按轮数等，机器再慢也不会超时。 */
export async function settled() {
  for (let turn = 0; turn < 20; turn++)
    await new Promise<void>((resolve) => nextTurn(resolve, 0));
}
