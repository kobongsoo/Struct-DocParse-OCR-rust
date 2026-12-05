//------------------------------------------------------------------
// PDF 조문 문서(규정 · 지침 · 시행세칙 · 법령) 제목 판정 — [bong][2026-12-05]
//=> 규정류는 정부 보고서와 번호 체계가 반대다.
//     보고서 : `1.` = 절 제목, `가.` = 소제목
//     규정   : `제N장` › `제N절` › `제N조(제목) 본문…` › `①` 항 › `1.` 호 › `가.` 목 — `1.` `가.` `①` 은 목록 항목
//   그리고 조문은 제목과 본문이 한 줄(`제3조(감사의 종류) ① 감사는 …`)이라 줄 모양으로는 제목이 아니다.
//   그래서 문서가 "조문 문서"(조 번호가 차례로 이어지는 줄 머리가 여럿)이면
//     1) 줄 머리 `제N조(제목)` 을 제목으로 떼어 내고 나머지는 문단으로
//     2) `제N편/장/절/관 …` 짧은 줄 · `부칙` · `[별표 N]` · `[별지 제N호 서식]` 표지 줄은 모양과 상관없이 제목
//     3) `1.` `가.` `①` 처럼 사다리 번호로 시작하는 줄은 본문보다 눈에 띌 때(크거나 굵음)만 제목
//   수준은 문서에 나온 단위로 매긴다: 문서 제목 1 › 편 › 장 › 절 › 관 › 조 (없는 단위는 건너뜀),
//   부칙 · 별표 · 별지 표지는 장과 같은 단, 그 아래 서식 · 표 제목은 한 단 아래.
//   (structure.rs 의 평문 `조문` 문법과 같은 꼴 — 그쪽은 줄 전체가 `제N조(제목)` 일 때만 본다)
//
// 호출 예시
//   let art = pdfarticle::detect(&lines);          // 조문 문서가 아니면 None
//   if let Some(art) = art { art.heads.get(&pos) … }
//------------------------------------------------------------------
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::HashMap;

use super::pdfheading::LineIn;
use crate::pyutil;

//------------------------------------------------------------------
// 전역 상수
//------------------------------------------------------------------
pub const ARTICLE_RUN_MIN: usize = 4;   // 조 번호가 차례로 이어진 걸음(제1조→제2조 …)이 이 이상이면 조문 문서
                                        // => 보고서가 법 조문을 몇 줄 옮겨 적은 정도(번호가 띄엄띄엄)는 걸리지 않게
const TITLE_MAX_CHARS: usize = 40;      // 조 제목 괄호 안 최대 글자 수(`(임직원의 행동강령 위반 행위에 대한 신고)` 정도)
const WRAP_CLOSE_MAX: usize = 30;       // 조 제목이 다음 줄로 꺾였을 때 다음 줄 앞 이 글자 안에 `)` 가 있어야
const LABEL_MAX_CHARS: usize = 40;      // 장 · 절 · 부칙 · 별표 표지 줄 최대 글자 수(공백 뺀) — 넘으면 본문 문장

// 줄 머리 조 번호 + 괄호 제목 — `제3조(감사의 종류)` · `제3조의2 (적용 범위)` · 전각 괄호도
static ARTICLE_HEAD: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^제\s*(\d{1,3})\s*조(?:\s*의\s*(\d{1,2}))?\s*[(（]([^()（）]{1,40})[)）]").unwrap()
});
// 조 제목이 줄 끝에서 꺾인 줄 — `제12조(임직원의 행동강령 위반 행위에 대한 신고 및` (닫는 괄호 없음)
static ARTICLE_OPEN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^제\s*(\d{1,3})\s*조(?:\s*의\s*(\d{1,2}))?\s*[(（]([^()（）]*)$").unwrap()
});
// 편 · 장 · 절 · 관 줄 — `제1장 총칙` · `제2절 보수` (번호 뒤가 공백 · 줄 끝)
static PART: Lazy<Regex> = Lazy::new(|| Regex::new(r"^제\s*\d{1,3}\s*(편|장|절|관)(?:\s|$)").unwrap());
// 부칙 · 별표 · 별지 · 서식 표지 줄
//   `부칙` · `부칙 <제12호, 2023.8.28.>` · `[별표 2] (제9조 관련)` · `[별지 제1호 서식]` · `별표 1 (제5조 관련)`
static APPENDIX_LABEL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(concat!(
        r"^부\s*칙(?:\s*[<(\[（〈].*)?$",
        r"|^[\[【〔]\s*(?:별\s*표|별\s*지|서\s*식|별\s*첨|붙\s*임)[^\]】〕]{0,20}[\]】〕]",
        r"|^(?:별\s*표|별\s*지)\s*(?:제\s*)?\d{1,3}\s*(?:호)?\s*(?:서\s*식)?\s*(?:[(（].*[)）])?$",
    )).unwrap()
});
// 문장 끝(표지 줄이 아닌 본문) — `… 같다.` · `… 한다` · 끝 마침표
static SENTENCE_END: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?:다|함|음)\.?\s*$|[.,]\s*$").unwrap());

