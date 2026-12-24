#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
A股每日早盘脚本（盘前速览版）
交易日早上盘前运行，生成「今日早盘报告」：隔夜外盘 + 昨日 A 股要点 + 今日事件提醒 + 隔夜要闻。

使用方法:
    python3 07-工具与数据源/scripts/daily_morning_review.py
    python3 07-工具与数据源/scripts/daily_morning_review.py --date 2026-12-08
    python3 07-工具与数据源/scripts/daily_morning_review.py --output "02-每日早盘/2026/2026-12/2026-12-08-早盘.md"

与每日复盘（daily_stock_review.py）的分工：
    - 复盘脚本：盘后生成，看「今天发生了什么」（板块/个股/资金/龙虎榜全量明细）。
    - 早盘脚本：盘前生成，看「昨晚发生了什么 + 今天要注意什么」（隔夜外盘、
      昨日情绪要点、今日新股/解禁/业绩预告/宏观日历、隔夜要闻、新闻联播标题）。

数据来源分工：
    - 腾讯财经（不封 IP）：美股三大指数、纳斯达克中国金龙指数、A 股主要指数昨收
    - 新浪 hf_ 外盘：富时中国 A50 期指、伦敦金现、NYMEX 原油（夜盘/凌晨即反映隔夜）
    - 东财（全部经 em_get 串行限流）：昨日涨停四池情绪、昨日龙虎榜、今日解禁、
      近 7 日业绩预告、新股申购日历
    - 财联社（本地签名，零 key）：隔夜要闻快讯
    - 华尔街见闻：全球头条（score=2）+ 今日宏观日历（importance>=3）
    - 央视网：《新闻联播》前一晚标题（政策信号）

