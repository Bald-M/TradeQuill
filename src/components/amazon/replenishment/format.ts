import type { BatchPlan, Money } from "@/lib/first-batch";
import { displayMoney, percent } from "../shortlist/common";

/** 平台返回的十进制文本只加千分位、补足两位小数；更长的小数沿用简化表的「≈」写法。 */
export function decimal(text: string) {
  const [whole, fraction = ""] = text.split(".");
  if (fraction.length > 4)
    return displayMoney({ amount: text, currency: "" }).trim();
  return `${whole.replace(/\B(?=(\d{3})+$)/g, ",")}.${fraction.padEnd(2, "0")}`;
}

export function money({ amount, currency }: Money) {
  return `${decimal(amount)} ${currency}`;
}

export function units(value: number) {
  return `${value.toLocaleString("en-US")} 件`;
}

export function planName({ batches, split }: BatchPlan) {
  return batches.length === 1
    ? "一次全部发出"
    : `分 ${batches.length} 批（${split.map(percent).join(" / ")}）`;
}
