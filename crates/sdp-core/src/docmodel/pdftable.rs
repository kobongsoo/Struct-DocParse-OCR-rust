//------------------------------------------------------------------
// PDF 테두리 표 검출 — 선 격자 → 셀 (Python docmodel/pdftable.py 와 같은 규칙)
//=> PDF 에는 '표'라는 표시가 없다. 대신 표 테두리는 가로·세로 선(경로 객체)으로 그려져 있다.
//   선과 글자 위치는 pdfium.rs 가 읽어 오고, 여기서는 그 좌표만으로 표를 만든다.
//    1) 얇고 긴 경로는 선, 사각형은 네 변을 선으로 모은다(pdfium.rs::page_segments)
//    2) 서로 닿는 선끼리 묶어 표 후보로 만든다(가로 2개·세로 2개 이상) — components
//    3) 선 좌표로 격자를 만들고, 경계선이 없는 칸끼리는 병합 셀로 묶는다 — build
//    4) 글자를 셀에 넣는다 — 가로는 글자 상자 중심, 세로는 기준선
//    5) 장식 상자·글 상자·목차 상자처럼 표가 아닌 것을 거른다 — looks_like_table
//   테두리 없는 표는 찾지 않는다 — 기존처럼 줄 단위 본문으로 남는다.
//   실측: report/PDF파서_비교_OpenDataLoader_20261111.html §7
//------------------------------------------------------------------

use std::collections::{BTreeSet, HashMap, HashSet};

use once_cell::sync::Lazy;
use regex::Regex;

use crate::pyutil;

pub const TOL: f64 = 2.0; // 같은 선·같은 좌표로 보는 차이(pt)
pub const THIN: f64 = 2.5; // 이보다 얇으면 선
pub const MIN_SEG: f64 = 3.0; // 이보다 짧은 선은 무시(글자 장식·밑줄 조각)
pub const MAX_PATHS: usize = 5000; // [bong][2026-12-02] 점선 잇기 뒤 선(가로 + 세로)이 이보다 많으면 그림 쪽으로 보고 건너뜀(속도 방어)
pub const RAW_MAX_PATHS: usize = 50000; // [bong][2026-12-02] 원본 경로 상한 — 점선 통계표는 점 조각만 5천~7천 개(설계서 6D)
pub const DOT_JOIN_MAX_GAP: f64 = 6.0;  // [bong][2026-12-02] 점 조각 사이 틈이 이보다 크면 잇지 않는다
pub const DOT_JOIN_MIN_GAP: f64 = 2.0;  // 틈 허용치 하한(길이 0 인 점도 이어지게)
pub const DOT_JOIN_GAP_RATIO: f64 = 3.0; // 틈 허용치 = 조각 길이 × 이 배(하한 · 상한 사이)
pub const DOT_LINE_MIN: f64 = 20.0;     // 이은 점선이 이보다 짧으면 버린다(글자 장식 · 점 몇 개)
const DOT_ALIGN_TOL: f64 = 0.6;         // 같은 직선 위로 볼 점 중심 차(pt)
const MIN_REAL_ROWS: usize = 2; // 서로 다른 글이 2칸 이상인 행이 이만큼은 있어야 표
const MIN_REAL_SHARE: f64 = 0.5; // …그리고 그런 행이 전체 행의 이 비율 이상
const MAX_EMPTY_SHARE: f64 = 0.5; // 빈 칸이 이 비율을 넘으면 장식 상자
const MIN_TABLE_CHARS: usize = 10; // 표 전체 글자가 이보다 적으면 표지 장식
const MAX_ONE_CELL: f64 = 0.7; // 한 셀 글자가 전체의 이 비율을 넘으면 글 상자
const MAX_MEDIAN_CELL: usize = 200; // 셀 글자 수 중앙값이 이보다 길면 2단 편집 상자
const MAX_BREAK_SHARE: f64 = 0.3; // 셀 안 줄바꿈이 글자 수의 이 비율을 넘으면 세로 글씨
const MAX_EXPAND: f64 = 2.5;
const MIN_CELL_GAP: f64 = 7.0; // [bong][2026-12-02] 이보다 가까운 이웃 경계는(사이에 글자 없으면) 한 경계 — 칸 배경 채움이 테두리에서 안쪽으로 들어가 생긴 가짜 경계
const HEADER_MAX_CHARS: usize = 40; // [bong][2026-12-02] 짧은 머리 행으로 볼 칸 글 길이 상한
const FORM_MIN_ROWS: usize = 3; // [bong][2026-12-02] 기입식 격자 표(빈 칸 많음)로 받으려면 행이 이만큼 이상
const FORM_FIRST_COL: f64 = 0.8; // …그리고 첫 열이 이 비율 이상 차 있어야 // 병합 셀을 펼친 글이 원래 글의 이 배를 넘으면 레이아웃 격자

static LEADER: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?:\.{3,}|·{3,}|…{2,}|-{4,})\s*\d{0,4}").unwrap());

// 선 하나 — (좌표, 시작, 끝). 가로선은 (y, x0, x1), 세로선은 (x, y0, y1). PDF 좌표(y 는 위로 증가)
pub type Seg = (f64, f64, f64);

//------------------------------------------------------------------
// 글자 하나의 위치
// -필드: ch  = 글자
// -필드: cx  = 글자 상자 가로 중심
// -필드: y   = 기준선(쉼표처럼 낮은 글자도 같은 줄로)
// -필드: pos = 쪽 글(get_text_range) 안의 글자 위치
// -필드: x0, x1 = [bong][2026-12-02] 글자 상자 왼쪽 · 오른쪽
//------------------------------------------------------------------
pub struct CharPos {
    pub ch: char,
    pub cx: f64,
    pub y: f64,
    pub pos: usize,
    pub x0: f64, // [bong][2026-12-02] 글자 상자 왼쪽 · 오른쪽 — 선 없는 표의 낱말 덩어리 · 칸 사이 틈 재기용(다시 만든 공백은 cx)
    pub x1: f64,
}

//------------------------------------------------------------------
// 찾은 표 하나
// -필드: rows = 행 × 칸 글자(병합 셀은 펼쳐 같은 글자로 채움)
// -필드: bbox = (x0, y0, x1, y1)
// -필드: used = 셀에 들어간 글자 위치(쪽 글 기준) — 본문 줄에서 뺄 글자
// -필드: regular = [bong][2026-12-02] 병합 셀이 하나도 없는 격자인지
//------------------------------------------------------------------
pub struct Table {
    pub rows: Vec<Vec<String>>,
    pub bbox: (f64, f64, f64, f64),
    pub used: BTreeSet<usize>,
    pub regular: bool, // [bong][2026-12-02] 병합 셀 없이 모든 칸 경계가 선으로 그어진 격자 — 빈 칸 많은 기입식 표 판정용
}

//------------------------------------------------------------------
// 가까운 좌표끼리 하나로
//=> 선 두께·그리기 오차로 같은 경계가 1~2pt 씩 어긋난다. TOL 안의 값은 평균 하나로 친다.
// -in: vals = 좌표 목록
// -out: 오름차순 대표 좌표
//------------------------------------------------------------------
fn cluster(vals: &[f64]) -> Vec<f64> {
    let mut v = vals.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut groups: Vec<Vec<f64>> = vec![];
    for x in v {
        match groups.last_mut() {
            // 바로 앞 값과 TOL 안이면 같은 무리
            Some(g) if x - g[g.len() - 1] <= TOL => g.push(x),
            _ => groups.push(vec![x]),
        }
    }
    // 파이썬 sum(g)/len(g) 와 같은 순서로 더한다(소수 오차까지 같게)
    groups.iter().map(|g| g.iter().fold(0.0, |s, x| s + x) / g.len() as f64).collect()
}

// 합집합-찾기의 대표 찾기
fn find(par: &mut [usize], mut a: usize) -> usize {
    while par[a] != a {
        par[a] = par[par[a]];
        a = par[a];
    }
    a
}

//------------------------------------------------------------------
// 서로 닿는 선끼리 표 후보로 묶기
//=> 가로선과 세로선이 (오차 안에서) 교차하거나 맞닿으면 같은 표다.
// -in: h = 가로선 목록 / v = 세로선 목록
// -out: [(가로선들, 세로선들)] — 각 2개 이상인 묶음만, 첫 선이 나온 순서
//------------------------------------------------------------------
pub fn components(h: &[Seg], v: &[Seg]) -> Vec<(Vec<Seg>, Vec<Seg>)> {
    let n = h.len() + v.len();
    let mut par: Vec<usize> = (0..n).collect();
    for (i, &(y, x0, x1)) in h.iter().enumerate() {
        for (j, &(x, y0, y1)) in v.iter().enumerate() {
            if x0 - TOL <= x && x <= x1 + TOL && y0 - TOL <= y && y <= y1 + TOL {
                let a = find(&mut par, i);
                let b = find(&mut par, h.len() + j);
                par[a] = b;
            }
        }
    }
    // 대표별 묶음 — 파이썬 dict 처럼 처음 나온 순서를 지킨다
    let mut order: Vec<Vec<usize>> = vec![];
    let mut slot: HashMap<usize, usize> = HashMap::new();
    for i in 0..n {
        let r = find(&mut par, i);
        let k = *slot.entry(r).or_insert_with(|| {
            order.push(vec![]);
            order.len() - 1
        });
        order[k].push(i);
    }
    let mut out = vec![];
    for idx in order {
        let hh: Vec<Seg> = idx.iter().filter(|&&i| i < h.len()).map(|&i| h[i]).collect();
        let vv: Vec<Seg> = idx.iter().filter(|&&i| i >= h.len()).map(|&i| v[i - h.len()]).collect();
        if hh.len() >= 2 && vv.len() >= 2 {
            out.push((hh, vv));
        }
    }
    out
}

//------------------------------------------------------------------
// 경계선이 있나 — 칸 경계 위치에 그 칸의 가운데를 지나는 선이 있으면 경계, 없으면 병합 셀
// -in: segs = 같은 방향 선 / at = 경계 좌표 / a, b = 칸의 시작·끝(반대 축)
//------------------------------------------------------------------
fn has_line(segs: &[Seg], at: f64, a: f64, b: f64) -> bool {
    let m = (a + b) / 2.0;
    segs.iter().any(|&(s, s0, s1)| (s - at).abs() <= TOL && s0 - TOL <= m && m <= s1 + TOL)
}