依赖仅 requests 与 urllib3。
"""

import requests
import urllib3
import argparse
import re
import html as html_lib
import hashlib
import time
import random
import os
from datetime import datetime, timedelta

urllib3.disable_warnings(urllib3.exceptions.InsecureRequestWarning)

UA = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) " \
     "AppleWebKit/537.36 (KHTML, like Gecko) " \
     "Chrome/120.0.0.0 Safari/537.36"


# ── 工具函数 ──────────────────────────────────────────────────────────
def safe_float(val, default=0.0):
    """将值安全转为 float，若为 None / '-' / 空字符串则返回 default。"""
    if val is None or val == '' or val == '-':
        return default
    try:
        return float(val)
    except (ValueError, TypeError):
        return default


def prev_trade_date(date_str: str) -> str:
    """给定 YYYY-MM-DD，返回其前一交易日（简化口径：往前跳过周六日，不识别节假日）。
    节假日误判时东财四池/龙虎榜按日期查询会返回空，报告中显示「无数据」，可 --date 手动指定。"""
    d = datetime.strptime(date_str, "%Y-%m-%d")
    for i in range(1, 15):
        cand = d - timedelta(days=i)
        if cand.weekday() < 5:
            return cand.strftime("%Y-%m-%d")
    return (d - timedelta(days=1)).strftime("%Y-%m-%d")


# ── 东财统一查询 helper（防封，自带节流 & Session复用，与复盘脚本保持一致） ──
def em_get(url, params=None, headers=None, timeout=20, retry=3):
    """发送东财请求的统一入口。
    - 最小间隔 1.0s + 随机抖动
    - 复用 EM_SESSION (Keep-Alive)
    - 默认带 UA + Referer
    - 明确禁用系统代理（东财接口必须直连，带代理必然失败）
    - 403 不重试（风控信号）；429/5xx/连接错误指数退避重试
    """
    global _em_last_call, _em_session

    for k in ["http_proxy", "https_proxy", "HTTP_PROXY", "HTTPS_PROXY",
              "ALL_PROXY", "all_proxy", "no_proxy", "NO_PROXY"]:
        os.environ.pop(k, None)

    if _em_last_call is not None:
        elapsed = time.monotonic() - _em_last_call
        min_interval = 1.0
        if elapsed < min_interval:
            time.sleep(min_interval - elapsed + random.uniform(0, 0.5))

    _em_last_call = time.monotonic()

    if _em_session is None:
        _em_session = requests.Session()
    session = _em_session

    default_headers = {
        "User-Agent": UA,
        "Referer": "https://quote.eastmoney.com/",
        "Accept": "application/json, text/javascript, */*; q=0.01",
    }
    if headers:
        default_headers.update(headers)

    for attempt in range(1, retry + 1):
        try:
            resp = session.get(
                url, params=params, headers=default_headers, timeout=timeout, verify=False,
                proxies={}  # 显式禁用代理，直连
            )
            if resp.status_code in (403, 429):
                if attempt < retry:
                    backoff = 2 ** attempt + random.uniform(0, 1)
                    time.sleep(backoff)
                    continue
                raise RuntimeError(f"Eastmoney API 返回 {resp.status_code}，可能已封禁 IP")
            resp.raise_for_status()
            return resp
        except (requests.exceptions.ProxyError, requests.exceptions.ConnectionError):
            if attempt < retry:
                backoff = 2 ** attempt + random.uniform(0, 1)
                time.sleep(backoff)
                continue
            raise
    return None


_em_last_call = 0
_em_session = None


# ── 东财数据中心统一查询（事件驱动类：解禁/业绩预告/新股） ─────────────
def em_datacenter(report_name, filter_str="", page_size=50,
                  sort_columns="", sort_types="-1") -> list:
    """东财数据中心统一查询（走 em_get 限流），返回 data 列表。"""
    url = "https://datacenter-web.eastmoney.com/api/data/v1/get"
    params = {
        "reportName": report_name, "columns": "ALL",
        "filter": filter_str, "pageNumber": "1", "pageSize": str(page_size),
        "sortColumns": sort_columns, "sortTypes": sort_types,
        "source": "WEB", "client": "WEB",
    }
    try:
        resp = em_get(url, params=params,
                      headers={"Referer": "https://data.eastmoney.com/"}, timeout=15)
        if resp is None:
            return []
        d = resp.json()
        return (d.get("result") or {}).get("data") or []
    except Exception as e:
        print(f"[WARN] 东财数据中心 {report_name} 请求失败: {e}")
        return []


# ── 东财四池常量与函数（与复盘脚本一致，涨停板行情中心 push2ex） ───────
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


def _em_zt_api(endpoint: str, sort: str, date: str) -> list:
    """东财涨停板行情中心通用请求（push2ex，走 em_get 限流）。"""
    url = f"https://push2ex.eastmoney.com/{endpoint}"
    params = {"ut": ZTB_UT, "dpt": "wz.ztzt", "Pageindex": 0,
              "pagesize": 10000, "sort": sort, "date": date}
    headers = {"User-Agent": UA, "Referer": "https://quote.eastmoney.com/"}
    try:
        r = em_get(url, params=params, headers=headers, timeout=10)
        return (r.json().get("data") or {}).get("pool") or []
    except Exception as e:
        print(f"[WARN] 涨停板池 {endpoint} 请求失败: {e}")
        return []


def em_zt_pool(date: str) -> list:
    """涨停池。date=YYYYMMDD（交易日）。"""
    out = []
    for p in _em_zt_api("getTopicZTPool", "fbt:asc", date):
        out.append({"code": p["c"], "name": p["n"], "price": p["p"] / 1000,
                    "pct": round(p["zdp"], 2), "limit_days": p["lbc"],
                    "first_seal": _fmt_zt_time(p["fbt"]), "seal_fund": p["fund"],
                    "break_times": p["zbc"], "industry": p.get("hybk", ""),
                    "zt_stat": f'{(p.get("zttj") or {}).get("days", "?")}天{(p.get("zttj") or {}).get("ct", "?")}板'})
    return out


def em_zb_pool(date: str) -> list:
    """炸板池（涨停后开板）。"""
    out = []
    for p in _em_zt_api("getTopicZBPool", "fbt:asc", date):
        out.append({"code": p["c"], "name": p["n"], "pct": round(p["zdp"], 2),
                    "break_times": p["zbc"], "industry": p.get("hybk", "")})
    return out


def em_dt_pool(date: str) -> list:
    """跌停池。"""
    out = []
    for p in _em_zt_api("getTopicDTPool", "fund:asc", date):
        out.append({"code": p["c"], "name": p["n"], "pct": round(p["zdp"], 2),
                    "industry": p.get("hybk", "")})
    return out


def em_yzt_pool(date: str) -> list:
    """昨日涨停池（昨涨停今表现，算晋级率/赚钱效应）。"""
    out = []
    for p in _em_zt_api("getYesterdayZTPool", "zs:desc", date):
        out.append({"code": p["c"], "name": p["n"], "price": p["p"] / 1000,
                    "pct": round(p["zdp"], 2), "industry": p.get("hybk", ""),
                    "y_limit_days": p["ylbc"],
                    "zt_stat": f'{(p.get("zttj") or {}).get("days", "?")}天{(p.get("zttj") or {}).get("ct", "?")}板'})
    return out


def limit_up_sentiment(date: str) -> dict:
    """打板情绪速算：连板梯队 + 炸板率 + 涨跌停对比。date=YYYYMMDD。"""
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
            "ladder": dict(sorted(ladder.items())), "_zt_rows": zt}


def yesterday_limit_up_follow(date: str) -> dict:
    """昨涨停今日表现：晋级率（今日仍涨停比例）。date=YYYYMMDD（今日）。"""
    yzt = em_yzt_pool(date)
    if not yzt:
        return {"date": date, "count": 0, "advance_rate": 0, "up_count": 0, "_rows": []}
    advance = sum(1 for s in yzt if s["pct"] >= 9.8)
    up = sum(1 for s in yzt if s["pct"] > 0)
    rate = round(advance / len(yzt) * 100, 1) if yzt else 0
    return {"date": date, "count": len(yzt), "advance_rate": rate,
            "up_count": up, "_rows": yzt}


def classify_emotion_cycle(zt_count, zb_count, break_rate, max_height):
    """情绪周期四档定位（与复盘脚本同口径）：冰点/启动、发酵/主升、高潮/分歧、退潮/冰点。"""
    if zb_count > 30 or (break_rate > 30 and zt_count < 50):
        return "退潮、冰点"
    if zt_count > 80 and break_rate < 20:
        return "发酵、主升"
    if break_rate > 30 and max_height <= 3:
        return "高潮、分歧"
    return "冰点、启动"


# ── 全市场龙虎榜（东财 datacenter，与复盘脚本一致） ────────────────────
def daily_dragon_tiger(trade_date: str):
    """全市场龙虎榜，按净买入倒序。trade_date=YYYY-MM-DD。
    ⚠️ filter 必须用带横线的 YYYY-MM-DD：实测 8 位数字格式（YYYYMMDD）返回 0 行。"""
    params = {
        "reportName": "RPT_DAILYBILLBOARD_DETAILSNEW",
        "columns": "ALL",
        "filter": f"(TRADE_DATE>='{trade_date}')(TRADE_DATE<='{trade_date}')",
        "pageNumber": "1", "pageSize": "500",
        "sortColumns": "BILLBOARD_NET_AMT", "sortTypes": "-1",
        "source": "WEB", "client": "WEB",
    }
    try:
        resp = em_get("https://datacenter-web.eastmoney.com/api/data/v1/get",
                      params=params,
                      headers={"Referer": "https://data.eastmoney.com/"}, timeout=20)
        if resp is None:
            return {"date": trade_date, "total_records": 0, "stocks": []}
        data = (resp.json().get("result") or {}).get("data") or []
        if not data:
            return {"date": trade_date, "total_records": 0, "stocks": [],
                    "note": "无数据（非交易日或盘后未更新）"}
        stocks = []
        for row in data:
            stocks.append({
                "code": row.get("SECURITY_CODE", ""),
                "name": row.get("SECURITY_NAME_ABBR", ""),
                "close": row.get("CLOSE_PRICE") or 0,
                "change_pct": round(float(row.get("CHANGE_RATE") or 0), 2),
                "net_buy_wan": round((row.get("BILLBOARD_NET_AMT") or 0) / 10000, 1),
                "turnover_pct": round(float(row.get("TURNOVERRATE") or 0), 2),
                "reason": row.get("EXPLANATION", ""),
            })
        stocks.sort(key=lambda x: x["net_buy_wan"], reverse=True)
        return {"date": str(data[0].get("TRADE_DATE", ""))[:10],
                "total_records": len(stocks), "stocks": stocks}
    except Exception as e:
        print(f"[WARN] 获取全市场龙虎榜失败: {e}")
        return {"date": trade_date, "total_records": 0, "stocks": []}


# ── 腾讯行情：美股三大指数 + 中概金龙 + A股主要指数（一次批量请求） ─────
US_OVERNIGHT = [("usDJI", "道琼斯"), ("usIXIC", "纳斯达克"), ("usINX", "标普500"), ("usHXC", "纳指金龙")]
CN_INDICES = ["sh000001", "sz399001", "sh000300", "sh000016",
              "sz399006", "sh000688", "sh000905", "sh000852"]


def tencent_quotes(codes: list) -> dict:
    """腾讯财经批量实时行情（GBK + ~ 分隔）。返回 {code: {...}}。
    覆盖美股指数（usXXX）与 A 股指数（sh/sz 前缀）。"""
    url = f"https://qt.gtimg.cn/q={','.join(codes)}"
    try:
        resp = requests.get(url, headers={"User-Agent": UA}, timeout=10, verify=False)
        data = resp.content.decode("gbk")
    except Exception as e:
        print(f"[WARN] 腾讯行情请求失败: {e}")
        return {}
    result = {}
    for line in data.strip().split(";"):
        if not line.strip() or "=" not in line or '"' not in line:
            continue
        key = line.split("=")[0].split("_")[-1]
        vals = line.split('"')[1].split("~")
        if len(vals) < 33:
            continue
        result[key] = {
            "name": vals[1],
            "price": safe_float(vals[3]),
            "change_amt": safe_float(vals[31]),
            "change_pct": safe_float(vals[32]),
            "time": vals[30] if len(vals) > 30 else "",
            # 成交额(万)=vals[37]（指数与个股同位）；美股指数该字段为成交量，不做亿元换算展示
            "amount_wan": safe_float(vals[37]) if len(vals) > 37 else None,
        }
    return result


# ── 新浪 hf_ 外盘：A50 期指 / 伦敦金 / NYMEX 原油（一次请求） ───────────
SINA_OVERSEAS = [("hf_CHA50CFD", "A50期指"), ("hf_XAU", "伦敦金现"), ("hf_CL", "NYMEX原油")]


def sina_overseas() -> list:
    """新浪 hf_ 外盘连续合约报价。字段口径（skill §13.5）：
    0=最新价 4=最高 5=最低 6=时间 7=昨结 8=今开 12=日期 13=名称。
    涨跌 = 最新价 - 昨结。单个品种失败不影响其他品种。"""
    codes = [c for c, _ in SINA_OVERSEAS]
    url = f"https://hq.sinajs.cn/list={','.join(codes)}"
    try:
        resp = requests.get(url, headers={"User-Agent": UA,
                                          "Referer": "https://finance.sina.com.cn/"},
                            timeout=10, verify=False)
        text = resp.content.decode("gbk", "replace")
    except Exception as e:
        print(f"[WARN] 新浪外盘请求失败: {e}")
        return []
    rows = []
    parsed = dict(re.findall(r'var hq_str_([^=]+)="([^"]*)"', text))
    for code, label in SINA_OVERSEAS:
        body = parsed.get(code, "")
        f = body.split(",") if body else []
        if len(f) < 14 or not f[0]:
            rows.append({"label": label, "name": "", "last": None})
            continue
        last = safe_float(f[0], default=None)
        pre_settle = safe_float(f[7], default=None)
        chg = chg_pct = None
        if last is not None and pre_settle:
            chg = round(last - pre_settle, 2)
            chg_pct = round((last - pre_settle) / pre_settle * 100, 2)
        rows.append({
            "label": label, "name": f[13] if len(f) > 13 else "",
            "last": last, "chg": chg, "chg_pct": chg_pct,
            "high": safe_float(f[4], default=None), "low": safe_float(f[5], default=None),
            "time": f"{f[12]} {f[6]}" if len(f) > 12 else "",
        })
    return rows


# ── 腾讯指数日 K：量能温度（成交量口径，skill §1.2；该接口无成交额） ───
TENCENT_KLINE_HOSTS = ["https://web.ifzq.gtimg.cn", "https://ifzq.gtimg.cn"]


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
            out = []
            for item in arr:
                # [date, open, close, high, low, volume(手), ...]
                out.append((str(item[0]), safe_float(item[5])))
            if out:
                return out
        except Exception:
            continue
    print(f"[WARN] 腾讯指数日 K {code} 请求失败")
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


# ── 国内期货夜盘主力（新浪 nf_，skill §13.4；商品与中金所两种字段结构） ──
CN_FUTURES = [("CU0", "沪铜"), ("AU0", "沪金"), ("RB0", "螺纹钢"),
              ("SC0", "原油INE"), ("M0", "豆粕"), ("IF0", "沪深300期指")]


def futures_night() -> list:
    """国内期货主力连续最新报价（商品品种含夜盘，中金所无夜盘）。
    商品版字段（≥28）：0名称 1时间(HHMMSS) 2开 3高 4低 8最新 10昨结 17日期；
    中金所版（≥50）：0开 1高 2低 3最新 13昨收 14昨结 36日期 37时间 49名称。
    涨跌 = 最新 - 昨结。单品种失败跳过。"""
    codes = [c for c, _ in CN_FUTURES]
    url = f"https://hq.sinajs.cn/list={','.join('nf_' + c for c in codes)}"
    try:
        resp = requests.get(url, headers={"User-Agent": UA,
                                          "Referer": "https://finance.sina.com.cn/"},
                            timeout=10, verify=False)
        text = resp.content.decode("gbk", "replace")
    except Exception as e:
        print(f"[WARN] 新浪国内期货请求失败: {e}")
        return []
    parsed = dict(re.findall(r'var hq_str_([^=]+)="([^"]*)"', text))
    rows = []
    for code, label in CN_FUTURES:
        f = (parsed.get("nf_" + code) or "").split(",")
        row = {"label": label, "last": None}
        try:
            if len(f) >= 50 and f[49]:                      # 中金所：名称在尾部
                last = safe_float(f[3], default=None)
                pre = safe_float(f[14], default=None)
                row.update({"name": f[49], "last": last, "chg": round(last - pre, 2) if last and pre else None,
                            "chg_pct": round((last - pre) / pre * 100, 2) if last and pre else None,
                            "time": f"{f[36]} {f[37]}"})
            elif len(f) >= 18 and f[0]:                     # 商品：名称在首部
                last = safe_float(f[8], default=None)
                pre = safe_float(f[10], default=None)
                clock = f[1].zfill(6)
                row.update({"name": f[0], "last": last, "chg": round(last - pre, 2) if last and pre else None,
                            "chg_pct": round((last - pre) / pre * 100, 2) if last and pre else None,
                            "time": f"{f[17]} {clock[:2]}:{clock[2:4]}"})
        except (ValueError, IndexError):
            pass
        rows.append(row)
    return rows


# ── 财联社快讯（v1 API + 本地签名，零 key，skill §5.2） ────────────────
def cls_telegraph(page_size: int = 50) -> list:
    """财联社电报。返回 [{title, content, time}]，time='YYYY-MM-DD HH:MM:SS'。
    ⚠️ 实测 rn>50 时接口返回空 roll_data（errno 非 0），超限自动降级到 50。"""
    def _fetch(rn: int) -> list:
        params = {"appName": "CailianpressWeb", "os": "web", "sv": "7.7.5",
                  "last_time": "", "refresh_type": "1", "rn": str(rn)}
        # 签名：md5(sha1(按 key 字典序拼接的 query 串))，纯本地算、无需 key
        qs = "&".join(f"{k}={params[k]}" for k in sorted(params))
        sign = hashlib.md5(hashlib.sha1(qs.encode()).hexdigest().encode()).hexdigest()
        url = f"https://www.cls.cn/v1/roll/get_roll_list?{qs}&sign={sign}"
        r = requests.get(url, headers={"User-Agent": UA, "Referer": "https://www.cls.cn/"},
                         timeout=10, verify=False)
        d = r.json()
        rows = []
        for item in (d.get("data") or {}).get("roll_data") or []:
            ts = item.get("ctime")
            t = datetime.fromtimestamp(ts).strftime("%Y-%m-%d %H:%M:%S") if ts else ""
            rows.append({
                "title": item.get("title", "") or item.get("brief", "") or "",
                "content": item.get("content", "") or item.get("brief", "") or "",
                "time": t,
            })
        return rows

    try:
        rows = _fetch(min(page_size, 50))
        if not rows and page_size > 30:
            rows = _fetch(30)
        return rows
    except Exception as e:
        print(f"[WARN] 财联社快讯请求失败: {e}")
        return []


# ── 华尔街见闻：7×24 头条 + 全球宏观日历（skill §5.4 / §11.6） ─────────
WSCN_LIVES_URL = "https://api-one-wscn.awtmt.com/apiv1/content/lives"
WSCN_MACRO_URL = "https://api-one-wscn.awtmt.com/apiv1/finance/macrodatas"
CN_TZ = timedelta(hours=8)


def wscn_lives(channel="global-channel", limit=100) -> list:
    """华尔街见闻 7×24 快讯。importance/score 实测只有 1 / 2，2 为头条级。"""
    try:
        r = requests.get(WSCN_LIVES_URL, params={"channel": channel, "limit": limit},
                         headers={"User-Agent": UA}, timeout=15, verify=False)
        d = r.json()
        items = (d.get("data") or {}).get("items") or []
    except Exception as e:
        print(f"[WARN] 华尔街见闻快讯请求失败: {e}")
        return []
    rows = []
    for item in items:
        stamp = item.get("display_time")
        if not isinstance(stamp, (int, float)):
            continue
        rows.append({
            "time": datetime.fromtimestamp(stamp, timezone_cn()).strftime("%m-%d %H:%M"),
            "title": item.get("title") or "",
            "content": (item.get("content_text") or "").strip(),
            "importance": item.get("score"),
        })
    return rows


def timezone_cn():
    """北京时间 timezone 对象（延迟构造，避免顶层 import 链过重）。"""
    from datetime import timezone
    return timezone(CN_TZ)


def wscn_macro_today(date_str: str, min_importance: int = 3) -> list:
    """全球宏观日历（华尔街见闻）指定日条目（importance>=min_importance）。
    importance 1–4，数字越大越重要；kind: data=经济数据 / event=事件。"""
    day = datetime.strptime(date_str, "%Y-%m-%d")
    begin = int(datetime(day.year, day.month, day.day, tzinfo=timezone_cn()).timestamp())
    finish = int(datetime(day.year, day.month, day.day, 23, 59, 59, tzinfo=timezone_cn()).timestamp())
    try:
        r = requests.get(WSCN_MACRO_URL, params={"start": begin, "end": finish},
                         headers={"User-Agent": UA}, timeout=15, verify=False)
        d = r.json()
        items = (d.get("data") or {}).get("items") or []
    except Exception as e:
        print(f"[WARN] 宏观日历请求失败: {e}")
        return []
    rows = []
    for item in items:
        level = item.get("importance")
        if not isinstance(level, int) or level < min_importance:
            continue
        stamp = item.get("public_date")
        if not isinstance(stamp, (int, float)):
            continue
        when = datetime.fromtimestamp(stamp, timezone_cn())
        rows.append({
            "time": when.strftime("%H:%M"),
            "country": item.get("country") or "",
            "title": item.get("title") or "",
            "kind": {"FD": "数据", "FE": "事件"}.get(item.get("calendar_type"), ""),
            "importance": level,
            "forecast": item.get("forecast") or "",
            "previous": item.get("previous") or "",
        })
    rows.sort(key=lambda x: x["time"])
    return rows


# ── 央视《新闻联播》标题（skill §5.5，只要标题不要正文，1 次请求） ──────
def cctv_news_titles(date_str: str) -> list:
    """指定日期《新闻联播》条目标题（央视网官方页面）。前一晚未发布时自动再往前找一天。"""
    for offset in (1, 2):
        d = datetime.strptime(date_str, "%Y-%m-%d") - timedelta(days=offset)
        ymd = d.strftime("%Y%m%d")
        url = f"https://tv.cctv.com/lm/xwlb/day/{ymd}.shtml"
        try:
            r = requests.get(url, headers={"User-Agent": UA}, timeout=15, verify=False)
            if r.status_code == 404:
                continue
            text = r.content.decode("utf-8", "replace")
            titles = []
            for chunk in text.split("<li")[1:]:
                link = re.search(r'href="([^"]*/VIDE[^"]+)"', chunk)
                if not link:
                    continue
                t = (re.search(r'title="([^"]+)"', chunk)
                     or re.search(r'class="title">(.*?)</div>', chunk, re.S)
                     or re.search(r"<a[^>]*>(.*?)</a>", chunk, re.S))
                title = html_lib.unescape(re.sub(r"<[^>]+>", "", t.group(1))).strip() if t else ""
                if not title or re.match(r"《新闻联播》\s*\d{8}|新闻联播完整版", title):
                    continue
                titles.append(re.sub(r"^\[视频\]", "", title).strip())
            if titles:
                return [{"date": d.strftime("%Y-%m-%d"), "titles": titles}]
        except Exception:
            continue
    return []


# ── 事件驱动：今日解禁 / 近 7 日业绩预告 / 今日新股（东财 datacenter） ──
def today_lift_stocks(date_str: str, top_n: int = 10) -> list:
    """全市场当日限售解禁（RPT_LIFT_STAGE 按 FREE_DATE 过滤），按解禁市值倒序。
    解禁股数万股；解禁市值东财原始口径（万元→亿元换算展示）。
    ⚠️ 实测 FREE_RATIO 并非 skill 注释所说的「占总股本比」——中远通 301516 解禁 2.8 亿股时
    该字段=3.0，实为「解禁股数/解禁前流通股本」倍数，不同解禁类型口径不一致，故不展示该列。"""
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


def recent_earnings_forecast(date_str: str, days: int = 7, top_n: int = 10) -> list:
    """近 N 日业绩预告（RPT_PUBLIC_OP_NEWPREDICT 按公告日过滤，沪深京全市场）。
    一次预告按指标拆多行（净利润/扣非/营收…），展示时按 (公告日, 代码) 去重、内容取首行。"""
    start = (datetime.strptime(date_str, "%Y-%m-%d") - timedelta(days=days)).strftime("%Y-%m-%d")
    rows = em_datacenter("RPT_PUBLIC_OP_NEWPREDICT",
                         filter_str=f"(NOTICE_DATE>='{start}')",
                         page_size=100,
                         sort_columns="NOTICE_DATE", sort_types="-1")
    out, seen = [], set()
    for r in rows:
        key = (str(r.get("NOTICE_DATE", ""))[:10], r.get("SECURITY_CODE", ""))
        if key in seen:
            continue
        seen.add(key)
        content = (r.get("PREDICT_CONTENT") or "").strip()
        out.append({
            "notice_date": key[0],
            "code": key[1],
            "name": r.get("SECURITY_NAME_ABBR", ""),
            "forecast_type": r.get("PREDICT_TYPE", ""),
            "content": content[:40],
        })
        if len(out) >= top_n:
            break
    return out


def ipo_today(date_str: str) -> list:
    """今日新股申购（RPTA_APP_IPOAPPLY 按 APPLY_DATE 过滤）。"""
    rows = em_datacenter("RPTA_APP_IPOAPPLY",
                         filter_str=f"(APPLY_DATE>='{date_str}')(APPLY_DATE<='{date_str}')",
                         page_size=20,
                         sort_columns="APPLY_DATE", sort_types="-1")
    out = []
    for r in rows:
        price = r.get("ISSUE_PRICE")
        pe = r.get("AFTER_ISSUE_PE")
        out.append({
            "apply_code": r.get("APPLY_CODE", ""),
            "name": r.get("SECURITY_NAME", ""),
            "board": r.get("MARKET") or r.get("MARKET_TYPE_NEW") or "",
            "issue_price": safe_float(price) if price not in (None, 0, "", "0") else None,
            "issue_pe": safe_float(pe) if pe not in (None, 0, "", "0") else None,
            "top_mktcap_wan": safe_float(r.get("TOP_APPLY_MARKETCAP")),
        })
    return out


# ── 板块主线快照（东财 push2 clist，skill §3.7 / §3.8，复用复盘脚本口径） ──
# ⚠️ 实测 push2 与 push2ex/datacenter 风控面独立：push2 可能单独失联（RemoteDisconnected），
#    失败自动降级到官方延迟镜像 push2delay，仍失败则报告显示不可用。
CLIST_URLS = ["https://push2.eastmoney.com/api/qt/clist/get",
              "https://push2delay.eastmoney.com/api/qt/clist/get"]


def _em_clist(params: str) -> list:
    """push2 clist 请求：主域名失败自动换延迟镜像。"""
    for url in CLIST_URLS:
        try:
            resp = em_get(url, params=params,
                          headers={"Referer": "https://quote.eastmoney.com/"}, timeout=20)
            if resp is None:
                continue
            items = (resp.json().get("data") or {}).get("diff") or []
            if items:
                return items
        except Exception:
            continue
    return []


def board_change_top(board_type: str, top_n: int = 5) -> dict:
    """行业/概念板块涨跌快照（最新收盘口径，盘前运行即昨日收盘）。
    board_type: 'industry' 行业 fs=m:90+t:2 / 'concept' 概念 fs=m:90+t:3。
    已知坑：列表 f37 成交额字段不可用，不取该列。"""
    fs_map = {"industry": "m:90+t:2", "concept": "m:90+t:3"}
    params = {
        "pn": "1", "pz": "300", "po": "1", "np": "1",
        "fltt": "2", "invt": "2", "fid": "f3",
        "fs": fs_map[board_type], "fields": "f12,f14,f3",
    }
    try:
        items = _em_clist(params)
        items.sort(key=lambda x: safe_float(x.get("f3")), reverse=True)
        pick = lambda rows: [{"name": r.get("f14", ""), "change_pct": safe_float(r.get("f3"))} for r in rows]
        return {"top": pick(items[:top_n]),
                "bottom": pick(items[-1:]) if items else []}
    except Exception as e:
        print(f"[WARN] 获取{board_type}板块涨跌失败: {e}")
        return {"top": [], "bottom": []}


def board_fund_flow(board_type: str, top_n: int = 5, bottom_n: int = 3) -> dict:
    """板块主力资金流快照（东财 push2 clist，fid=f62 主力净额排序）。单位：元。"""
    fs_map = {"industry": "m:90+t:2", "concept": "m:90+t:3"}
    params = {
        "pn": "1", "pz": "300", "po": "1", "np": "1",
        "fltt": "2", "invt": "2", "fid": "f62",
        "fs": fs_map[board_type], "fields": "f12,f14,f3,f62",
    }
    try:
        items = _em_clist(params)
        rows = [{"name": r.get("f14", ""), "change_pct": safe_float(r.get("f3")),
                 "main_net": safe_float(r.get("f62"))} for r in items]
        rows.sort(key=lambda x: x["main_net"], reverse=True)
        return {"in": rows[:top_n], "out": sorted(rows[-bottom_n:], key=lambda x: x["main_net"])}
    except Exception as e:
        print(f"[WARN] 获取{board_type}板块资金流失败: {e}")
        return {"in": [], "out": []}


# ── 涨停题材归因（同花顺涨停揭秘，skill §8.2） ─────────────────────────
def ths_limit_up_reasons(date_ymd: str, top_n: int = 8) -> dict:
    """昨日涨停题材分布（同花顺涨停揭秘）。reason_type 为 + 号组合题材，拆开做词频统计。
    另返回板型统计（一字板/T字板/换手板）。date=YYYYMMDD。"""
    params = {"page": 1, "limit": 200,
              "field": "199112,10,9001,330323,330324,330325,9002,330329,133971,133970,1968584,3475914,9003,9004",
              "filter": "HS,GEM2STAR", "order_field": "330324", "order_type": "0", "date": date_ymd}
    try:
        r = requests.get("https://data.10jqka.com.cn/dataapi/limit_up/limit_up_pool",
                         params=params, headers={"User-Agent": UA}, timeout=10, verify=False)
        info = (r.json().get("data") or {}).get("info", []) or []
    except Exception as e:
        print(f"[WARN] 同花顺涨停揭秘请求失败: {e}")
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


# ══════════════════════════════════════════════════════════════════════
class MorningReviewer:
    """早盘报告：数据获取 + 报告生成。"""

    def __init__(self):
        self.headers = {"User-Agent": UA}

    # ── 格式化工具 ──────────────────────────────────────────────────────
    @staticmethod
    def _fmt(val, unit="", percent=False):
        if val is None:
            return "—"
        if percent:
            return f"{val:+.2f}%"
        return f"{val:,.2f}{unit}"

    def generate_report(self, date=None):
        """生成早盘报告。date=报告日期（交易日当天，默认今天）。"""
        if date is None:
            date = datetime.now().strftime("%Y-%m-%d")
        prev = prev_trade_date(date)
        prev_ymd = prev.replace("-", "")
        now = datetime.now()

        print(f"正在生成 {date} A股早盘报告（昨交易日={prev}）...\n")

        # ① 隔夜外盘：腾讯美股/金龙 + 新浪 A50/金/油（并行性最好的先发）
        us_quotes = tencent_quotes([c for c, _ in US_OVERNIGHT])
        overseas = sina_overseas()

        # ② A 股主要指数昨收（腾讯一次批量）+ 量能温度（腾讯日 K 成交量）
        cn_quotes = tencent_quotes(CN_INDICES)
        temp = turnover_temp()

        # ③ 昨日打板情绪（东财四池，em_get 串行限流）+ 同花顺涨停题材归因
        sentiment = limit_up_sentiment(prev_ymd)
        follow = yesterday_limit_up_follow(prev_ymd)
        themes = ths_limit_up_reasons(prev_ymd)

        # ④ 昨日板块主线（东财 push2 涨跌快照 + 主力资金流）+ 昨日龙虎榜
        industry_chg = board_change_top("industry")
        concept_chg = board_change_top("concept")
        industry_fund = board_fund_flow("industry")
        concept_fund = board_fund_flow("concept")
        dragon = daily_dragon_tiger(trade_date=prev)

        # ⑤ 今日事件：新股 / 解禁 / 业绩预告 / 宏观日历（东财 datacenter 3 次）
        ipos = ipo_today(date)
        lifts = today_lift_stocks(date)
        forecasts = recent_earnings_forecast(date)
        macro = wscn_macro_today(date, min_importance=3)

        # ⑥ 隔夜要闻：财联社（前一交易日 17:00 → 现在）+ 见闻头条
        news_from = f"{prev} 17:00:00"
        cls_rows = [n for n in cls_telegraph(page_size=100) if n["time"] >= news_from]
        cls_rows.sort(key=lambda x: x["time"], reverse=True)
        wscn_rows = wscn_lives("global-channel", limit=100)
        headlines = [n for n in wscn_rows if n["importance"] == 2][:5]
        if not headlines:
            headlines = wscn_rows[:5]

        # ⑦ 新闻联播标题（前一晚）
        xwlb = cctv_news_titles(date)

        # ── 报告组装 ──────────────────────────────────────────────────────
        fmt = self._fmt

        # 盘前三句话：外盘定性综合 A50 与纳指（A50 平稳但美股大跌时不能说「平稳」）
        a50 = next((o for o in overseas if o["label"] == "A50期指"), None)
        nasdaq = us_quotes.get("usIXIC")
        a50_pct = a50.get("chg_pct") if a50 else None
        ndx_pct = nasdaq.get("change_pct") if nasdaq else None
        if a50_pct is None and ndx_pct is None:
            overnight_txt = "隔夜外盘数据暂缺"
        elif (ndx_pct is not None and ndx_pct <= -1) or (a50_pct is not None and a50_pct <= -0.5):
            overnight_txt = f"隔夜外盘明显承压（纳指 {ndx_pct:+.2f}%，A50 {a50_pct:+.2f}%），注意低开风险"
        elif a50_pct is not None and a50_pct >= 0.5:
            overnight_txt = f"隔夜外盘偏暖，A50 领涨（{a50_pct:+.2f}%）"
        else:
            overnight_txt = f"隔夜外盘平稳（纳指 {ndx_pct:+.2f}%，A50 {a50_pct:+.2f}%）"
        if sentiment["zt_count"] or sentiment["zb_count"]:
            cycle = classify_emotion_cycle(sentiment["zt_count"], sentiment["zb_count"],
                                           sentiment["break_rate"], sentiment["max_height"])
            emotion_txt = (f"昨日涨停{sentiment['zt_count']}家/炸板率{sentiment['break_rate']}%，"
                           f"情绪周期「{cycle}」")
        else:
            emotion_txt = "昨日情绪数据暂缺"
        events = []
        if ipos:
            events.append(f"今日 {len(ipos)} 只新股申购")
        if lifts:
            events.append(f"{len(lifts)} 家解禁")
        if macro:
            events.append(f"重要宏观数据/事件 {len(macro)} 项")
        events_txt = "；".join(events) if events else "今日无重大事件提醒"

        report = f"""# 🌅 A股今日早盘 — {date}

