//------------------------------------------------------------------
// PDF 쪽 안 줄 읽기 순서 — 배치로 다시 놓기 (재귀 XY 자르기)
//=> pdfium 은 줄을 콘텐츠 스트림 순서로 낸다. 2단 문서 · 그림 캡션 · 각주가 있는 쪽은 오른쪽 단이 먼저 나오거나
//   쪽 맨 위 캡션이 본문 뒤로, 쪽 맨 아래 각주가 본문 가운데로 들어갔다(영문 벤치 dev 043 · 015 · 066).
//   여기서는 줄 상자(x0, x1, top, bottom)만 보고 사람이 읽는 순서를 만든다.
//    1) 영역마다 세로 빈 띠(단 사이)로 먼저 자른다 — 양쪽에 줄이 COLUMN_MIN_LINES 이상이고, 가장 넓은 띠
//    2) 세로로 못 자르면 가로 빈 띠로 자른다 — 가장 큰 빈 띠의 H_CUT_SHARE 이상인 띠만(제목 · 문단 · 각주 사이).
//       줄 사이 좁은 빈 띠까지 다 자르면 같은 높이의 왼쪽 · 오른쪽 단 줄이 번갈아 나온다
//    3) 둘 다 못 자르면 위 → 아래, 같은 높이면 왼쪽 → 오른쪽
//   결과는 위 → 아래, 왼쪽 단 → 오른쪽 단. pdfium 은 부르지 않는다(단위 시험 가능).
//
// 호출 예시
//   let order = pdflayout::order_lines(&boxes); // boxes[i] = Some(LineBox) / 없으면 None(맨 뒤에 원래 순서로)
//------------------------------------------------------------------

const V_GAP_MIN: f64 = 8.0;          // 세로 빈 띠가 이보다 좁으면 단 사이가 아니다(pt)
const COLUMN_MIN_LINES: usize = 2;   // 세로로 자를 때 양쪽에 있어야 하는 줄 수
const H_CUT_SHARE: f64 = 0.75;       // 가로로 자를 때 가장 큰 빈 띠의 이 비율 이상인 띠만 자른다
const H_GAP_MIN: f64 = 0.5;          // 가로 빈 띠가 이보다 좁으면 빈 띠로 보지 않는다(pt)
const ROW_OVERLAP: f64 = 0.5;        // 세로로 이 비율 이상 겹치는 줄 조각은 한 행
const WIDE_SHARE: f64 = 0.6;         // 영역 폭의 이 비율을 넘는 줄은 '넓은 줄'(단을 가로지를 수 있음)
const WIDE_MAX_SHARE: f64 = 0.1;     // 단을 가로지르는 넓은 줄이 영역 줄의 이 비율 이하면 빼고 단을 찾는다
const WIDE_MAX_COUNT: usize = 2;     // 빼고 볼 넓은 줄은 이 수까지
const TEXT_COL_MIN_LINES: usize = 3; // 넓은 줄을 빼고 나눈 단은 양쪽 모두 줄이 이만큼 이상(글 단다워야)
const TEXT_COL_SPAN: f64 = 0.5;      // …양쪽 모두 영역 높이의 이 비율 이상에 걸쳐야
const TEXT_COL_WIDTH: f64 = 0.3;     // …양쪽 모두 줄 폭 중앙값이 영역 폭의 이 비율 이상(짧은 차트 글은 단이 아님)
const VERTICAL_TEXT_RATIO: f64 = 3.0; // 줄 높이가 보통 줄의 이 배를 넘고 폭보다 높으면 세로 글(여백의 arXiv 도장 등)

//------------------------------------------------------------------
// 줄 상자 하나 (pdfium 쪽 좌표, y 는 위로 증가)
//------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineBox {
    pub x0: f64,
    pub x1: f64,
    pub top: f64,
    pub bottom: f64,
}

