#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
A股每日复盘脚本（丰富版）
自动获取主要指数、行业板块、打板情绪、龙虎榜、北向资金等数据，
并解析持仓台账（05-交易与持仓/持仓台账.md）生成当前持仓分析，输出复盘报告

使用方法:
    python3 07-工具与数据源/scripts/daily_stock_review.py
    python3 07-工具与数据源/scripts/daily_stock_review.py --date 2026-12-03
    python3 07-工具与数据源/scripts/daily_stock_review.py --output "01-每日复盘/2026/2026-12/2026-12-04-复盘.md"
"""

import requests
import urllib3
import argparse
import re
import json
import os
from datetime import datetime, timedelta
import time
import random

urllib3.disable_warnings(urllib3.exceptions.InsecureRequestWarning)


# ── 工具函数 ──────────────────────────────────────────────────────────
def safe_float(val, default=0.0):
    """将值安全转为 float，若为 None / '-' / 空字符串则返回 default。"""
    if val is None or val == '' or val == '-':
        return default
    try:
        return float(val)
    except (ValueError, TypeError):
        return default


# ── 东财统一查询 helper（防封，自带节流 & Session复用） ──────────────
def em_get(url, params=None, headers=None, timeout=20, retry=3):
    """发送东财请求的统一入口。
    - 最小间隔 EM_MIN_INTERVAL=1.0s + 随机抖动
    - 复用 EM_SESSION (Keep-Alive)
    - 默认带 UA + Referer
    - 明确禁用系统代理（避免环境代理导致的连接失败）
    - 自动重试
    """
    import os
    global _em_last_call, _em_session

    # 清除系统代理环境变量（http_proxy, https_proxy, all_proxy）
    for k in ["http_proxy", "https_proxy", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "all_proxy", "no_proxy", "NO_PROXY"]:
        os.environ.pop(k, None)

    # 串行节流：上次调用距现在不足 1s，则睡眠剩余时间 + jitter
    if _em_last_call is not None:
        elapsed = time.monotonic() - _em_last_call
        min_interval = 1.0  # EM_MIN_INTERVAL
        if elapsed < min_interval:
            sleep_sec = min_interval - elapsed + random.uniform(0, 0.5)
            time.sleep(sleep_sec)

    _em_last_call = time.monotonic()

    # Session 复用（首次创建，后续复用 Keep-Alive），每次请求都显式传 proxies={}
    if _em_session is None:
        _em_session = requests.Session()
    session = _em_session

    # 默认 UA + Referer（东财要求）
    default_headers = {
        "User-Agent": "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) "
                      "AppleWebKit/537.36 (KHTML, like Gecko) "
                      "Chrome/120.0.0.0 Safari/537.36",
        "Referer": "https://quote.eastmoney.com/",
        "Accept": "application/json, text/javascript, */*; q=0.01",
    }
    if headers:
        default_headers.update(headers)

    for attempt in range(1, retry + 1):
        try:
            resp = session.get(
                url, params=params, headers=default_headers, timeout=timeout, verify=False,
                proxies={}  # 显式禁用代理，使用直连
            )
            # 遇到 403/429 等レート限制，简短后退后重试
            if resp.status_code in (403, 429):
                if attempt < retry:
                    backoff = 2 ** attempt + random.uniform(0, 1)
                    time.sleep(backoff)
                    continue
                raise RuntimeError(f"Eastmoney API 返回 {resp.status_code}，可能已封禁 IP")
            resp.raise_for_status()
            return resp
        except (requests.exceptions.ProxyError, requests.exceptions.ConnectionError) as e:
            if attempt < retry:
                backoff = 2 ** attempt + random.uniform(0, 1)
                time.sleep(backoff)
                continue
            raise
    return None


# 模块级缓持久（首次调用时初始化）
_em_last_call = 0
_em_session = None


# ── 东财四池常量（涨停板行情中心 push2ex） ─────────────────────────────
ZTB_UT = "7eea3edcaed734bea9cbfc24409ed989"


def _fmt_zt_time(ts):
    """将整数 HHMMSS 时间戳格式化为 HH:MM:SS。"""
    if ts is None:
        return ""
    try:
        t = int(ts)
        h = t // 10000
        m = (t % 10000) // 100
        s = t % 100
        return f"{h:02d}:{m:02d}:{s:02d}"
    except (ValueError, TypeError):
        return str(ts)


def _em_zt_api(endpoint: str, sort: str, date: str) -> list[dict]:
    """东财涨停板行情中心通用请求（push2ex，走 em_get 限流）。
    endpoint: getTopicZTPool / getTopicZBPool / getTopicDTPool / getYesterdayZTPool
    返回 data.pool 原始列表（data 为 null = 非交易日 / 参数错）。"""
    url = f"https://push2ex.eastmoney.com/{endpoint}"
    params = {"ut": ZTB_UT, "dpt": "wz.ztzt", "Pageindex": 0,
              "pagesize": 10000, "sort": sort, "date": date}
    headers = {"User-Agent": "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) "
                      "AppleWebKit/537.36 (KHTML, like Gecko) "
                      "Chrome/120.0.0.0 Safari/537.36",
               "Referer": "https://quote.eastmoney.com/"}
    try:
        r = em_get(url, params=params, headers=headers, timeout=10)
        return (r.json().get("data") or {}).get("pool") or []
    except Exception as e:
        print(f"[WARN] 涨停板池 {endpoint} 请求失败: {e}")
        return []


def em_zt_pool(date: str) -> list[dict]:
    """涨停池。date=YYYYMMDD（交易日）。"""
    out = []
    for p in _em_zt_api("getTopicZTPool", "fbt:asc", date):
        out.append({"code": p["c"], "name": p["n"], "price": p["p"] / 1000,
            "pct": round(p["zdp"], 2), "amount": p["amount"], "float_cap": p["ltsz"],
            "turnover": round(p["hs"], 2), "limit_days": p["lbc"],
            "first_seal": _fmt_zt_time(p["fbt"]), "last_seal": _fmt_zt_time(p["lbt"]),
            "seal_fund": p["fund"], "break_times": p["zbc"], "industry": p.get("hybk", ""),
            "zt_stat": f'{(p.get("zttj") or {}).get("days","?")}天{(p.get("zttj") or {}).get("ct","?")}板'})
    return out


def em_zb_pool(date: str) -> list[dict]:
    """炸板池（涨停后开板）。"""
    out = []
    for p in _em_zt_api("getTopicZBPool", "fbt:asc", date):
        out.append({"code": p["c"], "name": p["n"], "price": p["p"] / 1000,
            "limit_price": p["ztp"] / 1000, "pct": round(p["zdp"], 2),
            "turnover": round(p["hs"], 2), "first_seal": _fmt_zt_time(p["fbt"]),
            "break_times": p["zbc"], "amplitude": round(p["zf"], 2),
            "speed": round(p["zs"], 2), "industry": p.get("hybk", ""),
            "zt_stat": f'{(p.get("zttj") or {}).get("days","?")}天{(p.get("zttj") or {}).get("ct","?")}板'})
    return out


def em_dt_pool(date: str) -> list[dict]:
    """跌停池。"""
    out = []
    for p in _em_zt_api("getTopicDTPool", "fund:asc", date):
        out.append({"code": p["c"], "name": p["n"], "price": p["p"] / 1000,
            "pct": round(p["zdp"], 2), "turnover": round(p["hs"], 2), "pe": p.get("pe"),
            "seal_fund": p["fund"], "last_seal": _fmt_zt_time(p["lbt"]),
            "board_amount": p.get("fba"), "dt_days": p.get("days"),
            "open_times": p.get("oc"), "industry": p.get("hybk", "")})
    return out


def em_yzt_pool(date: str) -> list[dict]:
    """昨日涨停池（昨涨停今表现，算晋级率/赚钱效应）。"""
    out = []
    for p in _em_zt_api("getYesterdayZTPool", "zs:desc", date):
        out.append({"code": p["c"], "name": p["n"], "price": p["p"] / 1000,
            "pct": round(p["zdp"], 2), "turnover": round(p["hs"], 2),
            "amplitude": round(p["zf"], 2), "speed": round(p["zs"], 2),
            "y_first_seal": _fmt_zt_time(p["yfbt"]), "y_limit_days": p["ylbc"],
            "industry": p.get("hybk", ""), "zt_stat": f'{(p.get("zttj") or {}).get("days","?")}天{(p.get("zttj") or {}).get("ct","?")}板'})
    return out


def limit_up_sentiment(date: str) -> dict:
    """打板情绪速算：连板梯队 + 炸板率 + 涨跌停对比。"""
    zt = em_zt_pool(date)
    zb = em_zb_pool(date)
    dt = em_dt_pool(date)
    ladder = {}
    for s in zt:
        ld = s.get("limit_days", 0)
        ladder[ld] = ladder.get(ld, 0) + 1
    zt_n, zb_n = len(zt), len(zb)
    dt_n = len(dt)
    break_rate = round(zb_n / (zt_n + zb_n) * 100, 1) if (zt_n + zb_n) else 0
    max_height = max((s["limit_days"] for s in zt), default=0)
    return {"date": date, "zt_count": zt_n, "zb_count": zb_n, "dt_count": dt_n,
        "break_rate": break_rate, "max_height": max_height,
        "ladder": dict(sorted(ladder.items()))}


def yesterday_limit_up_follow(date: str) -> dict:
    """昨涨停今日表现：晋级率（今日仍涨停比例）、首板/连板统计。"""
    yzt = em_yzt_pool(date)
    if not yzt:
        return {"date": date, "count": 0, "advance_rate": 0, "up_count": 0}
    advance = sum(1 for s in yzt if s["pct"] >= 9.8)
    up = sum(1 for s in yzt if s["pct"] > 0)
    rate = round(advance / len(yzt) * 100, 1) if yzt else 0
    return {"date": date, "count": len(yzt), "advance_rate": rate, "up_count": up}


# ── 腾讯/东财北向资金（同花顺 hsgtApi） ────────────────────────────────
def hsgt_realtime():
    """沪深股通当日实时分钟流向（含集合竞价，262 个时间点），单位：亿元。
    返回最后一条的累计值及所有时间点列表。"""
    url = "https://data.hexin.cn/market/hsgtApi/method/dayChart/"
    headers = {"User-Agent": "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) "
                 "AppleWebKit/537.36 (KHTML, like Gecko) "
                 "Chrome/120.0.0.0 Safari/537.36",
               "Referer": "https://data.10jqka.com.cn/"}
    try:
        r = requests.get(url, headers=headers, timeout=10)
        d = r.json()
        times = d.get("time", [])
        hgt = d.get("hgt", [])
        sgt = d.get("sgt", [])
        n = len(times)
        hgt_arr = hgt[:n] + [None] * (n - len(hgt))
        sgt_arr = sgt[:n] + [None] * (n - len(sgt))
        # 取最后一个非 None 值作为收盘累计
        hgt_close = next((v for v in reversed(hgt_arr) if v is not None), None)
        sgt_close = next((v for v in reversed(sgt_arr) if v is not None), None)
        return {
            "times": times, "hgt": hgt_arr, "sgt": sgt_arr,
            "hgt_close": hgt_close, "sgt_close": sgt_close,
        }
    except Exception as e:
        print(f"⚠️ 获取北向资金数据失败: {e}")
        return {"times": [], "hgt": [], "sgt": [], "hgt_close": None, "sgt_close": None}


# ── 全市场龙虎榜（东财 datacenter） ────────────────────────────────────
def daily_dragon_tiger(trade_date: str = None, min_net_buy: float = None):
    """全市场龙虎榜，按净买入倒序返回前若干只。
    走东财 datacenter（RPT_DAILYBILLBOARD_DETAILSNEW），经 em_get 限流。"""
    if trade_date is None:
        trade_date = datetime.now().strftime("%Y-%m-%d")
    url = "https://datacenter-web.eastmoney.com/api/data/v1/get"
    params = {
        "reportName": "RPT_DAILYBILLBOARD_DETAILSNEW",
        "columns": "ALL",
        # ⚠️ datacenter 日期 filter 必须带横线 YYYY-MM-DD，8 位 YYYYMMDD 返回 0 行
        "filter": f"(TRADE_DATE>='{trade_date}')(TRADE_DATE<='{trade_date}')",
        "pageNumber": "1", "pageSize": "500",
        "sortColumns": "BILLBOARD_NET_AMT", "sortTypes": "-1",
        "source": "WEB", "client": "WEB",
    }
    headers = {"User-Agent": "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) "
                 "AppleWebKit/537.36 (KHTML, like Gecko) "
                 "Chrome/120.0.0.0 Safari/537.36",
               "Referer": "https://data.eastmoney.com/"}
    try:
        resp = em_get(url, params=params, headers=headers, timeout=20)
        if resp is None:
            return {"date": trade_date, "total_records": 0, "stocks": []}
        d = resp.json()
        data = (d.get("result") or {}).get("data") or []
        if not data:
            return {"date": trade_date, "total_records": 0, "stocks": [],
                    "note": "无数据（非交易日或盘后未更新）"}
        actual_date = str(data[0].get("TRADE_DATE", ""))[:10] if data else trade_date
        stocks = []
        for row in data:
            net_buy = (row.get("BILLBOARD_NET_AMT") or 0) / 10000
            if min_net_buy is not None and net_buy < min_net_buy:
                continue
            stocks.append({
                "code": row.get("SECURITY_CODE", ""),
                "name": row.get("SECURITY_NAME_ABBR", ""),
                "reason": row.get("EXPLANATION", ""),
                "close": row.get("CLOSE_PRICE") or 0,
                "change_pct": round(float(row.get("CHANGE_RATE") or 0), 2),
                "net_buy_wan": round(net_buy, 1),
                "buy_wan": round((row.get("BILLBOARD_BUY_AMT") or 0) / 10000, 1),
                "sell_wan": round((row.get("BILLBOARD_SELL_AMT") or 0) / 10000, 1),
                "turnover_pct": round(float(row.get("TURNOVERRATE") or 0), 2),
            })
        return {"date": actual_date, "total_records": len(stocks), "stocks": stocks}
    except Exception as e:
        print(f"⚠️ 获取全市场龙虎榜失败: {e}")
        return {"date": trade_date or datetime.now().strftime("%Y-%m-%d"),
                "total_records": 0, "stocks": []}


UA = ("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 "
      "(KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
TENCENT_KLINE_HOSTS = ["https://web.ifzq.gtimg.cn", "https://ifzq.gtimg.cn"]


def em_datacenter(report_name: str, filter_str: str = "", page_size: int = 100,
                  sort_columns: str = "", sort_types: str = "-1") -> list[dict]:
    """东财数据中心统一查询（解禁/新股/两融等报表），经 em_get 限流，返回 rows。"""
    params = {
        "reportName": report_name, "columns": "ALL", "filter": filter_str,
        "pageNumber": "1", "pageSize": str(page_size),
        "source": "WEB", "client": "WEB",
    }
    if sort_columns:
        params["sortColumns"] = sort_columns
        params["sortTypes"] = sort_types
    url = "https://datacenter-web.eastmoney.com/api/data/v1/get"
    resp = em_get(url, params=params, headers={"Referer": "https://data.eastmoney.com/"}, timeout=20)
    if resp is None:
        return []
    return (resp.json().get("result") or {}).get("data") or []


def tencent_index_volume(code: str, count: int = 7) -> list:
    """腾讯指数日 K 成交量序列（手）。返回 [(date, volume)]，取最近 count 根。
    ⚠️ skill §1.2：该接口没有成交额字段，量能对比用成交量口径（价格影响小，结论一致）。"""
    for host in TENCENT_KLINE_HOSTS:
        try:
            r = requests.get(f"{host}/appstock/app/fqkline/get",
                             params={"param": f"{code},day,,,{count},"},
                             headers={"User-Agent": UA, "Referer": "https://gu.qq.com/"},
                             timeout=10, verify=False)
            node = (r.json().get("data") or {}).get(code) or {}
            arr = node.get("day") or node.get("qfqday") or []
            out = [(str(item[0]), safe_float(item[5])) for item in arr]
            if out:
                return out
        except Exception:
            continue
    print(f"⚠️ 腾讯指数日 K {code} 请求失败")
    return []


def em_index_daily_turnover_yi(secid: str) -> list:
    """东财指数日 K 成交额序列（亿元）。返回 [(date, amount_yi)]，升序；失败返回 []。
    klines 字段：日期,开,收,高,低,成交量,成交额(元),振幅,涨跌幅,涨跌额,换手率"""
    resp = em_get(
        "https://push2his.eastmoney.com/api/qt/stock/kline/get",
        params={
            "secid": secid,
            "fields1": "f1,f2,f3,f4,f5,f6",
            "fields2": "f51,f52,f53,f54,f55,f56,f57,f58,f59,f60,f61",
            "klt": "101", "fqt": "0", "end": "20500101", "lmt": "10",
        },
        headers={"Referer": "https://quote.eastmoney.com/"},
        timeout=20,
    )
    if resp is None:
        return []
    try:
        klines = ((resp.json().get("data") or {}).get("klines") or [])
        out = []
        for line in klines:
            parts = str(line).split(",")
            if len(parts) >= 7:
                amt = safe_float(parts[6])
                if amt > 0:
                    out.append((parts[0], amt / 1e8))
        return out
    except Exception:
        return []


def prev_two_market_turnover(date: str):
    """上一交易日两市成交额（亿元，上证指数+深证成指日K同口径）；任一指数失败返回 None。"""
    d = datetime.strptime(date, "%Y-%m-%d")
    prev = date
    for i in range(1, 15):
        cand = d - timedelta(days=i)
        if cand.weekday() < 5:
            prev = cand.strftime("%Y-%m-%d")
            break
    sh = em_index_daily_turnover_yi("1.000001")
    sz = em_index_daily_turnover_yi("0.399001")
    if not sh or not sz:
        return None

    def pick(rows):
        cands = [(day, v) for day, v in rows if day <= prev]
        return max(cands, key=lambda x: x[0])[1] if cands else None

    a, b = pick(sh), pick(sz)
    return a + b if a is not None and b is not None else None


def tencent_daily_kline(code: str, count: int = 70) -> list:
    """腾讯日 K 收盘价+成交量序列（个股/ETF/指数通用）。返回 [(date, close, volume)]，取最近 count 根。
    与 tencent_index_volume 同接口（ifzq fqkline，不封 IP，不走 em_get 限流）；
    item 结构 [date, open, close, high, low, volume]，收盘=item[2]、量=item[5]。"""
    for host in TENCENT_KLINE_HOSTS:
        try:
            r = requests.get(f"{host}/appstock/app/fqkline/get",
                             params={"param": f"{code},day,,,{count},"},
                             headers={"User-Agent": UA, "Referer": "https://gu.qq.com/"},
                             timeout=10, verify=False)
            node = (r.json().get("data") or {}).get(code) or {}
            arr = node.get("day") or node.get("qfqday") or []
            out = [(str(item[0]), safe_float(item[2]), safe_float(item[5])) for item in arr]
            if out:
                return out
        except Exception:
            continue
    print(f"⚠️ 腾讯日 K {code} 请求失败")
    return []


def turnover_temp() -> dict:
    """量能温度：两市（上证+深证）最新一日成交量 / 前 5 日均量。>1.3 放量、<0.8 缩量。"""
    ratio_parts = []
    for code in ("sh000001", "sz399001"):
        series = tencent_index_volume(code, count=7)
        if len(series) >= 6:
            last_vol = series[-1][1]
            avg5 = sum(v for _, v in series[-6:-1]) / 5
            if avg5 > 0:
                ratio_parts.append(last_vol / avg5)
    if not ratio_parts:
        return {"ratio": None}
    return {"ratio": round(sum(ratio_parts) / len(ratio_parts), 2)}


# ── 板块备源 helper（同花顺/新浪，东财 push2 clist 失联时自动降级） ──────────
# ⚠️ 实测（2026-12-07）：push2/push2delay（含数字镜像）的 /api/qt/clist/get 持续失联，
#    板块维度在 skill 备胎表中无独立备胎，故自建以下备源（均已实测 200）：
#    - 行业涨跌+净流入: 同花顺 q.10jqka.com.cn/thshy/ 主页（服务端渲染表格 90 行全量；
#      支持 /index/field/199112/order/desc/page/2/ 主页翻页；ajax 子路径 401 反爬不可用）
#    - 行业/概念资金流: data.10jqka.com.cn/funds/hyzjl | gnzjl 主页（仅默认涨幅序前 50 行，
#      翻页/排序参数被服务端忽略，净额排名在样本内本地排序）
#    - 概念涨跌: 新浪 newFLJK.php?param=class（172 概念，字段结构与行业行情同构，无净流入）
_plain_last_call = None


def _num(s):
    """清洗表格数字：去 % 与千分位逗号 → float，失败返回 None。"""
    if s is None:
        return None
    s = str(s).replace("%", "").replace(",", "").strip()
    if s in ("", "-", "--"):
        return None
    try:
        return float(s)
    except ValueError:
        return None


def _plain_get(url, referer="", timeout=12):
    """非东财源（同花顺/新浪）的通用 GET：清代理直连、gbk、串行节流 ≥1.2s。
    失败返回 None 由调用方继续降级，不做重试——备源请求量小，失败即换层。"""
    global _plain_last_call
    import os
    for k in ["http_proxy", "https_proxy", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "all_proxy",
              "no_proxy", "NO_PROXY"]:
        os.environ.pop(k, None)
    if _plain_last_call is not None:
        elapsed = time.monotonic() - _plain_last_call
        if elapsed < 1.2:
            time.sleep(1.2 - elapsed + random.uniform(0, 0.4))
    _plain_last_call = time.monotonic()
    headers = {
        "User-Agent": "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) "
                      "AppleWebKit/537.36 (KHTML, like Gecko) "
                      "Chrome/120.0.0.0 Safari/537.36",
    }
    if referer:
        headers["Referer"] = referer
    try:
        r = requests.get(url, headers=headers, timeout=timeout, verify=False, proxies={})
        if r.status_code != 200:
            return None
        r.encoding = "gbk"
        return r.text
    except Exception:
        return None


def _ths_parse_table(html):
    """解析同花顺服务端渲染表格 → [[td纯文本, ...], ...]。"""
    trs = re.findall(r"<tr[^>]*>\s*<td[^>]*>.*?</tr>", html, re.S)
    rows = []
    for tr in trs:
        tds = re.findall(r"<td[^>]*>(.*?)</td>", tr, re.S)
        rows.append([re.sub(r"<[^>]+>", " ", t).strip() for t in tds])
    return rows


def _ths_industry_pages():
    """同花顺行业板块主页两页（默认涨幅序，约 90 行全量）。
    12 列：序号/板块/涨跌幅/总成交量(万手)/总成交额(亿元)/净流入(亿元)/上涨家数/下跌家数/
    均价/领涨股/最新价/领涨股涨跌幅。返回 dict list，失败返回 []。"""
    base = "https://q.10jqka.com.cn/thshy/"
    out = []
    for page in ("", "index/field/199112/order/desc/page/2/"):
        html = _plain_get(base + page, referer="https://q.10jqka.com.cn/")
        for cells in _ths_parse_table(html or ""):
            if len(cells) < 12:
                continue
            chg = _num(cells[2])
            if chg is None or not cells[1]:
                continue
            out.append({
                "name": cells[1], "change_pct": chg,
                "turnover_yi": _num(cells[4]), "net_in_yi": _num(cells[5]),
                "up_n": int(_num(cells[6]) or 0), "down_n": int(_num(cells[7]) or 0),
                "leader": cells[9], "leader_chg": _num(cells[11]),
            })
    return out


def _ths_fund_rows(kind):
    """同花顺板块资金流主页（kind: 'hy'=行业 / 'gn'=概念），仅默认涨幅序前 50 行。
    11 列：序号/板块名/板块指数/涨跌幅%/流入资金(亿)/流出资金(亿)/净额(亿)/公司家数/
    领涨股/领涨股涨跌幅%/当前价。"""
    url = {"hy": "https://data.10jqka.com.cn/funds/hyzjl/",
           "gn": "https://data.10jqka.com.cn/funds/gnzjl/"}[kind]
    html = _plain_get(url, referer="https://data.10jqka.com.cn/funds/ggzjl/")
    out = []
    for cells in _ths_parse_table(html or ""):
        if len(cells) < 10 or not cells[1]:
            continue
        out.append({
            "name": cells[1], "change_pct": _num(cells[3]) or 0.0,
            "main_net_yi": _num(cells[6]), "leader": cells[8],
        })
    return out


def _sina_fljk(param="class"):
    """新浪分类行情快照 newFLJK.php。param=class 概念（172 只）/ industry 行业（申万）。
    CSV 字段：key,名称,家数,均价,均价涨跌,涨跌幅%,总成交量(股),总成交额(元),
    领涨股代码,价,领涨股涨跌幅,涨跌额,领涨股名。"""
    html = _plain_get(f"https://money.finance.sina.com.cn/q/view/newFLJK.php?param={param}",
                      referer="https://finance.sina.com.cn/")
    if not html or "=" not in html:
        return []
    try:
        body = html.split("=", 1)[1].strip().rstrip(";")
        data = json.loads(body)
    except Exception:
        return []
    out = []
    for key, row in data.items():
        f = str(row).split(",")
        if len(f) < 13:
            continue
        chg = _num(f[5])
        if chg is None:
            continue
        amt = _num(f[7])
        out.append({"code": key, "name": f[1], "change_pct": chg,
                    "turnover_yi": amt / 1e8 if amt is not None else None})
    return out


def market_breadth() -> dict:
    """全市场涨跌家数（沪深两市合计）。走 push2 指数快照 f104 上涨/f105 下跌，
    上证(沪市口径)+深证成指(深市口径)加总≈全市场。push2 失联时自动换 push2delay。"""
    total = {"up": None, "down": None}
    try:
        up_sum, down_sum = 0, 0
        got = False
        for url in ("https://push2.eastmoney.com/api/qt/ulist.np/get",
                    "https://push2delay.eastmoney.com/api/qt/ulist.np/get"):
            try:
                resp = em_get(url, params={
                    "fltt": "2", "invt": "2", "secids": "1.000001,0.399001",
                    "fields": "f12,f14,f104,f105",
                }, headers={"Referer": "https://quote.eastmoney.com/"}, timeout=15)
                if resp is None:
                    continue
                diff = (resp.json().get("data") or {}).get("diff") or []
                if not diff:
                    continue
                up_sum = sum(safe_float(x.get("f104")) for x in diff)
                down_sum = sum(safe_float(x.get("f105")) for x in diff)
                got = True
                break
            except Exception:
                continue
        if got:
            total = {"up": int(up_sum), "down": int(down_sum)}
        else:
            # push2/push2delay 双域名均失联时兜底：同花顺行业主页 90 行涨跌家数加总
            # （每只 A 股仅属一个行业，加总 ≈ 全市场口径）
            try:
                ths_rows = _ths_industry_pages()
                if ths_rows:
                    total = {"up": sum(r["up_n"] for r in ths_rows),
                             "down": sum(r["down_n"] for r in ths_rows)}
            except Exception as e:
                print(f"⚠️ 全市场涨跌家数同花顺兜底失败: {e}")
    except Exception as e:
        print(f"⚠️ 获取全市场涨跌家数失败: {e}")
    return total


def ths_limit_up_reasons(date_ymd: str, top_n: int = 8) -> dict:
    """涨停题材归因（同花顺涨停揭秘）。reason_type 为 + 号组合题材，拆开做词频统计。
    另返回板型统计（一字板/T字板/换手板）。date=YYYYMMDD。"""
    params = {"page": 1, "limit": 200,
              "field": "199112,10,9001,330323,330324,330325,9002,330329,133971,133970,1968584,3475914,9003,9004",
              "filter": "HS,GEM2STAR", "order_field": "330324", "order_type": "0", "date": date_ymd}
    try:
        r = requests.get("https://data.10jqka.com.cn/dataapi/limit_up/limit_up_pool",
                         params=params, headers={"User-Agent": UA}, timeout=10, verify=False)
        info = (r.json().get("data") or {}).get("info", []) or []
    except Exception as e:
        print(f"⚠️ 同花顺涨停揭秘请求失败: {e}")
        return {"themes": [], "board_types": {}, "count": 0}
    themes, board_types = {}, {}
    for it in info:
        reason = it.get("reason_type", "") or ""
        for t in reason.split("+"):
            t = t.strip()
            if t:
                themes[t] = themes.get(t, 0) + 1
        bt = it.get("limit_up_type", "") or "其他"
        board_types[bt] = board_types.get(bt, 0) + 1
    ranked = sorted(themes.items(), key=lambda x: -x[1])[:top_n]
    return {"themes": ranked, "board_types": board_types, "count": len(info)}


def margin_balance() -> dict:
    """全市场融资融券余额（东财 datacenter RPTA_RZRQ_LSHJ，T+1 披露）。
    ⚠️ 口径：日期排序列为 DIM_DATE；余额类字段单位为**元**（2010-03-31 试点首日
    RZYE=6,495,609≈650 万验证吻合）；RZRQYECZ 是融资余额口径而非日变化，环比自算两日差。"""
    try:
        rows = em_datacenter("RPTA_RZRQ_LSHJ", filter_str="",
                             page_size=2, sort_columns="DIM_DATE", sort_types="-1")
        if len(rows) < 2:
            return {}
        latest = rows[0]
        balance_yi = safe_float(latest.get("RZRQYE")) / 1e8            # 元 → 亿
        prev_yi = safe_float(rows[1].get("RZRQYE")) / 1e8
        rzjme_yi = safe_float(latest.get("RZJME")) / 1e8               # 融资净买入（元 → 亿）
        return {"date": str(latest.get("DIM_DATE", ""))[:10],
                "balance_yi": round(balance_yi, 0),
                "chg_yi": round(balance_yi - prev_yi, 1),
                "rzjme_yi": round(rzjme_yi, 1)}
    except Exception as e:
        print(f"⚠️ 获取两融余额失败: {e}")
        return {}


def lift_stocks(date_str: str, top_n: int = 5) -> list:
    """指定日期限售解禁（RPT_LIFT_STAGE 按 FREE_DATE 过滤），按解禁市值倒序。
    解禁股数万股；解禁市值东财原始口径（万元→亿元换算展示）。
    ⚠️ FREE_RATIO 并非「占总股本比」，各解禁类型口径不一致，不展示该列。"""
    rows = em_datacenter("RPT_LIFT_STAGE",
                         filter_str=f"(FREE_DATE>='{date_str}')(FREE_DATE<='{date_str}')",
                         page_size=100,
                         sort_columns="LIFT_MARKET_CAP", sort_types="-1")
    out = []
    for r in rows:
        out.append({
            "code": r.get("SECURITY_CODE", ""),
            "name": r.get("SECURITY_NAME_ABBR", ""),
            "type": r.get("FREE_SHARES_TYPE", ""),
            "shares_wan": safe_float(r.get("FREE_SHARES")),
            "mktcap_yi": safe_float(r.get("LIFT_MARKET_CAP")) / 10000,
        })
    out.sort(key=lambda x: x["mktcap_yi"], reverse=True)
    return out[:top_n]


def ipo_apply(date_str: str) -> list:
    """指定日期新股申购（RPTA_APP_IPOAPPLY 按 APPLY_DATE 过滤）。"""
    rows = em_datacenter("RPTA_APP_IPOAPPLY",
                         filter_str=f"(APPLY_DATE>='{date_str}')(APPLY_DATE<='{date_str}')",
                         page_size=20,
                         sort_columns="APPLY_DATE", sort_types="-1")
    out = []
    for r in rows:
        price = r.get("ISSUE_PRICE")
        pe = r.get("AFTER_ISSUE_PE")
        out.append({
            "name": r.get("SECURITY_NAME", ""),
            "board": r.get("MARKET") or r.get("MARKET_TYPE_NEW") or "",
            "issue_price": safe_float(price) if price not in (None, 0, "", "0") else None,
            "issue_pe": safe_float(pe) if pe not in (None, 0, "", "0") else None,
        })
    return out


def load_positions() -> list:
    """解析持仓台账「一、当前持仓」表格（05-交易与持仓/持仓台账.md）。

    只取脚本要用的字段：代码 / 名称 / 建仓日 / 成本价 / 仓位% / 止损位 / 持有逻辑；
    盈亏% 是台账人工核对列，不读取（报告里按现价与成本价现算）。
    成本价缺失或非 6 位代码的行跳过；台账缺失或无持仓时返回 []。
    """
    path = os.path.normpath(os.path.join(
        os.path.dirname(os.path.abspath(__file__)),
        "..", "..", "05-交易与持仓", "持仓台账.md"))
    if not os.path.exists(path):
        print(f"⚠️ 未找到持仓台账（{path}），报告将不含持仓分析")
        return []

    with open(path, encoding="utf-8") as f:
        text = f.read()
    # 只解析「## 一、当前持仓」小节，避免误读风险核对/处置计划等其它表格
    m = re.search(r"^## 一、当前持仓.*?(?=^## |\Z)", text, re.M | re.S)
    if not m:
        print("⚠️ 台账中未找到「## 一、当前持仓」小节，报告将不含持仓分析")
        return []

    positions = []
    for line in m.group(0).splitlines():
        if "|" not in line:
            continue
        cells = [c.strip() for c in line.split("|")]
        # 表格行 split 后首尾为空串：[空, 代码, 名称, 建仓日, 成本价, 盈亏%, 仓位%, 止损位, 逻辑, 空]
        if len(cells) < 10 or not re.fullmatch(r"\d{6}", cells[1] or ""):
            continue
        cost = safe_float(cells[4], default=None)
        if not cost or cost <= 0:
            print(f"⚠️ 持仓 {cells[1]} {cells[2]} 成本价缺失，无法计算盈亏，跳过")
            continue
        positions.append({
            "code": cells[1],
            "name": cells[2],
            "open_date": cells[3] or None,
            "cost": cost,
            "weight_pct": safe_float(cells[6], default=None),   # 仓位%，可为空
            "stop_loss": safe_float(cells[7], default=None),    # 止损位，可为空
            "logic": cells[8] or "",
        })
    return positions


# ── 持有建议规则（蓝本：持仓持有的规则 + 06-方法沉淀/交易体系总纲.md 第四/五节） ──
# 核心思想：持有不是默认状态，每天需被「持有前提」重新验证。
# 个股=趋势交易型（均线结构/量价/相对强度）；ETF=配置/波段型（回撤阈值为主轴，不套用个股均线频繁买卖）。
HOLD_RULES = {
    # 个股
    "ma_short": (5, 8),          # 短期均线对（死叉判定）
    "ma_mid": 21,                # 中期防线，跌破即趋势降级（用户选定 21 日线）
    "vol_spike": 1.5,            # 放量阈值：今日量 / 前 5 日均量
    "vol_down_pct": -2.0,        # 放量下跌跌幅阈值
    "vol_stall_pct": 1.0,        # 放量滞涨涨幅上限
    "rel_days": 20,              # 相对强度观察窗口（交易日）
    "rel_weak_gap": 10.0,        # 窗口内跑输上证的百分点阈值
    "deep_loss_pct": -20.0,      # 深亏定性阈值
    "kline_stock": 70,           # 个股日 K 根数（够算 MA21 与量比）
    # ETF
    "etf_cost_dd_stop": -15.0,   # 成本回撤底层止损（规则 6：15%-20% 取下沿）
    "etf_profit_dd": 20.0,       # 利润回撤止盈（用户选定积极档，规则 5）
    "etf_profit_window": 60,     # 阶段高点观察窗口（交易日）
    "etf_ma_year": 250,          # 年线（长期趋势参考）
    "etf_ma_band": 60,           # 60 日线（波段仓参考）
    "kline_etf": 320,            # ETF 日 K 根数（够算年线）
}

# 情绪周期档位 → (单票上限, 总仓位上限, 处置提示)——交易体系总纲第四节
CYCLE_POSITION_LIMITS = {
    "冰点、启动": ("0%", "0-10%", "体系规定冰点/退潮不做，个股持仓应清至防守，ETF 可按上限保留核心仓"),
    "发酵、主升": ("25%", "60%", "顺势持有，只做有逻辑的龙头"),
    "高潮、分歧": ("20%", "50%", "高潮段主动降仓，兑现利润"),
    "退潮、冰点": ("0%", "0-10%", "体系规定冰点/退潮不做，个股持仓应清至防守，ETF 可按上限保留核心仓"),
}

_LEVEL_RANK = {"ok": 0, "watch": 1, "exit": 2}


def is_etf_code(code: str) -> bool:
    """ETF 代码段：沪 5 开头（51x/58x）、深 1 开头（15x）。"""
    return code[0] in "51"


def _ma(closes: list, n: int):
    """最近 n 根收盘的简单均线；不足 n 根返回 None（对应项标「未验证」）。"""
    if len(closes) < n:
        return None
    return sum(closes[-n:]) / n


def _check_stop_line(quote, price, hits, notes):
    """台账止损位检查：非空才检查破止损/贴线（升级级别）；为空仅备注提醒（不升级）。"""
    stop = quote.get('stop_loss')
    if stop and price:
        if price < stop:
            hits.append(("exit", f"现价 {price:.2f} 跌破台账止损位 {stop:.2f}——触发止损，无条件走，不等反抽"))
        elif (price / stop - 1) * 100 < 3:
            notes.append(f"距台账止损位 {stop:.2f} 不足 3%，贴线状态")
    elif not stop:
        notes.append("台账未设止损位（开仓时应先定止损）")


def stock_hold_advice(quote, klines, sh_klines):
    """个股持有检查（趋势交易型）。返回 (level, hits, notes)。
    klines / sh_klines 为 [(date, close, vol)]；数据不足的项标「未验证」。"""
    r = HOLD_RULES
    price = quote['price']
    closes = [c for _, c, _ in klines]
    vols = [v for _, _, v in klines]
    hits, notes = [], []

    _check_stop_line(quote, price, hits, notes)

    # 规则 1/3：趋势结构（短期均线 + 中期防线）与 5/8 日死叉
    ma5 = _ma(closes, r["ma_short"][0])
    ma8 = _ma(closes, r["ma_short"][1])
    ma21 = _ma(closes, r["ma_mid"])
    if price and ma5 is not None and ma8 is not None and ma21 is not None:
        if price < ma21:
            hits.append(("exit", f"现价 {price:.2f} 跌破 21 日线({ma21:.2f})，中期防线失守，趋势降级——按规则减仓/退出，不等反抽"))
        elif price < ma8:
            hits.append(("watch", f"现价 {price:.2f} 跌破 8 日线({ma8:.2f})，短期趋势前提弱化——进入减仓观察，不是「再等等看」"))
        if ma5 < ma8 and price < ma8:
            hits.append(("exit", f"5/8 日线死叉且现价运行于死叉点下方，短期趋势确认转弱——按规则离场"))
    else:
        notes.append("日 K 缺失，趋势结构项未验证")

    # 规则 2：量价信号（放量下跌 / 放量滞涨）
    if len(vols) >= 6 and vols[-1] > 0 and price:
        avg5 = sum(vols[-6:-1]) / 5
        if avg5 > 0:
            vr = vols[-1] / avg5
            chg = quote['change_pct']
            if vr >= r["vol_spike"] and chg <= r["vol_down_pct"]:
                hits.append(("exit", f"放量下跌（量比 {vr:.1f}x，涨跌 {chg:+.2f}%），空方主动出逃——果断卖出，不等待反抽"))
            elif vr >= r["vol_spike"] and chg < r["vol_stall_pct"]:
                hits.append(("watch", f"放量滞涨（量比 {vr:.1f}x，涨跌 {chg:+.2f}%），多方力量消耗——按规则减仓 30%-50%"))

    # 相对强度 / 机会成本（近 N 日 vs 上证）
    if len(closes) > r["rel_days"] and len(sh_klines) > r["rel_days"]:
        sh_closes = [c for _, c, _ in sh_klines]
        s_chg = (closes[-1] / closes[-1 - r["rel_days"]] - 1) * 100
        i_chg = (sh_closes[-1] / sh_closes[-1 - r["rel_days"]] - 1) * 100
        gap = s_chg - i_chg
        if gap <= -r["rel_weak_gap"]:
            hits.append(("watch", f"近 {r['rel_days']} 日跑输上证 {abs(gap):.1f} 个百分点，持续弱势——审视机会成本（空仓还会买它吗）"))
    elif closes and not sh_klines:
        notes.append("相对强度项未验证（上证日 K 缺失）")

    # 深亏定性（kimi：逻辑破坏认赔 / 错杀躺平停止加仓）+ 补仓禁令
    if quote['cost'] and price:
        pnl = (price / quote['cost'] - 1) * 100
        if pnl <= r["deep_loss_pct"]:
            hits.append(("watch", f"持仓深亏 {pnl:+.1f}%——先人工定性：逻辑破坏则认赔，系统性错杀可躺平但停止加仓；不因浮亏补仓"))

    if not quote.get('logic'):
        notes.append("归类/持有逻辑未登记（规则 0：说不清归类就不具备持有规则基础），先在台账补记")

    if not hits:
        notes_str = "；".join(notes) if notes else "无"
        return "ok", [f"趋势结构完好，无前提弱化信号——继续持有，按体系纪律管理"], notes
    level = max((lv for lv, _ in hits), key=lambda lv: _LEVEL_RANK[lv])
    return level, [t for _, t in hits], notes


def etf_hold_advice(quote, klines):
    """ETF 持有检查（配置/波段型，回撤阈值为主轴）。返回 (level, hits, notes)。"""
    r = HOLD_RULES
    price = quote['price']
    cost = quote['cost']
    closes = [c for _, c, _ in klines]
    hits, notes = [], []

    _check_stop_line(quote, price, hits, notes)

    # 规则 6：成本回撤底层止损（网格/配置逻辑失效）
    if cost and price:
        cost_dd = (price / cost - 1) * 100
        if cost_dd <= r["etf_cost_dd_stop"]:
            hits.append(("exit", f"相对持仓成本回撤 {cost_dd:+.1f}%，触发底层止损区间（15%-20%）——网格/配置逻辑失效，不因「还在定投」豁免"))

    # 规则 5：利润回撤止盈（仅浮盈状态；用户选定积极档）
    if cost and price and price > cost and closes:
        window = closes[-min(r["etf_profit_window"], len(closes)):]
        peak = max(window)
        if peak > 0:
            profit_dd = (1 - price / peak) * 100
            if profit_dd >= r["etf_profit_dd"]:
                hits.append(("watch", f"自阶段高点回撤 {profit_dd:.1f}%，达利润回撤止盈阈值（积极档 {r['etf_profit_dd']:.0f}%）——按纪律减仓，阈值不随行情临时改"))

    # 趋势参考线（次要项；ETF 不套用个股均线频繁买卖，仅年线/60日线降级提示）
    ma250 = _ma(closes, r["etf_ma_year"])
    ma60 = _ma(closes, r["etf_ma_band"])
    if price and ma250 is not None and price < ma250:
        hits.append(("watch", f"现价 {price:.2f} 位于年线({ma250:.2f})下方，长期趋势走坏——长投仓复核指数逻辑，波段仓退出"))
    elif ma250 is None:
        notes.append("年线项未验证（日 K 不足 250 根）")
    if price and ma60 is not None and price < ma60:
        hits.append(("watch", f"现价 {price:.2f} 位于 60 日线({ma60:.2f})下方——波段仓应退出，长投仓可持但停止加仓"))

    if not hits:
        return "ok", ["未触发回撤阈值与趋势参考线——继续持有；指数逻辑（产业周期/估值/政策）人工确认"], notes
    level = max((lv for lv, _ in hits), key=lambda lv: _LEVEL_RANK[lv])
    return level, [t for _, t in hits], notes


class StockReviewer:
    def __init__(self):
        self.headers = {"User-Agent": "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)"}

    def get_indices(self):
        """获取主要指数——腾讯财经实时行情"""
        codes = ["sh000001", "sh000016", "sz399001", "sh000688", 
                 "sz399006", "sh000300", "sh000905",  "sh000852"]
        url = f"https://qt.gtimg.cn/q={','.join(codes)}"
        resp = requests.get(url, headers=self.headers, timeout=10, verify=False)
        data = resp.content.decode("gbk")

        indices = []
        for line in data.strip().split(";"):
            if not line.strip() or "=" not in line or '"' not in line:
                continue
            vals = line.split('"')[1].split("~")
            if len(vals) < 53:
                continue

            name = vals[1]
            price = safe_float(vals[3])
            change_pct = safe_float(vals[32])
            change_amt = safe_float(vals[31])

            # 指数字段：PE 为空（指数无 PE），PB=vals[39]，成交额(万)=vals[37]，换手率=vals[43]，股息率=vals[46]
            pe = safe_float(vals[29])  # 指数通常无 PE，为空
            pb = safe_float(vals[39]) if len(vals) > 39 else None
            dividend_yield = safe_float(vals[46]) if len(vals) > 46 else 0.0
            turnover_yi = safe_float(vals[37]) / 10000 if safe_float(vals[37]) else None
            # 换手率不加%（指数表格 convention：2.13 而非 2.13%）
            turnover_pct = safe_float(vals[43]) if len(vals) > 43 else None

            indices.append({
                "name": name,
                "price": price,
                "change_pct": change_pct,
                "change_amt": change_amt,
                "pe": pe,
                "pb": pb,
                "turnover_yi": turnover_yi,
                "turnover_pct": turnover_pct,
                "dividend_yield": dividend_yield,
            })
        return indices

    def get_sectors(self):
        """获取行业板块涨跌——主源东财 push2 行业列表（fs=m:90+t:2），快速失败（retry=1）；
        失联时自动降级同花顺 thshy 主页（90 行全量，同花顺行业分类口径，见 _sectors_from_ths）"""
        try:
            url = "https://push2.eastmoney.com/api/qt/clist/get"
            params = {
                "pn": "1", "pz": "50", "po": "1", "np": "1",
                "fltt": "2", "invt": "2", "fid": "f3",
                "fs": "m:90+t:2",
                "fields": "f12,f14,f3,f104,f105,f140,f141,f37",
            }

            resp = em_get(url, params=params, headers=self.headers, timeout=20, retry=1)
            if resp is None:
                raise RuntimeError("东财接口无响应")
            d = resp.json()
            items = (d.get("data") or {}).get("diff") or []

            if not items:
                raise RuntimeError("东财行业列表返回空")

            items_sorted = sorted(items, key=lambda x: safe_float(x.get("f3", 0)), reverse=True)

            top5 = items_sorted[:5]
            bottom5 = items_sorted[-5:] if len(items_sorted) >= 5 else items_sorted

            leader = top5[0] if top5 else None

            top5_rows = []
            for it in top5:
                name = it.get("f14", "未知")
                change = safe_float(it.get("f3", 0))
                # 行业列表 f37 成交额字段不可用，置空
                turnover_raw = safe_float(it.get("f37"))
                turnover = turnover_raw / 10000 if (turnover_raw is not None and turnover_raw != 0) else None
                top5_rows.append({
                    "code": it.get("f12", ""),
                    "name": name,
                    "change_pct": change,
                    "turnover_yi": turnover,
                })

            bottom5_rows = []
            for it in bottom5:
                name = it.get("f14", "未知")
                change = safe_float(it.get("f3", 0))
                turnover_raw = safe_float(it.get("f37"))
                turnover = turnover_raw / 10000 if (turnover_raw is not None and turnover_raw != 0) else None
                bottom5_rows.append({
                    "code": it.get("f12", ""),
                    "name": name,
                    "change_pct": change,
                    "turnover_yi": turnover,
                })

            return top5_rows, bottom5_rows, leader, items_sorted
        except Exception as e:
            print(f"⚠️ 东财行业板块不可用({e})，降级同花顺备源...")
            return self._sectors_from_ths()

    def _sectors_from_ths(self):
        """行业备源：同花顺 thshy 主页两页 → 涨跌幅排序取前5/后5。
        row 契约与东财版一致（code/name/change_pct/turnover_yi，另带 src 标记口径）；
        leader 用伪东财字段（f14 名称/f3 涨跌幅/f37 成交额万元）适配渲染。"""
        try:
            rows = _ths_industry_pages()
            if not rows:
                return [], [], [], []
            rows.sort(key=lambda x: x["change_pct"], reverse=True)

            def _row(it):
                return {"code": "", "name": it["name"], "change_pct": it["change_pct"],
                        "turnover_yi": it.get("turnover_yi"), "src": "ths"}

            top5 = [_row(x) for x in rows[:5]]
            bottom5 = [_row(x) for x in rows[-5:]] if len(rows) >= 5 else [_row(x) for x in rows]
            top_it = rows[0]
            leader = {"f14": top_it["name"], "f3": top_it["change_pct"],
                      "f37": (top_it.get("turnover_yi") or 0) * 10000}
            return top5, bottom5, leader, [_row(x) for x in rows]
        except Exception as e:
            print(f"⚠️ 同花顺行业备源失败: {e}")
            return [], [], [], []

    def get_concepts(self):
        """获取概念板块涨跌——主源东财 push2 概念列表（fs=m:90+t:3），快速失败（retry=1）；
        失联时自动降级新浪 newFLJK 概念分类（172 只，见 _concepts_from_sina）"""
        try:
            url = "https://push2.eastmoney.com/api/qt/clist/get"
            params = {
                "pn": "1", "pz": "50", "po": "1", "np": "1",
                "fltt": "2", "invt": "2", "fid": "f3",
                "fs": "m:90+t:3",
                "fields": "f12,f14,f3,f104,f105,f140,f141,f37",
            }

            resp = em_get(url, params=params, headers=self.headers, timeout=20, retry=1)
            if resp is None:
                raise RuntimeError("东财接口无响应")
            d = resp.json()
            items = (d.get("data") or {}).get("diff") or []

            if not items:
                raise RuntimeError("东财概念列表返回空")

            items_sorted = sorted(items, key=lambda x: safe_float(x.get("f3", 0)), reverse=True)

            top10 = items_sorted[:10]
            bottom10 = items_sorted[-10:] if len(items_sorted) >= 10 else items_sorted

            leader = top10[0] if top10 else None

            top10_rows = []
            for it in top10:
                name = it.get("f14", "未知")
                change = safe_float(it.get("f3", 0))
                # 概念列表 f37 成交额字段不可用，置空
                turnover_raw = safe_float(it.get("f37"))
                turnover = turnover_raw / 10000 if (turnover_raw is not None and turnover_raw != 0) else None
                top10_rows.append({
                    "code": it.get("f12", ""),
                    "name": name,
                    "change_pct": change,
                    "turnover_yi": turnover,
                })

            bottom10_rows = []
            for it in bottom10:
                name = it.get("f14", "未知")
                change = safe_float(it.get("f3", 0))
                turnover_raw = safe_float(it.get("f37"))
                turnover = turnover_raw / 10000 if (turnover_raw is not None and turnover_raw != 0) else None
                bottom10_rows.append({
                    "code": it.get("f12", ""),
                    "name": name,
                    "change_pct": change,
                    "turnover_yi": turnover,
                })

            return top10_rows, bottom10_rows, leader, items_sorted
        except Exception as e:
            print(f"⚠️ 东财概念板块不可用({e})，降级新浪备源...")
            return self._concepts_from_sina()

    def _concepts_from_sina(self):
        """概念备源：新浪 newFLJK param=class（172 只，新浪概念分类口径）。
        row 契约与东财版一致（code 为新浪内部 key，如 gn_hwqc）；leader 伪东财字段。"""
        try:
            rows = _sina_fljk("class")
            if not rows:
                return [], [], [], []
            rows.sort(key=lambda x: x["change_pct"], reverse=True)

            def _row(it):
                return {"code": it["code"], "name": it["name"], "change_pct": it["change_pct"],
                        "turnover_yi": it.get("turnover_yi"), "src": "sina"}

            top10 = [_row(x) for x in rows[:10]]
            bottom10 = [_row(x) for x in rows[-10:]] if len(rows) >= 10 else [_row(x) for x in rows]
            top_it = rows[0]
            leader = {"f14": top_it["name"], "f3": top_it["change_pct"],
                      "f37": (top_it.get("turnover_yi") or 0) * 10000}
            return top10, bottom10, leader, [_row(x) for x in rows]
        except Exception as e:
            print(f"⚠️ 新浪概念备源失败: {e}")
            return [], [], [], []

    def get_board_fund_flow(self, board_type: str, top_n: int = 10, bottom_n: int = 5) -> dict:
        """板块主力资金流向（今日）。board_type: 'industry' 行业 / 'concept' 概念。
        主源东财 push2 clist（fs=m:90+t:2 行业、m:90+t:3 概念，按主力净流入 f62 降序），
        快速失败（retry=1）；失联时降级同花顺板块资金流主页（_fund_flow_from_ths）。
        经 em_get 串行限流，单位：金额元。
        返回 {"in": 净流入前 top_n, "out": 净流出前 bottom_n（负值升序）,
              "in_count"/"out_count": 全部板块中净流入/净流出家数}。
        ⚠️ pz 必须一次拿全（概念约 500+），否则按 f62 降序时净流出最大的板块在尾部翻不到。"""
        fs_map = {"industry": "m:90+t:2", "concept": "m:90+t:3"}
        if board_type not in fs_map:
            raise ValueError(f"board_type 必须是 'industry' 或 'concept'，收到 {board_type!r}")
        try:
            url = "https://push2.eastmoney.com/api/qt/clist/get"
            params = {
                "pn": "1", "pz": "1000", "po": "1", "np": "1",
                "fltt": "2", "invt": "2", "fid": "f62",
                "fs": fs_map[board_type],
                "fields": "f12,f14,f3,f62,f184,f66,f72,f78,f84,f204",
            }
            resp = em_get(url, params=params, headers=self.headers, timeout=20, retry=1)
            if resp is None:
                raise RuntimeError("东财接口无响应")
            d = resp.json()
            items = (d.get("data") or {}).get("diff") or []
            if not items:
                raise RuntimeError("东财资金流列表返回空")
            rows = []
            for it in items:
                net = safe_float(it.get("f62", 0))
                rows.append({
                    "code": it.get("f12", ""),
                    "name": it.get("f14", "未知"),
                    "change_pct": safe_float(it.get("f3", 0)),
                    "main_net": net,                       # 元
                    "main_pct": safe_float(it.get("f184", 0)),
                    "super_large": safe_float(it.get("f66", 0)),
                    "large": safe_float(it.get("f72", 0)),
                    "medium": safe_float(it.get("f78", 0)),
                    "small": safe_float(it.get("f84", 0)),
                    "leader": it.get("f204", ""),
                })
            rows.sort(key=lambda x: x["main_net"], reverse=True)
            return {"in": rows[:top_n],
                    "out": sorted(rows[-bottom_n:], key=lambda x: x["main_net"]),
                    "in_count": sum(1 for r in rows if r["main_net"] > 0),
                    "out_count": sum(1 for r in rows if r["main_net"] < 0)}
        except Exception as e:
            print(f"⚠️ 东财{board_type}资金流不可用({e})，降级同花顺备源...")
            return self._fund_flow_from_ths(board_type, top_n, bottom_n)

    def _fund_flow_from_ths(self, board_type: str, top_n: int = 10, bottom_n: int = 5) -> dict:
        """资金流备源：同花顺板块资金流主页（hyzjl/gnzjl，仅默认涨幅序前 50 板块），
        样本内按净额排序。四档单量与主力占比同花顺不提供 → None（报告显示 —）。
        净额亿 → ×1e8 转元，保持东财版 main_net 单位契约。"""
        try:
            rows = _ths_fund_rows("hy" if board_type == "industry" else "gn")
            if not rows:
                return {"in": [], "out": [], "in_count": 0, "out_count": 0}
            mapped = [{
                "code": "", "name": r["name"], "change_pct": r["change_pct"],
                "main_net": (r["main_net_yi"] or 0) * 1e8,
                "main_pct": None, "super_large": None, "large": None,
                "medium": None, "small": None, "leader": r.get("leader", ""),
                "src": "ths",
            } for r in rows]
            mapped.sort(key=lambda x: x["main_net"], reverse=True)
            return {"in": mapped[:top_n],
                    "out": sorted(mapped[-bottom_n:], key=lambda x: x["main_net"]),
                    "in_count": sum(1 for r in mapped if r["main_net"] > 0),
                    "out_count": sum(1 for r in mapped if r["main_net"] < 0)}
        except Exception as e:
            print(f"⚠️ 同花顺{board_type}资金流备源失败: {e}")
            return {"in": [], "out": [], "in_count": 0, "out_count": 0}

    def get_positions_quotes(self, positions):
        """获取持仓个股/ETF 行情——腾讯财经实时行情（批量一次请求）
        字段实测口径（qt.gtimg.cn，2026-12-07 逐字段实测）：
        1=名称、3=现价、32=涨跌幅、37=成交额(万)、38=换手率、39=PE、45=总市值(亿)
        ETF 的 PE/换手率/总市值常为空串 → None，报告中显示 —"""
        codes = [f"sh{p['code']}" if p['code'][0] in "65" else f"sz{p['code']}"
                 for p in positions]
        url = f"https://qt.gtimg.cn/q={','.join(codes)}"
        resp = requests.get(url, headers=self.headers, timeout=10, verify=False)
        data = resp.content.decode("gbk")

        # 按腾讯返回的代码（vals[2]，6 位不带市场前缀）索引，避免与请求顺序耦合
        by_code = {}
        for line in data.strip().split(";"):
            if not line.strip() or "=" not in line or '"' not in line:
                continue
            vals = line.split('"')[1].split("~")
            if len(vals) < 53:
                continue
            by_code[vals[2]] = vals

        quotes = []
        for p in positions:
            vals = by_code.get(p['code'])
            if not vals:
                print(f"⚠️ 持仓 {p['code']} {p['name']} 行情获取失败，跳过")
                continue
            quotes.append({
                **p,
                "name": vals[1] or p['name'],
                "price": safe_float(vals[3]),
                "change_pct": safe_float(vals[32]),
                "amount_yi": safe_float(vals[37]) / 10000 if safe_float(vals[37]) else None,
                "turnover": safe_float(vals[38], default=None),   # 换手率，ETF 可能为空
                "pe": safe_float(vals[39], default=None),         # PE，ETF 为空
                "total_mv_yi": safe_float(vals[45], default=None),  # 总市值(亿)，ETF 为空
            })
        return quotes

    def generate_report(self, date=None):
        """生成复盘报告"""
        if date is None:
            date = datetime.now().strftime("%Y-%m-%d")
        date_ymd = date.replace("-", "")

        print(f"正在生成 {date} A股复盘报告...\n")

        # 获取数据
        indices = self.get_indices()
        top5_rows, bottom5_rows, leader, all_items = self.get_sectors()
        top10_rows, bottom10_rows, concept_leader, concept_items = self.get_concepts()

        # 当前持仓（台账快照 + 腾讯行情）
        positions = load_positions()
        pos_quotes = self.get_positions_quotes(positions) if positions else []

        # 持仓标的日 K（持有建议规则用；腾讯 ifzq 不封 IP，个股 70 根 / ETF 320 根）
        sh_klines = tencent_daily_kline("sh000001", HOLD_RULES["kline_stock"])
        for q in pos_quotes:
            n = HOLD_RULES["kline_etf"] if is_etf_code(q['code']) else HOLD_RULES["kline_stock"]
            prefix = "sh" if q['code'][0] in "65" else "sz"
            q['klines'] = tencent_daily_kline(prefix + q['code'], n)

        # 情绪与打板（东财四池，经 em_get 串行限流，每间隔≥1s）
        sentiment = limit_up_sentiment(date_ymd)
        yesterday = yesterday_limit_up_follow(date_ymd)

        # 北向资金
        hsgt = hsgt_realtime()

        # 全市场龙虎榜
        dt = daily_dragon_tiger(trade_date=date)

        # 板块主力资金流向（行业 + 概念，今日，含净流出）
        industry_fund = self.get_board_fund_flow("industry", top_n=10)
        concept_fund = self.get_board_fund_flow("concept", top_n=10)

        # 量能温度（vs 5 日均量）/ 全市场涨跌家数 / 涨停题材归因 / 昨日两市成交额
        vol_temp = turnover_temp()
        prev_turnover = prev_two_market_turnover(date)
        breadth = market_breadth()
        ths_reasons = ths_limit_up_reasons(date_ymd)

        # 全市场两融余额（T+1 披露，取最新一条）
        margin = margin_balance()

        # 明日事件（解禁 / 新股），"明日" = 下一个交易日
        # （简化口径只跳周末、不识别节假日，与 prev_trade_date 同款限制）
        nxt = datetime.strptime(date, "%Y-%m-%d") + timedelta(days=1)
        while nxt.weekday() >= 5:  # 5=周六 6=周日
            nxt += timedelta(days=1)
        tomorrow = nxt.strftime("%Y-%m-%d")
        lift_tomorrow = lift_stocks(tomorrow, top_n=5)
        ipo_tomorrow = ipo_apply(tomorrow)

        # 计算市场统计（基于指数）
        total_idx = len(indices)
        up_count = sum(1 for i in indices if i['change_pct'] > 0)
        down_count = sum(1 for i in indices if i['change_pct'] < 0)
        flat_count = sum(1 for i in indices if i['change_pct'] == 0)
        avg_change = sum(i['change_pct'] for i in indices) / total_idx if total_idx else 0

        # 持仓组合统计（权重口径：台账填了仓位%则按仓位加权，否则等权）
        pos_up = sum(1 for q in pos_quotes if q['change_pct'] > 0)
        pos_down = sum(1 for q in pos_quotes if q['change_pct'] < 0)
        if pos_quotes:
            weights = [q['weight_pct'] for q in pos_quotes if q['weight_pct']]
            if weights:
                total_w = sum(weights)
                port_chg = sum(q['change_pct'] * (q['weight_pct'] or 0)
                               for q in pos_quotes) / total_w
                port_weight_note = f"仓位加权（合计 {total_w:.1f}%）"
            else:
                port_chg = sum(q['change_pct'] for q in pos_quotes) / len(pos_quotes)
                port_weight_note = "等权（台账未填仓位%）"
            # indices[0] 固定为上证指数（sh000001）
            sh_chg = indices[0]['change_pct'] if indices else 0.0
            port_excess = port_chg - sh_chg
            pos_best = max(pos_quotes, key=lambda q: q['change_pct'])
            pos_worst = min(pos_quotes, key=lambda q: q['change_pct'])
        else:
            port_chg = port_excess = None
            port_weight_note = ""
            pos_best = pos_worst = None

        # ── 格式化工具 ──────────────────────────────────────────────────────
        def fmt(val, unit="", percent=False):
            """格式化数值：None → '—'，支持单位/百分比。"""
            if val is None:
                return "—"
            if percent:
                return f"{val:.2f}%"
            return f"{val:.2f}{unit}"

        def fmt_yi(val):
            """fmt 专用亿元单位：None → '—'。"""
            if val is None:
                return "—"
            return f"{val:.2f}亿"

        def pct(val):
            """百分比快捷格式：None → '—'。"""
            return fmt(val, percent=True)

        def classify_emotion_cycle(zt_count, zb_count, break_rate, max_height):
            """情绪周期四档定位：冰点/启动、发酵/主升、高潮/分歧、退潮/冰点。"""
            if zb_count > 30 or (break_rate > 30 and zt_count < 50):
                return "退潮、冰点"
            if zt_count > 80 and break_rate < 20:
                return "发酵、主升"
            if break_rate > 30 and max_height <= 3:
                return "高潮、分歧"
            return "冰点、启动"

        # 情绪周期档位（持仓仓位纪律对照与打板情绪章节共用）
        cycle = classify_emotion_cycle(sentiment['zt_count'], sentiment['zb_count'],
                                       sentiment['break_rate'], sentiment['max_height'])

        # ── ① 市场概况 ──────────────────────────────────────────────────────
        # 按涨跌幅分色 + PE/PB 简判（ PE<15 低估 / PB<1.5 便宜）
        idx_analysis = []
        for idx in indices:
            arrow = "📈" if idx['change_pct'] > 0 else "📉" if idx['change_pct'] < 0 else "➡️"
            # 指数无 PE（vals[29] 为空），PB=vals[39]，换手率=vals[43]，成交额=vals[37]/10000，股息率=vals[46]
            pe = fmt(idx['pe']) if idx['pe'] is not None else "—"
            pb = fmt(idx['pb']) if idx['pb'] is not None else "—"
            ty = fmt(idx['turnover_pct']) if idx.get('turnover_pct') is not None else "—"
            amt = fmt_yi(idx['turnover_yi']) if idx.get('turnover_yi') is not None else "—"
            dy = fmt(idx['dividend_yield'], percent=True)
            # 简估值标签
            pe_label = "低估" if (idx['pe'] or 0) < 15 else "贵重" if (idx['pe'] or 0) > 25 else "合理"
            pb_label = "便宜" if (idx['pb'] or 0) < 1.5 else "偏高" if (idx['pb'] or 0) > 3 else "合理"
            idx_analysis.append({
                "name": idx['name'],
                "arrow": arrow,
                "price": idx['price'],
                "change": idx['change_pct'],
                "change_amt": idx['change_amt'],
                "pe": pe,
                "pb": pb,
                "ty": ty,
                "amt": amt,
                "dy": dy,
                "pe_label": pe_label,
                "pb_label": pb_label,
            })

        # 先写结论（3句话，使用当前已计算的市场统计与情绪数据）
        break_rate_val = sentiment.get('break_rate', 0)
        if up_count > down_count * 1.5:
            quality = "趋势延续"
        elif break_rate_val > 30 and sentiment['max_height'] <= 3:
            quality = "高位分歧"
        elif sentiment['dt_count'] > 30:
            quality = "退潮"
        else:
            quality = "修复"

        total_north = None
        if hsgt.get("hgt_close") is not None and hsgt.get("sgt_close") is not None:
            total_north = hsgt["hgt_close"] + hsgt["sgt_close"]
        if total_north is not None and total_north > 50:
            driver = "流动性主导"
        else:
            driver = "题材轮动"

        if cycle.startswith("冰点"):
            action = "观望、小仓试错"
        elif cycle.startswith("发酵"):
            action = "顺势加仓，主攻龙头"
        elif cycle.startswith("高潮"):
            action = "兑现利润，只做龙头"
        else:
            action = "空仓或防守，减仓高位"

        report = f"""# 📊 A股今日复盘 — {date}

