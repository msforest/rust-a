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
import com.a.rustandroid.ui.settings.update.UpdateDialog
import com.a.rustandroid.ui.settings.update.UpdateManager
import kotlinx.coroutines.launch

/** 全局入口：设置 / 管理页。三个模块中自动更新可用，另两个占位。 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen(onBack: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val updateManager = remember { UpdateManager(context) }

    var showUpdate by remember { mutableStateOf(false) }
    var showPlaceholder by remember { mutableStateOf<String?>(null) }

    Scaffold(topBar = {
        TopAppBar(
            title = { Text("设置与管理") },
            navigationIcon = {
                IconButton(onClick = onBack) {
                    Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "返回")
                }
            },
        )
    }) { padding ->
        Column(
            modifier = Modifier.padding(padding).fillMaxSize().verticalScroll(rememberScrollState()),
        ) {
            val version = try {
                context.packageManager.getPackageInfo(context.packageName, 0).versionName
            } catch (e: PackageManager.NameNotFoundException) {
                BuildConfig.VERSION_NAME
            }
            ListItem(
                headlineContent = { Text("自动更新 App") },
                supportingContent = { Text("检查 GitHub 最新版本并更新 · 当前 v$version") },
                modifier = Modifier.clickable { showUpdate = true },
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

    if (showUpdate) {
        UpdateDialog(
            manager = updateManager,
            currentVersion = BuildConfig.VERSION_NAME,
            onDismiss = { showUpdate = false },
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
