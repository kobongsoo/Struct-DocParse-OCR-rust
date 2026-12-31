//------------------------------------------------------------------
// PDF(텍스트층) → 블록 (Python docmodel/pdf.py)
//    · 쪽 경계 — 블록마다 page
//    · 머리말·꼬리말 — 쪽 맨 위·아래 2줄 가운데 3쪽 이상에서 되풀이되는 줄(숫자는 '#')
//    · 쪽번호 — "12" · "- 12 -" · "3 / 30" · "Page 3" 꼴
//    · 제목 — [bong][2026-12-02] 기본은 제목 판정 v2(docmodel::pdfheading: 글자 모양 + 번호 사다리 + 캡션).
//      pdf.infer_headings = "size" 면 옛 규칙(본문보다 확연히 큰 짧은 줄), false 면 끔
//    · 표(extract.pdf_tables, 기본 켬) — 테두리 선으로 표를 찾아(pdftable) TABLE 블록으로 두고
//      그 글자는 본문 줄에서 뺀다. 표 블록은 표가 시작된 줄 자리에 들어간다
//    · 본문 밖 글(extra_text, 기본 켬) — 글상자 주석 · 서식 칸 값을 쪽의 글자층 줄 뒤 · OCR 줄 앞에
//      source "extra" 문단으로 둔다. OCR 하는 쪽에서는 그림에 그려진 보이는 주석을 OCR 이 읽으므로
//      숨긴 주석만 붙인다(본문밖글읽기 설계서 6-3). 머리말 판정 · 제목 추론에는 넣지 않는다
//   한 줄이 블록 하나다. 텍스트층이 사실상 없으면 오류 → 기존 추출로 폴백.
//------------------------------------------------------------------

use std::collections::{BTreeMap, HashMap};

use once_cell::sync::Lazy;
use regex::Regex;

use super::blocks::{self as B, Block, Document};
use crate::pyutil;

const MAX_PAGES: usize = 3000;
const MAX_SECONDS: u64 = 120;
const EDGE_LINES: usize = 2;
const MIN_REPEAT_PAGES: usize = 3;
const MAX_HEADER_CHARS: usize = 60;
const MIN_HEADER_LETTERS: usize = 4;
const MIN_TEXT_CHARS: usize = 20;
const HEAD_RATIO: f64 = 1.12;
const HEAD_MAX_CHARS: usize = 60;
const MIN_INFERRED: usize = 3;
const HEAD_MAX_SHARE: f64 = 0.15;
const MAX_LEVEL: i64 = 3;

static PAGE_NO: Lazy<Regex> = Lazy::new(|| {
    Regex::new(concat!(r"(?i)^\s*(?:[-–—]\s*)?\d{1,4}(?:\s*[-–—])?\s*$",
                       r"|^\s*\d{1,4}\s*/\s*\d{1,4}\s*$",
                       r"|^\s*(?:page|p\.?)\s*\d{1,4}(?:\s*(?:of|/)\s*\d{1,4})?\s*$")).unwrap()
});
static TOC_TAIL: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?:\.{3,}|·{3,}|…{2,}|-{4,})\s*\d{1,4}\s*$").unwrap());
static WS: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+").unwrap());
static DIGITS: Lazy<Regex> = Lazy::new(|| Regex::new(r"\d+").unwrap());
// 파이썬 [#\W_]+ — '#', 글자·숫자가 아닌 것, 밑줄
static NONWORD: Lazy<Regex> = Lazy::new(|| Regex::new(r"[#\W_]+").unwrap());
static HANGUL_OR_LATIN: Lazy<Regex> = Lazy::new(|| Regex::new(r"[가-힣A-Za-z]").unwrap());

// \r\n | \r | \n 으로 줄 나누기(_LINE_SPLIT)
fn split_lines(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\r' {
            if it.peek() == Some(&'\n') {
                it.next();
            }
            out.push(std::mem::take(&mut cur));
        } else if c == '\n' {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    out.push(cur);
    out
}

//------------------------------------------------------------------
// PDF 추출 (진입점)
// -out: Ok(Document) / Err("PDF 열기 실패" · "PDF 텍스트층 없음(스캔 PDF)")
//------------------------------------------------------------------
pub fn extract(path: &str, title: &str) -> Result<Document, String> {
    extract_keep(path, title, None)
}

