package com.a.rustandroid.ui.detail

import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView

/** 报告详情页：在 Kotlin 侧完成 Markdown → HTML 渲染后交由 WebView 展示，不执行页面脚本。 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DetailScreen(title: String, markdown: String, onBack: () -> Unit) {
    val html = remember(markdown) { buildHtml(markdown) }

    Scaffold(topBar = {
        TopAppBar(
            title = { Text(title) },
            navigationIcon = {
                IconButton(onClick = onBack) {
                    Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "返回")
                }
            }
        )
    }) { padding ->
        // 切换报告时强制重建 WebView，避免复用已卡死的渲染实例
        key(title, markdown) {
            AndroidView(
                factory = { ctx ->
                    WebView(ctx).apply {
                        settings.javaScriptEnabled = false
                        webViewClient = WebViewClient()
                        loadDataWithBaseURL(
                            "file:///android_asset/", html, "text/html", "UTF-8", null
                        )
                    }
                },
                modifier = Modifier.padding(padding).fillMaxSize(),
            )
        }
    }
}

/** 套一层移动端样式，正文由 MarkdownRenderer 直接生成 HTML。 */
private fun buildHtml(markdown: String): String {
    val body = MarkdownRenderer.render(markdown)
    return """
    <!DOCTYPE html>
    <html><head><meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <style>
      body { font-family: -apple-system, "Noto Sans SC", sans-serif; margin: 16px;
             line-height: 1.7; color: #222; font-size: 15px; }
      h1 { font-size: 22px; border-bottom: 2px solid #c62828; padding-bottom: 8px; }
      h2 { font-size: 19px; color: #c62828; margin-top: 28px;
           border-left: 4px solid #c62828; padding-left: 10px; }
      h3 { font-size: 16px; margin-top: 20px; }
      table { border-collapse: collapse; width: 100%; margin: 12px 0; font-size: 13px; }
      th, td { border: 1px solid #ddd; padding: 6px 8px; text-align: left; }
      th { background: #f5f5f5; }
      tr:nth-child(even) { background: #fafafa; }
      blockquote { border-left: 4px solid #ff9800; background: #fff8e1;
                   margin: 12px 0; padding: 8px 12px; color: #666; }
      code { background: #f5f5f5; padding: 1px 4px; border-radius: 3px; }
    </style>
    </head><body>
    $body
    </body></html>
    """.trimIndent()
}