//------------------------------------------------------------------
// [bong][2026-12-02] 가까운 경계 묶기
//=> 칸 배경 사각형이 테두리보다 5~6pt 안쪽에 그려지면 그 변이 가짜 경계가 되어 칸이 쪼개지고, 병합 셀로
//   잘못 묶여 같은 글이 되풀이되다 MAX_EXPAND 로 표가 버려졌다(영문 벤치 088). 이웃 경계가 MIN_CELL_GAP
//   보다 가깝고 그 사이에 글자가 없으면 한 경계로 묶는다. 경계선 찾기는 묶인 좌표 어느 것이든 본다.
//
// -in: vals = cluster 결과(오름차순) / glyphs = 글자 좌표(같은 축)
// -out: [(대표 좌표, 묶인 좌표들)] 오름차순
//------------------------------------------------------------------
fn merge_close(vals: &[f64], glyphs: &[f64]) -> Vec<(f64, Vec<f64>)> {
    let mut out: Vec<(f64, Vec<f64>)> = vec![];
    for &x in vals {
        let joins = match out.last() {
            Some((_, members)) => {
                let prev = *members.last().unwrap();
                let close = x - prev < MIN_CELL_GAP;
                let empty_between = !glyphs.iter().any(|g| *g > prev + TOL && *g < x - TOL);
                close && empty_between
            }
            None => false,
        };
        if joins {
            let (rep, members) = out.last_mut().unwrap();
            members.push(x);
            *rep = members.iter().sum::<f64>() / members.len() as f64;
        } else {
            out.push((x, vec![x]));
        }
    }
    out
}

// 묶인 좌표 중 하나라도 경계선이 있으면 경계
fn has_line_any(segs: &[Seg], ats: &[f64], a: f64, b: f64) -> bool {
    ats.iter().any(|at| has_line(segs, *at, a, b))
}

// 병합 셀 대표 찾기(경로 압축 없이 — 묶음만 같으면 결과가 같다)
fn root(par: &[usize], mut a: usize) -> usize {
    while par[a] != a {
        a = par[a];
    }
    a
}

//------------------------------------------------------------------
// 표 후보 하나 → 행렬
//=> 격자를 만들고 병합 셀을 묶은 뒤 글자를 넣는다. 병합 셀은 펼쳐 같은 글자로 채운다.
//    · 위·아래 끝의 전체 폭 한 칸 행(쪽 배경 상자에 딸려 온 제목·문단)은 떼어 본문에 남긴다
//    · 빈 행·열은 지우고, 병합 셀로 똑같이 되풀이되는 이웃 열은 하나로 합친다
//    · 셀 안 줄바꿈이 글자 수의 MAX_BREAK_SHARE 를 넘으면 세로 글씨 장식으로 보고 버린다
//    · 병합 셀을 펼친 글이 원래 글의 MAX_EXPAND 배를 넘으면 쪽 레이아웃 격자로 보고 버린다
// -in: h, v  = 이 표의 가로·세로선
// -in: chars = 쪽 전체 글자 위치
// -out: Some(Table) / 표로 볼 수 없으면 None
//------------------------------------------------------------------
fn build(h: &[Seg], v: &[Seg], chars: &[CharPos]) -> Option<Table> {
    // [bong][2026-12-02] 가까운 경계 묶기 — 경계마다 같은 경계로 볼 좌표들(xg · yg)을 함께 든다
    let raw_ys = cluster(&h.iter().map(|s| s.0).collect::<Vec<_>>());
    let raw_xs = cluster(&v.iter().map(|s| s.0).collect::<Vec<_>>());
    let char_ys: Vec<f64> = chars.iter().map(|c| c.y).collect();
    let char_xs: Vec<f64> = chars.iter().map(|c| c.cx).collect();
    let mut yg = merge_close(&raw_ys, &char_ys);
    yg.reverse(); // 위 → 아래
    let xg = merge_close(&raw_xs, &char_xs); // 왼쪽 → 오른쪽
    let ys: Vec<f64> = yg.iter().map(|g| g.0).collect();
    let xs: Vec<f64> = xg.iter().map(|g| g.0).collect();
    if ys.len() < 2 || xs.len() < 3 {
        return None;
    }
    let (nr, nc) = (ys.len() - 1, xs.len() - 1);
    let id = |r: usize, c: usize| r * nc + c;
    let mut par: Vec<usize> = (0..nr * nc).collect();
    for r in 0..nr {
        for c in 0..nc {
            // 오른쪽 경계선이 없으면 옆 칸과, 아래 경계선이 없으면 아래 칸과 같은 셀
            if c + 1 < nc && !has_line_any(v, &xg[c + 1].1, ys[r + 1], ys[r]) {
                let a = root(&par, id(r, c + 1));
                par[a] = root(&par, id(r, c));
            }
            if r + 1 < nr && !has_line_any(h, &yg[r + 1].1, xs[c], xs[c + 1]) {
                let a = root(&par, id(r + 1, c));
                par[a] = root(&par, id(r, c));
            }
        }
    }

    let mut text: HashMap<usize, String> = HashMap::new();
    let mut last_y: HashMap<usize, f64> = HashMap::new();
    let mut idxs: HashMap<usize, BTreeSet<usize>> = HashMap::new();
    let mut breaks = 0usize; // 셀 안 줄바꿈 수 — 세로 글씨 판정용
    for cp in chars {
        if !(xs[0] <= cp.cx && cp.cx <= xs[nc] && ys[nr] <= cp.y && cp.y <= ys[0]) {
            continue;
        }
        let c = (0..nc).filter(|&i| xs[i] <= cp.cx).max().unwrap_or(0);
        let r = (0..nr).filter(|&i| ys[i] >= cp.y).max().unwrap_or(0);
        let key = root(&par, id(r.min(nr - 1), c.min(nc - 1)));
        let s = text.entry(key).or_default();
        // 셀 안에서 줄이 바뀌면 공백 하나 — 줄바꿈된 낱말 사이가 붙지 않게
        if let Some(ly) = last_y.get(&key) {
            if (ly - cp.y).abs() > 3.0 {
                breaks += 1;
                if !s.is_empty() && !s.ends_with(' ') {
                    s.push(' ');
                }
            }
        }
        // U+FFFE · U+FFFF 는 pdfium 이 못 읽은 글자 — 버린다
        if cp.ch != '\u{fffe}' && cp.ch != '\u{ffff}' {
            s.push(cp.ch);
        }
        last_y.insert(key, cp.y);
        idxs.entry(key).or_default().insert(cp.pos);
    }
    if idxs.is_empty() {
        return None;
    }
    // 글자마다 줄이 바뀌면 세로 글씨(옆 띠 장식) — 표가 아니다
    let n_used: usize = idxs.values().map(|s| s.len()).sum();
    if breaks as f64 > n_used as f64 * MAX_BREAK_SHARE {
        return None;
    }

    let mut keys: Vec<Vec<usize>> = (0..nr).map(|r| (0..nc).map(|c| root(&par, id(r, c))).collect()).collect();
    let cell = |k: &usize| -> String {
        pyutil::split_ws(text.get(k).map(|s| s.as_str()).unwrap_or("")).join(" ")
    };
    let mut rows: Vec<Vec<String>> = keys.iter().map(|kr| kr.iter().map(&cell).collect()).collect();
    // 위·아래 끝의 '전체 폭 한 칸' 행은 표 밖 글이다 — 떼어 본문으로 돌린다
    let one_cell = |kr: &Vec<usize>| kr.iter().collect::<HashSet<_>>().len() == 1;
    while !keys.is_empty() && one_cell(&keys[0]) {
        keys.remove(0);
        rows.remove(0);
    }
    while !keys.is_empty() && one_cell(&keys[keys.len() - 1]) {
        keys.pop();
        rows.pop();
    }
    if rows.is_empty() {
        return None;
    }
    let mut used: BTreeSet<usize> = BTreeSet::new();
    for kr in &keys {
        for k in kr.iter().collect::<HashSet<_>>() {
            if let Some(s) = idxs.get(k) {
                used.extend(s.iter().copied());
            }
        }
    }
    // 빈 행·빈 열을 지우고, 병합 셀 때문에 똑같이 되풀이되는 이웃 열은 하나로 합친다
    let pairs: Vec<(&Vec<String>, &Vec<usize>)> =
        rows.iter().zip(keys.iter()).filter(|(row, _)| row.iter().any(|c| !c.is_empty())).collect();
    let cols: Vec<usize> = (0..nc).filter(|&c| pairs.iter().any(|(row, _)| !row[c].is_empty())).collect();
    let mut dedup: Vec<usize> = vec![];
    for c in cols {
        if let Some(&last) = dedup.last() {
            if pairs.iter().all(|(_, kr)| kr[c] == kr[last]) {
                continue;
            }
        }
        dedup.push(c);
    }
    let out_rows: Vec<Vec<String>> = pairs.iter().map(|(row, _)| dedup.iter().map(|&c| row[c].clone()).collect()).collect();
    if out_rows.len() < 2 || dedup.len() < 2 || used.is_empty() {
        return None;
    }
    // 병합 셀을 펼친 글이 원래 글의 몇 배로 불어나면 쪽 레이아웃 격자다 — 표로 쓰지 않는다
    let uniq_keys: HashSet<usize> = pairs.iter().flat_map(|(_, kr)| dedup.iter().map(move |&c| kr[c])).collect();
    let unique: usize = uniq_keys.iter().map(|k| text.get(k).map(|s| s.chars().count()).unwrap_or(0)).sum();
    let expanded: usize = out_rows.iter().flatten().map(|c| c.chars().count()).sum();
    if unique > 0 && expanded as f64 > unique as f64 * MAX_EXPAND {
        return None;
    }
    // 병합 셀이 하나도 없는 격자인지(칸마다 대표가 자기 자신)
    let regular = (0..nr * nc).all(|k| root(&par, k) == k);
    Some(Table { rows: out_rows, bbox: (xs[0], ys[nr], xs[nc], ys[0]), used, regular })
}