> 盘前速览（昨交易日 {prev}）。隔夜外盘为请求时刻最新报价；A股指数为最新收盘快照，开盘后运行则显示实时值。

---

### 📌 盘前三句话

- **外盘**：{overnight_txt}。
- **昨日情绪**：{emotion_txt}。
- **今日事件**：{events_txt}。

---

## 一、隔夜外盘

### 美股（上一交易日收盘）

| 指数 | 收盘 | 涨跌额 | 涨跌幅 | 行情时间 |
|------|------|--------|--------|----------|
"""
        for code, _ in US_OVERNIGHT:
            q = us_quotes.get(code)
            if q:
                report += (f"| {q['name']} | {q['price']:,.2f} | {q['change_amt']:+,.2f} "
                           f"| **{q['change_pct']:+.2f}%** | {q['time']} |\n")
            else:
                report += f"| — | — | — | — | — |\n"

        report += "\n### 期指与大宗（凌晨最新）\n\n"
        report += "| 品种 | 最新 | 涨跌 | 涨跌幅 | 报价时间 |\n|------|------|------|--------|----------|\n"
        has_overseas = False
        for o in overseas:
            if o.get("last") is not None:
                has_overseas = True
                report += (f"| {o['label']} | {o['last']:,.2f} | {o['chg']:+,.2f} "
                           f"| **{o['chg_pct']:+.2f}%** | {o['time']} |\n")
            else:
                report += f"| {o['label']} | — | — | — | — |\n"
        if not has_overseas:
            report += "\n*外盘期指/大宗数据获取失败。*\n"

        report += "\n### 国内期货（商品含夜盘，最新报价）\n\n"
        report += "| 品种 | 最新 | 涨跌幅 | 报价时间 |\n|------|------|--------|----------|\n"
        cn_fut = futures_night()
        if cn_fut and any(r["last"] is not None for r in cn_fut):
            for r in cn_fut:
                if r["last"] is not None:
                    report += f"| {r['label']} | {r['last']:,.2f} | **{r['chg_pct']:+.2f}%** | {r['time']} |\n"
                else:
                    report += f"| {r['label']} | — | — | — |\n"
            report += "\n*商品品种报价时间为夜盘收盘时刻（铜/螺纹至 23:00、黄金/原油至次日 02:30）；股指期货无夜盘，时间为昨日收盘。*\n"
        else:
            report += "*国内期货行情获取失败。*\n"

        report += "\n---\n\n## 二、昨日 A 股回顾\n\n"

        # 指数昨收
        report += "### 主要指数（最新收盘）\n\n"
        report += "| 指数 | 收盘 | 涨跌幅 | 涨跌额 | 成交额(亿) |\n|------|------|--------|--------|------------|\n"
        idx_turnover = 0.0
        cn_any = False
        for code in CN_INDICES:
            q = cn_quotes.get(code)
            if not q:
                report += f"| — | — | — | — | — |\n"
                continue
            cn_any = True
            # 腾讯指数字段：成交额(万)=vals[37]，换算亿元；上证(sh000001)+深证(sz399001)为「两市成交额」口径
            amount_yi = q["amount_wan"] / 10000 if q.get("amount_wan") else None
            if code in ("sh000001", "sz399001") and amount_yi:
                idx_turnover += amount_yi
            report += (f"| {q['name']} | {q['price']:,.2f} | **{q['change_pct']:+.2f}%** "
                       f"| {q['change_amt']:+,.2f} | {amount_yi:,.0f} |\n" if amount_yi else
                       f"| {q['name']} | {q['price']:,.2f} | **{q['change_pct']:+.2f}%** "
                       f"| {q['change_amt']:+,.2f} | — |\n")
        if not cn_any:
            report += "\n*指数数据获取失败，请在无代理环境下运行。*\n"
        elif idx_turnover > 0:
            report += f"\n**两市成交额（上证+深证，最新收盘）**: {idx_turnover:,.0f} 亿元"
            if temp.get("ratio") is not None:
                r = temp["ratio"]
                label = "放量" if r >= 1.3 else "缩量" if r <= 0.8 else "平量"
                report += f" | **量能温度 {r}x（5日均量口径，{label}）**\n"
            else:
                report += "\n"

        # 板块主线（涨跌快照 + 主力资金流）
        report += "\n### 板块主线（最新收盘）\n\n"
        for label, snap in (("行业涨跌 TOP5", industry_chg), ("概念涨跌 TOP5", concept_chg)):
            report += f"**{label}**\n\n| 名称 | 涨跌幅 |\n|------|--------|\n"
            if snap["top"]:
                for it in snap["top"]:
                    report += f"| {it['name']} | **{it['change_pct']:+.2f}%** |\n"
                if snap["bottom"]:
                    b = snap["bottom"][0]
                    report += f"| {b['name']}（领跌） | {b['change_pct']:+.2f}% |\n"
            else:
                report += "*push2 板块接口不可用（可能被风控断连），重试或更换网络环境后可恢复。*\n"
            report += "\n"

        def _yi(val):
            return f"{val / 1e8:+.2f}亿" if val else "—"

        report += "**主力资金净流入 TOP5**\n\n| 类别 | 名称 | 涨跌幅 | 主力净额 |\n|------|------|--------|----------|\n"
        fund_any = False
        for cat, fund in (("行业", industry_fund), ("概念", concept_fund)):
            for it in fund.get("in", []):
                fund_any = True
                report += (f"| {cat} | {it['name']} | {it['change_pct']:+.2f}% "
                           f"| **{_yi(it['main_net'])}** |\n")
        if not fund_any:
            report += "*push2 板块接口不可用（可能被风控断连），重试或更换网络环境后可恢复。*\n"
        out_texts = []
        for cat, fund in (("行业", industry_fund), ("概念", concept_fund)):
            outs = fund.get("out", [])
            if outs:
                out_texts.append(f"{cat}净流出居前：" + "、".join(f"{it['name']}({_yi(it['main_net'])})" for it in outs))
        if out_texts:
            report += "\n" + "；".join(out_texts) + "\n"

        # 打板情绪
        report += "\n### 打板情绪（昨日）\n\n"
        if sentiment["zt_count"] or sentiment["zb_count"] or sentiment["dt_count"]:
            report += f"- **涨停 {sentiment['zt_count']} 家 / 炸板 {sentiment['zb_count']} 家 / 跌停 {sentiment['dt_count']} 家**\n"
            report += f"- **炸板率 {sentiment['break_rate']}% ，最高连板 {sentiment['max_height']} 板**\n"
            ladder_txt = " / ".join(f"{k}板×{v}" for k, v in sentiment["ladder"].items()) if sentiment["ladder"] else "—"
            report += f"- **连板梯队** {ladder_txt}\n"
            if follow["count"] > 0:
                report += (f"- **昨涨停今晋级率 {follow['advance_rate']}%**"
                           f"（昨日涨停 {follow['count']} 家，今日仍涨停 {follow['up_count']} 家）\n")
            # 涨停题材归因（同花顺涨停揭秘）
            if themes["themes"]:
                theme_txt = " / ".join(f"{t}×{n}" for t, n in themes["themes"])
                report += f"- **涨停题材归因**（同花顺口径 {themes['count']} 只）：{theme_txt}\n"
            if themes["board_types"]:
                bt_txt = " / ".join(f"{k}×{v}" for k, v in sorted(themes["board_types"].items(), key=lambda x: -x[1]))
                report += f"- **板型分布**：{bt_txt}\n"
            # 连板股 TOP5
            zt_rows = sorted(sentiment["_zt_rows"], key=lambda s: (-(s.get("limit_days") or 0), s.get("first_seal") or ""))
            if zt_rows:
                report += "\n| 连板股 TOP5 | 代码 | 涨跌幅 | 连板 | 首封时间 | 封单(亿) |\n|------|------|--------|------|----------|----------|\n"
                for s in zt_rows[:5]:
                    report += (f"| {s['name']} | {s['code']} | {s['pct']:+.2f}% | {s['limit_days']}板 "
                               f"| {s['first_seal']} | {s['seal_fund'] / 1e8:.2f} |\n")
        else:
            report += "*昨日打板情绪数据不可用（非交易日或接口异常）。*\n"

        # 龙虎榜
        report += "\n### 龙虎榜净买入 TOP10（昨日）\n\n"
        dt_stocks = dragon.get("stocks", [])
        if dt_stocks:
            report += "| 代码 | 名称 | 涨跌幅 | 净买入(万) | 换手率 | 上榜原因 |\n|------|------|--------|------------|--------|----------|\n"
            for s in dt_stocks[:10]:
                report += (f"| {s['code']} | {s['name']} | {s['change_pct']:+.2f}% "
                           f"| {s['net_buy_wan']:,.1f} | {s['turnover_pct']:.2f}% | {s['reason']} |\n")
        else:
            report += "*昨日无龙虎榜数据（非交易日或盘后未更新）。*\n"

        # 今日事件
        report += "\n---\n\n## 三、今日事件提醒\n\n"

        report += "### 新股申购\n\n"
        if ipos:
            report += "| 申购代码 | 名称 | 板块 | 发行价 | 发行PE | 顶格需配市值(万) |\n|------|------|------|--------|--------|------------------|\n"
            for s in ipos:
                report += (f"| {s['apply_code']} | {s['name']} | {s['board']} | {fmt(s['issue_price'])} "
                           f"| {fmt(s['issue_pe'])} | {s['top_mktcap_wan']:,.0f} |\n")
        else:
            report += "*今日无新股申购。*\n"

        report += "\n### 限售解禁\n\n"
        if lifts:
            report += "| 代码 | 名称 | 解禁类型 | 解禁股数(万股) | 解禁市值(亿) |\n|------|------|----------|----------------|--------------|\n"
            for s in lifts:
                report += (f"| {s['code']} | {s['name']} | {s['type'] or '—'} | {s['shares_wan']:,.2f} "
                           f"| {s['mktcap_yi']:.2f} |\n")
        else:
            report += "*今日无限售解禁。*\n"

        report += f"\n### 近 7 日业绩预告\n\n"
        if forecasts:
            report += "| 公告日 | 代码 | 名称 | 类型 | 内容摘要 |\n|------|------|------|------|----------|\n"
            for s in forecasts:
                report += (f"| {s['notice_date']} | {s['code']} | {s['name']} | {s['forecast_type'] or '—'} "
                           f"| {s['content'] or '—'} |\n")
        else:
            report += f"*近 7 日无业绩预告（预告集中在财报季：1/4/7/10 月）。*\n"

        report += "\n### 今日重要宏观数据/事件（importance≥3）\n\n"
        if macro:
            report += "| 时间 | 国家 | 类别 | 事项 | 预期 | 前值 |\n|------|------|------|------|------|------|\n"
            for s in macro:
                report += (f"| {s['time']} | {s['country']} | {s['kind']} | {s['title']} "
                           f"| {s['forecast'] or '—'} | {s['previous'] or '—'} |\n")
        else:
            report += "*今日无 importance≥3 的宏观日历条目。*\n"

        # 隔夜要闻
        report += "\n---\n\n## 四、隔夜要闻\n\n"

        report += "### 财联社快讯（前一交易日 17:00 至今）\n\n"
        if cls_rows:
            for n in cls_rows[:10]:
                title = (n["title"] or n["content"]).strip().replace("\n", " ")
                if len(title) > 80:
                    title = title[:80] + "…"
                report += f"- `{n['time'][5:16]}` {title}\n"
        else:
            report += "*时间窗内无财联社快讯。*\n"

        report += "\n### 华尔街见闻全球头条\n\n"
        if headlines:
            for n in headlines:
                title = (n["title"] or n["content"]).strip().replace("\n", " ")
                if len(title) > 80:
                    title = title[:80] + "…"
                report += f"- `{n['time']}` {title}\n"
        else:
            report += "*华尔街见闻头条获取失败。*\n"

        report += "\n### 新闻联播（政策信号）\n\n"
        if xwlb:
            d = xwlb[0]["date"]
            report += f"<details><summary>{d} 条目（点击展开）</summary>\n\n"
            for t in xwlb[0]["titles"]:
                report += f"- {t}\n"
            report += "\n</details>\n"
        else:
            report += "*新闻联播标题获取失败（前一晚可能尚未发布）。*\n"

        # 今日关注
        report += """

