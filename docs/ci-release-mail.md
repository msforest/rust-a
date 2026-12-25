# GitHub Actions 构建、发版与 QQ 邮箱自动推送说明

本文说明「信号灯」App 从代码推送到 GitHub 自动构建签名 APK、创建 Release、并把安装包以邮件附件发送到 QQ 邮箱的完整流程。

相关文件：

- `.github/workflows/build.yml` —— 构建与发版工作流
- `.github/scripts/send_apk_mail.py` —— 邮件发送脚本
- `.github/fixed-keystore.b64` —— 默认固定签名密钥（保证覆盖安装）
- `app/build.gradle.kts` —— `versionCode` / `versionName`

## 1. 流程总览

```mermaid
flowchart TD
    A[push main / 打 v* tag / 手动 Run workflow] --> B[Checkout + JDK 17]
    B --> C[安装 Android SDK 35 + NDK 26.1.10909125]
    C --> D[Rust 编译 arm64-v8a release 库]
    D --> E[uniffi-bindgen 生成 Kotlin 绑定]
    E --> F[恢复签名 keystore]
    F --> G[Gradle 8.7 assembleRelease 产出签名 APK]
    G --> H[上传 Actions artifact: app-release-arm64]
    H --> I{是否 v* tag?}
    I -- 是 --> J[创建 GitHub Release 并附带 APK]
    J --> K[发送 APK 到 QQ 邮箱]
    I -- 否 --> L[结束，不发 Release 与邮件]
```

构建目标为 `arm64-v8a`（Android API 24+），产物约 16.8 MB， Runner 为 `ubuntu-latest`。

## 2. 触发条件

| 触发方式 | 构建 APK | Actions artifact | 创建 Release | 发送邮件 |
|---|---|---|---|---|
| `push` 到 `main` | ✓ | ✓ | — | — |
| `push` `v*` tag | ✓ | ✓ | ✓ | ✓ |
| `pull_request` 到 `main` | ✓ | ✓ | — | — |
| `workflow_dispatch`（手动运行） | ✓ | ✓ | — | — |

邮件步骤的条件是 `startsWith(github.ref, 'refs/tags/')`，即**只在打 tag 发版成功后发信**，避免每次 main 构建都重复收邮件。

## 3. 构建链路细节

1. **环境准备**：JDK 17（Temurin）、手动下载 Android commandlinetools 安装 `platforms;android-35`、`build-tools;35.0.0`、`ndk;26.1.10909125`；Rust stable 加 `aarch64-linux-android` target，并安装 `cargo-ndk`。
2. **Rust 核心库**：`cargo ndk --target arm64-v8a --platform 24 -o ../app/src/main/jniLibs build --release --lib`，日志同时写入 `rust_build.log`，失败时把错误行转成 Actions annotations。
3. **Kotlin 绑定**：`cargo run --bin uniffi-bindgen -- generate` 从 `.so` 生成 `.kt`，改写 package 为 `com.a.rustandroid.bridge` 后覆盖 `app/src/main/java/com/a/rustandroid/bridge/uniffi_bindings.kt`。
4. **签名**：若配置了 `KEYSTORE_BASE64` 等自定义密钥 Secrets 则使用之；否则还原 `.github/fixed-keystore.b64` 中内置的固定签名密钥。两种方式都能保证同一条签名链，可直接覆盖安装旧版。签名密钥不进入仓库明文。
5. **打包**：`gradle assembleRelease --no-daemon`（Gradle 8.7），定位 APK 后上传为 artifact `app-release-arm64`。
6. **Release**：tag 触发时用 `softprops/action-gh-release@v2` 创建 Release，把 APK 作为附件上传。该 Release 也是 App 内「自动更新 App」读取的来源。

## 4. QQ 邮箱自动推送

### 4.1 一次性配置 Secrets

打开 `https://github.com/msforest/rust-a/settings/secrets/actions`，点 **New repository secret**，添加：

