package com.a.rustandroid

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.dp
import com.a.rustandroid.di.AppContainer
import com.a.rustandroid.ui.detail.DetailScreen
import com.a.rustandroid.ui.placeholder.PlaceholderScreen
import com.a.rustandroid.ui.review.ReviewScreen
import com.a.rustandroid.ui.settings.SettingsScreen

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
    var detailDate by remember { mutableStateOf<String?>(null) }
    var showSettings by remember { mutableStateOf(false) }

    MaterialTheme(colorScheme = lightColorScheme(
        primary = androidx.compose.ui.graphics.Color(0xFFC62828),
    )) {
        Surface(modifier = Modifier.fillMaxSize()) {
            if (detailDate != null) {
                DetailScreen(
                    date = detailDate!!,
                    store = container.reportStore,
                    onBack = { detailDate = null },
                )
            } else if (showSettings) {
                SettingsScreen(onBack = { showSettings = false })
            } else {
                Scaffold(
                    topBar = {
                        TopAppBar(
                            title = { Text("A股复盘") },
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
                            0 -> PlaceholderScreen("今日早盘")
                            1 -> ReviewScreen(container, onOpenDetail = { detailDate = it })
                            2 -> PlaceholderScreen("尾盘买入")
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
    TabItem("尾盘买入", Icons.Default.ShoppingCart),
)
