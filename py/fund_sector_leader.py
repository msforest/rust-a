#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
A股「资金→板块→龙头」一键选股脚本 —— fund-sector-leader 三步漏斗的可运行实现
配套方法论文档: .claude/skills/fund-sector-leader/SKILL.md

三步漏斗:
    Layer 1 资金共识  板块主力净流入(今日 ≥10亿 + 5日榜印证) + 板块领涨股两融连增
                      + 北向整体流向加分 → 候选板块 ≤ keep-boards(默认5)
    Layer 2 板块打分  容量/梯队/相对强度 三可量化维各 0–2 分(逻辑硬度留人工)
                      → 合计 ≥4 保留 ≤ max-picks(默认3) 条主线
    Layer 3 龙头锁定  硬性过滤:5日涨幅 20–70% / 换手 5–15% / 近5日主力净流入天数 ≥3
                      / 剔除 ST·近5日减持·90天内大额解禁(>流通市值5%)
                      → 每板块按 5日涨幅升序取首只,全市场 ≤3 只;
                        另列「情绪龙头」(板块最高连板,通常涨幅越界,仅供参考)

使用方法:
    python3 07-工具与数据源/scripts/fund_sector_leader.py
    python3 07-工具与数据源/scripts/fund_sector_leader.py --date 2026-12-04
    python3 07-工具与数据源/scripts/fund_sector_leader.py --output "04-资金板块龙头/2026/2026-12/2026-12-04-筛选.md"

⚠️ 口径注记(与 SKILL.md 的差异,读报告前必读):
- 候选池 = 强势股口径(当日涨停/炸板/昨涨停 + 同花顺涨停题材 + 板块领涨股),
  非全板块成员逐一筛选(东财板块成分接口在本环境失联,见 CLAUDE.md 已知坑);
  低位中军可能遗漏,由板块领涨股补位。
- 「逻辑硬度」需要新闻语义判断,脚本不自动打分:报告附财联社快讯做催化参考,人工确认。
- 「亏损」筛查需通达信财务客户端(仓库依赖仅 requests),未实现,报告中标注「未验证」。
- 板块资金流多日验证:东财 clist 可用时一次拿今日/5日/10日(f62/f164/f174);失联时降级
  同花顺资金流主页(仅今日),多日共识改用候选股个股级资金流(push2his 可用)做代理证据。
- 板块/个股资金流与行情为**最新快照**,不随 --date 回溯;--date 仅用于涨停四池/减持/解禁。

