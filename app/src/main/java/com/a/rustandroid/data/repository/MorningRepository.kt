package com.a.rustandroid.data.repository

import com.a.rustandroid.bridge.RustBridge
import com.a.rustandroid.data.local.ReportFileStore

/** 今日早盘：UI 与数据源之间的隔离层。 */
class MorningRepository(private val store: ReportFileStore) {

    fun listDates(): List<String> = store.listDates()

    fun loadReport(date: String): String? = store.load(date)

    fun summary(date: String): String = store.summary(date)

    fun delete(date: String): Boolean = store.delete(date)

    /** 生成并保存今日早盘报告，进度通过回调实时上报。 */
    suspend fun generate(
        date: String,
        onProgress: (percent: Int, message: String) -> Unit,
    ): String {
        val markdown = RustBridge.generateMorning(date, onProgress)
        store.save(date, markdown)
        return date
    }
}