//------------------------------------------------------------------
// 구조 단위 종류 — 수준 매기기 순서(편이 가장 위)
//------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    Pyeon, // 편
    Jang,  // 장
    Jeol,  // 절
    Gwan,  // 관
}

//------------------------------------------------------------------
// 줄 머리 조문 제목 하나
// -필드: head = 제목으로 낼 글(`제3조(감사의 종류)`)
// -필드: rest = 같은 줄 나머지(본문 문단으로 낼 글, 없으면 빈 글)
// -필드: next = 조 제목이 다음 줄로 꺾였을 때 (다음 줄 위치, 그 줄에서 제목을 뗀 나머지 글)
//------------------------------------------------------------------
#[derive(Debug, Clone, PartialEq)]
pub struct ArticleHead {
    pub head: String,
    pub rest: String,
    pub next: Option<(usize, String)>,
}

//------------------------------------------------------------------
// 조문 문서 판정 결과
// -필드: heads = 줄 위치(lines 안 번호) → 조문 제목
// -필드: parts = 문서에 나온 편 · 장 · 절 · 관 종류(수준 매기기용, 짧은 단독 줄만 셈)
//------------------------------------------------------------------
#[derive(Debug, Clone, Default)]
pub struct ArticleDoc {
    pub heads: HashMap<usize, ArticleHead>,
    pub parts: Vec<Part>,
}

impl ArticleDoc {
    //------------------------------------------------------------------
    // 편 · 장 · 절 · 관 의 수준 — 문서 제목 1 다음부터 나온 종류만 차례로(없는 단위는 건너뜀)
    // -in : part = Part::Jeol
    // -out: 수준(장 · 절만 쓰는 문서면 장 2 · 절 3)
    //------------------------------------------------------------------
    pub fn part_level(&self, part: Part) -> i64 {
        let mut level: i64 = 2;
        for kind in self.parts.iter() {
            if *kind == part {
                return level;
            }
            level += 1;
        }
        level
    }

    // 조 수준 — 문서에 나온 가장 깊은 편 · 장 · 절 · 관 보다 한 단 아래(하나도 없으면 2)
    pub fn article_level(&self) -> i64 {
        2 + self.parts.len() as i64
    }

    // 부칙 · 별표 · 별지 표지 수준 — 장과 같은 단(장이 없으면 2)
    pub fn appendix_level(&self) -> i64 {
        if self.parts.contains(&Part::Jang) {
            return self.part_level(Part::Jang);
        }
        2
    }
}

//------------------------------------------------------------------
// 편 · 장 · 절 · 관 단독 줄인지 — 짧고 문장 끝이 아닌 줄
// -in : text = '제2장 구성원'
// -out: Some(Part::Jang)
//------------------------------------------------------------------
pub fn part_kind(text: &str) -> Option<Part> {
    let caps = PART.captures(text)?;
    let is_short = ink_len(text) <= LABEL_MAX_CHARS;
    let is_sentence = SENTENCE_END.is_match(text);
    if !is_short || is_sentence {
        return None;
    }
    let kind = match caps.get(1).map(|m| m.as_str()) {
        Some("편") => Part::Pyeon,
        Some("장") => Part::Jang,
        Some("절") => Part::Jeol,
        _ => Part::Gwan,
    };
    Some(kind)
}

//------------------------------------------------------------------
// 부칙 · 별표 · 별지 표지 줄인지 — 짧고 문장 끝이 아닌 줄
// -in : text = '[별표2] (제9조관련)'
// -out: true
//------------------------------------------------------------------
pub fn is_appendix_label(text: &str) -> bool {
    let is_label = APPENDIX_LABEL.is_match(text);
    let is_short = ink_len(text) <= LABEL_MAX_CHARS;
    let is_sentence = SENTENCE_END.is_match(text);
    is_label && is_short && !is_sentence
}

//------------------------------------------------------------------
// 제목다운 짧은 줄인지 — 별표 · 별지 표지 아래 표 · 서식 제목 후보
// -in : text = '피복대여기준'
// -out: true (짧고 · 문장 끝 아님 · 조문 · 표지 · 번호 목록 아님)
//------------------------------------------------------------------
pub fn is_title_like(text: &str) -> bool {
    let ink = ink_len(text);
    let is_short = ink >= 2 && ink <= LABEL_MAX_CHARS;
    let is_sentence = SENTENCE_END.is_match(text);
    let is_structure = PART.is_match(text) || ARTICLE_HEAD.is_match(text) || APPENDIX_LABEL.is_match(text);
    let is_item = super::pdfheading::ladder_rank(text).is_some();
    is_short && !is_sentence && !is_structure && !is_item
}

