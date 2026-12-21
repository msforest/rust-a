package com.a.rustandroid.ui.settings.ledger

import androidx.compose.material3.Text
import androidx.compose.runtime.Composable

/**
 * 持仓台账添加（占位）。后期启用：录入表单 + LedgerStore 持久化，
 * 复用 domain/position.rs 的 Position 模型，供将来恢复持仓分析。
 */
@Composable
fun LedgerSettingsPlaceholder() {
    Text("持仓台账添加 - 占位模块")
}