//------------------------------------------------------------------
// 표가 아닌 상자 거르기
//    1) 서로 다른 글이 2칸 이상 있는 행이 MIN_REAL_ROWS 개 미만이거나 전체의 MIN_REAL_SHARE 미만
//    2) 빈 칸이 MAX_EMPTY_SHARE 초과 → 장식 띠·세로 글씨 상자
//    3) 표 전체 글자가 MIN_TABLE_CHARS 미만 → 표지 장식
//    4) 셀 글자 수 중앙값이 MAX_MEDIAN_CELL 초과 → 2단 편집 상자
//    5) 한 셀 글자가 전체의 MAX_ONE_CELL 초과 → 글 상자
//    6) 점선 리더(……… 12)가 2칸 이상 → 목차 상자
// -out: true 면 표로 쓴다
//------------------------------------------------------------------
// [bong][2026-12-02] 표 전체를 받아 regular(병합 없는 격자) · 꽉 찬 행도 본다
fn looks_like_table(table: &Table) -> bool {
    let rows = &table.rows;
    // 기입식 격자 표 — 병합 없는 격자, 행 FORM_MIN_ROWS 이상, 머리 행에 서로 다른 글 2칸 이상, 첫 열이 대부분 참
    //   => 빈 칸이 많아 아래 '진짜 행 · 빈 칸' 조건에 걸리던 표(영문 벤치 119 `# chromosomes … | | |`)
    if table.regular && rows.len() >= FORM_MIN_ROWS && is_form_grid(rows) {
        return true;
    }
    let real = rows.iter()
        .filter(|row| row.iter().filter(|c| !c.is_empty()).collect::<HashSet<_>>().len() >= 2)
        .count();
    if real < MIN_REAL_ROWS || (real as f64) < rows.len() as f64 * MIN_REAL_SHARE {
        return false;
    }
    let n_cells: usize = rows.iter().map(|r| r.len()).sum();
    let empty = rows.iter().flatten().filter(|c| c.is_empty()).count();
    if empty as f64 > n_cells as f64 * MAX_EMPTY_SHARE {
        return false;
    }
    // 서로 다른 셀 글 → 글자 수
    let mut distinct: HashMap<&str, usize> = HashMap::new();
    for c in rows.iter().flatten() {
        if !c.is_empty() {
            distinct.insert(c.as_str(), c.chars().count());
        }
    }
    let total: usize = distinct.values().sum();
    if total < MIN_TABLE_CHARS {
        return false;
    }
    let mut lens: Vec<usize> = distinct.values().copied().collect();
    lens.sort_unstable();
    // 칸 글 중앙값이 길면 2단 편집 상자 — [bong][2026-12-02] 단 첫 행이 짧은 머리 행(2칸↑, 칸마다 HEADER_MAX_CHARS 이하)이면 표
    //   => 머리 행 + 긴 목록 칸 2×2 표(`Reagents | Supplies and Equipment`)가 버려지던 것(영문 벤치 dev 121)
    let header_cells: Vec<&String> = rows[0].iter().filter(|c| !c.is_empty()).collect();
    let short_header = header_cells.len() >= 2 && header_cells.iter().all(|c| c.chars().count() <= HEADER_MAX_CHARS);
    if lens[lens.len() / 2] > MAX_MEDIAN_CELL && !short_header {
        return false;
    }
    // 한 셀이 글 대부분이면 글 상자 — [bong][2026-12-02] 단 모든 행에 서로 다른 글이 2칸 이상이면(꽉 찬 표) 표로 본다
    //   => 2×2 표(`Reagents | Supplies and Equipment` + 긴 목록 칸)가 글 상자로 버려지던 것(영문 벤치 121)
    let all_full = rows.iter().all(|row| row.iter().filter(|c| !c.is_empty()).collect::<HashSet<_>>().len() >= 2);
    if *lens.last().unwrap() as f64 > total as f64 * MAX_ONE_CELL && !all_full {
        return false;
    }
    if distinct.keys().filter(|c| LEADER.is_match(c)).count() >= 2 {
        return false;
    }
    true
}

// [bong][2026-12-02] 기입식 격자 표인지 — 머리 행에 서로 다른 글 2칸 이상 · 첫 열이 FORM_FIRST_COL 이상 참 · 글자 충분 · 목차 아님
fn is_form_grid(rows: &[Vec<String>]) -> bool {
    let header_cells = rows[0].iter().filter(|c| !c.is_empty()).collect::<HashSet<_>>().len();
    let first_filled = rows.iter().filter(|r| r.first().map(|c| !c.is_empty()).unwrap_or(false)).count();
    let total: usize = rows.iter().flatten().map(|c| c.chars().count()).sum();
    let has_leader = rows.iter().flatten().any(|c| LEADER.is_match(c));
    header_cells >= 2 && first_filled as f64 >= rows.len() as f64 * FORM_FIRST_COL && total >= MIN_TABLE_CHARS && !has_leader
}

//------------------------------------------------------------------
// 표 후보들 → 표 (진입점의 순수 계산 부분)
//=> 후보마다 행렬을 만들고 거름 규칙을 통과한 것만 위(y 큰 쪽)부터 돌려준다.
// -in: comps = components 결과 / chars = 쪽 글자 위치
// -out: 표 목록(위 → 아래)
//------------------------------------------------------------------
pub fn tables_from(comps: &[(Vec<Seg>, Vec<Seg>)], chars: &[CharPos]) -> Vec<Table> {
    let mut out: Vec<Table> = comps.iter()
        .filter_map(|(h, v)| build(h, v, chars))
        .filter(looks_like_table)
        .collect();
    // 읽기 순서 — 위부터(같으면 찾은 순서 유지: 안정 정렬)
    out.sort_by(|a, b| b.bbox.3.partial_cmp(&a.bbox.3).unwrap_or(std::cmp::Ordering::Equal));
    out
}

//==============================================================
// [bong][2026-12-02] 점선 잇기 (PDF구조개선 설계서 6D-1)
//=> 점선 통계표는 행 · 열 경계를 0.5pt 짜리 점 수천 개로 그린다. MIN_SEG(3pt) 미만이라 통째로 버려져
//   표를 하나도 못 찾았다. 점을 모아 같은 y(가로) · 같은 x(세로) 위에서 촘촘히 이어지면 선 하나로 잇는다.
//==============================================================

//------------------------------------------------------------------
// 점 조각들 → 가로선 · 세로선
//=> 가로: 중심 y 가 DOT_ALIGN_TOL 안인 점끼리 x 순으로 보고, 틈이 (조각 길이 × 3, 2~6pt) 이하면 잇는다.
//   세로도 같게. 이은 길이가 DOT_LINE_MIN 이상인 것만 선으로 낸다.
//   세로 점선의 점은 가로로는 서로 멀어(열 간격) 이어지지 않고, 가로 점선도 반대로 같다.
//
// -in: dots = 점 조각 (가운데 x, 가운데 y, 긴 변 길이)
// -out: (가로선 목록, 세로선 목록) — Seg 꼴
//------------------------------------------------------------------
pub fn join_dots(dots: &[(f64, f64, f64)]) -> (Vec<Seg>, Vec<Seg>) {
    // 가로: (y, x, 길이) 로 바꿔 한 축 잇기, 세로: (x, y, 길이)
    let horizontal: Vec<(f64, f64, f64)> = dots.iter().map(|&(x, y, len)| (y, x, len)).collect();
    let vertical: Vec<(f64, f64, f64)> = dots.iter().map(|&(x, y, len)| (x, y, len)).collect();
    (join_axis(&horizontal), join_axis(&vertical))
}

//------------------------------------------------------------------
// 한 축으로 점 잇기
// -in: pts = (직선 좌표, 진행 좌표, 조각 길이) — 가로면 (y, x, 길이)
// -out: 이은 선(직선 좌표, 시작, 끝) 중 DOT_LINE_MIN 이상
//------------------------------------------------------------------
fn join_axis(pts: &[(f64, f64, f64)]) -> Vec<Seg> {
    // 1) 직선 좌표 → 진행 좌표 순으로 정렬
    let mut sorted: Vec<(f64, f64, f64)> = pts.to_vec();
    sorted.sort_by(|a, b| {
        let by_line = a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal);
        by_line.then(a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
    });
    // 2) 직선 좌표가 가까운 점끼리 한 무리(같은 직선)
    let mut lines: Vec<Vec<(f64, f64, f64)>> = vec![];
    for p in sorted {
        let joins = match lines.last() {
            Some(group) => (p.0 - group[0].0).abs() <= DOT_ALIGN_TOL,
            None => false,
        };
        if joins {
            lines.last_mut().unwrap().push(p);
        } else {
            lines.push(vec![p]);
        }
    }
    // 3) 무리마다 진행 순으로 보며 틈이 좁으면 잇는다
    let mut out: Vec<Seg> = vec![];
    for mut group in lines {
        if group.len() < 2 {
            continue;
        }
        group.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        let at = group.iter().map(|p| p.0).sum::<f64>() / group.len() as f64; // 직선 좌표는 평균
        let mut start = group[0].1 - group[0].2 / 2.0;
        let mut end = group[0].1 + group[0].2 / 2.0;
        for p in group.iter().skip(1) {
            let piece_start = p.1 - p.2 / 2.0;
            let piece_end = p.1 + p.2 / 2.0;
            let gap = piece_start - end;
            let allowed = (p.2 * DOT_JOIN_GAP_RATIO).max(DOT_JOIN_MIN_GAP).min(DOT_JOIN_MAX_GAP);
            if gap <= allowed {
                end = end.max(piece_end); // 이어짐
            } else {
                if end - start >= DOT_LINE_MIN {
                    out.push((at, start, end));
                }
                start = piece_start;
                end = piece_end;
            }
        }
        if end - start >= DOT_LINE_MIN {
            out.push((at, start, end));
        }
    }
    out
}

//==============================================================
// [bong][2026-12-02] 바깥 세로선 없는 가로선 표 (PDF구조개선 설계서 6D-3)
//=> 가로선만 위아래로 쌓고 바깥 세로선은 없는 표(1_4 36쪽 `IPC - Sub Class | 출원건수`)는 세로선이 2개가 안 돼
//   선 묶음(components)이 되지 못한다. 같은 x 범위로 쌓인 가로선이 HLINE_MIN_ROWS 개 이상이고 그 안에 안쪽
//   세로선이 하나 이상 있으면, 쌓인 가로선의 양 끝을 바깥 세로선으로 보고 build 에 넘긴다.
//   안쪽 세로선도 없는 표(글 정렬로만 열을 나눈 표)는 오판 위험이 커서 이번에는 찾지 않는다.
//==============================================================
const HLINE_MIN_ROWS: usize = 3;          // 쌓인 가로선이 이만큼 이상이어야 표 후보
const HLINE_EDGE_TOL: f64 = 4.0;          // 가로선 양 끝 x 가 이 안이면 같은 표의 선
const HLINE_MAX_GAP: f64 = 80.0;          // 이웃 가로선 간격이 이보다 크면 다른 표
const HLINE_INNER_COVER: f64 = 0.5;       // 안쪽 세로선이 표 높이의 이 비율 이상을 덮어야 열 경계

//------------------------------------------------------------------
// 가로선 표 찾기 (진입점)
// -in: h, v = 쪽의 가로 · 세로선 / chars = 쪽 글자 / existing = 이미 찾은 표(그 안의 선은 보지 않는다)
// -out: 새로 찾은 표 목록
//------------------------------------------------------------------
pub fn hline_tables(h: &[Seg], v: &[Seg], chars: &[CharPos], existing: &[Table]) -> Vec<Table> {
    // 1) 이미 찾은 표 안에 든 가로선은 뺀다
    let inside_table = |seg: &Seg| -> bool {
        existing.iter().any(|t| {
            let (tx0, ty0, tx1, ty1) = t.bbox;
            seg.0 >= ty0 - TOL && seg.0 <= ty1 + TOL && seg.1 >= tx0 - TOL && seg.2 <= tx1 + TOL
        })
    };
    let mut free: Vec<Seg> = h.iter().copied().filter(|s| !inside_table(s)).collect();
    // 2) 양 끝 x 가 같은 가로선끼리 무리 짓기
    free.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut groups: Vec<Vec<Seg>> = vec![];
    for seg in free {
        let found = groups.iter_mut().find(|g| (g[0].1 - seg.1).abs() <= HLINE_EDGE_TOL && (g[0].2 - seg.2).abs() <= HLINE_EDGE_TOL);
        match found {
            Some(g) => g.push(seg),
            None => groups.push(vec![seg]),
        }
    }
    // 3) 무리를 위아래 간격으로 끊어 '쌓인 가로선 덩어리'로, 덩어리마다 표 만들기
    let mut out: Vec<Table> = vec![];
    for mut group in groups {
        group.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut run: Vec<Seg> = vec![];
        for seg in group {
            let breaks = match run.last() {
                Some(last) => seg.0 - last.0 > HLINE_MAX_GAP,
                None => false,
            };
            if breaks {
                if let Some(t) = hline_run_table(&run, v, chars) {
                    out.push(t);
                }
                run.clear();
            }
            run.push(seg);
        }
        if let Some(t) = hline_run_table(&run, v, chars) {
            out.push(t);
        }
    }
    out
}

