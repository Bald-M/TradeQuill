// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { shortTime } from "@/components/amazon/shortlist/common";
import * as ops from "@/lib/amazon-ops";
import type { Citation } from "@/lib/chat";
import { CitedText } from "./CitedText";

vi.mock("@/lib/amazon-ops", async (original) => ({
  ...(await original<typeof import("@/lib/amazon-ops")>()),
  getEvidence: vi.fn(),
  getCalculationSource: vi.fn(),
  listParams: vi.fn(),
}));

/** Marks `text` in `content`; offsets are UTF-16, as the platform sends them. */
function cite(
  content: string,
  text: string,
  extra: Partial<Citation> = {},
): Citation {
  const start = content.indexOf(text);
  return {
    start,
    end: start + text.length,
    text,
    state: "unverified",
    source: null,
    tool: null,
    at: null,
    ...extra,
  };
}
const fromCalculation = {
  state: "sourced",
  source: { kind: "calculation", id: "k1" },
  tool: "cost_estimate",
  at: "2026-12-30T08:00:00.000Z",
} as const;

beforeEach(() => {
  vi.mocked(ops.getCalculationSource).mockResolvedValue({
    id: "k1",
    kind: "cost.estimate",
    asOf: "2026-12-30",
    paramRefs: [],
    calculatedBy: "agent:builtin",
    calculatedAt: "2026-12-30T08:00:00.000Z",
  });
});
afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

it("marks sourced, entered and unverified numbers without moving any text", () => {
  const content = "📦 到岸 13.50 USD，你给的目标 20 USD，毛利约 31%。";
  const { container } = render(
    <CitedText
      content={content}
      citations={[
        cite(content, "31%"),
        cite(content, "13.50 USD", fromCalculation),
        cite(content, "20 USD", { state: "user" }),
      ]}
    />,
  );
  expect(
    screen.getByRole("button", { name: "13.50 USD：查看出处" }),
  ).toHaveTextContent("13.50 USD");
  expect(container).toHaveTextContent(
    "📦 到岸 13.50 USD，你给的目标 20 USD你输入的，毛利约 31%未核实。",
  );
  expect(
    screen.getByText("有 1 个数字没有平台出处，请勿直接采用。"),
  ).toBeVisible();
  expect(screen.getByText(/不代表整句话正确/)).toBeVisible();
});

it("adds nothing to a reply without checked numbers", () => {
  const { container } = render(
    <CitedText content={"第一行 12\n第二行"} citations={[]} />,
  );
  expect(container.textContent).toBe("第一行 12\n第二行");
  expect(screen.queryByRole("button")).not.toBeInTheDocument();
});

it("never links a number whose position does not match, but still counts it", () => {
  const content = "到岸 13.50 USD";
  render(
    <CitedText
      content={content}
      citations={[
        { ...cite(content, "13.50 USD", fromCalculation), start: 0, end: 9 },
        { ...cite(content, "13.50 USD"), start: 40, end: 49 },
      ]}
    />,
  );
  expect(screen.queryByRole("button")).not.toBeInTheDocument();
  expect(screen.getByText(/有 1 个数字没有平台出处/)).toBeVisible();
});

it("opens the source of a calculated number and returns focus when it closes", async () => {
  const user = userEvent.setup();
  render(
    <CitedText
      content="13.50 USD"
      citations={[cite("13.50 USD", "13.50 USD", fromCalculation)]}
    />,
  );
  const number = screen.getByRole("button", { name: "13.50 USD：查看出处" });
  await user.click(number);
  const dialog = await screen.findByRole("dialog", {
    name: "出处：13.50 USD（试算成本）",
  });
  expect(
    await within(dialog).findByText(/平台计算（cost.estimate，2026-12-30）/),
  ).toBeVisible();
  expect(ops.getCalculationSource).toHaveBeenCalledWith("k1");
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  expect(number).toHaveFocus();
});

