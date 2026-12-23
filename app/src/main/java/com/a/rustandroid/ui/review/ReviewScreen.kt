package com.a.rustandroid.ui.review

import androidx.compose.runtime.*
import androidx.lifecycle.viewmodel.compose.viewModel
import com.a.rustandroid.di.AppContainer
import com.a.rustandroid.ui.common.ReportListScreen

/** 今日复盘页：生成按钮 + 报告卡片列表 */
@Composable
fun ReviewScreen(
    container: AppContainer,
    onOpenDetail: (String) -> Unit,
) {
    val vm: ReviewViewModel = viewModel(
        factory = ReviewViewModel.factory(container.reportRepository)
    )
    val dates by vm.dates.collectAsState()
    val isGenerating by vm.isGenerating.collectAsState()
    val progress by vm.progress.collectAsState()
    val message by vm.message.collectAsState()

    ReportListScreen(
        title = "今日复盘",
        emptyHint = "点击右下角「生成」创建今日复盘",
        dates = dates,
        isGenerating = isGenerating,
        progress = progress,
        message = message,
        summary = { container.reportRepository.summary(it) },
        onGenerate = { vm.generate() },
        onOpenDetail = onOpenDetail,
        onDelete = { vm.delete(it) },
        onConsumeMessage = { vm.consumeMessage() },
    )
}
