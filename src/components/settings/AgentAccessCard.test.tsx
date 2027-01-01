// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import "@/test/select";
import * as agents from "@/lib/agents";
import { AgentAccessCard } from "./AgentAccessCard";

vi.mock("@tauri-apps/plugin-clipboard-manager", () => ({ writeText: vi.fn() }));
vi.mock("@/lib/agents", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/agents")>()),
  getAgentOverview: vi.fn(),
  startAgentService: vi.fn(),
  stopAgentService: vi.fn(),
  setAgentPort: vi.fn(),
  createAgent: vi.fn(),
  setAgentStatus: vi.fn(),
  resetAgentToken: vi.fn(),
  testAgentConnection: vi.fn(),
  getSourceStatus: vi.fn(),
  getSourceUsage: vi.fn(),
  saveSourcePolicy: vi.fn(),
  setSourceCredential: vi.fn(),
  clearSourceCredential: vi.fn(),
  testSourceConnection: vi.fn(),
}));

const claude: agents.AgentRecord = {
  id: "a1",
  name: "Claude Code · Mac",
  client: "claude-code",
  platform: "macos",
  permission: "read-submit",
  status: "active",
  lastCallAt: null,
  createdAt: "2026-12-01T00:00:00Z",
};
const empty: agents.AgentOverview = {
  service: { kind: "running", port: 47823 },
  port: 47823,
  platform: "macos",
  agents: [],
  audit: [],
};
const withAgent: agents.AgentOverview = { ...empty, agents: [claude] };
const builtin: agents.AgentRecord = {
  ...claude,
  id: "builtin-1",
  name: "内置 Agent",
  client: "builtin",
};
const source: agents.SourceStatus = {
  credentialStored: false,
  credentialError: null,
  endpoint: "https://mcp.sellersprite.com/v2/mcp",
};

const usage: agents.SourceUsage = {
  policy: { enabled: false, dailyLimit: 0, monthlyLimit: 0, revision: 1 },
  month: "2026-12",
  today: 0,
  todayPending: 0,
  used: 0,
  pending: 0,
  inferred: 0,
  balance: null,
  agents: [],
};

const storedSource = { ...source, credentialStored: true };

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(agents.getAgentOverview).mockResolvedValue(empty);
  vi.mocked(agents.getSourceStatus).mockResolvedValue(source);
  vi.mocked(agents.getSourceUsage).mockResolvedValue(usage);
  vi.mocked(writeText).mockResolvedValue(undefined);
});
afterEach(cleanup);

it("shows_running_service_and_empty_agent_list", async () => {
  render(<AgentAccessCard />);
  expect(await screen.findByText("运行中")).toBeVisible();
  expect(
    screen.getByText("http://127.0.0.1:47823/mcp · 只监听本机"),
  ).toBeVisible();
  expect(screen.getByText("还没有登记的外部 Agent")).toBeVisible();
  expect(screen.getByText("还没有调用记录")).toBeVisible();
  await userEvent.click(screen.getByRole("button", { name: "复制地址" }));
  expect(writeText).toHaveBeenCalledWith("http://127.0.0.1:47823/mcp");
  vi.mocked(agents.stopAgentService).mockResolvedValue({ kind: "stopped" });
  await userEvent.click(screen.getByRole("button", { name: "停止服务" }));
  expect(await screen.findByText("已停止")).toBeVisible();
  expect(screen.getByRole("button", { name: "启动服务" })).toBeEnabled();
});

it("failed_service_shows_reason_and_port_entry", async () => {
  vi.mocked(agents.getAgentOverview).mockResolvedValue({
    ...empty,
    service: { kind: "failed", port: 47823, reason: "端口 47823 已被占用。" },
  });
  render(<AgentAccessCard />);
  expect(await screen.findByText("启动失败")).toBeVisible();
  expect(screen.getByText(/端口 47823 已被占用。/)).toBeVisible();
  expect(screen.getByText(/请点击「启动服务」/)).toBeVisible();
  const port = screen.getByLabelText("端口");
  expect(port).toHaveValue(47823);
  await userEvent.clear(port);
  await userEvent.type(port, "47824");
  vi.mocked(agents.setAgentPort).mockResolvedValue({
    kind: "failed",
    port: 47823,
    reason: "端口 47823 已被占用。",
  });
  await userEvent.click(screen.getByRole("button", { name: "保存端口" }));
  expect(agents.setAgentPort).toHaveBeenCalledWith(47824);
});

