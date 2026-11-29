//------------------------------------------------------------------
// 블록 → 마크다운(MD) 글 (MD출력 설계서 2026-11-29)
//=> 블록 하나를 MD 글로 쓰는 렌더러. 두 곳에서 같이 쓴다.
//    A) 추출 결과의 "markdown" — document_md(문서 전체)
//    B) chunk.format = "md" 청크 — 절 단위(section_units)와 쪽 찾기(unit_pages)가 block_md · heading_md · table_parts 를 쓴다
//   자르는 기준은 블록이고, 여기서는 글 모양만 정한다.
//------------------------------------------------------------------

use once_cell::sync::Lazy;
use regex::Regex;

use super::blocks::{self as B, Block, Document};
use super::tables;
use crate::pyutil;

// 아라비아 숫자 번호로 시작하는 목록 글 — "1. 항목" · "2) 항목" (MD 순서 목록 표시로 그대로 쓴다)
static ORDERED: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\d{1,9}[.)](\s|$)").unwrap());
// 목록 글 머리에서 떼어 낼 글머리표(뒤에 공백이 올 때만)
const BULLETS: &[char] = &['•', '●', '○', '◦', '■', '□', '▪', '◆', '◇', '·', '∙', '-', '*', '+'];
// 목록 깊이 상한 — 들여쓰기 6칸 이하(4칸 이상 들여 쓴 줄이 코드 블록으로 읽히는 일을 줄인다)
const MAX_LIST_DEPTH: i64 = 4;
// MD 제목 단계 상한
const MAX_HEADING: i64 = 6;

//------------------------------------------------------------------
// 제목 한 줄 — "#"×수준 + 제목(공백 한 칸으로 접음)
//
// -in: level = 제목 수준(1~9, 7 이상은 6)
// -in: text  = 제목 글
//
// -out: "## 3. 예산 현황"
// -out: error = 예외 없음
//------------------------------------------------------------------
pub fn heading_md(level: i64, text: &str) -> String {
    let n = level.clamp(1, MAX_HEADING) as usize;
    format!("{} {}", "#".repeat(n), pyutil::collapse_ws(text))
}

// 빈 줄을 걷고 줄마다 앞뒤 공백을 뗀 줄들
fn lines_of(s: &str) -> Vec<&str> {
    s.split('\n').map(|l| pyutil::strip(l)).filter(|l| !l.is_empty()).collect()
}

// 문단 줄 — 머리가 '#' 이면 제목으로 읽히지 않게 '\#'
fn escape_line(l: &str) -> String {
    if l.starts_with('#') {
        format!("\\{}", l)
    } else {
        l.to_string()
    }
}

// 문단 · 캡션 — 줄마다 다듬어 줄바꿈으로 잇는다
fn paragraph_md(text: &str) -> String {
    lines_of(text).into_iter().map(escape_line).collect::<Vec<_>>().join("\n")
}

// 글 머리의 글머리표(+ 공백)를 뗀다 — 없으면 그대로
fn strip_bullet(s: &str) -> &str {
    if let Some(c) = s.chars().next() {
        if BULLETS.contains(&c) {
            let rest = &s[c.len_utf8()..];
            if rest.starts_with(|ch: char| pyutil::is_space(ch)) {
                let r = pyutil::lstrip(rest);
                if !r.is_empty() {
                    return r;
                }
            }
        }
    }
    s
}

//------------------------------------------------------------------
// 목록 항목 — 들여쓰기 2×(깊이−1) + "- " + 글
//=> 글머리표(•·- 등)는 떼고 "- " 로, "1." "2)" 처럼 숫자 번호로 시작하면 그 번호를 그대로 표시로 쓴다.
//   여러 줄이면 다음 줄들은 같은 깊이 + 2칸으로 들여 쓴다(같은 항목으로 읽히게).
//
// -in: level = 목록 깊이(1부터, 0 은 1, 5 이상은 4)
// -in: text  = 항목 글
//
// -out: MD 글(글이 비면 빈 글)
// -out: error = 예외 없음
//------------------------------------------------------------------
pub fn list_md(level: i64, text: &str) -> String {
    let lines = lines_of(text);
    let Some(first) = lines.first() else { return String::new() };
    let pad = "  ".repeat((level.clamp(1, MAX_LIST_DEPTH) - 1) as usize);
    let head = if ORDERED.is_match(first) { first.to_string() } else { format!("- {}", strip_bullet(first)) };
    let mut out = vec![format!("{}{}", pad, head)];
    for l in &lines[1..] {
        out.push(format!("{}  {}", pad, l));
    }
    out.join("\n")
}

