# Amazon 美国站自有店铺只读接入核验

2026-12-15 · [#46](https://github.com/Bald-M/TradeQuill/issues/46) · [三平台研究与监价测算](ecommerce-data-acquisition.md)

**连接、商品与库存、订单、经营报表均待确认。** [首发决定](https://github.com/Bald-M/TradeQuill/issues/46#issuecomment-7347309826)选定 Amazon 美国站专业卖家。用户本轮确认尚未申请或授权，店铺未上架，没有业务样本，只核验公开资料，不新增付费服务。专业计划尚未从账号核实，私有自用身份待确认。没有调用 LWA、生产或沙箱业务接口，也没有验证 Windows/macOS 桌面授权。

本轮可据此准备申请和样本核对。[#48](https://github.com/Bald-M/TradeQuill/issues/48) 仍需在售商品和实测通过的连接，[#49](https://github.com/Bald-M/TradeQuill/issues/49) 和 [#50](https://github.com/Bald-M/TradeQuill/issues/50) 各自还需订单、报表证据。三单保留 `needs-info`。[#73](https://github.com/Bald-M/TradeQuill/issues/73) 复用同一连接，不额外接入。竞品价格归 [#72](https://github.com/Bald-M/TradeQuill/issues/72)。

## 准入与请求范围

只评估本组织自用的私有卖家应用。美国站 `ATVPDKIKX0DER` 走北美端点 `sellingpartnerapi-na.amazon.com`，下表按[站点表][store]、[区域角色映射][roles]和[官方模型][models]核对。速率为默认每秒请求数，斜线后为突发容量。实测记录可见的 `x-amzn-RateLimit-Limit`，缺失时标未知，该响应头也不涵盖全部[限额][limits]。

| 路线           | 操作与候选角色                                                                                               |                  默认速率 / 突发 | 读取范围与限制                                                                                                                           |
| -------------- | ------------------------------------------------------------------------------------------------------------ | -------------------------------: | ---------------------------------------------------------------------------------------------------------------------------------------- |
| 连接           | [Sellers v1][sellers] `getMarketplaceParticipations`，Product Listing                                        |                       0.016 / 15 | 查 US 参与状态、刊登暂停状态和默认币种。成功只证明该操作可用，无法据此确认专业计划、其他角色或有在售商品。                               |
| #48 刊登       | [Listings Items 2021-08-01][listings] `searchListingsItems`，Product Listing                                 |                            5 / 5 | 按店铺、站点、SKU 对齐 ASIN、变体关系、成色、状态、报价、履约渠道和刊登更新时间。每页最多 20 条，同一查询最多翻到 1,000 个 SKU。         |
| #48 FBA        | [FBA Inventory v1][fba] `getInventorySummaries`，Product Listing                                             |                            2 / 2 | 单站、`details=true`，可售、入库三阶段、预留、调查中和不可售分列。指定 `sellerSkus` 每批最多 50 个，仍需检查分页。                       |
| #49 订单       | [Orders 2026-01-01][orders] `searchOrders`，Product Listing                                                  |                      0.0056 / 20 | [美国站最多回看两年][history]，每页 1–100 单。核对订单及行标识、SKU、数量、履约状态、金额分项、币种、创建和更新时间。退款覆盖待证。      |
| #50 销售与流量 | [Reports 2021-06-30][reports] `createReport`、`getReport`、`getReportDocument`，报告类型另需 Brand Analytics | 0.0167 / 15、2 / 15、0.0167 / 15 | 候选 [`GET_SALES_AND_TRAFFIC_REPORT`][traffic]。卖家可请求，起点最多回看两年，另限每 5 分钟 3 次请求。生成耗时、可见延迟和账号资格未测。 |

**建议先核实 Product Listing。** 北美站四个查询操作都接受这个角色，实际能返回哪些字段仍需测试。Product Listing 也允许部分写操作，本项目只评估查询和生成选定报告。对于上述 Sellers 操作，Inventory and Order Tracking 仅列在远东区（FE），不能单独用于北美站连接测试。按需另核 Brand Analytics，不把其他品牌报表的备案条件直接套到这个报告，也不申请买家身份类受限角色。

### 授权与本机边界

1. 具备测试条件后，由[专业卖家主用户][private]确认自用身份，注册 Solution Provider Portal，接受适用政策、提交安全问卷并核对获批角色。记录日期和角色或拒绝原因。[AUP][aup] §3.5 规定会删除 90 天无成功调用的密钥，避免提前申请闲置密钥。
2. 主用户创建私有应用，可在草稿状态[自授权][self]。每个获授权账号生成刷新令牌，新增角色后重新自授权。私有流程不要求为其他卖家架设回调服务。若要对外分发同一应用身份或需远端服务，先单独决策。
3. 另行确认本机录入方式后，应用密钥与刷新令牌只进系统钥匙串，访问令牌仅驻内存。本机向 [LWA][lwa] 发送 `POST https://api.amazon.com/auth/o2/token` 换取访问令牌，按返回有效期刷新（通常 1 小时）。不把共享密钥打进安装包，不经聊天、文件、日志、同步目录或前端存储传递。分别验证 Windows 和 macOS 的换取、刷新、重启和失效处理。
4. [轮换说明][rotate]要求每 180 天轮换应用密钥，换新后立即切换。[通用错误指南][errors]列出刷新令牌 365 天，[授权 FAQ][faq]另述超过 365 天未续权且无调用的停用条件。私有自授权页仅称长期有效，需核对该账号的续权提示。重新生成令牌不会自动使旧令牌失效。由主用户在 [Manage Authorizations 的 Self-Authorizations][revoke] 显式撤权，另测旧授权停用和本机清理。

**保存、导出和删除仍有阻塞。** 下列要求适用于以上各行。以实际接受的美国站协议和审批结果复核，接口回看窗口不能当作本机保留期限。

- [DPP][dpp] §1.1.2、§1.4、§1.8 要求核对受管设备、存储加密、访问控制、最长 15 分钟无操作自动锁屏及凭据保护。数据须单独存库或标记来源。[SPP 协议][spp] D-7.5 要求掌握交易数据所有副本的位置。[现有数据库和完整备份](../../README.md#本地数据)缺少应用层加密或为未加密副本，不能据此确认满足要求。需验证设备与备份控制，并确保恢复时不会重新引入已删数据。
- 按 [AUP][aup] §3–4 限于获授权的必要用途。首轮建议仅在内存核对，不保留原始响应，不导出、共享或发给模型。各类字段的用途、必要保留期限和导出权限仍待确认。DPP 对个人信息的定义包括可识别个人的购买信息。即使不取姓名和地址，仍需核对订单、行标识及字段组合的分类。涉及个人信息时另受 DPP §2 约束，通常最多保留到交付后 30 天且限规定用途，不能据此授权经营分析。
- 撤权即停用、清本机凭据并启动清理。DPP §1.7 要求按最早触发日计算，在 Amazon 通知删除、用户撤权或移除访问、自查已无权处理、服务终止或到期后 30 天内安全永久删除。必要性先消失或协议要求更早清理时提前执行。法定留存另核依据和范围。须能覆盖缓存、备份和其他副本，按要求证明删除。

## 公开样本核对

2026-12-15 从 Amazon 官方仓库固定提交 [`a97a143`][models] 分别 GET 下表的 5 份接口模型和 1 份报告 schema，6 次均为 HTTP 200。只读取 JSON 里的定义与示例，业务请求 **0 次**。下列数字来自公开示例，不涉及用户店铺。复核时按操作名找 `responses` 下的成功状态，区分 `examples` 与 `x-amzn-api-sandbox.static`。

| 文件与取样位置                                       | 实际读到的结果                                                                                                                                                                | 样本缺口                                                                                                                                       |
| ---------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| [Sellers][sellers] 参与站点的首个静态示例            | US、USD、参与为真、暂停为假。                                                                                                                                                 | 无法证明本店身份或授权。实测不留店名。                                                                                                         |
| [Listings][listings] 搜索响应的 JSON 示例            | 总数 3，本页 1 项，带下一页。相同 SKU 的美站为全新、可购买、B2C 100.00 USD，刊登更新于 2021-03-01 UTC。加站为 130.00 CAD，状态数组空。示例还有数量折扣及 `DEFAULT` 数量 100。 | 需按站点匹配报价。无父子关系样本，空状态不能推断下架。未给特定配送地区的税运费、折扣适用结果或报价独立更新时间，不能当作到手价或实时库存。     |
| [FBA Inventory][fba] 摘要路径及 `InventorySummary`   | 标注动态沙箱，模型给出 SKU、FNSKU、ASIN、成色、各量及 `lastUpdatedTime` 的定义。                                                                                              | 此路径无静态数量响应。总量含在途或仓内数量，不能当作可售量。                                                                                   |
| [Orders][orders] 搜索响应的 JSON 示例及 3 组静态请求 | 美站示例 1 单 2 行，数量 2、1，状态已发货，更新于 2024-12-25 14:45 UTC。总额 154.99 USD 含商品款 149.97、税 0.02、配送小费 5.00。行上可见促销标识及取消请求、执行字段。       | 不能用行上取消字段推定整单退款。3 组静态请求都选了买家和收件人数据。前两组分属日、英站，起点和分页令牌不匹配，不能验证连续翻页或最小权限响应。 |
| [Reports][reports] 的 `getReport` 静态响应           | 8 组中只出现 `IN_PROGRESS` 和 `DONE`，均非所选销售与流量报告。                                                                                                                | 无法证明生成耗时、空报告、失败、重试或下载成功。                                                                                               |
| [销售与流量 schema][schema] 的 `examples[0]`         | 2021-06-11 至 14，美站 `DAY` + `SKU`。按日期 4 行的订购件数合计 97，按商品 3 行合计 7，商品行无日期。另有周/子 ASIN 和月/父 ASIN 示例。                                       | 两组汇总不能相加或拼成逐日 SKU 明细。示例合计不一致，不能用于销量对账。需要同期间、站点、时区和粒度的后台数字。                                |

## 获授权后怎样验收

以下为后续验证建议，需先确认账号权限与数据用途。每条查询先限 1 页，检查分页时再取第 2 页。扩大窗口和全量对账前按实际额度复算。空店铺只测连接、空响应和授权错误。无数据时不要为验收创建商品、订单或人为更改状态。

1. **连接。** 主用户授权后只换取一次令牌，查询一次参与站点。只记录 US 标志、授权角色、耗时、限额和安全错误类别。若站点缺失、出现登录页、验证码、403 或撤权，停止该路径。401 先核实凭据状态，禁止循环刷新。
2. **刊登与库存。** 首次只查 US，指定 `includedData=summaries,relationships,offers,fulfillmentAvailability`。对照后台已有刊登方式，抽查父子 SKU、卖家自配送与 FBA、缺货和停售。按 `marketplaceId`、报价类型及适用人群区分价格。将 `pagination.nextToken` 传作 `pageToken`。超 1,000 项时用[全部刊登报告][all]按单站核对 SKU 清单，再按每组最多 20 个标识查详情。报告可有 1–6 小时缓存，差异先查源时间，未读到的记录不作删除。
3. **FBA 增量。** 先用 `granularityType=Marketplace`，`granularityId` 与 `marketplaceIds` 均填 US 站点 ID。首次不按时间筛选，核对可售数量与 `lastUpdatedTime`。增量 `startDateTime` 不早于 18 个月前，翻页须原样保留起点并在 30 秒内用 `nextToken`。该模式忽略 SKU 筛选，且检测不到 `inboundWorkingQuantity`、`inboundShippedQuantity`、`inboundReceivingQuantity` 的变化。另做不带起点的定期全量或指定 SKU 核对。令牌过期从上次完成的窗口恢复。
4. **订单。** 用一段已知有数据的短窗口，首轮按 `createdAfter` 和 `createdBefore`，更正按 `lastUpdatedAfter` 和 `lastUpdatedBefore`，两组互斥。显式上界至少早于请求 2 分钟。按需选 `includedData=FULFILLMENT,PROCEEDS,PROMOTION,CANCELLATION`，不请求 `BUYER`、`RECIPIENT`、地址或支付资料。按白名单检查字段，发现意外敏感数据立即丢弃并复核用途。用每页 1 单验证两页，固定筛选，将 `pagination.nextToken` 传作 `paginationToken`（[24 小时过期][migration]）。边界包含端点，用重叠窗口复查迟到更正，按店铺、站点、`orderId` 及 `orderItemId` 去重，整窗成功才推进断点。对照取消、税、运费、折扣、退款及金额更正，订单模型中未找到独立退款分项，缺证据时标未知，不自动增接财务接口。
5. **报表。** 先请求一个已完结的 7 天窗口，显式选 `dateGranularity=DAY` 与 `asinGranularity=SKU`。日期和商品分别核对订购件数、销售额与币种、会话及浏览量。按日核对某个 SKU 时另取单日窗口。周会扩到周日至周六，月会扩到整月，剔除未完结期间再比。记录请求、生成、下载时间和首次可见延迟，销售额不等于利润，排名和估计销量也不能替代真实售出件数。
6. **异步失败与恢复。** 按同一任务[查状态][status]，`IN_QUEUE` / `IN_PROGRESS` 有界等待，到预算上限暂停并保留任务引用。`CANCELLED` 可能是主动取消或无数据，`FATAL` 可能附错误文档，不能当作零销量。`DONE` 且有文档标识才[取下载地址][download]，链接 5 分钟过期后重取地址，不重复建报告。创建超时先用 `getReports` 查已有任务（默认 0.0222 次/秒，突发 10，额外计数）。下载仅限获准目标，限制重定向、时间、大小及解压量，内存解析，明文不落盘，包括临时文件。

每次记录站点、版本、操作、脱敏后的筛选范围、页数、状态、实际请求和重试次数、限额、字段有无、源时间与获取时间、后台差异及结论。源时间缺失标未知，HTTP 200 但数据陈旧要单列。无权限、缺失、停售、缺货和零值分开。不记录账号、应用或业务标识、令牌、签名链接、买家资料及原始响应。单条路线实测通过后再补相应 Issue 的规格，未验证的路线继续列缺口。

## 只用现有账号的调用预算

本次新增采购预算为 **0**。美国站[专业计划公开价][price]为 39.99 美元/月，另有销售费用，现有账单未核对。[费用公告][fees]取消了拟议的第三方开发者 SP-API 用量费和年费。本轮不套用已取消的单价，也不把卖家月租重复计入每次调用。实际账号收费、额外许可或远端设施若需新增支出，先另行决策。

下表为一个店铺、一个站点的容量示例，全部 SKU 假设有 FBA 库存。每天运行 8 小时，每月 30 天。库存与订单按 60 或 15 分钟间隔每天分别 8 或 32 轮，首轮已含启动。**仅用于估算，未承诺频率或数据时效。**

- 每日启动查参与站点 1 次，刊登全量 1 遍，按每页 20 条向上取整。库存每轮按 50 个 SKU 分批，假定每批 1 页。订单每轮查增量，假设其中一轮 101 单需 2 页，其余每轮 1 页含空页。
- 每日一份经营报表，创建 1 次、查状态 3 次、取文档地址 1 次，共 5 次 SP-API 调用。另算 1 次下载及假定每天 8 次 LWA 换取。每月 HTTP 合计为 `(每日 SP-API 调用 + 1 + 8) × 30`。额外刷新、分页和重试按实际增加。

| SKU × 间隔      | 库存观察/月 | 刊登页/日 | 库存请求/日 | 订单页/日 | SP-API/日 | HTTP/月 |
| --------------- | ----------: | --------: | ----------: | --------: | --------: | ------: |
| 100 × 60 分钟   |      24,000 |         5 |          16 |         9 |        36 |   1,350 |
| 100 × 15 分钟   |      96,000 |         5 |          64 |        33 |       108 |   3,510 |
| 1,000 × 60 分钟 |     240,000 |        50 |         160 |         9 |       225 |   7,020 |
| 1,000 × 15 分钟 |     960,000 |        50 |         640 |        33 |       729 |  22,140 |

例如第一档若每天额外唤醒刷新一次库存（2 批）、多翻 1 页和重试 1 次，月增 120 次 HTTP，合计 1,470 次。真实分组须分别向上取整。首次历史回填、全部刊登报告和人工刷新另计。订单默认持续速率约每 179 秒 1 次，突发容量 20 次用完后需等待补充。429 遵守等待提示，销售与流量报告按官方建议从 1 分钟开始倍增退避，建议单次操作至多重试 2 次。离线后只拉所需窗口，不重放全部错过轮次。

[store]: https://developer-docs.amazon/sp-api/docs/store-identifiers
[roles]: https://developer-docs.amazon/sp-api/docs/role-mappings
[models]: https://github.com/amzn/selling-partner-api-models/tree/a97a1435fe240506938e064c99e3171567bb93c1
[limits]: https://developer-docs.amazon/sp-api/docs/usage-plans-and-rate-limits
[sellers]: https://github.com/amzn/selling-partner-api-models/blob/a97a1435fe240506938e064c99e3171567bb93c1/models/sellers-api-model/sellers.json
[listings]: https://github.com/amzn/selling-partner-api-models/blob/a97a1435fe240506938e064c99e3171567bb93c1/models/listings-items-api-model/listingsItems_2021-08-01.json
[fba]: https://github.com/amzn/selling-partner-api-models/blob/a97a1435fe240506938e064c99e3171567bb93c1/models/fba-inventory-api-model/fbaInventory.json
[orders]: https://github.com/amzn/selling-partner-api-models/blob/a97a1435fe240506938e064c99e3171567bb93c1/models/orders-api-model/orders_2026-01-01.json
[history]: https://developer-docs.amazon/sp-api/docs/orders-api
[reports]: https://github.com/amzn/selling-partner-api-models/blob/a97a1435fe240506938e064c99e3171567bb93c1/models/reports-api-model/reports_2021-06-30.json
[traffic]: https://developer-docs.amazon/sp-api/docs/report-type-values-analytics
[private]: https://developer.amazonservices.com/start/getting-started-for-private-developers
[self]: https://developer-docs.amazon/sp-api/docs/self-authorization
[lwa]: https://developer-docs.amazon/sp-api/docs/connecting-to-the-selling-partner-api
[rotate]: https://developer-docs.amazon/sp-api/docs/rotating-your-apps-lwa-credentials
[errors]: https://developer-docs.amazon/sp-api/docs/resolve-common-http-and-authorization-error-codes
[faq]: https://developer-docs.amazon/sp-api/docs/selling-partner-authorizations-faq
[revoke]: https://developer-docs.amazon/sp-api/docs/revoke-authorizations
[dpp]: https://sellercentral.amazon.com/solution-provider/policy?policyType=DPP&locale=en_US
[spp]: https://sellercentral.amazon.com/solution-provider/agreement?locale=en_US
[aup]: https://sellercentral.amazon.com/solution-provider/policy?policyType=AUP&locale=en_US
[schema]: https://github.com/amzn/selling-partner-api-models/blob/a97a1435fe240506938e064c99e3171567bb93c1/schemas/reports/sellerSalesAndTrafficReport.json
[all]: https://developer-docs.amazon/sp-api/docs/report-type-values-inventory
[migration]: https://developer-docs.amazon/sp-api/docs/orders-api-migration-guide
[status]: https://developer-docs.amazon/sp-api/docs/verify-that-report-processing-is-complete
[download]: https://developer-docs.amazon/sp-api/docs/retrieve-a-report
[price]: https://sell.amazon.com/pricing
[fees]: https://developer.amazonservices.com/cancellation-of-sp-api-fees
