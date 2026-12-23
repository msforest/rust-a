package com.a.rustandroid.ui.sectorleader

import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import com.a.rustandroid.bridge.RustBridge
import com.a.rustandroid.data.repository.SectorLeaderRepository
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

class SectorLeaderViewModel(private val repo: SectorLeaderRepository) : ViewModel() {

    private val _dates = MutableStateFlow<List<String>>(emptyList())
    val dates: StateFlow<List<String>> = _dates

    private val _isGenerating = MutableStateFlow(false)
    val isGenerating: StateFlow<Boolean> = _isGenerating

    private val _progress = MutableStateFlow(0 to "")
    val progress: StateFlow<Pair<Int, String>> = _progress

    private val _message = MutableStateFlow<String?>(null)
    val message: StateFlow<String?> = _message

    init {
        refresh()
    }

    fun refresh() {
        _dates.value = repo.listDates()
    }

    fun generate() {
        if (_isGenerating.value) return
        viewModelScope.launch {
            _isGenerating.value = true
            _progress.value = 0 to "准备中..."
            _message.value = null
            try {
                val date = RustBridge.today()
                repo.generate(date) { percent, msg ->
                    _progress.value = percent to msg
                }
                _message.value = "✅ 板块龙头报告已生成"
                refresh()
            } catch (e: Exception) {
                _message.value = "❌ 生成失败：${e.message}"
            } finally {
                _isGenerating.value = false
            }
        }
    }

    fun delete(date: String) {
        val ok = repo.delete(date)
        _message.value = if (ok) "已删除 $date 板块龙头报告" else "删除失败：$date"
        refresh()
    }

    fun consumeMessage() {
        _message.value = null
    }

    companion object {
        fun factory(repo: SectorLeaderRepository) = object : ViewModelProvider.Factory {
            @Suppress("UNCHECKED_CAST")
            override fun <T : ViewModel> create(modelClass: Class<T>): T {
                return SectorLeaderViewModel(repo) as T
            }
        }
    }
}
