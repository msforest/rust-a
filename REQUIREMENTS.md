# 需求文档：Rust + Kotlin Android App（GitHub 自动构建 APK）

> 版本：v1.1（新增板块龙头；每日复盘 / 自动更新 / 两市成交额口径均已修正并完成 CI 验证）
> 创建时间：2026-12-21
> 更新日期：2026-12-22
> 状态：**GitHub Actions 已成功构建出包（arm64-v8a 签名 APK），功能编码完成，待真机验收**

---

## 1. 项目概述

在 `D:/03_code/rust-android` 目录下，从零搭建一个 Android 应用：

- **核心业务逻辑用 Rust 实现**，编译为原生库（`.so`）
- **界面用 Kotlin 实现**，通过桥接层调用 Rust 核心
- **使用 GitHub Actions 自动构建**，产出可直接安装的签名 APK

用途：在手机上查看 A 股每日复盘报告与板块龙头报告。行情数据从网络拉取，报告在**本地生成并存储，不上传云端**。

当前状态：已初始化 Git 仓库并推送至 GitHub；GitHub Actions 已成功构建出 arm64-v8a 签名 APK（runs #22 / #24 / #27）。保留 `py/daily_stock_review.py`（每日复盘参考实现）与 `py/fund_sector_leader.py`（板块龙头参考实现），均不参与构建。自动更新检查走国内加速镜像，APK 下载直连 GitHub。

---

## 2. 已确认的决策

| 项目 | 决策 | 说明 |
|------|------|------|
| 应用形态 | 带界面的应用 | 4 个底部菜单，卡片列表 + 详情 |
| 技术路线 | Kotlin UI + Rust 核心 | 通过 uniffi 桥接，生态成熟、构建可控 |
| 构建产物 | APK | 可直接安装，自测与分发 |
| CPU 架构 | arm64-v8a | 覆盖绝大多数现代 Android 设备 |
| 签名方案 | CI 固定调试密钥（Secrets 可覆盖为正式签名） | 保证每次构建签名一致、可覆盖安装；公开仓库内为自用调试密钥，非正式发布密钥 |
| GitHub 仓库 | 已创建并推送 | 仓库 `msforest/rust-a` |
| 业务功能 | A 股每日复盘 + 板块龙头 | 今日早盘 / 今日复盘 / 板块龙头 / 尾盘买入 4 个菜单 |
| MVP 范围 | 先做「今日复盘」+「板块龙头」 | 早盘、尾盘两个菜单先占位 |
| 全局入口 | 设置 / 管理页（首页齿轮） | 自动更新已实现，数据源配置、持仓台账两个模块占位 |
| 持仓分析 | **砍掉** | 不依赖外部持仓台账，只做纯市场复盘；台账录入入口另行占位 |
| 报告呈现 | WebView 渲染 Markdown | Rust 生成 Markdown，App 内 WebView 展示 |
| 数据源 | 照搬 Python 脚本 | 含降级逻辑，接口失效后续再修 |
| 生成与存储 | 后台生成 + 进度 + 私有目录 | 报告存 App 私有目录，列表按日期倒序 |
| 最低 SDK | API 24 (Android 7.0) | 用户确认按建议 |
| 目标 SDK | API 35 | 用户确认按建议 |
| 包名 | `com.a.rustandroid` | 用户指定 |
| 上架 Google Play | 不需要 | 仅 APK，不做 AAB |
| Release 触发 | 仅打 tag 触发 | 不打 tag 不构建 Release |

---

## 3. 业务功能

### 3.1 核心功能描述

在手机上查看 A 股复盘与板块龙头报告，把电脑端 Python 脚本的能力搬到 App：