// 쌓인 가로선 덩어리 하나 → 표 (안쪽 세로선이 없거나 표 꼴이 아니면 None)
fn hline_run_table(run: &[Seg], v: &[Seg], chars: &[CharPos]) -> Option<Table> {
    let ys = cluster(&run.iter().map(|s| s.0).collect::<Vec<_>>());
    if ys.len() < HLINE_MIN_ROWS {
        return None;
    }
    // 1) 덩어리 범위
    let x0 = run.iter().map(|s| s.1).fold(f64::MAX, f64::min);
    let x1 = run.iter().map(|s| s.2).fold(f64::MIN, f64::max);
    let y0 = ys[0];
    let y1 = ys[ys.len() - 1];
    let height = (y1 - y0).max(1e-6);
    // 2) 안쪽 세로선 — x 가 안쪽이고 표 높이의 절반 이상을 덮는 것
    let mut inner: Vec<Seg> = vec![];
    for &(x, s0, s1) in v {
        let is_inside = x > x0 + TOL && x < x1 - TOL;
        let covered = (s1.min(y1) - s0.max(y0)).max(0.0);
        if is_inside && covered >= height * HLINE_INNER_COVER {
            inner.push((x, s0.max(y0), s1.min(y1)));
        }
    }
    if inner.is_empty() {
        return None;
    }
    // 3) 바깥 세로선을 가로선 양 끝에 세워 build 로 — 가로선은 범위 끝까지 늘려 칸 경계가 끊기지 않게
    let mut v_all = inner;
    v_all.push((x0, y0, y1));
    v_all.push((x1, y0, y1));
    let h_all: Vec<Seg> = ys.iter().map(|&y| (y, x0, x1)).collect();
    let table = build(&h_all, &v_all, chars)?;
    if looks_like_table(&table) { Some(table) } else { None }
}

//==============================================================
// [bong][2026-12-02] 선 없는 표 — 글 배치(세로 빈 띠)로 칸을 나누는 표
//=> 선을 하나도 긋지 않은 표(영문 문서의 수치 표 · 비교표)는 선 묶음이 없어 찾지 못하고 칸 글이 줄글로 풀렸다.
//    1) 줄(기준선)마다 글자를 x 순으로 놓고, 틈이 글자 폭 중앙값의 SEG_GAP_RATIO 배를 넘으면 덩어리를 끊는다
//    2) 덩어리가 2개 이상인 줄이 TEXT_MIN_ROWS 줄 이상 이어지면 표 후보(사이에 덩어리 1개 줄은 하나까지 허용)
//    3) 후보 줄들이 거의 모두 비워 둔 세로 띠(x 구간)를 칸 경계로 — 칸을 걸친 머리 칸이 경계를 지우지 않게 '대부분'
//    4) 기준선 간격이 보통보다 훨씬 좁은 줄은 같은 행(여러 줄로 꺾인 머리 칸)
//    5) 줄글 막기 — 칸 글이 짧고(중앙값 ≤ TEXT_MAX_MEDIAN), 3칸 이상이거나 숫자 칸이 TEXT_MIN_NUMERIC 이상,
//       두 칸 이상 찬 행이 TEXT_MIN_FULL_ROWS 이상. 그 위에 looks_like_table
//==============================================================
const ROW_TOL: f64 = 2.0;               // 기준선이 이 안이면 같은 줄
const SEG_GAP_RATIO: f64 = 1.6;         // 글자 사이 틈이 글자 폭 중앙값의 이 배를 넘으면 다른 덩어리(칸)
const SEG_GAP_MIN: f64 = 6.0;           // 덩어리를 끊는 틈의 최소(pt)
const TEXT_MIN_ROWS: usize = 3;         // 덩어리 2개↑ 줄이 이만큼 이어져야 표 후보
const TEXT_MAX_ROW_GAP: f64 = 3.0;      // 이웃 줄 간격이 후보 안 간격 중앙값의 이 배를 넘으면 끊는다
const GUTTER_SHARE: f64 = 0.15;         // 후보 줄 중 이 비율 이하만 글이 있는 x 는 빈 띠(칸 경계)
const ROW_MERGE_RATIO: f64 = 0.6;       // 기준선 간격이 중앙값의 이 배보다 좁으면 같은 행(꺾인 칸)
const TEXT_MAX_MEDIAN: usize = 30;      // 칸 글 길이 중앙값 상한 — 길면 줄글(2단 편집)
const TEXT_MIN_NUMERIC: f64 = 0.3;      // 2칸 표는 숫자 칸이 이 비율 이상이어야
const TEXT_MIN_FULL_ROWS: f64 = 0.6;    // 두 칸 이상 찬 행 비율 하한
const TEXT_MAX_EMPTY: f64 = 0.4;        // 빈 칸 비율 상한 — 넘으면 차트 축 글자 · 흩어진 그림 글
const TEXT_PATTERN_SHARE: f64 = 0.8;
const PROSE_WORDS: usize = 5;           // 낱말이 이만큼 이상인 칸은 문장 칸
const PROSE_SHARE: f64 = 0.4;           // 문장 칸이 이 비율을 넘으면 여러 단 줄글(약관 3단 등)    // 한 칸이 이 비율 이상 쪽 번호(목차) · 목록 번호면 표 아님

// 목차 쪽 번호 칸(숫자 · 로마 숫자 4자 이하) / 목록 번호 칸(`2.` `(3)` `a)` `•`)
static PAGE_REF: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(?:\d{1,4}|[ivxlcIVXLC]{1,6})$").unwrap());
static ENUMERATOR: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(?:\(?\d{1,3}\s*[.)]?|\(?[a-zA-Z가-하]\s*[.)]|[•·▪\-–])$").unwrap());

// 사설 영역 글자(수식 · 기호 글꼴) — 선 없는 표에서는 보지 않는다
fn is_private_use(ch: char) -> bool {
    ('\u{e000}'..='\u{f8ff}').contains(&ch) || ('\u{f0000}'..='\u{10fffd}').contains(&ch)
}

// 줄 하나의 덩어리 — (왼쪽, 오른쪽, 글자들)
struct Segment {
    x0: f64,
    x1: f64,
    chars: Vec<usize>, // CharPos 목록 안 번호
}

// 기준선 줄 하나
struct TextRow {
    y: f64,
    caption: bool, // [bong][2026-12-02] 그림 · 표 제목 꼴 줄 — 표 후보를 여기서 끊는다
    segments: Vec<Segment>,
    all: Vec<usize>, // 이 줄의 모든 글자(공백 포함) — 표 글자로 뺄 때
}

//------------------------------------------------------------------
// 선 없는 표 찾기 (진입점)
// -in: chars = 쪽 글자 / taken = 이미 표 · 상자에 들어간 글자 위치(보지 않는다)
// -out: 찾은 표 목록
//------------------------------------------------------------------
pub fn text_tables(chars: &[CharPos], taken: &BTreeSet<usize>) -> Vec<Table> {
    let rows = text_rows(chars, taken);
    let mut out: Vec<Table> = vec![];
    let mut k: usize = 0;
    while k < rows.len() {
        // 1) 덩어리 2개↑ 줄에서 시작하는 후보 줄 묶음
        if !is_multi(&rows[k]) {
            k += 1;
            continue;
        }
        let end = run_end(&rows, k);
        let multi = (k..end).filter(|&i| is_multi(&rows[i])).count();
        if multi >= TEXT_MIN_ROWS {
            if let Some(t) = run_table(chars, &rows[k..end]) {
                out.push(t);
            }
        }
        k = end.max(k + 1);
    }
    out
}

// 줄 만들기 — 기준선으로 묶고(위 → 아래), 줄마다 x 순 덩어리로 끊는다
fn text_rows(chars: &[CharPos], taken: &BTreeSet<usize>) -> Vec<TextRow> {
    // 1) 쓸 글자(이미 쓴 글자 · 못 읽은 글자 제외)를 기준선 큰 순으로
    let mut order: Vec<usize> = (0..chars.len())
        .filter(|&i| !taken.contains(&chars[i].pos) && chars[i].ch != '\u{fffe}' && chars[i].ch != '\u{ffff}' && !is_private_use(chars[i].ch))
        .collect();
    order.sort_by(|&a, &b| chars[b].y.partial_cmp(&chars[a].y).unwrap_or(std::cmp::Ordering::Equal));
    // 2) 기준선이 ROW_TOL 안인 글자끼리 한 줄
    let mut groups: Vec<Vec<usize>> = vec![];
    for i in order {
        let joins = match groups.last() {
            Some(g) => (chars[g[0]].y - chars[i].y).abs() <= ROW_TOL,
            None => false,
        };
        if joins {
            groups.last_mut().unwrap().push(i);
        } else {
            groups.push(vec![i]);
        }
    }
    // 3) 줄마다 덩어리로 끊기
    let mut rows: Vec<TextRow> = vec![];
    for mut g in groups {
        g.sort_by(|&a, &b| chars[a].x0.partial_cmp(&chars[b].x0).unwrap_or(std::cmp::Ordering::Equal));
        let ink: Vec<usize> = g.iter().copied().filter(|&i| !pyutil::is_space(chars[i].ch)).collect();
        if ink.is_empty() {
            continue;
        }
        // 글자 폭 중앙값
        let mut widths: Vec<f64> = ink.iter().map(|&i| (chars[i].x1 - chars[i].x0).max(0.0)).collect();
        widths.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let min_gap = (widths[widths.len() / 2] * SEG_GAP_RATIO).max(SEG_GAP_MIN);
        let mut segments: Vec<Segment> = vec![];
        for &i in &ink {
            let c = &chars[i];
            let starts_new = match segments.last() {
                Some(seg) => c.x0 - seg.x1 > min_gap,
                None => true,
            };
            if starts_new {
                segments.push(Segment { x0: c.x0, x1: c.x1, chars: vec![i] });
            } else {
                let seg = segments.last_mut().unwrap();
                seg.x1 = seg.x1.max(c.x1);
                seg.chars.push(i);
            }
        }
        let y = chars[g[0]].y;
        let line_text: String = ink.iter().map(|&i| chars[i].ch).collect::<String>();
        let caption = super::pdfheading::is_caption(&segments_text(chars, &segments)) || line_text.is_empty();
        rows.push(TextRow { y, caption, segments, all: g });
    }
    rows
}