//------------------------------------------------------------------
// PDF 추출 — 고른 쪽만 (keep 이 None 이면 extract 와 같다)
//=> 비슷한 문서 찾기에서 쪽이 아주 많은 바깥 PDF 를 고른 쪽만 읽는다(pdfium::read_pages_keep).
//   읽지 않은 쪽은 빈 쪽이라 블록이 없고, 블록의 쪽 번호는 원래 쪽 번호 그대로다.
//
// -in: path · title = extract 와 같음 / keep = 쪽 번호(0부터), 전체 쪽 수 → 읽을지
//
// -out: Ok(Document) / Err("PDF 열기 실패" · "PDF 텍스트층 없음(스캔 PDF)")
//------------------------------------------------------------------
pub fn extract_keep(path: &str, title: &str, keep: Option<&dyn Fn(usize, usize) -> bool>) -> Result<Document, String> {
    let mut doc = Document::new("pdf", title);
    let t0 = std::time::Instant::now();
    // [bong][2026-12-02] 제목 판정 방식 — Size(옛 글자 크기 규칙)면 글꼴 크기를, Style(v2)이면 줄 모양을 읽는다
    let mode = crate::config::cfg().pdf_infer_headings;
    let infer = mode == crate::config::HeadingMode::Size;
    let use_style = mode == crate::config::HeadingMode::Style;
    let want_tables = crate::config::cfg().pdf_tables;
    let mut stop_note: Option<(usize, usize)> = None;
    let (raw_pages, _n) = crate::pdfium::read_pages_keep(path, infer, want_tables, use_style, keep, |i, n| {
        if i >= MAX_PAGES || t0.elapsed().as_secs() > MAX_SECONDS {
            stop_note = Some((i, n));
            return false;
        }
        true
    }).map_err(|e| if e.contains("적재") { e } else { "PDF 열기 실패: PdfiumError".to_string() })?;
    if let Some((i, n)) = stop_note {
        doc.warnings.push(format!("PDF 부분 추출 {}/{}쪽 (상한)", i, n));
    }
    // OCR — 스캔 쪽은 캐시에 글이 있으면 그 줄을 쪽 끝에 붙이고, 없으면 대기열로 보낼 쪽만 적는다
    //   (OCR 설계서 §4 · §6). 고른 쪽만 읽을 때(비슷한 문서 찾기)는 OCR 하지 않는다
    let mut ocr_rows: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    // 구조 분석을 켰을 때 쪽(0부터)마다 OCR 블록 — 줄 글(ocr_rows)은 머리말 판정 · 글자 수 세기에 그대로 쓴다
    let layout_on = crate::config::cfg().ocr_layout;
    let mut layout_in: Vec<crate::ocr::layout::PageIn> = vec![];
    let mut info = crate::ocr::DocOcr::default();
    // OCR 할 쪽(완료 · 대기 모두, 0부터) — 이 쪽들은 보이는 주석을 OCR 이 읽는다
    let mut ocr_set: std::collections::HashSet<usize> = std::collections::HashSet::new();
    if keep.is_none() && crate::ocr::enabled() {
        let (want, dropped) = crate::ocr::pdf_ocr_pages(&raw_pages);
        ocr_set.extend(want.iter().copied());
        if !want.is_empty() {
            let cache = crate::hash::content_hash(path).ok().and_then(|h| crate::ocr::load_cache(&h));
            for &i in &want {
                match cache.as_ref().and_then(|c| c.pages.get(&(i + 1))) {
                    Some(lines) => {
                        let boxes: Vec<(String, [f32; 4])> = lines.iter().map(|l| (l.t.clone(), l.b)).collect();
                        ocr_rows.insert(i, crate::ocr::group_rows(&boxes).into_iter().map(|r| r.0).collect());
                        if layout_on {
                            // 쪽 크기: pt → 200dpi 픽셀(캐시 좌표와 같은 단위)
                            let k = crate::ocr::DPI / 72.0;
                            let pg = &raw_pages[i];
                            // OCR 그림은 쪽 회전 표시(/Rotate)를 적용한 "보이는 모습"으로 그린다 — page_w · page_h 는 회전 전이므로
                            // 90 · 270° 표시가 붙은 쪽은 가로 · 세로를 바꿔 보이는 크기로 되돌린다(안 하면 머리말 · 꼬리말 범위가 틀어진다)
                            let (vw, vh) = if pg.page_rot % 2 == 1 { (pg.page_h, pg.page_w) } else { (pg.page_w, pg.page_h) };
                            // 누운 쪽을 90 · 270° 돌려 OCR 했으면 캐시 좌표는 바로 선 쪽 기준 — 쪽 크기도 가로 · 세로를 바꾼다
                            let rot = cache.as_ref().map_or(0, |c| c.page_rot(i + 1));
                            let size = if crate::ocr::swaps_sides(rot) { [vh * k, vw * k] } else { [vw * k, vh * k] };
                            layout_in.push(crate::ocr::layout::PageIn { no: i + 1, lines: boxes, size: Some(size) });
                        }
                        info.done.push(i + 1);
                    }
                    None => info.pending.push(i + 1),
                }
            }
            if dropped > 0 {
                doc.warnings.push(format!("OCR 부분 {}/{}쪽 (상한)", want.len(), want.len() + dropped));
            }
        }
    }
    if keep.is_none() {
        crate::ocr::note(path, info.clone());
    }
    let mut pages: Vec<Vec<String>> = vec![];
    let mut sizes: Vec<Vec<Option<f64>>> = vec![];
    let mut anchors: Vec<BTreeMap<usize, Vec<Vec<Vec<String>>>>> = vec![];
    // [bong][2026-12-02] 쪽마다 상자 블록 자리 — {줄 번호: [상자 글, …]} (설계서 4-2 · 4-3)
    let mut box_anchors: Vec<BTreeMap<usize, Vec<(String, bool)>>> = vec![];
    // 쪽마다 OCR 줄이 시작하는 줄 번호 — 이 번호부터는 OCR 출처 블록이다
    let mut ocr_from: Vec<usize> = vec![];
    // 쪽마다 본문 밖 글 — 줄 목록(pages)에 넣지 않는다: 머리말 · 꼬리말이 쪽 끝 2줄로 판정되므로
    // 섞으면 그 쪽의 꼬리말 판정이 밀린다
    let extras: Vec<Vec<String>> = raw_pages.iter().enumerate().map(|(pi, p)| page_extras(p, ocr_set.contains(&pi))).collect();
    for (pi, p) in raw_pages.iter().enumerate() {
        // 표가 있으면 표 글자를 뺀 글로 줄을 만든다(줄 수는 원문과 같다)
        // [bong][2026-12-02] 상자 글자도 본문에서 뺀다(같은 글이 본문 줄과 상자에 두 번 나가지 않게)
        let has_frames = !p.tables.is_empty() || !p.boxes.is_empty();
        let (body, at) = if has_frames { strip_tables(&p.text, &p.tables, &p.boxes) } else { (p.text.clone(), BTreeMap::new()) };
        let mut lines: Vec<String> = split_lines(&body).into_iter().map(|l| pyutil::rstrip(&l).to_string()).collect();
        // [bong][2026-12-02] 상자 블록 자리 · 상자 사이 흐름 화살표만 남은 줄 버리기
        box_anchors.push(box_blocks(&p.text, &p.boxes));
        if !p.boxes.is_empty() {
            for line in lines.iter_mut() {
                if is_arrow_only(line) {
                    line.clear();
                }
            }
        }
        // 글자 크기는 원문 글(p.text)로 잰다 — 줄바꿈을 그대로 두었으므로 줄 번호가 같다
        let mut sz = if infer { line_sizes(p, lines.len()) } else { vec![None; lines.len()] };
        ocr_from.push(lines.len());
        // 글자층 줄 뒤에 OCR 줄을 붙인다 — 글자층(쪽 번호·제목)이 먼저, 그림 속 본문이 뒤
        if let Some(rows) = ocr_rows.get(&pi) {
            lines.extend(rows.iter().cloned());
            sz.extend(std::iter::repeat(None).take(rows.len()));
        }
        pages.push(lines);
        sizes.push(sz);
        anchors.push(at);
    }
    doc.pages = Some(pages.len() as i64);
    let n_tables: usize = anchors.iter().map(|at| at.values().map(|v| v.len()).sum::<usize>()).sum();
    let count = |l: &String| l.chars().filter(|c| !pyutil::is_space(*c)).count();
    // 본문 밖 글자도 센다 — 글상자만 있는 스캔 PDF(OCR 끔)도 블록으로 돌려준다(설계서 정할 것 ③)
    let total: usize = pages.iter().chain(extras.iter()).map(|p| p.iter().map(count).sum::<usize>()).sum();
    // 글이 전부 표 안에 있는 쪽들도 텍스트층은 있는 것이다
    //   OCR 을 기다리는 쪽이 있으면 실패가 아니다 — 빈 문서로 돌려주고 색인이 대기열에 넣는다
    if total < MIN_TEXT_CHARS && n_tables == 0 && info.pending.is_empty() {
        return Err("PDF 텍스트층 없음(스캔 PDF)".into());
    }
    let edge = edge_kinds(&pages);
    // 구조 분석 결과를 쪽(1부터)별로 나눠 둔다 — 쪽의 글자층 줄 뒤에 넣는다(이전과 같은 자리)
    let mut layout_blocks: BTreeMap<i64, Vec<Block>> = BTreeMap::new();
    if layout_on && !layout_in.is_empty() {
        for b in crate::ocr::layout::analyze(&layout_in) {
            layout_blocks.entry(b.page.unwrap_or(0)).or_default().push(b);
        }
    }
    let heads = if infer { infer_headings(&pages, &sizes, &edge) } else { HashMap::new() };
    //==============================================================
    // [bong][2026-12-02] 제목 판정 v2 — 줄 글 + 줄 모양 → 제목(수준) · 캡션 · 합쳐진 줄
    //==============================================================
    let style_plan = if use_style {
        // 책갈피는 문서를 통째로 읽을 때만(고른 쪽만 읽는 비슷한 문서 찾기에서는 쓰지 않는다)
        let outline = if keep.is_none() { crate::pdfium::read_outline(path) } else { vec![] };
        let line_inputs = heading_inputs(&pages, &raw_pages, &ocr_from, &edge);
        // [bong][2026-12-05] 조문 문서 갈래(pdf.article_headings) — 규정 · 지침의 `제N조(제목)` 을 제목으로
        super::pdfheading::plan_with(&line_inputs, &outline, crate::config::cfg().pdf_article_headings)
    } else {
        super::pdfheading::Plan::default()
    };
    //==============================================================
    for (pi, (lines, at)) in pages.iter().zip(&anchors).enumerate() {
        let no = pi as i64 + 1;
        // 본문 밖 글은 글자층 줄 다음 · OCR 줄 앞에 한 번 넣는다
        let mut extra_done = false;
        // [bong][2026-12-02] 줄 읽기 순서 — 줄 모양을 읽었으면 배치(XY 자르기)로 다시 놓는다(pdf.reading_order).
        //   OCR 줄은 지금처럼 글자층 줄 뒤에 원래 순서로. 표 · 상자 블록은 자기 줄 자리를 따라간다
        let seq = page_line_order(&raw_pages[pi], lines.len(), ocr_from[pi], use_style && crate::config::cfg().pdf_reading_order);
        for j in seq {
            let ln = &lines[j];
            if j == ocr_from[pi] && !extra_done {
                push_extras(&mut doc.blocks, &extras[pi], no);
                extra_done = true;
            }
            // 이 줄에서 시작한 표를 먼저 — 표 앞 글(표 제목·단위)은 앞 줄에 이미 나왔다
            if let Some(tabs) = at.get(&j) {
                for rows in tabs {
                    doc.blocks.push(Block::table(rows.clone(), 0).pg(Some(no)));
                }
            }
            // [bong][2026-12-02] 이 줄에서 시작한 상자 — 상자 하나가 문단 블록 하나(줄 사이는 \n)
            //   한 줄짜리 넓은 제목 띠는 그림 · 표 제목(caption)
            if let Some(items) = box_anchors[pi].get(&j) {
                for (text, is_strip) in items {
                    let kind = if *is_strip { B::CAPTION } else { B::PARAGRAPH };
                    doc.blocks.push(Block::new(kind, text.clone()).pg(Some(no)));
                }
            }
            let t = pyutil::strip(ln);
            if t.is_empty() {
                continue;
            }
            // 구조 분석을 켰으면 OCR 줄은 아래에서 블록으로 한꺼번에 넣는다
            if layout_on && j >= ocr_from[pi] {
                continue;
            }
            // OCR 줄 — 제목 추론·머리말 판정 없이 본문 문단으로, 출처는 ocr
            if j >= ocr_from[pi] {
                doc.blocks.push(Block::new(B::PARAGRAPH, t).pg(Some(no)).src(B::SRC_OCR));
                continue;
            }
            if let Some(lv) = heads.get(&(no, j)) {
                doc.blocks.push(Block::new(B::HEADING, t).lv(*lv).pg(Some(no)).src(B::SRC_INFERRED));
                continue;
            }
            // [bong][2026-12-02] 제목 판정 v2 — 앞 줄 제목 · 캡션에 합쳐진 줄은 따로 내지 않는다
            if style_plan.absorbed.contains(&(no, j)) {
                continue;
            }
            if let Some(role) = style_plan.roles.get(&(no, j)) {
                let text = style_plan.texts.get(&(no, j)).cloned().unwrap_or_else(|| t.to_string());
                match role {
                    super::pdfheading::Role::Heading(lv) => {
                        doc.blocks.push(Block::new(B::HEADING, text).lv(*lv).pg(Some(no)).src(B::SRC_INFERRED));
                        // [bong][2026-12-05] 조문 줄 — 제목(`제3조(종류)`) 뒤 같은 줄 본문은 문단으로
                        if let Some(rest) = style_plan.after.get(&(no, j)) {
                            doc.blocks.push(Block::new(B::PARAGRAPH, rest.clone()).pg(Some(no)));
                        }
                    }
                    super::pdfheading::Role::Caption => {
                        doc.blocks.push(Block::new(B::CAPTION, text).pg(Some(no)).src(B::SRC_INFERRED));
                    }
                }
                continue;
            }
            // [bong][2026-12-05] 꺾인 조 제목의 다음 줄 — 제목 부분을 뗀 나머지만(빈 글이면 내지 않음)
            if let Some(rest) = style_plan.replaced.get(&(no, j)) {
                if !rest.is_empty() {
                    doc.blocks.push(Block::new(B::PARAGRAPH, rest.clone()).pg(Some(no)));
                }
                continue;
            }
            let kind = edge.get(&(no, j)).copied().unwrap_or(B::PARAGRAPH);
            doc.blocks.push(Block::new(kind, t).pg(Some(no)));
        }
        // OCR 줄이 없는 쪽(또는 구조 분석 블록을 쓰는 쪽)은 여기서 — OCR 구조 블록보다 앞
        if !extra_done {
            push_extras(&mut doc.blocks, &extras[pi], no);
        }
        // 이 쪽의 OCR 구조 블록 — 글자층 줄 뒤(이전 OCR 줄 자리)
        if let Some(bs) = layout_blocks.remove(&no) {
            doc.blocks.extend(bs);
        }
    }
    Ok(doc)
}