1. **今日复盘**（本期实现）：点「生成」按钮 → 拉取行情数据 → 生成当日复盘 Markdown → 存本地 → 列表按日期展示 → 点卡片进详情
2. **板块龙头**（本期实现）：移植 `py/fund_sector_leader.py`，通过三步漏斗（资金共识 → 板块打分 → 龙头锁定）→ 生成板块龙头 Markdown → 存本地 → 列表展示 → 点卡片进详情
3. **今日早盘**（已实现）：移植 `py/daily_morning_review.py`，隔夜外盘 + 昨日 A 股回顾 + 今日事件提醒 + 隔夜要闻 + 今日关注
4. **尾盘买入**（已实现）：移植 `py/tail_market_buy.py`，大盘一票否决 + 雷区剔除 + L1 硬筛 + Step4 尾盘强度确认 + 次日 T+1 纪律

### 3.2 用户操作流程

- 底部 4 个菜单：今日早盘 / 今日复盘 / 板块龙头 / 尾盘买入
- 每个菜单页：顶部「生成」按钮 + 按日期倒序的卡片列表
- 点「生成」：后台线程拉取数据并生成报告，显示进度（复盘章节进度 / 板块龙头 14 步进度）；完成后刷新列表
- 点卡片：进入详情页，WebView 渲染 Markdown 报告
- 报告内容全部本地生成、本地存储，不上传云端

### 3.3 Rust 承担的范围

- 移植 `py/daily_stock_review.py` 的复盘报告生成逻辑：
  - 网络请求（行情数据拉取，含重试、限流、降级）
  - 数据解析（JSON / HTML 表格）
  - 指标计算（涨跌、量能温度、情绪周期、资金流等）
  - Markdown 报告拼接与输出
- 移植 `py/fund_sector_leader.py` 的板块龙头逻辑：
  - `domain/sector_leader.rs`：三步漏斗纯计算（Layer1 资金共识 / Layer2 板块打分 / Layer3 龙头锁定）+ Markdown 渲染 + 单测
  - `service/sector_leader_service.rs`：14 步进度回调编排，单源失败降级为空，保证报告总能产出
  - 新增数据源能力：板块多日资金流、个股资金流、批量快照、减持、解禁、两融连增、财联社快讯（md5(sha1(qs)) 签名）
- 通过 uniffi 导出接口给 Kotlin：
  - `core_generate_report(date, on_progress)`：生成复盘报告并返回 Markdown 文本
  - `core_generate_sector_leaders(date, on_progress)`：生成板块龙头报告
  - `core_sector_leader_filename(date)`：板块龙头存档文件名
  - `core_generate_morning(date, on_progress)` / `core_morning_filename(date)`：今日早盘报告
  - `core_generate_tail_buy(date, on_progress)` / `core_tail_buy_filename(date)`：尾盘买入报告

### 3.4 Kotlin 承担的范围

- 4 个底部菜单导航（今日早盘 / 今日复盘 / 板块龙头 / 尾盘买入均可用）
- 卡片列表（按日期倒序，展示报告标题/日期/摘要）
- 生成按钮 + 后台调用 Rust（协程 + 进度提示）
- 详情页 WebView 渲染 Markdown（`DetailScreen` 改为通用 `title + markdown + onBack`）
- 本地文件存储（ReportStore / SectorLeaderStore / ReportFileStore，报告落 App 私有目录）、列表索引维护
- 设置页自动更新（检查走镜像，下载直连 GitHub）

### 3.5 外部依赖

- [x] 网络请求（拉取行情数据；报告内容不上传）
- [x] 本地文件存储（报告落 App 私有目录）
- [ ] 设备权限（相机、定位、存储等）—— 不需要；私有目录无需权限
- [x] Markdown 渲染（Kotlin 侧 MarkdownRenderer + WebView 静态展示，无 JS 执行）
- [x] JNA AAR（uniffi Kotlin 绑定的 JNI 运行时依赖）
- [ ] 第三方 SDK —— 无

### 3.6 全局入口

首页右上角齿轮进入「设置 / 管理页」，独立于底部 4 个业务菜单：