//------------------------------------------------------------------
// [bong][2026-12-02] 세로 글 줄 찾기 — 여백에 세워 찍은 글(arXiv 도장 등)
//=> 줄 높이가 보통 줄(가운데값)의 VERTICAL_TEXT_RATIO 배를 넘고, 폭보다 높으면 세로 글로 본다.
//   읽기 순서(맨 뒤로 보냄)와 제목 판정(빼기 — 영문 정답지 att_p1 · bert_p1 의 arXiv 도장)이 같이 쓴다.
// -in : boxes = 줄마다 상자(None 은 세로 글 아님)
// -out: 줄마다 true = 세로 글
//------------------------------------------------------------------
pub fn vertical_text_lines(boxes: &[Option<LineBox>]) -> Vec<bool> {
    // 1) 보통 줄 높이 = 상자 있는 줄 높이의 가운데값
    let mut heights: Vec<f64> = Vec::new();
    for b in boxes.iter().flatten() {
        heights.push(b.top - b.bottom);
    }
    heights.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let usual = if heights.is_empty() { 0.0 } else { heights[heights.len() / 2] };
    // 2) 줄마다 판정
    let mut flags: Vec<bool> = Vec::with_capacity(boxes.len());
    for b in boxes {
        let is_vertical = match b {
            Some(b) => {
                let h = b.top - b.bottom;                         // 줄 높이
                h > usual * VERTICAL_TEXT_RATIO && h > (b.x1 - b.x0) // 보통 줄보다 훨씬 높고 폭보다 높음
            }
            None => false,
        };
        flags.push(is_vertical);
    }
    flags
}

//------------------------------------------------------------------
// 줄 순서 만들기 (진입점)
// -in : boxes = 줄마다 상자(상자 없는 줄은 None — 맨 뒤에 원래 순서로 붙인다)
// -out: 줄 번호 순서(boxes 와 같은 개수)
//------------------------------------------------------------------
pub fn order_lines(boxes: &[Option<LineBox>]) -> Vec<usize> {
    let with_box: Vec<usize> = (0..boxes.len()).filter(|&i| boxes[i].is_some()).collect();
    // [bong][2026-12-02] 세로 글(여백에 쪽 높이만큼 세운 글)은 빼서 맨 뒤로 — 가로 자르기를 모두 막았다(dev 185)
    let vertical_flags = vertical_text_lines(boxes); // 줄마다 세로 글인지
    let normal: Vec<usize> = with_box.iter().copied().filter(|&i| !vertical_flags[i]).collect();
    let vertical: Vec<usize> = with_box.iter().copied().filter(|&i| vertical_flags[i]).collect();
    let mut out: Vec<usize> = Vec::with_capacity(boxes.len());
    cut(boxes, normal, &mut out);
    out.extend(vertical);
    // 상자 없는 줄은 원래 순서로 맨 뒤
    for i in 0..boxes.len() {
        if boxes[i].is_none() {
            out.push(i);
        }
    }
    out
}

// 영역 하나 자르기(재귀)
fn cut(boxes: &[Option<LineBox>], items: Vec<usize>, out: &mut Vec<usize>) {
    if items.len() <= 1 {
        out.extend(items);
        return;
    }
    // 1) 세로 빈 띠(단 사이)
    if let Some((left, right)) = vertical_cut(boxes, &items) {
        cut(boxes, left, out);
        cut(boxes, right, out);
        return;
    }
    // 1-1) [bong][2026-12-02] 단을 가로지르는 넓은 줄 몇 개(쪽 꼬리말 · pdfium 이 두 단 첫 줄을 한 줄로 붙인 것)를 빼고 단 찾기
    //      => 넓은 줄 하나 때문에 단을 못 나눠 두 단 줄이 번갈아 나오던 것(dev 042)
    if let Some((prefix, left, right, suffix)) = vertical_cut_skipping_wide(boxes, &items) {
        cut(boxes, prefix, out);
        cut(boxes, left, out);
        cut(boxes, right, out);
        cut(boxes, suffix, out);
        return;
    }
    // 2) 가로 빈 띠(큰 것만)
    if let Some(bands) = horizontal_cut(boxes, &items) {
        for band in bands {
            cut(boxes, band, out);
        }
        return;
    }
    // 3) 세로로 겹치는 줄 조각은 한 행(수식 그림이 끼어 기준선이 조금씩 다른 조각) — 행은 위 → 아래, 행 안은 왼쪽 → 오른쪽
    out.extend(rows_in_order(boxes, items));
}

