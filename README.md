# 信号灯 · A股复盘 Android App（Rust 核心 + Kotlin UI）

在手机上查看 A 股每日复盘报告：Kotlin/Compose 做界面，Rust 做行情拉取与报告生成，GitHub Actions 自动构建签名 APK。

## 功能

- **今日早盘**（已实现）：盘前速览（隔夜外盘、昨日 A 股回顾、今日事件提醒、隔夜要闻、今日关注），点「生成」→ 存本地 → 列表 + WebView 详情
- **今日复盘**（已实现）：点「生成」→ Rust 拉取行情数据（含降级）→ 生成 Markdown 报告 → 存本地 → 列表 + WebView 详情
- **板块龙头**（已实现）：资金→板块→龙头三步漏斗 + 财联社催化参考
- **尾盘买入**（已实现）：14:45 规则化筛选（大盘一票否决、雷区剔除、L1 硬筛、Step4 尾盘强度确认、次日 T+1 退出纪律）
- **全局设置入口**：
  - **自动更新 App**（已实现）：检查 GitHub Releases 最新版本、下载 APK、调起安装
  - **配置接口数据源**（占位）
  - **持仓台账添加**（占位）

详见 [REQUIREMENTS.md](REQUIREMENTS.md)。

## 项目结构

```
rust/        Rust 核心库（分层：service / domain / datasource / parser / infra）
app/         Android 工程（Compose UI + 本地存储 + 自动更新）
py/          Python 参考实现（不参与构建）
.github/     GitHub Actions 构建流程
```

## 本地开发

> 本地需要：Rust + Android NDK + JDK 17 + Android SDK。CI 会自动安装这些。

```bash
# 1. 生成 Gradle wrapper（首次，需本机装 Gradle 8.7）
gradle wrapper --gradle-version 8.7

# 2. 编译 Rust 到 arm64-v8a
cd rust
cargo ndk --target arm64-v8a --platform 24 -o ../app/src/main/jniLibs build --release

# 3. 生成 Kotlin 绑定
cargo run --bin uniffi-bindgen -- generate \
  --library target/aarch64-linux-android/release/librustandroid.so \
  --language kotlin --out-dir ../app/src/main/java/com/a/rustandroid/bridge

# 4. 用 Android Studio 打开根目录，Sync + Run
```

## GitHub 构建出包

### 1. 创建仓库并推送

```bash
git remote add origin git@github.com:msforest/rust-a.git
git branch -M main
git push -u origin main
```

### 2. 自动更新的仓库地址

已配置在 `app/src/main/java/com/a/rustandroid/ui/settings/update/UpdateManager.kt`：

```kotlin
class UpdateManager(
    private val context: Context,
    private val repoOwner: String = "msforest",
    private val repoName: String = "rust-a",
)
```

自动更新读取该仓库的 GitHub Releases 最新版本；打 `v*` tag 触发的 Release 即为其来源。

### 3. 配置签名密钥（GitHub Secrets）

在仓库 Settings → Secrets and variables → Actions 添加：

| Secret | 值 |
|--------|----|
| `KEYSTORE_BASE64` | 签名 keystore 文件的 base64：`base64 -w0 release.jks` |
| `KEYSTORE_PASSWORD` | keystore 密码 |
| `KEY_ALIAS` | 密钥别名 |
| `KEY_PASSWORD` | 密钥密码 |

生成 keystore（一次性）：

```bash
keytool -genkeypair -v -keystore release.jks -alias rustandroid \
  -keyalg RSA -keysize 2048 -validity 10000
base64 -w0 release.jks   # Linux；macOS 用 base64 -i release.jks -o -（无换行）
```

> 若未配置 Secrets，CI 会使用仓库内置的固定签名密钥（`.github/fixed-keystore.b64`）出包，各版本签名一致、可直接覆盖安装。
> 自定义签名密钥绝不提交到仓库（`.gitignore` 已排除）。

### 4. 触发构建

- 推送到 `main`：构建并在 Actions 页面产出 APK artifact
- 打 tag（`git tag v1.0.0 && git push origin v1.0.0`）：构建 + 创建 Release 并附带 APK + 自动把 APK 发送到 QQ 邮箱
  - 这个 Release 正是自动更新功能读取的来源

完整的 CI 构建、发版、QQ 邮箱自动推送流程与配置说明见 [docs/ci-release-mail.md](docs/ci-release-mail.md)。

## 数据来源

腾讯财经（指数/量能/美股/分钟K）、东方财富（板块/涨停池/龙虎榜/两融/解禁新股/分钟资金流）、同花顺（北向资金/涨停题材/强势股）、新浪（概念备源/外盘期指与大宗/国内期货）、财联社（电报快讯）、华尔街见闻（全球头条与宏观日历）、央视网（新闻联播标题）。多个接口为非官方，可能失效——架构已预留降级与配置入口，失效后逐个修。
