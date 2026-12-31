//------------------------------------------------------------------
// 조문 문서(규정 · 지침 · 법령) 제목 나누기 — HWP · HWPX · DOC · DOCX 공통 단계 (SDP-002)
//=> 규정은 `제6조(여비) ① 여비는 …` 처럼 제목과 본문이 한 문단이다. 이 단계는 그 문단을
//   제목 `제6조(여비)` 와 문단 `① 여비는 …` 로 나누고, 장 · 절 · 부칙 · 별표 표지도 제목으로 올린다.
//    1) 문단 · 목록 · 제목 블록을 줄로 편다(표 · 머리말 · 각주 · 목차 · OCR 줄은 보지 않는다)
//    2) PDF 와 같은 판정(pdfarticle::detect)으로 조문 문서인지 본다 — 규칙은 그쪽 한 곳에만 둔다
//    3) 조문 문서면 블록을 나누고 수준을 매긴다. 아니면 아무것도 바꾸지 않는다
//   나누기 전과 뒤의 글(공백 제외)은 같다.
//
// 호출 예시
//   let is_article_doc = article::split_articles(&mut doc);  // 조문 문서였으면 true
//------------------------------------------------------------------

use std::collections::HashMap;

use super::blocks::{self as B, Block, Document};
use super::pdfarticle::{self, ArticleDoc};
use super::pdfheading::LineIn;
use crate::pyutil;

// 이 단계를 거치는 형식 — PDF 는 pdfheading 이 줄 모양까지 보며 따로 한다
const ARTICLE_FORMATS: &[&str] = &["hwp", "hwpx", "doc", "docx"];

//------------------------------------------------------------------
// 조문 문서면 제목을 나눈다 (진입점)
//
// -in: doc = 추출한 문서(제자리에서 바꾼다)
//
// -out: true = 조문 문서라 나눴음 → 부른 쪽은 정규식 제목 폴백을 돌리지 않는다 / false = 그대로
//------------------------------------------------------------------
pub fn split_articles(doc: &mut Document) -> bool {
    let is_target = ARTICLE_FORMATS.contains(&doc.format.as_str());
    if !is_target || !crate::config::cfg().article_headings {
        return false;
    }

    // 1) 블록 → 줄 목록. spots = (블록 번호, 줄 번호) → 줄 목록 안 자리
    let mut lines: Vec<LineIn> = vec![];
    let mut spots: HashMap<(usize, usize), usize> = HashMap::new();
    for (block_no, block) in doc.blocks.iter().enumerate() {
        if !is_candidate(block) {
            continue;
        }
        for (line_no, line) in block.text.split('\n').enumerate() {
            let text = pyutil::strip(line).to_string();
            spots.insert((block_no, line_no), lines.len());
            lines.push(LineIn {
                // 조 제목이 다음 줄로 꺾인 것은 같은 블록 안에서만 잇는다 → 블록마다 다른 쪽으로 둔다
                page: block_no as i64,
                idx: line_no,
                skip: is_toc_entry(&text),
                text,
                style: None,
            });
        }
    }

    // 2) 조문 문서인지
    let Some(article) = pdfarticle::detect(&lines) else {
        return false;
    };

    // 3) 블록 나누기
    let mut out: Vec<Block> = vec![];
    for (block_no, block) in std::mem::take(&mut doc.blocks).into_iter().enumerate() {
        if !is_candidate(&block) {
            out.push(block);
            continue;
        }
        split_block(block, block_no, &lines, &spots, &article, &mut out);
    }
    doc.blocks = out;
    true
}

//------------------------------------------------------------------
// 조문을 찾아볼 블록인지 — 본문 글만(표 칸의 `제3조(적용)` 이나 합성 제목 · OCR 줄은 뺀다)
//------------------------------------------------------------------
fn is_candidate(block: &Block) -> bool {
    let is_text = block.kind == B::PARAGRAPH || block.kind == B::LIST_ITEM || block.kind == B::HEADING;
    is_text && !block.synthetic && block.source != B::SRC_OCR
}

