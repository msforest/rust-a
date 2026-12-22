package com.a.rustandroid.ui.detail

import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView

/** 报告详情页：WebView 渲染 Markdown。title 与 markdown 由调用方提供，复盘/板块龙头共用。 */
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
        AndroidView(
            factory = { ctx ->
                WebView(ctx).apply {
                    settings.javaScriptEnabled = true
                    webViewClient = WebViewClient()
                }
            },
            modifier = Modifier.padding(padding).fillMaxSize(),
            update = { webView ->
                webView.loadDataWithBaseURL(
                    "file:///android_asset/", html, "text/html", "UTF-8", null
                )
            }
        )
    }
}

/** 用 marked.js 把 Markdown 转成 HTML，套一层移动端样式 */
private fun buildHtml(markdown: String): String {
    // 转义注入风险：marked 会处理，但先转义 </script> 防止脚本逃逸
    val safe = markdown.replace("</script", "<\\/script")
    val escapedMarkdown = org.json.JSONObject.quote(safe)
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
    <div id="content"></div>
    <script src="marked.min.js"></script>
    <script>
      var md = $escapedMarkdown;
      document.getElementById('content').innerHTML = marked.parse(md);
    </script>
    </body></html>
    """.trimIndent()
}
