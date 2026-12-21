package com.a.rustandroid.data.local

import android.content.Context

/**
 * 配置存储（占位+骨架）：数据源配置入口后期启用时使用。
 * 本期只提供读写能力，UI 为占位。
 */
class ConfigStore(private val context: Context) {
    private val prefs = context.getSharedPreferences("config", Context.MODE_PRIVATE)

    fun getString(key: String, default: String): String = prefs.getString(key, default) ?: default

    fun putString(key: String, value: String) = prefs.edit().putString(key, value).apply()

    fun getBool(key: String, default: Boolean): Boolean = prefs.getBoolean(key, default)

    fun putBool(key: String, value: Boolean) = prefs.edit().putBoolean(key, value).apply()
}
