//------------------------------------------------------------------
// PDF 쪽 글의 줄 안 읽기 순서 바로잡기 + NBSP 공백 정리
//=> pdfium FPDFText_GetText 는 시각적 줄은 잘 나누지만(\r\n), 한 줄 안에서는 글자를
//   '콘텐츠 스트림(글꼴 묶음) 순서'대로 내놓는다. 한글 글꼴과 영문·숫자·문장부호 글꼴이
//   다른 문서는 영문·숫자 묶음이 줄 끝으로 밀린다.
//     원문 : 자가학습 기반 AI 솔루션은 AI의 효과적인 …
//     기존 : 자가학습  기반  솔루션은  의  효과적인 … AI  AI ,  AI
//   여기서는 pdfium 이 준 줄마다
//    1) 잉크 글자(공백 아닌 글자)의 x 가 거꾸로 가는 줄인지 본다(어긋난 줄)
//    2) 어긋난 줄만 글자를 세로로 겹치는 묶음(같은 시각적 줄)으로 나눈 뒤 x 순서로 다시 놓고,
//       공백은 '그 자리에 공백 글자가 있었는지'로 다시 넣는다(blank_marks)
//       - 실제 공백 글자(NBSP · 공백 · 매핑 없는 U+FFFE)는 그 자리가 공백
//       - pdfium 이 만든 공백은 콘텐츠 순서상 앞뒤 글자 사이에 다른 잉크 글자가 끼어 있으면 버린다
//         => 밀린 묶음으로 '점프'하면서 만든 공백이라 자리가 틀리다('로써 , AI 를' 의 공백들)
//       - 근거가 없어도 간격이 묶음의 가장 큰 글자 높이보다 넓으면 공백(안전망)
//       => 글자 간격만으로 정하면 자간 넓은 목차 줄('전 자문서 산 업')이 낱말마다 쪼개져서 이렇게 한다
//    3) 어긋나지 않은 줄은 순서를 그대로 두고 공백만 정리한다
//       - 실제 공백 글자 옆에 pdfium 이 만들어 넣은 공백(FPDFText_IsGenerated)은 뺀다
//       - NBSP(\u{a0})는 보통 공백으로 바꾼다
//       => 낱말 사이마다 NBSP(또는 매핑 없는 공백 글리프) + pdfium 생성 공백이 겹쳐 이중 공백이 되던 문제.
//          실제 공백 글자 수는 그대로 두므로 목차의 긴 공백(\s{6,} 쪽번호) 판정은 바뀌지 않는다
//   pdfium 호출은 pdfium.rs 가 하고, 여기는 좌표만 받아 계산한다(단위 시험 가능).
//   글자 크기 · 표 글자 위치는 OutChar.src(옛 위치)로 새 글에 다시 맞춘다.
//------------------------------------------------------------------

use crate::pyutil;

const NBSP: char = '\u{a0}'; // 줄바꿈 없는 공백 — 한글 PDF 낱말 사이에 자주 들어간다
const WIDE_GAP_RATIO: f64 = 1.0; // 공백 글자가 없어도 간격이 '묶음의 가장 큰 글자 높이'의 이 배를 넘으면 공백(안전망)
                                 // => 글꼴 크기(FPDFText_GetFontSize)는 행렬 배율 때문에 125·175 처럼 나오는 문서가 있어(4-x) 쓰지 않는다

//------------------------------------------------------------------
// 글자 하나의 상자 (pdfium 쪽 좌표, y 는 위로 증가)
// -필드: ch = 글자
// -필드: l, r, b, t = 글자 상자 왼 · 오른 · 아래 · 위 (FPDFText_GetCharBox)
// -필드: oy = 기준선 y (FPDFText_GetCharOrigin) — 표 셀 판정에 쓴다
// -필드: generated = pdfium 이 만들어 넣은 글자인지(FPDFText_IsGenerated — 낱말 사이 공백 · 줄바꿈)
//------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    pub ch: char,
    pub l: f64,
    pub r: f64,
    pub b: f64,
    pub t: f64,
    pub oy: f64,
    pub generated: bool,
}

//------------------------------------------------------------------
// 새 글의 글자 하나
// -필드: ch  = 글자
// -필드: src = 옛 글(pdfium 글) 안 위치. 다시 만든 공백이면 None
// -필드: cx, y = 표 셀 판정용 가로 중심 · 기준선 (줄바꿈은 0)
//------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutChar {
    pub ch: char,
    pub src: Option<usize>,
    pub cx: f64,
    pub y: f64,
}

impl Glyph {
    // 가로 중심
    fn cx(&self) -> f64 {
        (self.l + self.r) / 2.0
    }

    // 세로 중심
    fn cy(&self) -> f64 {
        (self.b + self.t) / 2.0
    }

    // 상자 높이
    fn height(&self) -> f64 {
        self.t - self.b
    }
}