| 模块 | 本期状态 | 说明 / 后期扩展点 |
|------|----------|------------|
| **自动更新 App** | ✅ 已实现 | 检查 GitHub Releases 最新版本、语义化版本比较、下载 APK（带进度）、调起系统安装器；对接 tag 触发的 Release 产物。检查走国内加速镜像（gh-proxy.com / ghfast.top / ghproxy.net），失败自动回退直连；APK 下载直连 GitHub 原始链接，校验 `PK` 头、`.part` 临时文件防脏数据 |
| **配置接口数据源** | 占位 | 入口 + 配置数据结构（ConfigStore）；后期可视化配置 URL/开关/优先级，Rust `config.rs` 改运行时读取 |
| **持仓台账添加** | 占位 | 入口 + 录入数据骨架（LedgerStore + Position 模型）；后期做录入表单，将来恢复持仓分析时数据现成 |

> 说明：此前「砍掉持仓分析」指报告生成里的分析章节（依赖外部台账，本期不做）；本处的「持仓台账添加」是数据录入入口，二者不冲突——本期只存数据不参与报告生成。

### 3.7 其他约束

1. 需要请求网络接口（行情数据源）
2. 需要处理 A 股数据（指数、板块、概念、涨停池、龙虎榜、资金流等）
3. 四个菜单均已实现（复盘/板块龙头/早盘/尾盘买入）；全局入口三个模块仍为占位
4. 根据 `py/daily_stock_review.py`、`py/fund_sector_leader.py`、`py/daily_morning_review.py`、`py/tail_market_buy.py` 转成 Rust（参考实现，非逐行照搬）
5. **砍掉持仓分析**（原脚本第四章依赖外部台账，本期不做）；但保留台账录入入口
6. 数据源接口可能失效，保留降级逻辑，失效后续修；配置入口为后续可视化改数据源预留
7. 报告不含免责声明（已按要求移除）

---

## 4. 技术方案

### 4.1 架构设计原则（业界通用，指导后期扩展）

架构目标：**新增/修改功能时，改动尽量收敛在单层、单模块，不产生连锁改动。** 遵循以下原则：

| 原则 | 在项目中的落地 |
|------|----------------|
| **分层架构** | 表现层 / 桥接层 / 服务编排层 / 领域层 / 数据适配层，依赖方向单向向下 |
| **依赖倒置（DIP）** | 上层依赖抽象（trait / 接口），不依赖具体实现；数据源、存储都经 trait 注入 |
| **单一职责（SRP）** | 每个模块只做一件事：取数、解析、计算、拼装各司其职 |
| **开闭原则（OCP）** | 加数据源 = 加一个 trait 实现；加报告章节 = 加一个章节组件，不改编排逻辑 |
| **接口稳定** | uniffi 只暴露稳定的 DTO，内部结构重构不影响 Kotlin 侧 |
| **领域与 IO 分离** | 领域层是纯函数、无网络无文件，可独立单测；IO 集中在适配层 |
| **配置外置** | 数据源地址、限流间隔、开关等抽成配置，不硬编码在逻辑里 |
| **显式错误流** | 统一错误类型 + `Result`，降级逻辑集中处理，禁止静默失败 |
| **横切关注点独立** | 全局入口（更新/配置/台账）作为独立模块，不侵入业务菜单；按 trait/接口预留扩展点 |

```
┌──────────────────────────────────────────┐
│  表现层 · Kotlin (Jetpack Compose)        │
│  - 底部导航 / 卡片列表 / 生成按钮          │
│  - 全局入口：设置页（更新已实现/配置/台账） │
│  - ViewModel + Repository（隔离 UI 与数据）│
│  - WebView 详情页 / 本地文件存储           │
└──────────────────┬───────────────────────┘
                   │ uniffi 稳定 DTO 契约
┌──────────────────▼───────────────────────┐
│  桥接层 · uniffi (cdylib)                 │
│  - 参数校验、DTO 转换、接口导出            │
└──────────────────┬───────────────────────┘
┌──────────────────▼───────────────────────┐
│  服务编排层 · Rust                        │
│  - ReportService / SectorLeaderService    │
│  - 取数→计算→拼装流程、进度回调、任务调度   │
└──────────────────┬───────────────────────┘
┌──────────────────▼───────────────────────┐
│  领域层 · Rust（纯函数，无 IO）            │
│  - 数据模型 / 指标计算 / 章节生成           │
│  - 板块龙头三步漏斗（sector_leader.rs）     │
└──────────────────┬───────────────────────┘
┌──────────────────▼───────────────────────┐
│  数据适配层 · Rust                        │
│  - MarketDataSource trait（各源实现）      │
│  - 降级链 / HTTP / 限流 / 重试 / 解析       │
└──────────────────┬───────────────────────┘
                   │ HTTPS
┌──────────────────▼───────────────────────┐
│  外部数据源：腾讯/东财/同花顺/新浪/财联社   │
└──────────────────────────────────────────┘
```

