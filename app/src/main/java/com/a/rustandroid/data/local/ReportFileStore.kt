package com.a.rustandroid.data.local

import android.content.Context
import java.io.File

/**
 * 通用 Markdown 报告本地存储：按「日期-后缀.md」存到 filesDir/reports，
 * 与复盘/板块龙头同目录但不同后缀，互不干扰。
 */
class ReportFileStore(private val context: Context, private val suffix: String) {

    private val reportsDir: File
        get() = File(context.filesDir, "reports").apply { if (!exists()) mkdirs() }

    private fun fileOf(date: String) = File(reportsDir, "$date-$suffix.md")

    fun save(date: String, markdown: String): File {
        val file = fileOf(date)
        file.writeText(markdown, Charsets.UTF_8)
        return file
    }

    fun load(date: String): String? {
        val file = fileOf(date)
        return if (file.exists()) file.readText(Charsets.UTF_8) else null
    }

    fun listDates(): List<String> {
        return reportsDir.listFiles { f -> f.name.endsWith("-$suffix.md") }
            ?.map { it.name.removeSuffix("-$suffix.md") }
            ?.sortedDescending()
            ?: emptyList()
    }

    fun summary(date: String): String {
        val text = load(date) ?: return ""
        return text.lines()
            .map { it.trim() }
            .firstOrNull { it.isNotEmpty() && it != "---" && !it.startsWith("#") }
            ?.replace(Regex("[*#>_`]"), "")
            ?.take(60)
            ?: "暂无摘要"
    }

    fun delete(date: String): Boolean = fileOf(date).delete()
}