//------------------------------------------------------------------
// 쪽 글 전체를 줄마다 바로잡기 (핵심)
//=> 줄바꿈(\r · \n)은 그대로 두므로 줄 수는 바뀌지 않는다.
//
// -in: text   = pdfium 쪽 글을 글자 배열로 (예: ['가', '\u{a0}', ' ', 'A', '\r', '\n', …])
// -in: glyphs = text 와 같은 길이. 글자마다 상자(줄바꿈은 None)
//
// -out: 새 글 글자 목록. 바뀐 줄이 없고 NBSP 도 없으면 옛 글과 같다
//------------------------------------------------------------------
pub fn reorder_page(text: &[char], glyphs: &[Option<Glyph>]) -> Vec<OutChar> {
    assert_eq!(text.len(), glyphs.len(), "text 와 glyphs 길이가 다름");
    let mut out: Vec<OutChar> = Vec::with_capacity(text.len());
    let mut line_start: usize = 0;
    let mut i: usize = 0;
    while i < text.len() {
        let ch = text[i];
        let is_break = ch == '\r' || ch == '\n';
        if is_break {
            // 1) 줄 하나를 바로잡아 붙이고
            reorder_line(text, glyphs, line_start, i, &mut out);
            // 2) 줄바꿈 글자는 그대로 옮긴다
            out.push(OutChar { ch, src: Some(i), cx: 0.0, y: 0.0 });
            line_start = i + 1;
        }
        i += 1;
    }
    // 마지막 줄(줄바꿈으로 끝나지 않는 꼬리)
    reorder_line(text, glyphs, line_start, text.len(), &mut out);
    out
}

//------------------------------------------------------------------
// 줄 하나(text[start..end], 줄바꿈 없음) 바로잡기
//
// -in: text · glyphs = reorder_page 와 같음
// -in: start, end    = 줄 범위
// -in: out           = 결과를 덧붙일 곳
//------------------------------------------------------------------
fn reorder_line(text: &[char], glyphs: &[Option<Glyph>], start: usize, end: usize, out: &mut Vec<OutChar>) {
    // 1) 잉크 글자(빈 글자 아님 + 상자 있음) 위치 모으기
    let mut ink: Vec<usize> = vec![];
    for pos in start..end {
        let is_ink = !is_blank(text[pos]) && glyphs[pos].is_some();
        if is_ink {
            ink.push(pos);
        }
    }

    // 2) 어긋나지 않은 줄은 순서 그대로 + 공백만 정리
    if !is_disordered(glyphs, &ink) {
        copy_line_normalized(text, glyphs, start, end, out);
        return;
    }

    // 3) 어긋난 줄 — 공백 자리(근거) 모으기
    let marks = blank_marks(text, glyphs, start, end, &ink);

    // 4) 세로로 겹치는 묶음(시각적 줄)으로 나누고, 묶음마다 x 순서로 놓는다
    let rows = split_rows(glyphs, &ink);
    for (row_idx, row) in rows.iter().enumerate() {
        // 묶음 사이도 낱말 사이로 본다 — 공백 하나
        if row_idx > 0 {
            let first = glyphs[row[0]].unwrap();
            out.push(OutChar { ch: ' ', src: None, cx: first.l, y: first.oy });
        }
        emit_row(glyphs, row, &marks, out);
    }
}

// 빈 글자인지 — 공백류 + pdfium 이 못 읽은 글자(U+FFFE · U+FFFF, 하류 extract.rs 가 공백으로 바꾼다)
fn is_blank(ch: char) -> bool {
    pyutil::is_space(ch) || ch == '\u{fffe}' || ch == '\u{ffff}'
}

//------------------------------------------------------------------
// 어긋난 줄의 공백 자리(x) 모으기 — 다시 놓은 글자 사이에 공백을 넣을 근거
//=> 실제 공백 글자는 상자 가운데가 공백 자리.
//   pdfium 이 만든 공백은 콘텐츠 순서상 앞 잉크 글자(p) ~ 뒤 잉크 글자(q) 사이 간격을 보고 만든 것이라
//   q 가 p 보다 왼쪽(점프)이거나, p 와 q 사이에 다른 잉크 글자가 끼어 있으면 자리가 틀려 버린다.
//
// -in: text · glyphs = reorder_page 와 같음 / start, end = 줄 범위 / ink = 잉크 글자 위치(콘텐츠 순서)
// -out: 공백 자리 x 목록
//------------------------------------------------------------------
fn blank_marks(text: &[char], glyphs: &[Option<Glyph>], start: usize, end: usize, ink: &[usize]) -> Vec<f64> {
    let mut marks: Vec<f64> = vec![];
    for pos in start..end {
        // 1) 상자 있는 빈 글자만 본다
        if !is_blank(text[pos]) {
            continue;
        }
        let blank = match glyphs[pos] {
            Some(glyph) => glyph,
            None => continue,
        };
        // 2) 실제 공백 글자는 그대로 근거
        if !blank.generated {
            marks.push(blank.cx());
            continue;
        }
        // 3) 만든 공백 — 콘텐츠 순서상 앞 · 뒤 잉크 글자 찾기 (ink 는 위치 순이라 이분 탐색)
        let next_idx = ink.partition_point(|&ink_pos| ink_pos < pos); // pos 보다 뒤인 첫 잉크
        if next_idx == 0 || next_idx >= ink.len() {
            continue; // 줄 머리 · 꼬리의 공백은 글자 사이가 아니라 필요 없다
        }
        let before = glyphs[ink[next_idx - 1]].unwrap();
        let after = glyphs[ink[next_idx]].unwrap();
        // 4) 점프(뒤 글자가 앞 글자보다 왼쪽)면 버린다
        if after.l < before.r - 1.0 {
            continue;
        }
        // 5) 사이에 다른 잉크 글자가 끼어 있으면 버린다
        let mut has_ink_between = false;
        for ink_pos in ink {
            let other = glyphs[*ink_pos].unwrap();
            let center = other.cx();
            if before.r < center && center < after.l {
                has_ink_between = true;
                break;
            }
        }
        if has_ink_between {
            continue;
        }
        marks.push(blank.l);
    }
    marks
}

