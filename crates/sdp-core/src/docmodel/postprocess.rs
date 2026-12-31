//------------------------------------------------------------------
// 블록 후처리 (Python docmodel/postprocess.py)
//    1) 정제 — 토크나이저를 죽이는 문자 제거
//    2) 표 정리 — 한 칸짜리 표(글상자)는 문단으로, 나머지는 셀을 한 줄로 다듬어 렌더링
//    3) 목차 표시 — 점선 리더 + 쪽번호 줄이 이어지면 toc(청크 제외)
//    3-1) [bong][2026-12-02] PDF 공백 접기 — 글 블록 줄마다 앞뒤 공백 떼기 · 2칸↑ 공백을 1칸으로(목차 꼴 줄 제외)
//    3-2) [bong][2026-12-31] 조문 문서(HWP · HWPX · DOC · DOCX)의 `제N조(제목)` 나누기 — SDP-002 article.rs
//    4) 제목 폴백 — 파일 제목이 너무 적으면 정규식(structure)으로 추측
//    5) 무손실 검사 — 제외된 글자가 지나치게 많으면 평문 폴백
//------------------------------------------------------------------

use once_cell::sync::Lazy;
use regex::Regex;

use super::blocks::{self as B, Block, Document};
use super::tables;
use crate::extract::{expand_row, sanitize};
use crate::pyutil;
use crate::structure;

const MIN_PARSER_HEADINGS: usize = 3;
const MIN_KEPT_RATIO: f64 = 0.7;
static TOC_LINE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?:\.{3,}|·{3,}|…{2,}|-{4,}|_{4,}|\s{6,})\s*\d{1,4}\s*$").unwrap());
const MIN_TOC_RUN: usize = 3;
const NO_REGEX_FORMATS: &[&str] = &["pptx", "xlsx"];
const STACKED_ROW_FORMATS: &[&str] = &["doc"];

fn para_like(k: &str) -> bool {
    k == B::PARAGRAPH || k == B::LIST_ITEM
}

//------------------------------------------------------------------
// 후처리 진입점 — 문서를 제자리에서 바꾼다
//------------------------------------------------------------------
pub fn finalize(doc: &mut Document) {
    if !doc.is_blocks() {
        return;
    }
    sanitize_doc(doc);
    tidy_tables(doc);
    // 빈 블록은 합성 제목만 남긴다
    doc.blocks.retain(|b| b.synthetic || !pyutil::strip(&b.text).is_empty()
        || (b.kind == B::TABLE && b.rows.as_ref().map(|r| !r.is_empty()).unwrap_or(false)));
    mark_toc(doc);
    squeeze_pdf_spaces(doc); // [bong][2026-12-02] 목차 판정(\s{6,} 쪽번호) 뒤에 접어야 목차가 그대로 잡힌다
    // [bong][2026-12-31] SDP-002 조문 문서면 `제N조(제목)` 을 제목으로 나눈다 — 나눴으면 정규식 폴백은 돌지 않는다
    // => 폴백은 파일 제목이 3개 이상이면 돌지 않고, 돌아도 줄 전체가 조 제목일 때만 잡아 한 줄 조문을 놓친다
    let is_article_doc = super::article::split_articles(doc);
    if !is_article_doc {
        heading_fallback(doc);
    }
    lossless_check(doc);
}

// 1) 정제
fn sanitize_doc(doc: &mut Document) {
    for b in doc.blocks.iter_mut() {
        if !b.text.is_empty() {
            b.text = sanitize(&b.text).0;
        }
        if let Some(rows) = b.rows.as_mut() {
            for row in rows.iter_mut() {
                for c in row.iter_mut() {
                    if !c.is_empty() {
                        *c = sanitize(c).0;
                    }
                }
            }
        }
    }
}

