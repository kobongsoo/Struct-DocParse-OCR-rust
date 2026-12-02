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
const MAX_EXPAND: f64 = 2.5; // 병합 셀을 펼친 글이 원래 글의 이 배를 넘으면 레이아웃 격자

static LEADER: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?:\.{3,}|·{3,}|…{2,}|-{4,})\s*\d{0,4}").unwrap());

// 선 하나 — (좌표, 시작, 끝). 가로선은 (y, x0, x1), 세로선은 (x, y0, y1). PDF 좌표(y 는 위로 증가)
pub type Seg = (f64, f64, f64);

//------------------------------------------------------------------
// 글자 하나의 위치
// -필드: ch  = 글자
// -필드: cx  = 글자 상자 가로 중심
// -필드: y   = 기준선(쉼표처럼 낮은 글자도 같은 줄로)
// -필드: pos = 쪽 글(get_text_range) 안의 글자 위치
//------------------------------------------------------------------
pub struct CharPos {
    pub ch: char,
    pub cx: f64,
    pub y: f64,
    pub pos: usize,
}

//------------------------------------------------------------------
// 찾은 표 하나
// -필드: rows = 행 × 칸 글자(병합 셀은 펼쳐 같은 글자로 채움)
// -필드: bbox = (x0, y0, x1, y1)
// -필드: used = 셀에 들어간 글자 위치(쪽 글 기준) — 본문 줄에서 뺄 글자
//------------------------------------------------------------------
pub struct Table {
    pub rows: Vec<Vec<String>>,
    pub bbox: (f64, f64, f64, f64),
    pub used: BTreeSet<usize>,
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
    let mut ys = cluster(&h.iter().map(|s| s.0).collect::<Vec<_>>());
    ys.reverse(); // 위 → 아래
    let xs = cluster(&v.iter().map(|s| s.0).collect::<Vec<_>>()); // 왼쪽 → 오른쪽
    if ys.len() < 2 || xs.len() < 3 {
        return None;
    }
    let (nr, nc) = (ys.len() - 1, xs.len() - 1);
    let id = |r: usize, c: usize| r * nc + c;
    let mut par: Vec<usize> = (0..nr * nc).collect();
    for r in 0..nr {
        for c in 0..nc {
            // 오른쪽 경계선이 없으면 옆 칸과, 아래 경계선이 없으면 아래 칸과 같은 셀
            if c + 1 < nc && !has_line(v, xs[c + 1], ys[r + 1], ys[r]) {
                let a = root(&par, id(r, c + 1));
                par[a] = root(&par, id(r, c));
            }
            if r + 1 < nr && !has_line(h, ys[r + 1], xs[c], xs[c + 1]) {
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
    Some(Table { rows: out_rows, bbox: (xs[0], ys[nr], xs[nc], ys[0]), used })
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
fn looks_like_table(rows: &[Vec<String>]) -> bool {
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
    if lens[lens.len() / 2] > MAX_MEDIAN_CELL {
        return false;
    }
    if *lens.last().unwrap() as f64 > total as f64 * MAX_ONE_CELL {
        return false;
    }
    if distinct.keys().filter(|c| LEADER.is_match(c)).count() >= 2 {
        return false;
    }
    true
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
        .filter(|t| looks_like_table(&t.rows))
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
    if looks_like_table(&table.rows) { Some(table) } else { None }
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

#[cfg(test)]
mod box_tests {
    use super::*;

    // [bong][2026-12-02] 점선 잇기 — 1.2pt 간격 0.5pt 점 50개는 가로선 하나, 세로 점선도, 멀리 떨어진 점은 안 이음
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
        (0..n).map(|k| CharPos { ch: '가', cx: x + k as f64 * 10.0, y, pos: from + k }).collect()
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
        let table = Table { rows: vec![], bbox: (50.0, 500.0, 400.0, 700.0), used: BTreeSet::new() };
        assert!(boxes_from(&comps, &chars, &[table], 595.0, 842.0).is_empty());
    }

    // 숫자 위주 틀(차트 수치)은 상자 아님
    #[test]
    fn number_frame_is_not_box() {
        let comps = vec![frame(90.0, 280.0, 400.0, 420.0, None)];
        let chars: Vec<CharPos> = "4,350.3 4,139.6 3,218.1".chars().enumerate()
            .map(|(k, ch)| CharPos { ch, cx: 100.0 + k as f64 * 8.0, y: 350.0 + (k / 8) as f64 * 20.0, pos: k }).collect();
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
                chars.push(CharPos { ch, cx: 70.0 + k as f64 * 9.0, y, pos });
                pos += 1;
            }
            for (k, ch) in right.chars().enumerate() {
                chars.push(CharPos { ch, cx: 500.0 + k as f64 * 6.0, y, pos });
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
        let chars: Vec<CharPos> = (0..30).map(|k| CharPos { ch: '가', cx: 70.0 + k as f64 * 9.0, y: 690.0, pos: k }).collect();
        assert!(hline_tables(&h, &[], &chars, &[]).is_empty());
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
