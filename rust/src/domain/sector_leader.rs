//! 板块龙头三步漏斗：资金共识 → 板块打分 → 龙头锁定。
//! 移植自 py/fund_sector_leader.py，本文件只含纯计算与 Markdown 渲染，无 IO。
//! 取数编排在 service/sector_leader_service.rs。

use std::collections::{HashMap, HashSet};
use serde::{Deserialize, Serialize};

// ── 漏斗默认参数（与 Python 脚本一致）────────────────────────────────
pub const MIN_NET_YI: f64 = 10.0;
pub const KEEP_BOARDS: usize = 5;
pub const MAX_PICKS: usize = 3;
pub const SCORE_GATE: i32 = 4;
pub const GAIN5_LO: f64 = 20.0;
pub const GAIN5_HI: f64 = 70.0;
pub const TURNOVER_LO: f64 = 5.0;
pub const TURNOVER_HI: f64 = 15.0;
pub const POS_DAYS_MIN: i32 = 3;
pub const UNLOCK_RATIO_MAX: f64 = 5.0;
pub const POOL_CAP_PER_BOARD: usize = 12;

// ── 数据模型 ─────────────────────────────────────────────────────────

/// 板块资金流行（Layer 1 输入 / 候选输出）
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BoardFundRow {
    pub btype: String,        // "行业" / "概念"
    pub code: String,
    pub name: String,
    pub chg: f64,             // 板块涨跌幅 %
    pub net1: f64,            // 今日主力净额（元）
    pub net5: Option<f64>,    // 5 日主力净额（元）
    pub net10: Option<f64>,   // 10 日主力净额（元）
    pub leader: String,       // 领涨股名称
    pub leader_code: Option<String>,
    pub src: String,          // em / ths
    pub margin_ok: Option<bool>,
    pub why: String,          // 淘汰原因
}

/// 强势股池成员（涨停/炸板/昨涨停/涨停题材/领涨股通用）
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Member {
    pub code: String,
    pub name: String,
    pub is_zt: bool,
    pub limit_days: i32,
    pub industry: String,     // 行业字段（四池自带）
    pub reason: String,       // 题材归因（同花顺涨停揭秘，+ 号组合）
    pub roles: Vec<String>,
}

/// 个股批量快照
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StockSnap {
    pub name: String,
    pub price: f64,
    pub pct: f64,
    pub turnover: Option<f64>,
    pub float_mv_yi: Option<f64>,
    pub main_net: Option<f64>,
}

/// 个股主力资金流统计
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StockFlow {
    pub pos_days: i32,
    pub last: f64,
    pub sum: f64,
}

/// 板块打分结果
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BoardScore {
    pub cap: i32,
    pub ech: i32,
    pub rs: i32,
    pub total: i32,
    pub zt_n: usize,
    pub max_h: i32,
    pub rs_gap: f64,
    pub notes: Vec<String>,
    pub kept: bool,
    pub why: String,
}

/// 龙头候选行
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LeaderRow {
    pub code: String,
    pub name: String,
    pub roles: String,
    pub limit_days: i32,
    pub gain5: Option<f64>,
    pub turnover: Option<f64>,
    pub pct: f64,
    pub float_mv_yi: Option<f64>,
    pub main_net_today: Option<f64>,
    pub pos5: Option<i32>,
    pub flow_last: Option<f64>,
    pub reason: Vec<String>,
    pub pass: bool,
    pub margin_ok: Option<bool>,
}

