<div align="center">
  <img src="./docs/assets/tradequill-brand-mark.svg" width="132" alt="TradeQuill logo">

  <h1>TradeQuill</h1>

  <p>
    A local-first desktop workspace for individual foreign trade professionals on Windows and macOS.<br>
    Organize customer records, business follow-ups, and local data in one place.
  </p>

  <p>
    <a href="#current-scope">Scope</a> ·
    <a href="#development-environment">Quick start</a> ·
    <a href="#project-structure">Structure</a> ·
    <a href="#local-data">Local data</a> ·
    <a href="#security-and-extension-boundaries">Security</a> ·
    <a href="DESIGN.md">Design</a> ·
    <a href="CONTRIBUTING.md">Contributing</a> ·
    <a href="CHANGELOG.md">Changelog</a> ·
    <a href="#license">License</a>
  </p>

  <p>
    <a href="LICENSE"><img src="https://img.shields.io/badge/LICENSE-APACHE%202.0-06b6d4?style=for-the-badge&amp;labelColor=525252" alt="License: Apache 2.0"></a>
    <img src="https://img.shields.io/badge/VERSION-0.3.0-0284c7?style=for-the-badge&amp;labelColor=525252" alt="Version: 0.3.0">
    <img src="https://img.shields.io/badge/STATUS-IN%20DEVELOPMENT-16a34a?style=for-the-badge&amp;labelColor=525252" alt="Status: In development">
  </p>
  <p>
    <img src="https://img.shields.io/badge/DESKTOP-macOS%20%7C%20Windows-a3aab8?style=for-the-badge&amp;labelColor=525252" alt="Desktop platforms: macOS and Windows">
    <img src="https://img.shields.io/badge/STACK-Tauri%20%7C%20React-06b6d4?style=for-the-badge&amp;labelColor=525252" alt="Stack: Tauri and React">
    <img src="https://img.shields.io/badge/DATA-Local%20%7C%20SQLite-6366f1?style=for-the-badge&amp;labelColor=525252" alt="Data: Local SQLite">
  </p>

  <p>
    <a href="README.md"><code>简体中文</code></a> · <strong>English</strong>
  </p>
</div>

## Current scope