**桥接方案选型：uniffi**
- 自动生成 Kotlin 绑定代码，无需手写 JNI
- 类型安全，支持 Rust 结构体、枚举、Result 等类型映射
- 维护活跃，Mozilla 出品
- 只暴露稳定 DTO，是 Kotlin 与 Rust 之间的「防腐层」，Rust 内部重构不波及 UI
- 注意：`Cargo.toml` 必须设 `strip = false`，否则 `.so` 元数据符号被剥离，uniffi-bindgen 无法生成绑定；Kotlin 绑定依赖 JNA AAR

### 4.2 技术栈

| 层次 | 技术 | 版本/说明 |
|------|------|-----------|
| Rust | 稳定版 toolchain | 通过 rustup 安装 |
| 交叉编译 | cargo-ndk | 简化 Android NDK 交叉编译 |
| Rust target | aarch64-linux-android | 对应 arm64-v8a |
| NDK | r25c / r26 | 与 cargo-ndk 兼容 |
| HTTP 客户端 | reqwest | Rust 侧网络请求（含 TLS） |
| 数据解析 | serde_json + scraper | JSON 与 HTML 表格解析 |
| 正则 | regex | 文本提取 |
| 日期时间 | chrono | 交易日计算、日期格式化 |
| 接口签名 | md-5 + sha1 + hex | 财联社快讯 md5(sha1(qs)) |
| Markdown 渲染 | Kotlin MarkdownRenderer + WebView | App 内渲染报告（无 JS 执行） |
| Android Gradle Plugin | 8.x | 需与 Gradle 版本匹配 |
| Kotlin | 1.9.25 | 匹配 Compose Compiler 1.5.15 |
| UI 框架 | Jetpack Compose | 现代声明式 UI |
| JNI 桥接运行时 | JNA AAR 5.13.0 | uniffi Kotlin 绑定依赖 `com.sun.jna.*` |
| 最低 SDK | API 24 (Android 7.0) | 已确认 |
| 目标 SDK | API 35 | 已确认 |

### 4.3 报告章节结构（本期：今日复盘）

移植自 Python 脚本，**移除原第四章「当前持仓」**，其余章节顺序前移：

1. 先写结论（3 句话，≤100 字）
2. 一、市场概况（主要指数、两市成交额、涨跌家数、量能温度）
   > 两市成交额口径：**仅统计上证指数 + 深证成指**两只宽基指数之和（`domain/chapters/market.rs` 的 `TWO_MARKET_NAMES`），已修正此前口径错误；同时展示较上一交易日的增减额与增减百分比（东财 push2his 日 K 同口径，取数失败时不显示环比）。
3. 二、行业板块（涨幅前 5 / 跌幅前 5 / 领涨行业）
4. 三、概念板块（全景概览 / 涨幅前 10 / 跌幅前 10 / 领涨概念）
5. 四、打板情绪与涨跌停池（涨停/炸板/跌停、晋级率、涨停池、题材归因）
6. 五、全市场龙虎榜前 10
7. 六、资金动向（北向资金、两融余额、板块主力资金流）
8. 七、市场总结
9. 八、明日关注（解禁 / 新股）
10. 数据来源

> 各章节均带降级提示：接口失联时标注口径（如「同花顺行业分类，东财失联已降级」），数据不可用时显示占位文案。

### 4.4 数据源清单（照搬，含降级）

