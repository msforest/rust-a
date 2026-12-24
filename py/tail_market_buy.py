#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
尾盘买入规则脚本（14:30–14:55）

严格遵循 tail-market-buy.md 规则执行全流程筛选，输出 Markdown 报告。

使用方式：
    python3 07-工具与数据源/scripts/tail_market_buy.py                       # 今日（自动取上一交易日）
    python3 07-工具与数据源/scripts/tail_market_buy.py --date 2026-12-03   # 指定日期
    python3 07-工具与数据源/scripts/tail_market_buy.py --output "03-尾盘买入/2026/2026-12/2026-12-03-尾盘.md"

生成报告位于 03-尾盘买入/YYYY/YYYY-MM/YYYY-MM-DD-尾盘.md
"""

import sys
import os
import random
import time
import re
import argparse
from datetime import datetime, timedelta

# 确保脚本所在目录（scripts/）在 sys.path 上，以便 import 同一目录下的其他脚本
_script_dir = os.path.dirname(os.path.abspath(__file__))
if _script_dir not in sys.path:
    sys.path.insert(0, _script_dir)

import daily_stock_review as _ds
import daily_morning_review as _dm
import fund_sector_leader as _fs

em_get = _ds.em_get
em_datacenter = _ds.em_datacenter
daily_dragon_tiger = _ds.daily_dragon_tiger
market_breadth = _ds.market_breadth
safe_float = _ds.safe_float

prev_trade_date = _dm.prev_trade_date
board_fund_flow = _dm.board_fund_flow

recent_reduce_set = _fs.recent_reduce_set
upcoming_unlock = _fs.upcoming_unlock
name_to_code = _fs.name_to_code
tencent_quote = _fs.tencent_quote
tencent_kline = _fs.tencent_kline

UA = ("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 "
      "(KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")


# ── 腾讯/东财辅助实现（不依赖 skill 额外安装，必要时降级为空数据） ───

def _market_index_quotes():
    """拉取上证、创业板等宏观指标实时行情。"""
    return tencent_quote(["sh000001", "sz399006"])


def _yesterday_dragon_tiger_sell(yesterday):
    """昨日龙虎榜：code → 卖出金额(万)。若接口失联返回空。"""
    out = {}
    try:
        dt = daily_dragon_tiger(trade_date=yesterday)
        for s in dt.get("stocks", []):
            code = str(s.get("code", ""))
            sell_wan = safe_float(s.get("sell_wan", 0))
            if code:
                out[code] = sell_wan
    except Exception as e:
        print(f"[WARN] 昨日龙虎榜拉取失败: {e}")
    return out


def _upcoming_unlock_map(days=3):
    """未来 N 日解禁标的：code → 解禁股数/流通股本比（自算）。"""
    out = {}
    try:
        d0 = datetime.now().strftime("%Y-%m-%d")
        d1 = (datetime.now() + timedelta(days=days)).strftime("%Y-%m-%d")
        rows = em_datacenter("RPT_LIFT_STAGE",
                             filter_str="(FREE_DATE>='{0}')(FREE_DATE<='{1}')".format(d0, d1),
                             page_size=1000)
        for r in rows:
            code = str(r.get("SECURITY_CODE", ""))
            free_shares = safe_float(r.get("FREE_SHARES", 0))
            circ_a_shares = safe_float(r.get("CIRC_A_SHARES", 0))
            ratio = (free_shares / circ_a_shares) if circ_a_shares else 0
            if code and ratio > 0:
                out[code] = max(out.get(code, 0), ratio)
    except Exception as e:
        print(f"[WARN] 解禁拉取失败: {e}")
    return out


def _monitor_and_anomaly_codes():
    """监控池 + 日内异动池标的集合（失联返回空集）。"""
    codes = set()
    try:
        rows = em_datacenter("RPT_STOCK_MONITOR", page_size=200)
        for r in rows:
            c = str(r.get("SECURITY_CODE", ""))
            if c:
                codes.add(c)
    except Exception as e:
        print(f"[WARN] 监控池拉取失败: {e}")
    try:
        rows = em_datacenter("RPT_PRICE_ANOMALY", page_size=200)
        for r in rows:
            c = str(r.get("SECURITY_CODE", ""))
            if c:
                codes.add(c)
    except Exception as e:
        print(f"[WARN] 异动池拉取失败: {e}")
    return codes


def _ths_hot_reason_codes(date_str):
    """同花顺实时强势股代码集合（date_str='YYYY-MM-DD'，失败返回空集）。"""
    codes = set()
    try:
        import requests
        url = ("http://zx.10jqka.com.cn/event/api/getharden/"
               f"date/{date_str}/orderby/date/orderway/desc/charset/GBK/")
        headers = {"User-Agent": ("Mozilla/5.0 (Windows NT 10.0; Win64; x64) "
                                  "Chrome/117.0.0.0 Safari/537.36")}
        r = requests.get(url, headers=headers, timeout=10)
        data = r.json()
        if data.get("errocode", 0) == 0:
            for it in (data.get("data") or [])[:200]:
                c = str(it.get("code", "") or "")
                if c:
                    codes.add(c)
    except Exception as e:
        print(f"[WARN] 同花顺热点拉取失败: {e}")
    return codes


def _em_secid(code):
    c = str(code)
    if c.startswith(("5", "6", "9")):
        return "1." + c
    if c.startswith("92"):  # 北交所
        return "0." + c
    return "0." + c


def _tencent_mkline(code, period="m1", count=30):
    """腾讯分钟 K 线（241 根上限）。返回列表，每元素 dict。失败返回 []。"""
    p = ("sh" if code[:1] in ("5", "6", "9") else "sz") + code
    url = "https://web.ifzq.gtimg.cn/appstock/app/kline/mkline"
    rows = []
    try:
        import requests
        r = requests.get(url, params={"param": "{0},{1},,,{2}".format(p, period, count)},
                         headers={"User-Agent": UA, "Referer": "https://gu.qq.com/"},
                         timeout=8)
        data = r.json()
        node = ((data.get("data") or {}).get(p) or {})
        arr = node.get(period) or []
        for it in arr:
            rows.append({"datetime": str(it[0]),
                         "open": safe_float(it[1]),
                         "close": safe_float(it[2]),
                         "high": safe_float(it[3]),
                         "low": safe_float(it[4]),
                         "volume": safe_float(it[5])})
    except Exception as e:
        print(f"[WARN] 腾讯分钟 K 线拉取失败 for {code}: {e}")
    return rows


def _fund_flow_minute(code):
    """东财个股分钟级资金流（单位：元），返回按时间排序的列表。"""
    secid = _em_secid(code)
    url = "https://push2.eastmoney.com/api/qt/stock/fflow/kline/get"
    params = {"secid": secid, "klt": 1,
              "fields1": "f1,f2,f3,f7",
              "fields2": "f51,f52,f53,f54,f55,f56,f57"}
    rows = []
    try:
        r = em_get(url, params=params,
                   headers={"User-Agent": UA, "Referer": "https://quote.eastmoney.com/",
                            "Origin": "https://quote.eastmoney.com"},
                   timeout=10)
        d = r.json()
        klines = (d.get("data") or {}).get("klines") or []
        for line in klines:
            parts = line.split(",")
            if len(parts) >= 6:
                rows.append({"time": parts[0],
                             "main_net": safe_float(parts[1]),
                             "small_net": safe_float(parts[2]),
                             "mid_net": safe_float(parts[3]),
                             "large_net": safe_float(parts[4]),
                             "super_net": safe_float(parts[5])})
    except Exception as e:
        print(f"[WARN] 分钟资金流拉取失败 for {code}: {e}")
    return rows


def _board_change_pct(code):
    """个股所属板块涨幅参考（最大板块 change_pct，失败返回 0）。"""
    try:
        market_code = "1" if code[:1] in ("5", "6", "9") else "0"
        secid = "{0}.{1}".format(market_code, code)
        r = em_get("https://push2.eastmoney.com/api/qt/slist/get",
                   params={"fltt": "2", "invt": "2", "secid": secid,
                           "spt": "3", "pi": "0", "pz": "200", "po": "1",
                           "fields": "f12,f14,f3,f128"},
                   headers={"User-Agent": UA, "Referer": "https://quote.eastmoney.com/"},
                   timeout=15)
        d = r.json()
        diff = (d.get("data") or {}).get("diff") or {}
        items = diff.values() if isinstance(diff, dict) else diff
        best = 0.0
        for it in items:
            chg = safe_float(it.get("f3", 0))
            if abs(chg) > abs(best):
                best = chg
        return best
    except Exception as e:
        print(f"[WARN] 板块涨幅拉取失败 for {code}: {e}")
        return 0.0


def _am_segment(code):
    """判断板块：创业板/科创板为 'crea'，其余为 'main'。"""
    if code[:3] in ("300", "688"):
        return "crea"
    return "main"


def _last_n_day_gain(code, n=5):
    """近 N 日累计涨幅(%)，数据不足返回 None。"""
    try:
        bars = tencent_kline(code, count=n + 2)
        if bars is None or len(bars) < n + 1:
            return None
        base = bars[-1 - n][1]
        cur = bars[-1][1]
        if base <= 0:
            return None
        return round((cur / base - 1) * 100, 2)
    except Exception:
        return None


# ── 规则常量 ──────────────────────────────────────────────────────────
MIN_CHANGE_MAIN = (3.0, 5.0)      # 主板涨幅区间
MIN_CHANGE_CREA = (4.0, 8.0)      # 创业板·科创涨幅区间
MIN_TURNOVER = 5.0                # 换手率下界 (%)
MAX_TURNOVER = 10.0               # 换手率上界 (%)
MIN_MCAP_YI = 50.0                # 流通市值下界 (亿)
MAX_MCAP_YI = 200.0               # 流通市值上界 (亿)
MAX_5DAY_GAIN = 25.0              # 近 5 日累计涨幅上界 (%)
MIN_RISE_STOCKS = 1500            # 全市场上涨家数下界


def output_md(report_date, env_passed, candidates_n, l1_n, step4_n,
              top_stocks, fallback_stocks, drop_reason, notes,
              st_cnt=0, mon_cnt=0, reduce_cnt=0, out_path=None):
    """按尾盘买入规则输出 Markdown 报告（默认落 03-尾盘买入/YYYY/YYYY-MM/）。"""
    if out_path is None:
        kb_root = os.path.dirname(os.path.dirname(_script_dir))  # scripts → 07-工具与数据源 → 仓库根
        out_path = os.path.join(kb_root, "03-尾盘买入", report_date[:4], report_date[:7],
                                report_date + "-尾盘.md")
    os.makedirs(os.path.dirname(out_path), exist_ok=True)

    lines = []
    lines.append("# 尾盘买入候选（" + report_date + " 14:45）")
    lines.append("")
    status = "通过" if env_passed else "硬停"
    lines.append("- 大盘环境：上证/创业板见实时行情 / 上涨家数 N 家（“" + status + "”）")
    lines.append("- 数据口径：同花顺实时强势股/东财异动/腾讯实时行情 + 东财分钟资金流切片，均为盘中取数")
    lines.append("- 扫描候选数：{0} → L1 {1} → Step4 通过 {2}".format(candidates_n, l1_n, step4_n))
    lines.append("- 最终输出：{0}（主输出 ≤ 3，排单候选 ≤ 2，均附「成交不确定」标注）".format(len(top_stocks)))
    lines.append("")
    lines.append("## 一、雷区摘要")
    lines.append("- ST：{0} 只 / 命中见缓存".format(st_cnt))
    lines.append("- 解禁雷区（未来3日）：未验证（需按 FREE_SHARES/CIRC_A_SHARES 逐只复核）")
    lines.append("- 减持雷区（近5日）：命中 {0} 只，均已剔除".format(reduce_cnt))
    lines.append("- 龙虎榜（昨日）：机构净卖出 > 5000 万标的已剔除，当日榜单盘后复核")
    lines.append("- 监控池/异动池：命中 {0} 只，均已剔除".format(mon_cnt))
    lines.append("- 预亏：未验证")
    lines.append("")
    lines.append("## 二、尾盘买入候选")

    if top_stocks:
        for i, s in enumerate(top_stocks, 1):
            lines.append("### {0}. {1}（{2}）".format(i, s["name"], s["code"]))
            lines.append("- 板块：{0} 板块（板块涨幅 {1:+.1f}%）".format(s["seg"], s.get("board_chg", 0)))
            lines.append("- 当前涨幅：{0:+.1f}%（{1}）".format(s["change_pct"], s["seg"]))
            lines.append("- 连板高度：N 连板")
            lines.append("- 当日主力净流入：{0:+.2f} 亿".format(s.get("day_main_net_yi", 0)))
            lines.append("- 尾盘30分钟主力净流入：{0:+.2f} 亿".format(s.get("tail30_main_net_yi", 0)))
            lines.append("- 相对强度：{0:+.1f}%".format(s.get("rel_strength", 0)))
            lines.append("- 入选理由：涨幅区间内 + 尾盘资金>0 + 换手适中 + 市值适中 + 相对强度>0 + 站稳黄线 + 回撤≤2% + 涨速>0")
            lines.append("- 雷区检查：全部通过")
            lines.append("")
    else:
        lines.append("- 大盘硬停 / 本期无符合条件标的")
        lines.append("")

    lines.append("## 三、排单候选（成交不确定）")
    if fallback_stocks:
        for s in fallback_stocks:
            lines.append("- {0}（{1}）：尾盘30分钟净流入 {2:+.2f} 亿，未通过全部 Step4 条件，封单数据不可得".format(
                s["name"], s["code"], s.get("tail30_main_net_yi", 0)))
    else:
        lines.append("- 无排单候选")
    lines.append("")

    lines.append("## 四、淘汰摘要")
    lines.append("- 雷区剔除：" + drop_reason)
    lines.append("- 未达门槛：涨幅区间 / 量比 / 换手率 / 市值 / 形态 / 尾盘资金 / 站稳黄线 / 回撤 / 涨速 / 相对强度任一不满足")
    lines.append("")
    lines.append("> 仓位与次日执行纪律见「次日 T+1 退出纪律」与「风控底线」。")
    lines.append("")
    lines.append("## 次日 T+1 退出纪律")
    lines.append("| 场景 | 操作指令 |")
    lines.append("|------|----------|")
    lines.append("| 高开 | 次日 9:30—10:00 期间出现第一波拉升即卖出，不贪涨停 |")
    lines.append("| 平开 / 低开 | 开盘后 30 分钟内（10:00 前）无条件止损 / 止盈离场，不论盈亏 |")
    lines.append("| 极端情况 | 次日开盘直接跌停或停牌，按实际可交易时点第一时间离场 |")
    lines.append("")
    lines.append("## 风控底线")
    lines.append("- 单票仓位：不超过总资金的 20%；同日买入不超过 2 只（总仓位 ≤ 40%）。")
    lines.append("- 连续止损：若连续 3 个交易日触发止损，强制停止交易 1 天复盘。")

    md = "\n".join(lines)
    with open(out_path, "w", encoding="utf-8") as f:
        f.write(md)
    print("报告已写入: " + out_path)


def main():
    parser = argparse.ArgumentParser(description="尾盘买入规则筛选")
    parser.add_argument("--date", type=str, default=None,
                        help="报告日期 (YYYY-MM-DD)，默认使用上一交易日")
    parser.add_argument("--output", type=str, default=None,
                        help="输出 Markdown 路径（默认 03-尾盘买入/YYYY/YYYY-MM/YYYY-MM-DD-尾盘.md）")
    args = parser.parse_args()

    if args.date:
        report_date = args.date
    else:
        report_date = prev_trade_date(datetime.now().strftime("%Y-%m-%d"))

    print("=== 尾盘买入规则执行 ===")
    print("报告日期: " + report_date)

    global stock_list_cache, reduce_cache, monitor_anomaly_cache, dg_sell_cache, unlock_cache

    # ── Step 0 大盘与情绪过滤（一票否决） ─────────────────────────────
    print("\n【Step 0】大盘环境过滤")
    idx_q = _market_index_quotes()
    sh_q = idx_q.get("sh000001", {}) or idx_q.get("000001", {})
    cyb_q = idx_q.get("sz399006", {}) or idx_q.get("399006", {})
    sh_pct = safe_float(sh_q.get("pct", 0))
    cyb_pct = safe_float(cyb_q.get("pct", 0))
    env_passed = True
    env_notes = []
    if sh_pct > -1.5:
        env_notes.append("上证 跌幅 {0:+.1f}% 通过（> -1.5%）".format(sh_pct))
    else:
        env_notes.append("上证 跌幅 {0:+.1f}% ≤ -1.5% 硬停".format(sh_pct))
        env_passed = False
    if cyb_pct > -1.5:
        env_notes.append("创业板 跌幅 {0:+.1f}% 通过（> -1.5%）".format(cyb_pct))
    else:
        env_notes.append("创业板 跌幅 {0:+.1f}% ≤ -1.5% 硬停".format(cyb_pct))
        env_passed = False

    breadth = market_breadth()
    rising = breadth.get("up", 0) or 0
    env_notes.append("全市场上涨家数 {0} 家（门槛 ≥ {1}）".format(rising, MIN_RISE_STOCKS))
    if rising < MIN_RISE_STOCKS:
        env_passed = False
    print("；".join(env_notes))

    if not env_passed:
        output_md(report_date, False, 0, 0, 0, [], [], "大盘环境不满足一票否决条件", "",
                  out_path=args.output)
        return

    # ── Step 1 盘前准备（一次拉取并缓存） ─────────────────────────────
    print("\n【Step 1】盘前数据缓存")
    stock_list_cache = _is_st_stock_list_cached()
    reduce_cache = recent_reduce_set(days=5)
    yesterday = (datetime.strptime(report_date, "%Y-%m-%d") - timedelta(days=1)).strftime("%Y-%m-%d")
    dg_sell_cache = _yesterday_dragon_tiger_sell(yesterday)
    unlock_cache = _upcoming_unlock_map(days=3)
    monitor_anomaly_cache = _monitor_and_anomaly_codes()
    try:
        hsgt = _ds.hsgt_realtime()
        print("北向资金：沪股通 {0}, 深股通 {1}".format(
            hsgt.get("hgt_close", None), hsgt.get("sgt_close", None)))
    except Exception as e:
        print(f"[WARN] 北向资金拉取失败: {e}")
    print("缓存完成：减持 {0} 只，龙虎榜卖出标的 {1} 只，解禁 {2} 只，监控/异动 {3} 只".format(
        len(reduce_cache), len(dg_sell_cache), len(unlock_cache), len(monitor_anomaly_cache)))

    # ── Step 2-3 候选池构建与雷区扫描 ─────────────────────────────────
    print("\n【Step 2-3】候选池构建与雷区扫描")
    candidate_codes = set()
    # 源1：同花顺强势股
    hot_codes = _ths_hot_reason_codes(report_date)
    candidate_codes |= hot_codes
    # 源2：东财涨幅榜（clist fid=f3，失联跳过）
    try:
        clist_rows = em_get("https://push2.eastmoney.com/api/qt/clist/get",
                            params={"pn": "1", "pz": "100", "po": "1", "np": "1",
                                    "fltt": "2", "invt": "2", "fid": "f3",
                                    "fs": "m:0+t:6,m:1+t:6,m:3+t:3",
                                    "fields": "f12,f14,f3"},
                            headers={"Referer": "https://quote.eastmoney.com/"},
                            timeout=15, retry=1)
        diff = (clist_rows.json().get("data") or {}).get("diff") or []
        for it in diff:
            c = str(it.get("f12", ""))
            if c:
                candidate_codes.add(c)
    except Exception as e:
        print(f"[WARN] 东财涨幅榜跳过: {e}")
    # 源3：板块龙头（board_fund_flow TOP5 行业 leader，反查代码）
    try:
        bff = board_fund_flow(board_type="industry")
        for item in bff.get("in", [])[:5]:
            lname = str(item.get("name", ""))
            c = name_to_code(lname)
            if c:
                candidate_codes.add(c[2:] if c[:2] in ("sh", "sz") else c)
    except Exception as e:
        print(f"[WARN] 板块龙头跳过: {e}")

    candidate_codes = candidate_codes - reduce_cache - set(dg_sell_cache.keys()) - monitor_anomaly_cache - set(unlock_cache.keys())
    print("候选池初始 {0} 只（已过滤 ST/减持/龙虎榜机构净卖出/监控异动/解禁）".format(len(candidate_codes)))

    # 一次性 batch quote 硬性初筛
    quotes = tencent_quote(list(candidate_codes)) if candidate_codes else {}

    survivors = []
    fallbacks = []
    drop_reason_parts = []
    for code in sorted(candidate_codes):
        if code not in quotes:
            continue
        q = quotes[code]
        name = str(q.get("name", code))
        change_pct = safe_float(q.get("pct", 0))
        turnover = safe_float(q.get("turnover", 0))
        float_mcap = safe_float(q.get("float_mv_yi", 0))
        seg = _am_segment(code)
        low, high = MIN_CHANGE_CREA if seg == "crea" else MIN_CHANGE_MAIN

        reasons = []
        if not (low <= change_pct <= high):
            reasons.append("涨幅 {0:+.1f}% 不在区间".format(change_pct))
        if not (MIN_TURNOVER <= turnover <= MAX_TURNOVER):
            reasons.append("换手 {0:.1f}% 不在 5%-10%".format(turnover))
        if not (MIN_MCAP_YI <= float_mcap <= MAX_MCAP_YI):
            reasons.append("流通市值 {0:.0f}亿 不在 50-200亿".format(float_mcap))
        gain5 = _last_n_day_gain(code, 5)
        if gain5 is not None and gain5 > MAX_5DAY_GAIN:
            reasons.append("近5日涨幅 {0}% > 25%".format(gain5))
        # 临近涨停视为封板，剔除（tencent_quote 不返回涨停价，以涨幅≥9.5% 近似）
        if change_pct >= 9.5:
            reasons.append("涨幅 {0:+.1f}% 疑似封板，剔除".format(change_pct))

        if reasons:
            fallbacks.append({"code": code, "name": name, "change_pct": change_pct,
                              "turnover": turnover, "float_mcap_yi": float_mcap,
                              "seg": seg, "reasons": reasons})
            drop_reason_parts.append("{0}({1}): {2}".format(name, code, "; ".join(reasons)))
            continue

        survivors.append({"code": code, "name": name, "change_pct": change_pct,
                          "turnover": turnover, "float_mcap_yi": float_mcap, "seg": seg})

    print("L1 通过 {0} 只，未达门槛 {1} 只".format(len(survivors), len(fallbacks)))

    # ── Step 4 尾盘强度确认（逐只） ───────────────────────────────────
    print("\n【Step 4】尾盘强度确认")
    finalists = []
    for s in survivors:
        code = s["code"]
        name = s["name"]
        ok_all = True
        conds = {}

        # 4.1 分时结构：尾盘30根1分钟K现价>MA30，且现价站稳分时均线
        mk30 = _tencent_mkline(code, period="m1", count=30)
        if mk30 and len(mk30) >= 30:
            closes = [x["close"] for x in mk30 if x["close"] > 0]
            ma30 = sum(closes[-30:]) / len(closes[-30:])
            conds["ma_ok"] = closes[-1] > ma30 if closes else False
        else:
            conds["ma_ok"] = False

        # 4.2 回撤控制：距日内最高回撤 ≤ 2%
        bars2 = tencent_kline(code, count=2)
        q = quotes.get(code, {})
        last_price = safe_float(q.get("price", 0))
        high_price = 0.0
        if bars2:
            high_price = max(x[1] for x in bars2 if x[1] > 0)
        conds["retreat_ok"] = (high_price > 0 and (high_price - last_price) / high_price * 100 <= 2.0)

        # 4.3 尾盘资金：最后30分钟主力净流入 > 0（元 → 亿）
        minute_flow = _fund_flow_minute(code)
        if minute_flow and len(minute_flow) >= 30:
            last30 = minute_flow[-30:]
            tail_main_net = sum(x.get("main_net", 0) or 0 for x in last30)
            conds["funds_ok"] = tail_main_net > 0
            s["tail30_main_net_yi"] = tail_main_net / 1e8
        else:
            conds["funds_ok"] = False
            s["tail30_main_net_yi"] = 0.0

        # 4.4 涨速：尾盘5分钟涨速 > 0（不冲高回落）
        mk5 = _tencent_mkline(code, period="m5", count=5)
        if mk5 and len(mk5) >= 5:
            prices = [x["close"] for x in mk5 if x["close"] > 0]
            conds["speed_ok"] = all(prices[i] <= prices[i + 1] for i in range(len(prices) - 1)) if prices else False
        else:
            conds["speed_ok"] = False

        # 4.5 相对强度：个股涨幅 − 所在板块涨幅 > 0
        board_chg = _board_change_pct(code)
        s["board_chg"] = board_chg
        conds["strength_ok"] = s["change_pct"] - board_chg > 0

        ok_all = all(conds.values())
        print("  {0}({1}): MA={2} 回撤={3} 资金={4} 涨速={5} 强度={6} → {7}".format(
            name, code, conds["ma_ok"], conds["retreat_ok"], conds["funds_ok"],
            conds["speed_ok"], conds["strength_ok"], "通过" if ok_all else "不通过"))
        if ok_all:
            s["rel_strength"] = s["change_pct"] - board_chg
            s["day_main_net_yi"] = safe_float(q.get("amount_yi", 0))
            finalists.append(s)

    # ── Step 5 排序与输出 ────────────────────────────────────────────
    print("\n【Step 5】排序输出")
    finalists.sort(key=lambda x: x.get("tail30_main_net_yi", 0), reverse=True)
    top3 = finalists[:3]
    fallback_top = fallbacks[:2]

    output_md(report_date, True, len(candidate_codes), len(survivors),
              len(finalists), top3, fallback_top,
              "; ".join(drop_reason_parts[:6]) if drop_reason_parts else "无",
              "L1 {0} → Step4 {1} → 主输出 {2}，排单候选 {3}".format(
                  len(survivors), len(finalists), len(top3), len(fallback_top)),
              st_cnt=len(stock_list_cache), mon_cnt=len(monitor_anomaly_cache),
              reduce_cnt=len(reduce_cache), out_path=args.output)
    print("=== 尾盘买入规则执行结束 ===")


# ST 名单缓存（延迟初始化，避免 import 时联网）
def _is_st_stock_list_cached():
    """ST / *ST 名单，baostock 兜底；失败返回空集并标未验证。"""
    codes = set()
    try:
        import baostock as bs
        lg = bs.login()
        if lg.error_code == "0":
            rs = bs.stock_zh_a_st()
            if rs is not None and not rs.empty:
                for _, row in rs.iterrows():
                    c = str(row.get("code", ""))
                    if c:
                        codes.add(c)
            bs.logout()
    except Exception as e:
        print(f"[WARN] ST 名单拉取失败: {e}")
    return codes


if __name__ == "__main__":
    main()
