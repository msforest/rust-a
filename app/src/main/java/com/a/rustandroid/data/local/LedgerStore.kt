package com.a.rustandroid.data.local

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject

/**
 * 持仓台账存储（本期只做数据骨架，不参与报告生成）。
 * 字段对应 Python 台账 + domain/position.rs：代码/名称/建仓日/成本/仓位/止损/逻辑。
 */
class LedgerStore(private val context: Context) {
    private val prefs = context.getSharedPreferences("ledger", Context.MODE_PRIVATE)

    fun list(): List<Position> {
        val raw = prefs.getString("positions", "[]") ?: "[]"
        val arr = JSONArray(raw)
        return (0 until arr.length()).map { i ->
            val o = arr.getJSONObject(i)
            Position(
                code = o.optString("code"),
                name = o.optString("name"),
                openDate = o.optString("openDate"),
                cost = o.optDouble("cost", 0.0),
                weightPct = if (o.has("weightPct")) o.optDouble("weightPct") else null,
                stopLoss = if (o.has("stopLoss")) o.optDouble("stopLoss") else null,
                logic = o.optString("logic"),
            )
        }
    }

    fun saveAll(positions: List<Position>) {
        val arr = JSONArray()
        positions.forEach { p ->
            val o = JSONObject()
            o.put("code", p.code)
            o.put("name", p.name)
            o.put("openDate", p.openDate)
            o.put("cost", p.cost)
            p.weightPct?.let { o.put("weightPct", it) }
            p.stopLoss?.let { o.put("stopLoss", it) }
            o.put("logic", p.logic)
            arr.put(o)
        }
        prefs.edit().putString("positions", arr.toString()).apply()
    }

    data class Position(
        val code: String,
        val name: String,
        val openDate: String,
        val cost: Double,
        val weightPct: Double?,
        val stopLoss: Double?,
        val logic: String,
    )
}