it("restores keyboard focus after inspecting the two permission levels", async () => {
  const user = userEvent.setup();
  render(<AgentAccessCard />);
  const trigger = await screen.findByRole("button", { name: "新建 Agent" });
  trigger.focus();
  await user.keyboard("{Enter}");
  const dialog = await screen.findByRole("dialog", { name: "新建 Agent" });
  await user.click(within(dialog).getByRole("radio", { name: /只读 \+ 提交/ }));
  await user.keyboard("{Escape}");
  await waitFor(() => expect(trigger).toHaveFocus());
  expect(agents.createAgent).not.toHaveBeenCalled();
  expect(await screen.findByText(/缓存命中不扣次/)).toBeVisible();
});

it("create_shows_token_once", async () => {
  const token = "tq_SECRETsecretSECRETsecret0123456789";
  render(<AgentAccessCard />);
  await userEvent.click(
    await screen.findByRole("button", { name: "新建 Agent" }),
  );
  const dialog = await screen.findByRole("dialog", { name: "新建 Agent" });
  expect(
    within(dialog).getByRole("radio", { name: /领取任务会锁定 15 分钟/ }),
  ).toBeChecked();
  expect(within(dialog).getByText(/推进至待评审/)).toBeVisible();
  expect(within(dialog).queryByText(/随 #64 上线/)).toBeNull();
  expect(within(dialog).getByLabelText("名称")).toHaveValue(
    "Claude Code · Mac",
  );
  await userEvent.click(
    within(dialog).getByRole("radio", { name: /只读 \+ 提交/ }),
  );
  vi.mocked(agents.createAgent).mockResolvedValue({ agent: claude, token });
  vi.mocked(agents.getAgentOverview).mockResolvedValue(withAgent);
  await userEvent.click(within(dialog).getByRole("button", { name: "创建" }));
  expect(agents.createAgent).toHaveBeenCalledWith({
    name: "Claude Code · Mac",
    client: "claude-code",
    permission: "read-submit",
  });
  const shown = await screen.findByRole("dialog", { name: /令牌/ });
  expect(within(shown).getByText(token)).toBeVisible();
  expect(within(shown).getByText(/关闭后无法再次查看/)).toBeVisible();
  await userEvent.click(
    within(shown).getByRole("button", { name: "复制令牌" }),
  );
  expect(writeText).toHaveBeenCalledWith(token);
  await userEvent.click(
    within(shown).getByRole("button", { name: "我已保存，关闭" }),
  );
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(document.body).not.toHaveTextContent(token);
  expect(document.body.innerHTML).not.toContain(token);
});

it("switching_client_tab_changes_snippet", async () => {
  vi.mocked(agents.getAgentOverview).mockResolvedValue(withAgent);
  render(<AgentAccessCard />);
  expect(
    await screen.findByText(/claude mcp add --transport http --scope user/),
  ).toBeVisible();
  expect(screen.getByRole("tab", { name: "Claude Code" })).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await userEvent.click(screen.getByRole("tab", { name: "Codex" }));
  expect(
    await screen.findByText(/codex mcp add tradequill --url/),
  ).toBeVisible();
  expect(screen.queryByText(/claude mcp add/)).toBeNull();
  await userEvent.click(screen.getByRole("tab", { name: "DeepSeek Harness" }));
  expect(await screen.findByText(/serverName: tradequill/)).toBeVisible();
  expect(document.body).not.toHaveTextContent(/tq_[A-Za-z0-9_-]{10,}/);
});

it("test_connection_shows_result_and_error", async () => {
  vi.mocked(agents.getAgentOverview).mockResolvedValue(withAgent);
  vi.mocked(agents.testAgentConnection)
    .mockResolvedValueOnce({
      name: "Claude Code · Mac",
      permission: "read-submit",
      elapsedMs: 18,
    })
    .mockRejectedValueOnce("令牌不匹配。");
  render(<AgentAccessCard />);
  await userEvent.click(
    await screen.findByRole("button", { name: "测试连接" }),
  );
  expect(agents.testAgentConnection).toHaveBeenCalledWith("a1");
  expect(
    await screen.findByText(
      /whoami 返回「Claude Code · Mac，只读 \+ 提交」18 ms/,
    ),
  ).toBeVisible();
  await userEvent.click(screen.getByRole("button", { name: "测试连接" }));
  expect(await screen.findByText(/令牌不匹配。/)).toBeVisible();
  expect(screen.queryByText(/whoami 返回/)).toBeNull();
});

it("source_section_never_echoes_credential", async () => {
  const secret = "sellersprite-private-secret";
  render(<AgentAccessCard />);
  expect(await screen.findByText("未保存授权")).toBeVisible();
  const input = screen.getByLabelText("卖家精灵授权");
  expect(input).toHaveAttribute("type", "password");
  await userEvent.type(input, secret);
  vi.mocked(agents.setSourceCredential).mockResolvedValue(undefined);
  vi.mocked(agents.getSourceStatus).mockResolvedValue(storedSource);
  await userEvent.click(screen.getByRole("button", { name: "保存授权" }));
  expect(agents.setSourceCredential).toHaveBeenCalledWith(secret);
  expect(await screen.findByText("已保存授权")).toBeVisible();
  expect(screen.getByLabelText("卖家精灵授权")).toHaveValue("");
  expect(document.body).not.toHaveTextContent(secret);
});

it("keeps the failed source save visible and lets the user retry", async () => {
  vi.mocked(agents.setSourceCredential)
    .mockRejectedValueOnce("无法写入系统钥匙串，凭据未保存。")
    .mockResolvedValueOnce();
  render(<AgentAccessCard />);
  const input = await screen.findByLabelText("卖家精灵授权");
  const save = screen.getByRole("button", { name: "保存授权" });
  await userEvent.type(input, "example-value");
  await userEvent.click(save);
  expect(await screen.findByRole("alert")).toHaveTextContent("凭据未保存");
  expect(input).toHaveValue("example-value");
  expect(save).toBeEnabled();
  expect(
    screen.getByRole("button", { name: "测试卖家精灵连接" }),
  ).toBeDisabled();

  vi.mocked(agents.getSourceStatus).mockResolvedValue(storedSource);
  await userEvent.click(save);
  expect(await screen.findByText("已保存授权")).toBeVisible();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByLabelText("卖家精灵授权")).toHaveValue("");
  vi.mocked(agents.testSourceConnection).mockResolvedValueOnce({
    toolCount: 2,
    sample: ["first", "second"],
    elapsedMs: 34,
  });
  await userEvent.click(
    screen.getByRole("button", { name: "测试卖家精灵连接" }),
  );
  expect(await screen.findByText(/连接成功 · 2 个工具 · 34 ms/)).toBeVisible();
});

it("retries only the status read if refreshing after a clear fails", async () => {
  let failRead!: (reason: string) => void;
  vi.mocked(agents.getSourceStatus)
    .mockResolvedValueOnce(storedSource)
    .mockReturnValueOnce(
      new Promise((_, reject) => {
        failRead = reject;
      }),
    );
  vi.mocked(agents.clearSourceCredential).mockResolvedValue(undefined);
  render(<AgentAccessCard />);
  await userEvent.click(
    await screen.findByRole("button", { name: "清除授权" }),
  );
  expect(screen.getByText("卖家精灵授权已清除。")).toBeVisible();
  expect(screen.queryByText("已保存授权")).toBeNull();
  expect(screen.getByText(/正在读取数据源设置/)).toBeVisible();
  await act(async () => failRead("读取数据源失败。"));
  expect(await screen.findByRole("alert")).toHaveTextContent("读取数据源失败");
  expect(screen.queryByText("已保存授权")).toBeNull();
  expect(screen.queryByRole("button", { name: "测试卖家精灵连接" })).toBeNull();
  await userEvent.click(
    screen.getByRole("button", { name: "重新读取数据源设置" }),
  );
  expect(await screen.findByText("未保存授权")).toBeVisible();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(agents.clearSourceCredential).toHaveBeenCalledTimes(1);
});

it("keeps the stored credential and error visible until clearing succeeds", async () => {
  vi.mocked(agents.getSourceStatus).mockResolvedValueOnce(storedSource);
  vi.mocked(agents.clearSourceCredential)
    .mockRejectedValueOnce("无法从系统钥匙串删除凭据，请重试。")
    .mockResolvedValueOnce();
  render(<AgentAccessCard />);
  const clear = await screen.findByRole("button", { name: "清除授权" });
  await userEvent.click(clear);
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "无法从系统钥匙串删除凭据",
  );
  expect(screen.getByText("已保存授权")).toBeVisible();
  await userEvent.click(clear);
  expect(await screen.findByText("未保存授权")).toBeVisible();
  expect(screen.queryByRole("alert")).toBeNull();
});