//------------------------------------------------------------------
// 조문 문서 판정 + 줄 머리 조문 제목 찾기 (진입점)
// -in : lines = 문서 모든 줄(쪽 · 줄 순서, pdfheading::LineIn)
// -out: 조문 문서면 Some(ArticleDoc), 아니면 None
//------------------------------------------------------------------
pub fn detect(lines: &[LineIn]) -> Option<ArticleDoc> {
    let mut doc = ArticleDoc::default();
    let mut numbers: Vec<(i64, i64)> = vec![]; // 찾은 조 번호(조, 의) — 차례로 이어지는지 보려고

    // 1) 줄마다 조문 제목 · 구조 단위 찾기
    for (pos, line) in lines.iter().enumerate() {
        if line.skip {
            continue;
        }
        let text = line.text.as_str();
        if let Some(kind) = part_kind(text) {
            if !doc.parts.contains(&kind) {
                doc.parts.push(kind);
            }
            continue;
        }
        if let Some((head, number)) = article_on_line(lines, pos) {
            numbers.push(number);
            doc.heads.insert(pos, head);
        }
    }
    doc.parts.sort(); // 편 › 장 › 절 › 관 순서

    // 2) 조 번호가 차례로 이어진 걸음 수 — 앞 조와 같은 번호의 `의N` 이거나 다음 번호면 한 걸음
    let mut steps: usize = 0;
    for pair in numbers.windows(2) {
        let (prev, cur) = (pair[0], pair[1]);
        let is_next = cur.0 == prev.0 + 1;                    // 제3조 → 제4조
        let is_sub = cur.0 == prev.0 && cur.1 > prev.1;      // 제3조 → 제3조의2
        if is_next || is_sub {
            steps += 1;
        }
    }
    if std::env::var_os("SDP_DEBUG_HEADING").is_some() {
        eprintln!("ARTICLE heads={} steps={} parts={:?}", doc.heads.len(), steps, doc.parts);
    }
    if steps < ARTICLE_RUN_MIN {
        return None;
    }
    Some(doc)
}

//------------------------------------------------------------------
// 줄 하나가 조문 머리로 시작하는지 → (조문 제목, (조 번호, 의 번호))
//=> 괄호 제목 뒤는 줄 끝 · 공백 · ①~⑳ · `<`(개정 표시)여야 한다.
//   `제5조(정의)에 따라 …` 처럼 꺾인 문장 줄 머리의 조문 인용은 제목이 아니다(뒤에 조사가 붙음).
// -in : lines = 문서 줄 / pos = 볼 줄 위치
// -out: Some((ArticleHead, (3, 0)))
//------------------------------------------------------------------
fn article_on_line(lines: &[LineIn], pos: usize) -> Option<(ArticleHead, (i64, i64))> {
    let text = lines[pos].text.as_str();

    //==============================================================
    // 1) 한 줄 안에 괄호가 닫힌 조 제목
    //==============================================================
    if let Some(caps) = ARTICLE_HEAD.captures(text) {
        let whole = caps.get(0)?;
        let title = caps.get(3).map(|m| m.as_str()).unwrap_or("");
        if pyutil::strip(title).is_empty() || title.chars().count() > TITLE_MAX_CHARS {
            return None;
        }
        let rest = &text[whole.end()..];
        if !tail_ok(rest) {
            return None;
        }
        let number = article_number(caps.get(1), caps.get(2));
        let head = ArticleHead { head: whole.as_str().to_string(), rest: pyutil::strip(rest).to_string(), next: None };
        return Some((head, number));
    }

    //==============================================================
    // 2) 조 제목이 줄 끝에서 꺾인 줄 — 다음 줄(같은 쪽) 앞부분에서 괄호가 닫혀야
    //==============================================================
    let caps = ARTICLE_OPEN.captures(text)?;
    let next_pos = pos + 1;
    let next_line = lines.get(next_pos)?;
    if next_line.skip || next_line.page != lines[pos].page {
        return None;
    }
    let next_text = next_line.text.as_str();
    let close_at = next_text.char_indices().take(WRAP_CLOSE_MAX).find(|(_, c)| *c == ')' || *c == '）')?.0;
    let close_end = close_at + next_text[close_at..].chars().next()?.len_utf8(); // 닫는 괄호 다음 바이트
    let title_len = caps.get(3).map(|m| m.as_str().chars().count()).unwrap_or(0) + next_text[..close_at].chars().count();
    let rest = &next_text[close_end..];
    if title_len == 0 || title_len > TITLE_MAX_CHARS || !tail_ok(rest) {
        return None;
    }
    let number = article_number(caps.get(1), caps.get(2));
    let head_text = format!("{} {}", pyutil::strip(text), &next_text[..close_end]);
    let head = ArticleHead {
        head: head_text,
        rest: String::new(),
        next: Some((next_pos, pyutil::strip(rest).to_string())),
    };
    Some((head, number))
}

