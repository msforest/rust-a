package com.a.rustandroid.data.repository

import com.a.rustandroid.bridge.RustBridge
import com.a.rustandroid.data.local.ReportStore

/** UI 与数据源之间的隔离层：UI 不直接调 Rust 或文件存储。 */
class ReportRepository(private val store: ReportStore) {

    fun listDates(): List<String> = store.listDates()

    fun loadReport(date: String): String? = store.load(date)

    fun summary(date: String): String = store.summary(date)

    fun delete(date: String): Boolean = store.delete(date)

    /**
     * 生成并保存报告。进度通过 onProgress 回调实时上报，返回保存的日期。
     */
    suspend fun generate(
        date: String,
        onProgress: (percent: Int, message: String) -> Unit,
    ): String {
        val markdown = RustBridge.generateReport(date, onProgress)
        store.save(date, markdown)
        return date
    }
}