it("distinguishes an unreadable keychain from a missing credential", async () => {
  let finishRead!: (status: agents.SourceStatus) => void;
  vi.mocked(agents.getSourceStatus)
    .mockResolvedValueOnce({
      ...source,
      credentialError: "读取系统钥匙串失败。",
    })
    .mockReturnValueOnce(
      new Promise((resolve) => {
        finishRead = resolve;
      }),
    );
  render(<AgentAccessCard />);
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "读取系统钥匙串失败",
  );
  expect(screen.queryByText("未保存授权")).toBeNull();
  await userEvent.click(
    screen.getByRole("button", { name: "重新读取数据源设置" }),
  );
  expect(screen.getByText(/正在读取数据源设置/)).toBeVisible();
  await act(async () => finishRead(storedSource));
  expect(screen.getByText("已保存授权")).toBeVisible();
  expect(screen.queryByRole("alert")).toBeNull();
});

it("ignores a connection result for a credential that was cleared", async () => {
  let finishTest!: (report: agents.ToolsReport) => void;
  vi.mocked(agents.getSourceStatus).mockResolvedValueOnce(storedSource);
  vi.mocked(agents.testSourceConnection).mockReturnValueOnce(
    new Promise((resolve) => {
      finishTest = resolve;
    }),
  );
  vi.mocked(agents.clearSourceCredential).mockResolvedValue(undefined);
  render(<AgentAccessCard />);
  await userEvent.click(
    await screen.findByRole("button", { name: "测试卖家精灵连接" }),
  );
  expect(screen.getByRole("button", { name: /正在测试/ })).toBeDisabled();
  await userEvent.click(screen.getByRole("button", { name: "清除授权" }));
  expect(await screen.findByText("未保存授权")).toBeVisible();
  await act(async () =>
    finishTest({ toolCount: 1, sample: ["example"], elapsedMs: 12 }),
  );
  expect(screen.queryByText(/连接成功/)).toBeNull();
  expect(
    screen.getByRole("button", { name: "测试卖家精灵连接" }),
  ).toBeDisabled();
});