[Download v0.3.0](https://github.com/Bald-M/TradeQuill/releases/tag/v0.3.0) · [Changelog](CHANGELOG.md) · [Validation records](docs/validation.md)

### Local business workflows

TradeQuill keeps customer records, inquiries with four-dimensional filtering, quote and sample histories, a follow-up calendar, and lists of today's and overdue tasks. The app checks daily reminders while running and displays guidance when system notifications are off or their status is unknown. Background reminders stop when the app exits. See the [customer workflow](docs/customer-workflow.md).

The [product catalog and knowledge library](docs/catalog-workflow.md) support product specifications, MOQ, lead time, text and FAQ entries, previewed TXT, Markdown and text-based PDF imports, local search and version history. Suppliers, structured quotations and PDFs, orders, costs, profit and period reports share the catalog. See the [commerce workflow](docs/commerce-workflow.md).

Data management lets you create, verify and restore full backups. Create and verify a backup before upgrading. Personal business records stay on this device without automatic synchronization. No database server is required. The app uses no telemetry or remote fonts. CSV and Excel import and export for business records such as customers and orders remain unavailable.

### Optional AI and public search

Use [Settings](docs/ai-settings.md) to configure DeepSeek, ChatGPT (OpenAI) or Claude (Anthropic), select a model and test the connection. Enable Brave Search separately. Its connection test sends a fixed public query without opening result pages. Services are off by default. Credentials stay in the operating system's credential store. External providers may charge for requests. Settings shows this month's usage by model and estimates the cost from the prices you enter. The provider's bill is authoritative. Set an optional monthly cap to block new requests that the remaining budget cannot cover.

- [Lead discovery](docs/lead-search.md) builds editable queries from a product, country and buyer type. A model can help structure the criteria. Review the query before searching. Group results by website, check for existing customers and confirm company names before adding leads to the local pool.
- [Lead evaluation](docs/lead-evaluation.md) shows fit and evidence quality separately using sources you verify and add. A model can suggest points to verify with exact excerpts. You review the lead, set its priority and confirm conversion to a customer.
- [Knowledge answers](docs/knowledge-answers.md) support local research and manual drafting. Review and send selected passages for an optional model preview, then edit and save locally. Each factual excerpt cites a selected passage. Review model explanations and suggested discrepancies manually.
- [Competitor comparisons](docs/competitor-analysis.md) record sources per cell. TradeQuill determines whether prices are comparable. A model can draft cited differences from saved cells. Search results for leads and competitors are temporary and cannot serve as evidence. Enable [page reading](docs/validation/issue25-page-reading.md) separately to fetch one public HTTPS page at a specified URL and quote the original text. The request excludes reports, customer data, cookies and credentials.
- [Conversation analysis](docs/conversation-analysis.md) uses the conversation, context and optional inquiry you approve for sending. Customer requests and confirmed terms quote only the conversation or the submitted inquiry. Open questions are listed separately. The app does not save a separate analysis record. [AI chat](docs/ai-settings.md#ai-对话的数据流) supports streaming, stopping, regenerating and copying replies. By default, requests include only your input and the current conversation history. Chat history is stored locally. After you [attach a task or candidate](docs/ai-settings.md#附带任务或候选), the app’s own tools look up data and run the estimates. Numbers that match the platform’s data link to their source, and unmatched numbers are marked “未核实” (unverified).

Full live Brave lead conversion, selected service failure and offline scenarios, and the Windows user interface for knowledge answers and competitor comparisons still need dedicated validation (#128, #129, #130).

### Selection tasks and external agents

The Amazon operations [task board](docs/amazon-ops-storage.md) lets you create, assign, filter, pause and rerun tasks and inspect status, exceptions and the latest update. Status changes are logged locally for auditing. New tasks start unclaimed. Connected agents can follow the task instructions up to human review. Real-time team synchronization is pending.

On the same page, [流程任务 (Workflow tasks)](docs/workflow-events.md) turns events into tasks by rule and shows which event each task came from. Once both the images and the copy are done, the app creates one summary task. Until then it lists what is blocking it. Delivering the same event again never creates duplicate tasks. If the app closes before it finishes processing an event, it continues the next time you open it. Only synthetic samples can be replayed for now. No real schedule or message source is connected.

Open [选品简化表 (Shortlist)](docs/validation/issue67.md) for a task with candidates. Compare off-peak and peak costs for the planned shipping date and try a different freight channel or daily sales target. Select a number to inspect its sources and rule versions. Expired quotes are highlighted in yellow. Select “未计算” to find out what is missing. Review each P2 risk and record a reason for any manual override. A pending P2 decision or a request for more information blocks reporting.

When a task reaches review, TradeQuill generates a [选品报告 (Selection report)](docs/selection-report.md) for each candidate the risk rules have not excluded. It covers the product, costs, demand and competition, lifecycle, patents and reviews. TradeQuill calculates the figures. Select one to inspect its source, or compare two versions. Reviewers add their own ratings and comments. Reviewer names are self-declared and stay on this device. The owner then keeps, drops or defers the candidate. Keeping one creates a checklist to complete before finalizing. The owner then picks three to seven benchmark competitors in the report and finalizes the candidate. TradeQuill also checks the first-order plan saved on the Replenishment page, and refuses if there is no plan, the plan is out of date, or it exceeds the capital limit.

The [logistics rate library](docs/logistics-rates.md) accepts freight quotes from Excel, images, PDFs and pasted text. It also stores FBA fulfillment and monthly storage fees. Originals stay in the local database. Only the designated owner can confirm a draft for use in cost estimates. A model can also [turn the extracted text into drafts](docs/logistics-rates.md#用模型识别报价). The app saves them only if every number and date appears in that text. Until team accounts are available, permission to confirm drafts is tied to the current OS account’s credential store. Preview the impact by shipping date and recalculate affected candidates while keeping earlier estimates.

Open [商品档案 (Product archive)](docs/product-archive.md) to record team products as styles and variants. Link factory article numbers, store SKUs and optional ASINs and FNSKUs to a variant and keep the source and effective dates of each link. A first product can be recorded before it has an ASIN. A SKU already in use in the same store is rejected, while the same SKU in another store stays separate. Look up which variant a code referred to on a given date. If nothing matches, review the candidates and the reason for each, then choose one yourself. Records stay on this device. The archive does not read or change personal products and suppliers or connect to an Amazon store.

The [补货计划 (Replenishment)](docs/first-batch-plan.md) page currently covers only the first order. Ongoing replenishment is not implemented yet. Pick a candidate that has not been finalized to compare shipping the order in one to four batches, based on evidence, confirmed quotes and parameters. The page shows units, freight channel and latest ship date for each batch, the full unit cost, a chart of the capital tied up over time, any reasons the order cannot be finalized, and a comparison with shipping everything at once. You can change the quantity, minimum order, production days, deposit share, ad cost and daily sales, or leave them blank to use the defaults. Trials are not recorded. Saved plans keep the evidence and parameter versions they used. The capital limit and other rules are stored as dated parameters, and there is no screen for editing them yet. The limit defaults to CNY 50,000. How it relates to the company’s CNY 70,000 risk limit is still undecided. Results have not been checked against real quotes.

Open “Agent 与数据源” (Agents & data sources) to register Claude Code, Codex or DeepSeek Harness and copy client configurations. The local MCP service listens only on `127.0.0.1`. Check your identity with `whoami`. Depending on permissions, agents can claim product selection tasks, inspect evidence, summarize metrics, estimate costs and submit draft freight quotes and reports. SellerSprite queries use the cache by default. Save a credential, set daily and monthly limits, and enable online queries to allow agents with a valid task lease to request US marketplace data on cache misses. Once enabled, even read-only agents with a valid lease can consume quota. The page shows usage by agent and the remaining budget on this device. See [agent access](docs/agent-access.md), [tools and task instructions](docs/agent-tools.md) and [live category validation](docs/validation/issue63.md) in Chinese. The built-in agent in the list is the app’s own identity (#70). Chats with an attached task or candidate use it for read-only tool calls. It can also [work on a product selection task in the background](docs/agent-tools.md#内置-agent-的后台任务) until the task is ready for review, or draft freight quotes from extracted text. Both background jobs require a monthly cost cap.

Cost and selection checks use [published rates and simulated costs](docs/validation/issue59.md) and [two sample products](docs/validation/issue60.md). Real procurement and freight costs and the resulting selection decisions still need manual review (#208, #209). Check estimates against actual quotes and effective dates.

## Development environment

- Node.js 22.12+ (Node.js 22 LTS recommended) and pnpm 11.19.0.
- Rust stable with rustfmt and clippy.
- macOS: Xcode Command Line Tools (`xcode-select --install`).
- Windows: Microsoft C++ Build Tools (Desktop development with C++) and WebView2.
- Native builds on each platform: build Windows installers on Windows and macOS bundles on macOS.
- Cross-platform remote packaging requires an authenticated [GitHub CLI](https://cli.github.com/) (`gh auth login`).

See the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for details.

```sh
pnpm install --frozen-lockfile
pnpm desktop:dev
```

`pnpm dev` is only for previewing the interface during development and explicitly reports that it cannot connect to the desktop database. The product is a Tauri desktop application, not a deployed website.

## Common commands

```sh
pnpm typecheck
pnpm format:check
pnpm build
cargo fmt --manifest-path src-tauri/Cargo.toml --check
pnpm check:rust
pnpm desktop:build
pnpm desktop:build:all
```

`pnpm desktop:build` builds for the current platform and writes bundles under `src-tauri/target/release/bundle/` by default. When you pass `--target <target>`, bundles are written under `src-tauri/target/<target>/release/bundle/`. `pnpm desktop:build:all` triggers the [GitHub Actions packaging workflow](.github/workflows/package.yml), which builds Windows x64, macOS Apple Silicon, and macOS Intel packages in parallel. The command waits for completion and downloads every artifact into `release/<run-id>/`. The current branch must already exist on GitHub.

Windows x64 installers (MSI and NSIS) are unsigned. The macOS DMGs for Apple Silicon and Intel use ad-hoc signatures without Developer ID signing or notarization. The configured macOS minimum is 10.14, with 11.0 required on Apple Silicon. We have not tested on macOS 10.14. Verify downloads against `SHA256SUMS.txt` on the release page. There is no automatic updater.

The Tauri Rust core and frontend API are pinned to the 2.11 series; transitive dependencies are recorded in `Cargo.lock`. When upgrading, validate Tauri core/runtime/macros/build/codegen/utils together. Do not delete the lockfile or upgrade just one of these packages in isolation.

To add shadcn components:

```sh
pnpm exec shadcn add input dialog table
```

## Project structure

- `src/App.tsx`: desktop navigation, home screen, business state loading, and settings.
- `src/components/business/`: customer cards, inquiry/quote/sample forms, follow-up lists, and calendar UI.
- `src/components/catalog/`: product records, knowledge import previews, versions, local search, and manual answer drafts.
- `src-tauri/src/catalog.rs`: product/document validation, bounded PDF parsing, managed copies, and versions.
- `src/components/ui/`: shadcn component source code, maintained as needed for the project.
- `src/hooks/`: interface state logic.
- `src/lib/workspace.ts` and `src/lib/business.ts`: typed Tauri IPC boundaries; browser previews do not simulate a successful database connection.
- `src-tauri/src/storage.rs`: application directory, transactional SQLite migrations, business validation, and persistence.
- `src-tauri/src/storage/commerce/`: catalogs, quotation revisions, orders, fixed-point calculations and reports.
- `src-tauri/src/quote_pdf.rs`: offline bilingual PDF generation from saved snapshots.
- `src-tauri/amazon-ops/`: local storage, audit logs and agent tools for Amazon operations.
- `src-tauri/src/lib.rs`: asynchronous desktop commands, with disk operations handled by the blocking task pool.
- `.github/workflows/package.yml`: matrix builds and artifact uploads for Windows/macOS installers.
- `.github/workflows/release.yml`: builds installers, generates checksums and creates a draft release when a version tag is pushed.
- `scripts/build-desktop-all.mjs`: triggers remote packaging, waits for completion, and downloads every artifact.
- `docs/bootstrap.md`: foundation scope and acceptance criteria (in Chinese).

## Local data

Tauri uses the `com.tradequill.desktop` identifier to determine the application data directory. The settings page displays the actual paths:

- macOS: `~/Library/Application Support/com.tradequill.desktop/`.
- Windows: `%APPDATA%/com.tradequill.desktop/`.

The directory contains `tradequill.sqlite3`, `attachments/`, and the `safety-backups/` folder. Before upgrading an existing database, loading a database file, or restoring a backup, the app saves a full, unencrypted `.tqbackup` copy of the previous data. It keeps the newest three copies.

**Before upgrading from v0.2.0 or earlier**, create and verify a full backup in Data management and allow enough free disk space. On first launch, the business database moves to schema 25 (from 21 in v0.2.0 or 16 in v0.1.0) and the agent access database to version 5 (from 3 in v0.2.0 or 1 in v0.1.0). The app stores the pre-upgrade agent database separately in `agent-access-backups/`. The business backup excludes it. Older versions cannot open the upgraded databases. To roll back, quit the app and save a separate copy of the current data directory before using compatible pre-upgrade copies of both databases. Older copies lack records added since the upgrade. Never lower the schema version manually. See [backup and recovery](docs/backup-restore.md).

The business database preserves customers, inquiries, quotes, sample progress, follow-up tasks, and daily reminder records, and includes product records, the lightweight knowledge library, suppliers, quotation versions, orders and cost history, independently saved answers and citations, competitor reports, leads, evaluations, human reviews, model verification briefs and customer links. Explicitly fetched page snapshots and AI chat history are also local. Schema 14 removed stored search results. Backups created before that migration can still contain those results. Schema 16 adds pause and assigned-agent fields to selection tasks. Schema 17 adds original rate documents, rate entries and a reference to the owner credential. Schema 18 adds the six candidate checks, risk flags and manual overrides. [Schemas 19 and 20](docs/adr/0001-sqlite-keys-and-relations.md) introduce local auto-incrementing primary keys and preserve business identifiers. The app checks relationships within each transaction. Schema 21 attributes usage for new online queries to the run that sent the request. Schema 22 adds tables for operations events and the origin of each workflow task. Schema 23 adds stores, factories, styles, variants and code links for the product archive. Schema 24 adds attached tasks, number checks and tool call records to AI chats, along with copies of chat messages attached to tasks. Schema 25 adds selection report versions, reviews, verdicts, checklists and finalization records. The [local operations storage](docs/amazon-ops-storage.md) powers the task board, the logistics rate library, the shortlist, selection reports, the product archive and the replenishment plan.

Original document copies, extracted text, and versions are stored in SQLite; revisions share unchanged content, so metadata edits do not duplicate content storage. Deletion transactionally clears only unreferenced content. See the [content storage and migration rules](docs/knowledge-content-storage.md) (Chinese). Migrations use transactions and `PRAGMA user_version`; data with a schema version newer than the application supports is rejected rather than overwritten or downgraded. Restarting the application does not clear existing data. The database currently has no application-level encryption.

Theme preferences stay in the local WebView's localStorage and are excluded from backups. Business data is accessed in SQLite only through Rust. A full `.tqbackup` archive includes the database and `attachments/`, covering customers, transactions, source documents, versions, and reminder deduplication records. System keychain secrets are excluded. CSV / Excel exports cannot replace a full backup.

In **Data management**:

- **Create backup**: choose a destination outside the application data directory in the native save dialog. The file name, size, schema, and creation time appear after writing and verification succeed. Backups are unencrypted and contain all customer and business information; store them in a trusted location.
- **Verify backup file**: choose a `.tqbackup` to check integrity, its manifest, and database compatibility without replacing local data.
- **Restore from backup**: review the creation time, source platform, schema, and source/current record counts. Explicitly confirming **Replace with this backup** first creates and verifies a safety backup, then replaces the entire local database and attachments without merging. Older schemas migrate in staging; newer schemas are refused with upgrade guidance. Cancelling a picker or the confirmation does not replace data.

Business navigation and editing entry points pause during backup operations. A successful restore reconnects and reloads workspace data without restarting. If that read fails, retry the connection without repeating the restore. Errors preserve native recovery details and the safety backup name when supplied. Settings shows the actual safety backup directory, interrupted-operation notices, and any `.restore-previous/` orphan copy; deleting that copy requires explicit confirmation. The newest three safety backups are kept. Scheduled backups and backup encryption are not provided. See the [implementation spec](docs/backup-restore.md) and [validation record](docs/validation.md) (Chinese) for boundaries, actual platform evidence, and outstanding checks.

To hand data over, the sender first quits TradeQuill completely and then copies `tradequill.sqlite3` to the project root or the NAS, so the copy is never taken mid-write. The receiver uses **Load database file** on the settings page and picks that file. The app first copies the selected file byte for byte into a local staging folder (refusing it if unfinished `-journal`/`-wal` sidecars sit next to it) and runs the integrity, TradeQuill marker, and schema version checks and the migration only on that local copy; SQLite never opens the shared file. It writes and verifies a safety backup of the local data first, then swaps the database and attachments folder in with journaled renames; a failed swap rolls back to the original data. If rollback cannot finish, data access stops until restart recovery. An interrupted swap is rolled back on the next start with a notice. Business navigation is paused while loading and reconnecting; concurrent business commands are asked to retry. Select a database copy outside the application data directory. The selected file is never modified or synchronized automatically; later changes on the other side require loading again.

## Security and extension boundaries

The production CSP permits only local resources and Tauri IPC. The frontend is not granted arbitrary file access or SQL execution permissions. Future business modules should expose capabilities through explicit Rust commands, without allowing arbitrary SQL or arbitrary file path access from the interface.

[Bald-M/TRADEQUILL](https://github.com/Bald-M/TRADEQUILL) runs checks and builds packages for both platforms. Dedicated Windows validation remains open for document imports and PDF handling (#134), the customer and order workflow and shared controls (#135), and recovery under low disk space or interrupted replacement (#136).

## Contributing

See the [contribution guide](CONTRIBUTING.md) (in Chinese) for the development workflow, validation requirements, and bug reporting guidance.

## License

Licensed under the [Apache License 2.0](LICENSE).