| Secret 名称 | 说明 | 示例 |
|---|---|---|
| `QQ_SMTP_USER` | 发件邮箱 | `xxxxx@qq.com` |
| `QQ_SMTP_AUTH` | 该邮箱的 SMTP 授权码（**不是登录密码**） | 16 位授权码 |
| `QQ_MAIL_TO` | 收件邮箱，多个用英文逗号分隔 | `a@qq.com,b@qq.com` |

获取 QQ 邮箱授权码：QQ 邮箱 → 设置 → 账户 → 开启「IMAP/SMTP 服务」→ 生成授权码。

可选 Secrets（一般无需填写）：`QQ_SMTP_HOST` 默认 `smtp.qq.com`，`QQ_SMTP_PORT` 默认 `465`（SSL）。

> 授权码只保存在 GitHub Secrets，不会写入仓库或日志。修改或吊销授权码只需在 QQ 邮箱与 GitHub Secrets 两处更新。

### 4.2 发送行为

邮件步骤在 Release 创建成功后执行 `python3 .github/scripts/send_apk_mail.py`（仅用 Python 标准库，无需额外依赖）：

- 端口 465 使用 `SMTP_SSL`，其他端口使用 `STARTTLS`
- 发件人必须为授权码所属邮箱，否则 QQ 邮箱会拒绝登录
- 主题：`信号灯 <tag> APK 构建成功`
- 附件：`app-release-<tag>.apk`，正文含版本标签、commit、包大小、Release 页面与构建记录链接
- **未配置 Secrets 时**：打印 `::warning::跳过邮件发送` 并正常结束，不影响构建与 Release；补齐 Secrets 后下次打 tag 自动生效

## 5. 标准发版操作

每次发版按以下顺序执行（以从 `1.2.7` 升到 `1.2.8` 为例）：

1. 修改 `app/build.gradle.kts`：`versionCode = 11`、`versionName = "1.2.8"`
2. 修改 `.github/workflows/build.yml` 中 `Create Release (on tag)` 的 `body`，写清本次更新内容
3. 提交并推送到 main，等待 CI 构建成功：

```bash
git add app/build.gradle.kts .github/workflows/build.yml
git commit -m "chore: bump to 1.2.8"
git push origin main
```

4. 确认 main 构建为 success 后打 tag 并推送：

```bash
git tag v1.2.8
git push origin v1.2.8
```

5. 等待 tag 构建完成，确认三件事：GitHub Release 已生成并附带 APK、QQ 邮箱收到带附件邮件、APK 可直接覆盖安装。

下载链接格式：`https://github.com/msforest/rust-a/releases/download/v1.2.8/app-release.apk`

## 6. 常见问题排查

| 现象 | 原因与处理 |
|---|---|
| 没有收到邮件，但构建成功 | 先看 Actions 日志的 `Send APK to QQ Mail` 步骤：出现 `跳过邮件发送` 说明 Secrets 未配齐；出现 `535 Login Fail` 说明授权码错误或用了登录密码；出现网络超时则重跑该 workflow |
| 邮件进了垃圾箱 | QQ 邮箱对带 APK 附件的邮件较敏感，可将发件邮箱加入白名单/联系人；收件箱搜版本号 |
| 附件被拒（文件过大） | 当前 APK 约 16.8 MB，远低于 QQ 邮箱普通附件限额；若未来显著增大，可改为在邮件正文附 Release 下载链接 |
| tag 构建失败但 main 成功 | 检查 tag 指向的 commit 是否与已验证的 main 一致；Release 步骤失败会阻断后续邮件步骤 |
| 安装提示签名冲突 | 检查是否配置了与历史版本不同的 `KEYSTORE_*` Secrets；不配置时默认使用内置固定签名 |
| 想让手动运行也发邮件 | 在 `build.yml` 邮件步骤的 `if` 中追加 `|| github.event_name == 'workflow_dispatch'` |

## 7. 变更记录

- **v1.2.7**：接入 QQ 邮箱自动推送；邮件步骤挂在 tag 发版成功之后，支持多收件人，缺配置时 warning 跳过。