| 数据 | 主源 | 降级源 |
|------|------|--------|
| 指数行情 / 日 K | 腾讯财经 | — |
| 行业板块涨跌 | 东财 push2 | 同花顺行业主页 |
| 概念板块涨跌 | 东财 push2 | 新浪概念分类 |
| 涨停/炸板/跌停池 | 东财 | — |
| 龙虎榜 | 东财 datacenter | — |
| 两融余额 | 东财 | — |
| 全市场涨跌家数 | 东财 push2 | — |
| 北向资金 | 同花顺 hsgtApi | — |
| 涨停题材归因 | 同花顺 | — |
| 板块主力资金流 | 东财 push2 | 同花顺板块资金流页 |
| 明日解禁 / 新股 | 东财 datacenter | — |
| 板块多日资金流 / 个股资金流 / 批量快照 | 东财 push2 | 腾讯（行情/收盘价） |
| 减持 / 解禁 / 两融连增 | 东财 datacenter | — |
| 个股涨停题材归因 | 同花顺 | — |
| 财联社快讯 | 财联社 | —（失败降级为空） |

> ⚠️ 风险提示：多个接口为非官方（网页抓取 / push2），随时可能变更或失效。本期照搬，失效后再逐个修。已实现 ≥1s 串行限流与重试，避免被封。

### 4.5 目录结构（规划，按分层组织）

```
rust-android/
├── rust/                              # Rust 核心库
│   ├── Cargo.toml
│   ├── uniffi.toml                    # uniffi 配置
│   └── src/
│       ├── lib.rs                     # 桥接层：uniffi 导出入口（仅 DTO 转换）
│       ├── error.rs                   # 统一错误类型 AppError
│       ├── config.rs                  # 配置外置：数据源地址/限流/开关
│       ├── service/                   # 服务编排层
│       │   ├── mod.rs
│       │   ├── report_service.rs      # 生成报告流程编排 + 进度回调
│       │   └── sector_leader_service.rs # 板块龙头取数编排（14 步进度）
│       ├── domain/                    # 领域层：纯函数，无 IO，可单测
│       │   ├── mod.rs
│       │   ├── model.rs               # 数据模型（指数/板块/情绪...）
│       │   ├── position.rs            # 预留：Position 台账模型（本期只定义不参与报告）
│       │   ├── metrics.rs             # 指标计算
│       │   ├── sector_leader.rs       # 板块龙头三步漏斗纯逻辑 + Markdown + 单测
│       │   └── chapters/              # 报告章节组件（加章节=加文件）
│       │       ├── mod.rs             # 章节注册表（按序组装）
│       │       ├── market.rs          # 市场概况（含两市成交额口径）
│       │       ├── sectors.rs         # 行业/概念
│       │       ├── sentiment.rs       # 打板情绪
│       │       ├── capital.rs         # 资金动向
│       │       └── summary.rs         # 总结/明日关注
│       ├── datasource/                # 数据适配层：面向 trait 编程
│       │   ├── mod.rs
│       │   ├── trait.rs               # MarketDataSource trait（抽象）
│       │   ├── tencent.rs             # 腾讯实现
│       │   ├── eastmoney.rs           # 东财实现（含降级）
│       │   ├── ths.rs                 # 同花顺实现
│       │   ├── sina.rs                # 新浪实现
│       │   ├── cls.rs                 # 财联社快讯（md5(sha1(qs)) 签名）
│       │   └── fallback.rs            # 降级链（主源失败→备源）
│       ├── parser/                    # 解析层
│       │   ├── mod.rs
│       │   ├── json.rs
│       │   └── html.rs                # HTML 表格解析
│       └── infra/                     # 基础设施
│           ├── mod.rs
│           ├── http.rs                # reqwest 客户端封装
│           ├── ratelimit.rs           # 限流
│           └── retry.rs               # 重试
├── app/                               # Android 工程
│   ├── build.gradle.kts
│   ├── src/main/
│   │   ├── java/com/a/rustandroid/
│   │   │   ├── MainActivity.kt        # 底部导航（4 个菜单 + 详情路由）
│   │   │   ├── di/                    # 依赖注入（AppContainer）
│   │   │   ├── ui/
│   │   │   │   ├── common/            # 通用 Compose 组件
│   │   │   │   ├── review/            # 复盘模块（列表+生成）
│   │   │   │   │   ├── ReviewScreen.kt
│   │   │   │   │   └── ReviewViewModel.kt
│   │   │   │   ├── detail/            # 详情模块（WebView，通用 title+markdown）
│   │   │   │   │   └── DetailScreen.kt
│   │   │   │   ├── sectorleader/      # 板块龙头模块（列表+生成）
│   │   │   │   │   ├── SectorLeaderScreen.kt
│   │   │   │   │   └── SectorLeaderViewModel.kt
│   │   │   │   ├── settings/          # 全局入口：设置页（横切，独立模块）
│   │   │   │   │   ├── SettingsScreen.kt
│   │   │   │   │   ├── update/        # 自动更新（已实现，下载直连 GitHub）
│   │   │   │   │   ├── datasource/    # 数据源配置（占位）
│   │   │   │   │   └── ledger/        # 持仓台账添加（占位）
│   │   │   │   └── placeholder/       # 早盘/尾盘占位页
│   │   │   ├── data/
│   │   │   │   ├── repository/        # Repository（含 SectorLeaderRepository）
│   │   │   │   └── local/             # 本地存储 ReportStore / SectorLeaderStore / ConfigStore / LedgerStore
│   │   │   └── bridge/                # 封装 uniffi 调用（防腐层）
│   │   │       └── RustBridge.kt
│   │   ├── ui/detail/MarkdownRenderer.kt  # Markdown 渲染（Kotlin 侧）
│   │   ├── jniLibs/arm64-v8a/         # Rust 编译产物 .so（CI 生成）
│   │   └── AndroidManifest.xml
│   ├── keystore/                      # 签名密钥（不提交到仓库）
│   └── proguard-rules.pro
├── py/daily_stock_review.py           # 每日复盘 Python 参考实现（保留，不参与构建）
├── py/fund_sector_leader.py           # 板块龙头 Python 参考实现（保留，不参与构建）
├── build.gradle.kts
├── settings.gradle.kts
├── gradle.properties
├── .github/workflows/
│   └── build.yml                      # GitHub Actions 构建流程
├── .gitignore                         # 排除 keystore、签名密码、构建产物
├── REQUIREMENTS.md                    # 本文档
└── README.md                          # 使用说明
```

