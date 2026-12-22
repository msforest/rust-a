package com.a.rustandroid.data.local

import android.content.Context
import java.io.File

/**
 * 板块龙头报告本地存储：与复盘报告同目录但用独立文件名后缀，互不干扰。
 * 文件名 <date>-板块龙头.md。
 */
class SectorLeaderStore(private val context: Context) {

    private val reportsDir: File
        get() = File(context.filesDir, "reports").apply { if (!exists()) mkdirs() }

    private fun fileOf(date: String) = File(reportsDir, "$date-板块龙头.md")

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
        return reportsDir.listFiles { f -> f.name.endsWith("-板块龙头.md") }
            ?.map { it.name.removeSuffix("-板块龙头.md") }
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
