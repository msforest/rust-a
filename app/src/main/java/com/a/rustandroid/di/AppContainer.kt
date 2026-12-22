package com.a.rustandroid.di

import android.content.Context
import com.a.rustandroid.data.local.ConfigStore
import com.a.rustandroid.data.local.LedgerStore
import com.a.rustandroid.data.local.ReportStore
import com.a.rustandroid.data.local.SectorLeaderStore
import com.a.rustandroid.data.repository.ReportRepository
import com.a.rustandroid.data.repository.SectorLeaderRepository

/** 轻量手动依赖容器（避免注解处理器带来的构建复杂度）。 */
class AppContainer(context: Context) {
    private val appContext = context.applicationContext

    val reportStore by lazy { ReportStore(appContext) }
    val configStore by lazy { ConfigStore(appContext) }
    val ledgerStore by lazy { LedgerStore(appContext) }
    val reportRepository by lazy { ReportRepository(reportStore) }
    val sectorLeaderStore by lazy { SectorLeaderStore(appContext) }
    val sectorLeaderRepository by lazy { SectorLeaderRepository(sectorLeaderStore) }
}