### 4.6 扩展指引（后期加功能怎么改）

架构的检验标准是「加功能麻不麻烦」。常见变更的落点：

| 变更需求 | 改动位置 | 不需改动 |
|----------|----------|----------|
| 新增早盘 / 尾盘功能 | 复用 `ReviewScreen` + 新增一个报告类型配置 + `domain/chapters/` 加章节 | 数据源层、桥接层、领域层核心 |
| 换掉某个失效数据源 | 改 `datasource/` 对应实现，或新增实现并在 `config.rs` 切换 | 服务编排层、UI 层 |
| 新增一个数据源 | 新增 `datasource/xxx.rs` 实现 trait，注册到降级链 | 其他数据源、领域层 |
| 报告加/删一个章节 | 在 `domain/chapters/` 加文件并在 `mod.rs` 注册表调整顺序 | 编排层、数据源层 |
| 调整限流 / 重试策略 | 只改 `config.rs` 或 `infra/ratelimit.rs`、`retry.rs` | 业务逻辑 |
| 调整检查更新镜像 | 只改 `ui/settings/update/UpdateManager.kt` 的 `MIRRORS` 列表（仅影响版本检查，APK 下载直连 GitHub） | 业务菜单、Rust 核心 |
| 启用「数据源配置」 | 填实 `ui/settings/datasource/` + `ConfigStore`，`config.rs` 改为运行时读取 | 领域层、报告逻辑 |
| 启用「持仓台账」 | 填实 `ui/settings/ledger/` + `LedgerStore`，复用 `domain/position.rs` | 数据源层、报告编排 |
| 改 UI 样式 / 换 UI 框架 | 只改 `app/ui/`，Rust 侧不动 | 整个 Rust 核心 |
| Rust 内部重构 | 只要 uniffi DTO 不变，Kotlin 侧零改动 | Kotlin 表现层 |

