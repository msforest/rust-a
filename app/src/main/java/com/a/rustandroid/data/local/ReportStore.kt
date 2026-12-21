package com.a.rustandroid.data.local

import android.content.Context
import java.io.File

/**
 * 报告本地存储：报告落 App 私有目录 files/reports/，按日期命名。
 * 列表索引通过扫描目录 + 文件名解析得到，无需单独的数据库。
 */
class ReportStore(private val context: Context) {

    private val reportsDir: File
        get() = File(context.filesDir, "reports").apply { if (!exists()) mkdirs() }

    /** 保存报告，返回文件 */
    fun save(date: String, markdown: String): File {
        val file = File(reportsDir, "$date-复盘.md")
        file.writeText(markdown, Charsets.UTF_8)
        return file
    }

    /** 读取指定日期报告 */
    fun load(date: String): String? {
        val file = File(reportsDir, "$date-复盘.md")
        return if (file.exists()) file.readText(Charsets.UTF_8) else null
    }

    /** 列出所有报告日期，按日期倒序 */
    fun listDates(): List<String> {
        return reportsDir.listFiles { f -> f.name.endsWith("-复盘.md") }
            ?.map { it.name.removeSuffix("-复盘.md") }
            ?.sortedDescending()
            ?: emptyList()
    }

    /** 读取某份报告的摘要（首个非空正文行，去掉 markdown 标记） */
    fun summary(date: String): String {
        val text = load(date) ?: return ""
        return text.lines()
            .map { it.trim() }
            .firstOrNull { it.isNotEmpty() && it != "---" && !it.startsWith("#") }
            ?.replace(Regex("[*#>_`]"), "")
            ?.take(60)
            ?: "暂无摘要"
    }

    fun delete(date: String): Boolean {
        return File(reportsDir, "$date-复盘.md").delete()
    }
}