// 2) 표 정리
fn tidy_tables(doc: &mut Document) {
    let fmt = doc.format.clone();
    let mut out = vec![];
    for mut b in std::mem::take(&mut doc.blocks) {
        if b.kind != B::TABLE {
            out.push(b);
            continue;
        }
        let rows = b.rows.take().unwrap_or_default();
        if rows.is_empty() {
            continue;
        }
        let width = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        if width <= 1 {
            // 한 칸짜리 표 — 셀 안 줄을 문단으로 펼친다
            for row in &rows {
                let cell = row.first().map(|s| s.as_str()).unwrap_or("");
                for line in cell.split('\n') {
                    let t = pyutil::strip(line);
                    if !t.is_empty() {
                        out.push(Block::new(B::PARAGRAPH, t).pg(b.page).src(b.source));
                    }
                }
            }
            continue;
        }
        let mut rows = rows;
        if STACKED_ROW_FORMATS.contains(&fmt.as_str()) {
            let (r, h) = expand_stacked(rows, b.header_rows);
            rows = r;
            b.header_rows = h;
        }
        let cleaned: Vec<Vec<String>> = rows.iter().map(|r| r.iter().map(|c| tables::clean_cell(c)).collect()).collect();
        b.header_rows = tables::header_rows(&cleaned, b.header_rows);
        b.text = tables::render(&cleaned);
        b.rows = Some(cleaned);
        out.push(b);
    }
    doc.blocks = out;
}

// 눕힌 행 펼치기(DOC 표)
fn expand_stacked(rows: Vec<Vec<String>>, n_header: usize) -> (Vec<Vec<String>>, usize) {
    let mut out = vec![];
    let mut new_header = 0;
    for (i, row) in rows.into_iter().enumerate() {
        let stacked = row.iter().filter(|c| c.split('\n').count() >= 3).count();
        let expanded = if stacked >= 2 { expand_row(&row) } else { vec![] };
        let part = if expanded.is_empty() { vec![row] } else { expanded };
        if i < n_header {
            new_header += part.len();
        }
        out.extend(part);
    }
    (out, new_header)
}

// 3) 목차 표시
fn mark_toc(doc: &mut Document) {
    let mut run: Vec<usize> = vec![];
    let close = |run: &mut Vec<usize>, blocks: &mut [Block]| {
        if run.len() >= MIN_TOC_RUN {
            for &i in run.iter() {
                blocks[i].kind = B::TOC;
            }
        }
        run.clear();
    };
    for i in 0..doc.blocks.len() {
        let b = &doc.blocks[i];
        if (para_like(b.kind) || b.kind == B::HEADING) && !b.synthetic && TOC_LINE.is_match(pyutil::strip(&b.text)) {
            run.push(i);
            continue;
        }
        close(&mut run, &mut doc.blocks);
    }
    close(&mut run, &mut doc.blocks);
}

//------------------------------------------------------------------
// 3-1) [bong][2026-12-02] PDF 공백 접기 (PDF구조개선 설계서 5장)
//=> PDF 글자층에서 온 글 블록에 남은 겹친 공백을 정리한다.
//    1) 줄마다 앞뒤 공백을 뗀다 — 정제(sanitize)가 못 읽은 글자(U+FFFE)를 공백으로 바꾸며 생긴 것 포함
//    2) 줄 안 공백 2칸 이상 → 1칸. 단 목차 꼴 줄(TOC_LINE: 점선 · 긴 공백 + 쪽 번호)은 그대로(원문 모양 보존)
//    3) 표 · 코드 · 목차 블록은 손대지 않는다. PDF 가 아닌 형식은 그대로(0.5.x 결과와 같게)
//------------------------------------------------------------------
const SQUEEZE_KINDS: &[&str] = &[B::PARAGRAPH, B::HEADING, B::LIST_ITEM, B::CAPTION, B::HEADER, B::FOOTER];
static MULTI_SPACE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[ \t\u{a0}\u{3000}]{2,}").unwrap());

fn squeeze_pdf_spaces(doc: &mut Document) {
    if doc.format != "pdf" {
        return;
    }
    for b in doc.blocks.iter_mut() {
        if !SQUEEZE_KINDS.contains(&b.kind) || b.synthetic {
            continue;
        }
        b.text = squeeze_text(&b.text);
    }
}

