package com.a.rustandroid.ui.settings.datasource

import androidx.compose.material3.Text
import androidx.compose.runtime.Composable

/**
 * 数据源配置（占位）。后期启用：可视化配置各数据源 URL / 开关 / 优先级，
 * 写入 ConfigStore，Rust config.rs 改为运行时读取。
 */
@Composable
fun DataSourceSettingsPlaceholder() {
    Text("数据源配置 - 占位模块")
}