//------------------------------------------------------------------
// 점선 없이 쪽 번호로 끝나는 목차 줄인지 — `제1조(목적)\t3`
//=> 목차의 조 제목까지 제목으로 올리면 같은 조가 두 번 나온다
//------------------------------------------------------------------
fn is_toc_entry(text: &str) -> bool {
    const MAX_PAGE_DIGITS: usize = 4;
    let Some((head, tail)) = text.rsplit_once('\t') else {
        return false;
    };
    let number = pyutil::strip(tail);
    let is_page = !number.is_empty() && number.len() <= MAX_PAGE_DIGITS && number.bytes().all(|b| b.is_ascii_digit());
    is_page && pyutil::strip(head).starts_with('제')
}

//------------------------------------------------------------------
// 블록 하나 나누기
//=> 줄을 차례로 보며 제목 줄이면 앞에 모은 글을 먼저 내고 제목을 낸다. 제목 줄이 없으면 블록을 그대로 둔다.
//
// -in: block · block_no = 나눌 블록과 번호
// -in: lines · spots    = 1) 에서 만든 줄 목록과 자리
// -in: article          = 조문 판정 결과(조 제목 · 장절 종류)
// -in: out              = 결과를 붙일 목록
//------------------------------------------------------------------
fn split_block(block: Block, block_no: usize, lines: &[LineIn], spots: &HashMap<(usize, usize), usize>,
               article: &ArticleDoc, out: &mut Vec<Block>) {
    let raw_lines: Vec<&str> = block.text.split('\n').collect();
    let mut pending: Vec<String> = vec![];          // 아직 내지 않은 본문 줄
    let mut wrapped_rest: Option<String> = None;    // 앞줄에서 꺾인 조 제목의 다음 줄 — 제목을 뗀 나머지
    let mut found = false;                          // 이 블록에서 제목을 하나라도 떼었는지
    let mut pieces: Vec<Block> = vec![];

    for (line_no, raw_line) in raw_lines.iter().enumerate() {
        // 앞줄 제목이 이 줄까지 이어졌으면 나머지만 본문으로
        if let Some(rest) = wrapped_rest.take() {
            if !rest.is_empty() {
                pending.push(rest);
            }
            continue;
        }
        let position = spots.get(&(block_no, line_no)).copied();
        let line = position.map(|p| &lines[p]);
        let text = line.map(|l| l.text.as_str()).unwrap_or("");
        let is_skipped = line.map(|l| l.skip).unwrap_or(true);

        // 조 제목
        let article_head = position.and_then(|p| article.heads.get(&p));
        if let Some(head) = article_head {
            flush(&mut pending, &block, found, &mut pieces);
            pieces.push(heading(&block, &head.head, article.article_level()));
            found = true;
            if !head.rest.is_empty() {
                pending.push(head.rest.clone());
            }
            if let Some((_, rest)) = &head.next {
                wrapped_rest = Some(rest.clone());
            }
            continue;
        }
        // 편 · 장 · 절 · 관, 부칙 · 별표 · 별지 표지
        let mut label_level: Option<i64> = None;
        if !is_skipped {
            if let Some(part) = pdfarticle::part_kind(text) {
                label_level = Some(article.part_level(part));
            } else if pdfarticle::is_appendix_label(text) {
                label_level = Some(article.appendix_level());
            }
        }
        if let Some(level) = label_level {
            flush(&mut pending, &block, found, &mut pieces);
            pieces.push(heading(&block, text, level));
            found = true;
            continue;
        }
        pending.push(raw_line.to_string());
    }

    if !found {
        out.push(block); // 제목 줄이 없는 블록 — 글자 하나도 바꾸지 않는다
        return;
    }
    flush(&mut pending, &block, found, &mut pieces);
    out.append(&mut pieces);
}

