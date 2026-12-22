package com.a.rustandroid.ui.sectorleader

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import com.a.rustandroid.di.AppContainer

/** 板块龙头页：生成按钮 + 报告卡片列表（资金→板块→龙头三步漏斗） */
@OptIn(ExperimentalMaterial3Api::class)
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

    val snackbarHostState = remember { SnackbarHostState() }
    LaunchedEffect(message) {
        message?.let {
            snackbarHostState.showSnackbar(it)
            vm.consumeMessage()
        }
    }

    Scaffold(
        snackbarHost = { SnackbarHost(snackbarHostState) },
        topBar = { TopAppBar(title = { Text("板块龙头") }) },
        floatingActionButton = {
            FloatingActionButton(onClick = { vm.generate() }) {
                Text(if (isGenerating) "生成中" else "生成")
            }
        }
    ) { padding ->
        Box(modifier = Modifier.padding(padding).fillMaxSize()) {
            if (dates.isEmpty()) {
                Column(
                    modifier = Modifier.align(Alignment.Center),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Text("暂无板块龙头报告", style = MaterialTheme.typography.titleMedium)
                    Spacer(Modifier.height(8.dp))
                    Text("点击右下角「生成」创建今日筛选", style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            } else {
                LazyColumn(
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(16.dp, 16.dp, 16.dp, 80.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    items(dates, key = { it }) { date ->
                        ReportCard(
                            date = date,
                            summary = container.sectorLeaderRepository.summary(date),
                            onClick = { onOpenDetail(date) },
                        )
                    }
                }
            }

            if (isGenerating) {
                Column(
                    modifier = Modifier.align(Alignment.Center)
                        .fillMaxWidth(0.8f),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    CircularProgressIndicator(progress = { progress.first / 100f })
                    Spacer(Modifier.height(12.dp))
                    Text("${progress.first}%  ${progress.second}", style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}

@Composable
private fun ReportCard(date: String, summary: String, onClick: () -> Unit) {
    Card(
        modifier = Modifier.fillMaxWidth().clickable(onClick = onClick),
        elevation = CardDefaults.cardElevation(defaultElevation = 2.dp),
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Text(date, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
            Spacer(Modifier.height(6.dp))
            Text(summary, style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2)
        }
    }
}
