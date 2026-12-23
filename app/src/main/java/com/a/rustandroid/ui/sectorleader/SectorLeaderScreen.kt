package com.a.rustandroid.ui.sectorleader

import androidx.compose.runtime.*
import androidx.lifecycle.viewmodel.compose.viewModel
import com.a.rustandroid.di.AppContainer
import com.a.rustandroid.ui.common.ReportListScreen

/** 板块龙头页：生成按钮 + 报告卡片列表（资金→板块→龙头三步漏斗） */
@Composable
fun SectorLeaderScreen(
    container: AppContainer,
    onOpenDetail: (String) -> Unit,
) {
    val vm: SectorLeaderViewModel = viewModel(
        factory = SectorLeaderViewModel.factory(container.sectorLeaderRepository)
    )
    val dates by vm.dates.collectAsState()
    val isGenerating by vm.isGenerating.collectAsState()
    val progress by vm.progress.collectAsState()
    val message by vm.message.collectAsState()

    ReportListScreen(
        title = "板块龙头",
        emptyHint = "点击右下角「生成」创建今日筛选",
        dates = dates,
        isGenerating = isGenerating,
        progress = progress,
        message = message,
        summary = { container.sectorLeaderRepository.summary(it) },
        onGenerate = { vm.generate() },
        onOpenDetail = onOpenDetail,
        onDelete = { vm.delete(it) },
        onConsumeMessage = { vm.consumeMessage() },
    )
}
