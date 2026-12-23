package com.a.rustandroid.ui.tailbuy

import androidx.compose.runtime.*
import androidx.lifecycle.viewmodel.compose.viewModel
import com.a.rustandroid.di.AppContainer
import com.a.rustandroid.ui.common.ReportListScreen

/** 尾盘买入页：14:45 规则化候选筛选（大盘过滤 + 雷区 + L1 + Step4）。 */
@Composable
fun TailBuyScreen(
    container: AppContainer,
    onOpenDetail: (String) -> Unit,
) {
    val vm: TailBuyViewModel = viewModel(
        factory = TailBuyViewModel.factory(container.tailBuyRepository)
    )
    val dates by vm.dates.collectAsState()
    val isGenerating by vm.isGenerating.collectAsState()
    val progress by vm.progress.collectAsState()
    val message by vm.message.collectAsState()

    ReportListScreen(
        title = "尾盘买入",
        emptyHint = "点击右下角「生成」执行尾盘规则筛选",
        dates = dates,
        isGenerating = isGenerating,
        progress = progress,
        message = message,
        summary = { container.tailBuyRepository.summary(it) },
        onGenerate = { vm.generate() },
        onOpenDetail = onOpenDetail,
        onDelete = { vm.delete(it) },
        onConsumeMessage = { vm.consumeMessage() },
    )
}
