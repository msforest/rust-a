package com.a.rustandroid.data.repository

import com.a.rustandroid.bridge.RustBridge
import com.a.rustandroid.data.local.ReportFileStore

/** 尾盘买入：UI 与数据源之间的隔离层。 */
class TailBuyRepository(private val store: ReportFileStore) {

    fun listDates(): List<String> = store.listDates()

    fun loadReport(date: String): String? = store.load(date)

    fun summary(date: String): String = store.summary(date)

    fun delete(date: String): Boolean = store.delete(date)

    /** 生成并保存尾盘买入候选报告，进度通过回调实时上报。 */
    suspend fun generate(
        date: String,
        onProgress: (percent: Int, message: String) -> Unit,
    ): String {
        val markdown = RustBridge.generateTailBuy(date, onProgress)
        store.save(date, markdown)
        return date
    }
}