// 줄의 덩어리 글을 공백으로 이은 것(캡션 꼴 판정용)
fn segments_text(chars: &[CharPos], segments: &[Segment]) -> String {
    let parts: Vec<String> = segments.iter().map(|s| s.chars.iter().map(|&i| chars[i].ch).collect::<String>()).collect();
    parts.join(" ")
}

// 표 줄로 쓸 수 있는 줄인지 — 덩어리 2개↑ · 캡션 꼴 아님
fn is_multi(row: &TextRow) -> bool {
    row.segments.len() >= 2 && !row.caption
}

// 후보 줄 묶음의 끝(배타) — 덩어리 2개↑ 줄이 이어지는 동안, 사이 1덩어리 줄은 하나까지, 간격이 크게 벌어지면 끊는다
fn run_end(rows: &[TextRow], start: usize) -> usize {
    let mut end = start + 1;
    let mut gaps: Vec<f64> = vec![];
    let mut singles: usize = 0;
    while end < rows.len() {
        let gap = rows[end - 1].y - rows[end].y;
        if !gaps.is_empty() {
            let mut sorted = gaps.clone();
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let median = sorted[sorted.len() / 2].max(1.0);
            if gap > median * TEXT_MAX_ROW_GAP {
                break;
            }
        }
        if rows[end].caption {
            break; // 그림 · 표 제목 줄에서 끊는다
        }
        if is_multi(&rows[end]) {
            singles = 0;
        } else {
            singles += 1;
            if singles > 1 {
                break;
            }
        }
        gaps.push(gap);
        end += 1;
    }
    // 끝의 1덩어리 줄은 뺀다
    while end > start + 1 && !is_multi(&rows[end - 1]) {
        end -= 1;
    }
    end
}

//------------------------------------------------------------------
// 후보 줄 묶음 하나 → 표 (줄글이면 None)
//------------------------------------------------------------------
fn run_table(chars: &[CharPos], rows: &[TextRow]) -> Option<Table> {
    // 1) 칸 경계 — 1pt 칸마다 글이 있는 줄 수를 세고, 줄의 GUTTER_SHARE 이하만 쓰는 띠를 빈 띠로
    let left = rows.iter().flat_map(|r| r.segments.iter().map(|s| s.x0)).fold(f64::MAX, f64::min);
    let right = rows.iter().flat_map(|r| r.segments.iter().map(|s| s.x1)).fold(f64::MIN, f64::max);
    let width = (right - left).ceil() as usize + 1;
    if width < 2 {
        return None;
    }
    let mut cover = vec![0usize; width];
    for r in rows {
        let mut seen = vec![false; width];
        for s in &r.segments {
            let a = (s.x0 - left).floor().max(0.0) as usize;
            let b = ((s.x1 - left).ceil() as usize).min(width - 1);
            for slot in seen.iter_mut().take(b + 1).skip(a) {
                *slot = true;
            }
        }
        for (x, hit) in seen.iter().enumerate() {
            if *hit {
                cover[x] += 1;
            }
        }
    }
    let limit = ((rows.len() as f64) * GUTTER_SHARE).floor() as usize;
    let mut bounds: Vec<f64> = vec![]; // 칸 경계 x(빈 띠 가운데)
    let mut x = 0usize;
    while x < width {
        if cover[x] <= limit {
            let start = x;
            while x < width && cover[x] <= limit {
                x += 1;
            }
            let inner = start > 0 && x < width; // 양 끝의 빈 띠는 경계가 아님
            if inner && (x - start) as f64 >= SEG_GAP_MIN {
                bounds.push(left + (start + x) as f64 / 2.0);
            }
        } else {
            x += 1;
        }
    }
    if bounds.is_empty() {
        return None;
    }
    let n_cols = bounds.len() + 1;
    let col_of = |cx: f64| -> usize { bounds.iter().filter(|b| cx > **b).count() };

    // 2) 행 — 기준선 간격이 중앙값보다 훨씬 좁으면 같은 행(꺾인 머리 칸)
    let mut gaps: Vec<f64> = rows.windows(2).map(|w| w[0].y - w[1].y).collect();
    gaps.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median_gap = if gaps.is_empty() { 0.0 } else { gaps[gaps.len() / 2] };
    let mut grid: Vec<Vec<String>> = vec![];
    let mut used: BTreeSet<usize> = BTreeSet::new();
    let mut prev_y: Option<f64> = None;
    for r in rows {
        let merge = match prev_y {
            Some(py) => py - r.y < median_gap * ROW_MERGE_RATIO,
            None => false,
        };
        if !merge {
            grid.push(vec![String::new(); n_cols]);
        }
        let row = grid.last_mut().unwrap();
        for s in &r.segments {
            let text: String = s.chars.iter().map(|&i| chars[i].ch).collect();
            let center = (s.x0 + s.x1) / 2.0;
            let cell = &mut row[col_of(center)];
            if !cell.is_empty() {
                cell.push(' ');
            }
            cell.push_str(text.trim());
        }
        for &i in &r.all {
            used.insert(chars[i].pos);
        }
        prev_y = Some(r.y);
    }
    // 낱말 사이 공백이 빠진 덩어리 글을 쪽 글 순서로 다시 잇기 — 글자 사이 원래 공백을 살린다
    let grid = respace_cells(chars, rows, &bounds, grid.len(), median_gap);

    // 3) 줄글 막기
    let cells: Vec<&String> = grid.iter().flatten().filter(|c| !c.is_empty()).collect();
    if cells.is_empty() {
        return None;
    }
    let mut lens: Vec<usize> = cells.iter().map(|c| c.chars().count()).collect();
    lens.sort_unstable();
    let median_len = lens[lens.len() / 2];
    let numeric = cells.iter().filter(|c| is_numeric_cell(c)).count();
    let numeric_share = numeric as f64 / cells.len() as f64;
    let full_rows = grid.iter().filter(|r| r.iter().filter(|c| !c.is_empty()).count() >= 2).count();
    let full_share = full_rows as f64 / grid.len().max(1) as f64;
    let shape_ok = n_cols >= 3 || numeric_share >= TEXT_MIN_NUMERIC;
    if median_len > TEXT_MAX_MEDIAN || !shape_ok || full_share < TEXT_MIN_FULL_ROWS || grid.len() < TEXT_MIN_ROWS {
        return None;
    }
    // 문장 칸이 많으면 여러 단으로 짠 줄글(좁은 단이라 칸 글은 짧아도 낱말이 많다)
    let prose = cells.iter().filter(|c| c.split_whitespace().count() >= PROSE_WORDS).count();
    if prose as f64 > cells.len() as f64 * PROSE_SHARE {
        return None;
    }
    // 빈 칸이 많으면 차트 축 · 흩어진 그림 글
    let n_cells = grid.len() * n_cols;
    let empty_share = (n_cells - cells.len()) as f64 / n_cells.max(1) as f64;
    if empty_share > TEXT_MAX_EMPTY {
        return None;
    }
    // 목차(제목 | 쪽 번호) · 번호 목록(번호 | 글)은 표가 아니다
    if is_page_ref_column(&grid, n_cols - 1) || is_enumerator_column(&grid, 0) {
        return None;
    }
    let bottom = rows.last().map(|r| r.y).unwrap_or(0.0);
    let top = rows.first().map(|r| r.y).unwrap_or(0.0);
    let table = Table { rows: grid, bbox: (left, bottom, right, top), used, regular: false };
    if !looks_like_table(&table) {
        return None;
    }
    // [디버그] SDP_DEBUG_TABLES 가 있으면 찾은 선 없는 표를 표준 오류로(오판 표본 확인용)
    if std::env::var_os("SDP_DEBUG_TABLES").is_some() {
        eprintln!("TEXTTABLE {}x{} y={:.0}~{:.0} {:?}", table.rows.len(), n_cols, bottom, top,
                  table.rows.iter().take(3).map(|r| r.iter().map(|c| c.chars().take(20).collect::<String>()).collect::<Vec<_>>()).collect::<Vec<_>>());
    }
    Some(table)
}

// 칸 글을 공백까지 살려 다시 만들기 — 칸마다 그 칸 글자를 쪽 글 순서(pos)로 모으고, 글자 사이 공백 글자를 그대로 둔다
fn respace_cells(chars: &[CharPos], rows: &[TextRow], bounds: &[f64], n_rows: usize, median_gap: f64) -> Vec<Vec<String>> {
    let n_cols = bounds.len() + 1;
    let col_of = |cx: f64| -> usize { bounds.iter().filter(|b| cx > **b).count() };
    let mut grid: Vec<Vec<Vec<usize>>> = vec![vec![vec![]; n_cols]; n_rows];
    let mut row_no: isize = -1;
    let mut prev_y: Option<f64> = None;
    for r in rows {
        let merge = match prev_y {
            Some(py) => py - r.y < median_gap * ROW_MERGE_RATIO,
            None => false,
        };
        if !merge {
            row_no += 1;
        }
        let rn = (row_no.max(0) as usize).min(n_rows - 1);
        for s in &r.segments {
            let c = col_of((s.x0 + s.x1) / 2.0);
            // 덩어리 범위 안의 글자(공백 포함)를 칸에
            for &i in &r.all {
                let ch = &chars[i];
                if ch.cx >= s.x0 - 0.5 && ch.cx <= s.x1 + 0.5 {
                    grid[rn][c].push(i);
                }
            }
            grid[rn][c].push(usize::MAX); // 덩어리 사이 표시 — 공백 하나
        }
        prev_y = Some(r.y);
    }
    grid.into_iter().map(|row| row.into_iter().map(|idxs| {
        let mut text = String::new();
        for i in idxs {
            if i == usize::MAX {
                text.push(' ');
            } else {
                text.push(chars[i].ch);
            }
        }
        pyutil::split_ws(&text).join(" ")
    }).collect()).collect()
}

// 한 열의 찬 칸 중 TEXT_PATTERN_SHARE 이상이 쪽 번호 꼴인지(목차 오른쪽 열)
fn is_page_ref_column(grid: &[Vec<String>], col: usize) -> bool {
    column_share(grid, col, &PAGE_REF) >= TEXT_PATTERN_SHARE
}

// 한 열의 찬 칸 중 TEXT_PATTERN_SHARE 이상이 목록 번호 꼴인지(번호 목록 왼쪽 열) — 2열일 때만
fn is_enumerator_column(grid: &[Vec<String>], col: usize) -> bool {
    let n_cols = grid.first().map(|r| r.len()).unwrap_or(0);
    n_cols == 2 && column_share(grid, col, &ENUMERATOR) >= TEXT_PATTERN_SHARE
}

// 한 열에서 꼴이 맞는 찬 칸 비율
fn column_share(grid: &[Vec<String>], col: usize, pattern: &Regex) -> f64 {
    let filled: Vec<&String> = grid.iter().filter_map(|r| r.get(col)).filter(|c| !c.is_empty()).collect();
    if filled.is_empty() {
        return 0.0;
    }
    let hits = filled.iter().filter(|c| pattern.is_match(c.trim())).count();
    hits as f64 / filled.len() as f64
}