it("says when a number was computed on the spot and is not stored", async () => {
  const user = userEvent.setup();
  render(
    <CitedText
      content="均价 13.91 USD"
      citations={[
        cite("均价 13.91 USD", "13.91 USD", {
          state: "sourced",
          source: { kind: "tool" },
          tool: "metrics_summary",
          at: "2026-12-30T08:00:00.000Z",
        }),
      ]}
    />,
  );
  const number = screen.getByRole("button", { name: "13.91 USD：查看出处" });
  await user.click(number);
  const dialog = await screen.findByRole("dialog", {
    name: "出处：13.91 USD（汇总指标）",
  });
  expect(dialog).toHaveTextContent(
    `平台工具当场计算：汇总指标，${shortTime("2026-12-30T08:00:00.000Z")}。没有单独存档，再次提问会重新计算。`,
  );
  // There is no record to read.
  expect(ops.getEvidence).not.toHaveBeenCalled();
  expect(ops.getCalculationSource).not.toHaveBeenCalled();
  expect(ops.listParams).not.toHaveBeenCalled();
  await user.keyboard("{Escape}");
  expect(number).toHaveFocus();
});

it("shows which parameter version a number came from, and says so when it is gone", async () => {
  const user = userEvent.setup();
  const parameter = {
    kind: "parameter",
    id: "p1",
    version: 2,
    table: "freight_quote",
    key: "sea-fast",
  } as const;
  const record = {
    ...parameter,
    effectiveFrom: "2026-12-01",
    effectiveTo: null,
    status: "active",
    document: null,
    enteredBy: "agent:codex",
    confirmedBy: "human:local",
    confirmedAt: "2026-12-02T08:00:00.000Z",
  } as const;
  vi.mocked(ops.listParams)
    .mockRejectedValueOnce({ code: "X", message: "读取失败，请重试。" })
    .mockResolvedValueOnce([{ ...record, version: 1 }, record])
    .mockResolvedValueOnce([{ ...record, version: 1 }]);
  const quoted = cite("8.5 CNY", "8.5 CNY", {
    state: "sourced",
    source: parameter,
    tool: "quote_get",
  });
  render(<CitedText content="8.5 CNY" citations={[quoted]} />);
  const open = () =>
    user.click(screen.getByRole("button", { name: "8.5 CNY：查看出处" }));

  await open();
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "读取出处失败：读取失败，请重试。",
  );
  await user.click(screen.getByRole("button", { name: "重试" }));
  expect(await screen.findByText("第 2 版")).toBeVisible();
  const dialog = screen.getByRole("dialog", {
    name: "出处：8.5 CNY（读取货代报价）",
  });
  expect(dialog).toHaveTextContent("freight_quote/sea-fast");
  expect(dialog).toHaveTextContent("2026-12-01 起");
  expect(dialog).toHaveTextContent("Agent codex");
  expect(dialog).toHaveTextContent("本机 · 2026-12-02");

  await user.keyboard("{Escape}");
  await open();
  expect(
    await screen.findByText(/找不到这个参数版本（freight_quote\/sea-fast/),
  ).toBeVisible();
});

/** The definition that follows `term` in the open dialog. */
const detail = (term: string) =>
  within(screen.getByRole("dialog")).getByText(term).nextElementSibling;
const landed = (season: string) =>
  `B0TEST0001 · ${season} · 到岸成本 · 渠道 air`;

