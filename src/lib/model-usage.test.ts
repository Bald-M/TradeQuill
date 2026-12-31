import { afterEach, expect, it, vi } from "vitest";
import {
  getModelUsage,
  listModelRequests,
  saveModelPolicy,
  saveModelPrice,
} from "./model-usage";

const { invoke, isTauri } = vi.hoisted(() => ({
  invoke: vi.fn(),
  isTauri: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke, isTauri }));

afterEach(() => vi.resetAllMocks());

it("reads the usage only inside the desktop app", async () => {
  isTauri.mockReturnValue(false);
  await expect(getModelUsage()).rejects.toThrow("界面预览");
  expect(invoke).not.toHaveBeenCalled();
  isTauri.mockReturnValue(true);
  invoke.mockResolvedValue("usage");
  await expect(getModelUsage()).resolves.toBe("usage");
  expect(invoke).toHaveBeenCalledExactlyOnceWith("model_usage");
});

it("sends the cap with its revision and passes coded errors through", async () => {
  const error = { code: "MODEL_POLICY_CHANGED", message: "上限已变更。" };
  invoke.mockRejectedValue(error);
  await expect(
    saveModelPolicy({ monthlyCap: null, revision: 3 }),
  ).rejects.toEqual(error);
  expect(invoke).toHaveBeenCalledExactlyOnceWith("save_model_policy", {
    input: { monthlyCap: null, revision: 3 },
  });
});

it("sends prices as decimal text with a local effective date", async () => {
  const input = {
    provider: "deepseek" as const,
    model: "sample-model",
    input: "0.5",
    output: "1.25",
    effectiveFrom: "2026-12-01",
  };
  await saveModelPrice(input);
  expect(invoke).toHaveBeenCalledExactlyOnceWith("save_model_price", { input });
});

it("reads recent requests one page at a time", async () => {
  const page = { entries: [], total: 0, page: 2, pageSize: 20 };
  invoke.mockResolvedValue(page);
  await expect(listModelRequests(2)).resolves.toBe(page);
  expect(invoke).toHaveBeenCalledExactlyOnceWith("list_model_requests", {
    page: 2,
  });
});