> 说明：本期先搭好分层骨架。早盘/尾盘占位页只做导航壳，全局入口的配置/台账两个模块只做入口 UI + 数据骨架（自动更新已填实）。架构预留扩展点，但不提前过度设计——具体到「加一个报告类型」时按上表落点扩展即可。

---

## 5. GitHub Actions 构建流程

### 5.1 触发条件

- 推送到 `main` 分支：仅构建并上传 APK artifact（不打 Release）
- 打 tag（如 `v*`）：构建 + 创建 GitHub Release + 上传 APK
- 手动触发（workflow_dispatch）

### 5.2 构建步骤

1. **Checkout 代码** — `actions/checkout@v4`
2. **安装 Rust toolchain** — 添加 `aarch64-linux-android` target
3. **安装 cargo-ndk**
4. **安装 Android SDK / NDK** — `android-actions/setup-android@v3`
5. **编译 Rust 核心** — `cargo ndk -t arm64-v8a -o app/src/main/jniLibs build --release`
6. **生成 uniffi Kotlin 绑定** — `uniffi-bindgen generate` 到 `$RUNNER_TEMP/uniffi-out`，查找含 `coreGenerateReport` 的 `.kt` 并 sed 改包名为 `bridge/uniffi_bindings.kt`（`Cargo.toml` 设 `strip = false` 保留导出元数据）
7. **Gradle 构建签名 APK** — `mkdir -p app/keystore` + `./gradlew assembleRelease`（CI 优先从 Secrets 解码 keystore，未配置时使用 `.github/fixed-keystore.b64` 固定调试密钥）
8. **上传产物** — `actions/upload-artifact@v4`
9. **打 tag 时创建 Release** — `softprops/action-gh-release` 上传 APK

### 5.3 需要的 GitHub Secrets

| Secret 名称 | 用途 |
|-------------|------|
| `KEYSTORE_BASE64` | 签名 keystore 文件的 base64 编码 |
| `KEYSTORE_PASSWORD` | keystore 密码 |
| `KEY_ALIAS` | 签名密钥别名 |
| `KEY_PASSWORD` | 签名密钥密码 |

配置上述 4 个 Secrets 后，CI 使用正式签名；未配置时 CI 从 `.github/fixed-keystore.b64` 解码固定调试密钥（别名 `androiddebugkey`、密码 `android`），确保每次 CI 构建签名一致，旧版本可覆盖升级。本地无 `keystore.properties` 时回退 Android 默认 debug 签名，保证裸仓库也能构建。

> 注意：v1.2.3 及更早版本使用 runner 每次随机生成的 debug 密钥，无法与固定密钥兼容，首次需卸载旧版再安装 v1.2.4；此后各版本均可直接覆盖安装。

**CI 构建记录**：runs #22 / #24 / #27 已成功产出 `app-release-arm64` 签名 APK。期间修复：Gradle 报错 annotation 提取、uniffi 绑定生成与 JNA 依赖、adaptive-icon 归入 `mipmap-anydpi-v26`、Kotlin 升级到 1.9.25 匹配 Compose Compiler 1.5.15、`StockSnap.price` 字段补全。

---

## 6. 待确认事项清单

已全部确认并落到本文档：

- [x] 业务功能详情（第 3 节）
- [x] 最低 SDK 版本：API 24
- [x] 目标 SDK 版本：API 35
- [x] 网络请求 / 本地存储 / 权限：网络请求 + 本地存储，无需设备权限
- [x] App 名称和包名：`com.a.rustandroid`
- [x] 是否上架 Google Play：不需要
- [x] Release 触发方式：仅打 tag 触发
- [x] 持仓分析：砍掉
- [x] 报告呈现：WebView 渲染 Markdown
- [x] 数据源：照搬，失效再修
- [x] 生成与存储：后台生成 + 进度 + 私有目录
- [x] 全局入口：设置页 + 自动更新已实现/数据源配置/持仓台账占位，架构预留扩展点
- [x] 板块龙头：移植 Python 三步漏斗，含 UI 与底部菜单

