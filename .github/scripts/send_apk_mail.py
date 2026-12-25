#!/usr/bin/env python3
"""Send the built APK as an email attachment via SMTP (QQ mail by default).

Configured through GitHub Actions Secrets:
  QQ_SMTP_USER  - sender mailbox, e.g. xxx@qq.com
  QQ_SMTP_AUTH  - SMTP authorization code (not the login password)
  QQ_MAIL_TO    - recipient mailbox(es), comma separated
Optional:
  QQ_SMTP_HOST  - defaults to smtp.qq.com
  QQ_SMTP_PORT  - defaults to 465 (SSL)
"""

import os
import smtplib
import ssl
import sys
from email.message import EmailMessage
from pathlib import Path


def main() -> int:
    user = os.environ.get("QQ_SMTP_USER", "").strip()
    auth = os.environ.get("QQ_SMTP_AUTH", "").strip()
    to = os.environ.get("QQ_MAIL_TO", "").strip()
    apk_path = os.environ.get("APK_PATH", "").strip()
    tag = os.environ.get("RELEASE_TAG", "main").strip()
    release_url = os.environ.get("RELEASE_URL", "").strip()
    run_url = os.environ.get("RUN_URL", "").strip()
    commit = os.environ.get("COMMIT_SHA", "").strip()[:7]
    host = os.environ.get("QQ_SMTP_HOST", "smtp.qq.com").strip()
    port = int(os.environ.get("QQ_SMTP_PORT", "465").strip())

    missing = [
        name for name, val in (("QQ_SMTP_USER", user), ("QQ_SMTP_AUTH", auth), ("QQ_MAIL_TO", to))
        if not val
    ]
    if missing:
        print("::warning::跳过邮件发送，未配置 Secrets: " + ", ".join(missing))
        return 0

    if not apk_path or not Path(apk_path).is_file():
        print(f"::error::APK 文件不存在: {apk_path}")
        return 1

    apk = Path(apk_path)
    attachments = [x.strip() for x in to.split(",") if x.strip()]
    size_mb = apk.stat().st_size / 1024 / 1024

    msg = EmailMessage()
    msg["From"] = user
    msg["To"] = ", ".join(attachments)
    msg["Subject"] = f"信号灯 {tag} APK 构建成功"
    msg.set_content(
        f"信号灯 {tag} 安装包已构建完成，见附件。\n\n"
        f"版本标签: {tag}\n"
        f"提交: {commit or '—'}\n"
        f"包大小: {size_mb:.1f} MB\n"
        f"Release 页面: {release_url or '—'}\n"
        f"构建记录: {run_url or '—'}\n\n"
        "沿用固定签名密钥，可直接覆盖安装。\n"
    )

    with apk.open("rb") as f:
        msg.add_attachment(
            f.read(),
            maintype="application",
            subtype="vnd.android.package-archive",
            filename=f"app-release-{tag}.apk",
        )

    context = ssl.create_default_context()
    if port == 465:
        with smtplib.SMTP_SSL(host, port, context=context, timeout=60) as smtp:
            smtp.login(user, auth)
            smtp.send_message(msg)
    else:
        with smtplib.SMTP(host, port, timeout=60) as smtp:
            smtp.starttls(context=context)
            smtp.login(user, auth)
            smtp.send_message(msg)

    print(f"已发送 {tag} APK ({size_mb:.1f} MB) 至 {msg['To']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