it("new_install_never_enables_billable_queries_by_default", async () => {
  render(<AgentAccessCard />);
  expect(await screen.findByText("本月暂无联网查询")).toBeVisible();
  expect(screen.getByRole("checkbox", { name: /允许联网查询/ })).toBeDisabled();
  expect(agents.saveSourcePolicy).not.toHaveBeenCalled();
  expect(
    screen.getByText(/测试只列出工具清单，不消耗查询次数。/),
  ).toBeVisible();
});

it("shows the built-in agent without token, setup or test actions", async () => {
  vi.mocked(agents.getAgentOverview).mockResolvedValue({
    ...empty,
    agents: [builtin, claude],
  });
  render(<AgentAccessCard />);
  // 默认仍选中外部 Agent，接入片段不受内置身份影响。
  expect(
    await screen.findByRole("button", { name: /Claude Code · Mac/ }),
  ).toHaveAttribute("aria-pressed", "true");
  expect(screen.getByText(/claude mcp add/)).toBeVisible();
  const row = screen.getByRole("button", { name: /内置 Agent/ });
  expect(row).toHaveTextContent(
    "应用自带 · 对话中只读，后台任务可提交 · 从未调用",
  );
  expect(row).toHaveTextContent("已启用");

  await userEvent.click(row);
  expect(row).toHaveAttribute("aria-pressed", "true");
  expect(screen.getByRole("heading", { name: "内置 Agent" })).toBeVisible();
  expect(screen.queryByRole("heading", { name: /接入配置/ })).toBeNull();
  const about = screen.getByText(/没有令牌.*不能用它接入/);
  expect(about).toHaveTextContent(
    /后台任务用它提交候选、报告草稿和费率草稿，都由人确认。/,
  );
  expect(about).toHaveTextContent(
    /停用后，普通对话照常，附带资料的对话不能发送，后台任务不能开始，运行中的会停止。$/,
  );
  expect(screen.queryByRole("tab")).toBeNull();
  expect(screen.queryByText(/claude mcp add/)).toBeNull();
  expect(screen.queryByRole("button", { name: "测试连接" })).toBeNull();
  expect(screen.queryByRole("button", { name: "重置令牌" })).toBeNull();

  const disabled: agents.AgentRecord = { ...builtin, status: "disabled" };
  vi.mocked(agents.setAgentStatus).mockResolvedValue(disabled);
  vi.mocked(agents.getAgentOverview).mockResolvedValue({
    ...empty,
    agents: [disabled, claude],
  });
  await userEvent.click(screen.getByRole("button", { name: "停用" }));
  expect(agents.setAgentStatus).toHaveBeenCalledWith("builtin-1", "disabled");
  expect(await screen.findByRole("button", { name: "启用" })).toBeVisible();
  expect(row).toHaveTextContent("已停用");

  await userEvent.click(
    screen.getByRole("button", { name: /Claude Code · Mac/ }),
  );
  expect(screen.getByRole("button", { name: "重置令牌" })).toBeVisible();
  expect(screen.getByRole("tab", { name: "Claude Code" })).toHaveAttribute(
    "aria-selected",
    "true",
  );
});

