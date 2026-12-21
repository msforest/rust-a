package com.a.rustandroid.ui.settings.update

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import kotlinx.coroutines.launch

/** 自动更新弹窗：检查版本 -> 展示信息 -> 下载 -> 安装 */
@Composable
fun UpdateDialog(
    manager: UpdateManager,
    currentVersion: String,
    onDismiss: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    var state by remember { mutableStateOf<UiState>(UiState.Checking) }

    // 自动检查
    LaunchedEffect(Unit) {
        val result = manager.checkLatest()
        state = result.fold(
            onSuccess = { release ->
                if (manager.isNewer(release.version, currentVersion)) {
                    UiState.Found(release)
                } else {
                    UiState.UpToDate(release.version)
                }
            },
            onFailure = { UiState.Error(it.message ?: "检查失败") },
        )
    }

    Dialog(onDismissRequest = onDismiss) {
        Card(modifier = Modifier.fillMaxWidth().padding(16.dp)) {
            Column(modifier = Modifier.padding(20.dp)) {
                Text("自动更新", style = MaterialTheme.typography.titleLarge)
                Spacer(Modifier.height(16.dp))

                when (val s = state) {
                    is UiState.Checking -> {
                        Row(verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) {
                            CircularProgressIndicator(modifier = Modifier.size(20.dp))
                            Spacer(Modifier.width(12.dp))
                            Text("正在检查新版本...")
                        }
                    }
                    is UiState.Error -> {
                        Text("❌ ${s.message}", color = MaterialTheme.colorScheme.error)
                        Spacer(Modifier.height(12.dp))
                        TextButton(onClick = onDismiss, modifier = Modifier.align(androidx.compose.ui.Alignment.End)) {
                            Text("关闭")
                        }
                    }
                    is UiState.UpToDate -> {
                        Text("✅ 已是最新版本 (${s.version})")
                        Spacer(Modifier.height(12.dp))
                        TextButton(onClick = onDismiss, modifier = Modifier.align(androidx.compose.ui.Alignment.End)) {
                            Text("关闭")
                        }
                    }
                    is UiState.Found -> {
                        Text("发现新版本 v${s.release.version}", style = MaterialTheme.typography.titleMedium)
                        Spacer(Modifier.height(8.dp))
                        Text("当前版本 v$currentVersion", style = MaterialTheme.typography.bodySmall)
                        if (s.release.notes.isNotBlank()) {
                            Spacer(Modifier.height(8.dp))
                            Text(
                                s.release.notes.take(300),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        Spacer(Modifier.height(16.dp))

                        when {
                            s.release.downloadUrl == null -> {
                                Text("⚠️ 该版本未附带 APK 资产", color = MaterialTheme.colorScheme.error)
                            }
                            s.downloading -> {
                                LinearProgressIndicator(progress = { s.progress / 100f }, modifier = Modifier.fillMaxWidth())
                                Spacer(Modifier.height(8.dp))
                                Text("下载中 ${s.progress}%")
                            }
                        }

                        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                            TextButton(onClick = onDismiss) { Text("取消") }
                            if (s.release.downloadUrl != null) {
                                Button(onClick = {
                                    scope.launch {
                                        state = s.copy(downloading = true, progress = 0)
                                        val result = manager.downloadApk(
                                            s.release.downloadUrl!!,
                                            "app-v${s.release.version}.apk",
                                        ) { p -> state = s.copy(downloading = true, progress = p) }
                                        result.fold(
                                            onSuccess = { file -> manager.installApk(file); onDismiss() },
                                            onFailure = { state = s.copy(downloading = false) },
                                        )
                                    }
                                }, enabled = !s.downloading) { Text("下载并安装") }
                            }
                        }
                    }
                }
            }
        }
    }
}

private sealed class UiState {
    object Checking : UiState()
    data class Error(val message: String) : UiState()
    data class UpToDate(val version: String) : UiState()
    data class Found(
        val release: UpdateManager.ReleaseInfo,
        val downloading: Boolean = false,
        val progress: Int = 0,
    ) : UiState()
}