//------------------------------------------------------------------
// [bong][2026-12-02] 행으로 묶어 순서 매기기
//=> 위 끝 큰 순으로 보며, 지금 행과 세로로 ROW_OVERLAP 이상 겹치면 같은 행. 위 끝만으로 줄 세우면
//   `표본조사층(` 과 `)으로 규정한 …` 처럼 한 줄이 수식 때문에 조각난 것이 뒤바뀌었다(국내 정답지 d6_p23)
//------------------------------------------------------------------
fn rows_in_order(boxes: &[Option<LineBox>], items: Vec<usize>) -> Vec<usize> {
    let mut sorted = items;
    sorted.sort_by(|&a, &b| boxes[b].unwrap().top.partial_cmp(&boxes[a].unwrap().top).unwrap_or(std::cmp::Ordering::Equal));
    let mut rows: Vec<(f64, f64, Vec<usize>)> = vec![]; // (행 위, 행 아래, 줄들)
    for i in sorted {
        let b = boxes[i].unwrap();
        let joins = match rows.last() {
            Some((top, bottom, _)) => {
                let overlap = top.min(b.top) - bottom.max(b.bottom);
                let smaller = (top - bottom).min(b.top - b.bottom).max(0.1);
                overlap >= smaller * ROW_OVERLAP
            }
            None => false,
        };
        if joins {
            let row = rows.last_mut().unwrap();
            row.0 = row.0.max(b.top);
            row.1 = row.1.min(b.bottom);
            row.2.push(i);
        } else {
            rows.push((b.top, b.bottom, vec![i]));
        }
    }
    let mut out = vec![];
    for (_, _, mut members) in rows {
        members.sort_by(|&a, &b| boxes[a].unwrap().x0.partial_cmp(&boxes[b].unwrap().x0).unwrap_or(std::cmp::Ordering::Equal));
        out.extend(members);
    }
    out
}

//------------------------------------------------------------------
// [bong][2026-12-02] 넓은 줄을 빼고 세로로 자르기
//=> 영역 폭의 WIDE_SHARE 를 넘는 줄이 영역 줄의 WIDE_MAX_SHARE 이하일 때, 그 줄들을 빼고 단 사이를 찾는다.
//   빼 둔 넓은 줄은 두 단보다 위면 앞(prefix), 아래면 뒤(suffix), 그 사이면 왼쪽 단에 넣는다.
// -out: Some((앞, 왼쪽 단, 오른쪽 단, 뒤)) / 못 자르면 None
//------------------------------------------------------------------
fn vertical_cut_skipping_wide(boxes: &[Option<LineBox>], items: &[usize]) -> Option<(Vec<usize>, Vec<usize>, Vec<usize>, Vec<usize>)> {
    let left_edge = items.iter().map(|&i| boxes[i].unwrap().x0).fold(f64::MAX, f64::min);
    let right_edge = items.iter().map(|&i| boxes[i].unwrap().x1).fold(f64::MIN, f64::max);
    let width = (right_edge - left_edge).max(1.0);
    let is_wide = |i: usize| -> bool { let b = boxes[i].unwrap(); b.x1 - b.x0 > width * WIDE_SHARE };
    let wide: Vec<usize> = items.iter().copied().filter(|&i| is_wide(i)).collect();
    let too_many = wide.len() > WIDE_MAX_COUNT || wide.len() as f64 > (items.len() as f64 * WIDE_MAX_SHARE).max(1.0);
    if wide.is_empty() || too_many {
        return None;
    }
    let narrow: Vec<usize> = items.iter().copied().filter(|&i| !is_wide(i)).collect();
    let (mut left, right) = vertical_cut(boxes, &narrow)?;
    // 양쪽이 글 단다운지 — 줄 수 · 세로 범위 · 줄 폭(차트 글 묶음 두 개를 단으로 착각하지 않게, 국내 정답지 d4_p11 · d4_p33)
    let region_top = items.iter().map(|&i| boxes[i].unwrap().top).fold(f64::MIN, f64::max);
    let region_bottom = items.iter().map(|&i| boxes[i].unwrap().bottom).fold(f64::MAX, f64::min);
    let region_height = (region_top - region_bottom).max(1.0);
    let column_like = |side: &[usize]| -> bool {
        if side.len() < TEXT_COL_MIN_LINES {
            return false;
        }
        let top = side.iter().map(|&i| boxes[i].unwrap().top).fold(f64::MIN, f64::max);
        let bottom = side.iter().map(|&i| boxes[i].unwrap().bottom).fold(f64::MAX, f64::min);
        let mut widths: Vec<f64> = side.iter().map(|&i| { let b = boxes[i].unwrap(); b.x1 - b.x0 }).collect();
        widths.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let median_width = widths[widths.len() / 2];
        (top - bottom) >= region_height * TEXT_COL_SPAN && median_width >= width * TEXT_COL_WIDTH
    };
    if !column_like(&left) || !column_like(&right) {
        return None;
    }
    // 두 단의 위 · 아래 끝
    let col_top = narrow.iter().map(|&i| boxes[i].unwrap().top).fold(f64::MIN, f64::max);
    let col_bottom = narrow.iter().map(|&i| boxes[i].unwrap().bottom).fold(f64::MAX, f64::min);
    let mut prefix = vec![];
    let mut suffix = vec![];
    for i in wide {
        let b = boxes[i].unwrap();
        if b.bottom >= col_top {
            prefix.push(i); // 두 단보다 위(제목 등)
        } else if b.top <= col_bottom {
            suffix.push(i); // 두 단보다 아래(꼬리말 등)
        } else {
            left.push(i); // 사이 — 왼쪽 단에서 높이 순으로
        }
    }
    Some((prefix, left, right, suffix))
}

