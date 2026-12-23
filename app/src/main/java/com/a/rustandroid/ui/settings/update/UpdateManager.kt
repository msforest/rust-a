package com.a.rustandroid.ui.settings.update

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.content.FileProvider
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import java.io.File
import java.util.concurrent.TimeUnit

/**
 * 自动更新管理器：检查 GitHub Releases 最新版本 -> 后台静默下载 APK -> 通知界面询问是否安装。
 * 下载任务运行在 Application 级协程中，离开设置页后仍继续；状态由 StateFlow 暴露，
 * 下载完成后界面弹出「是否安装」确认框。
 *
 * 国内网络下 api.github.com / github.com 直连不稳定，因此检查与下载都走国内加速镜像：
 * 按优先级逐个尝试，任一节点失败自动换下一个，全部失败才回退 GitHub 直连。
 */
class UpdateManager(
    context: Context,
    private val repoOwner: String = "msforest",
    private val repoName: String = "rust-a",
) {
    private val appContext = context.applicationContext

    companion object {
        private const val GITHUB_API = "https://api.github.com"

        /** 国内加速镜像，按顺序尝试。修改这里即可更换/增减节点。 */
        private val MIRRORS = listOf(
            "https://gh-proxy.com",
            "https://ghfast.top",
            "https://ghproxy.net",
        )

        /** 空串表示不走镜像，直连 GitHub（最终回退） */
        private const val DIRECT = ""

        /** 镜像用法：<mirror>/<原始完整 URL> */
        private fun proxied(mirror: String, url: String): String =
            if (mirror.isEmpty()) url else "$mirror/$url"
    }

    /** 检查版本用较短超时，避免挂掉的镜像拖慢检查 */
    private val client = OkHttpClient.Builder()
        .connectTimeout(6, TimeUnit.SECONDS)
        .readTimeout(15, TimeUnit.SECONDS)
        .callTimeout(20, TimeUnit.SECONDS)
        .build()

    /** 下载 APK 用宽松超时 */
    private val downloadClient = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(60, TimeUnit.SECONDS)
        .callTimeout(10, TimeUnit.MINUTES)
        .build()

    /** 后台下载协程作用域（跟随 App 进程，不随设置页销毁而取消） */
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /** 最近一次成功的镜像，后续请求优先复用 */
    @Volatile
    private var preferredMirror: String? = null

    sealed interface State {
        object Idle : State
        object Checking : State
        data class Downloading(val version: String, val notes: String, val progress: Int) : State
        data class Ready(val file: File, val version: String, val notes: String) : State
        data class UpToDate(val version: String) : State
        data class Failed(val message: String) : State
    }

    private val _state = MutableStateFlow<State>(State.Idle)
    val state: StateFlow<State> = _state

    /** APK 本质是 ZIP，以 "PK" 开头；防止代理返回 HTML 错误页被当成安装包 */
    private fun isApk(file: File): Boolean = try {
        file.inputStream().use { it.read() == 'P'.code && it.read() == 'K'.code }
    } catch (e: Exception) {
        false
    }

    private fun mirrorCandidates(): List<String> {
        val preferred = preferredMirror
        val ordered = if (preferred == null) {
            MIRRORS
        } else {
            listOf(preferred) + MIRRORS.filter { it != preferred }
        }
        return ordered + DIRECT
    }

    data class ReleaseInfo(
        val tag: String,
        val version: String,
        val downloadUrl: String?,
        val notes: String,
        val publishedAt: String,
    )

    /**
     * 触发检查并在后台静默下载；已有同版本 APK 时直接转入 Ready（询问安装）。
     * 检查中或下载中重复调用将被忽略，避免重复下载。
     */
    fun requestUpdate(currentVersion: String) {
        val s = _state.value
        if (s is State.Checking || s is State.Downloading || s is State.Ready) return
        scope.launch {
            _state.value = State.Checking
            val result = checkLatest()
            result.fold(
                onSuccess = { release ->
                    if (!isNewer(release.version, currentVersion)) {
                        _state.value = State.UpToDate(release.version)
                        return@fold
                    }
                    val cached = File(File(appContext.filesDir, "updates"), "app-v${release.version}.apk")
                    if (cached.exists() && isApk(cached)) {
                        _state.value = State.Ready(cached, release.version, release.notes)
                        return@fold
                    }
                    val url = release.downloadUrl
                    if (url == null) {
                        _state.value = State.Failed("该版本未附带 APK 资产")
                        return@fold
                    }
                    _state.value = State.Downloading(release.version, release.notes, 0)
                    var lastPct = 0
                    downloadApk(url, cached.name) { p ->
                        if (p != lastPct) {
                            lastPct = p
                            _state.value = State.Downloading(release.version, release.notes, p)
                        }
                    }.fold(
                        onSuccess = { file -> _state.value = State.Ready(file, release.version, release.notes) },
                        onFailure = { _state.value = State.Failed(it.message ?: "下载失败") },
                    )
                },
                onFailure = { _state.value = State.Failed(it.message ?: "检查更新失败") },
            )
        }
    }

    /** 界面已消费当前状态（提示已显示/稍后安装），回到空闲；已下载的 APK 会保留以便复用 */
    fun acknowledge() {
        _state.value = State.Idle
    }

    /** 查询最新 Release（经国内加速镜像，失败自动切换节点） */
    suspend fun checkLatest(): Result<ReleaseInfo> = withContext(Dispatchers.IO) {
        val origin = "$GITHUB_API/repos/$repoOwner/$repoName/releases/latest"
        var lastError: Exception? = null
        for (mirror in mirrorCandidates()) {
            try {
                val req = Request.Builder()
                    .url(proxied(mirror, origin))
                    .header("Accept", "application/vnd.github+json")
                    .header("User-Agent", "RustAndroid-Updater")
                    .build()
                client.newCall(req).execute().use { resp ->
                    if (!resp.isSuccessful) {
                        lastError = Exception("检查更新失败: HTTP ${resp.code}")
                        return@use
                    }
                    val body = resp.body?.string()
                    if (body.isNullOrBlank()) {
                        lastError = Exception("响应为空")
                        return@use
                    }
                    val json = org.json.JSONObject(body)
                    val tag = json.optString("tag_name", "")
                    if (tag.isBlank()) {
                        lastError = Exception("响应缺少 tag_name")
                        return@use
                    }
                    val assets = json.optJSONArray("assets") ?: JSONArray()
                    var apkUrl: String? = null
                    for (i in 0 until assets.length()) {
                        val a = assets.getJSONObject(i)
                        if (a.optString("name", "").endsWith(".apk")) {
                            apkUrl = a.optString("browser_download_url")
                            break
                        }
                    }
                    preferredMirror = mirror
                    return@withContext Result.success(ReleaseInfo(
                        tag = tag,
                        version = tag.removePrefix("v"),
                        downloadUrl = apkUrl,
                        notes = json.optString("body", ""),
                        publishedAt = json.optString("published_at", ""),
                    ))
                }
            } catch (e: Exception) {
                lastError = e
            }
        }
        Result.failure(lastError ?: Exception("检查更新失败"))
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

    /** 下载 APK 到私有目录，返回本地文件（经国内加速镜像，失败自动切换节点） */
    suspend fun downloadApk(
        url: String,
        fileName: String,
        onProgress: (percent: Int) -> Unit,
    ): Result<File> = withContext(Dispatchers.IO) {
        val dir = File(appContext.filesDir, "updates").apply { if (!exists()) mkdirs() }
        val target = File(dir, fileName)
        val tmp = File(dir, "$fileName.part")
        var lastError: Exception? = null
        for (mirror in mirrorCandidates()) {
            try {
                val req = Request.Builder().url(proxied(mirror, url)).build()
                downloadClient.newCall(req).execute().use { resp ->
                    if (!resp.isSuccessful) {
                        lastError = Exception("下载失败: HTTP ${resp.code}")
                        return@use
                    }
                    val body = resp.body
                    if (body == null) {
                        lastError = Exception("下载内容为空")
                        return@use
                    }
                    val total = body.contentLength()
                    tmp.delete()
                    body.byteStream().use { input ->
                        tmp.outputStream().use { output ->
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
                    if (!isApk(tmp)) {
                        lastError = Exception("节点返回了非 APK 内容")
                        tmp.delete()
                        return@use
                    }
                    target.delete()
                    if (tmp.renameTo(target)) {
                        preferredMirror = mirror
                        return@withContext Result.success(target)
                    }
                    lastError = Exception("写入文件失败")
                }
            } catch (e: Exception) {
                lastError = e
                tmp.delete()
            }
        }
        tmp.delete()
        Result.failure(Exception("下载失败（已尝试 ${MIRRORS.size} 个加速节点）: ${lastError?.message}"))
    }

    /** 调起系统安装器（需 REQUEST_INSTALL_PACKAGES 权限 + 用户授权） */
    fun installApk(file: File) {
        val uri: Uri = FileProvider.getUriForFile(
            appContext, "${appContext.packageName}.fileprovider", file
        )
        val intent = Intent(Intent.ACTION_VIEW).apply {
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION
            setDataAndType(uri, "application/vnd.android.package-archive")
        }
        appContext.startActivity(intent)
    }
}
