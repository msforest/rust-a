package com.a.rustandroid

import android.app.Application
import com.a.rustandroid.di.AppContainer

class RustAndroidApp : Application() {
    lateinit var container: AppContainer
        private set

    override fun onCreate() {
        super.onCreate()
        container = AppContainer(this)
    }
}