//------------------------------------------------------------------
// 세로로 자르기 — x 순으로 보며 앞 줄들의 오른쪽 끝과 다음 줄 왼쪽 끝 사이 빈 띠 중 가장 넓은 곳
// -out: Some((왼쪽 줄들, 오른쪽 줄들)) / 자를 곳 없으면 None
//------------------------------------------------------------------
fn vertical_cut(boxes: &[Option<LineBox>], items: &[usize]) -> Option<(Vec<usize>, Vec<usize>)> {
    let mut sorted: Vec<usize> = items.to_vec();
    sorted.sort_by(|&a, &b| boxes[a].unwrap().x0.partial_cmp(&boxes[b].unwrap().x0).unwrap_or(std::cmp::Ordering::Equal));
    let mut best: Option<(f64, usize)> = None; // (빈 띠 폭, 오른쪽이 시작하는 자리)
    let mut reach = f64::MIN; // 지금까지 줄들의 오른쪽 끝
    for (k, &i) in sorted.iter().enumerate() {
        let b = boxes[i].unwrap();
        if k > 0 {
            let gap = b.x0 - reach;
            let enough_sides = k >= COLUMN_MIN_LINES && sorted.len() - k >= COLUMN_MIN_LINES;
            let better = match best {
                Some((w, _)) => gap > w,
                None => true,
            };
            if gap >= V_GAP_MIN && enough_sides && better {
                best = Some((gap, k));
            }
        }
        reach = reach.max(b.x1);
    }
    let (_, at) = best?;
    Some((sorted[..at].to_vec(), sorted[at..].to_vec()))
}