//------------------------------------------------------------------
// [bong][2026-12-02] 쪽 안 줄 순서 — 글자층 줄은 배치 순서(pdflayout), OCR 줄은 그 뒤 원래 순서
// -in: p = pdfium 쪽 결과(lines = 줄 모양) / n_lines = 줄 수(OCR 줄 포함) / ocr_from = OCR 줄 시작 번호
// -in: enabled = 배치 순서를 쓸지(끄면 0..n_lines 그대로)
// -out: 줄 번호 순서
//------------------------------------------------------------------
fn page_line_order(p: &crate::pdfium::PageText, n_lines: usize, ocr_from: usize, enabled: bool) -> Vec<usize> {
    let text_lines = ocr_from.min(n_lines);
    if !enabled || p.lines.is_empty() {
        return (0..n_lines).collect();
    }
    // 1) 글자층 줄 상자 — 모양 없는 줄(빈 줄)은 None
    let mut boxes: Vec<Option<super::pdflayout::LineBox>> = Vec::with_capacity(text_lines);
    for j in 0..text_lines {
        let b = p.lines.get(j).cloned().flatten().map(|s| super::pdflayout::LineBox {
            x0: s.x0 as f64,
            x1: s.x1 as f64,
            top: s.top as f64,
            bottom: s.bottom as f64,
        });
        boxes.push(b);
    }
    // 2) 배치 순서 + OCR 줄
    let mut seq = super::pdflayout::order_lines(&boxes);
    seq.extend(text_lines..n_lines);
    seq
}