// 숫자 칸인지 — 글자 · 숫자 중 숫자가 절반 이상(69.15 · 10% · (2,900))
fn is_numeric_cell(cell: &str) -> bool {
    let alnum: Vec<char> = cell.chars().filter(|c| c.is_alphanumeric()).collect();
    if alnum.is_empty() {
        return false;
    }
    let digits = alnum.iter().filter(|c| c.is_ascii_digit()).count();
    digits * 2 >= alnum.len()
}

//==============================================================
// [bong][2026-12-02] 상자 찾기 (PDF구조개선 설계서 4-1) — 표가 아닌 닫힌 테두리 상자
//=> 단계 상자(① 요소기술 도출 …) · 테두리 글 상자는 1열이라 build 가 표로 받지 않고 버린다.
//   버리기 전에 한 번 더 보고 아래 조건을 모두 채우면 "상자"로 돌려준다 — pdf.rs 가 상자 글을 본문에서 빼
//   블록 하나로 묶는다.
//    1) 바깥 테두리가 닫힌 사각형 — 위 · 아래 가로선, 왼 · 오른 세로선이 각 변의 BOX_EDGE_COVER 이상을 덮음
//    2) 안쪽이 1열이거나 칸이 2개 이하
//    3) 안쪽 글자(공백 아님) ≥ BOX_MIN_CHARS
//    4) 면적 ≤ 쪽 면적의 BOX_MAX_AREA, 높이 ≤ 쪽 높이의 BOX_MAX_HEIGHT (쪽 테두리 · 본문 전체를 감싼 틀 제외)
//    5) 표 안에 들어 있지 않음
//==============================================================
pub const BOX_MIN_CHARS: usize = 10;      // 상자 안 글자가 이보다 적으면 장식(빈 칸 · 아이콘 틀)
pub const BOX_MAX_AREA: f64 = 0.6;        // 쪽 면적의 이 비율을 넘는 틀은 쪽 테두리
pub const BOX_MAX_HEIGHT: f64 = 0.7;      // 쪽 높이의 이 비율을 넘는 틀은 본문 전체를 감싼 틀
pub const BOX_EDGE_COVER: f64 = 0.9;      // 바깥 변의 이 비율 이상이 선으로 덮여야 닫힌 테두리
const BOX_MAX_CELLS: usize = 2;           // 1열이 아니면 칸이 이 수 이하일 때만 상자
pub const BOX_EDGE_BAND: f64 = 0.12;      // 쪽 맨 위 · 아래 이 비율 띠 안에 다 든 틀은 머리말 · 꼬리말 띠(Keysight 머리말 상자) — 상자 아님
const STRIP_MIN_WIDTH: f64 = 0.5;         // 한 줄짜리 틀이 쪽 폭의 이 비율 이상이면 그림 · 표 제목 띠(caption)
const STRIP_MAX_CHARS: usize = 40;        // 제목 띠 글자 상한 — 넘으면 한 줄 글 상자
const LINE_TOL: f64 = 2.0;                // 기준선 차가 이 안이면 같은 줄

//------------------------------------------------------------------
// 찾은 상자 하나
// -필드: bbox = (x0, y0, x1, y1) PDF 좌표(y 위로 증가)
// -필드: used = 상자 안 글자 위치(쪽 글 기준) — 본문 줄에서 뺄 글자, 상자 글을 만들 글자
// -필드: strip = 한 줄짜리 넓은 제목 띠(차트 위 `주요 키워드 및 주요특허 분석`) — pdf.rs 가 caption 으로 낸다
//------------------------------------------------------------------
#[derive(Debug, Clone, PartialEq)]
pub struct TextBox {
    pub bbox: (f64, f64, f64, f64),
    pub used: BTreeSet<usize>,
    pub strip: bool,
}

//------------------------------------------------------------------
// 한 직선 위 선분들이 [a, b] 구간을 얼마나 덮는지(비율)
// -in: segs = 선분 목록(좌표, 시작, 끝) / at = 직선 좌표 / a, b = 구간
// -out: 0.0 ~ 1.0
//------------------------------------------------------------------
fn edge_cover(segs: &[Seg], at: f64, a: f64, b: f64) -> f64 {
    // 1) 그 직선 위(TOL 안) 선분을 구간 안으로 자른다
    let mut spans: Vec<(f64, f64)> = vec![];
    for &(s, s0, s1) in segs {
        if (s - at).abs() > TOL {
            continue;
        }
        let lo = s0.max(a);
        let hi = s1.min(b);
        if hi > lo {
            spans.push((lo, hi));
        }
    }
    // 2) 겹치는 선분을 합쳐 덮인 길이를 잰다
    spans.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut covered = 0.0;
    let mut cur: Option<(f64, f64)> = None;
    for (lo, hi) in spans {
        cur = match cur {
            Some((clo, chi)) if lo <= chi + TOL => Some((clo, chi.max(hi))),
            Some((clo, chi)) => {
                covered += chi - clo;
                Some((lo, hi))
            }
            None => Some((lo, hi)),
        };
    }
    if let Some((clo, chi)) = cur {
        covered += chi - clo;
    }
    let length = (b - a).max(1e-6);
    covered / length
}

//------------------------------------------------------------------
// 선 묶음 하나가 상자인지 보고, 상자면 TextBox
// -in: h, v = 가로 · 세로선 / chars = 쪽 글자 / tables = 이미 찾은 표 / page_w, page_h = 쪽 크기(pt)
// -out: Some(TextBox) / 상자가 아니면 None
//------------------------------------------------------------------
fn box_of(h: &[Seg], v: &[Seg], chars: &[CharPos], tables: &[Table], page_w: f64, page_h: f64) -> Option<TextBox> {
    // 1) 바깥 범위
    let x0 = v.iter().map(|s| s.0).fold(f64::MAX, f64::min);
    let x1 = v.iter().map(|s| s.0).fold(f64::MIN, f64::max);
    let y0 = h.iter().map(|s| s.0).fold(f64::MAX, f64::min);
    let y1 = h.iter().map(|s| s.0).fold(f64::MIN, f64::max);
    let width = x1 - x0;
    let height = y1 - y0;
    if width <= MIN_SEG || height <= MIN_SEG {
        return None;
    }
    // 2) 크기 — 쪽 테두리 · 본문 전체 틀 제외 (쪽 크기를 모르면 이 조건은 건너뛴다)
    if page_w > 0.0 && page_h > 0.0 {
        let too_big = width * height > page_w * page_h * BOX_MAX_AREA;
        let too_tall = height > page_h * BOX_MAX_HEIGHT;
        if too_big || too_tall {
            return None;
        }
        // 머리말 · 꼬리말 띠 안의 틀(쪽마다 되풀이되는 머리말 상자)
        let in_top_band = y0 >= page_h * (1.0 - BOX_EDGE_BAND);
        let in_bottom_band = y1 <= page_h * BOX_EDGE_BAND;
        if in_top_band || in_bottom_band {
            return None;
        }
    }
    // 3) 닫힌 테두리 — 네 변이 모두 선으로 덮임
    let closed = edge_cover(h, y0, x0, x1) >= BOX_EDGE_COVER
        && edge_cover(h, y1, x0, x1) >= BOX_EDGE_COVER
        && edge_cover(v, x0, y0, y1) >= BOX_EDGE_COVER
        && edge_cover(v, x1, y0, y1) >= BOX_EDGE_COVER;
    if !closed {
        return None;
    }
    // 4) 안쪽 칸 — 1열이거나 칸 2개 이하
    let ys = cluster(&h.iter().map(|s| s.0).collect::<Vec<_>>());
    let xs = cluster(&v.iter().map(|s| s.0).collect::<Vec<_>>());
    let n_cols = xs.len().saturating_sub(1);
    let n_rows = ys.len().saturating_sub(1);
    let one_column = n_cols <= 1;
    if !one_column && n_cols * n_rows > BOX_MAX_CELLS {
        return None;
    }
    // 5) 표 안에 든 틀이 아님
    for t in tables {
        let (tx0, ty0, tx1, ty1) = t.bbox;
        let inside = x0 >= tx0 - TOL && x1 <= tx1 + TOL && y0 >= ty0 - TOL && y1 <= ty1 + TOL;
        if inside {
            return None;
        }
    }
    // 6) 안쪽 글자 — 가로는 글자 상자 가운데, 세로는 기준선(표 셀과 같은 규칙)
    let mut used: BTreeSet<usize> = BTreeSet::new();
    let mut ink: usize = 0;
    let mut digits: usize = 0;
    for cp in chars {
        let inside = x0 <= cp.cx && cp.cx <= x1 && y0 <= cp.y && cp.y <= y1;
        if !inside {
            continue;
        }
        used.insert(cp.pos);
        if !pyutil::is_space(cp.ch) && cp.ch != '\u{fffe}' && cp.ch != '\u{ffff}' {
            ink += 1;
            if cp.ch.is_ascii_digit() {
                digits += 1;
            }
        }
    }
    if ink < BOX_MIN_CHARS {
        return None;
    }
    // 숫자가 절반 이상이면 차트 수치 틀(`4,350.3 4,139.6 3,218.1`) — 상자 아님
    if digits * 2 >= ink {
        return None;
    }
    // 7) 한 줄짜리 틀 — 넓고 짧으면 그림 · 표 제목 띠, 좁으면 그림 속 칸(상자 아님 — 본문 줄로 둔다)
    let mut baselines: Vec<f64> = vec![];
    for cp in chars {
        if used.contains(&cp.pos) && !pyutil::is_space(cp.ch) {
            baselines.push(cp.y);
        }
    }
    let lowest = baselines.iter().cloned().fold(f64::MAX, f64::min);
    let highest = baselines.iter().cloned().fold(f64::MIN, f64::max);
    let one_line = highest - lowest <= LINE_TOL;
    let mut strip = false;
    if one_line {
        let wide = page_w <= 0.0 || width >= page_w * STRIP_MIN_WIDTH;
        if !wide || ink > STRIP_MAX_CHARS {
            return None;
        }
        strip = true;
    }
    Some(TextBox { bbox: (x0, y0, x1, y1), used, strip })
}

//------------------------------------------------------------------
// 표 후보들 → 상자 (진입점)
//=> 표로 받은 후보와 표 안쪽은 빼고, 남은 후보 중 상자 조건을 채운 것만. 위(y 큰 쪽) → 왼쪽 순서
//   상자끼리 겹치면(안쪽 상자 · 겹친 틀) 큰 것 하나만 남긴다 — 같은 글자가 두 상자에 들어가지 않게
//
// -in: comps = components 결과 / chars = 쪽 글자 / tables = tables_from 결과 / page_w, page_h = 쪽 크기
// -out: 상자 목록
//------------------------------------------------------------------
pub fn boxes_from(comps: &[(Vec<Seg>, Vec<Seg>)], chars: &[CharPos], tables: &[Table], page_w: f64, page_h: f64) -> Vec<TextBox> {
    // 1) 후보마다 상자 판정
    let mut found: Vec<TextBox> = vec![];
    for (h, v) in comps {
        if let Some(b) = box_of(h, v, chars, tables, page_w, page_h) {
            found.push(b);
        }
    }
    // 2) 글자를 나눠 가지는 상자는 큰 것(글자 많은 것)만
    found.sort_by(|a, b| b.used.len().cmp(&a.used.len()));
    let mut kept: Vec<TextBox> = vec![];
    for b in found {
        let shares = kept.iter().any(|k| k.used.iter().any(|p| b.used.contains(p)));
        if !shares {
            kept.push(b);
        }
    }
    // 3) 위 → 왼쪽 순서
    kept.sort_by(|a, b| {
        let by_top = b.bbox.3.partial_cmp(&a.bbox.3).unwrap_or(std::cmp::Ordering::Equal);
        by_top.then(a.bbox.0.partial_cmp(&b.bbox.0).unwrap_or(std::cmp::Ordering::Equal))
    });
    kept
}

