package com.a.rustandroid

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.a.rustandroid.di.AppContainer
import com.a.rustandroid.ui.detail.DetailScreen
import com.a.rustandroid.ui.morning.MorningScreen
import com.a.rustandroid.ui.review.ReviewScreen
import com.a.rustandroid.ui.sectorleader.SectorLeaderScreen
import com.a.rustandroid.ui.settings.SettingsScreen
import com.a.rustandroid.ui.tailbuy.TailBuyScreen

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val container = (application as RustAndroidApp).container
        setContent { AppRoot(container) }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AppRoot(container: AppContainer) {
    var tab by remember { mutableIntStateOf(1) } // 默认今日复盘
    // 详情页：kind = review / sector / morning / tail
    var detail by remember { mutableStateOf<Pair<String, String>?>(null) }
    var showSettings by remember { mutableStateOf(false) }

    // 安卓系统返回键：详情页 > 设置页 > 主界面，逐级回退；主界面不拦截，交系统默认退出
    BackHandler(enabled = detail != null || showSettings) {
        if (detail != null) {
            detail = null
        } else if (showSettings) {
            showSettings = false
        }
    }

    MaterialTheme(colorScheme = lightColorScheme(
        primary = androidx.compose.ui.graphics.Color(0xFFC62828),
    )) {
        Surface(modifier = Modifier.fillMaxSize()) {
            if (detail != null) {
                val (kind, date) = detail!!
                val markdown = when (kind) {
                    "sector" -> container.sectorLeaderStore.load(date)
                    "morning" -> container.morningStore.load(date)
                    "tail" -> container.tailBuyStore.load(date)
                    else -> container.reportStore.load(date)
                } ?: "# 报告加载失败"
                val title = when (kind) {
                    "sector" -> "$date 板块龙头"
                    "morning" -> "$date 今日早盘"
                    "tail" -> "$date 尾盘买入"
                    else -> "$date 复盘"
                }
                DetailScreen(
                    title = title,
                    markdown = markdown,
                    onBack = { detail = null },
                )
            } else if (showSettings) {
                SettingsScreen(container = container, onBack = { showSettings = false })
            } else {
                Scaffold(
                    topBar = {
                        TopAppBar(
                            title = { Text(stringResource(R.string.app_name)) },
                            actions = {
                                IconButton(onClick = { showSettings = true }) {
                                    Icon(Icons.Default.Settings, contentDescription = "设置")
                                }
                            },
                        )
                    },
                    bottomBar = {
                        NavigationBar {
                            tabs.forEachIndexed { index, item ->
                                NavigationBarItem(
                                    selected = tab == index,
                                    onClick = { tab = index },
                                    icon = { Icon(item.icon, contentDescription = item.label) },
                                    label = { Text(item.label) },
                                )
                            }
                        }
                    },
                ) { padding ->
                    Box(modifier = Modifier.padding(padding)) {
                        when (tab) {
                            0 -> MorningScreen(container, onOpenDetail = { detail = "morning" to it })
                            1 -> ReviewScreen(container, onOpenDetail = { detail = "review" to it })
                            2 -> SectorLeaderScreen(container, onOpenDetail = { detail = "sector" to it })
                            3 -> TailBuyScreen(container, onOpenDetail = { detail = "tail" to it })
                        }
                    }
                }
            }
        }
    }
}

private data class TabItem(val label: String, val icon: ImageVector)
private val tabs = listOf(
    TabItem("今日早盘", Icons.Default.WbSunny),
    TabItem("今日复盘", Icons.Default.Assessment),
    TabItem("板块龙头", Icons.Default.Star),
    TabItem("尾盘买入", Icons.Default.ShoppingCart),
)