//------------------------------------------------------------------
// 줄이 어긋났는지 — 콘텐츠 순서로 이웃한 잉크 글자 중, 같은 높이인데 뒤 글자가 앞 글자보다
// 확실히 왼쪽(뒤 글자 가운데가 앞 글자 왼쪽 끝보다 왼쪽)에 있는 것이 하나라도 있으면 어긋남
//=> 자간이 좁아 살짝 겹치는 것(커닝), 굵게 보이려고 같은 자리에 두 번 그린 글자는 어긋남이 아니다.
//
// -in: glyphs = 글자 상자 / ink = 잉크 글자 위치(콘텐츠 순서)
// -out: true = 다시 놓아야 함
//------------------------------------------------------------------
fn is_disordered(glyphs: &[Option<Glyph>], ink: &[usize]) -> bool {
    let mut k: usize = 1;
    while k < ink.len() {
        let prev = glyphs[ink[k - 1]].unwrap();
        let next = glyphs[ink[k]].unwrap();
        let same_row = overlaps_vertically(&prev, &next);
        let goes_back = next.cx() < prev.l;
        if same_row && goes_back {
            return true;
        }
        k += 1;
    }
    false
}

// 두 글자가 같은 시각적 줄인지 — 한쪽 세로 중심이 다른 쪽 상자 높이 안에 들면 같은 줄
// => 쉼표처럼 낮은 글자, 위첨자처럼 높은 글자도 본문 줄과 겹치므로 같은 줄로 본다
fn overlaps_vertically(a: &Glyph, b: &Glyph) -> bool {
    let b_center_in_a = a.b <= b.cy() && b.cy() <= a.t;
    let a_center_in_b = b.b <= a.cy() && a.cy() <= b.t;
    b_center_in_a || a_center_in_b
}

