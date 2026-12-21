package com.a.rustandroid.ui.settings.update

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.content.FileProvider
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import java.io.File

/**
 * 自动更新管理器：检查 GitHub Releases 最新版本 -> 对比版本 -> 下载 APK -> 调起安装。
 * 对接发布流程：tag 触发的 Release 会附带 APK 资产。
 */
class UpdateManager(
    private val context: Context,
    private val repoOwner: String = "msforest",
    private val repoName: String = "rust-a",
) {
    private val client = OkHttpClient()

    data class ReleaseInfo(
        val tag: String,
        val version: String,
        val downloadUrl: String?,
        val notes: String,
        val publishedAt: String,
    )

    /** 查询最新 Release */
    suspend fun checkLatest(): Result<ReleaseInfo> = withContext(Dispatchers.IO) {
        try {
            val url = "https://api.github.com/repos/$repoOwner/$repoName/releases/latest"
            val req = Request.Builder()
                .url(url)
                .header("Accept", "application/vnd.github+json")
                .header("User-Agent", "RustAndroid-Updater")
                .build()
            val resp = client.newCall(req).execute()
            if (!resp.isSuccessful) {
                return@withContext Result.failure(Exception("检查更新失败: HTTP ${resp.code}"))
            }
            val body = resp.body?.string() ?: return@withContext Result.failure(Exception("响应为空"))
            val json = org.json.JSONObject(body)
            val tag = json.optString("tag_name", "")
            val assets = json.optJSONArray("assets") ?: JSONArray()
            var apkUrl: String? = null
            for (i in 0 until assets.length()) {
                val a = assets.getJSONObject(i)
                if (a.optString("name", "").endsWith(".apk")) {
                    apkUrl = a.optString("browser_download_url")
                    break
                }
            }
            Result.success(ReleaseInfo(
                tag = tag,
                version = tag.removePrefix("v"),
                downloadUrl = apkUrl,
                notes = json.optString("body", ""),
                publishedAt = json.optString("published_at", ""),
            ))
        } catch (e: Exception) {
            Result.failure(e)
        }
    }

    /** 版本比较：远端是否比当前新。简单语义化比较（major.minor.patch） */
    fun isNewer(remote: String, current: String): Boolean {
        val r = parseVersion(remote)
        val c = parseVersion(current)
        return r > c
    }

    private fun parseVersion(v: String): Int {
        // 例如 1.2.3 -> 10203；忽略非数字字符
        val nums = v.split(".").map { it.filter { ch -> ch.isDigit() }.toIntOrNull() ?: 0 }
        val a = nums.getOrNull(0) ?: 0
        val b = nums.getOrNull(1) ?: 0
        val c = nums.getOrNull(2) ?: 0
        return a * 10000 + b * 100 + c
    }

    /** 下载 APK 到私有目录，返回本地文件 */
    suspend fun downloadApk(
        url: String,
        fileName: String,
        onProgress: (percent: Int) -> Unit,
    ): Result<File> = withContext(Dispatchers.IO) {
        try {
            val req = Request.Builder().url(url).build()
            val resp = client.newCall(req).execute()
            if (!resp.isSuccessful) return@withContext Result.failure(Exception("下载失败: HTTP ${resp.code}"))
            val body = resp.body ?: return@withContext Result.failure(Exception("下载内容为空"))
            val total = body.contentLength()
            val dir = File(context.filesDir, "updates").apply { if (!exists()) mkdirs() }
            val file = File(dir, fileName)
            body.byteStream().use { input ->
                file.outputStream().use { output ->
                    val buf = ByteArray(8192)
                    var read: Int
                    var downloaded = 0L
                    while (input.read(buf).also { read = it } != -1) {
                        output.write(buf, 0, read)
                        downloaded += read
                        if (total > 0) onProgress((downloaded * 100 / total).toInt())
                    }
                }
            }
            Result.success(file)
        } catch (e: Exception) {
            Result.failure(e)
        }
    }

    /** 调起系统安装器（需 REQUEST_INSTALL_PACKAGES 权限 + 用户授权） */
    fun installApk(file: File) {
        val uri: Uri = FileProvider.getUriForFile(
            context, "${context.packageName}.fileprovider", file
        )
        val intent = Intent(Intent.ACTION_VIEW).apply {
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION
            setDataAndType(uri, "application/vnd.android.package-archive")
        }
        context.startActivity(intent)
    }
}