---

### 📌 先写结论（3句话，不超过100字）

- **一句话定性**：{quality}。
- **一句话归因**：{driver}。
- **一句话应对**：{action}。

---

## 一、市场概况

### 主要指数表现

| 指数 | 收盘 | 涨跌幅 | 涨跌额 | PB | 换手率 | 成交额 | 股息率 | PE/BP判断 |
|------|------|--------|--------|----|--------|--------|--------|----------|
"""
        for a in idx_analysis:
            report += f"| {a['arrow']} {a['name']} | {a['price']:,.2f} | **{a['change']:+.2f}%** | {a['change_amt']:+.2f} | {a['pb']} | {a['ty']} | {a['amt']} | {a['dy']} | {a['pe_label']}/{a['pb_label']} |\n"

        # 增补：量能、涨跌家数比、中位数（仅统计上交所+深交所主板）
        # 标准「两市成交额」 = 上证指数 + 深证成指 两只宽基指数
        main_names = {"上证指数", "深证成指"}
        main_turnover = sum(i['turnover_yi'] for i in indices if i['turnover_yi'] is not None and i['name'] in main_names)
        # 涨跌比与中位数：统计全部8只主要指数
        idx_up = sum(1 for i in indices if i['change_pct'] > 0)
        idx_down = sum(1 for i in indices if i['change_pct'] < 0)
        idx_flat = sum(1 for i in indices if i['change_pct'] == 0)
        idx_changes = sorted(i['change_pct'] for i in indices if i['change_pct'] is not None)
        mid_change = idx_changes[len(idx_changes) // 2] if idx_changes else None
        mid_s = f"{mid_change:+.2f}%" if mid_change is not None else "—"
        report += f"\n| 指标 | 内容 | 说明 |\n"
        report += f"|------|------|------|\n"
        turnover_cell = f"{main_turnover:.2f} 亿元"
        if prev_turnover and prev_turnover > 0:
            diff = main_turnover - prev_turnover
            pct = diff / prev_turnover * 100
            turnover_cell += f"（较昨日 {diff:+.2f} 亿元 / {pct:+.2f}%）"
        report += f"| **两市成交额** | {turnover_cell} | 上证+深证两只宽基指数 |\n"
        report += f"| **指数涨跌比** | 涨 {idx_up} / 跌 {idx_down} / 平 {idx_flat} | 主要指数口径 |\n"
        report += f"| **中位数涨跌幅** | {mid_s} | 主要指数中位数 |\n"
        if breadth.get("up") is not None:
            report += (f"| **全市场涨跌家数** | 上涨 {breadth['up']} / 下跌 {breadth['down']} "
                       f"| 沪深两市合计（赚钱效应口径） |\n")
        else:
            report += "| **全市场涨跌家数** | — | push2 接口失联，重试或更换网络环境可恢复 |\n"
        # 量能温度：今日成交量 vs 前 5 日均量（腾讯 ifzq 日 K，成交量口径）
        if vol_temp.get("ratio") is not None:
            ratio = vol_temp["ratio"]
            vol_label = "放量" if ratio > 1.3 else "缩量" if ratio < 0.8 else "平量"
            report += (f"| **量能温度** | 两市成交额 {main_turnover:.2f} 亿元；量比 {ratio}x（vs 5 日均量，{vol_label}） "
                       f"| 腾讯日 K 成交量口径 |\n")
        else:
            report += f"| **量能温度** | 两市成交额 {main_turnover:.2f} 亿元；量比 — | 腾讯日 K 取数失败 |\n"

        report += "\n---\n\n## 二、行业板块\n\n"

        # 口径标注：备源降级时如实标注（东财为主源，失联时自动降级）
        if top5_rows and top5_rows[0].get("src") == "ths":
            report += ("> ⚠️ 口径：同花顺行业分类（东财 push2 接口失联，已自动降级备源；"
                       "成交额为同花顺口径）\n\n")

        # 涨幅前5行业
        report += "### 🔥 涨幅前5行业\n\n"
        if top5_rows:
            report += "| 行业代码 | 行业名称 | 涨跌幅 | 成交额 |\n"
            report += "|----------|----------|--------|--------|\n"
            for it in top5_rows:
                code = it.get("code", "")
                name = it.get("name", "未知")
                change = it.get("change_pct", 0)
                turnover = it.get("turnover_yi", 0)
                report += f"| {code} | {name} | {change:+.2f}% | {fmt_yi(turnover)} |\n"
        else:
            report += "*东财与同花顺行业数据均获取失败，请检查网络环境.*\n"

        report += "\n### 📉 跌幅前5行业\n\n"
        if bottom5_rows:
            report += "| 行业代码 | 行业名称 | 涨跌幅 | 成交额 |\n"
            report += "|----------|----------|--------|--------|\n"
            for it in bottom5_rows:
                code = it.get("code", "")
                name = it.get("name", "未知")
                change = it.get("change_pct", 0)
                turnover = it.get("turnover_yi", 0)
                report += f"| {code} | {name} | {change:+.2f}% | {fmt_yi(turnover)} |\n"
        else:
            report += "*东财与同花顺行业数据均获取失败，请检查网络环境.*\n"

        # 领涨股
        if leader:
            l_name = leader.get("f14", "未知")
            l_change = safe_float(leader.get("f3", 0))
            l_turnover_raw = safe_float(leader.get("f37", 0))
            l_turnover = l_turnover_raw / 10000 if (l_turnover_raw is not None and l_turnover_raw != 0) else None
            report += f"\n**🏆 今日领涨行业**: {l_name} ({l_change:+.2f}%，成交额 {fmt_yi(l_turnover)})**\n"
        else:
            report += "\n**🏆 今日领涨行业**: 数据不可用**\n"

        report += "\n---\n\n## 三、概念板块\n\n"

        if top10_rows and top10_rows[0].get("src") == "sina":
            report += ("> ⚠️ 口径：新浪概念分类（东财 push2 接口失联，已自动降级备源；"
                       "成交额为新浪口径）\n\n")

        # 概念涨跌概览
        report += "### 🔎 概念全景概览\n\n"
        if top10_rows or bottom10_rows:
            total_n = max(len(top10_rows) + len(bottom10_rows), 1)
            total_change = sum(it.get("change_pct", 0) for it in top10_rows + bottom10_rows)
            avg_change = total_change / total_n
            top_name = top10_rows[0]["name"] if top10_rows else "—"
            b_name = bottom10_rows[0]["name"] if bottom10_rows else "—"
            report += f"- **覆盖概念**: {total_n} 只\n"
            report += f"- **平均涨跌幅**: {avg_change:+.2f}%\n"
            if top10_rows:
                report += f"- **领涨**: {top_name} (+{top10_rows[0]['change_pct']:.2f}%)\n"
            if bottom10_rows:
                report += f"- **领跌**: {b_name} ({bottom10_rows[0]['change_pct']:.2f}%)\n"
        else:
            report += "- 概念数据暂不可获取\n"

        # 涨幅前10概念（含排名与换手率判断）
        report += "### 💡 涨幅前10概念\n\n"
        if top10_rows:
            report += "| 排名 | 概念代码 | 概念名称 | 涨跌幅 | 成交额 | 换手率判断 |\n"
            report += "|------|----------|----------|--------|--------|------------|\n"
            for idx, it in enumerate(top10_rows, 1):
                code = it.get("code", "")
                name = it.get("name", "未知")
                change = it.get("change_pct", 0)
                turnover = it.get("turnover_yi", 0)
                turn_label = "重点" if turnover and turnover > 3 else "轻度" if turnover and turnover < 0.5 else "正常"
                report += f"| {idx} | {code} | {name} | {change:+.2f}% | {fmt_yi(turnover)} | {turn_label} |\n"
        else:
            report += "*东财与新浪概念数据均获取失败，请检查网络环境.*\n"

        report += "\n### 📉 跌幅前10概念\n\n"
        if bottom10_rows:
            report += "| 排名 | 概念代码 | 概念名称 | 涨跌幅 | 成交额 | 换手率判断 |\n"
            report += "|------|----------|----------|--------|--------|------------|\n"
            for idx, it in enumerate(bottom10_rows, 1):
                code = it.get("code", "")
                name = it.get("name", "未知")
                change = it.get("change_pct", 0)
                turnover = it.get("turnover_yi", 0)
                turn_label = "重点" if turnover and turnover > 3 else "轻度" if turnover and turnover < 0.5 else "正常"
                report += f"| {idx} | {code} | {name} | {change:+.2f}% | {fmt_yi(turnover)} | {turn_label} |\n"
        else:
            report += "*东财与新浪概念数据均获取失败，请检查网络环境.*\n"

        # 领涨概念
        if concept_leader:
            c_name = concept_leader.get("f14", "未知")
            c_change = safe_float(concept_leader.get("f3", 0))
            c_turnover_raw = safe_float(concept_leader.get("f37", 0))
            c_turnover = c_turnover_raw / 10000 if (c_turnover_raw is not None and c_turnover_raw != 0) else None
            report += f"\n**💫 今日领涨概念**: {c_name} ({c_change:+.2f}%，成交额 {fmt_yi(c_turnover)})**\n"
        else:
            report += "\n**💫 今日领涨概念**: 数据不可用**\n"

        report += "\n---\n\n## 四、当前持仓\n\n"
        report += ("> 口径：持仓清单为 [持仓台账](../../../05-交易与持仓/持仓台账.md)「一、当前持仓」当前快照，"
                   "行情为腾讯收盘口径；`--date` 指定历史日期时行情仍为最新时点，不回溯历史。\n\n")

        if pos_quotes:
            report += "### 📁 持仓明细\n\n"
            report += ("| 名称(代码) | 现价 | 今日涨跌 | 持仓盈亏% | 今日成交额 | 换手率 | 总市值 "
                       "| 止损位 | 距止损 | 持有天数 | 建仓日 | 主线 / 持有逻辑 |\n")
            report += "|---|---|---|---|---|---|---|---|---|---|---|---|\n"
            for q in pos_quotes:
                arrow = "📈" if q['change_pct'] > 0 else "📉" if q['change_pct'] < 0 else "➡️"
                # 持仓盈亏% = 现价 / 台账成本价 - 1（摊薄口径，与券商 App 成本一致）
                pnl_pct = (q['price'] / q['cost'] - 1) * 100 if q['price'] else None
                pnl_text = f"{pnl_pct:+.2f}%" if pnl_pct is not None else "—"
                # 距止损% = 现价 / 止损位 - 1，负值即已破止损
                if q['stop_loss'] and q['price']:
                    stop_dist = (q['price'] / q['stop_loss'] - 1) * 100
                    stop_mark = "🚨 " if stop_dist < 0 else "⚠️ " if stop_dist < 3 else ""
                    stop_text = f"{stop_mark}{stop_dist:+.1f}%"
                else:
                    stop_text = "—"
                # 持有天数（建仓日解析失败则 —）
                hold_text = "—"
                if q['open_date']:
                    try:
                        od = datetime.strptime(q['open_date'][:10], "%Y-%m-%d")
                        hold_text = str((datetime.strptime(date, "%Y-%m-%d") - od).days)
                    except ValueError:
                        pass
                report += (f"| {arrow} {q['name']}（{q['code']}） | {q['price']:.2f} "
                           f"| {q['change_pct']:+.2f}% | {pnl_text} "
                           f"| {fmt_yi(q['amount_yi'])} | {fmt(q['turnover'], percent=True)} "
                           f"| {fmt_yi(q['total_mv_yi'])} | {fmt(q['stop_loss'])} | {stop_text} "
                           f"| {hold_text} | {q['open_date'] or '—'} | {q['logic'] or '—'} |\n")

            report += "\n### 📊 组合概览\n\n"
            report += f"- **持仓**: {len(pos_quotes)} 只（今日 {pos_up} 涨 / {pos_down} 跌）\n"
            report += f"- **组合今日涨跌**: {port_chg:+.2f}%（{port_weight_note}）\n"
            report += (f"- **vs 上证指数**: {port_excess:+.2f}%（上证 {sh_chg:+.2f}%，"
                       f"{'跑赢' if port_excess >= 0 else '跑输'}）\n")
            if pos_best is not None and pos_worst is not None:
                report += (f"- **今日最强 / 最弱**: {pos_best['name']} {pos_best['change_pct']:+.2f}%"
                           f" / {pos_worst['name']} {pos_worst['change_pct']:+.2f}%\n")

            # 持有建议（持仓持有规则检查，个股/ETF 双轨；蓝本《持仓持有的规则》+ 交易体系总纲）
            report += "\n### 🎯 持有建议（持仓规则检查）\n\n"
            report += ("> 持有不是默认状态，每天需被「持有前提」重新验证：个股=趋势结构/量价/相对强度，"
                       "ETF=回撤阈值为主轴。规则化检查结论，不构成买卖指令，数据缺失标「未验证」。\n\n")
            _icon = {"exit": "🚨", "watch": "⚠️", "ok": "✅"}
            _rank = {"exit": 0, "watch": 1, "ok": 2}
            advices = []
            for q in pos_quotes:
                if is_etf_code(q['code']):
                    level, hits, notes = etf_hold_advice(q, q.get('klines') or [])
                    notes.append("估值分位需人工对照（理杏仁/中证指数官网）")
                else:
                    level, hits, notes = stock_hold_advice(q, q.get('klines') or [], sh_klines)
                advices.append((_rank[level], q, level, hits, notes))
            advices.sort(key=lambda x: x[0])   # 脆弱者在前：优先减持有前提最脆弱的仓位，而非亏得最多的
            for _, q, level, hits, notes in advices:
                text = "；".join(hits)
                if notes:
                    text += "。备注：" + "；".join(notes)
                report += f"- {_icon[level]} **{q['name']}（{q['code']}）**: {text}\n"

            # 组合级：情绪周期档位 → 仓位上限对照（总纲第四节；规则 8「仓位上限先于个股判断」）
            limits = CYCLE_POSITION_LIMITS.get(cycle)
            if limits:
                report += (f"- 📋 **仓位纪律对照**（当前情绪周期：{cycle}）：单票上限 {limits[0]} / "
                           f"总仓位上限 {limits[1]} —— {limits[2]}\n")
            if not any(q['weight_pct'] for q in pos_quotes):
                report += "- 📋 台账未填仓位%，总仓位是否超限无法自动核对，请人工对照\n"
        else:
            report += "*持仓台账为空或未维护（05-交易与持仓/持仓台账.md），跳过持仓分析。*\n"

        # 新增：打板情绪章节
        report += "\n\n---\n\n## 五、打板情绪与涨跌停池\n\n"

        report += "### 📊 涨停 / 炸板 / 跌停池概览\n\n"
        report += f"- **涨停家数**: {sentiment['zt_count']} 只\n"
        report += f"- **炸板家数**: {sentiment['zb_count']} 只\n"
        report += f"- **炸板率**: {sentiment['break_rate']}%\n"
        report += f"- **跌停家数**: {sentiment['dt_count']} 只\n"
        zt_n = sentiment['zt_count']
        zb_n = sentiment['zb_count']
        approx_seal = round(zt_n / (zt_n + zb_n) * 100, 1) if (zt_n + zb_n) else 0
        report += f"- **封板率（近似）**: {approx_seal}%（近似口径：zt/(zt+zb)，盘中触及涨停数未获取）\n"
        report += f"- **情绪周期定位**: {cycle}\n"
        report += f"- **最高连板**: {sentiment['max_height']} 板\n"
        report += f"- **连板梯队**: {sentiment['ladder'] if sentiment['ladder'] else '暂无数据'}\n"

        # 昨涨停今表现
        report += "\n### 🔄 昨涨停今日表现（晋级率）\n\n"
        if yesterday['count'] > 0:
            report += f"- **昨日涨停总数**: {yesterday['count']} 只\n"
            report += f"- **今日仍涨停（晋级）**: {yesterday['up_count']} 只\n"
            report += f"- **晋级率**: {yesterday['advance_rate']}%\n"
        else:
            report += "*昨日涨停数据暂不可获取.*\n"

        # 涨停池前5
        zt_rows = em_zt_pool(date_ymd)
        if zt_rows:
            report += "\n### 🏆 涨停池前5（按封板时间）\n\n"
            report += "| 代码 | 股票名称 | 涨跌幅 | 连板数 | 封板资金 | 首次封板 | 最后封板 | 炸板次数 |\n"
            report += "|------|----------|--------|--------|----------|----------|----------|----------|\n"
            for s in zt_rows[:5]:
                report += f"| {s['code']} | {s['name']} | {s['pct']:+.2f}% | {s['limit_days']}板 | {s['seal_fund']/1e8:.2f}亿 | {s['first_seal']} | {s['last_seal']} | {s['break_times']}次 |\n"

        # 炸板池前5
        zb_rows = em_zb_pool(date_ymd)
        if zb_rows:
            report += "\n### 💥 炸板池前5\n\n"
            report += "| 代码 | 股票名称 | 涨跌幅 | 涨停价 | 当前价 | 炸板次数 | 振幅 | 涨速 |\n"
            report += "|------|----------|--------|--------|--------|----------|------|------|\n"
            for s in zb_rows[:5]:
                report += f"| {s['code']} | {s['name']} | {s['pct']:+.2f}% | {s['limit_price']:.2f} | {s['price']:.2f} | {s['break_times']}次 | {s['amplitude']:.2f}% | {s['speed']:.2f}%/分 |\n"

        # 涨停题材归因（同花顺涨停揭秘）
        if ths_reasons.get("themes"):
            report += (f"\n### 🎯 涨停题材归因（同花顺口径 {ths_reasons['count']} 只）\n\n")
            report += "- **题材 TOP8**：" + " / ".join(f"{t}×{n}" for t, n in ths_reasons["themes"]) + "\n"
        if ths_reasons.get("board_types"):
            bt_text = " / ".join(f"{k}×{v}" for k, v in ths_reasons["board_types"].items())
            report += f"- **板型分布**：{bt_text}\n"

        # 跨年龙虎榜
        report += "\n---\n\n## 六、全市场龙虎榜前10\n\n"
        dt_stocks = dt.get("stocks", [])
        if dt_stocks:
            report += f"龙虎榜共 {dt['total_records']} 条记录，以下为净买入前10：\n\n"
            report += "| 代码 | 股票名称 | 涨跌幅 | 收盘价 | 净买入 | 买入 | 卖出 | 换手率 | 上榜原因 |\n"
            report += "|------|----------|--------|--------|--------|------|------|--------|----------|\n"
            for s in dt_stocks[:10]:
                report += f"| {s['code']} | {s['name']} | {s['change_pct']:+.2f}% | {s['close']:.2f} | {s['net_buy_wan']:.1f}万 | {s['buy_wan']:.1f}万 | {s['sell_wan']:.1f}万 | {s['turnover_pct']:.2f}% | {s['reason']} |\n"
        else:
            report += "*今日无龙虎榜数据（非交易日或盘后未更新）。*\n"

        # 资金动向章节（北向资金 + 板块主力资金流向）
        report += "\n---\n\n## 七、资金动向\n\n"

        # 北向资金（同花顺口径；标签不用「累计」——数值可负，实为净买入口径而非历史累计存量）
        hgt_close = hsgt.get("hgt_close")
        sgt_close = hsgt.get("sgt_close")
        total_north = None
        if hgt_close is not None and sgt_close is not None:
            total_north = hgt_close + sgt_close
        if hgt_close is not None:
            report += f"- **沪股通净买入**: {hgt_close:+.2f} 亿元（同花顺口径）\n"
        else:
            report += "- **沪股通净买入**: —\n"
        if sgt_close is not None:
            report += f"- **深股通净买入**: {sgt_close:+.2f} 亿元（同花顺口径）\n"
        else:
            report += "- **深股通净买入**: —\n"
        if total_north is not None:
            north_dir = "净流入" if total_north > 0 else "净流出"
            report += f"- **北向资金合计净买入**: {north_dir} {abs(total_north):.2f} 亿元\n"
        else:
            report += "- **北向资金合计净买入**: —\n"

        # 全市场两融余额（T+1 披露）
        if margin:
            chg_dir = "增加" if margin["chg_yi"] > 0 else "减少"
            rz_dir = f"，融资净买入 {margin['rzjme_yi']:+.1f} 亿" if margin.get("rzjme_yi") else ""
            report += (f"- **两融余额**（{margin['date']}，T+1）：{margin['balance_yi']:,.0f} 亿元，"
                       f"环比{chg_dir} {abs(margin['chg_yi']):.1f} 亿{rz_dir}\n")
        else:
            report += "- **两融余额**: —（datacenter 取数失败）\n"

        # 板块主力资金流向概览
        report += "\n### 📊 板块主力资金流向概览\n\n"

        # 备源降级时如实标注口径
        _fund_src = None
        for _f in (industry_fund, concept_fund):
            if _f.get("in"):
                _fund_src = _f["in"][0].get("src")
                break
        if _fund_src == "ths":
            report += ("> ⚠️ 口径：同花顺板块资金流（东财 push2 接口失联，已自动降级备源；"
                       "仅涨幅前50板块样本内净额排名，超大/大/中/小单东财独有不提供，显示 —）\n\n")

        def _fund_table(fund: dict, label: str) -> str:
            """构造某板块类型（行业/概念）的净流入前10表格 + 净流出前5文字行。"""
            rows_in = fund.get("in", [])
            rows_out = fund.get("out", [])
            if not rows_in and not rows_out:
                return f"- {label}主力资金流向暂不可获取（东财与同花顺备源均失联，稍后重试）\n"
            text = f"#### {label}主力净流入前10\n\n"
            text += "| 排名 | 代码 | 名称 | 主力净流入 | 占比% | 超大单 | 大单 | 中单 | 小单 |\n"
            text += "|------|------|------|----------|------|--------|------|------|------|\n"
            for idx, it in enumerate(rows_in, 1):
                def _fmt_amt(v):
                    if v is None:
                        return "—"
                    return f"{v/1e8:.2f}亿" if abs(v) >= 1e8 else f"{v:.0f}"
                main_pct = it.get("main_pct")
                text += (f"| {idx} | {it.get('code', '')} | {it.get('name', '未知')} "
                         f"| {_fmt_amt(it.get('main_net', 0))} | {'—' if main_pct is None else f'{main_pct:.2f}%'} "
                         f"| {_fmt_amt(it.get('super_large'))} | {_fmt_amt(it.get('large'))} "
                         f"| {_fmt_amt(it.get('medium'))} | {_fmt_amt(it.get('small'))} |\n")
            if rows_out:
                out_text = "、".join(
                    f"{it['name']}({it['main_net']/1e8:+.2f}亿)" for it in rows_out)
                text += f"\n**{label}主力净流出前5**：{out_text}\n"
            return text

        report += _fund_table(industry_fund, "行业")
        report += "\n"
        report += _fund_table(concept_fund, "概念")

        # 市场总结
        report += "\n---\n\n## 八、市场总结\n\n"

        report += f"- **指数涨跌**: {up_count}涨 {down_count}跌 {flat_count}平，平均涨跌幅 {avg_change:+.2f}%\n"
        if pos_quotes:
            report += (f"- **持仓概况**: {len(pos_quotes)} 只持仓，今日 {pos_up}涨 {pos_down}跌，"
                       f"组合 {port_chg:+.2f}%（{port_weight_note}），vs 上证 {port_excess:+.2f}%\n")
        else:
            report += "- **持仓概况**: 持仓台账为空，未纳入分析\n"

        # 结构特征判断
        if abs(up_count - down_count) <= total_idx * 0.2:
            structure = "普涨普跌，市场结构分散"
        elif up_count > down_count * 1.5:
            structure = "多空分化偏多，主力资金多向上作用"
        else:
            structure = "空头主导，全面回调"

        report += f"- **市场结构**: {structure}\n"

        # 增补：结构详判文字
        if up_count > down_count * 1.5:
            detail_text = "多空分化偏多，主力资金多向上作用"
        elif up_count < down_count * 1.5 and down_count > 40:
            detail_text = "空头主导，全面回调"
        elif abs(up_count - down_count) <= total_idx * 0.2:
            detail_text = "普涨普跌，市场结构分散"
        else:
            detail_text = "结构分化，关注强者"
        report += f"- **市场结构详判**: {detail_text}\n"

        # 情绪总结
        if sentiment['zt_count'] > 0:
            report += f"- **情绪温度**: 涨停{sentiment['zt_count']}只 / 炸板{sentiment['zb_count']}只（炸板率{sentiment['break_rate']}%） / 跌停{sentiment['dt_count']}只，最高{sentiment['max_height']}连板\n"
        if yesterday['count'] > 0:
            report += f"- **赚钱效应**: 昨日涨停{ yesterday['count']}只，今日晋级{yesterday['advance_rate']}%（{yesterday['up_count']}只仍涨停）\n"
        if total_north is not None:
            north_dir = "净流入" if total_north > 0 else "净流出"
            report += f"- **北向资金**: 今日{north_dir} {abs(total_north):.2f} 亿元\n"

        # 板块主力资金流向总结
        if industry_fund.get("in_count") or industry_fund.get("out_count"):
            report += (f"- **行业主力资金**: 流入{industry_fund['in_count']}行业 / "
                       f"流出{industry_fund['out_count']}行业")
            if industry_fund.get("in"):
                top_ind = industry_fund["in"][0]
                report += f"，最大流入 {top_ind['name']} ({top_ind['main_net']/1e8:+.2f}亿元)"
            report += "\n"
        if concept_fund.get("in_count") or concept_fund.get("out_count"):
            report += (f"- **概念主力资金**: 流入{concept_fund['in_count']}概念 / "
                       f"流出{concept_fund['out_count']}概念")
            if concept_fund.get("in"):
                top_con = concept_fund["in"][0]
                report += f"，最大流入 {top_con['name']} ({top_con['main_net']/1e8:+.2f}亿元)"
            report += "\n"

        # 明日事件渲染文本（解禁表格 / 新股列表）
        if lift_tomorrow:
            lift_table = ("| 代码 | 名称 | 解禁类型 | 解禁股数(万股) | 解禁市值(亿) |\n"
                          "|------|------|----------|----------------|--------------|\n")
            for it in lift_tomorrow:
                lift_table += (f"| {it['code']} | {it['name']} | {it['type']} "
                               f"| {it['shares_wan']:,.0f} | {it['mktcap_yi']:.2f} |\n")
        else:
            lift_table = "*明日无限售解禁。*"

        if ipo_tomorrow:
            ipo_lines = []
            for it in ipo_tomorrow:
                price_s = f"{it['issue_price']:.2f}" if it['issue_price'] else "—"
                pe_s = f"{it['issue_pe']:.0f}" if it['issue_pe'] else "—"
                ipo_lines.append(f"- **{it['name']}**（{it['board']}）发行价 {price_s}，发行 PE {pe_s}")
            ipo_text = "\n".join(ipo_lines) + "\n"
        else:
            ipo_text = "*明日无新股申购。*"

        # 明日关注
        report += f"""