//------------------------------------------------------------------
// [bong][2026-12-02] 제목 판정 v2 에 넣을 줄 목록 만들기
//=> 쪽마다 줄 글(표 글자를 뺀 것) + 줄 모양(pdfium 이 읽은 PageText.lines). 머리말 · 꼬리말 · 쪽번호 ·
//   OCR 줄은 skip 으로 둔다(판정하지 않고 이웃으로도 보지 않음).
//
// -in: pages    = 쪽마다 줄 글(OCR 줄 포함) / raw_pages = pdfium 쪽 결과(lines 는 글자층 줄만)
// -in: ocr_from = 쪽마다 OCR 줄이 시작하는 줄 번호 / edge = 머리말 · 꼬리말 · 쪽번호 줄
//
// -out: LineIn 목록(쪽 · 줄 순서)
//------------------------------------------------------------------
fn heading_inputs(pages: &[Vec<String>], raw_pages: &[crate::pdfium::PageText], ocr_from: &[usize],
                  edge: &HashMap<(i64, usize), &'static str>) -> Vec<super::pdfheading::LineIn> {
    // 쪽 가장자리 줄 열쇠(숫자 → #)별로 나온 쪽 수 — 머리말 · 꼬리말이 정말 되풀이되는지 보려고
    let key_pages = edge_key_pages(pages);
    let n_pages = pages.len().max(1);
    let mut out = vec![];
    for (pi, lines) in pages.iter().enumerate() {
        let no = pi as i64 + 1;
        let styles = &raw_pages[pi].lines;
        let zone = edge_zone(lines);
        // [bong][2026-12-02] 세로 글 줄(여백의 arXiv 도장 등)은 제목 판정에서 뺀다 — 영문 정답지 att_p1 · bert_p1
        let line_boxes: Vec<Option<super::pdflayout::LineBox>> = styles.iter().map(|s| s.as_ref().map(|s| super::pdflayout::LineBox {
            x0: s.x0 as f64, x1: s.x1 as f64, top: s.top as f64, bottom: s.bottom as f64,
        })).collect(); // 글자층 줄 상자(모양 없는 줄은 None)
        let vertical_flags = super::pdflayout::vertical_text_lines(&line_boxes); // 줄마다 세로 글인지
        for (j, ln) in lines.iter().enumerate() {
            let text = pyutil::strip(ln).to_string();
            // 줄 모양 — 글자층 줄이고 모양을 읽었을 때만
            let style = if j < ocr_from[pi] { styles.get(j).cloned().flatten() } else { None };
            let is_ocr = j >= ocr_from[pi];
            let is_vertical = vertical_flags.get(j).copied().unwrap_or(false); // [bong][2026-12-02] 세로 글 줄
            let skip = is_ocr || is_vertical || edge_skip(&text, edge.get(&(no, j)).copied(), zone.contains(&j), &key_pages, n_pages);
            out.push(super::pdfheading::LineIn { page: no, idx: j, text, style, skip });
        }
    }
    out
}

//------------------------------------------------------------------
// [bong][2026-12-02] 가장자리 줄을 제목 판정에서 뺄지
//=> 쪽번호는 늘 뺀다. 머리말 · 꼬리말로 잡힌 줄이라도
//    - 캡션 꼴(`* 출처 : 자체작성` 이 쪽마다 아래에 되풀이)이면 넣는다 → caption
//    - 번호 제목 꼴이고 그 글이 문서 쪽의 20% 이하에만 나오면 넣는다
//      (통합보고서는 품목마다 `(1) 세계시장` 이 쪽 맨 위에 와서 머리말로 잡힌다. 진짜 머리말은 거의 모든 쪽에 나온다)
//   머리말로 안 잡혔어도 가장자리에서 3쪽 이상 되풀이되는 글(머리말의 첫 등장)은 뺀다.
//
// -in: text = 줄 글 / kind = edge_kinds 결과 / in_zone = 쪽 맨 위 · 아래 2줄인지
// -in: key_pages = 가장자리 줄 열쇠 → 나온 쪽 수 / n_pages = 문서 쪽 수
// -out: true = 판정에서 뺀다
//------------------------------------------------------------------
fn edge_skip(text: &str, kind: Option<&'static str>, in_zone: bool, key_pages: &HashMap<String, usize>, n_pages: usize) -> bool {
    const MAX_HEADING_REPEAT: f64 = 0.2; // 번호 제목이 머리말 자리에서 되풀이되어도 이 비율 이하 쪽에만 나오면 제목으로 본다
    if kind == Some(B::PAGE_NUMBER) {
        return true;
    }
    let pages_seen = key_pages.get(&edge_key(text)).copied().unwrap_or(0);
    let is_repeated = pages_seen >= MIN_REPEAT_PAGES;
    let is_edge = kind.is_some() || (in_zone && is_repeated);
    if !is_edge {
        return false;
    }
    if super::pdfheading::is_caption(text) {
        return false;
    }
    let is_numbered = super::pdfheading::ladder_rank(text).is_some();
    let is_rare = (pages_seen as f64) <= n_pages as f64 * MAX_HEADING_REPEAT;
    !(is_numbered && is_rare)
}

// 가장자리 줄 열쇠 — edge_kinds 와 같은 규칙(공백 하나로, 숫자 → #)
fn edge_key(s: &str) -> String {
    DIGITS.replace_all(&WS.replace_all(s, " "), "#").to_string()
}

// 쪽 맨 위 · 아래 줄 번호(빈 줄 제외) — 머리말 판정(EDGE_LINES)보다 한 줄 넓게 본다
// => 머리말을 두 번 그린 문서(Keysight `SCPI Basics` 가 2 · 3번째 줄에 겹침)에서 셋째 줄 사본까지 잡으려고
fn edge_zone(lines: &[String]) -> Vec<usize> {
    const ZONE_LINES: usize = EDGE_LINES + 1;
    let idx: Vec<usize> = (0..lines.len()).filter(|&j| !pyutil::strip(&lines[j]).is_empty()).collect();
    let mut zone: Vec<usize> = idx.iter().take(ZONE_LINES).copied().collect();
    zone.extend(idx.iter().skip(idx.len().saturating_sub(ZONE_LINES)).copied());
    zone
}