//------------------------------------------------------------------
// 블록 글 하나 접기 — 줄(\n)마다 따로
// -in : text = '  (시장전망)  자가학습  기반 '
// -out: '(시장전망) 자가학습 기반'
//------------------------------------------------------------------
fn squeeze_text(text: &str) -> String {
    let mut lines: Vec<String> = vec![];
    for line in text.split('\n') {
        let trimmed = pyutil::strip(line);
        // 목차 꼴 줄은 긴 공백 + 쪽 번호 모양을 그대로 둔다
        if TOC_LINE.is_match(trimmed) {
            lines.push(trimmed.to_string());
            continue;
        }
        lines.push(MULTI_SPACE.replace_all(trimmed, " ").to_string());
    }
    lines.join("\n")
}

// 4) 제목 폴백
fn heading_fallback(doc: &mut Document) {
    if NO_REGEX_FORMATS.contains(&doc.format.as_str()) {
        return;
    }
    let n = doc.blocks.len();
    let parser_heads: Vec<usize> = (0..n).filter(|&i| {
        let b = &doc.blocks[i];
        b.kind == B::HEADING && !b.synthetic && b.source == B::SRC_PARSER
    }).collect();
    if parser_heads.len() >= MIN_PARSER_HEADINGS {
        return;
    }
    let mut head_ids: std::collections::HashSet<usize> = parser_heads.into_iter().collect();
    let inferred: Vec<usize> = (0..n).filter(|&i| {
        let b = &doc.blocks[i];
        b.kind == B::HEADING && !b.synthetic && b.source == B::SRC_INFERRED
    }).collect();
    // [bong][2026-12-02] PDF 제목 판정 v2 가 제목을 3개 이상 찾았으면 정규식 폴백은 돌지 않는다(설계서 3-7)
    // => 폴백이 일러두기 문장(`1. 본 보고서의 내용을 …`)을 번호절 제목으로 올리던 것을 막는다.
    //    옛 규칙(Size)은 예전처럼 inferred 위에 정규식 제목을 붙인다
    // [bong][2026-12-02] 제목이 3개 미만이어도 돌지 않는다 — 1쪽 문서(영문 벤치)에서 폴백이 각주(`95 Ibid.`) · 쪽 머리말
    //   (`314 Yarrow`) · 번호 목록(`1. When changing …`) · 연도 줄을 번호절 제목으로 올리던 것. 번호 제목은 v2 사다리가 잡는다
    let is_pdf_style = doc.format == "pdf" && crate::config::cfg().pdf_infer_headings == crate::config::HeadingMode::Style;
    if is_pdf_style {
        return;
    }
    let mut base = 0;
    if inferred.len() >= MIN_PARSER_HEADINGS {
        base = inferred.iter().map(|&i| doc.blocks[i].level.max(1)).max().unwrap_or(0);
    } else {
        head_ids.extend(inferred);
    }
    let text = (0..n).filter(|&i| para_like(doc.blocks[i].kind) || head_ids.contains(&i))
        .map(|i| doc.blocks[i].text.as_str()).collect::<Vec<_>>().join("\n");
    let g = structure::detect_grammar(&text);
    let n_app = structure::appendix_count(&text);
    if g.is_none() && n_app < structure::MIN_APPENDIX {
        return;
    }
    let offset = if g.is_some() && n_app > 0 { 1 } else { 0 };
    let mut out = vec![];
    for (i, mut b) in std::mem::take(&mut doc.blocks).into_iter().enumerate() {
        // OCR 줄은 제목으로 올리지 않는다 — 스캔 표 행("3 소매금융여신심사부 1 …")이 번호 제목으로 잡힌다
        if (!para_like(b.kind) && !head_ids.contains(&i)) || b.source == B::SRC_OCR {
            out.push(b);
            continue;
        }
        let (first, _, rest) = pyutil::partition(&b.text, "\n");
        let (first, rest) = (first.to_string(), rest.to_string());
        let level = regex_level(g, &first, offset).map(|l| (l + base).min(9));
        match level {
            None => {
                if head_ids.contains(&i) {
                    b.kind = B::PARAGRAPH;
                    b.level = 0;
                }
                out.push(b);
            }
            Some(lv) => {
                out.push(Block::new(B::HEADING, pyutil::strip(&first)).lv(lv).pg(b.page).src(B::SRC_REGEX));
                if !pyutil::strip(&rest).is_empty() {
                    out.push(Block::new(b.kind, pyutil::strip(&rest)).lv(b.level).pg(b.page).src(b.source));
                }
            }
        }
    }
    doc.blocks = out;
}

