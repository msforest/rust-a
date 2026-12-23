package com.a.rustandroid.bridge

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Rust 桥接封装（防腐层）。
 * 上层不直接依赖 uniffi 生成的包级函数，统一走这里，
 * 这样即使 Rust 内部重构或绑定变化，只改这一处。
 *
 * uniffi 生成的函数（同包 com.a.rustandroid.bridge）：
 *   coreGenerateReport(date, callback): String  (suspend)
 *   coreGenerateSectorLeaders(date, callback): String  (suspend)
 *   coreGenerateMorning(date, callback): String  (suspend)
 *   coreGenerateTailBuy(date, callback): String  (suspend)
 *   coreToday(): String
 *   coreReportFilename(date): String / coreSectorLeaderFilename(date)
 *   coreMorningFilename(date): String / coreTailBuyFilename(date)
 */
object RustBridge {

    suspend fun generateReport(
        date: String,
        onProgress: (Int, String) -> Unit,
    ): String = withContext(Dispatchers.IO) {
        val callback = object : ReportProgress {
            override fun onProgress(percent: Int, message: String) {
                onProgress(percent, message)
            }
        }
        coreGenerateReport(date, callback)
    }

    suspend fun generateSectorLeaders(
        date: String,
        onProgress: (Int, String) -> Unit,
    ): String = withContext(Dispatchers.IO) {
        val callback = object : ReportProgress {
            override fun onProgress(percent: Int, message: String) {
                onProgress(percent, message)
            }
        }
        coreGenerateSectorLeaders(date, callback)
    }

    suspend fun generateMorning(
        date: String,
        onProgress: (Int, String) -> Unit,
    ): String = withContext(Dispatchers.IO) {
        val callback = object : ReportProgress {
            override fun onProgress(percent: Int, message: String) {
                onProgress(percent, message)
            }
        }
        coreGenerateMorning(date, callback)
    }

    suspend fun generateTailBuy(
        date: String,
        onProgress: (Int, String) -> Unit,
    ): String = withContext(Dispatchers.IO) {
        val callback = object : ReportProgress {
            override fun onProgress(percent: Int, message: String) {
                onProgress(percent, message)
            }
        }
        coreGenerateTailBuy(date, callback)
    }

    fun today(): String = coreToday()

    fun reportFilename(date: String): String = coreReportFilename(date)

    fun sectorLeaderFilename(date: String): String = coreSectorLeaderFilename(date)

    fun morningFilename(date: String): String = coreMorningFilename(date)

    fun tailBuyFilename(date: String): String = coreTailBuyFilename(date)
}