//------------------------------------------------------------------
// 표 → (머리글 두 줄, 값 행 줄들)
//=> MD 표는 머리글 줄이 꼭 있어야 한다.
//    · 머리글 1행 → 그 행
//    · 머리글 2행 이상 → 열마다 위아래 글을 " / " 로 잇는다(같은 글 · 빈 칸은 한 번 · 빼고)
//    · 머리글 0행 → 빈 머리글 "|  |  |" (첫 행은 값일 수 있어 끌어올리지 않는다)
//   칸 수가 다른 행은 가장 넓은 행에 맞춰 빈 칸을 채운다. 구분 줄은 짧게 "|---|---|".
//
// -in: rows        = 행 × 칸 글
// -in: header_rows = 머리글 행 수
//
// -out: ("| 머리 |\n|---|", ["| 값 |", …])
// -out: error = 예외 없음
//------------------------------------------------------------------
pub fn table_parts(rows: &[Vec<String>], header_rows: usize) -> (String, Vec<String>) {
    let width = rows.iter().map(|r| r.len()).max().unwrap_or(0).max(1);
    let nh = header_rows.min(rows.len());
    let cell = |r: &[String], j: usize| r.get(j).map(|c| tables::clean_cell(c)).unwrap_or_default();
    let head: Vec<String> = (0..width).map(|j| {
        let mut parts: Vec<String> = vec![];
        for r in &rows[..nh] {
            let c = cell(&r[..], j);
            if !c.is_empty() && !parts.contains(&c) {
                parts.push(c);
            }
        }
        parts.join(" / ")
    }).collect();
    let header = format!("{}\n|{}", tables::render_row(&head), "---|".repeat(width));
    let body = rows[nh..].iter().map(|r| {
        let v: Vec<String> = (0..width).map(|j| cell(&r[..], j)).collect();
        tables::render_row(&v)
    }).collect();
    (header, body)
}

//------------------------------------------------------------------
// 표 블록 전체 MD — 칸 글(rows)이 없는 옛 JSON 이면 표 글을 그대로
//------------------------------------------------------------------
pub fn table_md(b: &Block) -> String {
    match b.rows.as_ref().filter(|r| !r.is_empty()) {
        Some(rows) => {
            let (header, body) = table_parts(rows, b.header_rows);
            if body.is_empty() {
                header
            } else {
                format!("{}\n{}", header, body.join("\n"))
            }
        }
        None => lines_of(&b.text).join("\n"),
    }
}

//------------------------------------------------------------------
// 블록 하나 → MD 글 (핵심)
//    heading = "#"×수준 · list_item = "- " 목록 · table = MD 표 · note = "> " 인용
//    code = ``` 울타리 · 그 밖(문단 · 캡션 …) = 글 그대로(머리 '#' 만 '\#')
//
// -in: b = 블록
//
// -out: MD 글(글이 없으면 빈 글)
// -out: error = 예외 없음
//------------------------------------------------------------------
pub fn block_md(b: &Block) -> String {
    match b.kind {
        B::HEADING => {
            if pyutil::strip(&b.text).is_empty() {
                String::new()
            } else {
                heading_md(b.level, &b.text)
            }
        }
        B::LIST_ITEM => list_md(b.level, &b.text),
        B::TABLE => table_md(b),
        B::NOTE => lines_of(&b.text).into_iter().map(|l| format!("> {}", l)).collect::<Vec<_>>().join("\n"),
        B::CODE => {
            // 코드는 줄 안 들여쓰기를 지킨다 — 앞뒤 빈 줄만 걷는다
            let body = b.text.trim_start_matches(|c: char| c == '\n' || c == '\r').trim_end();
            if body.is_empty() {
                String::new()
            } else {
                format!("```\n{}\n```", body)
            }
        }
        _ => paragraph_md(&b.text),
    }
}