---

## 五、今日关注

| 情景 | 触发条件 | 应对动作 |
|------|----------|----------|
| **乐观** | A50 与金龙双双走高 + 昨日晋级率 ≥ 50% | 顺势跟进，主攻昨日强势题材的龙头 |
| **中性** | 外盘平稳 + 情绪延续昨日格局 | 持仓不动，只做有逻辑的方向，不开新仓 |
| **悲观** | A50 大幅下挫 + 昨日炸板率 > 30% | 降仓防守，回避高位连板，等情绪企稳 |

- **开盘 30 分钟**：观察竞价金额与高开/低开幅度是否与隔夜外盘匹配
- **昨日主线**：昨日涨停梯队题材是否有持续性（看连板股竞价承接）
- **今日事件**：对照「今日事件提醒」避开解禁抛压股，留意宏观数据发布时点
- **风险防控**：若昨日跌停家数 > 30，第一动作是降低仓位

---

**报告生成时间**: {now}
**数据来源**: 腾讯财经（美股三大指数、纳指金龙、A 股指数、指数日 K 量能）、新浪（A50 期指、伦敦金现、NYMEX 原油、国内期货夜盘主力）、东方财富（昨日涨停四池、行业/概念板块涨跌与主力资金流、龙虎榜、今日解禁、业绩预告、新股日历，经 `em_get` 串行限流）、同花顺（涨停题材归因）、财联社（隔夜快讯，本地签名）、华尔街见闻（全球头条、宏观日历）、央视网（新闻联播标题）
""".replace("{now}", now.strftime("%Y-%m-%d %H:%M"))

        return report


def main():
    parser = argparse.ArgumentParser(description="A股每日早盘报告生成工具（盘前速览）")
    parser.add_argument("--date", help="报告日期 (YYYY-MM-DD，交易日当天)，默认为今天")
    parser.add_argument("--output", help="输出文件路径，默认为 02-每日早盘/YYYY/YYYY-MM/YYYY-MM-DD-早盘.md")

    args = parser.parse_args()

    date = args.date or datetime.now().strftime("%Y-%m-%d")
    output = args.output or f"02-每日早盘/{date[:4]}/{date[:7]}/{date}-早盘.md"

    reviewer = MorningReviewer()
    report = reviewer.generate_report(date)

    os.makedirs(os.path.dirname(output) or ".", exist_ok=True)
    with open(output, "w", encoding="utf-8") as f:
        f.write(report)

    print(f"\n✅ 早盘报告已生成：{output}")
    print("\n" + "=" * 60)
    print("报告预览：")
    print("=" * 60)
    print(report[:800] + "...\n")


if __name__ == "__main__":
    main()