//==============================================================
// [bong][2026-12-02] 상자 제목 떼기 — 상자 본문보다 확실히 큰 맨 앞 줄(옆 상자 제목)은 상자 밖 보통 줄로 돌린다
//=> 연준 보고서 옆 상자 `More on the Federal Reserve’s Monitoring Efforts`(14pt, 본문 9pt)가 상자 글에 묻혀
//   제목이 될 수 없던 것(영문 정답지 fed_p5). 뗀 줄이 제목인지는 제목 판정 v2 가 정한다(제목 스타일이 아니면 문단).
//   한국어 단계 상자처럼 제목 줄이 본문과 크기가 비슷하면 떼지 않는다 — 상자 하나 = 블록 하나 그대로.
//==============================================================
const BOX_TITLE_RATIO: f64 = 1.3;       // 제목 줄 글자 높이가 상자 본문(가운데값)의 이 배 이상
const BOX_TITLE_MAX_LINES: usize = 3;   // 제목은 맨 앞 이 줄 수까지
const BOX_TITLE_MAX_CHARS: usize = 100; // 제목 글 길이 상한(이어 붙인 것)
const BOX_BODY_MIN_LINES: usize = 3;    // 상자 본문이 이 줄 수 이상일 때만(짧은 상자는 제목 · 본문 구분이 불안)

//------------------------------------------------------------------
// 상자마다 제목 줄 글자를 used 에서 뺀다
// -in : boxes = 상자 목록(바뀜) / text = 쪽 글 / line_heights = 쪽 줄마다 글자 높이(pdfium 줄 모양, 모르면 None)
// -out: 없음(boxes 의 used 가 줄어듦)
//------------------------------------------------------------------
pub fn split_box_titles(boxes: &mut [TextBox], text: &str, line_heights: &[Option<f64>]) {
    let chars: Vec<char> = text.chars().collect();
    // 0) 글자 위치 → 쪽 줄 번호 (pdf.rs split_lines 와 같은 규칙: \r\n 은 하나)
    let mut line_of: Vec<usize> = Vec::with_capacity(chars.len());
    let mut line_no: usize = 0;
    let mut k: usize = 0;
    while k < chars.len() {
        line_of.push(line_no);
        let ch = chars[k];
        if ch == '\r' && k + 1 < chars.len() && chars[k + 1] == '\n' {
            line_of.push(line_no);
            k += 2;
            line_no += 1;
            continue;
        }
        if ch == '\r' || ch == '\n' {
            line_no += 1;
        }
        k += 1;
    }
    for b in boxes.iter_mut() {
        if b.strip {
            continue; // 한 줄짜리 제목 띠는 그대로(caption)
        }
        // 1) 상자 글자를 줄로 나누기 — 사이에 줄바꿈이 있으면 새 줄
        let mut box_lines: Vec<Vec<usize>> = vec![vec![]];
        let mut prev: Option<usize> = None;
        for &pos in b.used.iter() {
            if pos >= chars.len() {
                continue;
            }
            if let Some(before) = prev {
                let has_break = chars[before + 1..pos].iter().any(|c| *c == '\r' || *c == '\n');
                if has_break {
                    box_lines.push(vec![]);
                }
            }
            box_lines.last_mut().unwrap().push(pos);
            prev = Some(pos);
        }
        // 2) 상자 줄마다 글자 높이 — 그 줄 첫 글자가 있는 쪽 줄의 높이(모르면 0)
        //    => 상자 줄이 쪽 줄과 같은 줄이 아닐 수도 있다(상자 옆 본문과 한 쪽 줄로 묶인 경우) — 그때는 그 쪽 줄 높이
        let mut line_sizes: Vec<f64> = vec![];
        for line in &box_lines {
            let mut height: f64 = 0.0;
            if let Some(&first) = line.first() {
                let page_line = line_of[first];
                height = line_heights.get(page_line).copied().flatten().unwrap_or(0.0);
            }
            line_sizes.push(height);
        }
        // 3) 맨 앞에서 본문보다 확실히 큰 줄 수 세기 — 본문 높이 = 맨 앞 줄을 뺀 나머지 줄의 가운데값
        let mut rest: Vec<f64> = line_sizes.iter().skip(1).copied().filter(|v| *v > 0.0).collect();
        let body_size = median_of(&mut rest);
        if body_size <= 0.0 {
            continue;
        }
        let mut n_title: usize = 0;
        for size in line_sizes.iter().take(BOX_TITLE_MAX_LINES) {
            if *size >= body_size * BOX_TITLE_RATIO {
                n_title += 1;
            } else {
                break;
            }
        }
        if n_title == 0 {
            continue;
        }
        // 4) 조건 확인 — 본문 줄 수 · 제목 길이 · 글머리 기호 아님 · 글자 있음
        let body_lines = box_lines.len() - n_title;
        let mut title_text = String::new();
        for line in box_lines.iter().take(n_title) {
            for &pos in line {
                title_text.push(chars[pos]);
            }
            title_text.push(' ');
        }
        let title_trimmed = title_text.trim();
        let title_len = title_trimmed.chars().count();
        let starts_with_bullet = title_trimmed.starts_with(['•', '·', '▪', '-', '–', '○', '●']);
        let has_letters = title_trimmed.chars().any(|c| c.is_alphabetic());
        let ok = body_lines >= BOX_BODY_MIN_LINES && title_len <= BOX_TITLE_MAX_CHARS && !starts_with_bullet && has_letters;
        if !ok {
            continue;
        }
        // [디버그] SDP_DEBUG_BOXES 가 있으면 뗀 상자 제목을 표준 오류로(영향 범위 확인용)
        if std::env::var_os("SDP_DEBUG_BOXES").is_some() {
            eprintln!("BOX_TITLE {} / 본문 높이 {:.1}", title_trimmed, body_size);
        }
        // 5) 제목 줄 글자를 상자에서 뺀다 → 쪽 본문 줄로 남는다
        for line in box_lines.iter().take(n_title) {
            for pos in line {
                b.used.remove(pos);
            }
        }
    }
}

// 가운데값(빈 목록이면 0)
fn median_of(values: &mut Vec<f64>) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    values[values.len() / 2]
}
//==============================================================

#[cfg(test)]
mod box_tests {
    use super::*;

    // [bong][2026-12-02] 점선 잇기 — 1.2pt 간격 0.5pt 점 50개는 가로선 하나, 세로 점선도, 멀리 떨어진 점은 안 이음
    // [bong][2026-12-02] 상자 본문보다 확실히 큰 맨 앞 줄은 상자에서 떼고, 크기가 비슷하면 그대로
    #[test]
    fn box_title_split_only_when_bigger() {
        let text = "More on\nSee the section\nof the website\nfor details\nand more";
        let heights = vec![Some(14.0), Some(9.0), Some(9.0), Some(9.0), Some(9.0)]; // 쪽 줄마다 높이 — 첫 줄만 14
        let mut used: BTreeSet<usize> = BTreeSet::new();
        for (k, c) in text.chars().enumerate() {
            if c != '\n' {
                used.insert(k);
            }
        }
        let mut boxes = vec![TextBox { bbox: (0.0, 0.0, 100.0, 100.0), used: used.clone(), strip: false }];
        split_box_titles(&mut boxes, text, &heights);
        assert!(!boxes[0].used.contains(&0)); // 제목 글자는 빠짐
        assert!(boxes[0].used.contains(&8));  // 본문 글자는 남음
        // 크기가 같으면 그대로
        let mut same = vec![TextBox { bbox: (0.0, 0.0, 100.0, 100.0), used: used.clone(), strip: false }];
        split_box_titles(&mut same, text, &vec![Some(9.0); 5]);
        assert_eq!(same[0].used, used);
    }

    #[test]
    fn dots_join_into_lines() {
        let mut dots: Vec<(f64, f64, f64)> = vec![];
        for k in 0..50 {
            dots.push((100.0 + k as f64 * 1.2, 300.0, 0.5)); // 가로 점선 (100 ~ 159)
        }
        for k in 0..40 {
            dots.push((278.0, 400.0 + k as f64 * 1.2, 0.0)); // 세로 점선 — 길이 0 인 점
        }
        dots.push((500.0, 300.0, 0.5)); // 외딴 점
        let (h, v) = join_dots(&dots);
        assert_eq!(h.len(), 1);
        assert!((h[0].0 - 300.0).abs() < 0.01 && h[0].1 < 100.0 && h[0].2 > 158.0);
        assert_eq!(v.len(), 1);
        assert!((v[0].0 - 278.0).abs() < 0.01);
    }

    // 점 몇 개(20pt 미만)는 선이 아니다
    #[test]
    fn few_dots_are_not_line() {
        let dots: Vec<(f64, f64, f64)> = (0..5).map(|k| (100.0 + k as f64 * 1.2, 300.0, 0.5)).collect();
        let (h, v) = join_dots(&dots);
        assert!(h.is_empty() && v.is_empty());
    }

    // 사각형 테두리(가로 2 · 세로 2) + 가운데 가로 구분선
    fn frame(x0: f64, y0: f64, x1: f64, y1: f64, mid: Option<f64>) -> (Vec<Seg>, Vec<Seg>) {
        let mut h = vec![(y0, x0, x1), (y1, x0, x1)];
        if let Some(m) = mid {
            h.push((m, x0, x1));
        }
        let v = vec![(x0, y0, y1), (x1, y0, y1)];
        (h, v)
    }

    // 글자 n 개를 (x, y) 부터 가로로 늘어놓기(pos 는 from 부터)
    fn text_at(x: f64, y: f64, n: usize, from: usize) -> Vec<CharPos> {
        (0..n).map(|k| CharPos { ch: '가', cx: x + k as f64 * 10.0, y, pos: from + k, x0: x + k as f64 * 10.0, x1: x + k as f64 * 10.0 }).collect()
    }

    // 1열 단계 상자(제목 칸 + 글 칸)는 상자, 글자는 상자 안 것만
    #[test]
    fn one_column_frame_is_box() {
        let comps = vec![frame(58.0, 517.0, 161.0, 613.0, Some(581.0))];
        let mut chars = text_at(65.0, 590.0, 6, 0);    // 제목 칸
        chars.extend(text_at(65.0, 550.0, 8, 6));      // 글 칸
        chars.extend(text_at(300.0, 550.0, 5, 14));    // 상자 밖
        let boxes = boxes_from(&comps, &chars, &[], 595.0, 842.0);
        assert_eq!(boxes.len(), 1);
        assert_eq!(boxes[0].used.len(), 14);
        assert!(!boxes[0].used.contains(&14));
    }