it("still reports no external agent when only the built-in one exists", async () => {
  vi.mocked(agents.getAgentOverview).mockResolvedValue({
    ...empty,
    agents: [builtin],
  });
  render(<AgentAccessCard />);
  expect(await screen.findByText("还没有登记的外部 Agent")).toBeVisible();
  expect(screen.getByRole("button", { name: /内置 Agent/ })).toHaveAttribute(
    "aria-pressed",
    "false",
  );
  expect(screen.queryByRole("button", { name: "测试连接" })).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: "新建 Agent" }));
  await userEvent.click(screen.getByRole("combobox", { name: "客户端" }));
  expect(
    screen.getAllByRole("option").map((option) => option.textContent),
  ).toEqual(["Claude Code", "Codex", "DeepSeek Harness"]);
});

it("token_dialog_ignores_escape_and_outside_click", async () => {
  const token = "tq_SECRETsecretSECRETsecret0123456789";
  vi.mocked(agents.getAgentOverview).mockResolvedValue(withAgent);
  vi.mocked(agents.resetAgentToken).mockResolvedValue({ agent: claude, token });
  render(<AgentAccessCard />);
  await userEvent.click(
    await screen.findByRole("button", { name: "重置令牌" }),
  );
  const confirm = await screen.findByRole("dialog", { name: "重置令牌？" });
  await userEvent.click(
    within(confirm).getByRole("button", { name: "确认重置" }),
  );
  const shown = await screen.findByRole("dialog", { name: /的令牌/ });
  await userEvent.keyboard("{Escape}");
  expect(screen.getByRole("dialog", { name: /的令牌/ })).toBeVisible();
  fireEvent.pointerDown(document.body);
  expect(screen.getByRole("dialog", { name: /的令牌/ })).toBeVisible();
  expect(within(shown).getByText(token)).toBeVisible();
  await userEvent.click(
    within(shown).getByRole("button", { name: "我已保存，关闭" }),
  );
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("reset_failure_shows_inside_dialog", async () => {
  vi.mocked(agents.getAgentOverview).mockResolvedValue(withAgent);
  vi.mocked(agents.resetAgentToken).mockRejectedValue("钥匙串不可用。");
  render(<AgentAccessCard />);
  await userEvent.click(
    await screen.findByRole("button", { name: "重置令牌" }),
  );
  const dialog = await screen.findByRole("dialog", { name: "重置令牌？" });
  await userEvent.click(
    within(dialog).getByRole("button", { name: "确认重置" }),
  );
  expect(await within(dialog).findByRole("alert")).toHaveTextContent(
    "钥匙串不可用。",
  );
  expect(
    within(dialog).getByRole("button", { name: "确认重置" }),
  ).toBeEnabled();
});

it("test_connection_refreshes_audit", async () => {
  vi.mocked(agents.getAgentOverview).mockResolvedValue(withAgent);
  vi.mocked(agents.testAgentConnection).mockRejectedValue("令牌不匹配。");
  render(<AgentAccessCard />);
  const button = await screen.findByRole("button", { name: "测试连接" });
  expect(screen.getByText("还没有调用记录")).toBeVisible();
  vi.mocked(agents.getAgentOverview).mockResolvedValue({
    ...withAgent,
    audit: [
      {
        at: "2026-12-01T00:00:00Z",
        agentName: null,
        tool: "whoami",
        result: "denied",
        reason: "令牌无效",
        durationMs: 3,
      },
    ],
  });
  await userEvent.click(button);
  expect(await screen.findByText(/拒绝（令牌无效）/)).toBeVisible();
});

it("env_step_shows_new_terminal_hint", async () => {
  vi.mocked(agents.getAgentOverview).mockResolvedValue(withAgent);
  render(<AgentAccessCard />);
  expect(
    await screen.findByText(
      "写入后新开一个终端窗口（或执行 source ~/.zshrc）再运行下一步。",
    ),
  ).toBeVisible();
});

it("shows actual local charges, held quota and per-agent use on retry", async () => {
  vi.mocked(agents.getSourceUsage)
    .mockRejectedValueOnce(new Error("暂时不可读"))
    .mockResolvedValue({
      ...usage,
      policy: {
        ...usage.policy,
        enabled: true,
        monthlyLimit: 10,
        dailyLimit: 5,
      },
      used: 6,
      pending: 1,
      today: 4,
      todayPending: 1,
      inferred: 2,
      balance: { remaining: 42, at: "2026-12-08T11:47:00Z" },
      agents: [{ id: "qa", name: "验收助手", used: 6, pending: 1 }],
    });
  render(<AgentAccessCard />);
  await userEvent.click(
    await screen.findByRole("button", { name: "重试读取用量" }),
  );
  expect(await screen.findByText("验收助手")).toBeVisible();
  expect(screen.getByText(/本月已用 6 · 剩余 3/)).toBeVisible();
  expect(screen.getByText(/上次回执.*账号剩余 42/)).toBeVisible();
  expect(screen.getByText(/今日.*已达/)).toBeVisible();
  expect(screen.getByText(/按返回.*推算/)).toBeVisible();
});

it("requires positive daily and monthly caps before opting in and keeps a failed draft", async () => {
  vi.mocked(agents.getSourceStatus).mockResolvedValue(storedSource);
  vi.mocked(agents.saveSourcePolicy)
    .mockRejectedValueOnce({
      code: "policy_changed",
      message: "其他窗口已修改",
    })
    .mockResolvedValue({
      ...usage,
      policy: { dailyLimit: 3, monthlyLimit: 9, enabled: true, revision: 2 },
    });
  render(<AgentAccessCard />);
  const user = userEvent.setup();
  const checkbox = await screen.findByRole("checkbox", {
    name: /允许联网查询/,
  });
  checkbox.focus();
  await user.keyboard(" ");
  const save = screen.getByRole("button", { name: "保存查询设置" });
  await user.click(save);
  expect(agents.saveSourcePolicy).not.toHaveBeenCalled();
  const daily = screen.getByLabelText("每日上限");
  await user.clear(daily);
  await user.type(daily, "3");
  const monthly = screen.getByLabelText("每月上限");
  await user.clear(monthly);
  await user.type(monthly, "9");
  await user.click(save);
  expect(await screen.findByText("其他窗口已修改")).toBeVisible();
  expect(daily).toHaveValue(3);
  expect(checkbox).toBeChecked();
  await user.click(save);
  expect(agents.saveSourcePolicy).toHaveBeenLastCalledWith({
    dailyLimit: 3,
    monthlyLimit: 9,
    enabled: true,
    revision: 1,
  });
  expect(await screen.findByText(/本月已用 0 · 剩余 9/)).toBeVisible();
});

it("keeps keyboard focus and prevents a second submit while saving source limits", async () => {
  let rejectSave!: (reason: unknown) => void;
  vi.mocked(agents.saveSourcePolicy).mockImplementationOnce(
    () =>
      new Promise((_, reject) => {
        rejectSave = reject;
      }),
  );
  const user = userEvent.setup();
  render(<AgentAccessCard />);
  await user.type(await screen.findByLabelText("每日上限"), "3");
  const save = screen.getByRole("button", { name: "保存查询设置" });
  save.focus();
  await user.keyboard("{Enter}");
  expect(save).toHaveAttribute("aria-disabled", "true");
  expect(save).not.toBeDisabled();
  await user.keyboard("{Enter}");
  expect(agents.saveSourcePolicy).toHaveBeenCalledTimes(1);
  await act(async () => rejectSave({ message: "保存失败，请重试" }));
  expect(await screen.findByText("保存失败，请重试")).toBeVisible();
  expect(save).toHaveFocus();
});