---

## 九、明日关注

### 明日三种情景（触发条件 + 指数区间 + 应对动作）

| 情景 | 触发条件 | 指数区间 | 应对动作 |
|------|----------|----------|----------|
| **乐观** | 成交放大至 1.3 倍 5 日均 + 北向净流入 > 0 | 指数站上 20 日线 | 加仓至目标仓位，主攻领涨板块 |
| **中性** | 成交基本不变 + 北向小额流入 | 指数围绕 20 日线震荡 | 持仓不动，只做有逻辑的龙头 |
| **悲观** | 成交缩至 0.8 倍 5 日均 + 跨日炸板 > 30 只 | 指数跌破 20 日线 | 清至现金，防守高位股，观望观察 |

### 📅 明日（{tomorrow}）事件提醒

#### 限售解禁 TOP5（按解禁市值）

{lift_table}

#### 新股申购

{ipo_text}

- **成交量能否延续**：关注总成交额是否放大
- **北向资金动向**：沪股通/深股通净流入情况
- **板块持续性**：今日领涨行业/概念是否能继续活跃
- **打板情绪**：连板高度与炸板率能否维持，昨涨停晋级率是否企稳
- **重点事件**：对照上方明日解禁/新股提醒，避开解禁抛压股
- **明日三情景**：参考上表选择对应情景
- **风险防控**：若出现跌停扩散（>30只），第一动作是减至现金仓位