//------------------------------------------------------------------
// 제목 블록 — 파일이 제목으로 표시한 문단이면 출처(parser)를 그대로, 아니면 regex
//------------------------------------------------------------------
fn heading(origin: &Block, text: &str, level: i64) -> Block {
    let source = if origin.kind == B::HEADING { origin.source } else { B::SRC_REGEX };
    Block::new(B::HEADING, text).lv(level.min(9)).pg(origin.page).src(source)
}

//------------------------------------------------------------------
// 모아 둔 본문 줄 → 블록 하나
//=> 제목 뒤의 글은 문단으로 낸다. 제목 앞에 있던 글은 원래 종류를 지킨다.
// -in: after_heading = 이 블록에서 이미 제목을 떼었는지
//------------------------------------------------------------------
fn flush(pending: &mut Vec<String>, origin: &Block, after_heading: bool, pieces: &mut Vec<Block>) {
    let joined = std::mem::take(pending).join("\n");
    let text = pyutil::strip(&joined);
    if text.is_empty() {
        return;
    }
    let mut kind = origin.kind;
    let mut level = origin.level;
    if after_heading {
        kind = B::PARAGRAPH;
        level = 0;
    }
    pieces.push(Block::new(kind, text).lv(level).pg(origin.page).src(origin.source));
}

//------------------------------------------------------------------
// 단위 시험
//------------------------------------------------------------------
#[cfg(test)]
mod tests {
    use super::*;

    // 문단들로 문서 만들기
    fn document(format: &str, texts: &[&str]) -> Document {
        let mut doc = Document::new(format, "여비규정");
        for text in texts {
            doc.blocks.push(Block::new(B::PARAGRAPH, *text));
        }
        doc
    }

    // (종류, 수준, 글) 목록
    fn brief(doc: &Document) -> Vec<(&'static str, i64, &str)> {
        doc.blocks.iter().map(|b| (b.kind, b.level, b.text.as_str())).collect()
    }

    // 공백을 뺀 문서 글 전체
    fn ink(doc: &Document) -> String {
        doc.full_text().chars().filter(|c| !c.is_whitespace()).collect()
    }

    const RULE: &[&str] = &[
        "제1장 총칙", "제1조(목적) 이 규정은 여비를 정한다.", "제2조(정의)\t① 여비란 …", "② 일비란 …",
        "제3조(적용 범위)", "임직원에게 적용한다.", "제2장 국내여비", "제4조(여비) ① 여비는 …", "제5조(정의)에 따라 지급한다.",
        "제5조(일비) 일비는 …", "제5조의2(특례) 다만 …", "부칙", "제1조(시행일) 2027년부터", "제2조(경과조치) 종전의",
        "[별표 1] 지급기준표",
    ];

    #[test]
    fn one_line_articles_are_split_with_levels() {
        let mut doc = document("hwpx", RULE);
        let before = ink(&doc);
        assert!(split_articles(&mut doc));
        assert_eq!(ink(&doc), before); // 글은 하나도 잃지 않는다
        let list = brief(&doc);
        assert_eq!(&list[..6], &[
            (B::HEADING, 2, "제1장 총칙"), (B::HEADING, 3, "제1조(목적)"), (B::PARAGRAPH, 0, "이 규정은 여비를 정한다."),
            (B::HEADING, 3, "제2조(정의)"), (B::PARAGRAPH, 0, "① 여비란 …"), (B::PARAGRAPH, 0, "② 일비란 …"),
        ]);
        assert!(list.contains(&(B::PARAGRAPH, 0, "제5조(정의)에 따라 지급한다."))); // 조사가 붙은 인용은 본문
        assert!(list.contains(&(B::HEADING, 3, "제5조의2(특례)")));
        assert!(list.contains(&(B::HEADING, 2, "부칙")));
        assert!(list.contains(&(B::HEADING, 3, "제1조(시행일)"))); // 부칙에서 되풀이된 번호
        assert!(list.contains(&(B::HEADING, 2, "[별표 1] 지급기준표")));
        assert!(doc.blocks.iter().filter(|b| b.kind == B::HEADING).all(|b| b.source == B::SRC_REGEX));
    }