// 가장자리 줄 열쇠 → 나온 쪽 수
fn edge_key_pages(pages: &[Vec<String>]) -> HashMap<String, usize> {
    let mut seen: HashMap<String, std::collections::HashSet<usize>> = HashMap::new();
    for (pi, lines) in pages.iter().enumerate() {
        for j in edge_zone(lines) {
            let key = edge_key(pyutil::strip(&lines[j]));
            seen.entry(key).or_default().insert(pi);
        }
    }
    seen.into_iter().map(|(k, v)| (k, v.len())).collect()
}

//------------------------------------------------------------------
// 쪽 하나에서 블록으로 넣을 본문 밖 글 고르기 (본문밖글읽기 설계서 6-3 A 안)
//=> OCR 하지 않는 쪽은 모두 넣는다. OCR 하는 쪽(완료 · 대기)은 보이는 주석이 그림에 그려져 OCR 이
//   읽으므로 숨긴 주석만 넣는다 — 같은 글이 두 번 들어가지 않게.
//
// -in: p     = 쪽 읽은 결과(extra 는 extra_text 켬일 때만 차 있다)
// -in: ocred = 이 쪽을 OCR 하나
//
// -out: 넣을 글 목록(쪽 안 위 → 아래 순서)
// -out: error = 예외 없음
//------------------------------------------------------------------
fn page_extras(p: &crate::pdfium::PageText, ocred: bool) -> Vec<String> {
    p.extra.iter().filter(|e| !ocred || e.hidden).map(|e| e.text.clone()).collect()
}

// 본문 밖 글 → 문단 블록(source "extra"). 글상자 하나가 블록 하나 — 안쪽 줄바꿈은 그대로 둔다
fn push_extras(out: &mut Vec<Block>, texts: &[String], no: i64) {
    for t in texts {
        out.push(Block::new(B::PARAGRAPH, t.clone()).pg(Some(no)).src(B::SRC_EXTRA));
    }
}

//------------------------------------------------------------------
// 쪽 글에서 표 글자 빼기 (Python pdf._strip_tables)
//=> 표 셀에 들어간 글자를 쪽 글에서 지운다(같은 글이 본문 줄과 표에 두 번 들어가지 않게).
//   줄바꿈은 그대로 두어 줄 번호가 원문과 같게 유지한다 — 글자 크기(line_sizes)와 맞추기 위해.
//   표마다 '첫 글자가 있던 줄'을 기록해 그 자리에 표 블록을 끼운다.
// -in: txt = 쪽 글 / tables = pdftable 결과
// -out: (표 글자를 뺀 글, {줄 번호: [표 행렬, …]})
//------------------------------------------------------------------
// [bong][2026-12-02] boxes = 상자 — 상자 글자도 지운다(자리는 box_blocks 가 따로 정한다)
fn strip_tables(txt: &str, tables: &[super::pdftable::Table], boxes: &[super::pdftable::TextBox])
                -> (String, BTreeMap<usize, Vec<Vec<Vec<String>>>>) {
    // 첫 글자 위치 → 표 (같은 위치면 뒤의 표가 이긴다 — 파이썬 dict 와 같다)
    let mut first: HashMap<usize, &Vec<Vec<String>>> = HashMap::new();
    let mut drop: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for t in tables {
        if let Some(&m) = t.used.iter().next() {
            first.insert(m, &t.rows);
        }
        drop.extend(t.used.iter().copied());
    }
    for b in boxes {
        drop.extend(b.used.iter().copied());
    }
    let chars: Vec<char> = txt.chars().collect();
    let mut out = String::with_capacity(txt.len());
    let mut at: BTreeMap<usize, Vec<Vec<Vec<String>>>> = BTreeMap::new();
    let (mut line, mut i) = (0usize, 0usize);
    while i < chars.len() {
        let ch = chars[i];
        if let Some(rows) = first.get(&i) {
            at.entry(line).or_default().push((*rows).clone());
        }
        if ch == '\r' || ch == '\n' {
            out.push(ch);
            // \r\n 은 줄바꿈 하나 — split_lines 와 같은 규칙
            if ch == '\r' && i + 1 < chars.len() && chars[i + 1] == '\n' {
                out.push('\n');
                i += 1;
            }
            line += 1;
        } else if !drop.contains(&i) {
            out.push(ch);
        }
        i += 1;
    }
    (out, at)
}

//==============================================================
// [bong][2026-12-02] 상자 블록 (PDF구조개선 설계서 4-2 · 4-3)
//==============================================================

// 흐름 화살표 글자 — 상자 사이 `→` · `▶` 만 남은 줄은 버린다
const ARROWS: &str = "→▶⇒➜➔▷►⟶➡↓▼⇨⇩↘➞";

// 줄이 화살표 · 공백만으로 되어 있는지(빈 줄은 아님)
fn is_arrow_only(line: &str) -> bool {
    let t = pyutil::strip(line);
    if t.is_empty() {
        return false;
    }
    t.chars().all(|c| pyutil::is_space(c) || ARROWS.contains(c))
}

// 글머리 기호로 시작하는지 — 상자 안 꺾인 글머리 잇기용
fn starts_with_bullet(line: &str) -> bool {
    match line.chars().next() {
        Some(c) => "•·▪Ÿ-∙○●‣◦".contains(c) || ('\u{e000}'..='\u{f8ff}').contains(&c) || ('\u{f0000}'..='\u{10fffd}').contains(&c),
        None => false,
    }
}