//------------------------------------------------------------------
// 문서 전체 MD (A — 호출 옵션 "markdown")
//=> 1) 폴백 평문(legacy)이면 블록이 없으므로 raw_text 그대로
//    2) 머리말 · 꼬리말 · 쪽 번호 · 목차는 청크와 같이 뺀다
//    3) 블록 사이는 빈 줄, 이어지는 목록 항목끼리만 줄바꿈 하나
//   합성 제목("슬라이드 3" · "발표자 노트")은 구조가 보이게 MD 제목으로 낸다.
//
// -in: doc = 추출 결과
//
// -out: MD 글
// -out: error = 예외 없음
//------------------------------------------------------------------
pub fn document_md(doc: &Document) -> String {
    if let Some(r) = &doc.raw_text {
        return r.clone();
    }
    let mut out = String::new();
    let mut prev_list = false;
    for b in &doc.blocks {
        if B::excluded(b.kind) {
            continue;
        }
        let s = block_md(b);
        if s.is_empty() {
            continue;
        }
        let is_list = b.kind == B::LIST_ITEM;
        if !out.is_empty() {
            out.push_str(if prev_list && is_list { "\n" } else { "\n\n" });
        }
        out.push_str(&s);
        prev_list = is_list;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(v: &[&[&str]]) -> Vec<Vec<String>> {
        v.iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect()
    }

    #[test]
    // 제목 수준 → '#' 개수, 7 이상은 6
    fn headings() {
        assert_eq!(heading_md(2, " 3. 예산\n현황 "), "## 3. 예산 현황");
        assert_eq!(heading_md(9, "가"), "###### 가");
        assert_eq!(heading_md(0, "가"), "# 가");
    }

    #[test]
    // 목록 — 깊이 들여쓰기 · 글머리표 떼기 · 숫자 번호 그대로 · 깊이 상한 · 여러 줄
    fn lists() {
        assert_eq!(list_md(1, "• 본예산 기준"), "- 본예산 기준");
        assert_eq!(list_md(2, "추경 제외"), "  - 추경 제외");
        assert_eq!(list_md(1, "1. 첫째"), "1. 첫째");
        assert_eq!(list_md(1, "-5% 감소"), "- -5% 감소");
        assert_eq!(list_md(9, "깊음"), "      - 깊음");
        assert_eq!(list_md(1, "첫 줄\n  둘째 줄"), "- 첫 줄\n  둘째 줄");
        assert_eq!(list_md(1, "  "), "");
    }

    #[test]
    // 표 — 머리글 1 · 2 · 0행, 칸 수 맞추기
    fn tables_md() {
        let (h, b) = table_parts(&rows(&[&["부서", "예산"], &["총무팀", "1,200"]]), 1);
        assert_eq!(h, "| 부서 | 예산 |\n|---|---|");
        assert_eq!(b, vec!["| 총무팀 | 1,200 |"]);
        let (h, _) = table_parts(&rows(&[&["구분", "예산"], &["구분", "본예산"], &["가", "1"]]), 2);
        assert_eq!(h, "| 구분 | 예산 / 본예산 |\n|---|---|");
        let (h, b) = table_parts(&rows(&[&["가", "1", "x"], &["나"]]), 0);
        assert_eq!(h, "|  |  |  |\n|---|---|---|");
        assert_eq!(b, vec!["| 가 | 1 | x |", "| 나 |  |  |"]);
    }

    #[test]
    // 문단 머리 '#' 은 '\#', 노트는 '> ', 코드는 울타리
    fn other_blocks() {
        assert_eq!(block_md(&Block::new(B::PARAGRAPH, "#해시태그\n 둘째 ")), "\\#해시태그\n둘째");
        assert_eq!(block_md(&Block::new(B::NOTE, "출처: 예산과")), "> 출처: 예산과");
        assert_eq!(block_md(&Block::new(B::CODE, "\nfn main() {\n    x();\n}\n")), "```\nfn main() {\n    x();\n}\n```");
    }

    #[test]
    // 문서 MD — 머리말 · 목차 빠짐, 목록끼리 줄바꿈 하나, 그 밖은 빈 줄, 합성 제목 포함
    fn document() {
        let mut d = Document::new("docx", "보고서");
        d.blocks.push(Block::new(B::HEADER, "머리말"));
        d.blocks.push(Block::new(B::TOC, "목차 1"));
        d.blocks.push(Block::new(B::HEADING, "3. 예산 현황").lv(1));
        d.blocks.push(Block::new(B::PARAGRAPH, "다음과 같다."));
        d.blocks.push(Block::new(B::LIST_ITEM, "• 본예산 기준").lv(1));
        d.blocks.push(Block::new(B::LIST_ITEM, "추경 제외").lv(2));
        d.blocks.push(Block::table(rows(&[&["부서", "예산"], &["총무팀", "1,200"]]), 1));
        let mut s = Block::new(B::HEADING, "슬라이드 3").lv(2);
        s.synthetic = true;
        d.blocks.push(s);
        d.blocks.push(Block::new(B::FOOTER, "꼬리말"));
        assert_eq!(
            document_md(&d),
            "# 3. 예산 현황\n\n다음과 같다.\n\n- 본예산 기준\n  - 추경 제외\n\n| 부서 | 예산 |\n|---|---|\n| 총무팀 | 1,200 |\n\n## 슬라이드 3"
        );
    }

    #[test]
    // 폴백 평문은 raw_text 그대로
    fn legacy() {
        let mut d = Document::new("legacy", "문");
        d.raw_text = Some("평문\n| a | b |".into());
        assert_eq!(document_md(&d), "평문\n| a | b |");
    }
}
