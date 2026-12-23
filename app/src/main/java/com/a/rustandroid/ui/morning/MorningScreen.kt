package com.a.rustandroid.ui.morning

import androidx.compose.runtime.*
import androidx.lifecycle.viewmodel.compose.viewModel
import com.a.rustandroid.di.AppContainer
import com.a.rustandroid.ui.common.ReportListScreen

/** 今日早盘页：盘前速览报告（隔夜外盘 + 昨日回顾 + 今日事件 + 隔夜要闻）。 */
@Composable
fun MorningScreen(
    container: AppContainer,
    onOpenDetail: (String) -> Unit,
) {
    val vm: MorningViewModel = viewModel(
        factory = MorningViewModel.factory(container.morningRepository)
    )
    val dates by vm.dates.collectAsState()
    val isGenerating by vm.isGenerating.collectAsState()
    val progress by vm.progress.collectAsState()
    val message by vm.message.collectAsState()

    ReportListScreen(
        title = "今日早盘",
        emptyHint = "点击右下角「生成」创建今日早盘速览",
        dates = dates,
        isGenerating = isGenerating,
        progress = progress,
        message = message,
        summary = { container.morningRepository.summary(it) },
        onGenerate = { vm.generate() },
        onOpenDetail = onOpenDetail,
        onDelete = { vm.delete(it) },
        onConsumeMessage = { vm.consumeMessage() },
    )
}