/// 单个板块的龙头筛选结果
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BoardPick {
    pub board: BoardFundRow,
    pub rows: Vec<LeaderRow>,
    pub pick: Option<LeaderRow>,
    pub emotion: Option<LeaderRow>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct IndQuote {
    pub label: String,
    pub price: f64,
    pub pct: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SentimentInfo {
    pub zt_count: usize,
    pub zb_count: usize,
    pub break_rate: f64,
    pub max_height: i32,
    pub ladder: Vec<(i32, usize)>,
}

/// 一份完整板块龙头筛选所需的全部数据快照
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SectorLeaderData {
    pub date: String,
    pub pool_date: String,
    pub indices: Vec<IndQuote>,
    pub sentiment: SentimentInfo,
    /// (沪股通净额亿元, 深股通净额亿元)
    pub hsgt: Option<(Option<f64>, Option<f64>)>,
    /// (日期, 两融余额亿, 环比亿)
    pub margin: Option<(String, f64, f64)>,
    pub cand_boards: Vec<BoardFundRow>,
    pub dropped_l1: Vec<BoardFundRow>,
    pub ths_src: bool,
    pub scores: Vec<(String, BoardScore)>,
    pub picks: Vec<(String, BoardPick)>,
    pub news: Vec<(String, String)>,
}

// ── 纯计算函数 ───────────────────────────────────────────────────────

/// 近 n 日涨幅(%): close[last]/close[last-n]-1。数据不足返回 None。
pub fn gain_over_days(bars: &[(String, f64, f64)], n: usize) -> Option<f64> {
    if bars.len() < n + 1 {
        return None;
    }
    let base = bars[bars.len() - 1 - n].1;
    if base <= 0.0 {
        return None;
    }
    Some(((bars[bars.len() - 1].1 / base - 1.0) * 100.0 * 100.0).round() / 100.0)
}

/// Layer 1：从行业+概念资金流中选候选板块（≤keep）。
/// 当日主力净流入 ≥ min_net_yi 亿；东财模式加验 5 日净额 > 0（剔除单日脉冲）。
pub fn select_candidate_boards(
    ind_rows: &[BoardFundRow],
    gn_rows: &[BoardFundRow],
    min_net_yi: f64,
    keep: usize,
) -> Vec<BoardFundRow> {
    let mut cands: Vec<BoardFundRow> = Vec::new();
    for (typ, rows) in [("行业", ind_rows), ("概念", gn_rows)] {
        for r in rows {
            if r.net1 < min_net_yi * 1e8 {
                continue;
            }
            if let Some(n5) = r.net5 {
                if n5 <= 0.0 {
                    continue;
                }
            }
            let mut c = r.clone();
            c.btype = typ.to_string();
            cands.push(c);
        }
    }
    cands.sort_by(|a, b| b.net1.partial_cmp(&a.net1).unwrap_or(std::cmp::Ordering::Equal));

    let has_ind = cands.iter().any(|c| c.btype == "行业");
    let has_gn = cands.iter().any(|c| c.btype == "概念");
    let mut picked: Vec<BoardFundRow> = Vec::new();
    let mut ind_n = 0usize;
    let mut gn_n = 0usize;
    for c in cands {
        // 各类型保底 1 席，避免概念全淹掉行业
        if c.btype == "行业" && ind_n >= keep.saturating_sub(1) && has_gn && gn_n == 0 {
            continue;
        }
        if c.btype == "概念" && gn_n >= keep.saturating_sub(1) && has_ind && ind_n == 0 {
            continue;
        }
        if c.btype == "行业" {
            ind_n += 1;
        } else {
            gn_n += 1;
        }
        picked.push(c);
        if picked.len() >= keep {
            break;
        }
    }
    picked
}

fn add_member(
    members: &mut HashMap<String, Member>,
    code: &str,
    name: &str,
    is_zt: bool,
    ld: i32,
    role: &str,
) {
    if code.is_empty() {
        return;
    }
    let m = members.entry(code.to_string()).or_insert_with(|| Member {
        code: code.to_string(),
        name: name.to_string(),
        ..Default::default()
    });
    if is_zt {
        m.is_zt = true;
        m.limit_days = m.limit_days.max(ld);
    }
    if !role.is_empty() && !m.roles.iter().any(|r| r == role) {
        m.roles.push(role.to_string());
    }
}

/// 把强势股池匹配到板块（强势股口径，见脚本头注记）。
pub fn board_members(
    board: &BoardFundRow,
    zt: &[Member],
    zb: &[Member],
    yzt: &[Member],
    ths_lu: &[Member],
) -> HashMap<String, Member> {
    let bname = &board.name;
    let mut members: HashMap<String, Member> = HashMap::new();
    // 行业板：涨停/炸板/昨涨停池 industry 精确匹配
    for (pool, is_zt, role) in [(zt, true, "涨停"), (zb, false, "炸板"), (yzt, false, "昨涨停")] {
        for s in pool {
            let hit = board.btype == "行业" && s.industry == *bname;
            if hit {
                add_member(&mut members, &s.code, &s.name, is_zt, s.limit_days, role);
            }
        }
    }
    // 题材归因：题材名与板块名互相包含（行业/概念通用）
    for s in ths_lu {
        for token in s.reason.split('+') {
            let t = token.trim();
            if !t.is_empty() && (bname.contains(t) || t.contains(bname)) {
                add_member(&mut members, &s.code, &s.name, true, s.limit_days.max(1), "涨停题材");
                break;
            }
        }
    }
    // 领涨股补位
    if let Some(lc) = &board.leader_code {
        let c6 = lc.replace("sh", "").replace("sz", "");
        add_member(&mut members, &c6, &board.leader, false, 0, "领涨股");
    }
    members
}

/// Layer 2 板块打分：容量/梯队/相对强度 各 0–2 分。逻辑硬度人工，不打分。
pub fn score_board(
    board: &BoardFundRow,
    members: &HashMap<String, Member>,
    snap: &HashMap<String, StockSnap>,
    sh_pct: f64,
) -> BoardScore {
    let mut notes: Vec<String> = Vec::new();
    // 容量：候选股流通市值中位数（亿）
    let mut mvs: Vec<f64> = members
        .keys()
        .filter_map(|c| snap.get(c).and_then(|s| s.float_mv_yi))
        .collect();
    mvs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let cap = if !mvs.is_empty() {
        let med = mvs[mvs.len() / 2];
        notes.push(format!("候选股流通市值中位≈{:.0}亿", med));
        if med >= 300.0 { 2 } else if med >= 50.0 { 1 } else { 0 }
    } else {
        notes.push("流通市值缺失,容量按 0 计".to_string());
        0
    };
    // 梯队：板块内涨停家数 + 最高连板
    let zt_members: Vec<&Member> = members.values().filter(|m| m.is_zt).collect();
    let zt_n = zt_members.len();
    let max_h = zt_members.iter().map(|m| m.limit_days).max().unwrap_or(0);
    let ech = if zt_n >= 3 && max_h >= 2 { 2 } else if zt_n >= 2 { 1 } else { 0 };
    // 相对强度：板块涨幅 − 上证涨幅
    let rs_gap = board.chg - sh_pct;
    let rs = if rs_gap > 1.5 { 2 } else if rs_gap >= -0.5 { 1 } else { 0 };
    let total = cap + ech + rs;
    if zt_n == 0 {
        notes.push("板块内无涨停(梯队弱)".to_string());
    }
    BoardScore {
        cap, ech, rs, total, zt_n, max_h,
        rs_gap: (rs_gap * 100.0).round() / 100.0,
        notes, kept: false, why: String::new(),
    }
}

/// Layer 3 龙头锁定：硬性过滤 + 板块内 5 日涨幅升序取首只。
#[allow(clippy::too_many_arguments)]
pub fn pick_leaders(
    kept: &[BoardFundRow],
    members_by_board: &HashMap<String, HashMap<String, Member>>,
    snap: &HashMap<String, StockSnap>,
    flows: &HashMap<String, StockFlow>,
    gain5_map: &HashMap<String, Option<f64>>,
    reduce_set: &HashSet<String>,
    unlock: &HashMap<String, f64>,
    zt_turnover: &HashMap<String, f64>,
) -> Vec<(String, BoardPick)> {
    let mut results: Vec<(String, BoardPick)> = Vec::new();
    for board in kept {
        let bname = board.name.clone();
        let members = match members_by_board.get(&bname) {
            Some(m) => m,
            None => continue,
        };
        let mut rows: Vec<LeaderRow> = Vec::new();
        for (code, m) in members {
            let s = snap.get(code);
            let mut turnover = s.and_then(|x| x.turnover);
            if turnover.is_none() && m.is_zt {
                if let Some(t) = zt_turnover.get(code) {
                    turnover = Some(*t);
                }
            }
            let flow = flows.get(code);
            let mut roles: Vec<String> = m.roles.clone();
            roles.sort();
            let mut row = LeaderRow {
                code: code.clone(),
                name: if !m.name.is_empty() {
                    m.name.clone()
                } else {
                    s.map(|x| x.name.clone()).unwrap_or_default()
                },
                roles: if roles.is_empty() { "—".to_string() } else { roles.join("/") },
                limit_days: m.limit_days,
                gain5: gain5_map.get(code).cloned().flatten(),
                turnover,
                pct: s.map(|x| x.pct).unwrap_or(0.0),
                float_mv_yi: s.and_then(|x| x.float_mv_yi),
                main_net_today: s.and_then(|x| x.main_net),
                pos5: flow.map(|f| f.pos_days),
                flow_last: flow.map(|f| f.last),
                reason: Vec::new(),
                pass: false,
                margin_ok: None,
            };
            // ── 硬性过滤（一票否决）──
            let nm = row.name.to_uppercase();
            if nm.contains("ST") || row.name.contains('退') {
                row.reason.push("ST/退市风险".to_string());
            }
            match row.gain5 {
                None => row.reason.push("5日涨幅数据不足".to_string()),
                Some(g) if g < GAIN5_LO => row.reason.push(format!("未启动(5日涨幅{:.1}%<{:.0}%)", g, GAIN5_LO)),
                Some(g) if g > GAIN5_HI => row.reason.push(format!("接近尾声(5日涨幅{:.1}%>{:.0}%)", g, GAIN5_HI)),
                _ => {}
            }
            match turnover {
                None => row.reason.push("换手未验证".to_string()),
                Some(t) if !(TURNOVER_LO..=TURNOVER_HI).contains(&t) => {
                    row.reason.push(format!("换手{:.1}%越界({:.0}-{:.0}%)", t, TURNOVER_LO, TURNOVER_HI));
                }
                _ => {}
            }
            match row.pos5 {
                None => row.reason.push("资金流未验证".to_string()),
                Some(p) if p < POS_DAYS_MIN => {
                    row.reason.push(format!("近5日主力净流入仅{}天(<{})", p, POS_DAYS_MIN));
                }
                _ => {}
            }
            if reduce_set.contains(code) {
                row.reason.push("近5日有减持公告".to_string());
            }
            if let (Some(cap), Some(fmv)) = (unlock.get(code), row.float_mv_yi) {
                if fmv > 0.0 {
                    let ratio = cap / fmv * 100.0;
                    if ratio > UNLOCK_RATIO_MAX {
                        row.reason.push(format!("90天内解禁≈{:.1}亿(占流通{:.1}%)", cap, ratio));
                    }
                }
            }
            row.pass = row.reason.is_empty();
            rows.push(row);
        }
        // 板块内：合格者按 5 日涨幅升序取首只（涨幅最小者位置最安全）
        let mut passed: Vec<&LeaderRow> = rows.iter().filter(|r| r.pass).collect();
        passed.sort_by(|a, b| match (a.gain5, b.gain5) {
            (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        });
        let pick = passed.first().map(|r| (*r).clone());
        // 情绪龙头：板块最高连板（通常涨幅越界，仅供参考）
        let emotion = rows.iter().max_by(|a, b| {
            let ka = (a.limit_days, a.gain5.unwrap_or(0.0));
            let kb = (b.limit_days, b.gain5.unwrap_or(0.0));
            ka.partial_cmp(&kb).unwrap_or(std::cmp::Ordering::Equal)
        }).cloned();
        results.push((bname, BoardPick { board: board.clone(), rows, pick, emotion }));
    }
    results
}

// ── 格式化辅助 ───────────────────────────────────────────────────────
fn fmt_net(v: Option<f64>) -> String {
    match v { Some(x) => format!("{:+.1}", x / 1e8), None => "—".to_string() }
}
fn fmt_yi(v: Option<f64>) -> String {
    match v { Some(x) => format!("{:+.1}", x), None => "—".to_string() }
}
fn fmt_na(v: Option<f64>) -> String {
    match v { Some(x) => format!("{:.1}", x), None => "—".to_string() }
}

/// 拼装 Markdown 报告（与复盘/早盘同风格：固定章节 + 口径声明 + 免责声明）。
pub fn render_sector_leader(data: &SectorLeaderData) -> String {
    let mut l: Vec<String> = Vec::new();
    l.push(format!("# A股资金→板块→龙头 候选报告({})", data.date));
    l.push(String::new());
    l.push(format!(
        "> 四池口径日 {} · 板块资金流源:{} · 行情/资金流为最新快照,不随日期回溯",
        data.pool_date,
        if data.ths_src { "同花顺备源" } else { "东财" }
    ));
    l.push(String::new());
    l.push("**口径声明**:候选池=强势股口径(涨停/炸板/昨涨停/涨停题材/领涨股),非全板块成员;「逻辑硬度」不自动打分(人工确认);「亏损」筛查未验证;北向仅整体口径(个股/行业持股明细 2024-08 起停止披露)。".to_string());
    l.push(String::new());

    // 一、盘面环境
    l.push("## 一、盘面环境".to_string());
    l.push(String::new());
    if !data.indices.is_empty() {
        l.push("| 指数 | 最新 | 涨跌幅 |".to_string());
        l.push("|---|---|---|".to_string());
        for q in &data.indices {
            l.push(format!("| {} | {:.2} | {:+.2}% |", q.label, q.price, q.pct));
        }
    }
    let s = &data.sentiment;
    if s.zt_count + s.zb_count > 0 {
        let ladder_txt: Vec<String> = s.ladder.iter()
            .filter(|(k, _)| *k > 0)
            .map(|(k, v)| format!("{}板×{}", k, v))
            .collect();
        let ladder_txt = if ladder_txt.is_empty() { "—".to_string() } else { ladder_txt.join("、") };
        l.push(format!(
            "- 涨停 {} 家 / 炸板 {} 家,炸板率 {:.1}%,最高 {} 板(梯队:{})",
            s.zt_count, s.zb_count, s.break_rate, s.max_height, ladder_txt
        ));
    }
    if let Some((h, sg)) = data.hsgt {
        if h.is_some() || sg.is_some() {
            l.push(format!("- 北向(整体口径):沪股通 {} 亿,深股通 {} 亿", fmt_yi(h), fmt_yi(sg)));
        }
    }
    if let Some((d, bal, chg)) = &data.margin {
        l.push(format!("- 两融余额 {:.0} 亿({},环比 {:+.1} 亿)", bal, d, chg));
    }
    l.push(String::new());

    // 二、Layer 1 资金共识
    l.push(format!("## 二、Layer 1 资金共识(净流入 ≥{:.0} 亿)", MIN_NET_YI));
    l.push(String::new());
    l.push("| 板块 | 类型 | 今日净额(亿) | 5日净额(亿) | 10日净额(亿) | 今日涨幅 | 领涨股 | 备注 |".to_string());
    l.push("|---|---|---|---|---|---|---|---|".to_string());
    if data.cand_boards.is_empty() {
        l.push(format!("| — | — | — | — | — | — | — | 无板块当日主力净流入 ≥{:.0} 亿,资金观望,漏斗终止 |", MIN_NET_YI));
    }
    for b in &data.cand_boards {
        let mg = match b.margin_ok {
            Some(true) => "领涨股两融✓",
            Some(false) => "领涨股两融✗",
            None => "两融未验证",
        };
        l.push(format!(
            "| {} | {} | {} | {} | {} | {:+.2}% | {} | {} · {} |",
            b.name, b.btype, fmt_net(Some(b.net1)), fmt_net(b.net5), fmt_net(b.net10),
            b.chg, if b.leader.is_empty() { "—".to_string() } else { b.leader.clone() },
            if b.src == "ths" { "同花顺备源" } else { "东财" }, mg
        ));
    }
    for d in data.dropped_l1.iter().take(5) {
        l.push(format!(
            "| {} | {} | {} | {} | {} | {:+.2}% | {} | 淘汰:{} |",
            d.name, d.btype, fmt_net(Some(d.net1)), fmt_net(d.net5), fmt_net(d.net10),
            d.chg, if d.leader.is_empty() { "—".to_string() } else { d.leader.clone() }, d.why
        ));
    }
    l.push(String::new());
    if data.ths_src {
        l.push("> ⚠️ 东财 clist 失联,板块资金流为同花顺备源(**仅今日净额**,样本内口径);5日/10日共识证据由候选股个股级资金流代理(见 Layer 3「近5日净流入天数」列)。".to_string());
        l.push(String::new());
    }

    // 三、Layer 2 板块打分
    l.push("## 三、Layer 2 板块打分(容量/梯队/相对强度,各 0–2 分;逻辑硬度人工)".to_string());
    l.push(String::new());
    l.push("| 板块 | 容量 | 梯队 | 相对强度 | 合计 | 逻辑硬度 | 去留 |".to_string());
    l.push("|---|---|---|---|---|---|---|".to_string());
    for (bname, sc) in &data.scores {
        let verdict = if sc.kept { "✅ 保留" } else { "❌ 淘汰" };
        l.push(format!(
            "| {} | {} | {}({}家涨停/最高{}板) | {}(差{:+.1}pct) | {}/6 | 人工 | {}{} |",
            bname, sc.cap, sc.ech, sc.zt_n, sc.max_h, sc.rs, sc.rs_gap, sc.total, verdict,
            if sc.why.is_empty() { String::new() } else { format!("·{}", sc.why) }
        ));
    }
    l.push(String::new());
    for (bname, sc) in &data.scores {
        if !sc.notes.is_empty() {
            l.push(format!("- {}:{}", bname, sc.notes.join(";")));
        }
    }
    if data.scores.iter().any(|(_, sc)| !sc.notes.is_empty()) {
        l.push(String::new());
    }

    // 四、Layer 3 龙头锁定
    l.push("## 四、Layer 3 龙头锁定".to_string());
    l.push(String::new());
    l.push(format!(
        "硬性过滤:5日涨幅 {:.0}–{:.0}% · 换手 {:.0}–{:.0}% · 近5日主力净流入 ≥{} 天 · 剔除 ST/近5日减持/90天解禁>流通{:.0}%(亏损未验证)",
        GAIN5_LO, GAIN5_HI, TURNOVER_LO, TURNOVER_HI, POS_DAYS_MIN, UNLOCK_RATIO_MAX
    ));
    l.push(String::new());
    if data.picks.is_empty() {
        l.push("**Layer 2 无板块达标,未进入个股筛选。**".to_string());
        l.push(String::new());
    }
    let mut has_pick = false;
    for (bname, res) in &data.picks {
        match &res.pick {
            None => {
                l.push(format!("**{}**:候选 {} 只,无一通过硬性过滤 → 该板块暂无合格龙头,不给次优凑数。", bname, res.rows.len()));
            }
            Some(p) => {
                has_pick = true;
                let flow_txt = match p.pos5 { Some(v) => format!("{}/5 天", v), None => "未验证".to_string() };
                let mg_txt = match p.margin_ok {
                    Some(true) => "两融连增✓",
                    Some(false) => "两融未连增✗",
                    None => "两融未验证",
                };
                l.push(format!("**{} → {} {}**({})", bname, p.code, p.name, p.roles));
                l.push(format!(
                    "- 5日涨幅 {}% · 换手 {}% · 近5日主力净流入 {} · 今日主力净额 {} 亿 · {}",
                    match p.gain5 { Some(g) => format!("{:+.1}", g), None => "—".to_string() },
                    fmt_na(p.turnover), flow_txt, fmt_net(p.main_net_today), mg_txt
                ));
                let others: Vec<&LeaderRow> = res.rows.iter()
                    .filter(|r| r.pass && r.code != p.code).collect();
                if !others.is_empty() {
                    let txt: Vec<String> = others.iter().take(3).map(|r| {
                        format!("{} {}(5日{}%)", r.code, r.name,
                            match r.gain5 { Some(g) => format!("{:+.1}", g), None => "—".to_string() })
                    }).collect();
                    l.push(format!("- 同板块其余合格者:{}", txt.join(", ")));
                }
            }
        }
    }
    if !has_pick && !data.picks.is_empty() {
        l.push("**今日无板块产出合格龙头。**".to_string());
    }
    l.push(String::new());

    // 情绪龙头参考
    let emo_rows: Vec<(&String, &LeaderRow)> = data.picks.iter()
        .filter_map(|(b, r)| r.emotion.as_ref().filter(|e| e.limit_days >= 1).map(|e| (b, e)))
        .collect();
    if !emo_rows.is_empty() {
        l.push("### 情绪龙头参考(板块最高连板,通常 5 日涨幅越界,不构成候选)".to_string());
        l.push(String::new());
        l.push("| 板块 | 代码 | 名称 | 连板 | 5日涨幅 | 换手% |".to_string());
        l.push("|---|---|---|---|---|---|".to_string());
        for (bname, r) in emo_rows {
            let ld = if r.limit_days == r.limit_days as i32 { format!("{}", r.limit_days) } else { format!("{}", r.limit_days) };
            l.push(format!("| {} | {} | {} | {} | {} | {} |",
                bname, r.code, r.name, ld, fmt_na(r.gain5), fmt_na(r.turnover)));
        }
        l.push(String::new());
    }

    // 落选明细
    l.push("### 落选明细(淘汰原因)".to_string());
    l.push(String::new());
    let dropped: Vec<(&String, &LeaderRow)> = data.picks.iter()
        .flat_map(|(b, r)| r.rows.iter().filter(|row| !row.pass).map(move |row| (b, row)))
        .collect();
    if dropped.is_empty() {
        l.push("无(Layer 2 未保留板块,或保留板块候选全部合格)。".to_string());
    } else {
        l.push("| 板块 | 代码 | 名称 | 5日涨幅 | 换手% | 近5日净流入天数 | 淘汰原因 |".to_string());
        l.push("|---|---|---|---|---|---|---|".to_string());
        for (bname, r) in dropped {
            l.push(format!("| {} | {} | {} | {} | {} | {} | {} |",
                bname, r.code, r.name, fmt_na(r.gain5), fmt_na(r.turnover),
                match r.pos5 { Some(v) => format!("{}", v), None => "未验证".to_string() },
                r.reason.join("、")));
        }
    }
    l.push(String::new());

    // 五、催化参考
    l.push("## 五、催化参考(财联社快讯,逻辑硬度人工确认用)".to_string());
    l.push(String::new());
    for (time, title) in data.news.iter().take(10) {
        let title = title.trim();
        if !title.is_empty() {
            l.push(format!("- {} {}", time, title));
        }
    }
    if data.news.is_empty() {
        l.push("- (快讯获取失败)".to_string());
    }
    l.push(String::new());

    // 风险提示与免责声明
    l.push("## 风险提示".to_string());
    l.push(String::new());
    let sh_pct = data.indices.iter().find(|q| q.label == "上证指数").map(|q| q.pct).unwrap_or(0.0);
    if sh_pct <= -2.0 {
        l.push(format!("- **大盘系统性风险:上证今日 {:+.2}%(跌 ≥2%),优先降仓,候选仅作跟踪参考。**", sh_pct));
    }
    if s.break_rate >= 40.0 {
        l.push(format!("- 打板情绪转弱:炸板率 {:.1}%(≥40%),分歧加剧,追高风险高。", s.break_rate));
    }
    if data.ths_src {
        l.push("- 东财板块资金流失联,备源样本内口径可能与全量口径有偏差。".to_string());
    }
    l.push("- 漏斗为量化初筛:龙头候选未必是最终赢家,介入请结合介入条件(首次分歧抗跌+资金回流)与失败信号(龙头破位/板块跌破关键均线/资金连续流出/炸板率骤升)。".to_string());
    l.push("- 单票与单板块设仓位上限,不鼓励杠杆重仓。".to_string());
    l.push(String::new());
    l.push("---".to_string());
    l.push(String::new());
    l.push("**免责声明:以上为量化筛选结果与方法框架,非投资建议,决策与风险由使用者自担。**".to_string());
    l.push(String::new());

    l.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bars(vals: &[f64]) -> Vec<(String, f64, f64)> {
        vals.iter().enumerate().map(|(i, v)| (format!("d{}", i), *v, 100.0)).collect()
    }

    #[test]
    fn test_gain_over_days() {
        let b = bars(&[10.0, 11.0, 12.0, 12.6]);
        assert_eq!(gain_over_days(&b, 3), Some(26.0)); // 12.6/10-1
        assert_eq!(gain_over_days(&bars(&[10.0]), 5), None);
    }

    #[test]
    fn test_select_candidate_boards() {
        let mut a = BoardFundRow { name: "A".into(), net1: 20.0 * 1e8, net5: Some(1.0), ..Default::default() };
        // 单日脉冲：5 日净额为负
        let mut pulse = BoardFundRow { name: "P".into(), net1: 30.0 * 1e8, net5: Some(-1.0), ..Default::default() };
        let small = BoardFundRow { name: "S".into(), net1: 5.0 * 1e8, net5: Some(1.0), ..Default::default() };
        a.btype = "行业".into();
        pulse.btype = "概念".into();
        let picked = select_candidate_boards(&[a.clone(), pulse.clone()], &[small.clone()], MIN_NET_YI, 5);
        // a 入选；pulse 因 5 日净额≤0 被剔除；small 因今日净额<10 亿被剔除
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].name, "A");
    }

    #[test]
    fn test_pick_leaders_filter() {
        let mut board = BoardFundRow { name: "测试板块".into(), ..Default::default() };
        board.btype = "行业".into();
        let mut members: HashMap<String, HashMap<String, Member>> = HashMap::new();
        let mut m = HashMap::new();
        m.insert("000001".into(), Member {
            code: "000001".into(), name: "合格股".into(), roles: vec!["涨停".into()],
            ..Default::default()
        });
        m.insert("000002".into(), Member {
            code: "000002".into(), name: "ST风险股".into(), roles: vec!["涨停".into()],
            ..Default::default()
        });
        members.insert("测试板块".into(), m);
        let mut snap: HashMap<String, StockSnap> = HashMap::new();
        snap.insert("000001".into(), StockSnap {
            turnover: Some(8.0), float_mv_yi: Some(100.0), ..Default::default()
        });
        let mut flows: HashMap<String, StockFlow> = HashMap::new();
        flows.insert("000001".into(), StockFlow { pos_days: 4, ..Default::default() });
        let mut gain5: HashMap<String, Option<f64>> = HashMap::new();
        gain5.insert("000001".into(), Some(30.0));
        gain5.insert("000002".into(), Some(30.0));
        let kept = vec![board];
        let picks = pick_leaders(&kept, &members, &snap, &flows, &gain5,
            &HashSet::new(), &HashMap::new(), &HashMap::new());
        assert_eq!(picks.len(), 1);
        let res = &picks[0].1;
        assert_eq!(res.rows.len(), 2);
        assert!(res.rows.iter().find(|r| r.code == "000001").unwrap().pass);
        assert!(!res.rows.iter().find(|r| r.code == "000002").unwrap().pass);
        assert_eq!(res.pick.as_ref().unwrap().code, "000001");
    }
}