//------------------------------------------------------------------
// 상자 하나의 글 만들기
//=> 상자 글자를 쪽 글 순서대로 모으되, 그 사이에 줄바꿈이 있었으면 줄을 바꾸고, 상자 밖 글자가 끼어
//   있었으면(같은 줄의 다른 상자) 띄어 쓴다. 그 뒤 글머리로 시작하지 않는 줄이 글머리 줄 바로 뒤에 오면
//   꺾여 내려온 글머리로 보고 앞 줄에 붙인다(`•전문가위원회 전략품목별` + `요소기술 평가`).
//
// -in: chars = 쪽 글 글자 배열 / used = 상자 글자 위치(오름차순)
// -out: 상자 글(줄 사이 \n) — 글이 없으면 빈 문자열
//------------------------------------------------------------------
fn box_text(chars: &[char], used: &std::collections::BTreeSet<usize>) -> String {
    // 1) 줄 나누기
    let mut lines: Vec<String> = vec![String::new()];
    let mut prev: Option<usize> = None;
    for &pos in used {
        if pos >= chars.len() {
            continue;
        }
        if let Some(before) = prev {
            let between = &chars[before + 1..pos];
            let has_break = between.iter().any(|c| *c == '\r' || *c == '\n');
            if has_break {
                lines.push(String::new());
            } else if !between.is_empty() {
                lines.last_mut().unwrap().push(' ');
            }
        }
        let ch = chars[pos];
        // 못 읽은 글자는 공백으로(하류 extract.rs 와 같은 규칙)
        let ch = if ch == '\u{fffe}' || ch == '\u{ffff}' { ' ' } else { ch };
        lines.last_mut().unwrap().push(ch);
        prev = Some(pos);
    }
    // 2) 줄 다듬기 — 앞뒤 공백 떼기 · 겹친 공백 하나로 · 빈 줄 버리기
    let mut cleaned: Vec<String> = vec![];
    for line in lines {
        let squeezed = WS.replace_all(pyutil::strip(&line), " ").to_string();
        if !squeezed.is_empty() {
            cleaned.push(squeezed);
        }
    }
    // 3) 꺾인 글머리 잇기 — 앞 줄이 글머리로 시작하고 이 줄은 글머리 · 번호로 시작하지 않으면 앞 줄에 붙인다
    let mut joined: Vec<String> = vec![];
    for line in cleaned {
        let continues = match joined.last() {
            Some(last) => starts_with_bullet(last) && !starts_with_bullet(&line) && super::pdfheading::ladder_rank(&line).is_none(),
            None => false,
        };
        if continues {
            let last = joined.last_mut().unwrap();
            last.push(' ');
            last.push_str(&line);
        } else {
            joined.push(line);
        }
    }
    joined.join("\n")
}

//------------------------------------------------------------------
// 쪽의 상자들 → {줄 번호: [상자 글, …]}
//=> 상자 블록은 상자 첫 글자가 있던 줄 자리에 들어간다(표와 같은 규칙). 세로 범위가 50% 이상 겹치는
//   상자들(한 줄로 늘어선 단계 상자)은 그중 가장 앞 줄 자리에 왼쪽 → 오른쪽 순서로 모은다.
//
// -in: txt = 쪽 글 / boxes = 상자(pdftable::boxes_from)
// -out: 줄 번호 → (상자 글, 제목 띠인지) 목록
//------------------------------------------------------------------
fn box_blocks(txt: &str, boxes: &[super::pdftable::TextBox]) -> BTreeMap<usize, Vec<(String, bool)>> {
    let mut out: BTreeMap<usize, Vec<(String, bool)>> = BTreeMap::new();
    if boxes.is_empty() {
        return out;
    }
    let chars: Vec<char> = txt.chars().collect();
    // 1) 글자 위치 → 줄 번호 (split_lines 와 같은 규칙: \r\n 은 하나)
    let mut line_of: Vec<usize> = Vec::with_capacity(chars.len());
    let mut line: usize = 0;
    let mut k: usize = 0;
    while k < chars.len() {
        line_of.push(line);
        let ch = chars[k];
        if ch == '\r' && k + 1 < chars.len() && chars[k + 1] == '\n' {
            line_of.push(line);
            k += 2;
            line += 1;
            continue;
        }
        if ch == '\r' || ch == '\n' {
            line += 1;
        }
        k += 1;
    }
    // 2) 상자마다 글 · 첫 줄
    let mut items: Vec<(usize, &super::pdftable::TextBox, String)> = vec![];
    for b in boxes {
        let text = box_text(&chars, &b.used);
        let first = b.used.iter().next().copied().unwrap_or(0);
        if text.is_empty() || first >= line_of.len() {
            continue;
        }
        items.push((line_of[first], b, text));
    }
    // 3) 같은 높이 대역 상자끼리 — 가장 앞 줄 자리, 왼쪽 → 오른쪽
    let overlaps = |a: &super::pdftable::TextBox, b: &super::pdftable::TextBox| -> bool {
        let lo = a.bbox.1.max(b.bbox.1);
        let hi = a.bbox.3.min(b.bbox.3);
        let shorter = (a.bbox.3 - a.bbox.1).min(b.bbox.3 - b.bbox.1).max(0.1);
        hi - lo >= shorter * 0.5
    };
    let mut done = vec![false; items.len()];
    for i in 0..items.len() {
        if done[i] {
            continue;
        }
        let mut band: Vec<usize> = vec![i];
        for j in (i + 1)..items.len() {
            if !done[j] && overlaps(items[i].1, items[j].1) {
                band.push(j);
            }
        }
        let anchor = band.iter().map(|&k| items[k].0).min().unwrap_or(items[i].0);
        band.sort_by(|&a, &b| items[a].1.bbox.0.partial_cmp(&items[b].1.bbox.0).unwrap_or(std::cmp::Ordering::Equal));
        for &k in &band {
            done[k] = true;
            // [디버그] SDP_DEBUG_BOXES 가 있으면 상자 범위 · 글을 표준 오류로(조율 · 표본 확인용)
            if std::env::var_os("SDP_DEBUG_BOXES").is_some() {
                let b = items[k].1.bbox;
                eprintln!("BOX line{} [{:.0},{:.0},{:.0},{:.0}] {}", anchor, b.0, b.1, b.2, b.3, items[k].2.replace('\n', " ⏎ "));
            }
            out.entry(anchor).or_default().push((items[k].2.clone(), items[k].1.strip));
        }
    }
    out
}
//==============================================================

// 줄마다 글꼴 크기 중앙값(P-2). 글자 수와 글 길이가 다르면 그 쪽은 모름
fn line_sizes(p: &crate::pdfium::PageText, n_lines: usize) -> Vec<Option<f64>> {
    let sizes = match &p.sizes {
        Some(s) => s,
        None => return vec![None; n_lines],
    };
    let chars: Vec<char> = p.text.chars().collect();
    if p.n_chars as usize != chars.len() {
        return vec![None; n_lines];
    }
    let median = |v: &mut Vec<f64>| -> Option<f64> {
        if v.is_empty() {
            return None;
        }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let m = v.len();
        Some(if m % 2 == 1 { v[m / 2] } else { (v[m / 2 - 1] + v[m / 2]) / 2.0 })
    };
    let mut out = vec![];
    let mut cur: Vec<f64> = vec![];
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\r' || ch == '\n' {
            out.push(median(&mut cur));
            cur.clear();
            i += if ch == '\r' && i + 1 < chars.len() && chars[i + 1] == '\n' { 2 } else { 1 };
            continue;
        }
        if !pyutil::is_space(ch) {
            cur.push(pyutil::round_to(sizes.get(i).copied().unwrap_or(0.0), 1));
        }
        i += 1;
    }
    out.push(median(&mut cur));
    if out.len() == n_lines { out } else { vec![None; n_lines] }
}