// 괄호 제목 뒤가 제목 끝다운지 — 줄 끝 · 공백 · ①~⑳ · `<` `[` (개정 표시 `<개정 2023.8.28.>`)
fn tail_ok(rest: &str) -> bool {
    match rest.chars().next() {
        None => true,
        Some(c) => pyutil::is_space(c) || ('①'..='⑳').contains(&c) || c == '<' || c == '[' || c == '〈',
    }
}

// 조 번호 (조, 의) — `제3조의2` → (3, 2), `제3조` → (3, 0)
fn article_number(main: Option<regex::Match>, sub: Option<regex::Match>) -> (i64, i64) {
    let main_no = main.and_then(|m| m.as_str().parse::<i64>().ok()).unwrap_or(0);
    let sub_no = sub.and_then(|m| m.as_str().parse::<i64>().ok()).unwrap_or(0);
    (main_no, sub_no)
}

// 공백 아닌 글자 수
fn ink_len(text: &str) -> usize {
    text.chars().filter(|c| !pyutil::is_space(*c)).count()
}

//------------------------------------------------------------------
// 단위 시험
//------------------------------------------------------------------
#[cfg(test)]
mod tests {
    use super::*;

    // 시험용 줄 만들기(모양 없음)
    fn mk(texts: &[&str]) -> Vec<LineIn> {
        texts.iter().enumerate().map(|(i, t)| LineIn { page: 1, idx: i, text: t.to_string(), style: None, skip: false }).collect()
    }

    #[test]
    fn article_doc_needs_a_run_of_numbers() {
        // 조 번호가 차례로 이어진 규정 — 조문 문서
        let lines = mk(&["제1장 총칙", "제1조(목적) 이 규정은 …", "제2조(정의) ① 이 규정에서", "1. 회사란 …",
                         "제3조(적용) 이 규정은", "제3조의2(특례) ① 다만", "제4조(책무) 임직원은", "제2장 보수"]);
        let doc = detect(&lines).expect("조문 문서");
        assert_eq!(doc.heads.len(), 5);
        assert_eq!(doc.heads[&1].head, "제1조(목적)");
        assert_eq!(doc.heads[&1].rest, "이 규정은 …");
        assert_eq!(doc.heads[&2].rest, "① 이 규정에서");
        assert_eq!(doc.parts, vec![Part::Jang]);
        assert_eq!(doc.article_level(), 3);
        // 띄엄띄엄 인용한 보고서 — 조문 문서 아님
        let report = mk(&["제3조(정의) 이 법에서", "제17조(지원) 국가는", "제40조(벌칙) 다음"]);
        assert!(detect(&report).is_none());
    }

    #[test]
    fn citation_is_not_article_head() {
        // 꺾인 문장 줄 머리의 조문 인용(뒤에 조사) — 제목 아님
        let lines = mk(&["제5조(정의)에 따른 직원은"]);
        assert!(article_on_line(&lines, 0).is_none());
    }

    #[test]
    fn wrapped_article_title() {
        let lines = mk(&["제12조(임직원의 행동강령 위반 행위에 대한 신고 및", "처리) ① 누구든지", "본문"]);
        let (head, number) = article_on_line(&lines, 0).expect("꺾인 조 제목");
        assert_eq!(number, (12, 0));
        assert_eq!(head.head, "제12조(임직원의 행동강령 위반 행위에 대한 신고 및 처리)");
        assert_eq!(head.next, Some((1, "① 누구든지".to_string())));
    }

    #[test]
    fn labels_and_parts() {
        assert!(is_appendix_label("[별표2] (제9조관련)"));
        assert!(is_appendix_label("[별지 제1호 서식]"));
        assert!(is_appendix_label("부칙"));
        assert!(is_appendix_label("부 칙 <제12호, 2023.8.28.>"));
        assert!(!is_appendix_label("별표 1과 같다."));
        assert_eq!(part_kind("제2절 보수"), Some(Part::Jeol));
        assert_eq!(part_kind("제2장의 규정에 따라 처리한다."), None);
        assert!(is_title_like("피복대여기준"));
        assert!(!is_title_like("1. 사장"));
        assert!(!is_title_like("다음과 같이 지급한다."));
    }
}