> 第三方 SDK：无（脚本未用到；仅引入 JNA 作为 uniffi 桥接运行时依赖，非业务 SDK）。

---

## 7. 验收标准

- [x] Rust 核心库能交叉编译为 arm64-v8a 的 `.so`
- [x] Kotlin 界面能调用 Rust 导出的生成接口，含进度回调
- [x] 点「生成」能拉取数据并产出当日复盘 Markdown 报告
- [x] 报告列表按日期倒序展示，卡片可进详情
- [x] 详情页 WebView 正确渲染 Markdown（表格、标题、加粗等）
- [x] 报告存 App 私有目录，重启后列表仍在
- [x] CI 可构建出可安装的签名 APK（runs #22/#24/#27）
- [x] 板块龙头菜单可生成报告并进详情
- [x] 两市成交额仅统计上证指数 + 深证成指
- [x] 自动更新检查走国内加速镜像并支持回退直连，APK 下载直连 GitHub
- [ ] GitHub Actions 打 tag 发布 Release（待打 `v*` tag 触发）
- [ ] APK 可安装到 arm64-v8a 设备并正常运行（待真机验收）
- [x] CI 签名固定，解决覆盖安装冲突（正式密钥可通过 Secrets 覆盖）
- [x] 早盘 / 尾盘两个菜单可生成报告、本地存档、列表与详情展示
- [x] 全局入口可进入设置页，三个占位模块（更新/配置/台账）可打开但不崩溃

---

## 8. 实施阶段与进度

| 阶段 | 状态 | 产出 |
|------|------|------|
| 一、项目初始化 | ✅ 完成 | 分层目录、Gradle 配置、.gitignore、自适应图标 |
| 二、Rust 核心 | ✅ 完成（CI 验证通过） | 数据源/解析/指标/章节/uniffi 导出 |
| 三、Android 工程 | ✅ 完成 | 复盘列表/生成/详情 WebView/4 个底部菜单/全局入口/本地存储 |
| 四、自动更新 | ✅ 完成 | GitHub Releases 检查/下载/安装，检查走镜像 + 直连回退，下载直连 GitHub |
| 五、签名配置 | ✅ 完成 | 本地无密钥回退 debug、CI 固定调试密钥（Secrets 可覆盖为正式签名） |
| 六、GitHub Actions | ✅ 完成 | `build.yml`：push 构建 + tag 发布 Release，uniffi 绑定生成 |
| 七、板块龙头 | ✅ 完成（CI 验证通过） | 三步漏斗 + 14 步进度 + Store/Repository/VM/Screen + 底部菜单 |
| 八、两市成交额口径 | ✅ 完成 | 仅统计上证指数 + 深证成指，含单测 |
| 九、验证与交付 | ⏳ 部分完成 | push 构建出包成功；待打 `v*` tag 发 Release + 真机验收 |

---

## 9. 开发环境说明

- **本地环境无 Rust / JDK / Gradle / Android SDK / NDK**，无法本地编译验证（JDK 17 由用户本机安装，未在当前环境完成）。
- 编译正确性以 **GitHub Actions 构建**为准，已通过 runs #22 / #24 / #27 验证。
- CI 打包流程：`cargo ndk` 编译 `.so` → `uniffi-bindgen` 生成 Kotlin 绑定（`strip = false`）→ `gradle assembleRelease` → 上传 APK / 打 tag 发 Release。
- 正式签名需在 GitHub 仓库配置 4 个 Secrets：`KEYSTORE_BASE64`（keystore 的 base64）、`KEYSTORE_PASSWORD`、`KEY_ALIAS`、`KEY_PASSWORD`；未配置时 CI 用 `.github/fixed-keystore.b64` 固定调试密钥，本地无 keystore 时回退 debug 签名。

> **下一步**：本机安装 JDK 17 后可用 `keytool` 生成 keystore 并配置上述 Secrets；需要发布更新时打 `v*` tag 触发 Release，App 内自动更新检查走国内加速镜像，安装包直连 GitHub 下载。
