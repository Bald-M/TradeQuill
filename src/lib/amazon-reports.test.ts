import { afterEach, expect, it, vi } from "vitest";
import {
  compareReports,
  concludeReport,
  finalizeCandidate,
  generateReport,
  getReport,
  getReportOverview,
  reviewReport,
  scoreReport,
  updateVettingItem,
} from "./amazon-reports";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

afterEach(() => invoke.mockReset());

it("calls the named report commands with camelCase arguments", async () => {
  await getReportOverview("t1");
  await getReport("report-1");
  await compareReports("report-1", "report-2");
  const options = {
    shipOn: "2026-12-20",
    channel: null,
    dailySales: "20",
    peakStartOn: null,
  };
  await generateReport("c1", options);
  const scores = [{ code: "market_top5", score: "18", reason: "需求稳定" }];
  await scoreReport("report-1", scores, "calc-score");
  const review = {
    reportId: "report-1",
    reviewer: "评审人甲",
    rating: 4,
    comment: "",
    version: null,
  };
  await reviewReport(review);
  const verdict = {
    reportId: "report-1",
    decision: "keep" as const,
    reason: "差异化明显",
    taskVersion: 7,
    decisionId: "decision-1",
    ownerConfirmed: false,
  };
  await concludeReport(verdict);
  const item = { id: "v1", version: 1, done: true, note: "已核对" };
  await updateVettingItem(item);
  const handoff = {
    reportId: "report-1",
    taskVersion: 9,
    planCalculationId: "calc-plan",
    competitors: [{ asin: "B0SAMPLE01", reason: "头部参照" }],
    reason: "可以定款",
    ownerConfirmed: true,
  };
  await finalizeCandidate(handoff);

  expect(invoke.mock.calls).toEqual([
    ["get_ops_report_overview", { taskId: "t1" }],
    ["get_ops_report", { reportId: "report-1" }],
    ["compare_ops_reports", { baseId: "report-1", targetId: "report-2" }],
    ["generate_ops_report", { candidateId: "c1", options }],
    [
      "score_ops_report",
      { input: { reportId: "report-1", calculationId: "calc-score", scores } },
    ],
    ["review_ops_report", { input: review }],
    ["conclude_ops_report", { input: verdict }],
    ["update_ops_vetting_item", { input: item }],
    ["finalize_ops_candidate", { input: handoff }],
  ]);
});