// 정규식 제목 줄의 수준
fn regex_level(g: Option<(&'static str, &'static Regex)>, line: &str, offset: i64) -> Option<i64> {
    static NUM: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\s*(\d+(?:\.\d+)*)").unwrap());
    let s = pyutil::rstrip(line);
    if let Some((name, pat)) = g {
        if structure::grammar_fullmatch(pat, s) {
            if name == "마크다운" {
                let st = pyutil::strip(s);
                let hashes = pyutil::clen(st) - pyutil::clen(pyutil::lstrip_chars(st, "#"));
                return Some((hashes as i64 + offset).min(9));
            }
            if name == "번호절" {
                let depth = NUM.captures(s).map(|c| c.get(1).unwrap().as_str().split('.').count()).unwrap_or(1);
                return Some((depth as i64 + offset).min(9));
            }
            return Some(1 + offset);
        }
    }
    if structure::appendix_fullmatch(s) {
        return Some(1);
    }
    None
}

// 5) 무손실 검사
fn lossless_check(doc: &mut Document) {
    let size = |b: &Block| -> usize {
        if b.synthetic { 0 } else { b.text.chars().filter(|c| !pyutil::is_space(*c)).count() }
    };
    let total: usize = doc.blocks.iter().map(size).sum();
    if total == 0 {
        doc.raw_text = Some(String::new());
        return;
    }
    let kept: usize = doc.blocks.iter().filter(|b| !B::excluded(b.kind)).map(size).sum();
    if (kept as f64) < total as f64 * MIN_KEPT_RATIO {
        doc.warnings.push(format!("제외 블록이 본문의 {:.0}% — 표시 오류로 보고 평문 폴백",
                                  (1.0 - kept as f64 / total as f64) * 100.0));
        doc.raw_text = Some(doc.full_text());
    }
}

#[cfg(test)]
mod squeeze_tests {
    use super::*;

    // [bong][2026-12-02] 줄마다 앞뒤 공백 떼기 · 겹친 공백 1칸 · 여러 줄 상자 글은 줄 구조 유지
    #[test]
    fn squeeze_collapses_spaces() {
        assert_eq!(squeeze_text("  (시장전망)  자가학습   기반 "), "(시장전망) 자가학습 기반");
        assert_eq!(squeeze_text("8    전략품목"), "8 전략품목");
        assert_eq!(squeeze_text("① 요소기술 도출 \n •전략품목  현황 분석"), "① 요소기술 도출\n•전략품목 현황 분석");
    }

    // 목차 꼴 줄(긴 공백 + 쪽 번호)은 그대로
    #[test]
    fn squeeze_keeps_toc_lines() {
        assert_eq!(squeeze_text("1. 개요        3"), "1. 개요        3");
        assert_eq!(squeeze_text("가. 정의  ········ 12"), "가. 정의  ········ 12");
    }

    // PDF 가 아닌 문서는 손대지 않는다
    #[test]
    fn squeeze_only_pdf() {
        let mut doc = Document::new("docx", "t");
        doc.blocks.push(Block::new(B::PARAGRAPH, "가  나"));
        squeeze_pdf_spaces(&mut doc);
        assert_eq!(doc.blocks[0].text, "가  나");
        let mut pdf = Document::new("pdf", "t");
        pdf.blocks.push(Block::new(B::PARAGRAPH, "가  나"));
        pdf.blocks.push(Block::table(vec![vec!["a  b".to_string()]], 0));
        squeeze_pdf_spaces(&mut pdf);
        assert_eq!(pdf.blocks[0].text, "가 나");
        assert_eq!(pdf.blocks[1].rows.as_ref().unwrap()[0][0], "a  b"); // 표 칸은 그대로
    }
}