//------------------------------------------------------------------
// 잉크 글자를 시각적 줄 묶음으로 나누기
//=> 위(세로 중심 큰 것)부터 보며, 묶음 세로 범위와 겹치면 그 묶음, 아니면 새 묶음.
//   묶음은 위 → 아래, 묶음 안은 x(왼쪽 끝) 순서 — 같으면 콘텐츠 순서(안정 정렬)
//
// -in: glyphs = 글자 상자 / ink = 잉크 글자 위치
// -out: 묶음 목록(묶음마다 글자 위치 목록)
//------------------------------------------------------------------
fn split_rows(glyphs: &[Option<Glyph>], ink: &[usize]) -> Vec<Vec<usize>> {
    // 1) 위부터 보도록 세로 중심 큰 순서로 정렬
    let mut by_height: Vec<usize> = ink.to_vec();
    by_height.sort_by(|a, b| {
        let ya = glyphs[*a].unwrap().cy();
        let yb = glyphs[*b].unwrap().cy();
        yb.partial_cmp(&ya).unwrap_or(std::cmp::Ordering::Equal)
    });

    // 2) 묶음에 넣기 — 묶음 전체 세로 범위(지금까지 넣은 글자 상자의 합)와 겹치는 묶음을 찾는다
    //    => 첫 글자 상자만 보면 '효'처럼 높이 뜬 글자가 대표가 될 때 낮게 붙는 쉼표가 따로 떨어진다
    let mut rows: Vec<Vec<usize>> = vec![];
    let mut ranges: Vec<(f64, f64)> = vec![]; // 묶음마다 (아래, 위)
    for pos in by_height {
        let glyph = glyphs[pos].unwrap();
        let mut found: Option<usize> = None;
        for (row_idx, range) in ranges.iter().enumerate() {
            let row_box = Glyph { b: range.0, t: range.1, ..glyph }; // 묶음 범위를 상자 하나로
            if overlaps_vertically(&row_box, &glyph) {
                found = Some(row_idx);
                break;
            }
        }
        match found {
            // 있으면 그 묶음에 넣고 범위를 넓힌다
            Some(row_idx) => {
                rows[row_idx].push(pos);
                ranges[row_idx].0 = ranges[row_idx].0.min(glyph.b);
                ranges[row_idx].1 = ranges[row_idx].1.max(glyph.t);
            }
            // 없으면 새 묶음
            None => {
                rows.push(vec![pos]);
                ranges.push((glyph.b, glyph.t));
            }
        }
    }

    // 3) 묶음 안은 콘텐츠 순서로 되돌린 뒤 x 로 안정 정렬 — x 가 같으면 원래 순서 유지
    for row in rows.iter_mut() {
        row.sort();
        row.sort_by(|a, b| {
            let la = glyphs[*a].unwrap().l;
            let lb = glyphs[*b].unwrap().l;
            la.partial_cmp(&lb).unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    rows
}

//------------------------------------------------------------------
// 묶음 하나를 x 순서로 내보내며 낱말 사이에 공백 하나 넣기
//=> 이웃한 두 글자의 가운데 사이에 공백 자리(marks)가 있거나, 간격이 아주 넓으면(안전망) 공백.
//
// -in: glyphs = 글자 상자 / row = x 순서로 놓인 글자 위치
// -in: marks  = 공백 자리 x 목록(blank_marks)
// -in: out    = 결과를 덧붙일 곳
//------------------------------------------------------------------
fn emit_row(glyphs: &[Option<Glyph>], row: &[usize], marks: &[f64], out: &mut Vec<OutChar>) {
    // 1) 안전망 기준 — 묶음의 가장 큰 글자 높이
    let mut max_height: f64 = 0.0;
    for pos in row {
        max_height = max_height.max(glyphs[*pos].unwrap().height());
    }
    let wide_gap = max_height * WIDE_GAP_RATIO;

    // 2) x 순서로 내보내며 낱말 사이에 공백 하나
    let mut prev: Option<Glyph> = None;
    for pos in row {
        let glyph = glyphs[*pos].unwrap();
        if let Some(before) = prev {
            // 두 글자 가운데 사이에 공백 자리가 있는지
            let mut has_mark = false;
            for mark in marks {
                if before.cx() < *mark && *mark < glyph.cx() {
                    has_mark = true;
                    break;
                }
            }
            // 앞 글자 오른쪽 끝 ~ 이 글자 왼쪽 끝 간격이 아주 넓은지
            let gap = glyph.l - before.r;
            let is_wide = gap > wide_gap;
            if has_mark || is_wide {
                let mid = (before.r + glyph.l) / 2.0; // 공백 자리는 간격 가운데
                out.push(OutChar { ch: ' ', src: None, cx: mid, y: glyph.oy });
            }
        }
        out.push(OutChar { ch: glyph.ch, src: Some(*pos), cx: glyph.cx(), y: glyph.oy });
        prev = Some(glyph);
    }
}

//------------------------------------------------------------------
// 어긋나지 않은 줄을 그대로 옮기기 — 공백 묶음만 정리
//=> 실제 공백 글자 옆의 '만든 공백'만 빼고, NBSP 는 보통 공백으로. 실제 공백 글자 수는 그대로 둔다
//   (들여쓰기 · 목차 정렬용 긴 공백 유지).
//
// -in: text · glyphs · start · end = reorder_line 과 같음
// -in: out = 결과를 덧붙일 곳
//------------------------------------------------------------------
fn copy_line_normalized(text: &[char], glyphs: &[Option<Glyph>], start: usize, end: usize, out: &mut Vec<OutChar>) {
    let mut pos: usize = start;
    while pos < end {
        let ch = text[pos];
        // 1) 빈 글자가 아니면 그대로
        if !is_blank(ch) {
            push_original(text, glyphs, pos, out);
            pos += 1;
            continue;
        }
        // 2) 공백 묶음의 끝 찾기
        let mut run_end: usize = pos;
        while run_end < end && is_blank(text[run_end]) {
            run_end += 1;
        }
        // 3) 남길 공백 고르기 — pdfium 이 만든 공백은 실제 빈 글자(공백 · NBSP · U+FFFE)가 옆에 있으면 뺀다
        let mut kept: Vec<usize> = vec![];
        let mut has_generated = false; // 묶음에 만든 공백이 있었는지 = 이 자리가 낱말 사이라는 증거
        for space_pos in pos..run_end {
            if is_generated(glyphs, space_pos) {
                has_generated = true;
            } else {
                kept.push(space_pos);
            }
        }
        if kept.is_empty() {
            kept.push(pos); // 모두 만든 공백이면 하나는 남긴다(낱말 사이)
        }
        // 4) 남긴 공백을 옮긴다 — NBSP 는 보통 공백으로
        //    U+FFFE · U+FFFF(매핑 없는 공백 글리프)도 만든 공백과 붙어 있었으면 보통 공백으로
        //    => 표 셀(pdftable)은 U+FFFE 를 버리므로, 그대로 두면 만든 공백을 뺀 자리에서 낱말이 붙는다
        for space_pos in kept {
            let (cx, y) = glyph_center(glyphs, space_pos);
            let mut ch = text[space_pos];
            let is_unmapped = ch == '\u{fffe}' || ch == '\u{ffff}';
            if ch == NBSP || (is_unmapped && has_generated) {
                ch = ' ';
            }
            out.push(OutChar { ch, src: Some(space_pos), cx, y });
        }
        pos = run_end;
    }
}

// pdfium 이 만든 글자인지 — 상자가 없으면 실제 글자로 본다
fn is_generated(glyphs: &[Option<Glyph>], pos: usize) -> bool {
    match glyphs[pos] {
        Some(glyph) => glyph.generated,
        None => false,
    }
}

// 옛 글자 하나를 그대로 옮기기
fn push_original(text: &[char], glyphs: &[Option<Glyph>], pos: usize, out: &mut Vec<OutChar>) {
    let (cx, y) = glyph_center(glyphs, pos);
    out.push(OutChar { ch: text[pos], src: Some(pos), cx, y });
}

// 글자의 (가로 중심, 기준선) — 상자가 없으면 (0, 0)
fn glyph_center(glyphs: &[Option<Glyph>], pos: usize) -> (f64, f64) {
    match glyphs[pos] {
        Some(glyph) => (glyph.cx(), glyph.oy),
        None => (0.0, 0.0),
    }
}

//==============================================================
// [bong][2026-12-02] 줄 모양(제목 판정 v2 용) — 새 글의 줄마다 잉크 글자 범위 · 높이 · 표본 글자
//==============================================================

//------------------------------------------------------------------
// 줄 하나의 모양 (pdfium 쪽 좌표, y 는 위로 증가)
// -필드: height  = 한글 글자 상자 높이 중앙값(pt) — 글꼴 크기 대신 쓴다
//                  (FPDFText_GetFontSize 는 행렬 배율 때문에 125 · 175 처럼 나오는 문서가 있다)
//                  => 한글이 없으면 대문자 · 숫자 · 솟은 소문자(bdfhklt), 그것도 없으면 잉크 글자 전체의 중앙값.
//                     한글 줄에 섞인 숫자 · 영문(다른 글꼴, 키 작음)이 줄 높이를 흔들지 않게 한글을 먼저 본다
// -필드: x0, x1, top, bottom = 잉크 글자 범위
// -필드: samples = 글꼴을 물어볼 잉크 글자의 옛 위치(첫 · 가운데 · 끝, 최대 3개) — 한글이 있으면 한글 중에서
//------------------------------------------------------------------
#[derive(Debug, Clone, PartialEq)]
pub struct LineGeom {
    pub height: f64,
    pub x0: f64,
    pub x1: f64,
    pub top: f64,
    pub bottom: f64,
    pub samples: Vec<usize>,
}

// 한글 음절인지
fn is_hangul(ch: char) -> bool {
    ('\u{ac00}'..='\u{d7a3}').contains(&ch)
}

// 크기 재기 보조 글자인지 — 영문 대문자 · 숫자 · 위로 솟은 소문자(b d f h k l t — 대문자 높이와 비슷)
// => [bong][2026-12-02] 영문 줄에서 x-높이 소문자(a c e …)까지 섞으면 대문자 없는 줄이 작게 재져 크기가 흔들렸다(Keysight)
fn is_size_char(ch: char) -> bool {
    ch.is_ascii_uppercase() || ch.is_ascii_digit() || "bdfhklt".contains(ch)
}

//------------------------------------------------------------------
// 새 글(reorder_page 결과)의 줄마다 모양 재기
//=> 줄 나누기는 docmodel::pdf::split_lines 와 같은 규칙(\r\n 은 하나, 홀로 \r · \n 도 하나)이라
//   pdf.rs 의 줄 번호와 그대로 맞는다.
//
// -in: out    = reorder_page 결과
// -in: glyphs = 옛 글 위치마다 글자 상자
//
// -out: 줄마다 Some(LineGeom) — 잉크 글자가 없는 줄은 None
//------------------------------------------------------------------
pub fn line_geoms(out: &[OutChar], glyphs: &[Option<Glyph>]) -> Vec<Option<LineGeom>> {
    let mut result: Vec<Option<LineGeom>> = vec![];
    let mut line_ink: Vec<Glyph> = vec![];   // 이 줄의 잉크 글자 상자
    let mut line_src: Vec<usize> = vec![];   // 이 줄의 잉크 글자 옛 위치
    let mut k: usize = 0;
    while k < out.len() {
        let ch = out[k].ch;
        let is_break = ch == '\r' || ch == '\n';
        if is_break {
            // 줄 하나 끝 — 모양을 재서 넣는다
            result.push(geom_of(&line_ink, &line_src));
            line_ink.clear();
            line_src.clear();
            // \r\n 은 줄바꿈 하나
            let is_crlf = ch == '\r' && k + 1 < out.len() && out[k + 1].ch == '\n';
            if is_crlf {
                k += 1;
            }
            k += 1;
            continue;
        }
        // 잉크 글자만 모은다(공백 · 다시 만든 공백 · 상자 없는 글자 제외)
        if let Some(old_pos) = out[k].src {
            if !is_blank(ch) {
                if let Some(glyph) = glyphs[old_pos] {
                    line_ink.push(glyph);
                    line_src.push(old_pos);
                }
            }
        }
        k += 1;
    }
    // 마지막 줄
    result.push(geom_of(&line_ink, &line_src));
    result
}

// 잉크 글자 목록 → 줄 모양 (없으면 None)
fn geom_of(ink: &[Glyph], src: &[usize]) -> Option<LineGeom> {
    if ink.is_empty() {
        return None;
    }
    // 1) 높이 — 한글 → 대문자 · 숫자 → 잉크 전체 순으로 있는 것의 중앙값
    let mut heights: Vec<f64> = vec![];
    for glyph in ink {
        if is_hangul(glyph.ch) {
            heights.push(glyph.height());
        }
    }
    if heights.is_empty() {
        for glyph in ink {
            if is_size_char(glyph.ch) {
                heights.push(glyph.height());
            }
        }
    }
    if heights.is_empty() {
        for glyph in ink {
            heights.push(glyph.height());
        }
    }
    heights.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let height = heights[heights.len() / 2];

    // 2) 범위
    let mut x0 = f64::MAX;
    let mut x1 = f64::MIN;
    let mut top = f64::MIN;
    let mut bottom = f64::MAX;
    for glyph in ink {
        x0 = x0.min(glyph.l);
        x1 = x1.max(glyph.r);
        top = top.max(glyph.t);
        bottom = bottom.min(glyph.b);
    }

    // 3) 표본 — 첫 · 가운데 · 끝 (같은 글자를 두 번 묻지 않게). 한글이 있으면 한글 글자 중에서 고른다
    //    => 첫 글자가 숫자 · 영문(다른 글꼴)이면 줄 글꼴 열쇠가 본문과 달라져 '드문 스타일'로 보이던 것을 막는다
    let mut pool: Vec<usize> = vec![];
    for (glyph, old_pos) in ink.iter().zip(src) {
        if is_hangul(glyph.ch) {
            pool.push(*old_pos);
        }
    }
    if pool.is_empty() {
        pool = src.to_vec();
    }
    let mut samples: Vec<usize> = vec![pool[0]];
    let middle = pool[pool.len() / 2];
    let last = pool[pool.len() - 1];
    if !samples.contains(&middle) {
        samples.push(middle);
    }
    if !samples.contains(&last) {
        samples.push(last);
    }
    Some(LineGeom { height, x0, x1, top, bottom, samples })
}
//==============================================================

#[cfg(test)]
mod tests {
    use super::*;

    // 시험용 글자 — 왼쪽 x, 폭 w, 기준선 y(상자는 y-1 ~ y+9, 높이 10 → 공백 기준 3.5)
    fn g(ch: char, x: f64, w: f64, y: f64) -> Option<Glyph> {
        Some(Glyph { ch, l: x, r: x + w, b: y - 1.0, t: y + 9.0, oy: y, generated: false })
    }

    // pdfium 이 만들어 넣은 공백
    fn gen_space(x: f64, y: f64) -> Option<Glyph> {
        Some(Glyph { ch: ' ', l: x, r: x, b: y, t: y, oy: y, generated: true })
    }

    // 글자 목록 → (글 배열, 상자 배열). 공백은 폭 0 상자
    fn page(items: Vec<(char, Option<Glyph>)>) -> (Vec<char>, Vec<Option<Glyph>>) {
        let text: Vec<char> = items.iter().map(|(ch, _)| *ch).collect(); // 글자만
        let glyphs: Vec<Option<Glyph>> = items.iter().map(|(_, gl)| *gl).collect(); // 상자만
        (text, glyphs)
    }

    fn text_of(out: &[OutChar]) -> String {
        out.iter().map(|c| c.ch).collect()
    }

    // 실제 1_2 쪽 8 첫 줄 축소판 — 'AI' 묶음이 줄 끝에 따로 나와도 x 자리로 돌아간다
    #[test]
    fn latin_run_goes_back_to_its_x() {
        let (text, glyphs) = page(vec![
            ('기', g('기', 0.0, 10.0, 100.0)),
            ('반', g('반', 11.0, 10.0, 100.0)),
            ('\u{a0}', g('\u{a0}', 21.0, 3.0, 100.0)),
            (' ', g(' ', 45.0, 0.0, 100.0)),
            ('솔', g('솔', 45.0, 10.0, 100.0)),
            ('루', g('루', 56.0, 10.0, 100.0)),
            ('션', g('션', 67.0, 10.0, 100.0)),
            // 따로 나온 영문 묶음 (콘텐츠 순서상 뒤)
            ('A', g('A', 28.0, 7.0, 100.0)),
            ('I', g('I', 36.0, 2.0, 100.0)),
            ('\r', None),
            ('\n', None),
            ('다', g('다', 0.0, 10.0, 80.0)),
        ]);
        let out = reorder_page(&text, &glyphs);
        assert_eq!(text_of(&out), "기반 AI 솔루션\r\n다");
    }

    // 숫자 · 쉼표 묶음 — '2023년 평균 2.5명, 2024년' 순서
    #[test]
    fn digits_and_comma_follow_x() {
        let (text, glyphs) = page(vec![
            // 한글 글꼴 묶음 (낱말 사이 NBSP 는 실제 글자)
            ('년', g('년', 24.0, 10.0, 50.0)),
            ('\u{a0}', g('\u{a0}', 34.0, 3.0, 50.0)),
            ('평', g('평', 40.0, 10.0, 50.0)),
            ('균', g('균', 51.0, 10.0, 50.0)),
            ('\u{a0}', g('\u{a0}', 61.0, 3.0, 50.0)),
            ('명', g('명', 83.0, 10.0, 50.0)),
            ('년', g('년', 126.0, 10.0, 50.0)),
            // 영문·숫자 글꼴 묶음
            ('2', g('2', 0.0, 6.0, 50.0)),
            ('0', g('0', 6.0, 6.0, 50.0)),
            ('2', g('2', 12.0, 6.0, 50.0)),
            ('3', g('3', 18.0, 6.0, 50.0)),
            ('2', g('2', 67.0, 6.0, 50.0)),
            ('.', g('.', 73.0, 3.0, 50.0)),
            ('5', g('5', 76.0, 6.0, 50.0)),
            (',', g(',', 93.5, 2.0, 50.0)),
            ('\u{a0}', g('\u{a0}', 96.0, 3.0, 50.0)),
            ('2', g('2', 102.0, 6.0, 50.0)),
            ('0', g('0', 108.0, 6.0, 50.0)),
            ('2', g('2', 114.0, 6.0, 50.0)),
            ('4', g('4', 120.0, 6.0, 50.0)),
        ]);
        let out = reorder_page(&text, &glyphs);
        assert_eq!(text_of(&out), "2023년 평균 2.5명, 2024년");
    }

    // 어긋나지 않은 줄은 그대로 — NBSP 옆 '만든 공백'은 빼고 NBSP 는 공백으로, 실제 공백 두 개는 유지
    #[test]
    fn ordered_line_drops_generated_space_next_to_real_one() {
        let (text, glyphs) = page(vec![
            ('가', g('가', 0.0, 10.0, 10.0)),
            ('\u{a0}', g('\u{a0}', 10.0, 3.0, 10.0)),
            (' ', gen_space(13.0, 10.0)),
            ('나', g('나', 16.0, 10.0, 10.0)),
            (' ', g(' ', 26.0, 2.0, 10.0)),
            (' ', g(' ', 30.0, 2.0, 10.0)),
            ('다', g('다', 34.0, 10.0, 10.0)),
            (' ', gen_space(44.0, 10.0)), // 혼자 있는 만든 공백은 낱말 사이라 남긴다
            ('라', g('라', 50.0, 10.0, 10.0)),
        ]);
        let out = reorder_page(&text, &glyphs);
        assert_eq!(text_of(&out), "가 나  다 라");
        // NBSP 자리를 바꾼 공백은 NBSP 의 옛 위치를 가리킨다
        assert_eq!(out[1].src, Some(1));
    }

    // 매핑 없는 공백 글리프(U+FFFE) + 만든 공백 → 공백 하나 (표 셀에서 낱말이 붙지 않게)
    #[test]
    fn unmapped_blank_with_generated_space_becomes_space() {
        let (text, glyphs) = page(vec![
            ('A', g('A', 0.0, 7.0, 10.0)),
            ('I', g('I', 8.0, 1.0, 10.0)),
            ('\u{fffe}', g('\u{fffe}', 9.5, 4.0, 10.0)),
            (' ', gen_space(14.0, 10.0)),
            ('기', g('기', 15.0, 10.0, 10.0)),
        ]);
        let out = reorder_page(&text, &glyphs);
        assert_eq!(text_of(&out), "AI 기");
        assert_eq!(out[2].src, Some(2)); // 공백은 U+FFFE 자리
    }

    // 목차의 긴 공백(실제 공백 글자)은 줄이지 않는다 — postprocess TOC_LINE(\s{6,}) 판정 유지
    #[test]
    fn toc_spaces_are_kept() {
        let mut items = vec![('개', g('개', 0.0, 10.0, 10.0)), ('요', g('요', 10.0, 10.0, 10.0))];
        for k in 0..6 {
            items.push((' ', g(' ', 20.0 + k as f64 * 3.0, 3.0, 10.0)));
        }
        items.push(('3', g('3', 40.0, 6.0, 10.0)));
        let (text, glyphs) = page(items);
        let out = reorder_page(&text, &glyphs);
        assert_eq!(text_of(&out), "개요      3");
    }

    // 높이 뜬 글자('효')가 먼저 묶음을 열어도 낮게 붙는 쉼표는 같은 줄로 본다
    #[test]
    fn low_comma_joins_row() {
        let (text, glyphs) = page(vec![
            ('효', Some(Glyph { ch: '효', l: 0.0, r: 10.0, b: 101.0, t: 110.0, oy: 100.0, generated: false })),
            ('써', Some(Glyph { ch: '써', l: 11.0, r: 20.0, b: 99.0, t: 109.0, oy: 100.0, generated: false })),
            ('A', g('A', 30.0, 7.0, 100.0)),
            (',', Some(Glyph { ch: ',', l: 21.0, r: 22.5, b: 98.0, t: 100.5, oy: 100.0, generated: false })),
            ('\u{a0}', g('\u{a0}', 23.0, 3.0, 100.0)),
        ]);
        let out = reorder_page(&text, &glyphs);
        assert_eq!(text_of(&out), "효써, A");
    }

    // 위첨자처럼 살짝 높은 글자도 같은 줄로 보고 x 순서에 넣는다
    #[test]
    fn superscript_stays_in_row() {
        let (text, glyphs) = page(vec![
            ('가', g('가', 0.0, 10.0, 10.0)),
            ('\u{a0}', g('\u{a0}', 15.0, 3.0, 10.0)), // 낱말 사이
            ('나', g('나', 20.0, 10.0, 10.0)),
            ('1', g('1', 10.5, 4.0, 15.0)), // 기준선 5pt 위
        ]);
        let out = reorder_page(&text, &glyphs);
        assert_eq!(text_of(&out), "가1 나");
    }

    // 한 줄에 서로 겹치지 않는 두 줄이 섞여 어긋나면 위 줄 먼저, 줄 사이는 공백 하나
    #[test]
    fn separate_rows_go_top_down() {
        let (text, glyphs) = page(vec![
            ('위', g('위', 0.0, 10.0, 40.0)),  // 위 줄
            ('래', g('래', 11.0, 10.0, 10.0)), // 아래 줄 오른쪽 글자가 먼저 나옴
            ('아', g('아', 0.0, 10.0, 10.0)),  // 아래 줄 — '래' 보다 왼쪽이라 어긋남
        ]);
        let out = reorder_page(&text, &glyphs);
        assert_eq!(text_of(&out), "위 아래");
    }

    // 밀린 묶음으로 '점프'하며 pdfium 이 만든 공백은 버린다 — '로써, AI를' (예전: '로써 , AI 를')
    #[test]
    fn jump_space_is_dropped() {
        let (text, glyphs) = page(vec![
            // 한글 글꼴 묶음 — '써' 와 '를' 사이(쉼표 · AI 자리)가 비어 pdfium 이 공백을 만들었다
            ('써', g('써', 0.0, 10.0, 10.0)),
            (' ', gen_space(30.0, 10.0)),
            ('를', g('를', 31.0, 10.0, 10.0)),
            // 영문 글꼴 묶음
            (',', g(',', 11.0, 1.5, 10.0)),
            ('\u{a0}', g('\u{a0}', 13.0, 3.0, 10.0)),
            ('A', g('A', 18.0, 7.0, 10.0)),
            ('I', g('I', 26.0, 1.0, 10.0)),
        ]);
        let out = reorder_page(&text, &glyphs);
        assert_eq!(text_of(&out), "써, AI를");
    }

    // 자간이 넓어도 공백 글자가 없으면 낱말을 쪼개지 않는다 — 목차 줄 '규모(산업분류별) ····16'
    #[test]
    fn wide_tracking_without_blank_is_not_split() {
        let (text, glyphs) = page(vec![
            ('규', g('규', 0.0, 8.0, 10.0)),
            ('모', g('모', 8.5, 8.0, 10.0)),
            (' ', gen_space(20.0, 10.0)), // '(' 를 건너뛰며 만든 공백 — 버린다
            ('산', g('산', 20.0, 8.0, 10.0)),
            (')', g(')', 29.0, 2.0, 10.0)),
            ('·', Some(Glyph { ch: '·', l: 34.0, r: 35.0, b: 13.0, t: 14.0, oy: 10.0, generated: false })),
            ('·', Some(Glyph { ch: '·', l: 37.0, r: 38.0, b: 13.0, t: 14.0, oy: 10.0, generated: false })),
            ('(', g('(', 17.0, 2.5, 10.0)),
        ]);
        let out = reorder_page(&text, &glyphs);
        assert_eq!(text_of(&out), "규모(산)··");
    }

    // 다시 놓은 글자는 옛 위치(src)를 들고 있다 — 글자 크기 · 표 글자 맞추기용
    #[test]
    fn src_points_to_old_positions() {
        let (text, glyphs) = page(vec![
            ('B', g('B', 20.0, 8.0, 10.0)),
            ('A', g('A', 0.0, 8.0, 10.0)),
        ]);
        let out = reorder_page(&text, &glyphs);
        assert_eq!(text_of(&out), "A B");
        assert_eq!(out[0].src, Some(1));
        assert_eq!(out[1].src, None); // 다시 만든 공백
        assert_eq!(out[2].src, Some(0));
    }

    // 굵게 보이려고 같은 자리에 두 번 그린 글자는 어긋남이 아니다
    #[test]
    fn overprinted_glyph_is_not_disorder() {
        let (text, glyphs) = page(vec![
            ('가', g('가', 0.0, 10.0, 10.0)),
            ('가', g('가', 0.3, 10.0, 10.0)),
            ('나', g('나', 11.0, 10.0, 10.0)),
        ]);
        let out = reorder_page(&text, &glyphs);
        assert_eq!(text_of(&out), "가가나");
    }

    // [bong][2026-12-02] 줄 모양 — 줄 번호는 \r\n 기준, 높이는 한글 중앙값(쉼표 · 소문자 · 숫자 무시), 빈 줄은 None
    #[test]
    fn line_geoms_follow_split_lines() {
        let (text, glyphs) = page(vec![
            ('가', g('가', 0.0, 10.0, 100.0)),  // 높이 10
            (',', Some(Glyph { ch: ',', l: 10.0, r: 11.0, b: 99.0, t: 101.0, oy: 100.0, generated: false })),
            ('a', Some(Glyph { ch: 'a', l: 12.0, r: 17.0, b: 99.0, t: 105.0, oy: 100.0, generated: false })),
            ('1', g('1', 18.0, 5.0, 100.0)),
            ('\r', None),
            ('\n', None),
            ('\r', None),
            ('\n', None),
            ('나', g('나', 50.0, 10.0, 80.0)),
        ]);
        let out = reorder_page(&text, &glyphs);
        let geoms = line_geoms(&out, &glyphs);
        assert_eq!(geoms.len(), 3);
        let first = geoms[0].clone().unwrap();
        assert_eq!(first.height, 10.0);
        assert_eq!((first.x0, first.x1), (0.0, 23.0));
        assert_eq!(first.samples, vec![0]); // 한글이 있으면 한글 글자만 표본(여기선 '가' 하나)
        assert!(geoms[1].is_none());
        assert_eq!(geoms[2].clone().unwrap().top, 89.0);
    }
}
