package com.a.rustandroid.ui.settings

import android.content.pm.PackageManager
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import com.a.rustandroid.BuildConfig
import com.a.rustandroid.di.AppContainer
import com.a.rustandroid.ui.settings.update.UpdateManager

/** 全局入口：设置 / 管理页。三个模块中自动更新可用，另两个占位。 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen(
    container: AppContainer,
    onBack: () -> Unit,
) {
    val context = LocalContext.current
    val updateManager = container.updateManager
    val updateState by updateManager.state.collectAsState()
    val snackbarHostState = remember { SnackbarHostState() }
    var showPlaceholder by remember { mutableStateOf<String?>(null) }

    val version = try {
        context.packageManager.getPackageInfo(context.packageName, 0).versionName
    } catch (e: PackageManager.NameNotFoundException) {
        BuildConfig.VERSION_NAME
    }

    // 检查结果与下载失败用轻量 Snackbar 提示，不阻塞界面
    LaunchedEffect(updateState) {
        when (val s = updateState) {
            is UpdateManager.State.UpToDate -> {
                snackbarHostState.showSnackbar("已是最新版本 v${s.version}")
                updateManager.acknowledge()
            }
            is UpdateManager.State.Failed -> {
                val result = snackbarHostState.showSnackbar(
                    message = "更新失败：${s.message}",
                    actionLabel = "重试",
                )
                if (result == SnackbarResult.ActionPerformed) {
                    updateManager.requestUpdate(BuildConfig.VERSION_NAME)
                } else {
                    updateManager.acknowledge()
                }
            }
            else -> Unit
        }
    }

    val updateHint = when (val s = updateState) {
        is UpdateManager.State.Checking -> "正在检查新版本… · 当前 v$version"
        is UpdateManager.State.Downloading -> "后台下载 v${s.version} (${s.progress}%)… · 当前 v$version"
        is UpdateManager.State.Ready -> "v${s.version} 已下载完成，点击查看安装 · 当前 v$version"
        else -> "检查 GitHub 最新版本并在后台静默下载 · 当前 v$version"
    }

    Scaffold(
        snackbarHost = { SnackbarHost(snackbarHostState) },
        topBar = {
            TopAppBar(
                title = { Text("设置与管理") },
                navigationIcon = {
                    IconButton(onClick = onBack) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "返回")
                    }
                },
            )
        }
    ) { padding ->
        Column(
            modifier = Modifier.padding(padding).fillMaxSize().verticalScroll(rememberScrollState()),
        ) {
            ListItem(
                headlineContent = { Text("自动更新 App") },
                supportingContent = { Text(updateHint) },
                modifier = Modifier.clickable { updateManager.requestUpdate(BuildConfig.VERSION_NAME) },
            )
            HorizontalDivider()
            ListItem(
                headlineContent = { Text("配置接口数据源") },
                supportingContent = { Text("占位 · 后期可视化配置行情接口") },
                modifier = Modifier.clickable { showPlaceholder = "配置接口数据源" },
            )
            HorizontalDivider()
            ListItem(
                headlineContent = { Text("持仓台账添加") },
                supportingContent = { Text("占位 · 后期录入持仓数据") },
                modifier = Modifier.clickable { showPlaceholder = "持仓台账添加" },
            )
        }
    }

    // 下载完成后才弹出「是否安装」确认框
    val ready = updateState as? UpdateManager.State.Ready
    ready?.let { s ->
        AlertDialog(
            onDismissRequest = { updateManager.acknowledge() },
            title = { Text("更新已下载完成") },
            text = {
                Column {
                    Text("新版本 v${s.version} 已下载完成，是否立即安装？")
                    if (s.notes.isNotBlank()) {
                        Spacer(Modifier.height(8.dp))
                        Text(
                            s.notes.take(300),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    updateManager.installApk(s.file)
                    updateManager.acknowledge()
                }) { Text("立即安装") }
            },
            dismissButton = {
                TextButton(onClick = { updateManager.acknowledge() }) { Text("稍后安装") }
            },
        )
    }

    showPlaceholder?.let { name ->
        AlertDialog(
            onDismissRequest = { showPlaceholder = null },
            title = { Text(name) },
            text = { Text("该功能为占位模块，将在后续版本开放。\n\n架构与数据骨架已预留，启用时无需重构。") },
            confirmButton = { TextButton(onClick = { showPlaceholder = null }) { Text("知道了") } },
        )
    }
}