输出: 04-资金板块龙头/<YYYY>/<YYYY-MM>/<date>-筛选.md(默认)，与复盘/早盘报告同一套知识库目录规范。
"""

import requests
import urllib3
import argparse
import re
import hashlib
import time
import random
import os
from datetime import datetime, timedelta

urllib3.disable_warnings(urllib3.exceptions.InsecureRequestWarning)

UA = ("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 "
      "(KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
TENCENT_KLINE_HOSTS = ["https://web.ifzq.gtimg.cn", "https://ifzq.gtimg.cn"]

# ── 漏斗默认参数(与 SKILL.md 一致;deepseek 阈值为默认) ─────────────────
MIN_NET_YI = 10.0        # Layer1: 板块当日主力净流入门槛(亿元)
KEEP_BOARDS = 5          # Layer1: 候选板块上限
MAX_PICKS = 3            # 最终输出龙头数上限
SCORE_GATE = 4           # Layer2: 三可量化维合计分门槛(满分6)
GAIN5_LO, GAIN5_HI = 20.0, 70.0   # Layer3: 5日涨幅区间(%)
TURNOVER_LO, TURNOVER_HI = 5.0, 15.0  # Layer3: 换手率区间(%)
POS_DAYS_MIN = 3         # Layer3: 近5日主力净流入天数下限
UNLOCK_RATIO_MAX = 5.0   # Layer3: 未来90天解禁市值/流通市值 上限(%)
POOL_CAP_PER_BOARD = 12  # 每板块候选池上限(控制逐股取数次数)


# ── 工具函数 ──────────────────────────────────────────────────────────
def safe_float(val, default=0.0):
    """将值安全转为 float,若为 None / '-' / 空字符串则返回 default。"""
    if val is None or val == '' or val == '-':
        return default
    try:
        return float(val)
    except (ValueError, TypeError):
        return default


def _num(s):
    """清洗表格数字:去 % 与千分位逗号 → float,失败返回 None。"""
    if s is None:
        return None
    s = str(s).replace("%", "").replace(",", "").strip()
    if s in ("", "-", "--"):
        return None
    try:
        return float(s)
    except ValueError:
        return None


def prev_trade_date(date_str: str) -> str:
    """给定 YYYY-MM-DD,返回其前一交易日(简化口径:只跳周六日,不识别节假日)。
    节假日误判时四池按日期查询返回空,报告会提示,可 --date 手动指定。"""
    d = datetime.strptime(date_str, "%Y-%m-%d")
    for i in range(1, 15):
        cand = d - timedelta(days=i)
        if cand.weekday() < 5:
            return cand.strftime("%Y-%m-%d")
    return (d - timedelta(days=1)).strftime("%Y-%m-%d")


# ── 东财统一查询 helper(防封,自带节流 & Session复用,与复盘脚本一致) ──
_em_last_call = 0
_em_session = None


def em_get(url, params=None, headers=None, timeout=20, retry=3):
    """东财请求统一入口:清代理直连 + 串行节流(≥1s+抖动) + Session 复用 + 403/429 退避重试。"""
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
    default_headers = {
        "User-Agent": UA,
        "Referer": "https://quote.eastmoney.com/",
        "Accept": "application/json, text/javascript, */*; q=0.01",
    }
    if headers:
        default_headers.update(headers)
    for attempt in range(1, retry + 1):
        try:
            resp = _em_session.get(url, params=params, headers=default_headers,
                                   timeout=timeout, verify=False, proxies={})
            if resp.status_code in (403, 429):
                if attempt < retry:
                    time.sleep(2 ** attempt + random.uniform(0, 1))
                    continue
                raise RuntimeError(f"Eastmoney API 返回 {resp.status_code},可能已封禁 IP")
            resp.raise_for_status()
            return resp
        except (requests.exceptions.ProxyError, requests.exceptions.ConnectionError):
            if attempt < retry:
                time.sleep(2 ** attempt + random.uniform(0, 1))
                continue
            raise
    return None


def em_datacenter(report_name: str, filter_str: str = "", page_size: int = 100,
                  sort_columns: str = "", sort_types: str = "-1") -> list:
    """东财数据中心统一查询(减持/解禁/两融明细等报表),经 em_get 限流,返回 rows。"""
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


# ── 东财涨停池(push2ex,走 em_get;复盘脚本同款写法) ────────────────────
ZTB_UT = "7eea3edcaed734bea9cbfc24409ed989"


def _fmt_zt_time(ts):
    if ts is None:
        return ""
    try:
        t = int(ts)
        return f"{t // 10000:02d}:{(t % 10000) // 100:02d}:{t % 100:02d}"
    except (ValueError, TypeError):
        return str(ts)


def _em_zt_api(endpoint: str, sort: str, date: str) -> list:
    """东财涨停板行情中心通用请求。data 为 null = 非交易日/无数据,返回 []。"""
    url = f"https://push2ex.eastmoney.com/{endpoint}"
    params = {"ut": ZTB_UT, "dpt": "wz.ztzt", "Pageindex": 0,
              "pagesize": 10000, "sort": sort, "date": date}
    try:
        r = em_get(url, params=params, headers={"Referer": "https://quote.eastmoney.com/"}, timeout=10)
        return (r.json().get("data") or {}).get("pool") or []
    except Exception as e:
        print(f"[WARN] 涨停板池 {endpoint} 请求失败: {e}")
        return []


def em_zt_pool(date: str) -> list:
    """涨停池。date=YYYYMMDD。"""
    out = []
    for p in _em_zt_api("getTopicZTPool", "fbt:asc", date):
        out.append({"code": p["c"], "name": p["n"],
                    "pct": round(p["zdp"], 2), "float_cap_yi": safe_float(p.get("ltsz")) / 1e8,
                    "turnover": round(p["hs"], 2), "limit_days": p.get("lbc", 0),
                    "first_seal": _fmt_zt_time(p.get("fbt")), "break_times": p.get("zbc", 0),
                    "industry": p.get("hybk", ""),
                    "zt_stat": f'{(p.get("zttj") or {}).get("days","?")}天{(p.get("zttj") or {}).get("ct","?")}板'})
    return out


def em_zb_pool(date: str) -> list:
    """炸板池(涨停后开板)。"""
    out = []
    for p in _em_zt_api("getTopicZBPool", "fbt:asc", date):
        out.append({"code": p["c"], "name": p["n"], "pct": round(p["zdp"], 2),
                    "turnover": round(p["hs"], 2), "break_times": p.get("zbc", 0),
                    "industry": p.get("hybk", ""),
                    "zt_stat": f'{(p.get("zttj") or {}).get("days","?")}天{(p.get("zttj") or {}).get("ct","?")}板'})
    return out


def em_yzt_pool(date: str) -> list:
    """昨日涨停池(昨涨停今表现)。"""
    out = []
    for p in _em_zt_api("getYesterdayZTPool", "zs:desc", date):
        out.append({"code": p["c"], "name": p["n"], "pct": round(p["zdp"], 2),
                    "turnover": round(p["hs"], 2), "y_limit_days": p.get("ylbc", 0),
                    "industry": p.get("hybk", ""),
                    "zt_stat": f'{(p.get("zttj") or {}).get("days","?")}天{(p.get("zttj") or {}).get("ct","?")}板'})
    return out


def limit_up_sentiment(zt: list, zb: list) -> dict:
    """打板情绪速算(基于已取回的池):连板梯队 + 炸板率 + 最高板。"""
    ladder = {}
    for s in zt:
        ladder[s.get("limit_days", 0)] = ladder.get(s.get("limit_days", 0), 0) + 1
    zt_n, zb_n = len(zt), len(zb)
    break_rate = round(zb_n / (zt_n + zb_n) * 100, 1) if (zt_n + zb_n) else 0
    return {"zt_count": zt_n, "zb_count": zb_n, "break_rate": break_rate,
            "max_height": max((s.get("limit_days", 0) for s in zt), default=0),
            "ladder": dict(sorted(ladder.items()))}


# ── 腾讯行情/K线(不封IP) ────────────────────────────────────────────────
_tencent_last_call = None


def _tencent_throttle(min_interval=0.35):
    """腾讯逐笔 K 线请求的轻节流,避免批量逐股时过快。"""
    global _tencent_last_call
    if _tencent_last_call is not None:
        elapsed = time.monotonic() - _tencent_last_call
        if elapsed < min_interval:
            time.sleep(min_interval - elapsed)
    _tencent_last_call = time.monotonic()


def tencent_quote(codes: list) -> dict:
    """腾讯批量实时行情。codes 形如 ["sh000001","sz002104"]。
    返回 {code: {name, price, pct, turnover, amount_yi}}。
    ⚠️ 字段位置与指数不同(工程已知坑):个股换手率=vals[38]、成交额(万)=vals[37],
    指数换手率=vals[43]、成交额(万)=vals[37];PE/市值字段不在此取(见 SKILL.md §1.1)。"""
    out = {}
    if not codes:
        return out
    try:
        r = requests.get(f"https://qt.gtimg.cn/q={','.join(codes)}",
                         headers={"User-Agent": UA, "Referer": "https://gu.qq.com/"},
                         timeout=10, verify=False, proxies={})
        for line in r.content.decode("gbk").strip().split(";"):
            m = re.match(r'v_(\w+)="(.*)"', line.strip())
            if not m or "~" not in m.group(2):
                continue
            code, vals = m.group(1), m.group(2).split("~")
            if len(vals) < 44:
                continue
            turnover_idx = 43 if code.startswith(("sh000", "sz399")) else 38
            out[code] = {
                "name": vals[1],
                "price": safe_float(vals[3]),
                "pct": safe_float(vals[32]),
                "turnover": safe_float(vals[turnover_idx]) or None,
                "amount_yi": safe_float(vals[37]) / 10000,
                # 个股 44=流通市值(亿,已按亿计);指数该位无意义,不影响指数用途
                "float_mv_yi": safe_float(vals[44]) or None,
            }
    except Exception as e:
        print(f"⚠️ 腾讯行情请求失败: {e}")
    return out


def tencent_kline(code: str, count: int = 8) -> list:
    """腾讯日 K(前复权优先)。返回 [(date, close, volume)],失败返回 []。"""
    for host in TENCENT_KLINE_HOSTS:
        try:
            _tencent_throttle()
            r = requests.get(f"{host}/appstock/app/fqkline/get",
                             params={"param": f"{code},day,,,{count},qfq"},
                             headers={"User-Agent": UA, "Referer": "https://gu.qq.com/"},
                             timeout=10, verify=False, proxies={})
            node = (r.json().get("data") or {}).get(code) or {}
            arr = node.get("qfqday") or node.get("day") or []
            out = [(str(it[0]), safe_float(it[2]), safe_float(it[5])) for it in arr]
            if out:
                return out
        except Exception:
            continue
    return []


def gain_over_days(bars: list, n: int = 5):
    """近 n 日涨幅(%):close[-1]/close[-1-n]-1。数据不足返回 None。"""
    if len(bars) < n + 1:
        return None
    base = bars[-1 - n][1]
    if base <= 0:
        return None
    return round((bars[-1][1] / base - 1) * 100, 2)


def name_to_code(name: str):
    """股票名 → 腾讯代码(shXXXXXX/szXXXXXX),用于板块领涨股(资金流接口只给名字不给码)。
    走腾讯 smartbox 联想。实测字段序为 `市场~代码~名称~拼音~类型`,段间 ^ 分隔,
    代码不带市场前缀(市场单独一字段,如 sz/sh/hk)。失败返回 None。"""
    if not name:
        return None
    try:
        _tencent_throttle()
        r = requests.get("https://smartbox.gtimg.cn/s3/",
                         params={"v": "2", "q": name, "t": "all"},
                         headers={"User-Agent": UA}, timeout=8, verify=False, proxies={})
        text = r.content.decode("gbk", errors="ignore")
        body = (text.split('"')[1] if '"' in text else "")
        candidates = []
        for seg in body.split("^"):
            f = seg.split("~")
            if len(f) < 5 or f[0].lower() not in ("sh", "sz"):
                continue  # 只取沪深 A 股(过滤 hk/us/bj)
            candidates.append((f[2], f[0].lower() + f[1]))
        for nm, code in candidates:
            if nm == name:
                return code
        return candidates[0][1] if candidates else None
    except Exception:
        return None


# ── 东财个股资金流(push2his,clist 失联时仍可用) ────────────────────────
def stock_main_flow(code: str, days: int = 5) -> dict:
    """个股主力资金流日级序列(近10日,取最后 days 日统计)。
    返回 {pos_days(近days日主力净流入为正的天数), last(最新日净额,元), sum(近days日合计,元)}。
    失败返回 None(调用方标「未验证」)。"""
    mk = "1" if code.startswith(("6", "9")) else "0"
    url = "https://push2his.eastmoney.com/api/qt/stock/fflow/daykline/get"
    params = {
        "secid": f"{mk}.{code}",
        "fields1": "f1,f2,f3,f7",
        # 字段序与 a-stock-data §4.5 一致:parts[0]=日期,parts[1]=主力净流入(元)
        "fields2": "f51,f52,f53,f54,f55,f56,f57,f58,f59,f60,f61,f62,f63,f64,f65",
        "lmt": "12",
    }
    try:
        r = em_get(url, params=params, timeout=15)
        klines = (r.json().get("data") or {}).get("klines") or []
        nets = []
        for line in klines:
            parts = line.split(",")
            if len(parts) >= 2:
                nets.append(safe_float(parts[1]))
        if not nets:
            return None
        tail = nets[-days:]
        return {"pos_days": sum(1 for v in tail if v > 0),
                "last": nets[-1],
                "sum": sum(tail)}
    except Exception as e:
        print(f"[WARN] 个股资金流 {code} 请求失败: {e}")
        return None


# ── 候选股批量快照(push2delay ulist.np → 腾讯行情兜底) ─────────────────
def stocks_snapshot(codes6: list) -> dict:
    """批量个股快照:{code6: {name, pct, turnover, float_mv_yi(流通市值,亿), main_net(今日主力净额,元)}}。
    主源 ulist.np(push2delay,clist 风控面之外但间歇性失联,见 CLAUDE.md);失联时降级
    腾讯 qt.gtimg.cn 批量行情(实测稳定,但无主力净额字段 → main_net=None,报告显示 —)。
    ulist 字段 f21=流通市值(元);腾讯字段 44=流通市值(亿,茅台 19162 亿实测校验)、38=换手率。"""
    out = {}
    if not codes6:
        return out
    secids = ",".join(f"{'1' if c.startswith(('6', '9')) else '0'}.{c}" for c in codes6)
    try:
        # retry=1 快速失败:ulist.np 失联时立刻降级腾讯
        resp = em_get("https://push2delay.eastmoney.com/api/qt/ulist.np/get", params={
            "fltt": "2", "invt": "2", "secids": secids,
            "fields": "f12,f14,f2,f3,f8,f21,f62",
        }, timeout=15, retry=1)
        diff = ((resp.json().get("data") or {}).get("diff") or []) if resp else []
        for it in diff:
            c = str(it.get("f12", ""))
            out[c] = {
                "name": it.get("f14", ""),
                "pct": safe_float(it.get("f3")),
                "turnover": safe_float(it.get("f8")) or None,
                "float_mv_yi": safe_float(it.get("f21")) / 1e8 or None,
                "main_net": safe_float(it.get("f62")),
            }
        if out:
            return out
    except Exception:
        pass
    # 腾讯兜底(批量,一次拿全;无主力净额)
    try:
        codes_t = [("sh" if c.startswith(("6", "9")) else "sz") + c for c in codes6]
        quotes = tencent_quote(codes_t)
        for code_t, q in quotes.items():
            out[code_t[2:]] = {
                "name": q.get("name", ""), "pct": q.get("pct"),
                "turnover": q.get("turnover"), "float_mv_yi": q.get("float_mv_yi"),
                "main_net": None, "src": "tencent",
            }
    except Exception as e:
        print(f"⚠️ 个股快照腾讯兜底也失败: {e}")
    return out


# ── 板块资金流(东财 clist 主源 + 同花顺备源,复盘脚本同款降级链) ──────────
def board_fund_flow_multi(board_type: str) -> list:
    """板块资金流,board_type: 'industry'/'concept'。
    主源东财 clist(fs=m:90+t:2|3),一次拿今日/5日/10日主力净额(f62/f164/f174),快速失败(retry=1);
    失联降级同花顺资金流主页(仅今日,样本内口径)。金额统一为元。
    row: {code, name, chg, net1, net5, net10, leader, src}。"""
    fs_map = {"industry": "m:90+t:2", "concept": "m:90+t:3"}
    try:
        resp = em_get("https://push2.eastmoney.com/api/qt/clist/get", params={
            "pn": "1", "pz": "1000", "po": "1", "np": "1",
            "fltt": "2", "invt": "2", "fid": "f62",
            "fs": fs_map[board_type],
            "fields": "f12,f14,f3,f62,f164,f174,f204",
        }, timeout=20, retry=1)
        if resp is None:
            raise RuntimeError("东财接口无响应")
        items = (resp.json().get("data") or {}).get("diff") or []
        if not items:
            raise RuntimeError("东财资金流列表返回空")
        return [{"code": it.get("f12", ""), "name": it.get("f14", "未知"),
                 "chg": safe_float(it.get("f3")),
                 "net1": safe_float(it.get("f62")), "net5": safe_float(it.get("f164")),
                 "net10": safe_float(it.get("f174")), "leader": it.get("f204", ""),
                 "src": "em"} for it in items]
    except Exception as e:
        print(f"⚠️ 东财 {board_type} 资金流不可用({e}),降级同花顺备源(仅今日净额)...")
        kind = "hy" if board_type == "industry" else "gn"
        url = {"hy": "https://data.10jqka.com.cn/funds/hyzjl/",
               "gn": "https://data.10jqka.com.cn/funds/gnzjl/"}[kind]
        html = _plain_get(url, referer="https://data.10jqka.com.cn/funds/ggzjl/")
        out = []
        for cells in _ths_parse_table(html or ""):
            if len(cells) < 10 or not cells[1]:
                continue
            out.append({"code": "", "name": cells[1],
                        "chg": _num(cells[3]) or 0.0,
                        "net1": (_num(cells[6]) or 0.0) * 1e8,
                        "net5": None, "net10": None,
                        "leader": cells[8] if len(cells) > 8 else "", "src": "ths"})
        return out


# ── 同花顺备源 helper(_plain_get,独立于 em_get 的 ≥1.2s 节流 + 直连 + gbk) ──
_plain_last_call = None


def _plain_get(url, referer="", timeout=12):
    """非东财源通用 GET:清代理直连、gbk、串行节流 ≥1.2s。失败返回 None 不重试(备源失败即换层)。"""
    global _plain_last_call
    for k in ["http_proxy", "https_proxy", "HTTP_PROXY", "HTTPS_PROXY",
              "ALL_PROXY", "all_proxy", "no_proxy", "NO_PROXY"]:
        os.environ.pop(k, None)
    if _plain_last_call is not None:
        elapsed = time.monotonic() - _plain_last_call
        if elapsed < 1.2:
            time.sleep(1.2 - elapsed + random.uniform(0, 0.4))
    _plain_last_call = time.monotonic()
    headers = {"User-Agent": UA}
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


# ── 同花顺涨停揭秘(个股级题材归因,复盘脚本 ths_limit_up_reasons 同端点) ────
def ths_limit_up_stocks(date_ymd: str) -> list:
    """涨停揭秘个股级列表: [{code, name, reason(题材,+号组合), lu_type, lbc(连板数)}]。
    data.10jqka.com.cn dataapi 与复盘脚本同端点(实测可用),失败返回 []。"""
    params = {"page": 1, "limit": 200,
              "field": "199112,10,9001,330323,330324,330325,9002,330329,133971,133970,1968584,3475914,9003,9004",
              "filter": "HS,GEM2STAR", "order_field": "330324", "order_type": "0", "date": date_ymd}
    try:
        r = requests.get("https://data.10jqka.com.cn/dataapi/limit_up/limit_up_pool",
                         params=params, headers={"User-Agent": UA}, timeout=10,
                         verify=False, proxies={})
        info = (r.json().get("data") or {}).get("info", []) or []
    except Exception as e:
        print(f"⚠️ 同花顺涨停揭秘请求失败: {e}")
        return []
    out = []
    for it in info:
        out.append({
            "code": str(it.get("code") or it.get("stock_code") or ""),
            "name": it.get("name") or it.get("stock_name") or "",
            "reason": it.get("reason_type", "") or "",
            "lu_type": it.get("limit_up_type", "") or "",
            "lbc": safe_float(it.get("limit_up_days") or it.get("lbc") or 1),
        })
    return out


# ── 资金面环境(北向整体 + 两融余额) ─────────────────────────────────────
def hsgt_realtime() -> dict:
    """沪深股通当日累计净买入(同花顺 hsgtApi,亿元)。失败返回空 dict。
    ⚠️ 仅整体口径:个股/行业持股明细 2024-08 起停止披露,禁止板块级北向结论。"""
    try:
        r = requests.get("https://data.hexin.cn/market/hsgtApi/method/dayChart/",
                         headers={"User-Agent": UA, "Referer": "https://data.10jqka.com.cn/"},
                         timeout=10, verify=False, proxies={})
        d = r.json()
        def _last(arr):
            return next((v for v in reversed(arr or []) if v is not None), None)
        return {"hgt": _last(d.get("hgt")), "sgt": _last(d.get("sgt"))}
    except Exception as e:
        print(f"⚠️ 北向资金获取失败: {e}")
        return {}


def margin_balance() -> dict:
    """全市场两融余额(东财 datacenter RPTA_RZRQ_LSHJ,T+1 披露)。
    ⚠️ 排序列为 DIM_DATE;余额字段单位为元;环比自算两日差(RZRQYECZ 不是日环比)。"""
    try:
        rows = em_datacenter("RPTA_RZRQ_LSHJ", page_size=2,
                             sort_columns="DIM_DATE", sort_types="-1")
        if len(rows) < 2:
            return {}
        bal = safe_float(rows[0].get("RZRQYE")) / 1e8
        prev = safe_float(rows[1].get("RZRQYE")) / 1e8
        return {"date": str(rows[0].get("DIM_DATE", ""))[:10],
                "balance_yi": round(bal, 0), "chg_yi": round(bal - prev, 1)}
    except Exception as e:
        print(f"⚠️ 两融余额获取失败: {e}")
        return {}


def margin_streak(code: str, days: int = 3) -> dict:
    """个股融资余额近 days 日是否连增(两融明细 RPTA_WEB_RZRQ_GGMX,日级,元)。
    返回 {inc_days: 近days日中余额增加的天数, ok: inc_days >= days-1}。失败返回 None。"""
    try:
        rows = em_datacenter("RPTA_WEB_RZRQ_GGMX",
                             filter_str=f'(SCODE="{code}")', page_size=days + 1,
                             sort_columns="DATE", sort_types="-1")
        if len(rows) < 2:
            return None
        vals = [safe_float(r.get("RZYE")) for r in rows[:days + 1]]
        inc_days = sum(1 for a, b in zip(vals, vals[1:]) if b > a)
        return {"inc_days": inc_days, "ok": inc_days >= days - 1}
    except Exception as e:
        print(f"[WARN] 两融明细 {code} 请求失败: {e}")
        return None


def recent_reduce_set(days: int = 7) -> set:
    """近 days 自然日全市场减持公告股票集合(RPT_SHARE_HOLDER_INCREASE,DIRECTION=减持)。
    一次拉全市场再本地按代码匹配,避免逐股查询。失败返回空集。"""
    d1 = datetime.now().strftime("%Y-%m-%d")
    d0 = (datetime.now() - timedelta(days=days)).strftime("%Y-%m-%d")
    try:
        rows = em_datacenter("RPT_SHARE_HOLDER_INCREASE",
                             filter_str=f'(DIRECTION="减持")(NOTICE_DATE>=\'{d0}\')(NOTICE_DATE<=\'{d1}\')',
                             page_size=1000, sort_columns="NOTICE_DATE", sort_types="-1")
        return {str(r.get("SECURITY_CODE", "")) for r in rows}
    except Exception as e:
        print(f"⚠️ 减持公告查询失败: {e}")
        return set()


def upcoming_unlock(dates_days: int = 90) -> dict:
    """未来 dates_days 自然日解禁表:{code: max_mktcap_yi(最大单笔解禁市值,亿)}。
    RPT_LIFT_STAGE 按 FREE_DATE 区间一次拉取。⚠️ FREE_RATIO 口径不可信(见 CLAUDE.md),
    解禁压力改用 解禁市值/流通市值 在本地计算。失败返回 {}。"""
    d0 = datetime.now().strftime("%Y-%m-%d")
    d1 = (datetime.now() + timedelta(days=dates_days)).strftime("%Y-%m-%d")
    try:
        rows = em_datacenter("RPT_LIFT_STAGE",
                             filter_str=f"(FREE_DATE>='{d0}')(FREE_DATE<='{d1}')",
                             page_size=1000, sort_columns="LIFT_MARKET_CAP", sort_types="-1")
        out = {}
        for r in rows:
            c = str(r.get("SECURITY_CODE", ""))
            cap = safe_float(r.get("LIFT_MARKET_CAP")) / 10000  # 万元 → 亿
            if c and cap > out.get(c, 0):
                out[c] = cap
        return out
    except Exception as e:
        print(f"⚠️ 解禁查询失败: {e}")
        return {}


def cls_telegraph(limit: int = 12) -> list:
    """财联社电报快讯(催化参考)。⚠️ rn>50 返回空,上限 50。返回 [{title, time}]。"""
    def _fetch(rn: int) -> list:
        params = {"appName": "CailianpressWeb", "os": "web", "sv": "7.7.5",
                  "last_time": "", "refresh_type": "1", "rn": str(rn)}
        qs = "&".join(f"{k}={params[k]}" for k in sorted(params))
        sign = hashlib.md5(hashlib.sha1(qs.encode()).hexdigest().encode()).hexdigest()
        url = f"https://www.cls.cn/v1/roll/get_roll_list?{qs}&sign={sign}"
        r = requests.get(url, headers={"User-Agent": UA, "Referer": "https://www.cls.cn/"},
                         timeout=10, verify=False, proxies={})
        rows = []
        for item in (r.json().get("data") or {}).get("roll_data") or []:
            t = item.get("ctime")
            rows.append({"title": item.get("title", "") or item.get("brief", "") or "",
                         "time": datetime.fromtimestamp(t).strftime("%m-%d %H:%M") if t else ""})
        return rows
    try:
        return _fetch(min(limit, 50))
    except Exception as e:
        print(f"[WARN] 财联社快讯请求失败: {e}")
        return []


# ── 漏斗 Layer 1:资金共识 ────────────────────────────────────────────────
def select_candidate_boards(ind_rows: list, gn_rows: list,
                            min_net_yi: float = MIN_NET_YI,
                            keep: int = KEEP_BOARDS) -> list:
    """从行业+概念资金流中选候选板块(≤keep):
    当日主力净流入 ≥ min_net_yi 亿;东财模式下加验 5日净额>0(剔除单日脉冲)。
    返回 [{type, name, code, chg, net1, net5, net10, leader, src, why}]。"""
    cands = []
    for typ, rows in (("行业", ind_rows), ("概念", gn_rows)):
        for r in rows:
            if safe_float(r.get("net1")) < min_net_yi * 1e8:
                continue
            if r.get("net5") is not None and safe_float(r.get("net5")) <= 0:
                continue  # 今日上榜但 5 日榜无名 → 单日脉冲,剔除
            cands.append({"type": typ, **r})
    # 行业/概念混排时按当日净额降序,各类型至少保底 1 席(避免概念全淹掉行业)
    cands.sort(key=lambda x: safe_float(x.get("net1")), reverse=True)
    picked, ind_n, gn_n = [], 0, 0
    for c in cands:
        t = c["type"]
        if t == "行业" and ind_n >= keep - 1 and any(x["type"] == "概念" for x in cands) and gn_n == 0:
            continue
        if t == "概念" and gn_n >= keep - 1 and any(x["type"] == "行业" for x in cands) and ind_n == 0:
            continue
        picked.append(c)
        if t == "行业":
            ind_n += 1
        else:
            gn_n += 1
        if len(picked) >= keep:
            break
    return picked


# ── 漏斗 Layer 2:板块打分 ────────────────────────────────────────────────
def board_members(board: dict, zt: list, zb: list, yzt: list, ths_lu: list) -> dict:
    """把强势股池匹配到板块(强势股口径,见脚本头口径注记):
    行业板:涨停/炸板/昨涨停池 industry 字段精确匹配 + 同花顺题材包含匹配 + 领涨股;
    概念板:同花顺题材归因的题材名与板块名互相包含(len≥2)+ 领涨股。
    返回 {code: {name, src_zt(bool), limit_days, roles:set}}。"""
    bname = board["name"]
    members = {}

    def _add(code, name, *, is_zt=False, ld=0, role=""):
        if not code:
            return
        m = members.setdefault(code, {"code": code, "name": name,
                                      "is_zt": False, "limit_days": 0, "roles": set()})
        if is_zt:
            m["is_zt"] = True
            m["limit_days"] = max(m["limit_days"], ld)
        if role:
            m["roles"].add(role)

    for pool, is_zt, ld_key, role in ((zt, True, "limit_days", "涨停"),
                                      (zb, False, None, "炸板"),
                                      (yzt, False, None, "昨涨停")):
        for s in pool:
            hit = s.get("industry", "") == bname if board["type"] == "行业" else False
            if not hit and board["type"] == "概念":
                pass  # 四池行业字段与概念板不对应,概念靠题材归因匹配
            if hit:
                _add(s["code"], s["name"], is_zt=is_zt,
                     ld=s.get(ld_key, 0) if ld_key else 0, role=role)
    for s in ths_lu:
        reason = s.get("reason", "")
        for token in reason.split("+"):
            token = token.strip()
            if token and (token in bname or bname in token):
                _add(s["code"], s["name"], is_zt=True, ld=s.get("lbc", 1), role="涨停题材")
                break
    lcode = board.get("leader_code")
    if lcode:
        _add(lcode.split("sz")[-1].split("sh")[-1], board.get("leader", ""), role="领涨股")
    return members


def score_board(board: dict, members: dict, snap: dict, sh_pct: float) -> dict:
    """三可量化维打分(各 0–2):容量(候选股流通市值中位)/梯队(涨停家数×最高板)/
    相对强度(板块涨幅−上证)。逻辑硬度不自动打分(score=None,人工)。
    返回 {cap, ech, rs, total, n_scored, notes:[...]}。"""
    notes = []
    # 容量:候选股流通市值中位数(亿)。板块级成交额字段不可用(f37 已知坑),此为近似口径。
    mvs = sorted(s.get("float_mv_yi") or 0 for s in
                 (snap.get(c) or {} for c in members) if s.get("float_mv_yi"))
    if mvs:
        med = mvs[len(mvs) // 2]
        cap = 2 if med >= 300 else (1 if med >= 50 else 0)
        notes.append(f"候选股流通市值中位≈{med:.0f}亿")
    else:
        cap, med = 0, None
        notes.append("流通市值缺失,容量按 0 计")
    # 梯队:板块内涨停家数 + 最高连板
    zt_members = [m for m in members.values() if m["is_zt"]]
    zt_n = len(zt_members)
    max_h = max((m["limit_days"] for m in zt_members), default=0)
    if zt_n >= 3 and max_h >= 2:
        ech = 2
    elif zt_n >= 2:
        ech = 1
    else:
        ech = 0
    # 相对强度:板块涨幅 − 上证涨幅
    rs_gap = safe_float(board.get("chg")) - sh_pct
    rs = 2 if rs_gap > 1.5 else (1 if rs_gap >= -0.5 else 0)
    total = cap + ech + rs
    if zt_n == 0:
        notes.append("板块内无涨停(梯队弱)")
    return {"cap": cap, "ech": ech, "rs": rs, "total": total, "n_scored": 3,
            "zt_n": zt_n, "max_h": max_h, "rs_gap": round(rs_gap, 2), "notes": notes}


# ── 漏斗 Layer 3:龙头锁定 ────────────────────────────────────────────────
def pick_leaders(kept: list, members_by_board: dict, snap: dict,
                 reduce_set: set, unlock: dict) -> dict:
    """硬性过滤 + 板块内 5 日涨幅升序取首只。返回 {board_name: {...}}。
    全部个股级取数在此集中发生:K 线(腾讯,轻节流)→ 资金流(push2his,em_get 限流)。"""
    results = {}
    # 只对保留板块的候选池逐股取数(控制 em_get 次数;落选板块不打分到个股)
    all_codes = sorted({c for b in kept for c in members_by_board[b["name"]]})
    flows = {}
    for c in all_codes:
        flows[c] = stock_main_flow(c)
    for board in kept:
        bname = board["name"]
        members = members_by_board[bname]
        rows = []
        for code, m in members.items():
            s = snap.get(code) or {}
            kbars = tencent_kline(("sh" if code.startswith(("6", "9")) else "sz") + code, count=8)
            gain5 = gain_over_days(kbars, 5)
            turnover = s.get("turnover")
            if turnover is None and m["is_zt"]:
                # 快照缺失时回退涨停池自带字段
                for pool_row in (zt_pool_cache or []):
                    if pool_row["code"] == code:
                        turnover = pool_row.get("turnover")
                        break
            row = {"code": code, "name": m["name"] or s.get("name", ""),
                   "roles": "/".join(sorted(m["roles"])) or "—",
                   "limit_days": m["limit_days"], "gain5": gain5,
                   "turnover": turnover, "pct": s.get("pct"),
                   "float_mv_yi": s.get("float_mv_yi"),
                   "main_net_today": s.get("main_net"),
                   "pos5": (flows.get(code) or {}).get("pos_days") if flows.get(code) else None,
                   "flow_last": (flows.get(code) or {}).get("last") if flows.get(code) else None,
                   "reason": []}
            # ── 硬性过滤(一票否决) ──
            nm = row["name"] or ""
            if "ST" in nm.upper() or "退" in nm:
                row["reason"].append("ST/退市风险")
            if row["gain5"] is None:
                row["reason"].append("5日涨幅数据不足")
            elif row["gain5"] < GAIN5_LO:
                row["reason"].append(f"未启动(5日涨幅{row['gain5']:.1f}%<{GAIN5_LO:.0f}%)")
            elif row["gain5"] > GAIN5_HI:
                row["reason"].append(f"接近尾声(5日涨幅{row['gain5']:.1f}%>{GAIN5_HI:.0f}%)")
            if row["turnover"] is None:
                row["reason"].append("换手未验证")
            elif not (TURNOVER_LO <= row["turnover"] <= TURNOVER_HI):
                row["reason"].append(f"换手{row['turnover']:.1f}%越界({TURNOVER_LO:.0f}-{TURNOVER_HI:.0f}%)")
            if row["pos5"] is None:
                row["reason"].append("资金流未验证")
            elif row["pos5"] < POS_DAYS_MIN:
                row["reason"].append(f"近5日主力净流入仅{row['pos5']}天(<{POS_DAYS_MIN})")
            if code in reduce_set:
                row["reason"].append("近5日有减持公告")
            if code in unlock and row["float_mv_yi"]:
                ratio = unlock[code] / row["float_mv_yi"] * 100
                if ratio > UNLOCK_RATIO_MAX:
                    row["reason"].append(f"90天内解禁≈{unlock[code]:.1f}亿(占流通{ratio:.1f}%)")
            row["pass"] = not row["reason"]
            rows.append(row)
        # 板块内:合格者按 5 日涨幅升序取首只(deepseek 口径:涨幅最小者位置最安全)
        passed = sorted([r for r in rows if r["pass"]],
                        key=lambda x: (x["gain5"] is None, x["gain5"] or 0))
        pick = passed[0] if passed else None
        emo = max(rows, key=lambda r: (r["limit_days"], r["gain5"] or 0)) if rows else None
        results[bname] = {"board": board, "rows": rows, "pick": pick, "emotion": emo}
    return results


# ── 报告生成 ─────────────────────────────────────────────────────────────
def build_report(date: str, env: dict, cand_boards: list, dropped_l1: list,
                 scores: dict, picks: dict, news: list,
                 ths_src: bool, pool_date: str) -> str:
    """拼装 Markdown 报告(与复盘/早盘同风格:固定章节 + 口径声明)。"""
    L = []
    run_ts = datetime.now().strftime("%Y-%m-%d %H:%M")
    L.append(f"# A股资金→板块→龙头 候选报告({date})")
    L.append("")
    L.append(f"> 运行时间 {run_ts} · 四池口径日 {pool_date} · "
             f"板块资金流源:{('同花顺备源' if ths_src else '东财')} · "
             f"行情/资金流为最新快照,不随 --date 回溯")
    L.append("")
    L.append("**口径声明**:候选池=强势股口径(涨停/炸板/昨涨停/涨停题材/领涨股),非全板块成员;"
             "「逻辑硬度」不自动打分(见催化参考,人工确认);「亏损」筛查未实现(未验证);"
             "北向仅整体口径(个股/行业持股明细 2024-08 起停止披露)。")
    L.append("")

    # 一、盘面环境
    L.append("## 一、盘面环境")
    L.append("")
    idx_rows = env.get("indices", {})
    if idx_rows:
        L.append("| 指数 | 最新 | 涨跌幅 |")
        L.append("|---|---|---|")
        for label, code in (("上证指数", "sh000001"), ("沪深300", "sh000300"), ("创业板指", "sz399006")):
            q = idx_rows.get(code) or {}
            if q:
                L.append(f"| {label} | {q.get('price','—')} | {q.get('pct',0):+.2f}% |")
    sent = env.get("sentiment", {})
    if sent:
        ladder_txt = "、".join(f"{k}板×{v}" for k, v in sent.get("ladder", {}).items() if k) or "—"
        L.append(f"- 涨停 {sent.get('zt_count',0)} 家 / 炸板 {sent.get('zb_count',0)} 家,"
                 f"炸板率 {sent.get('break_rate',0)}%,最高 {sent.get('max_height',0)} 板(梯队:{ladder_txt})")
    hsgt = env.get("hsgt", {})
    if hsgt:
        h, s = hsgt.get("hgt"), hsgt.get("sgt")
        if h is not None or s is not None:
            L.append(f"- 北向(整体口径):沪股通 {_fmt_yi(h)} 亿,深股通 {_fmt_yi(s)} 亿")
    mb = env.get("margin", {})
    if mb:
        L.append(f"- 两融余额 {mb.get('balance_yi','—')} 亿({mb.get('date','')},环比 {mb.get('chg_yi','—'):+.1f} 亿)")
    L.append("")

    # 二、Layer 1 资金共识
    L.append(f"## 二、Layer 1 资金共识(净流入 ≥{env.get('min_net_yi', MIN_NET_YI):.0f} 亿)")
    L.append("")
    L.append("| 板块 | 类型 | 今日净额(亿) | 5日净额(亿) | 10日净额(亿) | 今日涨幅 | 领涨股 | 备注 |")
    L.append("|---|---|---|---|---|---|---|---|")
    if not cand_boards:
        L.append(f"| — | — | — | — | — | — | — | 无板块当日主力净流入 ≥{env.get('min_net_yi', MIN_NET_YI):.0f} 亿,资金观望,漏斗终止 |")
    for b in cand_boards:
        mg = b.get("margin_ok")
        mg_txt = "领涨股两融✓" if (mg or {}).get("ok") else ("领涨股两融✗" if mg else "两融未验证")
        L.append(f"| {b['name']} | {b['type']} | {_fmt_net(b['net1'])} | {_fmt_net(b['net5'])} | "
                 f"{_fmt_net(b['net10'])} | {safe_float(b['chg']):+.2f}% | {b.get('leader') or '—'} | "
                 f"{'同花顺备源' if b.get('src') == 'ths' else '东财'} · {mg_txt} |")
    for d in dropped_l1[:5]:
        L.append(f"| {d['name']} | {d['type']} | {_fmt_net(d['net1'])} | {_fmt_net(d['net5'])} | "
                 f"{_fmt_net(d['net10'])} | {safe_float(d['chg']):+.2f}% | {d.get('leader') or '—'} | 淘汰:{d['why']} |")
    L.append("")
    if ths_src:
        L.append("> ⚠️ 东财 clist 失联,板块资金流为同花顺备源(**仅今日净额**,且仅涨幅序前 50 板块样本内口径);"
                 "5日/10日共识证据由候选股个股级资金流代理(见 Layer 3 的「近5日净流入天数」列)。")
        L.append("")

    # 三、Layer 2 板块打分
    L.append("## 三、Layer 2 板块打分(容量/梯队/相对强度,各 0–2 分;逻辑硬度人工)")
    L.append("")
    L.append("| 板块 | 容量 | 梯队 | 相对强度 | 合计 | 逻辑硬度 | 去留 |")
    L.append("|---|---|---|---|---|---|---|")
    for bname, sc in scores.items():
        verdict = "✅ 保留" if sc.get("kept") else "❌ 淘汰"
        why = sc.get("why", "")
        L.append(f"| {bname} | {sc['cap']} | {sc['ech']}({sc['zt_n']}家涨停/最高{sc['max_h']}板) | "
                 f"{sc['rs']}(差{sc['rs_gap']:+.1f}pct) | {sc['total']}/6 | 人工 | {verdict}{'·' + why if why else ''} |")
    L.append("")
    for bname, sc in scores.items():
        if sc.get("notes"):
            L.append(f"- {bname}:{';'.join(sc['notes'])}")
    if any(sc.get("notes") for sc in scores.values()):
        L.append("")

    # 四、Layer 3 龙头锁定
    L.append("## 四、Layer 3 龙头锁定")
    L.append("")
    L.append(f"硬性过滤:5日涨幅 {GAIN5_LO:.0f}–{GAIN5_HI:.0f}% · 换手 {TURNOVER_LO:.0f}–{TURNOVER_HI:.0f}% · "
             f"近5日主力净流入 ≥{POS_DAYS_MIN} 天 · 剔除 ST/近5日减持/90天解禁>流通{UNLOCK_RATIO_MAX:.0f}%(亏损未验证)")
    L.append("")
    if not picks:
        L.append("**Layer 2 无板块达标,未进入个股筛选。**(打板/趋势主线缺席的日子,漏斗按设计不硬给候选;"
                 "若认为有主线被量化门槛误杀,请人工复核 Layer 2 打分表与催化参考)")
        L.append("")
    has_pick = False
    for bname, res in picks.items():
        pick = res["pick"]
        if not pick:
            L.append(f"**{bname}**:候选 {len(res['rows'])} 只,无一通过硬性过滤 → 该板块暂无合格龙头,不给次优凑数。")
            continue
        has_pick = True
        p = pick
        flow_txt = f"{p['pos5']}/5 天" if p["pos5"] is not None else "未验证"
        mg = p.get("margin")
        mg_txt = ("两融连增✓" if (mg or {}).get("ok") else
                  ("两融未连增✗" if mg else "两融未验证"))
        L.append(f"**{bname} → {p['code']} {p['name']}**({p['roles']})")
        L.append(f"- 5日涨幅 {p['gain5']:+.1f}% · 换手 {_fmt_na(p['turnover'])}% · "
                 f"近5日主力净流入 {flow_txt} · 今日主力净额 {_fmt_net(p['main_net_today'])} 亿 · {mg_txt}")
        others = [r for r in res["rows"] if r["pass"] and r["code"] != pick["code"]]
        if others:
            others_txt = ", ".join(
                f"{r['code']} {r['name']}(5日{r['gain5']:+.1f}%)" for r in others[:3])
            L.append(f"- 同板块其余合格者:{others_txt}")
    if not has_pick:
        L.append("**今日无板块产出合格龙头。**")
    L.append("")
    emo_rows = [(bname, r["emotion"]) for bname, r in picks.items()
                if r.get("emotion") and r["emotion"]["limit_days"] >= 1]  # 无涨停股的板块不列情绪龙头
    if emo_rows:
        L.append("### 情绪龙头参考(板块最高连板,通常 5 日涨幅越界,不构成候选)")
        L.append("")
        L.append("| 板块 | 代码 | 名称 | 连板 | 5日涨幅 | 换手% |")
        L.append("|---|---|---|---|---|---|")
        for bname, r in emo_rows:
            ld = r["limit_days"]
            ld_txt = str(int(ld)) if ld == int(ld) else str(ld)
            L.append(f"| {bname} | {r['code']} | {r['name']} | {ld_txt} | "
                     f"{_fmt_na(r['gain5'])} | {_fmt_na(r['turnover'])} |")
        L.append("")
    # 落选明细
    L.append("### 落选明细(淘汰原因)")
    L.append("")
    dropped_rows = [r for res in picks.values() for r in res["rows"] if not r["pass"]]
    if not dropped_rows:
        L.append("无(Layer 2 未保留板块,或保留板块候选全部合格)。")
    else:
        L.append("| 板块 | 代码 | 名称 | 5日涨幅 | 换手% | 近5日净流入天数 | 淘汰原因 |")
        L.append("|---|---|---|---|---|---|---|")
        for bname, res in picks.items():
            for r in res["rows"]:
                if r["pass"]:
                    continue
                L.append(f"| {bname} | {r['code']} | {r['name']} | {_fmt_na(r['gain5'])} | "
                         f"{_fmt_na(r['turnover'])} | {r['pos5'] if r['pos5'] is not None else '未验证'} | "
                         f"{'、'.join(r['reason'])} |")
    L.append("")

    # 五、催化参考
    L.append("## 五、催化参考(财联社快讯,逻辑硬度人工确认用)")
    L.append("")
    for n in news[:10]:
        title = n.get("title", "").strip()
        if title:
            L.append(f"- {n.get('time','')} {title}")
    if not news:
        L.append("- (快讯获取失败)")
    L.append("")

    # 风险提示
    L.append("## 风险提示")
    L.append("")
    sh_pct = (env.get("indices", {}).get("sh000001") or {}).get("pct") or 0
    if sh_pct <= -2:
        L.append(f"- **大盘系统性风险:上证今日 {sh_pct:+.2f}%(跌 ≥2%),优先降仓,候选仅作跟踪参考。**")
    sent = env.get("sentiment", {})
    if sent.get("break_rate", 0) >= 40:
        L.append(f"- 打板情绪转弱:炸板率 {sent['break_rate']}%(≥40%),分歧加剧,追高风险高。")
    if ths_src:
        L.append("- 东财板块资金流失联,备源样本内口径可能与全量口径有偏差。")
    L.append("- 漏斗为量化初筛:龙头候选未必是最终赢家,介入请结合介入条件(首次分歧抗跌+资金回流)与失败信号"
             "(龙头破位/板块跌破关键均线/资金连续流出/炸板率骤升)。")
    L.append("- 单票与单板块设仓位上限,不鼓励杠杆重仓。")
    return "\n".join(L)


def _fmt_net(v):
    """元 → 亿,保留 1 位;None/无效显示 —。"""
    v = safe_float(v, default=None)
    return f"{v/1e8:+.1f}" if v is not None else "—"


def _fmt_yi(v):
    return f"{v:+.1f}" if isinstance(v, (int, float)) else "—"


def _fmt_na(v):
    if v is None:
        return "—"
    if isinstance(v, float):
        return f"{v:.1f}"
    return str(v)


# ── main ────────────────────────────────────────────────────────────────
zt_pool_cache: list = []   # Layer 3 快照缺失时回退涨停池自带换手/市值字段


def main():
    global zt_pool_cache
    ap = argparse.ArgumentParser(description="A股「资金→板块→龙头」一键选股")
    ap.add_argument("--date", default=datetime.now().strftime("%Y-%m-%d"),
                    help="四池/事件口径日 YYYY-MM-DD(默认今天;资金流/行情始终为最新快照)")
    ap.add_argument("--output", default=None,
                    help="报告输出路径(默认 04-资金板块龙头/YYYY/YYYY-MM/<date>-筛选.md)")
    ap.add_argument("--min-net-yi", type=float, default=MIN_NET_YI,
                    help=f"Layer1 板块当日主力净流入门槛,亿元(默认 {MIN_NET_YI})")
    ap.add_argument("--keep-boards", type=int, default=KEEP_BOARDS,
                    help=f"Layer1 候选板块上限(默认 {KEEP_BOARDS})")
    ap.add_argument("--max-picks", type=int, default=MAX_PICKS,
                    help=f"最终输出龙头数上限(默认 {MAX_PICKS})")
    ap.add_argument("--score-gate", type=int, default=SCORE_GATE,
                    help=f"Layer2 三可量化维合计分门槛,满分6(默认 {SCORE_GATE};调低可放宽主线确认)")
    args = ap.parse_args()

    date = args.date
    date_ymd = date.replace("-", "")
    print(f"== 资金→板块→龙头 三步漏斗 | 四池口径日 {date} ==")

    # ── 盘面环境 ──
    print("[1/6] 盘面环境:指数 / 北向 / 两融 / 四池 ...")
    env = {"min_net_yi": args.min_net_yi}
    env["indices"] = tencent_quote(["sh000001", "sh000300", "sz399006"])
    sh_pct = (env["indices"].get("sh000001") or {}).get("pct") or 0.0

    zt = em_zt_pool(date_ymd)
    if not zt and date == datetime.now().strftime("%Y-%m-%d"):
        fb = prev_trade_date(date)
        print(f"⚠️ 今日涨停池为空(可能未收盘/非交易日),四池回溯上一交易日 {fb}")
        date_ymd = fb.replace("-", "")
        date = fb
        zt = em_zt_pool(date_ymd)
    zb = em_zb_pool(date_ymd)
    yzt = em_yzt_pool(date_ymd)
    zt_pool_cache = zt
    env["sentiment"] = limit_up_sentiment(zt, zb)
    env["hsgt"] = hsgt_realtime()
    env["margin"] = margin_balance()

    # ── Layer 1:资金共识 ──
    print("[2/6] Layer 1:板块资金流(今日/5日/10日)...")
    ind_rows = board_fund_flow_multi("industry")
    gn_rows = board_fund_flow_multi("concept")
    ths_src = bool(ind_rows and ind_rows[0].get("src") == "ths")
    cand_boards = select_candidate_boards(ind_rows, gn_rows,
                                          min_net_yi=args.min_net_yi, keep=args.keep_boards)
    dropped_l1 = []
    picked_names = {b["name"] for b in cand_boards}
    for typ, rows in (("行业", ind_rows), ("概念", gn_rows)):
        rank = 0
        for r in sorted(rows, key=lambda x: safe_float(x.get("net1")), reverse=True):
            if r["name"] in picked_names:
                continue
            rank += 1
            if rank > args.keep_boards:
                break
            net1 = safe_float(r.get("net1"))
            if net1 < args.min_net_yi * 1e8:
                why = f"净流入<{args.min_net_yi:.0f}亿"
            elif r.get("net5") is not None and safe_float(r.get("net5")) <= 0:
                why = "单日脉冲(5日净额≤0)"
            else:
                # 东财 5 日榜未达标或备源无 5 日数据:单纯排名在候选名额之外
                why = "净额排名在候选名额之外" if r.get("net5") is None else f"5日净额不足(5日{_fmt_net(r.get('net5'))}亿)"
            dropped_l1.append({**r, "type": typ, "why": why})
    dropped_l1.sort(key=lambda x: safe_float(x.get("net1")), reverse=True)
    dropped_l1 = dropped_l1[:5]

    if not cand_boards:
        print(f"⚠️ 无板块当日主力净流入 ≥{args.min_net_yi:.0f} 亿:资金观望,漏斗终止,不强行输出候选。")

    # ── Layer 1 补强:候选板块领涨股代码 + 两融连增证据 ──
    print("[3/6] Layer 1 补强:领涨股代码解析 + 两融连增 ...")
    for b in cand_boards:
        b["leader_code"] = name_to_code(b.get("leader", ""))
        b["margin_ok"] = None
        lc = b.get("leader_code")
        if lc:
            code6 = lc.replace("sh", "").replace("sz", "")
            b["margin_ok"] = margin_streak(code6)

    # ── 候选池 + 批量快照 ──
    print("[4/6] 候选池构建(涨停/炸板/昨涨停/题材/领涨股)+ 批量快照 ...")
    ths_lu = ths_limit_up_stocks(date_ymd)
    members_by_board = {b["name"]: board_members(b, zt, zb, yzt, ths_lu) for b in cand_boards}
    # 每板块候选池截幅:涨停优先,再昨涨停/炸板,再领涨股
    for bname, members in members_by_board.items():
        if len(members) > POOL_CAP_PER_BOARD:
            ordered = sorted(members.values(),
                             key=lambda m: (not m["is_zt"], -m["limit_days"]))
            keep_codes = {m["code"] for m in ordered[:POOL_CAP_PER_BOARD]}
            members_by_board[bname] = {c: m for c, m in members.items() if c in keep_codes}
    all_codes = sorted({c for ms in members_by_board.values() for c in ms})
    snap = stocks_snapshot(all_codes)
    if not snap:
        print("⚠️ 批量快照失败(push2/push2delay 均不可用),换手/市值退回涨停池自带字段,涨幅仍可算。")

    # ── Layer 2:打分 ──
    print("[5/6] Layer 2:板块打分(容量/梯队/相对强度)...")
    scores = {}
    for b in cand_boards:
        sc = score_board(b, members_by_board[b["name"]], snap, sh_pct)
        sc["kept"] = sc["total"] >= args.score_gate and sc["n_scored"] >= 2
        if not sc["kept"]:
            sc["why"] = f"三可量化维合计 {sc['total']}<{args.score_gate}"
        scores[b["name"]] = sc
    kept = [b for b in cand_boards if scores[b["name"]]["kept"]]
    kept.sort(key=lambda b: scores[b["name"]]["total"], reverse=True)
    kept = kept[:args.max_picks]

    # ── Layer 3:龙头锁定 ──
    print(f"[6/6] Layer 3:硬性过滤({len(all_codes)} 只候选)+ 逐股取数(K线/资金流)...")
    reduce_set = recent_reduce_set(7)
    unlock = upcoming_unlock(90)
    picks = pick_leaders(kept, members_by_board, snap, reduce_set, unlock)

    # 两融证据(仅对最终候选,控制调用次数),并入候选行供报告渲染
    for bname, res in picks.items():
        if res["pick"]:
            res["pick"]["margin"] = margin_streak(res["pick"]["code"])

    news = cls_telegraph(12)

    # ── 报告 ──
    out_path = args.output or f"04-资金板块龙头/{date[:4]}/{date[:7]}/{date}-筛选.md"
    report = build_report(date, env, cand_boards, dropped_l1, scores, picks, news,
                          ths_src=ths_src, pool_date=date_ymd)
    os.makedirs(os.path.dirname(out_path) or ".", exist_ok=True)
    with open(out_path, "w", encoding="utf-8") as f:
        f.write(report)
    print(f"\n✅ 报告已生成: {out_path}")

    # 终端摘要
    for bname, res in picks.items():
        p = res["pick"]
        if p:
            print(f"  {bname} → {p['code']} {p['name']}(5日 {p['gain5']:+.1f}%,换手 {_fmt_na(p['turnover'])}%)")
        else:
            print(f"  {bname} → 无合格龙头")


if __name__ == "__main__":
    main()