// 글자 크기로 제목 줄 추정(P-2)
fn infer_headings(pages: &[Vec<String>], sizes: &[Vec<Option<f64>>], edge: &HashMap<(i64, usize), &'static str>)
                  -> HashMap<(i64, usize), i64> {
    let key = |f: f64| (f * 10.0).round() as i64; // 0.1 단위 크기를 정수 키로
    let mut weight: BTreeMap<i64, usize> = BTreeMap::new();
    let mut n_lines = 0usize;
    for (lines, szs) in pages.iter().zip(sizes) {
        for (ln, s) in lines.iter().zip(szs) {
            let t = pyutil::strip(ln);
            if let Some(s) = s {
                if *s != 0.0 && pyutil::clen(t) >= 15 {
                    *weight.entry(key(*s)).or_default() += pyutil::clen(t);
                }
            }
            if !t.is_empty() {
                n_lines += 1;
            }
        }
    }
    if weight.is_empty() {
        return HashMap::new();
    }
    // 최빈(가중) 크기 — 같으면 먼저 나온 것(파이썬 dict 순서)에 가깝게 작은 키
    let body = *weight.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).unwrap().0 as f64 / 10.0;
    let mut cand: Vec<((i64, usize), f64)> = vec![];
    for (pi, (lines, szs)) in pages.iter().zip(sizes).enumerate() {
        let no = pi as i64 + 1;
        for (j, (ln, s)) in lines.iter().zip(szs).enumerate() {
            let t = pyutil::strip(ln);
            let s = match s { Some(s) if *s != 0.0 => *s, _ => continue };
            if t.is_empty() || edge.contains_key(&(no, j)) || pyutil::clen(t) > HEAD_MAX_CHARS {
                continue;
            }
            if s >= body * HEAD_RATIO && HANGUL_OR_LATIN.is_match(t) && !TOC_TAIL.is_match(t) {
                cand.push(((no, j), s));
            }
        }
    }
    if cand.len() < MIN_INFERRED || cand.len() as f64 > n_lines as f64 * HEAD_MAX_SHARE {
        return HashMap::new();
    }
    let rk = |s: f64| (pyutil::round_to(s / body, 1) * 10.0).round() as i64;
    let mut ranks: Vec<i64> = cand.iter().map(|(_, s)| rk(*s)).collect();
    ranks.sort_unstable_by(|a, b| b.cmp(a));
    ranks.dedup();
    cand.into_iter().map(|(pos, s)| {
        let k = ranks.iter().position(|r| *r == rk(s)).unwrap_or(0) as i64;
        (pos, (k + 1).min(MAX_LEVEL))
    }).collect()
}

//------------------------------------------------------------------
// 쪽 가장자리 줄 종류 (머리말·꼬리말·쪽번호)
//------------------------------------------------------------------
pub(crate) fn edge_kinds(pages: &[Vec<String>]) -> HashMap<(i64, usize), &'static str> {
    let mut out: HashMap<(i64, usize), &'static str> = HashMap::new();
    // 키 순서를 처음 나온 순서로 지키려고 Vec 로 모은다
    let mut tops: Vec<(String, Vec<(i64, usize)>)> = vec![];
    let mut bottoms: Vec<(String, Vec<(i64, usize)>)> = vec![];
    for (pi, lines) in pages.iter().enumerate() {
        let no = pi as i64 + 1;
        let idx: Vec<usize> = (0..lines.len()).filter(|&j| !pyutil::strip(&lines[j]).is_empty()).collect();
        let top: Vec<usize> = idx.iter().take(EDGE_LINES).copied().collect();
        let bottom: Vec<usize> = idx.iter().skip(idx.len().saturating_sub(EDGE_LINES)).copied().collect();
        for (zone, picks) in [("top", top), ("bottom", bottom)] {
            for j in picks {
                let s = pyutil::strip(&lines[j]);
                if PAGE_NO.is_match(s) {
                    out.insert((no, j), B::PAGE_NUMBER);
                    continue;
                }
                let key = DIGITS.replace_all(&WS.replace_all(s, " "), "#").to_string();
                if pyutil::clen(s) > MAX_HEADER_CHARS || pyutil::clen(&NONWORD.replace_all(&key, "")) < MIN_HEADER_LETTERS {
                    continue;
                }
                let bucket = if zone == "top" { &mut tops } else { &mut bottoms };
                match bucket.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, v)) => v.push((no, j)),
                    None => bucket.push((key, vec![(no, j)])),
                }
            }
        }
    }
    for (bucket, kind) in [(&tops, B::HEADER), (&bottoms, B::FOOTER)] {
        for (_, spots) in bucket.iter() {
            let pages_seen: std::collections::HashSet<i64> = spots.iter().map(|s| s.0).collect();
            if pages_seen.len() >= MIN_REPEAT_PAGES {
                let mut uniq = spots.clone();
                uniq.sort();
                uniq.dedup();
                for spot in uniq.into_iter().skip(1) {
                    out.entry(spot).or_insert(kind);
                }
            }
        }
    }
    // [bong][2026-12-31] SDP-002 두 줄 안에 들지 못한 쪽 번호 — 숫자가 쪽을 따라 이어질 때만
    for spot in running_page_numbers(pages) {
        out.insert(spot, B::PAGE_NUMBER);
    }
    out
}

