/** 焦点所在的元素。展开的选项挂在页面末尾，按打开它的选择框算。 */
export function focused() {
  const active = document.activeElement;
  const list = active?.closest("[role=listbox]");
  return list ? document.querySelector(`[aria-controls="${list.id}"]`) : active;
}

/** 用户正在 area 以外填写：焦点在输入框、选择框或展开的选项里。这时不抢焦点，也不滚动页面。 */
export function fillingOutside(area?: Element | null) {
  const field = focused()?.closest("input, textarea, [role=combobox]");
  return field != null && !area?.contains(field);
}