    // 글자가 10자 미만인 틀은 장식 — 상자 아님
    #[test]
    fn small_text_frame_is_not_box() {
        let comps = vec![frame(58.0, 500.0, 161.0, 600.0, None)];
        let chars = text_at(65.0, 550.0, 5, 0);
        assert!(boxes_from(&comps, &chars, &[], 595.0, 842.0).is_empty());
    }

    // 쪽 거의 전체를 감싼 틀은 쪽 테두리 — 상자 아님
    #[test]
    fn page_frame_is_not_box() {
        let comps = vec![frame(20.0, 20.0, 575.0, 820.0, None)];
        let chars = text_at(65.0, 550.0, 30, 0);
        assert!(boxes_from(&comps, &chars, &[], 595.0, 842.0).is_empty());
    }

    // 막대 차트처럼 세로선이 여럿인 격자(칸 3개↑)는 상자 아님
    #[test]
    fn multi_column_grid_is_not_box() {
        let h = vec![(500.0, 50.0, 350.0), (600.0, 50.0, 350.0)];
        let v = vec![(50.0, 500.0, 600.0), (150.0, 500.0, 600.0), (250.0, 500.0, 600.0), (350.0, 500.0, 600.0)];
        let chars = text_at(60.0, 550.0, 20, 0);
        assert!(boxes_from(&[(h, v)], &chars, &[], 595.0, 842.0).is_empty());
    }

    // 한쪽 변이 열린 틀(세로선이 반만 있음)은 닫힌 상자가 아님
    #[test]
    fn open_frame_is_not_box() {
        let h = vec![(500.0, 50.0, 300.0), (600.0, 50.0, 300.0)];
        let v = vec![(50.0, 500.0, 600.0), (300.0, 500.0, 540.0)];
        let chars = text_at(60.0, 550.0, 20, 0);
        assert!(boxes_from(&[(h, v)], &chars, &[], 595.0, 842.0).is_empty());
    }

    // 표 안에 든 틀은 상자가 아니다(표 칸이 상자로 다시 잡히지 않게)
    #[test]
    fn frame_inside_table_is_not_box() {
        let comps = vec![frame(60.0, 510.0, 160.0, 590.0, None)];
        let chars = text_at(65.0, 550.0, 12, 0);
        let table = Table { rows: vec![], bbox: (50.0, 500.0, 400.0, 700.0), used: BTreeSet::new(), regular: false };
        assert!(boxes_from(&comps, &chars, &[table], 595.0, 842.0).is_empty());
    }

    // 숫자 위주 틀(차트 수치)은 상자 아님
    #[test]
    fn number_frame_is_not_box() {
        let comps = vec![frame(90.0, 280.0, 400.0, 420.0, None)];
        let chars: Vec<CharPos> = "4,350.3 4,139.6 3,218.1".chars().enumerate()
            .map(|(k, ch)| CharPos { ch, cx: 100.0 + k as f64 * 8.0, y: 350.0 + (k / 8) as f64 * 20.0, pos: k, x0: 100.0 + k as f64 * 8.0, x1: 100.0 + k as f64 * 8.0 }).collect();
        assert!(boxes_from(&comps, &chars, &[], 595.0, 842.0).is_empty());
    }

    // [bong][2026-12-02] 바깥 세로선 없는 가로선 표 — 가로선 4개 + 안쪽 세로선 1개 → 2열 표
    #[test]
    fn hline_table_without_outer_verticals() {
        let h: Vec<Seg> = [700.0, 680.0, 660.0, 640.0].iter().map(|&y| (y, 57.0, 538.0)).collect();
        let v = vec![(490.0, 640.0, 700.0)];
        let mut chars = vec![];
        let rows = [("IPC 분류 이름", "건수"), ("디지털 데이터처리", "594"), ("이미지 데이터 처리", "33")];
        let mut pos = 0;
        for (r, (left, right)) in rows.iter().enumerate() {
            let y = 690.0 - r as f64 * 20.0;
            for (k, ch) in left.chars().enumerate() {
                chars.push(CharPos { ch, cx: 70.0 + k as f64 * 9.0, y, pos, x0: 70.0 + k as f64 * 9.0, x1: 70.0 + k as f64 * 9.0 });
                pos += 1;
            }
            for (k, ch) in right.chars().enumerate() {
                chars.push(CharPos { ch, cx: 500.0 + k as f64 * 6.0, y, pos, x0: 500.0 + k as f64 * 6.0, x1: 500.0 + k as f64 * 6.0 });
                pos += 1;
            }
        }
        let tables = hline_tables(&h, &v, &chars, &[]);
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].rows[1], vec!["디지털 데이터처리".to_string(), "594".to_string()]);
    }

    // 안쪽 세로선이 없는 가로선 무리(문단 사이 줄 · 밑줄)는 표 아님
    #[test]
    fn hlines_without_inner_vertical_are_not_table() {
        let h: Vec<Seg> = [700.0, 680.0, 660.0, 640.0].iter().map(|&y| (y, 57.0, 538.0)).collect();
        let chars: Vec<CharPos> = (0..30).map(|k| CharPos { ch: '가', cx: 70.0 + k as f64 * 9.0, y: 690.0, pos: k, x0: 70.0 + k as f64 * 9.0, x1: 70.0 + k as f64 * 9.0 }).collect();
        assert!(hline_tables(&h, &[], &chars, &[]).is_empty());
    }

    // [bong][2026-12-02] 7pt 안의 이웃 경계는 사이에 글자가 없을 때만 한 경계
    #[test]
    fn close_boundaries_merge_without_text_between() {
        let groups = merge_close(&[72.0, 78.0, 138.0, 144.0], &[100.0]);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].1, vec![72.0, 78.0]);
        let kept = merge_close(&[72.0, 78.0], &[75.0]); // 사이에 글자 → 따로
        assert_eq!(kept.len(), 2);
    }

    // [bong][2026-12-02] 선 없는 표 — 연도 | 값 | 값 세 칸 다섯 줄은 표, 줄글은 표 아님
    fn word(text: &str, x: f64, y: f64, pos: &mut usize, out: &mut Vec<CharPos>) {
        for (k, ch) in text.chars().enumerate() {
            let x0 = x + k as f64 * 5.0;
            out.push(CharPos { ch, cx: x0 + 2.0, y, pos: *pos, x0, x1: x0 + 4.0 });
            *pos += 1;
        }
    }

    #[test]
    fn borderless_numeric_table() {
        let mut chars = vec![];
        let mut pos = 0;
        word("Year", 58.0, 700.0, &mut pos, &mut chars);
        word("Firm", 170.0, 700.0, &mut pos, &mut chars);
        word("New", 380.0, 700.0, &mut pos, &mut chars);
        for (k, (a, b, c)) in [("2012", "10%", "7%"), ("2013", "6%", "8%"), ("2014", "7%", "5%"), ("2015", "3%", "2%")].iter().enumerate() {
            let y = 682.0 - k as f64 * 18.0;
            word(a, 58.0, y, &mut pos, &mut chars);
            word(b, 173.0, y, &mut pos, &mut chars);
            word(c, 380.0, y, &mut pos, &mut chars);
        }
        let tables = text_tables(&chars, &BTreeSet::new());
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].rows[1], vec!["2012".to_string(), "10%".to_string(), "7%".to_string()]);
    }

    #[test]
    fn prose_is_not_borderless_table() {
        let mut chars = vec![];
        let mut pos = 0;
        for k in 0..6 {
            let y = 700.0 - k as f64 * 14.0;
            word("This is a long sentence of body", 58.0, y, &mut pos, &mut chars);
            word("text that continues here again", 300.0, y, &mut pos, &mut chars);
        }
        assert!(text_tables(&chars, &BTreeSet::new()).is_empty());
    }

    // [bong][2026-12-02] 점선 없는 목차(제목 | 쪽 번호) · 번호 목록(번호 | 글)은 선 없는 표가 아니다
    #[test]
    fn toc_and_numbered_list_are_not_borderless_tables() {
        let mut chars = vec![];
        let mut pos = 0;
        for (k, (t, n)) in [("Executive Summary", "4"), ("Legal Framework", "6"), ("Election Board", "11"), ("Civil Society", "15")].iter().enumerate() {
            let y = 700.0 - k as f64 * 16.0;
            word(t, 72.0, y, &mut pos, &mut chars);
            word(n, 500.0, y, &mut pos, &mut chars);
        }
        assert!(text_tables(&chars, &BTreeSet::new()).is_empty());
        let mut chars = vec![];
        let mut pos = 0;
        for k in 0..4 {
            let y = 700.0 - k as f64 * 16.0;
            word(&format!("{}.", k + 2), 72.0, y, &mut pos, &mut chars);
            word("Look into the eyepiece", 110.0, y, &mut pos, &mut chars);
        }
        assert!(text_tables(&chars, &BTreeSet::new()).is_empty());
    }

    // 좁은 여러 단 줄글(칸마다 낱말 많음)은 선 없는 표가 아니다
    #[test]
    fn narrow_column_prose_is_not_borderless_table() {
        let mut chars = vec![];
        let mut pos = 0;
        for k in 0..5 {
            let y = 700.0 - k as f64 * 12.0;
            word("is to be used as a", 60.0, y, &mut pos, &mut chars);
            word("shall be under no ob", 220.0, y, &mut pos, &mut chars);
            word("the terms of use of", 380.0, y, &mut pos, &mut chars);
        }
        assert!(text_tables(&chars, &BTreeSet::new()).is_empty());
    }

    // 쪽 맨 위 띠 안의 틀(머리말 상자)은 상자 아님
    #[test]
    fn header_band_frame_is_not_box() {
        let comps = vec![frame(72.0, 760.0, 540.0, 800.0, None)];
        let mut chars = text_at(80.0, 785.0, 12, 0);
        chars.extend(text_at(80.0, 770.0, 12, 12));
        assert!(boxes_from(&comps, &chars, &[], 595.0, 842.0).is_empty());
    }

    // 한 줄짜리 넓은 틀은 제목 띠(strip), 한 줄짜리 좁은 틀은 상자 아님
    #[test]
    fn one_line_frames() {
        let wide = vec![frame(58.0, 600.0, 540.0, 623.0, None)];
        let chars = text_at(200.0, 608.0, 12, 0);
        let boxes = boxes_from(&wide, &chars, &[], 595.0, 842.0);
        assert_eq!(boxes.len(), 1);
        assert!(boxes[0].strip);
        let narrow = vec![frame(100.0, 140.0, 240.0, 156.0, None)];
        let chars = text_at(105.0, 147.0, 12, 0);
        assert!(boxes_from(&narrow, &chars, &[], 595.0, 842.0).is_empty());
    }
}