---

**报告生成时间**: {datetime.now().strftime('%Y-%m-%d %H:%M')}
**数据来源**: 腾讯财经（指数/持仓个股与 ETF 实时行情、指数日 K 量能）、持仓台账（05-交易与持仓/持仓台账.md，持仓快照与成本/止损口径）、东方财富（四池情绪、龙虎榜、两融余额、全市场涨跌家数、明日解禁/新股，经 `em_get` 串行限流）、同花顺（北向资金 hsgtApi、涨停题材归因）。行业/概念板块涨跌与主力资金流主源为东财 push2，失联时自动降级：行业→同花顺行业主页、概念→新浪概念分类、板块资金流→同花顺板块资金流页（报告相应章节标注口径）
"""

        return report


def main():
    parser = argparse.ArgumentParser(description="A股每日复盘报告生成工具")
    parser.add_argument("--date", help="指定日期 (YYYY-MM-DD)，默认为今天")
    parser.add_argument("--output", help="输出文件路径，默认为 01-每日复盘/YYYY/YYYY-MM/YYYY-MM-DD-复盘.md")

    args = parser.parse_args()

    date = args.date or datetime.now().strftime("%Y-%m-%d")
    output = args.output or f"01-每日复盘/{date[:4]}/{date[:7]}/{date}-复盘.md"

    reviewer = StockReviewer()
    report = reviewer.generate_report(date)

    # 保存报告
    os.makedirs(os.path.dirname(output), exist_ok=True)
    with open(output, "w", encoding="utf-8") as f:
        f.write(report)

    print(f"\n✅ 复盘报告已生成：{output}")
    print("\n" + "="*60)
    print("报告预览：")
    print("="*60)
    print(report[:800] + "...\n")


if __name__ == "__main__":
    main()