    // SDP-001 US3 — HWP 도 같은 단계를 지나고, 별표 아래 표는 그 별표 밑에 놓인다
    #[test]
    fn hwp_uses_the_same_rule() {
        let mut doc = document("hwp", RULE);
        doc.blocks.push(Block::table(vec![vec!["직급".into(), "일비".into()], vec!["임원".into(), "25,000".into()]], 1));
        crate::docmodel::postprocess::finalize(&mut doc);
        let last_heading = doc.blocks.iter().rev().find(|b| b.kind == B::HEADING).map(|b| b.text.clone());
        assert_eq!(last_heading.as_deref(), Some("[별표 1] 지급기준표"));
        assert_eq!(doc.blocks.last().map(|b| b.kind), Some(B::TABLE));
        assert_eq!(doc.blocks.iter().filter(|b| b.kind == B::HEADING).count(), 12); // 장 2 · 조 8(부칙 안 2 포함) · 부칙 · 별표
    }

    #[test]
    fn many_articles_in_one_paragraph() {
        let mut doc = document("docx", &["머리글\n제1조(가) 하나\n이어진 줄\n제2조(나) 둘\n제3조(다) 셋\n제4조(라\n마) 넷\n제5조(바) 다섯"]);
        let before = ink(&doc);
        assert!(split_articles(&mut doc));
        assert_eq!(ink(&doc), before);
        assert_eq!(&brief(&doc)[..3], &[(B::PARAGRAPH, 0, "머리글"), (B::HEADING, 2, "제1조(가)"), (B::PARAGRAPH, 0, "하나\n이어진 줄")]);
        assert!(brief(&doc).contains(&(B::HEADING, 2, "제4조(라 마)")));
    }

    #[test]
    fn other_documents_stay_the_same() {
        // 법 조문을 몇 줄 옮긴 보고서 — 그대로
        let mut report = document("hwpx", &["1. 근거", "제3조(정의) 이 법에서", "제17조(지원) 국가는", "제2장 총칙"]);
        let before = format!("{:?}", report.blocks);
        assert!(!split_articles(&mut report));
        assert_eq!(format!("{:?}", report.blocks), before);
        // 대상이 아닌 형식(PDF 는 따로 한다)
        assert!(!split_articles(&mut document("pdf", RULE)));
    }

    #[test]
    fn tables_and_toc_are_not_touched() {
        let mut doc = document("hwpx", &["제1조(목적)\t1", "제2조(정의)\t1", "제3조(적용)\t2"]);
        let mut rule = document("hwpx", RULE);
        doc.blocks.push(Block::table(vec![vec!["제3조(적용)".into(), "내용".into()]], 0));
        doc.blocks.append(&mut rule.blocks);
        assert!(split_articles(&mut doc));
        assert_eq!(brief(&doc)[0], (B::PARAGRAPH, 0, "제1조(목적)\t1"));
        assert_eq!(doc.blocks[3].rows.as_ref().unwrap()[0][0], "제3조(적용)");
    }

    // 파일이 제목으로 표시한 조 — 수준만 맞추고 출처는 그대로, 조문과 상관없는 제목은 두어 둔다
    #[test]
    fn parser_headings_keep_their_source() {
        let mut doc = document("docx", RULE);
        doc.blocks.insert(0, Block::new(B::HEADING, "여비규정").lv(1));
        doc.blocks[2].kind = B::HEADING;
        doc.blocks[2].level = 7;
        assert!(split_articles(&mut doc));
        assert_eq!(brief(&doc)[0], (B::HEADING, 1, "여비규정"));
        assert_eq!((doc.blocks[2].level, doc.blocks[2].source), (3, B::SRC_PARSER));
        assert_eq!(doc.blocks[3].kind, B::PARAGRAPH);
    }
}