//------------------------------------------------------------------
// 가로로 자르기 — 위 → 아래로 보며 앞 줄들의 아래 끝과 다음 줄 위 끝 사이 빈 띠를 모으고,
// 가장 큰 띠의 H_CUT_SHARE 이상인 띠에서만 자른다
// -out: Some(띠별 줄 묶음, 위 → 아래) / 자를 곳 없으면 None
//------------------------------------------------------------------
fn horizontal_cut(boxes: &[Option<LineBox>], items: &[usize]) -> Option<Vec<Vec<usize>>> {
    let mut sorted: Vec<usize> = items.to_vec();
    sorted.sort_by(|&a, &b| boxes[b].unwrap().top.partial_cmp(&boxes[a].unwrap().top).unwrap_or(std::cmp::Ordering::Equal));
    // 1) 빈 띠 모으기 (자리 k 앞에서 끊음, 띠 높이)
    let mut gaps: Vec<(usize, f64)> = vec![];
    let mut floor = f64::MAX; // 지금까지 줄들의 아래 끝(가장 낮은 곳)
    for (k, &i) in sorted.iter().enumerate() {
        let b = boxes[i].unwrap();
        if k > 0 {
            let gap = floor - b.top;
            if gap >= H_GAP_MIN {
                gaps.push((k, gap));
            }
        }
        floor = floor.min(b.bottom);
    }
    if gaps.is_empty() {
        return None;
    }
    // 2) 큰 띠만 골라 자르기
    let biggest = gaps.iter().map(|g| g.1).fold(0.0, f64::max);
    let mut bands: Vec<Vec<usize>> = vec![];
    let mut start = 0usize;
    for (k, gap) in gaps {
        if gap >= biggest * H_CUT_SHARE {
            bands.push(sorted[start..k].to_vec());
            start = k;
        }
    }
    bands.push(sorted[start..].to_vec());
    if bands.len() < 2 {
        return None;
    }
    Some(bands)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(x0: f64, x1: f64, top: f64) -> Option<LineBox> {
        Some(LineBox { x0, x1, top, bottom: top - 10.0 })
    }

    // 2단 쪽 — 가로 전체 제목 다음 왼쪽 단 줄 모두, 그다음 오른쪽 단. 콘텐츠 순서가 오른쪽 단 먼저여도
    #[test]
    fn two_columns_after_full_width_title() {
        let boxes = vec![
            b(320.0, 540.0, 700.0), // 0 오른쪽 단 1
            b(320.0, 540.0, 686.0), // 1 오른쪽 단 2
            b(60.0, 290.0, 700.0),  // 2 왼쪽 단 1
            b(60.0, 290.0, 686.0),  // 3 왼쪽 단 2
            b(60.0, 290.0, 672.0),  // 4 왼쪽 단 3
            b(60.0, 540.0, 750.0),  // 5 제목(가로 전체)
        ];
        assert_eq!(order_lines(&boxes), vec![5, 2, 3, 4, 0, 1]);
    }

    // 1단 쪽 — 맨 위 캡션 · 본문 · 맨 아래 각주가 위 → 아래로
    #[test]
    fn single_column_top_to_bottom() {
        let boxes = vec![
            b(60.0, 540.0, 500.0), // 0 본문 1
            b(60.0, 540.0, 486.0), // 1 본문 2
            b(60.0, 400.0, 80.0),  // 2 각주(맨 아래)
            b(60.0, 540.0, 720.0), // 3 캡션(맨 위)
            None,                  // 4 상자 없는 줄 — 맨 뒤
        ];
        assert_eq!(order_lines(&boxes), vec![3, 0, 1, 2, 4]);
    }

    // pdfium 이 두 단 첫 줄을 한 줄로 붙였어도(넓은 줄 하나) 단을 나눠 왼쪽 단 → 오른쪽 단, 아래 꼬리말은 맨 뒤
    #[test]
    fn wide_merged_line_does_not_block_columns() {
        let mut boxes = vec![b(72.0, 523.0, 768.0)]; // 0 두 단 첫 줄이 붙은 줄
        for k in 0..6 {
            boxes.push(b(72.0, 280.0, 754.0 - k as f64 * 15.0));  // 1..6 왼쪽 단
        }
        for k in 0..6 {
            boxes.push(b(316.0, 524.0, 754.0 - k as f64 * 15.0)); // 7..12 오른쪽 단
        }
        boxes.push(b(20.0, 560.0, 20.0)); // 13 꼬리말(쪽 맨 아래 가로 전체)
        let order = order_lines(&boxes);
        assert_eq!(order[1..7].to_vec(), vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(order[7..13].to_vec(), vec![7, 8, 9, 10, 11, 12]);
        assert_eq!(order[13], 13);
    }

    // 여백의 세로 글(쪽 높이만큼 세운 줄)은 맨 뒤
    #[test]
    fn vertical_margin_text_goes_last() {
        let mut boxes = vec![Some(LineBox { x0: 15.0, x1: 30.0, top: 600.0, bottom: 200.0 })];
        for k in 0..4 {
            boxes.push(b(60.0, 290.0, 700.0 - k as f64 * 14.0));
            boxes.push(b(320.0, 540.0, 700.0 - k as f64 * 14.0));
        }
        let order = order_lines(&boxes);
        assert_eq!(*order.last().unwrap(), 0);
        assert_eq!(order[0], 1);
    }

    // 수식 때문에 기준선이 조금 다른 한 줄 조각들은 왼쪽 → 오른쪽
    #[test]
    fn pieces_of_one_row_go_left_to_right() {
        let boxes = vec![
            Some(LineBox { x0: 200.0, x1: 400.0, top: 702.0, bottom: 692.0 }), // `)으로 규정한 …`
            Some(LineBox { x0: 60.0, x1: 150.0, top: 699.0, bottom: 689.0 }),  // `표본조사층(` (조금 낮음)
        ];
        assert_eq!(order_lines(&boxes), vec![1, 0]);
    }

    // 짧은 줄 하나가 옆에 있다고 단으로 자르지 않는다(양쪽 줄 2개 이상)
    #[test]
    fn lone_side_line_is_not_a_column() {
        let boxes = vec![
            b(60.0, 300.0, 700.0),
            b(60.0, 300.0, 686.0),
            b(400.0, 500.0, 693.0), // 오른쪽 짧은 줄 하나
        ];
        let order = order_lines(&boxes);
        assert_eq!(order[0], 0);
    }
}
