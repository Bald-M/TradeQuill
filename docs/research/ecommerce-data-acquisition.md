# 电商数据接入与价格监控研究

[#46](https://github.com/Bald-M/TradeQuill/issues/46) 的公开资料核验结论是**暂不接入生产**。首发仅评估 Amazon 美国站专业卖家的自有店铺，见 [SP-API 核验记录](amazon-us-sp-api.md)。2026-12-27 用户确认尚无生产授权。#48–#50 保留 `needs-info`，账号获批且有真实样本后，按路线分别验收。本次不新增付费服务，不实现采集。

2026-12-10，团队将 [#48](https://github.com/Bald-M/TradeQuill/issues/48)、[#49](https://github.com/Bald-M/TradeQuill/issues/49)、[#50](https://github.com/Bald-M/TradeQuill/issues/50) 限于 Amazon US，关闭了 [#47 的 eBay、Walmart 公开监价计划](https://github.com/Bald-M/TradeQuill/issues/47#issuecomment-7586662141)。Amazon 竞品监价自 2026-11-29 起由 [#72](https://github.com/Bald-M/TradeQuill/issues/72) 负责。下文保留跨平台研究和历史测算，供范围调整时复查。

2026-10-04 首轮研究，2026-12-02 和 2026-12-15 部分复核。2026-12-27 补查[授权与数据处理条件](#许可授权与保留边界)、[各路线结论](#各路线的公开资料结论2026-12-27)和[公开样本](#跨平台样本与接口差异)。其他站点和未列入复核的能力沿用历史资料。文档列出支持不代表账号可用，条款分析仅供选型。

## 结论与项目边界

- 自有店铺优先使用卖家授权的官方接口；公开竞品采集分别验证生产准入、用途及历史保存权限。接口返回数据不等于允许任意复用。
- Amazon SP-API 可查询目录及竞争报价，并非只能查询自己的商品；但需要相应卖家授权和角色。Creators API 不作为桌面监价默认路线。[A1] · [A2] · [A6]
- Keepa 的历史价格能力与监价相符，但长期存储、桌面展示、导出以及与 SP-API 同用的政策兼容性未确认，保留为候选。[K1] · [K2] · [A7]
- eBay Buy 与 Sell 接口分开选型；Walmart 本店 Pricing Insights 不能外推为全站竞品接口。[E1] · [E2] · [W1]
- 监控仅在 TradeQuill 运行且电脑清醒时执行。退出、休眠、离线产生真实空档；恢复时限速刷新当前数据。付费只评估，不采购；本次不实现采集功能，不引入 AI、远端调度或自动定价。

首轮研究基线为远端 `main` 的 `24a5ebe45055189cf2fb1e9de21f77f4d6a51377`，其已有客户/询盘与跟进业务，尚无本需求的数据连接器。其他功能分支的产品档案和知识库不视为此基线已交付能力。现有 [#18](https://github.com/Bald-M/TRADEQUILL/issues/18) 可关联服务配置经验，[#25](https://github.com/Bald-M/TRADEQUILL/issues/25) 可消费未来获准的来源；本研究不改变它们的范围，也不将 AI 设为采集前置。

## 数据源与能力矩阵

| 平台/用途                | 官方能力与主要字段                                                                                                                                                                                       | 准入、时效及主要缺口                                                                                                                                                                                                       |
| ------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Amazon 目录/竞品基础资料 | Catalog Items：ASIN、属性、图片、分类、尺寸、关系和排名。[A1]                                                                                                                                            | Product Listing 角色；目录不是完整评论或真实销量数据源。                                                                                                                                                                   |
| Amazon 竞争报价          | Product Pricing `getCompetitiveSummary`：Featured Offer、最低报价、参考价、卖家、成色和配送等；每批最多 20 个 ASIN/站点请求。[A2]                                                                        | 当前报价，不是历史数据库；默认 0.033 请求/秒、burst 1，实际额度以账号响应为准。地理位置、Prime 和优惠条件会影响口径。[A3]                                                                                                  |
| Amazon 自有店铺          | [美国站首发核验](amazon-us-sp-api.md)覆盖站点参与、刊登与价格、库存、订单及销售与流量报表。[A4] · [A5]                                                                                                   | 专业卖家主用户可申请私有开发者资格。[A8] 需分别验证角色和真实数据，经营报表异步生成。                                                                                                                                      |
| Amazon 评论              | Customer Feedback 返回主题、趋势与片段。[A9]                                                                                                                                                             | 每周更新、仅英文，支持 US/UK/FR/IT/DE/ES/JP；角色受限，不能承诺完整逐条评论。                                                                                                                                              |
| eBay 公开商品            | Browse 的搜索/详情：价格、卖家、配送、可购买状态；`getItems` 每次最多 20 个 item ID 或 10 个 item group。[E1] · [E12]                                                                                    | Buy API 需额外许可，生产准入需申请，获批不保证；`getItems` 为 Limited Release，仅对选定合作方开放且只返回部分字段。可购买状态不等于精确库存。Marketplace Insights 不向新用户开放（2026-12-02 未复核）。[E2] · [E3] · [E10] |
| eBay 自有店铺            | Inventory/offer、Trading/Sell Feed 等读取刊登；Sell Fulfillment 读订单；Analytics 提供流量与卖家指标；Finances 提供交易/费用/打款。[E4] · [E5] · [E6] · [E7]                                             | 需卖家 OAuth。Inventory 不保证覆盖所有历史刊登路径。Finances 的 EU/UK 居民卖家请求额外要求数字签名；不能把 Buy 准入套用于全部 Sell API。                                                                                   |
| Walmart 目录/竞争信息    | Item Search 按关键词或 UPC/GTIN/EAN/ISBN/ASIN 查已发布商品。前次记录有价格、币种、标题、品牌、itemId 及其他卖家标记。Pricing Insights 按本店 SKU 查当前价、Buy Box 价、胜率、竞争价及建议价。[W1] · [W2] | 面向卖家业务；默认格式最多 40 个匹配项，SPEC 格式只接受一个标识、最多 1 项。尚未确认 Item Search 能否区分指定卖家及其报价。Pricing Insights 不覆盖任意竞品。                                                               |
| Walmart 自有店铺         | Items、Inventory、Orders；Item Performance 包括销量、GMV、转化等。[W3] · [W4] · [W10] · [W11]                                                                                                            | 需卖家/服务商授权；报表异步、v3 支持期间及聚合粒度，最长回看两年。商品表现报告 v1–v3 仅限 US。[W14]                                                                                                                        |
| Keepa / Amazon 历史      | 商品、价格历史、报价、卖家、tracking；Product 最多 100 个 ASIN/请求。[K1] · [K2]                                                                                                                         | 第三方付费；不能追踪 Amazon Fresh。默认约一小时刷新阈值，offers 更新独立且不规律；刷新失败仍可能 HTTP 200 返回旧资料。不是 15 分钟新鲜度保证。                                                                             |

Amazon 的 `ANY_OFFER_CHANGED` 仅覆盖授权卖家有 active offers 的商品，使用 SQS 工作流，不代表任意竞品实时推送。[A10] 本地运行模式优先评估有界拉取，不把远端通知设施列为第一阶段前置。

### 全球支持矩阵

站点存在、接口列出该站点、账号具有访问资格是三件不同的事。下表不承诺所有字段在所有站点可用。

| 能力                            | 官方列出的市场                                                                                    | 尚需逐站确认                                                                                                               |
| ------------------------------- | ------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| Amazon SP-API marketplace ID    | CA、US、MX、BR；IE、ES、UK、FR、BE、NL、DE、IT、SE、ZA、PL、EG、TR、SA、AE、IN；SG、AU、JP。[A11] | 该表仅表示站点标识；Pricing、库存、Orders、Reports 的具体角色/端点/字段及卖家资格各自核对。                                |
| Keepa Product domain            | US、UK、DE、FR、JP、CA、IT、ES、IN、MX、BR。[K2]                                                  | 与 SP-API 站点不等同；商品、历史区间和报价覆盖须抽样。                                                                     |
| eBay Browse item / item_summary | AT、AU、BE、CA、CH、DE、ES、FR、GB、HK、IE、IT、NL、PL、SG、US。[E3]                              | API/方法有子集差异；例如图片搜索仅 US/DE/GB/AU。                                                                           |
| eBay Sell Analytics             | 客服指标/卖家等级：AU、CA、FR、DE、GB、IT、ES、US；Traffic 为上述范围去掉 CA。[E6]                | Inventory/Fulfillment 的完整逐站范围本次未核实；Finances 主要接口不按 marketplace 限制，但特定金融产品及签名另有规则。[E7] |
| Walmart Marketplace             | US 使用 US API；CA、MX、CL 使用 Global API。[W5]                                                  | “Global”不是全球所有国家；US Pricing Insights、报表及授权方式不得照搬到其他三国。                                          |

## 许可、授权与保留边界

### Amazon

PA-API 5 已弃用；官方公告称旧调用返回 403，迁移目标为 Creators API。[A12] Creators API 所属的 2026-04-14 Associates 政策默认限制价格跟踪/提醒、安装于用户设备的客户端使用、未经书面批准的聚合分析/卖家工具及客户端缓存；其他允许场景也有缓存时限。因此“获得凭证”不足以批准本项目的桌面长期监价用途。[A6]

SP-API AUP §4.3 禁止受其约束的开发者使用、提供或推广贩售从 Amazon 网站取得数据的外部服务。[A7] 应逐项向供应商核实取数方式、许可链、内部保存期限、导出及终止删除条款。拆分模块不能替代核验。两项第三方证据如下。

- Keepa 的 API 文档说明了价格历史与付费计量，没有据此确认其上游授权、桌面存储与导出权利或与 AUP 的兼容性。未取得适用合同，不采购。[K1] · [K2] · [K3]
- 卖家精灵 [MCP FAQ 第 17 问][S1]允许内部分析保存查询结果。[插件 FAQ][S2]说明部分价格和排名取自亚马逊前台，[通用服务条款][S3]对复制及再发布有限制。[MCP FAQ 第 50–51 问][S1]区分 MCP 与网页版共用的数据和插件的页面采集，提示按字段核对更新时间。仍缺 MCP 各字段的上游来源和授权链。

建议申请 SP-API 前按实际使用的服务核对提供方、取数方式、是否涉及 Amazon 网站数据、再许可、保存与导出、合同结束后的删除范围。若涉及 AUP §4.3 所述服务，不能靠分库或分模块消除限制。未取得适用合同和许可依据前，Keepa 和卖家精灵与 SP-API 同用的许可均待确认。

SP-API DPP 要求只按必要用途保留，撤权等情形触发删除。[A13] Orders 2026-01-01 通过角色控制个人信息访问，不再要求 RDT。[A14] 首轮不取 `BUYER`、`RECIPIENT`，订单标识与购买信息的分类及存储权限仍待核对，详见[授权与本机边界](amazon-us-sp-api.md#授权与本机边界)。

### eBay 与 Walmart

eBay API License 要求展示刊登信息的滞后不超过 6 小时，其他内容不超过 24 小时。停止公开的内容须从应用删除。某些衍生分析和使用 Restricted APIs 数据制作定价工具须事先书面同意，受限数据不得批量下载。个人信息在用途消失、收到相关请求等情形下须及时删除。协议终止时立即停用，10 天内销毁内容和个人信息副本。竞品历史与跨平台导出权利未确认。[E8]

Walmart US 卖家直连用 OAuth 2.0 `client_credentials`。服务商走卖家授权，旧 Delegated Access 已停止新发密钥，现有密钥在 2027-04-30 后失效。[W6] Global 的 CA、MX、CL 卖家同样使用 `client_credentials`，获批服务商按 Global 文档在卖家授权后使用委托访问，不沿用 US 旧密钥规则。[W5]

Walmart US 协议要求超出 Approved Purposes 的用途先获书面同意。个人信息不再必要或停止访问时销毁，协议到期或终止时立即停用、销毁相应副本。长期保存、导出、跨平台组合和单店撤权细则按适用合同确认。[W7]

eBay 与 Walmart 网站使用条款对自动化采集要求事先许可。[E9] · [W8] 首轮未稳定取得 Amazon 零售站通用条款正文，不借用其 Shipping/Business 条款作全站结论。`robots.txt` 是抓取规则，不是访问或内容使用授权。[R1]

### 桌面授权

eBay 另有一项会影响架构的准入条件。[账号删除通知指南][E17]要求新第三方开发者在第一次生产调用前订阅通知或完成豁免。接收端要能被 eBay 验证，使用 HTTPS，不能用 `localhost` 或内网地址。豁免流程针对不持久化任何 eBay 数据的应用。**若以第三方开发者身份保存刊登或订单，只有本机回环服务的方案不可用。** 需先确认适用身份及合规接收方式，再决定是否接受远端服务。本次未申请豁免、未部署服务。

首发需要确认“用户自己的私有集成”还是“分发给其他卖家的服务商应用”，以及平台是否允许该桌面流程。不能把共享 client secret 打包进所有桌面安装包；原生应用内静态共享秘密不能视为保密。[R2] 个人凭据也应使用操作系统安全存储，不写入普通 SQLite、localStorage、日志或错误回显。若平台要求无法在本地模式下满足的服务端流程，该路线保持未通过，不擅自增加远端代理。

## 成本、配额与新鲜度测算

以下是容量估算，不是报价或实测吞吐。一个“商品—站点组合”计一个观察对象；同一商品的不同站点/变体/指定卖家需按实际查询口径计数。每天运行 8 小时，每月 30 天：

`每日观察量 = 对象数 × 每天运行小时数 × 60 / 间隔分钟数`

`每月观察量 = 每日观察量 × 运行天数`

| 对象数 | 间隔    | 观察量/日 | 观察量/月 |
| ------ | ------- | --------: | --------: |
| 100    | 60 分钟 |       800 |    24,000 |
| 100    | 15 分钟 |     3,200 |    96,000 |
| 1,000  | 60 分钟 |     8,000 |   240,000 |
| 1,000  | 15 分钟 |    32,000 |   960,000 |

若按相同分布每日运行 24 小时，各值乘三；首轮加载、睡眠恢复、手动刷新、店铺同步和失败重试另计，不通过集中补请求伪装全天监控。

- **SP-API Pricing**：每批最多 20 个；只有同一合法请求分组及实际支持批量时，才可按 `ceil(该组对象数/20) × 轮数` 算请求量。默认 0.033 请求/秒约每 30 秒一批，1,000 个对象一轮 50 批约需 25 分钟，默认额度下不能承诺完整 15 分钟更新；还未计延迟与其他调用。[A2] Catalog 默认账号/应用 2 请求/秒，另有应用级限制，不适用于 Pricing。[A15]
- Amazon 取消了拟议的第三方开发者 SP-API 用量费和年费。[A16] 现有卖家计划价格与店铺请求分开核算，见[美国站调用预算](amazon-us-sp-api.md#只用现有账号的调用预算)。
- **eBay**：Browse 非 getItems 方法合计默认 5,000/日，getItems 另列 5,000/日；若按一商品一次详情请求，两个 1,000 对象情景均超前者默认日额。Sell Inventory 默认 200 万/日，Fulfillment Order 10 万/日，Finances 1.5 万/日，Analytics 的 traffic/seller standards 为 100/日、customer_service_metric 400/日，不能混用配额。超出默认额度须通过 Application Growth Check。[E10] · [E13] 加入开发者计划免费不等于所有生产用途和额度免费。[E11]
- **Walmart US**：Pricing Insights 默认 2/分钟，Item Search 200/分钟（SPEC 格式另限 1,000/日），旧库存读取 200/分钟、WFS 库存读取 100/分钟，按卖家及直连/服务商分配。分页、批量和突发限制独立测算。[W9] API 协议保留按 Pricing Exhibit/另行通知计费的条款，公开资料没有可据以承诺的具体单价。[W7]
- **Keepa**：基本 Product 请求通常每 ASIN 1 token，因此仅基础字段时四档约为 24,000/96,000/240,000/960,000 token/月。强制刷新、Buy Box、评分、库存与 offers 改变成本；offers 按找到的报价页计费且替代基础计费，不能统一写成“每次 HTTP 请求 1 token”。[K2] 月付预付订阅按每分钟 token 生成量限流，未用 token 60 分钟过期；不能只比较整月总量，还要检查运行期间速率和启动突发。套餐实际金额在账号页面确认，文档中的金额示例不当报价。[K3]

以 Keepa 单站基础 Product 为例，假设每批 100 个 ASIN、每个消耗 1 token。按上表顺序，每月分别需 240、960、2,400、9,600 次 HTTP，运行期间平均每分钟约需 1.67、6.67、16.67、66.67 token。

最后一档每轮要 1,000 token。按[计量说明][K3]的 60 token/分钟举例，满额启动有 3,600 token，之后 31 个间隔各补 900 个。至第 32 轮开始时累计最多供给 `3,600 + 31 × 900 = 31,500` 个，少于按时发起全部 32 轮所需的 32,000 个。按[报价页计费][K2]时，若每个商品每轮都实际刷新并找到两页报价，则每个消耗 `2 × 6 = 12` token，替代基础 1 token。缓存命中、失败及附加字段按实际规则另算，未据此选择套餐。

### #47 候选路线的 HTTP 请求测算（历史方案）

观察量不等于 HTTP 请求数。下表只算 #47 范围内 eBay、Walmart 两条候选路线在“每天 8 小时、每月 30 天”下的稳定轮询请求，前提是每个对象已映射到确定的 item ID 或 UPC/GTIN。每天轮数 = 8 × 60 / 间隔分钟数（60 分钟 8 轮，15 分钟 32 轮）。

| 对象数 × 间隔   | eBay `getItems`（每次 20 个） | eBay `getItem`（每次 1 个） | Walmart Item Search（每次 1 个标识） |
| --------------- | ----------------------------: | --------------------------: | -----------------------------------: |
| 100 × 60 分钟   |               40/日，1,200/月 |           800/日，24,000/月 |                    800/日，24,000/月 |
| 100 × 15 分钟   |              160/日，4,800/月 |         3,200/日，96,000/月 |                  3,200/日，96,000/月 |
| 1,000 × 60 分钟 |             400/日，12,000/月 |        8,000/日，240,000/月 |                 8,000/日，240,000/月 |
| 1,000 × 15 分钟 |           1,600/日，48,000/月 |       32,000/日，960,000/月 |                32,000/日，960,000/月 |

- **eBay `getItems`**：四档都低于 getItems 默认 5,000/日，但该方法仅对选定合作方开放，普通开发者账号不能按此列规划。[E10] · [E12]
- **eBay `getItem`**：与搜索等方法共用 5,000/日。100 对象两档可容纳（15 分钟档剩约 1,800/日给搜索和重试）；1,000 对象两档超出默认额度，需 Application Growth Check 提额且不保证获批。
- **Walmart Item Search**：按 200/分钟，1,000 对象一轮约 5 分钟，100 对象一轮约 30 秒，四档在速率上可行；若用 SPEC 格式（1,000/日），只有 100 × 60 分钟一档可行。一个 UPC 可能匹配多个商品，需要按 itemId 过滤；默认格式的价格是否等于当前成交价、何时更新，文档未说明，须实测。[W2] · [W9]
- 按站点、授权与配送口径分组后分别向上取整。例如 100 个对象分为 21 和 79 两组，每轮 `getItems` 要 2 + 4 = 6 次，小时档每月 1,440 次。若每日额外启动刷新一轮、搜索翻 2 页、重试 1 次，每月增加 180 次批量请求和 60 次搜索，另加 30 次对应操作的重试。店铺调用按各自接口另算。

### 各路线的公开资料结论（2026-12-27）

**本轮没有路线通过生产验证。** 所有平台的生产、沙箱及付费业务请求均为 0。“不可用”仅指表中指定站点、方法或用途，“待确认”包括未获批、样本不足或用途许可未明确。`wontfix` 是项目取舍，不能推导出平台不具备该能力。

| 站点与用途                               | 结论   | 已核实的接口、权限与配额                                                                                                                                                                | 仍缺的证据                                                                                |
| ---------------------------------------- | ------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| Amazon US 自有商品与库存（#48）          | 待确认 | 私有自授权候选，Sellers v1、Listings Items 2021-08-01、FBA Inventory v1 共同可选 Product Listing。                                                                                      | 主用户准入、桌面令牌、在售商品、既有刊登覆盖、库存及撤权删除。                            |
| Amazon US 订单（#49）                    | 待确认 | Orders 2026-01-01，按创建或更新时间查询，美国站不返回超过两年的订单。                                                                                                                   | 非身份字段实际响应、数据分类与保留、跨页增量、退款及状态更正。                            |
| Amazon US 经营报表（#50）                | 待确认 | Reports 2021-06-30，销售与流量报告列出 Brand Analytics。                                                                                                                                | 角色、生成延迟、失败恢复、同期间后台对账和加密处理。                                      |
| eBay US 公开监价（#47 已关闭）           | 待确认 | [Browse v1.20.4][E12]。`getItem` 用应用令牌，`getItems` 另需 `buy.item.bulk`，两类各有 5,000 次/日的默认额度，单条详情与搜索等共享。[E10]                                               | 须申请 Buy 生产资格与额外许可。批量方法返回字段不含完整卖家与成色，不能替代逐个详情核对。 |
| eBay US 自有刊登、订单、流量             | 待确认 | 卖家 OAuth。按用途选 [Inventory 1.18.5][E14]、[Fulfillment v1.20.7][E15]、[Analytics 1.3.2][E16] 的 `sell.inventory.readonly`、`sell.fulfillment.readonly`、`sell.analytics.readonly`。 | 既有刊登路径、实际授权、数据延迟、导出、撤权和[删除通知](#桌面授权)。                     |
| Walmart US 指定卖家监价（#47 已关闭）    | 待确认 | v3 Item Search 只返回已发布目录项，缺货或发布限制均可能导致无结果。Pricing Insights 针对本店 SKU。[W1] · [W2]                                                                           | 未确认指定卖家报价、历史使用许可、源时间及缺货原因。                                      |
| Walmart US 自有店铺                      | 待确认 | 直连或获批服务商。v3 商品 300/分钟（带查询参数 60），按 SKU 和仓库查库存 200/分钟，全部订单 5,000/分钟，查报告状态与取下载链接各 20/小时。[W9]                                          | 店铺、角色、订单增量、实际报表期间与延迟、保存条件和费用。                                |
| Walmart Global（CA、MX、CL）自有店铺     | 待确认 | v3 商品各 300/分钟、单 SKU 分仓库存各 200/分钟、全部订单各 60/分钟。三站的 Item Search 和多商品全仓库存均标 NA。[W12]                                                                   | 各站授权、变更捕获、时效、当地合同和费用。不能套用美国配额。                              |
| Walmart Global（CA、MX、CL）商品表现报表 | 不可用 | [报告版本表][W14]将 `ITEM_PERFORMANCE` v1–v3 限于 US。Global 可申请的 `ITEM` v1 是另一报告。                                                                                            | 缺三站等价经营指标来源。报告状态和下载接口有额度不代表支持该报告类型。                    |
| Amazon 竞品，未经单独批准的 Creators API | 不可用 | 现有政策限制价格跟踪、卖家工具及客户端缓存。[A6]                                                                                                                                        | 仅限此来源和用途，不替 #72 选择数据源。                                                   |
| Keepa、卖家精灵与 SP-API 同用            | 待确认 | 技术能力和计量方式见上文。                                                                                                                                                              | 缺针对实际产品的数据来源、合同与 AUP 兼容性证据。                                         |

### 跨平台样本与接口差异

2026-12-27 逐一 GET eBay 四份公开 OpenAPI JSON 和两页发布记录，均返回 HTTP 200。另核对 eBay 公开示例和 Walmart 官方文档。以下只记录字段、公开数字和差异，不保存身份资料或响应原件。Amazon US 见[首发样本](amazon-us-sp-api.md#公开样本核对)和[请求预算](amazon-us-sp-api.md#只用现有账号的调用预算)。

**eBay US**

上表采用下载模型的 `info.version`。对照 [Buy 发布记录][E19]与 [Sell 发布记录][E20]，模型和发布记录存在版本差异。复测时按操作核对真实响应。

| 接口               | 模型版本 | 发布记录中的版本与日期 | 核对结果                                                                                                       |
| ------------------ | -------- | ---------------------- | -------------------------------------------------------------------------------------------------------------- |
| [Browse][E12]      | v1.20.4  | 1.20.6，2026-12-18     | 发布记录列出 `endedTime` 和 `eligibleForExtendedBidding`，下载的 `Item` 模型未列这两项。不能据此判断实际返回。 |
| [Inventory][E14]   | 1.18.5   | 1.18.8，2026-08-24     | 新增服饰鞋类尺码校验错误，仍须单独核对既有刊登覆盖。                                                           |
| [Fulfillment][E15] | v1.20.7  | 1.20.07，2026-10-21    | 两处版本写法不同。该条更新涉及同一订单的多次发货，不能据此推断退款字段有变化。                                 |
| [Analytics][E16]   | 1.3.2    | 1.3.2，2024-02-14      | 版本一致。按站点核对流量报告的日期范围和时区。                                                                 |

- **过期样本。** [Browse 旧版附录][E21]首个 `Get Item by Legacy Id` 示例含变体和卖家字段，成色为全新，商品价 311.50 USD。目的地均为美国、数量均为 1，三种配送方式的运费分别为 0、5、20 USD。示例标记 `IN_STOCK`，但 `itemEndDate` 早在 2017-04-05。不能据此认定当前有货、统一免运费或计算含税优惠到手价。该历史片段只用于检查旧数据的处理。
- [Browse][E12] 的 `getItem` 按变体 `itemId` 核对卖家、成色、币种和商品价。用 `X-EBAY-C-ENDUSERCTX` 指定配送国家和邮编，再核对运费估算与税项。`availableCoupons` 仅覆盖商品券。库存估计须结合 `itemEndDate` 看，售出导致的数量变化不一定改变 `sellerItemRevision`，不能把它当作更新时间。批量 `getItems` 以方法说明的返回字段子集为准。
- [ActiveInventoryReport 的 Basic Call 示例][E18]首条为 50.00 USD、数量 6，有刊登标识但 SKU 为空。字段说明将多变体价格放在 `Variations.Variation` 下。若以后恢复评估，先按刊登标识及变体核对在售清单，再与库存和报价比对。不能单靠 SKU 去重，也不能由在售清单推断停售历史。
- [Sell Fulfillment][E15] 的 `getOrders` 无筛选默认查近 90 天，明确筛选才可回看至两年。按[发布说明 1.19.19][E5]，超过 90 天的订单会遮蔽部分礼品相关个人信息。按 `lastmodifieddate` 筛选，核对 `lastModifiedDate` 和 `paymentSummary.refunds`。列表的 `cancelStatus.cancelRequests` 固定为空，取消请求明细要单查 `getOrder` 并另计次数。空数组不足以证明没有取消请求。
- [Inventory][E14] 的 `getInventoryItems` 默认每页 25 条，上限 200，报价按 SKU 另查 `getOffers`。同一 SKU 可有拍卖和固定价两种报价。[Fulfillment][E15] 的订单列表默认每页 50 单，上限 200。库存的 `offset` 文档按页号描述，订单按跳过条数描述，不共用翻页算法。[Analytics][E16] 的 `getTrafficReport` 按日或刊登汇总，单窗最多 90 天，最早起点为 730 天前，数据时效看 `lastUpdatedDate`。

**Walmart US 与 Global**

- 2026-12-15 直接 GET Walmart US 的 Item Search 参考页返回 403 后已停止该路径，本轮未重试。沿用 2026-12-02 记录的返回字段，仍未验证指定卖家监价。[W2]
- [US 全部订单][W3]只查最近 180 天，单次查询最多覆盖 10,000 单。页面请求示例传 `limit=100`，响应示例却是 `limit=10`、`totalCount=31` 且有 `nextCursor`。示例中替换单首行商品款 10 USD、税 0.80 USD，另有已取消的零金额行。不能据此证明连续分页或同单退款。游标可能带账号信息，不记录原值。
- [Global 全部订单][W13]的 `GET /v3/orders` 要指定 `WM_MARKET` 和 `WM_GLOBAL_VERSION=3.1`。CA、CL 分页上限各 200，MX 为 100。默认按创建时间查 CA、CL 近 7 天和 MX 近 30 天，最长历史待核。`lastModifiedStartDate` 与 `lastModifiedEndDate` 仅列 US、CA，MX、CL 暂无同等增量依据。
- [US 商品表现报告][W4] v3 最多回看两年，按日、周、月、季聚合时单窗分别不超过 15 天、7 周、15 个月、4 季度。非整周、月、季可返回不完整期间。受理示例仅为 `RECEIVED`，待 `READY` 才下载，`ERROR` 停止，404 核对任务是否过期，429 有界退避。实际生成耗时和重试未测。

若重新启动非首发市场，先逐站核准入、用途与留存，再按刊登和库存、订单、经营报表分别验收。公开监价另核许可。

### 2026-12-02 复核记录

只复核了容易变化的配额、授权和字段说明；未列出的条目沿用 2026-10-04 的阅读结果。

| 条目                                                                                     | 结果                                                                                                                   |
| ---------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------- |
| SP-API 费用取消 [A16]、私有开发者需 Professional 账号 [A8]、PA-API 5 弃用 [A12]          | 未变。                                                                                                                 |
| SP-API Pricing 批量与速率 [A2]、Catalog 速率 [A15]、Orders 迁移 [A14]、销售流量报表 [A5] | 未复核：`developer-docs.amazon` 返回人机验证页，按规则不绕过，沿用首轮结果。                                           |
| eBay 默认调用额度 [E10]                                                                  | 未变；页面已迁到新地址，Buy 与 Sell 分页列出，并注明 Buy API 需额外许可。补充 Finances、customer_service_metric 额度。 |
| eBay `getItems` [E12]                                                                    | 新增：每次最多 20 个 item ID，Limited Release，仅选定合作方。                                                          |
| eBay Buy 准入 [E2]、Browse 支持站点 [E3]                                                 | 未变。                                                                                                                 |
| eBay 订单回看窗口 [E5]                                                                   | 确认两年（1.19.19 起），消除首轮的 90 天/两年分歧。                                                                    |
| eBay API License [E8]                                                                    | 未复核：页面返回 403。                                                                                                 |
| Walmart 速率 [W9]、Item Search [W2]、Pricing Insights [W1]、Global [W5]                  | 未变；补充 Item Search 查询方式与字段、WFS 库存读取 100/分钟。                                                         |
| Walmart 授权 [W6]                                                                        | 有变化：Delegated Access 已弃用，现有密钥 2027-04-30 后失效。                                                          |
| Keepa 计费与 Product 请求 [K2] · [K3]                                                    | 未变；套餐价格页无可读内容，费用仍为未知。                                                                             |

最终费用表应分别列固定订阅、按条/按 token 用量、生产许可、刷新/重试和可能的配套服务费用；本次无法获得的报价标记未知，不填写猜测金额。付费或升级须另行获得用户授权。

## 路线取舍与失败行为

| 路线              | 优点                                     | 持续成本与采用条件                                                                                                       |
| ----------------- | ---------------------------------------- | ------------------------------------------------------------------------------------------------------------------------ |
| 平台官方 API      | 结构化、授权边界明确，适合自有业务数据   | 准入/角色、接口升级、限流及许可管理；竞品覆盖和历史许可单独验证。                                                        |
| 第三方数据 API    | 可能提供历史与跨页面整理，减少自维护解析 | 订阅与 token、字段/站点覆盖、时效、供应商合同和平台政策兼容性；服务商声称可采集不等于平台授权。                          |
| 直接网页采集      | 可读取获准页面中存在的信息               | 页面/地区/变体变化、动态渲染、验证码、封禁、缺失价格和运维成本；需先获准、限速并识别挑战页。没有本次成功率或稳定性实验。 |
| 人工材料/平台导出 | 可作为接口未获批时的后续替代方案         | 来源、时间、使用权和字段映射仍需记录；不提供持续监控。本次不增加第七条导入任务。                                         |

检测到登录、验证码、403 或挑战页面时标记不可访问，不把页面当商品数据，不升级为代理池/指纹伪装/账号轮换。401/授权失效进入重授权状态；429 遵循 Retry-After/额度退避；超时和 5xx 有界重试。取消后停止后续请求，迟到响应不得覆盖新任务，局部失败保留其他成功结果。

保存快照时区分平台、站点、商品/变体、卖家、成色、币种、税费、运费、数量单位、地区/优惠条件、采集时间与源更新时间；未知保持未知，缺货/下架/抓取失败不能记作零元。观察形成的历史和供应商提供的既有历史分别标记；跨币种/条件不同的价格不作未经说明的排名。保存期限、撤权删除和历史展示规则由该来源许可决定，不能统一设为永久缓存。

## 后续验证与拆单

首发按商品与库存、订单和经营报表分别记录通过、不可用或待确认。仅对已通过的路线补入功能单的账号类型、授权、字段、同步频率和窗口、保留期限及预算。前置 Issue 关闭不自动解锁下游。

验证时记录实际账号身份和资格、生产权限、公开或脱敏样本、许可依据、首发国家及字段、保留期限、历史回看窗口、实测来源时间和延迟、接口预算和可接受费用。

首发功能单分别覆盖自有商品/价格/库存、订单、经营报表的界面→明确 Rust 业务 IPC→本地持久化路径；不暴露任意 SQL、路径或网络代理。订单按店铺/站点/外部 ID 幂等保存，报表按任务状态处理异步失败与重试；平台同步数据不自动改本方报价/订单或向外写价格。

验收包含离线、无效/撤销授权、限流、超时、缺失与陈旧字段、局部失败、取消、变体/卖家误配、币种/税运口径、分页、重复同步、状态更正、重启和休眠恢复。数据库验证事务迁移、保留既有数据及高版本拒绝降级；UI 验证明暗主题、900 × 600 和键盘。Windows/macOS 桌面与真实选定服务的结果分别记录，mock 或浏览器预览不替代生产接口与桌面证据。

## 一手来源

下列链接是本次研究依据；网页读取或引用不表示目标账号已获生产使用许可。页面内容会变化，实施时须重新核对相关版本和合同。

[A1]: https://developer-docs.amazon/sp-api/docs/catalog-items-api
[A2]: https://developer-docs.amazon/sp-api/lang-en_US/reference/getcompetitivesummary
[A3]: https://developer-docs.amazon/sp-api/lang-en_en/docs/retrieve-featured-offers-batch-asins
[A4]: https://developer-docs.amazon/sp-api/docs/orders-api
[A5]: https://developer-docs.amazon/sp-api/docs/report-type-values-analytics
[A6]: https://affiliate-program.amazon.com/help/operating/policies
[A7]: https://sellercentral.amazon.com/solution-provider/policy?policyType=AUP&locale=en_US
[A8]: https://developer.amazonservices.com/start/getting-started-for-private-developers
[A9]: https://developer-docs.amazon/sp-api/docs/customer-feedback-api
[A10]: https://developer-docs.amazon.com/sp-api/docs/notification-type-values
[A11]: https://developer-docs.amazon/sp-api/docs/marketplace-ids
[A12]: https://affiliate-program.amazon.com/creatorsapi/docs/en-us/paapiv5-deprecation
[A13]: https://sellercentral.amazon.com/solution-provider/policy?policyType=DPP&locale=en_US
[A14]: https://developer-docs.amazon/sp-api/docs/orders-api-migration-guide
[A15]: https://developer-docs.amazon/sp-api/docs/catalog-items-api-rate-limits
[A16]: https://developer.amazonservices.com/cancellation-of-sp-api-fees
[S1]: https://www.sellersprite.com/v3/knowledge/feature/mcp-faq
[S2]: https://cn.sellersprite.com/v3/knowledge/feature/faq-for-cs
[S3]: https://www.sellersprite.com/en/help/terms
[K1]: https://keepa.com/api-docs/
[K2]: https://keepa.com/api-docs/product.html
[K3]: https://keepa.com/api-docs/plans-tokens.html
[E1]: https://developer.ebay.com/api-docs/buy/api-browse.html
[E2]: https://developer.ebay.com/api-docs/buy/static/buy-requirements.html
[E3]: https://www.developer.ebay.com/api-docs/buy/static/ref-marketplace-supported.html
[E4]: https://developer.ebay.com/develop/guides/sell/listing-management
[E5]: https://www.developer.ebay.com/api-docs/sell/fulfillment/static/release-notes.html
[E6]: https://developer.ebay.com/api-docs/sell/analytics/static/overview.html
[E7]: https://developer.ebay.com/api-docs/sell/static/finances/finances-landing.html
[E8]: https://developer.ebay.com/join/api-license-agreement
[E9]: https://www.ebay.com/help/policies/member-behavior-policies/user-agreement?id=4259
[E10]: https://developer.ebay.com/develop/api/buy/api_call_limits
[E11]: https://developer.ebay.com/
[E12]: https://developer.ebay.com/api-docs/master/buy/browse/openapi/3/buy_browse_v1_oas3.json
[E13]: https://developer.ebay.com/develop/api/sell/api_call_limits
[E14]: https://developer.ebay.com/api-docs/master/sell/inventory/openapi/3/sell_inventory_v1_oas3.json
[E15]: https://developer.ebay.com/api-docs/master/sell/fulfillment/openapi/3/sell_fulfillment_v1_oas3.json
[E16]: https://developer.ebay.com/api-docs/master/sell/analytics/openapi/3/sell_analytics_v1_oas3.json
[E17]: https://developer.ebay.com/develop/guides/buy/marketplace-user-account-deletion
[E18]: https://developer.ebay.com/devzone/merchant-data/CallRef/ActiveInventoryReport.html
[E19]: https://developer.ebay.com/develop/api/buy/release_notes
[E20]: https://developer.ebay.com/develop/api/sell/release_notes
[E21]: https://developer.ebay.com/devzone/rest-shared/browse-beta-5.0-appendix.html
[W1]: https://developer.walmart.com/us-marketplace/docs/get-pricing-insights
[W2]: https://developer.walmart.com/us-marketplace/reference/getsearchresult
[W3]: https://developer.walmart.com/us-marketplace/docs/get-all-orders
[W4]: https://developer.walmart.com/us-marketplace/docs/request-an-item-performance-report
[W5]: https://developer.walmart.com/global-marketplace/docs/global-marketplace-apis
[W6]: https://developer.walmart.com/us-marketplace/docs/authentication-authorization
[W7]: https://developer.walmart.com/us-marketplace/page/terms-and-conditions
[W8]: https://www.walmart.com/help/article/walmart-com-terms-of-use/3b75080af40340d6bbd596f116fae5a0
[W9]: https://developer.walmart.com/us-marketplace/docs/rate-limiting
[R1]: https://www.rfc-editor.org/rfc/rfc9309.html
[R2]: https://www.rfc-editor.org/rfc/rfc8252.html
[W10]: https://developer.walmart.com/us-marketplace/reference/getallitems
[W11]: https://developer.walmart.com/us-marketplace/docs/retrieve-inventory-data
[W12]: https://developer.walmart.com/global-marketplace/docs/rate-limiting
[W13]: https://developer.walmart.com/global-marketplace/reference/getallorders
[W14]: https://developer.walmart.com/global-marketplace/reference/generatereport