//------------------------------------------------------------------
// [bong][2026-12-31] SDP-002 쪽을 따라 하나씩 느는 쪽 번호 줄 찾기
//=> 출력 도장(`20240624 17:04:06 … www.korail.com`) 같은 줄이 가장자리에 끼면 `- 12 -` 가 셋째 줄로 밀려
//   edge_kinds 의 두 줄 안에 들지 못한다. 줄 수만 늘리면 본문의 숫자 줄을 지울 수 있으므로,
//   가장자리 네 줄 안의 쪽 번호 꼴 가운데 "숫자 − 쪽"이 문서 전체에서 같은 것만 고른다.
//    1) 쪽마다 맨 위 · 아래 네 줄에서 쪽 번호 꼴 줄의 숫자를 모은다
//    2) (숫자 − 쪽) 이 같은 쪽이 가장 많은 값을 고른다
//    3) 그 값의 쪽이 3쪽 이상이고 문서 쪽의 절반 이상일 때만 쪽 번호로 본다
// -in : pages = 쪽마다 줄 글
// -out: (쪽 번호(1부터), 줄 번호) 목록
//------------------------------------------------------------------
fn running_page_numbers(pages: &[Vec<String>]) -> Vec<(i64, usize)> {
    const WIDE_LINES: usize = 4;          // 가장자리에서 볼 줄 수
    const MIN_SHARE: f64 = 0.5;           // 이어진 쪽이 문서 쪽의 이 비율 이상
    let mut by_offset: BTreeMap<i64, Vec<(i64, usize)>> = BTreeMap::new();
    for (page_index, lines) in pages.iter().enumerate() {
        let page_no = page_index as i64 + 1;
        let filled: Vec<usize> = (0..lines.len()).filter(|&j| !pyutil::strip(&lines[j]).is_empty()).collect();
        let bottom_from = filled.len().saturating_sub(WIDE_LINES);
        for (order, &line_no) in filled.iter().enumerate() {
            let is_near_edge = order < WIDE_LINES || order >= bottom_from;
            let text = pyutil::strip(&lines[line_no]);
            if !is_near_edge || !PAGE_NO.is_match(text) {
                continue;
            }
            // 첫 숫자가 지금 쪽(`3 / 30` 이면 3)
            let number = DIGITS.find(text).and_then(|m| m.as_str().parse::<i64>().ok());
            if let Some(number) = number {
                by_offset.entry(number - page_no).or_default().push((page_no, line_no));
            }
        }
    }
    // 가장 많은 쪽에서 이어진 차이
    let mut best: Vec<(i64, usize)> = vec![];
    let mut best_pages = 0usize;
    for spots in by_offset.into_values() {
        let seen: std::collections::HashSet<i64> = spots.iter().map(|s| s.0).collect();
        if seen.len() > best_pages {
            best_pages = seen.len();
            best = spots;
        }
    }
    let is_enough = best_pages >= MIN_REPEAT_PAGES && best_pages as f64 >= pages.len() as f64 * MIN_SHARE;
    if !is_enough {
        return vec![];
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdfium::{ExtraKind, ExtraText, PageText};

    // 시험용 쪽 — 보이는 글상자 하나, 숨긴 글상자 하나
    fn page_with_notes() -> PageText {
        let mut p = crate::pdfium::read_pages_empty_for_test();
        p.extra = vec![
            ExtraText { kind: ExtraKind::FreeText, text: "보임".into(), hidden: false, rect: [0.0, 0.0, 10.0, 10.0] },
            ExtraText { kind: ExtraKind::FreeText, text: "숨김".into(), hidden: true, rect: [0.0, 0.0, 10.0, 10.0] },
        ];
        p
    }

    // [bong][2026-12-31] SDP-002 출력 도장에 밀린 쪽 번호는 지우고, 이어지지 않는 본문 숫자는 남긴다
    #[test]
    fn running_page_numbers_need_a_sequence() {
        let page = |lines: &[&str]| -> Vec<String> { lines.iter().map(|l| l.to_string()).collect() };
        // 셋째 줄에 밀린 `- N -` 다섯 쪽
        let pages: Vec<Vec<String>> = (1..=5).map(|n| {
            page(&["정보공개 규정", "20240624 www.example.com", &format!("- {} -", n), "본문 하나", "7", "본문 둘", "본문 셋", "본문 넷", "본문 다섯"])
        }).collect();
        let found = running_page_numbers(&pages);
        assert_eq!(found, vec![(1, 2), (2, 2), (3, 2), (4, 2), (5, 2)]);
        let edge = edge_kinds(&pages);
        assert_eq!(edge.get(&(3, 2)), Some(&B::PAGE_NUMBER));
        assert_eq!(edge.get(&(3, 4)), None); // 쪽마다 같은 숫자 7 = 본문
        // 숫자가 들쭉날쭉한 줄(연도 · 수량)은 쪽 번호가 아니다
        let tables: Vec<Vec<String>> = [2021, 15, 2023, 8].iter().map(|n| page(&["가", "나", &n.to_string(), "다", "라", "마", "바"])).collect();
        assert!(running_page_numbers(&tables).is_empty());
        // 여섯 쪽 가운데 두 쪽만 맞으면 우연
        let few: Vec<Vec<String>> = (1..=6).map(|n| page(&["가", "나", if n <= 2 { if n == 1 { "1" } else { "2" } } else { "글" }, "다", "라", "마", "바"])).collect();
        assert!(running_page_numbers(&few).is_empty());
    }

    // OCR 하지 않는 쪽은 보이는 · 숨긴 주석을 모두 넣는다
    #[test]
    fn extras_on_text_page_take_all() {
        assert_eq!(page_extras(&page_with_notes(), false), vec!["보임".to_string(), "숨김".to_string()]);
    }

    // OCR 하는 쪽은 그림에 안 그려진 숨긴 주석만 넣는다(보이는 것은 OCR 이 읽는다)
    #[test]
    fn extras_on_ocr_page_take_hidden_only() {
        assert_eq!(page_extras(&page_with_notes(), true), vec!["숨김".to_string()]);
    }

    // 본문 밖 글 블록은 source "extra" 문단이고 쪽 번호가 붙는다
    #[test]
    fn extra_blocks_are_paragraphs_from_extra() {
        let mut out = vec![];
        push_extras(&mut out, &["가".to_string()], 3);
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].kind, out[0].source, out[0].page), (B::PARAGRAPH, B::SRC_EXTRA, Some(3)));
    }

    // [bong][2026-12-02] 상자 글 — 줄바꿈은 줄로, 꺾인 글머리는 앞 줄에 붙이고, 제목 줄은 따로
    #[test]
    fn box_text_joins_wrapped_bullets() {
        let txt = "② 요소기술 평가\r\n•전문가위원회 전략품목별\r\n요소기술 평가\r\n•핵심기술 선정";
        let chars: Vec<char> = txt.chars().collect();
        let mut used = std::collections::BTreeSet::new();
        for (k, c) in chars.iter().enumerate() {
            if *c != '\r' && *c != '\n' {
                used.insert(k);
            }
        }
        assert_eq!(box_text(&chars, &used), "② 요소기술 평가\n•전문가위원회 전략품목별 요소기술 평가\n•핵심기술 선정");
    }

    // [bong][2026-12-02] 같은 높이로 늘어선 상자는 가장 앞 줄 자리에 왼쪽 → 오른쪽 순서
    #[test]
    fn boxes_in_a_row_go_left_to_right() {
        use super::super::pdftable::TextBox;
        let txt = "② 평가 상자 글자들입니다\r\n① 도출 상자 글자들입니다";
        let chars: Vec<char> = txt.chars().collect();
        let line_break = txt.chars().position(|c| c == '\r').unwrap();
        let first: std::collections::BTreeSet<usize> = (0..line_break).collect();
        let second: std::collections::BTreeSet<usize> = (line_break + 2..chars.len()).collect();
        let right = TextBox { bbox: (300.0, 500.0, 400.0, 600.0), used: first, strip: false };
        let left = TextBox { bbox: (50.0, 500.0, 150.0, 600.0), used: second, strip: false };
        let out = box_blocks(txt, &[right, left]);
        assert_eq!(out.len(), 1);
        let texts = &out[&0];
        assert!(texts[0].0.starts_with("① 도출"));
        assert!(texts[1].0.starts_with("② 평가"));
    }

    // [bong][2026-12-02] 화살표만 남은 줄
    #[test]
    fn arrow_only_lines() {
        assert!(is_arrow_only("  →  ▶ "));
        assert!(!is_arrow_only("→ ④ 기술로드맵 기획"));
        assert!(!is_arrow_only(""));
    }
}
