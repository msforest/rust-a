package com.a.rustandroid.ui.detail

/**
 * 纯 Kotlin Markdown → HTML 渲染器，覆盖报告使用的语法子集：
 * 标题、表格、有序/无序列表、粗体、行内代码、引用、水平线、段落。
 *
 * 不依赖 WebView 内 JS 执行，且主循环保证游标单调递增，避免个别含 `|` 的
 * 普通文本行触发渲染死循环导致 WebView 白屏。
 */
internal object MarkdownRenderer {

    private val HEADING = Regex("^(#{1,6})\\s+(.*)$")
    private val TABLE_SEP = Regex("^\\s*\\|?\\s*:?-+:?\\s*(\\|\\s*:?-+:?\\s*)+\\|?\\s*$")
    private val UL = Regex("^\\s*[-*]\\s+")
    private val OL = Regex("^\\s*\\d+\\.\\s+")
    private val INLINE_CODE = Regex("`([^`]+)`")
    private val BOLD = Regex("\\*\\*([^*]+)\\*\\*")

    fun render(md: String): String {
        val lines = md.replace("\r\n", "\n").replace('\r', '\n').split('\n')
        val out = StringBuilder()
        var i = 0
        while (i < lines.size) {
            val before = i
            val line = lines[i]
            if (line.isBlank()) {
                i++
                continue
            }

            // 水平线（表格分隔行含 |，不会误命中）
            if (isHorizontalRule(line)) {
                out.append("<hr>\n")
                i++
                continue
            }

            // 标题
            val heading = HEADING.find(line)
            if (heading != null) {
                val level = heading.groupValues[1].length
                out.append("<h").append(level).append('>')
                    .append(inline(heading.groupValues[2]))
                    .append("</h").append(level).append(">\n")
                i++
                continue
            }

            // 表格：当前行含 | 且下一行是分隔行
            if (line.contains('|') && i + 1 < lines.size && TABLE_SEP.matches(lines[i + 1])) {
                val header = splitRow(line)
                i += 2
                val rows = mutableListOf<List<String>>()
                while (i < lines.size && lines[i].isNotBlank() && lines[i].contains('|')) {
                    rows.add(splitRow(lines[i]))
                    i++
                }
                out.append("<table><thead><tr>")
                header.forEach { out.append("<th>").append(inline(it)).append("</th>") }
                out.append("</tr></thead><tbody>")
                rows.forEach { row ->
                    out.append("<tr>")
                    row.forEach { out.append("<td>").append(inline(it)).append("</td>") }
                    out.append("</tr>")
                }
                out.append("</tbody></table>\n")
                continue
            }

            // 引用
            if (line.trimStart().startsWith(">")) {
                val quote = mutableListOf<String>()
                while (i < lines.size && lines[i].trimStart().startsWith(">")) {
                    quote.add(lines[i].trimStart().removePrefix(">").trimStart(' '))
                    i++
                }
                out.append("<blockquote>").append(inline(quote.joinToString(" ")))
                    .append("</blockquote>\n")
                continue
            }

            // 无序列表
            if (UL.containsMatchIn(line)) {
                out.append("<ul>\n")
                while (i < lines.size && UL.containsMatchIn(lines[i])) {
                    out.append("<li>")
                        .append(inline(UL.replaceFirst(lines[i], "")))
                        .append("</li>\n")
                    i++
                }
                out.append("</ul>\n")
                continue
            }

            // 有序列表
            if (OL.containsMatchIn(line)) {
                out.append("<ol>\n")
                while (i < lines.size && OL.containsMatchIn(lines[i])) {
                    out.append("<li>")
                        .append(inline(OL.replaceFirst(lines[i], "")))
                        .append("</li>\n")
                    i++
                }
                out.append("</ol>\n")
                continue
            }

            // 普通段落：合并连续的非块级行；含 | 的普通文本也在这里正常渲染
            val para = mutableListOf<String>()
            while (i < lines.size && lines[i].isNotBlank() && !isBlockStart(lines[i], lines, i)) {
                para.add(lines[i].trim())
                i++
            }
            if (para.isNotEmpty()) {
                out.append("<p>").append(inline(para.joinToString(" "))).append("</p>\n")
            }

            // 兜底：任何未识别行都必须推进游标，绝不允许死循环
            if (i == before) i++
        }
        return out.toString()
    }

    private fun isHorizontalRule(line: String): Boolean {
        val t = line.trim()
        if (t.length < 3 || t.contains('|')) return false
        return t.all { it == '-' || it == ' ' || it == '*' } && t.count { it == '-' } >= 3
    }

    private fun isBlockStart(line: String, lines: List<String>, idx: Int): Boolean {
        if (isHorizontalRule(line)) return true
        if (HEADING.containsMatchIn(line)) return true
        if (line.trimStart().startsWith(">")) return true
        if (UL.containsMatchIn(line) || OL.containsMatchIn(line)) return true
        return line.contains('|') && idx + 1 < lines.size && TABLE_SEP.matches(lines[idx + 1])
    }

    private fun splitRow(line: String): List<String> =
        line.trim().removePrefix("|").removeSuffix("|").split('|').map { it.trim() }

    private fun inline(raw: String): String {
        var s = escapeHtml(raw)
        s = INLINE_CODE.replace(s, "<code>$1</code>")
        s = BOLD.replace(s, "<strong>$1</strong>")
        return s
    }

    private fun escapeHtml(s: String): String = s
        .replace("&", "&amp;")
        .replace("<", "&lt;")
        .replace(">", "&gt;")
        .replace("\"", "&quot;")
        .replace("'", "&#39;")
}