it("lists the platform's own value and where it stands before the source", async () => {
  const user = userEvent.setup();
  const content = "旺季到岸成本约 1.4 美元";
  render(
    <CitedText
      content={content}
      citations={[
        cite(content, "1.4 美元", {
          ...fromCalculation,
          value: "1.3571428571428571428571428571",
          unit: "USD",
          place: landed("淡季"),
          others: [
            {
              value: "1.4428571428571428571428571429",
              unit: "USD",
              place: landed("旺季"),
            },
            {
              value: "1.3571428571428571428571428571",
              unit: "USD",
              place: landed("平季"),
            },
          ],
        }),
      ]}
    />,
  );
  await user.click(screen.getByRole("button", { name: "1.4 美元：查看出处" }));
  const source = await screen.findByText(/平台计算（cost.estimate/);
  expect(detail("平台原值")).toHaveTextContent(
    /^1\.3571428571428571428571428571 USD$/,
  );
  expect(detail("位置")).toHaveTextContent(landed("淡季"));
  const others = within(detail("其他一致的位置") as HTMLElement);
  // A place where the platform has another number says which.
  expect(others.getAllByRole("listitem").map((li) => li.textContent)).toEqual([
    `${landed("旺季")}：1.4428571428571428571428571429 USD`,
    landed("平季"),
  ]);
  expect(
    screen.getByText("平台原值").compareDocumentPosition(source) &
      Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
});

it.each([
  ["evidence", { kind: "evidence", id: "e1" }],
  [
    "parameter",
    { kind: "parameter", id: "p1", version: 2, table: "t", key: "k" },
  ],
  ["tool", { kind: "tool" }],
  ["percent", { kind: "tool" }],
  ["bracket", { kind: "tool" }],
] as const)(
  "shows the original value for a number from a stored %s or the tool itself",
  async (kind, source) => {
    const written =
      kind === "percent"
        ? "40.1 percent"
        : kind === "bracket"
          ? "40.1（％）"
          : "40.1%";
    vi.mocked(ops.getEvidence).mockReturnValue(new Promise(() => {}));
    vi.mocked(ops.listParams).mockReturnValue(new Promise(() => {}));
    const user = userEvent.setup();
    render(
      <CitedText
        content={`毛利率 ${written}`}
        citations={[
          cite(`毛利率 ${written}`, written, {
            ...fromCalculation,
            source,
            value: "0.4014816095929897382681886314",
            unit: null,
            place: "淡季 · 毛利率",
            others: [],
          }),
        ]}
      />,
    );
    await user.click(
      screen.getByRole("button", { name: `${written}：查看出处` }),
    );
    expect(detail("平台原值")).toHaveTextContent(
      "0.4014816095929897382681886314（比率）",
    );
    expect(detail("位置")).toHaveTextContent("淡季 · 毛利率");
    expect(screen.queryByText("其他一致的位置")).not.toBeInTheDocument();
  },
);

it("says when more places match than it lists", async () => {
  const user = userEvent.setup();
  const place = (n: number) => `B0TEST000${n} · 售价`;
  const spot = (n: number) => ({ value: "15", unit: "USD", place: place(n) });
  render(
    <CitedText
      content="$15"
      citations={[
        cite("$15", "$15", {
          ...fromCalculation,
          ...spot(0),
          others: [1, 2, 3, 4, 5, 6, 7, 8, 9].map(spot),
        }),
      ]}
    />,
  );
  await user.click(screen.getByRole("button", { name: "$15：查看出处" }));
  const others = detail("其他一致的位置");
  expect(others).toHaveTextContent(place(8));
  expect(others).not.toHaveTextContent(place(9));
  expect(others).toHaveTextContent("另有更多位置未列出");
});

it("opens numbers of older replies, which kept no value or no place", async () => {
  const user = userEvent.setup();
  const content = "到岸 13.50 USD，头程 1.80 CNY";
  render(
    <CitedText
      content={content}
      citations={[
        cite(content, "13.50 USD", fromCalculation),
        cite(content, "1.80 CNY", {
          ...fromCalculation,
          value: "1.8",
          unit: "CNY",
        }),
      ]}
    />,
  );
  await user.click(screen.getByRole("button", { name: "13.50 USD：查看出处" }));
  expect(await screen.findByText(/平台计算（cost.estimate/)).toBeVisible();
  expect(screen.queryByText("平台原值")).not.toBeInTheDocument();
  expect(screen.queryByText("位置")).not.toBeInTheDocument();
  await user.keyboard("{Escape}");

  await user.click(screen.getByRole("button", { name: "1.80 CNY：查看出处" }));
  expect(detail("平台原值")).toHaveTextContent("1.8 CNY");
  expect(screen.queryByText("位置")).not.toBeInTheDocument();
});
