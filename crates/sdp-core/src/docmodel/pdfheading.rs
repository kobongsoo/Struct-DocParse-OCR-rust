//------------------------------------------------------------------
// PDF 제목 · 캡션 판정 v2 (PDF구조개선 설계서 3장 — 2026-12-02)
//=> 글자 크기 하나(옛 infer_headings)가 아니라 글자 모양(높이 · 굵기 · 글꼴) + 번호 패턴 + 단독 줄을
//   함께 보는 점수제. 문서마다 "제목 스타일"을 배운다.
//    1) 줄 묶기   — 본문이 아닌 같은 스타일 줄이 위아래로 붙어 있으면 한 덩어리(여러 줄 제목 · 캡션)
//    2) 스타일 배우기 — (높이 0.5pt 단위, 굵기, 글꼴) 별 글자 수 → 본문 스타일 · 제목 스타일 후보
//    3) 캡션     — `[ … ]` · `표 1-2` · `그림 3` · `(단위 : …)` · `* 출처` 꼴은 caption 블록
//    4) 점수     — 번호 · 스타일 · 크기 · 단독 줄 · 이웃 대비 · 드문 스타일 · 길이 − 문장 끝 − 여러 줄
//    5) 수준     — 번호 사다리(Ⅰ. › 1. › 1.1 › 가. › 1) › 가) › (1) › (가) › ① › ◎)를 문서에 나온 단만 1부터
//    6) 책갈피   — 3개 이상이면 책갈피 제목이 먼저(그 깊이가 수준)
//   pdfium 은 부르지 않는다 — 줄 글과 줄 모양(LineStyle)만 받아 계산한다(단위 시험 가능).
//
// 호출 예시
//   let plan = pdfheading::plan(&lines, &outline);
//   plan.roles.get(&(쪽, 줄)) → Some(Role::Heading(수준) | Role::Caption), 글은 plan.texts, 합쳐진 줄은 plan.absorbed
//------------------------------------------------------------------

use std::collections::{HashMap, HashSet};

use once_cell::sync::Lazy;
use regex::Regex;

use crate::pyutil;

//------------------------------------------------------------------
// 설정값 (설계서 3-2 · 3-3 표)
//------------------------------------------------------------------
const HEAD_MAX_CHARS: usize = 60;        // 이보다 긴 덩어리는 제목이 아님
const SHORT_CHARS: usize = 40;           // 이 이하면 짧은 줄 가점
const HEAD_MAX_DISTINCT: usize = 100;    // [bong][2026-12-02] 본문보다 크거나 굵은 덩어리는 이 길이까지 제목 가능(두세 줄로 꺾인 긴 제목, dev 058 · 085)
const SHORT_LABEL_WORDS: usize = 3;      // [bong][2026-12-02] 낱말이 이 이하인 줄은 끝 마침표로 감점하지 않는다(`CHAPTER 7.`, dev 153)
const SCORE_MIN: i32 = 3;                // 점수가 이 이상이면 제목
const STYLE_BIG: f64 = 1.05;             // 본문 높이의 이 배 이상이면 "큼"
const STYLE_HUGE: f64 = 1.25;            // 본문 높이의 이 배 이상이면 표지 · 장 제목 크기
const STYLE_HEADLIKE: f64 = 0.7;         // 스타일 줄 중 '짧고 문장 끝 아님' 비율이 이 이상이면 제목 스타일 후보
const STYLE_MAX_SHARE: f64 = 0.15;       // 문서 줄의 이 비율을 넘는 스타일은 본문 변형 — 후보 아님
const STYLE_RARE_SHARE: f64 = 0.03;      // 글자 수 비율이 이 이하면 드문 스타일
const GAP_ALONE: f64 = 0.8;              // 위 간격이 본문 높이의 이 배 이상이면 단독 줄
const MERGE_GAP: f64 = 0.9;              // 줄 사이 빈틈이 그 줄 높이의 이 배 이하면 같은 덩어리로 이음
                                         // => [bong][2026-12-02] 0.6 → 0.9: 행간 넓은 굵은 제목의 둘째 줄이 떨어지던 것(dev 058)
const MAX_MERGE_LINES: usize = 4;        // 덩어리 하나에 이을 최대 줄 수(제목 · 캡션은 길지 않다)
const MIN_OUTLINE: usize = 3;            // 책갈피가 이 이상이면 책갈피 제목을 먼저 쓴다
const MAX_DIGIT_SHARE: f64 = 0.5;        // 숫자가 이 비율 이상인 줄은 제목 아님(표 안 숫자 등)
const SYMBOL_RANK: i64 = 10;             // 사다리에서 기호 소제목(◎ □ ■ ◆ ▶ ∎) 순위
const ROW_NEAR_GAP: f64 = 1.5;           // 같은 높이의 짧은 줄이 이 배(줄 높이 대비) 안으로 가까우면 한 줄에 여럿
const SAME_ROW_OVERLAP: f64 = 0.5;       // 다른 줄과 세로로 이 비율 이상 겹치면 '한 줄에 여럿'(상자 줄 · 표 행 · 범례) — 제목 아님
const UNNUMBERED_MIN: f64 = 0.98;        // 번호 없는 제목은 번호 제목 중 가장 작은 높이의 이 배 이상이어야(아니면 그림 · 표 제목 → caption)
const NUMBERED_SYSTEM: usize = 5;        // 번호 제목이 이만큼 있으면 '번호 체계 문서' — 번호 없는 줄은 번호 제목보다 커야 제목
const HEIGHT_BIN: f64 = 1.04;            // 높이가 이 배 안이면 같은 크기로 묶는다(글자마다 0.1~0.3pt 흔들림)
const MIN_BODY_RATIO: f64 = 0.95;        // 본문보다 이 배 이상 작으면(각주 · 출처) 제목 아님
const MIN_BODY_RATIO_BOLD: f64 = 0.9;    // [bong][2026-12-02] 굵은 줄은 0.9 — 영문 대문자만 쓴 줄은 대문자 높이로 재여 솟은 소문자가 섞인
                                         //    본문 줄보다 5% 안팎 작게 나와 굵은 대문자 제목(`IMPLEMENTATION`)이 빠졌다(dev 092 · 154).
                                         //    보통 굵기는 0.95 그대로 — 0.9 로 낮추면 국내 보고서 각주(`15) 특허출원 후 …`, 본문의 0.93배)가 제목이 됐다
const MAX_FIRST_WORD: usize = 8;         // 번호 없는 후보가 같은 첫 낱말로 이만큼 시작하면 칸 이름(정의표) — 제목 · 캡션 아님
const MAX_PLAIN_LEVEL: i64 = 6;          // 번호 없는 제목을 높이로 나눌 때 최대 단(MD 6단)
const MERGE_HEIGHT: f64 = 0.15;          // [bong][2026-12-02] 여러 줄 덩어리로 이을 때 허용하는 높이 차(줄마다 잴 글자가 달라 흔들림)
const SPARSE_RATIO: f64 = 1.5;           // [bong][2026-12-02] 줄 폭 ÷ 글자 수가 줄 높이의 이 배를 넘으면 좌우로 흩어진 줄(머리말 · 꼬리말)
const SAME_HEIGHT: f64 = 0.05;           // 두 줄 높이 차가 큰 쪽의 이 비율 이하면 같은 크기(이웃 줄 비교용)
const WRAP_GAP: f64 = 1.0;               // 꺾인 줄 알아보기 — 줄 사이 빈틈이 줄 높이의 이 배 이하(행간 넓은 문서 대비)
const MIN_WORD_SHARE: f64 = 0.4;         // 글자 · 숫자 비율이 이보다 낮으면(`(개) (%) (%)` 단위 행) 제목 아님

//------------------------------------------------------------------
// 줄 하나의 글자 모양 (pdf.rs 줄 번호와 같은 순서) — pdfium.rs 가 채운다
// -필드: height = 잉크 글자(한글 · 대문자 · 숫자) 상자 높이 중앙값(pt) — 크기 대용
// -필드: bold   = 굵기 600↑ · 이름 Bold 류 · ForceBold 표시. 모르면 None
// -필드: font   = 글꼴 이름(부분집합 접두어 뗀 것) 해시 — 스타일 열쇠
// -필드: x0, x1, top, bottom = 줄 범위(pt, y 는 위로 증가)
//------------------------------------------------------------------
#[derive(Debug, Clone, PartialEq)]
pub struct LineStyle {
    pub height: f32,
    pub bold: Option<bool>,
    pub font: u32,
    pub x0: f32,
    pub x1: f32,
    pub top: f32,
    pub bottom: f32,
    pub tag_level: Option<u8>, // [bong][2026-12-02] 태그 PDF 제목 표시 단계(/H1~/H6, 없으면 None) — 수준 매기기에만 쓴다
}

//------------------------------------------------------------------
// 판정에 넣을 줄 하나
// -필드: page, idx = 쪽(1부터) · 쪽 안 줄 번호(pdf.rs 줄 번호)
// -필드: text  = 줄 글(표 글자를 뺀 본문, 앞뒤 공백 뗀 것)
// -필드: style = 줄 모양(모르면 None — 번호 패턴만으로 판정)
// -필드: skip  = 머리말 · 꼬리말 · 쪽번호 · OCR 줄 · 목차 줄 — 판정하지 않고 이웃으로도 안 본다
//------------------------------------------------------------------
#[derive(Debug, Clone)]
pub struct LineIn {
    pub page: i64,
    pub idx: usize,
    pub text: String,
    pub style: Option<LineStyle>,
    pub skip: bool,
}

// 책갈피 하나 — 제목 글 · 깊이(0부터) · 쪽(1부터, 모르면 0)
#[derive(Debug, Clone)]
pub struct OutlineItem {
    pub title: String,
    pub depth: i64,
    pub page: i64,
}

// 판정 결과 종류
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Role {
    Heading(i64),
    Caption,
}

//------------------------------------------------------------------
// 판정 결과
// -필드: roles    = (쪽, 줄) → 역할. 덩어리는 첫 줄 자리에만 둔다
// -필드: texts    = (쪽, 줄) → 블록 글(여러 줄을 이은 글)
// -필드: absorbed = 앞 줄 덩어리에 합쳐져 블록을 따로 내지 않는 줄
//------------------------------------------------------------------
// [bong][2026-12-05] -필드: after    = 제목 블록 바로 뒤에 낼 문단 글(조문 줄 `제3조(종류) ① …` 의 본문 쪽)
// [bong][2026-12-05] -필드: replaced = 역할 없는 줄의 글을 바꿔 낸다(꺾인 조 제목의 나머지 — 빈 글이면 내지 않음)
#[derive(Debug, Default)]
pub struct Plan {
    pub roles: HashMap<(i64, usize), Role>,
    pub texts: HashMap<(i64, usize), String>,
    pub absorbed: HashSet<(i64, usize)>,
    pub after: HashMap<(i64, usize), String>,
    pub replaced: HashMap<(i64, usize), String>,
}

//------------------------------------------------------------------
// 번호 사다리 (설계서 3-4) — 순위가 작을수록 위 수준
//------------------------------------------------------------------
static LADDER: Lazy<Vec<(i64, Regex)>> = Lazy::new(|| {
    vec![
        // [bong][2026-12-02] `CHAPTER 7.` 처럼 대문자 장 표기도(대소문자 무시)
        (1, Regex::new(r"^(?:[IVX]+\.|[ⅠⅡⅢⅣⅤⅥⅦⅧⅨⅩ]\.?|제\s*\d+\s*[장편부]|(?i:chapter)\s+\d+)\s*\S?").unwrap()),
        (2, Regex::new(r"^(?:\d{1,2}\.|0\d)\s+\S").unwrap()),               // 1. 개요 · 06 추정 (0 채운 장 번호)
        // [bong][2026-12-02] 점 없는 장 번호 + 대문자 낱말(영문 논문 `5 Conclusion`) — 3자리(쪽 번호 머리말 `314 Yarrow`)는 아님
        (2, Regex::new(r"^[1-9]\d?\s+[A-Z][A-Za-z]").unwrap()),
        // [bong][2026-12-02] 여러 단 번호 `4.3.2` · `3.2.6.` 까지(전에는 두 단만)
        (3, Regex::new(r"^\d{1,2}(?:[.-]\d{1,2}){1,3}\.?\s+\S").unwrap()),          // 1.1 배경 · 2-1 시장 · 4.3.2 정렬
        (4, Regex::new(r"^[가-하]\.\s*\S").unwrap()),                      // 가. 시장 분석
        (5, Regex::new(r"^\d{1,2}\)\s*\S").unwrap()),                       // 1) 정의
        (6, Regex::new(r"^[가-하]\)\s*\S").unwrap()),                       // 가) …
        (7, Regex::new(r"^\(\d{1,2}\)\s*\S").unwrap()),                     // (1) 정의
        (8, Regex::new(r"^\([가-하]\)\s*\S").unwrap()),                     // (가) …
        (9, Regex::new(r"^[①-⑳]\s*\S").unwrap()),                         // ① 요소기술 도출
        (10, Regex::new(r"^[◎□■◆▶∎]\s*\S").unwrap()),                    // ◎ 시장전망 — 정부 보고서 소제목 기호
    ]
});

// 글머리 기호(제외) — `• · ▪ Ÿ - ∙ ○ ●` 와 사설 영역 글자. `◎ □ ■ ◆ ▶ ∎` 는 제외하지 않는다
static BULLET: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(?:[•·▪Ÿ\-∙○●‣◦–—➜➢→※]|[\u{e000}-\u{f8ff}]|[\u{f0000}-\u{10fffd}])").unwrap());

// 문장 끝 — 일러두기 `… 한다.` · 글머리 `… 함.` 꼴, 끝 `.` `,` `:`
static SENTENCE_END: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?:다|함|음|됨|임|요|니다)\.?\s*$|[.,:;]\s*$").unwrap());
// [bong][2026-12-02] 한국어 서술 끝(`다.` · `합니다.` · `함` · `임`) — 제목은 이렇게 끝나지 않는다(점수가 높아도 제외)
static VERB_END: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?:다|함|음|됨|임|니다)\.?\s*$").unwrap());
// [bong][2026-12-02] 끝에 쪽 번호가 붙은 줄(`01. 조사 배경 및 목적 3`) — 한 쪽에 여럿이면 점선 없는 목차
// [bong][2026-12-02] 로마 숫자 쪽 번호(`Acknowledgments vii`)도 — 목차 앞부분(dev 171)
static PAGE_REF_END: Lazy<Regex> = Lazy::new(|| Regex::new(r"\S\s+(?:\d{1,4}|[ivxlc]{1,6})\s*$").unwrap());
const TOC_PAGE_MIN: usize = 3; // 한 쪽에 쪽 번호로 끝나는 줄이 이만큼 있으면 목차 쪽

// 캡션 꼴 (설계서 3-3) — 그림 · 표 제목, 단위 · 출처 줄
static CAPTION: Lazy<Regex> = Lazy::new(|| {
    Regex::new(concat!(
        // [ 세계 AI 시장규모 및 전망 ] — 괄호 안에 띄어쓰기나 한글이 있어야(SCPI `[:STATe]` 같은 문법 표기 제외)
        r"^\[\s*[^\]]*(?:\s\S|[가-힣])[^\]]*\][^\p{L}\p{N}]*$",
        r"|^<\s*[^>]*(?:\s\S|[가-힣])[^>]*>[^\p{L}\p{N}]*$",   // < … > (`<deviceName>` 제외)
        r"|^<?\s*(?:표|그림|Table|Figure|Fig\.)\s*\d+(?:[-.]\d+)*\s*>?",  // 표 3-4-1 … · 그림 2 · <표 1>
        r"|^\(\s*(?:단위|Base|base)\s*[:：]",               // (단위 : 억 원) · (Base : 전체, …)
        r"|^[*※]\s*(?:출처|자료|주)\s*[:：]",               // * 출처: … · ※ 자료:
        r"|^(?:출처|자료)\s*[:：]",                         // 출처: …
    )).unwrap()
});

// 목차 줄(점선 리더 + 쪽 번호, 긴 공백 + 쪽 번호) — postprocess::TOC_LINE 꼴 + [bong][2026-12-02] 띄운 점선(`. . . .`)
// => 영문 매뉴얼(Keysight) 목차는 점 사이를 띄워 그려 `\.{3,}` 에 안 걸렸다(목차 글꼴이 본문으로 뽑힘)
static TOC_LINE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?:\.{3,}|(?:\.\s){3,}\.?|·{3,}|(?:·\s){3,}|…{2,}|-{4,}|_{4,}|\s{6,})\s*\d{1,4}\s*$").unwrap());

//------------------------------------------------------------------
// 번호 사다리 순위 (없으면 None)
// -in : text = '(2) 생태계 기술동향'
// -out: Some(7)
//------------------------------------------------------------------
//------------------------------------------------------------------
// [bong][2026-12-02] 수준 매기기용 사다리 열쇠 — 순위 × 10 + 여러 단 번호의 덧단 수
//=> `3.3` 과 `3.2.3` 이 같은 순위(3)라 한 쪽에 같이 나오면 같은 수준이 되던 것(영문 정답지 att_p5 · gpt3_p13).
//   여러 단 번호(순위 3)는 단이 하나 늘 때마다 열쇠를 1 키운다: `1.1`=30, `1.1.1`=31, `1.1.1.1`=32.
//   다른 순위(가. = 40 …)와 섞이지 않게 10 을 곱한다(덧단은 최대 2).
// -in : text = 제목 글 / rank = ladder_rank 결과
// -out: 열쇠(작을수록 위)
//------------------------------------------------------------------
fn ladder_key(text: &str, rank: i64) -> i64 {
    let mut key = rank * 10;
    if rank == 3 {
        let number = MULTI_NUMBER.find(text).map(|m| m.as_str()).unwrap_or(""); // 앞 번호 덩어리(`3.2.3`)
        let separators = number.trim_end_matches('.').matches(|c: char| c == '.' || c == '-').count(); // 단 구분자 수
        let extra = separators.saturating_sub(1).min(2) as i64; // 두 단(`1.1`)이 기본 — 그보다 늘어난 단 수
        key += extra;
    }
    key
}
// 여러 단 번호 덩어리 — `3.2.3` · `2-1` · `4.3.2.`
static MULTI_NUMBER: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\d{1,2}(?:[.-]\d{1,2}){1,3}\.?").unwrap());

pub fn ladder_rank(text: &str) -> Option<i64> {
    for (rank, pattern) in LADDER.iter() {
        if pattern.is_match(text) {
            return Some(*rank);
        }
    }
    None
}

// 캡션 꼴인지 — [bong][2026-12-02] 목차 줄(`표 5-2-1 … ······· 88`)은 캡션이 아니다(postprocess 가 toc 로)
pub fn is_caption(text: &str) -> bool {
    CAPTION.is_match(text) && !TOC_LINE.is_match(text)
}

// [bong][2026-12-02] 숫자 덩어리가 MAX_NUMBER_TOKENS 이상인 줄 — 표 행(`(개) (개) 전체 3,166 2,900 -266`)
static NUMBER_TOKEN: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?:^|\s)[-+]?\d[\d,.]*%?(?:\s|$)").unwrap());
const MAX_NUMBER_TOKENS: usize = 3;
fn many_numbers(text: &str) -> bool {
    // 겹치는 공백 때문에 find_iter 가 이웃 숫자를 놓치지 않게 낱말마다 센다
    let mut count: usize = 0;
    for word in text.split_whitespace() {
        let w = word.trim_matches(|c: char| c == '(' || c == ')');
        if NUMBER_TOKEN.is_match(w) {
            count += 1;
        }
    }
    count >= MAX_NUMBER_TOKENS
}

// [bong][2026-12-02] 줄 안 문장 경계 — 소문자 · 한글 뒤 마침표 + 공백 + 대문자 · 한글 (약어 `COMPANY. LP` 같은 대문자 뒤는 아님)
// => 마침표 앞이 영문 3글자↑ 또는 한글 2글자↑ 일 때만 — `vs. Digital` · `et al. The` 같은 짧은 약어는 아님
static SENTENCE_INSIDE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?:[a-z]{3}|[가-힣]{2})\.\s+[A-Z가-힣][a-z가-힣]").unwrap());

// [bong][2026-12-02] 낱말다운 글이 있는지 — 3글자↑ 로마자 낱말, 또는 한글 · 한자 하나 이상
fn has_word(text: &str) -> bool {
    let has_cjk = text.chars().any(|c| ('\u{ac00}'..='\u{d7a3}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c));
    if has_cjk {
        return true;
    }
    text.split(|c: char| !c.is_alphabetic()).any(|w| w.chars().count() >= 3)
}

// 기호 줄인지 — 글자 · 숫자가 잉크의 MIN_WORD_SHARE 미만(`(개) (%) (%)` 표 단위 행)
fn mostly_symbols(text: &str) -> bool {
    let total = ink_len(text);
    if total == 0 {
        return true;
    }
    let words = text.chars().filter(|c| c.is_alphanumeric()).count();
    (words as f64) < total as f64 * MIN_WORD_SHARE
}

//------------------------------------------------------------------
// 꺾여 내려온 문단 줄인지 — 같은 쪽 바로 앞 줄이 같은 모양이고, 길고(SHORT_CHARS 초과), 빈틈 없이 붙어 있음
//=> 제목은 앞에 빈틈이 있거나 앞 줄과 모양이 다르다
//------------------------------------------------------------------
fn is_continuation(lines: &[LineIn], unit: &Unit, styles: &DocStyles) -> bool {
    let first_pos = unit.lines[0];
    let me = &lines[first_pos];
    let my_style = match &me.style {
        Some(s) => s,
        None => return false,
    };
    // 바로 앞의 글 있는 줄(같은 쪽)
    let mut pos = first_pos;
    while pos > 0 {
        pos -= 1;
        let prev = &lines[pos];
        if prev.page != me.page {
            return false;
        }
        if prev.text.is_empty() {
            continue;
        }
        if prev.skip {
            return false;
        }
        let prev_style = match &prev.style {
            Some(s) => s,
            None => return false,
        };
        let same_style = styles.same(prev_style, my_style);
        let gap = (prev_style.bottom - my_style.top) as f64;
        let is_close = gap <= my_style.height as f64 * WRAP_GAP;
        let prev_long = ink_len(&prev.text) > SHORT_CHARS;
        let prev_open = !SENTENCE_END.is_match(&prev.text); // 앞 줄이 문장으로 끝나지 않음
        return same_style && is_close && prev_long && prev_open;
    }
    false
}

//------------------------------------------------------------------
// 아래로 꺾여 이어지는 줄이 있는지 — 같은 쪽 바로 다음 글 줄이 같은 모양 · 빈틈 없이 붙음 · 새 항목 아님
//------------------------------------------------------------------
fn has_wrap_below(lines: &[LineIn], unit: &Unit, styles: &DocStyles) -> bool {
    let last_pos = *unit.lines.last().unwrap();
    let me = &lines[last_pos];
    let my_style = match &me.style {
        Some(s) => s,
        None => return false,
    };
    for next in lines.iter().skip(last_pos + 1) {
        if next.page != me.page || next.skip {
            return false;
        }
        if next.text.is_empty() {
            continue;
        }
        let next_style = match &next.style {
            Some(s) => s,
            None => return false,
        };
        let same_style = styles.same(next_style, my_style);
        let gap = (my_style.bottom - next_style.top) as f64;
        let is_close = gap <= my_style.height as f64 * WRAP_GAP;
        let starts_new = ladder_rank(&next.text).is_some() || BULLET.is_match(&next.text) || is_caption(&next.text);
        // 꺾인 줄은 첫 줄 글 시작과 같거나 더 들어가서 시작한다(내어쓰기)
        let indented = next_style.x0 >= my_style.x0 - 2.0;
        return same_style && is_close && !starts_new && indented;
    }
    false
}

//==============================================================
// [bong][2026-12-02] 저자 · 소속 줄 알아보기
//=> 논문 첫 쪽의 굵은 저자 이름(`Illia Polosukhin∗‡`) · 소속(`Google AI Language`)이 단독 굵은 줄이라 제목으로 잡히던 것
//   (영문 정답지 att_p1 · bert_p1). 저자 묶음은 바로 아래 1~2줄 안에 이메일이 오고, 그 이메일(이름 · 도메인)에
//   저자 이름이나 소속 낱말이 들어 있다 — `illia.polosukhin@gmail.com`, `{jacobdevlin,…}@google.com`.
//   `Contact Us` 밑의 `info@agency.gov` 같은 진짜 제목은 이메일에 제목 낱말이 없어 해당하지 않는다.
//==============================================================
static EMAIL: Lazy<Regex> = Lazy::new(|| Regex::new(r"[A-Za-z0-9._%+\-{},]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}").unwrap());
const AUTHOR_LOOKAHEAD: usize = 2;        // 아래로 볼 글 줄 수
const AUTHOR_GAP: f64 = 2.0;              // 아래 줄과의 빈틈이 줄 높이의 이 배 이하일 때만(같은 묶음)
const AUTHOR_WORD_MIN: usize = 4;         // 이메일과 맞춰 볼 낱말 최소 길이(`of` · `AI` 같은 짧은 낱말 제외)

//------------------------------------------------------------------
// 저자 · 소속 줄인지
// -in : lines = 판정 줄 / unit = 후보 덩어리
// -out: true = 바로 아래 묶음 이메일에 이 덩어리의 낱말이 들어 있음
//------------------------------------------------------------------
fn is_author_line(lines: &[LineIn], unit: &Unit) -> bool {
    // 1) 후보 낱말(4글자↑ 로마자, 소문자)
    let mut words: Vec<String> = vec![];
    for word in unit.text.split(|c: char| !c.is_ascii_alphabetic()) {
        if word.len() >= AUTHOR_WORD_MIN {
            words.push(word.to_lowercase());
        }
    }
    if words.is_empty() {
        return false;
    }
    let last_pos = *unit.lines.last().unwrap();
    let me = &lines[last_pos];
    let my_style = match &me.style {
        Some(s) => s,
        None => return false,
    };
    // 2) 아래 글 줄 AUTHOR_LOOKAHEAD 개까지 — 같은 쪽 · 아래쪽 · 가까움
    let mut seen: usize = 0;
    let mut prev_bottom = my_style.bottom;
    for next in lines.iter().skip(last_pos + 1) {
        if next.page != me.page || next.skip {
            return false;
        }
        if next.text.is_empty() {
            continue;
        }
        let next_style = match &next.style {
            Some(s) => s,
            None => return false,
        };
        let gap = (prev_bottom - next_style.top) as f64; // 위 줄 아래 ↔ 이 줄 위 (PDF 좌표, 아래로 갈수록 작다)
        let is_below = next_style.top <= my_style.top;
        let is_close = gap <= my_style.height as f64 * AUTHOR_GAP;
        if !is_below || !is_close {
            return false;
        }
        // 3) 이 줄에 이메일이 있고, 그 이메일에 후보 낱말이 들어 있으면 저자 · 소속
        for found in EMAIL.find_iter(&next.text) {
            let email = found.as_str().to_lowercase();
            for word in &words {
                if email.contains(word.as_str()) {
                    return true;
                }
            }
        }
        seen += 1;
        if seen >= AUTHOR_LOOKAHEAD {
            return false;
        }
        prev_bottom = next_style.bottom;
    }
    false
}
//==============================================================

//==============================================================
// [bong][2026-12-02] 이름 목록 알아보기 — 표지 저자 명단
//=> NIST IR 8473 표지의 `Jim McCarthy` · `Nakia Grayson` … 12줄(14pt, 본문 12pt)이 본문보다 커서 제목으로 잡히던 것.
//   이메일이 없어 저자 줄 규칙(is_author_line)에 걸리지 않는다. 사람 이름 꼴 줄(대문자로 시작하는 낱말 2~4개)이
//   같은 글꼴 · 굵기로 NAME_RUN_MIN 줄 이상 연달아 쌓이면 이름 목록으로 본다.
//   => 높이로 이웃을 고르면 안 된다 — `Karen Quigg` 는 Q 꼬리 때문에 줄 높이가 12.2 로 이웃(9.5)보다 컸다. `Intended Use` 처럼 이름 꼴인 제목도
//   혼자 있으면 해당하지 않는다.
//==============================================================
// 이름 낱말 — `Jim` · `McCarthy` · `O’Neil` · `Ann-Marie` · `J.` (+ 각주 표시 `*` `∗` `†` `‡`), 소문자 낱말 이음(`van` · `de`)은 따로
static NAME_TOKEN: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(?:\p{Lu}\p{Ll}*(?:\p{Lu}\p{Ll}+)?(?:[-'’]\p{Lu}?\p{Ll}+)*|\p{Lu}\.)[*∗†‡]*,?$").unwrap());
const NAME_PARTICLES: [&str; 8] = ["de", "van", "von", "der", "da", "di", "la", "le"]; // 이름 안 소문자 낱말
const NAME_RUN_MIN: usize = 3;          // 이름 꼴 줄이 이만큼 연달아 있어야 목록

// 사람 이름 꼴 줄인지 — 낱말 2~4개, 모두 이름 낱말(소문자 이음 낱말은 가운데만), 대문자 시작 낱말 2개 이상
fn is_name_like(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() < 2 || words.len() > 4 {
        return false;
    }
    let mut capitalized: usize = 0;
    for (k, word) in words.iter().enumerate() {
        let is_middle = k > 0 && k + 1 < words.len();
        if is_middle && NAME_PARTICLES.contains(word) {
            continue;
        }
        if !NAME_TOKEN.is_match(word) {
            return false;
        }
        capitalized += 1;
    }
    capitalized >= 2
}

//------------------------------------------------------------------
// 덩어리가 이름 목록 안에 있는지
// -in : lines = 판정 줄 / unit = 후보 덩어리
// -out: true = 덩어리 줄이 모두 이름 꼴이고, 위아래 이웃까지 같은 글꼴 · 굵기 이름 꼴 줄이 NAME_RUN_MIN 줄 이상 이어짐
//------------------------------------------------------------------
fn in_name_list(lines: &[LineIn], unit: &Unit) -> bool {
    // 1) 덩어리 줄이 모두 이름 꼴인지
    for &pos in &unit.lines {
        if !is_name_like(&lines[pos].text) {
            return false;
        }
    }
    let first_pos = unit.lines[0];
    let last_pos = *unit.lines.last().unwrap();
    let (font, bold) = match &lines[first_pos].style {
        Some(s) => (s.font, s.bold),
        None => return false,
    };
    // 같은 글꼴 · 굵기 · 이름 꼴 이웃인지
    let is_name_neighbor = |line: &LineIn| -> bool {
        let same_font = match &line.style {
            Some(s) => s.font == font && s.bold == bold,
            None => false,
        };
        same_font && is_name_like(&line.text)
    };
    // 2) 위로 이어지는 이름 꼴 줄
    let mut run = unit.lines.len();
    let page = lines[first_pos].page;
    let mut k = first_pos;
    while k > 0 {
        k -= 1;
        let line = &lines[k];
        if line.page != page || line.skip {
            break;
        }
        if line.text.is_empty() {
            continue;
        }
        if !is_name_neighbor(line) {
            break;
        }
        run += 1;
    }
    // 3) 아래로 이어지는 이름 꼴 줄
    for line in lines.iter().skip(last_pos + 1) {
        if line.page != page || line.skip {
            break;
        }
        if line.text.is_empty() {
            continue;
        }
        if !is_name_neighbor(line) {
            break;
        }
        run += 1;
    }
    run >= NAME_RUN_MIN
}
//==============================================================

// [bong][2026-12-02] 쪽마다 '쪽 번호로 끝나는 줄' 수 — 점선 없는 목차 쪽 알아보기용
fn page_ref_counts(lines: &[LineIn]) -> HashMap<i64, usize> {
    let mut counts: HashMap<i64, usize> = HashMap::new();
    for line in lines {
        if !line.skip && PAGE_REF_END.is_match(&line.text) {
            *counts.entry(line.page).or_default() += 1;
        }
    }
    counts
}

// 공백 아닌 글자 수
fn ink_len(text: &str) -> usize {
    text.chars().filter(|c| !pyutil::is_space(*c)).count()
}

// 숫자 비율이 높은 줄인지(표 안 수치 · 연도 나열)
fn mostly_digits(text: &str) -> bool {
    let total = ink_len(text);
    if total == 0 {
        return false;
    }
    let digits = text.chars().filter(|c| c.is_ascii_digit()).count();
    digits as f64 >= total as f64 * MAX_DIGIT_SHARE
}

//------------------------------------------------------------------
// 스타일 열쇠 — (높이 묶음 번호, 굵기, 글꼴)
//=> 높이는 문서 안에서 4% 안으로 붙은 것끼리 한 묶음(0.5pt 칸으로 자르면 10.1 · 10.3 이 갈라졌다)
//------------------------------------------------------------------
type StyleKey = (i32, i8, u32);

//------------------------------------------------------------------
// 높이 묶음 경계 만들기 — 높이를 작은 순으로 보며 묶음 첫 높이의 HEIGHT_BIN 배를 넘으면 새 묶음
// -out: 묶음마다 시작 높이(작은 순)
//------------------------------------------------------------------
fn height_bins(lines: &[LineIn]) -> Vec<f64> {
    let mut heights: Vec<f64> = vec![];
    for line in lines {
        if let Some(style) = &line.style {
            heights.push(style.height as f64);
        }
    }
    heights.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut bins: Vec<f64> = vec![];
    for h in heights {
        let starts_new = match bins.last() {
            Some(start) => h > start * HEIGHT_BIN,
            None => true,
        };
        if starts_new {
            bins.push(h);
        }
    }
    bins
}

//------------------------------------------------------------------
// 덩어리(제목 · 캡션 후보 단위) — 줄 하나 또는 이어진 여러 줄
// -필드: lines = LineIn 목록 안 위치들(위 → 아래)
// -필드: text  = 이은 글
//------------------------------------------------------------------
struct Unit {
    lines: Vec<usize>,
    text: String,
}

// 문서 스타일 통계
struct DocStyles {
    bins: Vec<f64>, // 높이 묶음 경계(height_bins)
    body_key: Option<StyleKey>,
    body_height: f64,
    body_bold: bool,
    candidates: HashSet<StyleKey>,
    share: HashMap<StyleKey, f64>, // 스타일별 글자 수 비율
}

impl DocStyles {
    // 두 줄이 같은 모양인지 — 굵기 · 글꼴이 같고 높이 차가 SAME_HEIGHT 이내(묶음 경계에 걸린 흔들림 무시)
    fn same(&self, a: &LineStyle, b: &LineStyle) -> bool {
        let ha = a.height as f64;
        let hb = b.height as f64;
        let close_height = (ha - hb).abs() <= ha.max(hb) * SAME_HEIGHT;
        a.bold == b.bold && a.font == b.font && close_height
    }

    // 본문 모양인지 — 본문 스타일과 굵기 · 글꼴이 같고 높이가 본문 높이 SAME_HEIGHT 이내
    fn is_body(&self, style: &LineStyle) -> bool {
        let body = match self.body_key {
            Some(k) => k,
            None => return false,
        };
        let bold_key: i8 = match style.bold {
            Some(true) => 1,
            Some(false) => 0,
            None => -1,
        };
        let h = style.height as f64;
        let close_height = (h - self.body_height).abs() <= self.body_height.max(h) * SAME_HEIGHT;
        bold_key == body.1 && style.font == body.2 && close_height
    }

    // 줄 모양 → 스타일 열쇠
    fn key(&self, style: &LineStyle) -> StyleKey {
        let h = style.height as f64;
        let mut bin: i32 = 0;
        for (k, start) in self.bins.iter().enumerate() {
            if h >= *start {
                bin = k as i32;
            }
        }
        let bold_key: i8 = match style.bold {
            Some(true) => 1,
            Some(false) => 0,
            None => -1,
        };
        (bin, bold_key, style.font)
    }
}

//------------------------------------------------------------------
// 판정 (진입점)
//
// -in: lines   = 문서 모든 줄(쪽 · 줄 순서)
// -in: outline = 책갈피(없으면 빈 목록)
//
// -out: Plan (역할 · 블록 글 · 합쳐진 줄)
//------------------------------------------------------------------
pub fn plan(lines: &[LineIn], outline: &[OutlineItem]) -> Plan {
    plan_with(lines, outline, true)
}

//------------------------------------------------------------------
// [bong][2026-12-05] 판정 — 조문 문서 갈래를 쓸지 고를 수 있는 판(pdf.article_headings)
// -in : articles = true 면 조문 문서(규정 · 지침)를 알아보고 `제N조(제목)` 을 제목으로 떼어 낸다(pdfarticle)
//------------------------------------------------------------------
pub fn plan_with(lines: &[LineIn], outline: &[OutlineItem], articles: bool) -> Plan {
    let mut result = Plan::default();

    // 0) [bong][2026-12-05] 조문 문서인지 — 조 번호가 차례로 이어지는 줄 머리가 여럿이면
    let article_doc = if articles { super::pdfarticle::detect(lines) } else { None };
    let mut kinds: HashMap<usize, HeadKind> = HashMap::new(); // 덩어리 번호 → 조문 문서 구조 종류(수준 매기기용)

    // 1) 문서 스타일 배우기
    let styles = learn_styles(lines);
    debug_all(lines, &styles);
    let article_style = match &article_doc {
        Some(art) => article_body_style(lines, art, &styles), // 조문 줄의 모양 — 조문 문서의 본문 모양
        None => None,
    };

    // 2) 줄 묶기 — 본문 아닌 같은 스타일 줄이 붙어 있으면 한 덩어리
    let units = build_units(lines, &styles);

    // 2-1) 점선 없는 목차 쪽 — 쪽 번호로 끝나는 줄이 여럿인 쪽
    let ref_counts = page_ref_counts(lines);

    // 3) 첫째 판 — 캡션 꼴 · 책갈피 · 번호 제목 (번호 없는 덩어리는 둘째 판으로 미룬다)
    let use_outline = outline.len() >= MIN_OUTLINE;
    let outline_map = outline_lookup(outline);
    let outline_plain = outline_plain_lookup(outline); // [bong][2026-12-02] 번호 뗀 책갈피 글(쪽별)
    let mut heads: Vec<(usize, Option<i64>, Option<i64>)> = vec![]; // (덩어리 번호, 사다리 순위, 책갈피 깊이)
    let mut unnumbered: Vec<usize> = vec![];                        // 둘째 판에서 볼 번호 없는 덩어리
    let mut label_page: Option<i64> = None; // [bong][2026-12-05] 바로 앞 덩어리가 별표 · 별지 표지였으면 그 쪽 번호
    for (unit_no, unit) in units.iter().enumerate() {
        let first = &lines[unit.lines[0]];
        //==============================================================
        // 3-0) [bong][2026-12-05] 조문 문서 — 조문 줄은 뒤에서 따로, 편 · 장 · 절 · 관 · 부칙 · 별표 표지 줄은 모양과 상관없이 제목
        //   => `[별지 제2호 서식]` 은 캡션 꼴(`[ … ]`)이라 캡션 판정보다 먼저 본다
        if let Some(art) = &article_doc {
            if art.heads.contains_key(&unit.lines[0]) {
                continue; // 줄 머리 `제N조(제목)` — 아래 5) 에서 떼어 낸다
            }
            // 조문 문서의 `1.` `가.` `①` … 은 호 · 목 · 항(목록) — 본문보다 크거나 굵을 때만 제목 후보.
            //   조문 줄과 같은 모양이면 본문(서식이 많아 문서 본문 스타일을 잘못 잡은 문서), 책갈피에 있어도 본문
            let item_rank = ladder_rank(&unit.text);
            if item_rank.is_some() && item_rank != Some(1) {
                let distinct = match (&first.style, &article_style) {
                    (Some(style), Some(body)) => is_distinct(style, &styles) && !styles.same(style, body),
                    (Some(style), None) => is_distinct(style, &styles),
                    _ => false,
                };
                if !distinct {
                    continue;
                }
            }
            let is_single = unit.lines.len() == 1;
            if is_single && !on_toc_page(&ref_counts, first.page) {
                // 순위는 비워 둔다 — 번호 제목으로 세면 '번호 체계 문서'가 되어 서식 제목(번호 없음)이 막힌다
                if let Some(part) = super::pdfarticle::part_kind(&unit.text) {
                    kinds.insert(unit_no, HeadKind::Part(part));
                    heads.push((unit_no, None, None));
                    continue;
                }
                if super::pdfarticle::is_appendix_label(&unit.text) {
                    kinds.insert(unit_no, HeadKind::Appendix);
                    heads.push((unit_no, None, None));
                    label_page = Some(first.page);
                    continue;
                }
                // 별표 · 별지 표지 바로 다음 줄이 가운데 놓인 짧은 줄이면 그 표 · 서식의 제목(`[별표 1]` → `피복대여기준`)
                let after_label = label_page == Some(first.page);
                label_page = None;
                if after_label && super::pdfarticle::is_title_like(&unit.text) && is_centered(lines, unit) {
                    heads.push((unit_no, None, None));
                    continue;
                }
            }
        }
        if !unit.text.trim().is_empty() {
            label_page = None; // 표지 바로 다음 글 줄만 본다
        }
        //==============================================================
        // 3-1) 캡션 꼴이면 캡션
        if is_caption(&unit.text) {
            set_unit(&mut result, lines, unit, Role::Caption);
            continue;
        }
        // 3-2) 책갈피 제목과 같으면 그 깊이로
        if use_outline {
            let key = squash(&unit.text);
            if let Some(depth) = outline_map.get(&key) {
                heads.push((unit_no, ladder_rank(&unit.text), Some(*depth)));
                continue;
            }
            // [bong][2026-12-02] 번호가 그림으로 박힌 제목(NIST `1.1.` 이 작은 그림) — 책갈피 `1.1. Purpose` 의
            //   번호를 떼고 그 책갈피가 가리키는 쪽에서만 맞춘다(흔한 낱말 `Scope` 가 다른 쪽 줄에 맞지 않게)
            if let Some(depth) = outline_plain.get(&(first.page, key.clone())) {
                heads.push((unit_no, None, Some(*depth)));
                continue;
            }
        }
        // 3-2b) 목차 쪽의 '… 쪽 번호' 줄은 제목이 아니다
        let on_toc_page = ref_counts.get(&first.page).copied().unwrap_or(0) >= TOC_PAGE_MIN;
        if on_toc_page && PAGE_REF_END.is_match(&unit.text) {
            continue;
        }
        // 3-3) 한 줄에 다른 글이 나란히 있으면(상자 줄 · 표 행 · 범례) 제목 · 캡션이 아니다
        if shares_row(lines, unit, &styles) {
            debug_line(first, &unit.text, -100);
            continue;
        }
        // 3-3-1) [bong][2026-12-02] 저자 · 소속 줄 — 바로 아래 이메일에 이 줄의 낱말이 들어 있으면 제목이 아니다
        if is_author_line(lines, unit) {
            // [디버그] SDP_DEBUG_HEADING 이 있으면 저자 줄로 뺀 것을 표준 오류로(영향 범위 확인용)
            if std::env::var_os("SDP_DEBUG_HEADING").is_some() {
                eprintln!("AUTHOR p{} {}", first.page, unit.text);
            }
            debug_line(first, &unit.text, -100);
            continue;
        }
        // 3-3-2) [bong][2026-12-02] 이름 목록(표지 저자 명단) — 이름 꼴 줄이 같은 높이로 3줄 이상 쌓여 있으면 제목이 아니다
        if in_name_list(lines, unit) {
            if std::env::var_os("SDP_DEBUG_HEADING").is_some() {
                eprintln!("NAMES p{} {}", first.page, unit.text);
            }
            debug_line(first, &unit.text, -100);
            continue;
        }
        // 3-4) 번호 제목은 점수로 바로 판정
        let rank = ladder_rank(&unit.text);
        if rank.is_none() {
            unnumbered.push(unit_no);
            continue;
        }
        let score = score_unit(lines, &units, unit_no, &styles);
        debug_line(first, &unit.text, score);
        if score >= SCORE_MIN {
            heads.push((unit_no, rank, None));
        }
    }

    // 4) 둘째 판 — 번호 없는 덩어리: 눈에 띄는 모양(제목 스타일 · 큼 · 굵음)이어야 한다.
    //    번호 제목만큼 크면 제목, 그보다 작으면 짧은 단독 줄만 그림 · 표 제목(caption)
    //    => 정부 보고서의 굵은 차트 제목('국가별 출원동향')이 제목으로 올라가던 것을 caption 으로
    let min_numbered = min_numbered_height(lines, &units, &heads);
    let max_numbered = max_numbered_height(lines, &units, &heads);
    let numbered_count = heads.iter().filter(|h| h.1.is_some()).count();
    // 번호 체계 문서 — 번호 없는 줄은 번호 제목 모두보다 커야(표지 · 장 표지) 제목, 아니면 그림 · 표 제목
    let is_numbered_doc = numbered_count >= NUMBERED_SYSTEM;
    let mut picked: Vec<(usize, bool)> = vec![]; // (덩어리 번호, true=제목 / false=캡션) — 첫 낱말 거르기 뒤에 확정
    for unit_no in unnumbered {
        let unit = &units[unit_no];
        let first = &lines[unit.lines[0]];
        let style = match &first.style {
            Some(s) => s,
            None => continue, // 모양을 모르면 번호 없는 줄은 판정하지 않는다
        };
        if !is_distinct(style, &styles) {
            continue;
        }
        let score = score_unit(lines, &units, unit_no, &styles);
        debug_line(first, &unit.text, score);
        if score < SCORE_MIN {
            continue;
        }
        let height = style.height as f64;
        let is_huge = height >= styles.body_height * STYLE_HUGE;
        let big_enough = if is_numbered_doc {
            height >= max_numbered.unwrap_or(0.0) * STYLE_BIG
        } else {
            match min_numbered {
                Some(min_h) => height >= min_h * UNNUMBERED_MIN,
                None => true,
            }
        };
        if big_enough || is_huge {
            picked.push((unit_no, true));
        } else if ink_len(&unit.text) <= SHORT_CHARS && is_centered(lines, unit) {
            // 그림 · 표 제목은 가운데 놓인다 — 왼쪽에 붙은 짧은 줄(문단 끝 줄 · 표지 부제 등)은 그대로 둔다
            picked.push((unit_no, false));
        }
    }
    // 4-1) [bong][2026-12-02] 같은 첫 낱말로 시작하는 후보가 많으면 정의표 칸 이름(`Key Entry …` · `Supported …` ·
    //      `*RST …` · `Example`)이다 — 절 제목은 같은 낱말로 수십 번 시작하지 않는다(영문 매뉴얼)
    let mut first_words: HashMap<String, usize> = HashMap::new();
    for (unit_no, _) in picked.iter() {
        *first_words.entry(first_word(&units[*unit_no].text)).or_default() += 1;
    }
    for (unit_no, is_head) in picked {
        let unit = &units[unit_no];
        let repeats = first_words.get(&first_word(&unit.text)).copied().unwrap_or(0);
        if repeats >= MAX_FIRST_WORD {
            continue;
        }
        // [bong][2026-12-05] 조문 문서의 별표 · 별지(첫 표지 뒤)는 서식 — 가운데 놓인 줄만 서식 · 표 제목(서식 안 큰 글 문장 제외)
        let in_appendix = article_doc.is_some() && unit.lines[0] > first_label_line(&units, &kinds);
        if is_head && in_appendix && !is_centered(lines, unit) {
            continue;
        }
        if is_head {
            heads.push((unit_no, None, None));
        } else {
            set_unit(&mut result, lines, unit, Role::Caption);
        }
    }
    heads.sort_by_key(|h| h.0); // 문서 순서로(수준 매기기는 처음 나온 순서를 본다)

    // 4) 수준 매기기
    let mut levels = assign_levels(lines, &units, &heads, &styles);

    // 5) [bong][2026-12-05] 조문 문서 — 구조 단위로 수준을 다시 매기고 줄 머리 조문 제목을 떼어 낸다
    if let Some(art) = &article_doc {
        article_levels(&units, &heads, &kinds, art, &mut levels);
    }
    for ((unit_no, _, _), level) in heads.iter().zip(levels) {
        set_unit(&mut result, lines, &units[*unit_no], Role::Heading(level));
    }
    if let Some(art) = &article_doc {
        place_articles(&mut result, lines, art); // 덩어리 기록 뒤에 — 조문 줄이 앞 덩어리에 합쳐졌어도 되살린다
    }
    result
}

//------------------------------------------------------------------
// [bong][2026-12-05] 조문 문서 제목의 구조 종류
//------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq)]
enum HeadKind {
    Part(super::pdfarticle::Part), // 편 · 장 · 절 · 관
    Appendix,                      // 부칙 · 별표 · 별지 표지
}

//------------------------------------------------------------------
// [bong][2026-12-05] 조문 줄의 모양 — 가장 많이 나온 스타일 열쇠의 줄 모양(조문 문서의 본문)
// -out: Some(LineStyle) / 조문 줄 모양을 모르면 None
//------------------------------------------------------------------
fn article_body_style(lines: &[LineIn], art: &super::pdfarticle::ArticleDoc, styles: &DocStyles) -> Option<LineStyle> {
    let mut counts: HashMap<StyleKey, (usize, LineStyle)> = HashMap::new();
    for pos in art.heads.keys() {
        if let Some(style) = &lines[*pos].style {
            let entry = counts.entry(styles.key(style)).or_insert((0, style.clone()));
            entry.0 += 1;
        }
    }
    let mut best: Option<(usize, LineStyle)> = None;
    for (_, (count, style)) in counts {
        let better = match &best {
            Some((best_count, _)) => count > *best_count,
            None => true,
        };
        if better {
            best = Some((count, style));
        }
    }
    best.map(|(_, style)| style)
}

// [bong][2026-12-05] 첫 부칙 · 별표 · 별지 표지 줄 위치(없으면 usize::MAX)
fn first_label_line(units: &[Unit], kinds: &HashMap<usize, HeadKind>) -> usize {
    let mut first = usize::MAX;
    for (unit_no, kind) in kinds.iter() {
        if *kind == HeadKind::Appendix {
            first = first.min(units[*unit_no].lines[0]);
        }
    }
    first
}

//------------------------------------------------------------------
// [bong][2026-12-05] 조문 문서 수준 매기기 — 글자 모양 대신 구조 단위로
//=> 문서 제목 1 › 편 › 장 › 절 › 관 › 조 (문서에 나온 단위만), 부칙 · 별표 표지 = 장과 같은 단.
//   그 밖의 제목(번호 없는 큰 줄 · 눈에 띄는 번호 줄)은
//     - 첫 장 · 조문보다 앞이면 문서 제목(1)
//     - 부칙 · 별표 표지 뒤면 그 표지 한 단 아래(서식 · 표 제목)
//     - 그 밖(본문 사이)이면 표지와 같은 단
// -in : heads = (덩어리, 순위, 깊이) 문서 순서 / kinds = 덩어리 → 구조 종류 / art = 조문 판정
// -out: levels 를 고쳐 쓴다
//------------------------------------------------------------------
fn article_levels(units: &[Unit], heads: &[(usize, Option<i64>, Option<i64>)],
                  kinds: &HashMap<usize, HeadKind>, art: &super::pdfarticle::ArticleDoc, levels: &mut [i64]) {
    // 1) 첫 조문 줄 위치(문서 줄 번호) — 문서 제목은 이보다 앞에 있다
    let first_article = art.heads.keys().min().copied().unwrap_or(usize::MAX);
    let appendix_level = art.appendix_level();
    let mut seen_structure = false; // 장 · 절 · 조문 · 표지를 이미 지났는지
    let mut seen_appendix = false;  // 부칙 · 별표 표지를 이미 지났는지

    // 2) 문서 순서로 보며 수준 정하기
    for (slot, (unit_no, _, _)) in heads.iter().enumerate() {
        let line_pos = units[*unit_no].lines[0];
        if line_pos > first_article {
            seen_structure = true;
        }
        match kinds.get(unit_no) {
            Some(HeadKind::Part(part)) => {
                levels[slot] = art.part_level(*part);
                seen_structure = true;
            }
            Some(HeadKind::Appendix) => {
                levels[slot] = appendix_level;
                seen_structure = true;
                seen_appendix = true;
            }
            None => {
                if !seen_structure {
                    levels[slot] = 1; // 첫 장 · 조문보다 앞 — 문서 제목
                } else if seen_appendix {
                    levels[slot] = appendix_level + 1; // 표지 아래 서식 · 표 제목
                } else {
                    levels[slot] = appendix_level;
                }
            }
        }
    }
}

//------------------------------------------------------------------
// [bong][2026-12-05] 줄 머리 조문 제목을 Plan 에 넣기 — 제목 블록 + 같은 줄 나머지는 바로 뒤 문단
// -in : art = 조문 판정(줄 위치 → 조문 제목)
//------------------------------------------------------------------
fn place_articles(result: &mut Plan, lines: &[LineIn], art: &super::pdfarticle::ArticleDoc) {
    let level = art.article_level();
    for (pos, head) in art.heads.iter() {
        let line = &lines[*pos];
        let key = (line.page, line.idx);
        result.absorbed.remove(&key);
        result.roles.insert(key, Role::Heading(level));
        result.texts.insert(key, head.head.clone());
        if !head.rest.is_empty() {
            result.after.insert(key, head.rest.clone());
        }
        // 조 제목이 꺾여 이어진 다음 줄 — 제목 부분을 뗀 나머지만 문단으로
        if let Some((next_pos, rest)) = &head.next {
            let next_line = &lines[*next_pos];
            result.replaced.insert((next_line.page, next_line.idx), rest.clone());
        }
    }
}

// [bong][2026-12-05] 목차 쪽인지 — 쪽 번호로 끝나는 줄이 TOC_PAGE_MIN 개 이상인 쪽
fn on_toc_page(ref_counts: &HashMap<i64, usize>, page: i64) -> bool {
    ref_counts.get(&page).copied().unwrap_or(0) >= TOC_PAGE_MIN
}

// 첫 낱말(공백 앞) — 칸 이름 거르기용
fn first_word(text: &str) -> String {
    text.split_whitespace().next().unwrap_or("").to_string()
}

// 번호 제목 중 가장 작은 높이(번호 제목이 없으면 None)
fn min_numbered_height(lines: &[LineIn], units: &[Unit], heads: &[(usize, Option<i64>, Option<i64>)]) -> Option<f64> {
    let mut min_h: Option<f64> = None;
    for (unit_no, rank, _) in heads {
        if rank.is_none() {
            continue;
        }
        if let Some(style) = &lines[units[*unit_no].lines[0]].style {
            let h = style.height as f64;
            min_h = Some(match min_h {
                Some(m) => m.min(h),
                None => h,
            });
        }
    }
    min_h
}

//------------------------------------------------------------------
// [bong][2026-12-02] 덩어리 첫 줄이 쪽 글 영역의 가로 가운데에 놓였는지(차트 · 그림 제목 알아보기)
//=> 쪽 글 영역 = 그 쪽 줄들의 가장 왼쪽 x0 ~ 가장 오른쪽 x1. 줄 가운데가 영역 가운데에서 폭의 10% 안이고,
//   줄이 왼쪽 끝에 붙어 있지 않아야 한다
//------------------------------------------------------------------
fn is_centered(lines: &[LineIn], unit: &Unit) -> bool {
    const CENTER_TOL: f32 = 0.1;
    let first = &lines[unit.lines[0]];
    let me = match &first.style {
        Some(s) => s,
        None => return false,
    };
    let mut left = f32::MAX;
    let mut right = f32::MIN;
    for line in lines {
        if line.page != first.page || line.skip {
            continue;
        }
        if let Some(s) = &line.style {
            left = left.min(s.x0);
            right = right.max(s.x1);
        }
    }
    let width = (right - left).max(1.0);
    let page_center = (left + right) / 2.0;
    let my_center = (me.x0 + me.x1) / 2.0;
    let near_center = (my_center - page_center).abs() <= width * CENTER_TOL;
    let off_left = me.x0 - left > width * CENTER_TOL;
    near_center && off_left
}

// 번호 제목 중 가장 큰 높이(번호 제목이 없으면 None)
fn max_numbered_height(lines: &[LineIn], units: &[Unit], heads: &[(usize, Option<i64>, Option<i64>)]) -> Option<f64> {
    let mut max_h: Option<f64> = None;
    for (unit_no, rank, _) in heads {
        if rank.is_none() {
            continue;
        }
        if let Some(style) = &lines[units[*unit_no].lines[0]].style {
            let h = style.height as f64;
            max_h = Some(match max_h {
                Some(m) => m.max(h),
                None => h,
            });
        }
    }
    max_h
}

// 눈에 띄는 모양인지 — 제목 스타일 후보이거나, 본문보다 크거나, 본문보다 굵음(본문 스타일 자체는 아님)
fn is_distinct(style: &LineStyle, styles: &DocStyles) -> bool {
    if styles.is_body(style) {
        return false;
    }
    let key = styles.key(style);
    let is_candidate = styles.candidates.contains(&key);
    let is_big = style.height as f64 >= styles.body_height * STYLE_BIG;
    let is_bolder = style.bold == Some(true) && !styles.body_bold;
    is_candidate || is_big || is_bolder
}

//------------------------------------------------------------------
// 덩어리 첫 줄이 같은 쪽의 다른 줄과 세로로 겹치는지(한 시각 줄에 글이 여럿)
//=> pdfium 은 가로로 멀리 떨어진 글(상자 여러 개 · 표 칸 · 범례)을 같은 높이라도 다른 줄로 낸다.
//   제목은 그 높이에 혼자 있다.
//------------------------------------------------------------------
// [bong][2026-12-02] 같은 높이의 다른 줄이 '같은 모양'이거나 '짧고 바로 옆'일 때만 막는다
//   => 2단 논문에서 왼쪽 단 제목(`5 Conclusion`)이 오른쪽 단 본문 줄과 높이가 겹쳐 제목에서 빠지던 것(영문 벤치 dev 187 · 190 · 191).
//      상자 제목 줄(① ② …) · 범례 · 표 행은 같은 모양이거나 짧고 가까워 그대로 막힌다
fn shares_row(lines: &[LineIn], unit: &Unit, styles: &DocStyles) -> bool {
    let first_pos = unit.lines[0];
    let first = &lines[first_pos];
    let me = match &first.style {
        Some(s) => s,
        None => return false,
    };
    // 같은 쪽 줄만 — 앞뒤로 쪽이 바뀌면 그만
    let mut from = first_pos;
    while from > 0 && lines[from - 1].page == first.page {
        from -= 1;
    }
    let mut to = first_pos;
    while to + 1 < lines.len() && lines[to + 1].page == first.page {
        to += 1;
    }
    for pos in from..=to {
        if unit.lines.contains(&pos) {
            continue;
        }
        let other = &lines[pos];
        if other.text.is_empty() {
            continue;
        }
        let other_style = match &other.style {
            Some(s) => s,
            None => continue,
        };
        // 세로 겹침 길이 / 둘 중 낮은 줄 높이
        let overlap = me.top.min(other_style.top) - me.bottom.max(other_style.bottom);
        let smaller = (me.top - me.bottom).min(other_style.top - other_style.bottom).max(0.1);
        if overlap as f64 >= smaller as f64 * SAME_ROW_OVERLAP {
            // 가로 틈 — 두 줄 사이 빈 거리(겹치면 0)
            let gap = (other_style.x0 - me.x1).max(me.x0 - other_style.x1).max(0.0) as f64;
            let same_look = styles.same(me, other_style);
            let short_near = ink_len(&other.text) <= SHORT_CHARS && gap <= me.height as f64 * ROW_NEAR_GAP;
            if same_look || short_near {
                return true;
            }
        }
    }
    false
}

// 덩어리 역할 · 글 · 합쳐진 줄 기록
fn set_unit(result: &mut Plan, lines: &[LineIn], unit: &Unit, role: Role) {
    let first = &lines[unit.lines[0]];
    let key = (first.page, first.idx);
    result.roles.insert(key, role);
    result.texts.insert(key, unit.text.clone());
    for pos in unit.lines.iter().skip(1) {
        let line = &lines[*pos];
        result.absorbed.insert((line.page, line.idx));
    }
}

// 공백 없앤 글(책갈피 · 줄 맞추기용)
fn squash(text: &str) -> String {
    text.chars().filter(|c| !pyutil::is_space(*c)).collect()
}

// 책갈피 글 → 깊이 (같은 글이면 처음 것)
fn outline_lookup(outline: &[OutlineItem]) -> HashMap<String, i64> {
    let mut map: HashMap<String, i64> = HashMap::new();
    for item in outline {
        let key = squash(&item.title);
        if key.is_empty() {
            continue;
        }
        map.entry(key).or_insert(item.depth);
    }
    map
}

//------------------------------------------------------------------
// [bong][2026-12-02] 번호 뗀 책갈피 글 → 깊이 (쪽, 글) 열쇠
//=> 번호가 글자층에 없고 그림으로 그려진 제목(NIST IR 8473 — `1.1.` 이 78×37 그림)은 책갈피 `1.1. Purpose` 와
//   줄 `Purpose` 가 맞지 않아 제목이 통째로 빠졌다. 번호 앞머리가 있는 책갈피만, 번호를 떼고 그 쪽에서 맞춘다.
// -in : outline = 책갈피
// -out: (쪽, 공백 없앤 글) → 깊이
//------------------------------------------------------------------
static OUTLINE_NUMBER: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\d{1,2}(?:[.-]\d{1,2}){0,3}\.?\s+").unwrap());
fn outline_plain_lookup(outline: &[OutlineItem]) -> HashMap<(i64, String), i64> {
    let mut map: HashMap<(i64, String), i64> = HashMap::new();
    for item in outline {
        let number = match OUTLINE_NUMBER.find(&item.title) {
            Some(m) => m,
            None => continue, // 번호 없는 책갈피는 원래 대조로 충분
        };
        let plain = squash(&item.title[number.end()..]); // 번호 뗀 제목
        if plain.is_empty() || item.page <= 0 {
            continue;
        }
        map.entry((item.page, plain)).or_insert(item.depth);
    }
    map
}

// [디버그] SDP_DEBUG_HEADING=all 이면 모든 줄의 모양과 스타일 열쇠를 표준 오류로 (조율용)
fn debug_all(lines: &[LineIn], styles: &DocStyles) {
    if std::env::var("SDP_DEBUG_HEADING").map(|v| v != "all").unwrap_or(true) {
        return;
    }
    eprintln!("BODY {:?} h={:.1} cands={:?}", styles.body_key, styles.body_height, styles.candidates);
    for line in lines {
        let style = match &line.style {
            Some(s) => format!("key={:?} h={:.1} b={:?} x0={:.0} x1={:.0} top={:.0} bot={:.0}", styles.key(s), s.height, s.bold, s.x0, s.x1, s.top, s.bottom),
            None => "-".to_string(),
        };
        eprintln!("LINE p{} l{} skip={} [{}] {}", line.page, line.idx, line.skip, style, line.text);
    }
}

// [디버그] 환경변수 SDP_DEBUG_HEADING 이 있으면 덩어리마다 점수를 표준 오류로 (조율용)
fn debug_line(line: &LineIn, text: &str, score: i32) {
    if std::env::var_os("SDP_DEBUG_HEADING").is_none() {
        return;
    }
    let style = match &line.style {
        Some(s) => format!("h={:.1} b={:?} f={:08x} x0={:.0}", s.height, s.bold, s.font, s.x0),
        None => "-".to_string(),
    };
    eprintln!("HEAD p{} l{} s={} [{}] {}", line.page, line.idx, score, style, text);
}

//------------------------------------------------------------------
// 1) 문서 스타일 배우기 (설계서 3-2)
//=> 본문 = 글자 수가 가장 많은 스타일. 제목 스타일 후보 = 본문보다 크거나 굵고, 그 스타일 줄의
//   70% 이상이 짧고 문장 끝이 아니며, 2줄 이상이고, 문서 줄의 15% 이하인 스타일
//------------------------------------------------------------------
fn learn_styles(lines: &[LineIn]) -> DocStyles {
    // 0) 높이 묶음 — 열쇠를 만들 때 쓴다
    let bins = height_bins(lines);
    let probe = DocStyles { bins: bins.clone(), body_key: None, body_height: 0.0, body_bold: false, candidates: HashSet::new(), share: HashMap::new() };
    // 1) 스타일별 글자 수 · 줄 수 · 제목다운 줄 수
    let mut chars: HashMap<StyleKey, usize> = HashMap::new();
    let mut line_count: HashMap<StyleKey, usize> = HashMap::new();
    let mut headlike: HashMap<StyleKey, usize> = HashMap::new();
    let mut heights: HashMap<StyleKey, f64> = HashMap::new();
    let mut total_chars: usize = 0;
    let mut total_lines: usize = 0;
    for line in lines {
        if line.skip || line.text.is_empty() {
            continue;
        }
        // [bong][2026-12-02] 목차 줄은 빼고 센다(설계서 3-2) — 목차가 긴 문서(Keysight 발췌 25쪽)에서
        // 작은 목차 글꼴이 본문으로 뽑혀 모든 본문 줄이 '1.25배 큰 제목'이 되던 것
        if TOC_LINE.is_match(&line.text) {
            continue;
        }
        let style = match &line.style {
            Some(s) => s,
            None => continue,
        };
        let key = probe.key(style);
        let n = ink_len(&line.text);
        *chars.entry(key).or_default() += n;
        *line_count.entry(key).or_default() += 1;
        heights.insert(key, style.height as f64);
        let is_headlike = n <= HEAD_MAX_CHARS && !SENTENCE_END.is_match(&line.text);
        if is_headlike {
            *headlike.entry(key).or_default() += 1;
        }
        total_chars += n;
        total_lines += 1;
    }
    let mut styles = DocStyles { bins, body_key: None, body_height: 0.0, body_bold: false, candidates: HashSet::new(), share: HashMap::new() };
    if total_chars == 0 {
        return styles;
    }

    // 2) 본문 스타일 — 글자 수 최대(같으면 작은 높이)
    //    [bong][2026-12-02] 굵기 · 글꼴이 같고 높이가 SAME_HEIGHT 안인 이웃 묶음의 글자 수를 합쳐서 본다
    //    => 본문이 7.8 · 8.0 · 8.1pt 묶음으로 나뉘면 한 묶음만 보면 다른 스타일에 밀렸다
    let mut body: Option<(StyleKey, usize)> = None;
    for (key, _) in chars.iter() {
        let mut n: usize = 0;
        for (other, other_n) in chars.iter() {
            let same_face = other.1 == key.1 && other.2 == key.2;
            let ha = heights[key];
            let hb = heights[other];
            let close_height = (ha - hb).abs() <= ha.max(hb) * SAME_HEIGHT;
            if same_face && close_height {
                n += other_n;
            }
        }
        let better = match body {
            None => true,
            Some((best_key, best_n)) => n > best_n || (n == best_n && chars[key] > chars[&best_key]),
        };
        if better {
            body = Some((*key, n));
        }
    }
    let body_key = body.unwrap().0;
    styles.body_key = Some(body_key);
    styles.body_height = heights[&body_key];
    styles.body_bold = body_key.1 == 1;

    // 3) 스타일마다 비율 · 후보 판정
    for (key, n) in chars.iter() {
        styles.share.insert(*key, *n as f64 / total_chars as f64);
        if *key == body_key {
            continue;
        }
        let height = heights[key];
        let is_big = height >= styles.body_height * STYLE_BIG;
        let is_bolder = key.1 == 1 && !styles.body_bold;
        let n_lines = line_count[key];
        let headlike_ratio = headlike.get(key).copied().unwrap_or(0) as f64 / n_lines as f64;
        let line_share = n_lines as f64 / total_lines as f64;
        let is_candidate = (is_big || is_bolder) && headlike_ratio >= STYLE_HEADLIKE && n_lines >= 2 && line_share <= STYLE_MAX_SHARE;
        if is_candidate {
            styles.candidates.insert(*key);
        }
    }
    styles
}

//------------------------------------------------------------------
// 2) 줄 묶기 — 같은 쪽에서 위아래로 붙은, 본문 아닌 같은 스타일 줄을 한 덩어리로
//=> 두 번째 줄이 번호 · 글머리 · 캡션 꼴로 시작하면 잇지 않는다. 본문 스타일 줄은 잇지 않는다
//   (본문 스타일 번호 제목 뒤에 본문 줄이 붙어 길어지는 것을 막는다).
//------------------------------------------------------------------
fn build_units(lines: &[LineIn], styles: &DocStyles) -> Vec<Unit> {
    let mut units: Vec<Unit> = vec![];
    let mut k: usize = 0;
    while k < lines.len() {
        let line = &lines[k];
        if line.skip || line.text.is_empty() {
            k += 1;
            continue;
        }
        let mut unit = Unit { lines: vec![k], text: line.text.clone() };
        // 다음 줄들을 이어 붙일 수 있는 만큼
        let mut last = k;
        let mut next = k + 1;
        while next < lines.len() && unit.lines.len() < MAX_MERGE_LINES {
            let candidate = &lines[next];
            if candidate.text.is_empty() && !candidate.skip {
                next += 1; // 빈 줄(표 글자만 있던 줄)은 건너본다
                continue;
            }
            if !continues(&lines[last], candidate, styles) {
                break;
            }
            unit.lines.push(next);
            unit.text.push(' ');
            unit.text.push_str(&candidate.text);
            last = next;
            next += 1;
        }
        k = last + 1;
        units.push(unit);
    }
    units
}

// 아래 줄이 위 줄에 이어지는 덩어리인지
fn continues(upper: &LineIn, lower: &LineIn, styles: &DocStyles) -> bool {
    if lower.skip || upper.page != lower.page {
        return false;
    }
    let (upper_style, lower_style) = match (&upper.style, &lower.style) {
        (Some(a), Some(b)) => (a, b),
        _ => return false,
    };
    // 1) 같은 스타일 · 본문 스타일 아님
    // [bong][2026-12-02] 굵기 · 글꼴이 같고 높이 차 MERGE_HEIGHT 안이면 같은 덩어리(첫 줄 17.8 · 둘째 줄 18.9 같은 흔들림, dev 085)
    let ha = upper_style.height as f64;
    let hb = lower_style.height as f64;
    let close_height = (ha - hb).abs() <= ha.max(hb) * MERGE_HEIGHT;
    let same_style = upper_style.bold == lower_style.bold && upper_style.font == lower_style.font && close_height;
    let is_body = styles.is_body(upper_style);
    if !same_style || is_body {
        return false;
    }
    // 2) 아래 줄이 새 항목으로 시작하면 잇지 않는다 — [bong][2026-12-02] `*` · `※` 주석 줄도 새 항목(출처 캡션에 각주가 붙던 것)
    let starts_note = lower.text.starts_with('*') || lower.text.starts_with('※');
    let starts_new = ladder_rank(&lower.text).is_some() || BULLET.is_match(&lower.text) || is_caption(&lower.text) || starts_note;
    if starts_new {
        return false;
    }
    // 3) 줄 간격이 좁고(위 줄 아래 ~ 아래 줄 위) 가로가 겹침
    let gap = (upper_style.bottom - lower_style.top) as f64;
    let height = upper_style.height as f64;
    let is_close = gap >= -height * 0.5 && gap <= height * MERGE_GAP; // 살짝 겹치는 것(행간 좁음)도 허용
    let overlaps = lower_style.x0 < upper_style.x1 && upper_style.x0 < lower_style.x1;
    is_close && overlaps
}

//------------------------------------------------------------------
// 3) 덩어리 점수 (설계서 3-3)
// -out: 점수 — 제외 대상이면 i32::MIN
//------------------------------------------------------------------
fn score_unit(lines: &[LineIn], units: &[Unit], unit_no: usize, styles: &DocStyles) -> i32 {
    let unit = &units[unit_no];
    let first = &lines[unit.lines[0]];
    let text = unit.text.as_str();
    let n = ink_len(text);

    // 1) 제외 — 너무 김 · 글머리 · 숫자 위주 · 목차 줄 · 글자 없음 · 기호 위주
    let has_letter = text.chars().any(|c| c.is_alphabetic());
    // [bong][2026-12-02] 실제로 본문보다 크거나 굵은 여러 줄 덩어리만 HEAD_MAX_DISTINCT 까지
    //   => '제목 스타일 후보'라는 것만으로 늘리면 국내 보고서 두 줄 각주(`13) 특허출원 후 …`)가 제목이 됐다
    let distinct_unit = first.style.as_ref().map(|st| {
        let bigger = st.height as f64 >= styles.body_height * STYLE_BIG;
        let bolder = st.bold == Some(true) && !styles.body_bold;
        bigger || bolder
    }).unwrap_or(false);
    let too_long = if distinct_unit && unit.lines.len() > 1 { n > HEAD_MAX_DISTINCT } else { n > HEAD_MAX_CHARS };
    if too_long || BULLET.is_match(text) || mostly_digits(text) || TOC_LINE.is_match(text) || !has_letter {
        return i32::MIN;
    }
    if mostly_symbols(text) || many_numbers(text) {
        return i32::MIN; // [bong][2026-12-02] 표 단위 행 `(개) (%) (%) …` · 수치 행 `전체 3,166 2,900 -266`
    }
    if VERB_END.is_match(text) {
        return i32::MIN; // [bong][2026-12-02] 서술로 끝나는 줄(일러두기 `… 유의해야 합니다.`)
    }
    // [bong][2026-12-02] 줄 안에서 문장이 끝나고 다음 문장이 이어짐(`… datasets. We …`) — 굵은 머리말로 시작한 문단 · 문단 줄
    if SENTENCE_INSIDE.is_match(text) {
        return i32::MIN;
    }
    // [bong][2026-12-02] 낱말다운 글이 없음(수식 `f(x + h) − f(x)`) — 3글자↑ 낱말이나 한글 · 한자가 있어야
    if !has_word(text) {
        return i32::MIN;
    }
    // [bong][2026-12-02] 한 줄짜리인데 바로 아래 같은 모양 줄이 붙어 이어지면 꺾인 문장의 첫 줄
    //    => 일러두기 `1. 본 보고서의 내용을 … 과학기술정보통신부와` / `한국인터넷진흥원의 자료임을 밝혀야 합니다.`
    if unit.lines.len() == 1 && has_wrap_below(lines, unit, styles) {
        return i32::MIN;
    }
    // 2) [bong][2026-12-02] 문단이 꺾여 내려온 줄(앞 줄이 같은 모양의 긴 줄이고 바로 붙어 있음)은 제목 아님
    //    => 굵은 글머리 문단의 둘째 줄('보호받지 못했으며, …')이 짧고 굵어 제목처럼 보이던 것
    if is_continuation(lines, unit, styles) {
        return i32::MIN;
    }
    // 3) [bong][2026-12-02] 모양으로 거르기 — 본문보다 작은 줄(각주 `17) …`), 본문 모양의 긴 번호 줄 · 기호 줄
    if let Some(style) = &first.style {
        // 좌우로 흩어진 줄(왼쪽 글 · 오른쪽 글 사이가 크게 빈 머리말 `MOHAVE COMMUNITY COLLEGE      BIO181`, dev 115 · 122 …)
        let width = (style.x1 - style.x0) as f64;
        let words = text.split_whitespace().count();
        let is_sparse = unit.lines.len() == 1 && words >= 2 && width / n.max(1) as f64 > style.height as f64 * SPARSE_RATIO;
        if is_sparse {
            return i32::MIN;
        }
        // 굵은 줄 완화는 본문보다 굵을 때만 — 본문까지 굵은 문서(국내 통합보고서)에서는 각주도 굵어 완화하면 각주가 제목이 됐다
        let bolder_than_body = style.bold == Some(true) && !styles.body_bold;
        let small_ratio = if bolder_than_body { MIN_BODY_RATIO_BOLD } else { MIN_BODY_RATIO };
        let is_small = (style.height as f64) < styles.body_height * small_ratio;
        if is_small {
            return i32::MIN;
        }
        let is_body_style = styles.is_body(style);
        let rank = ladder_rank(text);
        let is_symbol = rank == Some(SYMBOL_RANK);
        if is_body_style && (is_symbol || (rank.is_some() && n > SHORT_CHARS)) {
            return i32::MIN; // 본문 글머리 `∎ 2023년 평균 …` · 번호 목록 문장
        }
    }

    let mut score: i32 = 0;
    // 2) 번호 패턴
    if ladder_rank(text).is_some() {
        score += 2;
    }
    // 3) 짧음 · 문장 끝 · 여러 줄
    if n <= SHORT_CHARS {
        score += 1;
    }
    // 문장 끝 감점 — [bong][2026-12-02] 본문보다 확연히 큰 글(STYLE_HUGE↑)은 끝 마침표만으로 깎지 않는다
    //   => 큰 그림 제목형 제목(`Humanity's Home Base.`, dev 173). 서술 끝(다 · 합니다)은 위에서 이미 뺐다
    let is_huge_line = first.style.as_ref().map(|st| st.height as f64 >= styles.body_height * STYLE_HUGE).unwrap_or(false);
    let is_short_label = text.split_whitespace().count() <= SHORT_LABEL_WORDS;
    if SENTENCE_END.is_match(text) && !is_huge_line && !is_short_label {
        score -= 3;
    }
    // 여러 줄 감점 — [bong][2026-12-02] 본문보다 확연히 큰 덩어리(표지 · 장 제목)는 깎지 않는다
    if unit.lines.len() >= 3 && !is_huge_line {
        score -= 2;
    }

    // 4) 글자 모양 신호(모양을 알 때만)
    let style = match &first.style {
        Some(s) => s,
        None => return score,
    };
    let key = styles.key(style);
    let body_height = styles.body_height.max(0.1);
    let height = style.height as f64;
    let is_candidate = styles.candidates.contains(&key);
    if is_candidate {
        score += 2;
    }
    if height >= body_height * STYLE_HUGE {
        score += 2;
    } else if !is_candidate {
        let is_big = height >= body_height * STYLE_BIG;
        let is_bolder = style.bold == Some(true) && !styles.body_bold;
        if is_big || is_bolder {
            score += 1;
        }
    }
    let share = styles.share.get(&key).copied().unwrap_or(0.0);
    if share <= STYLE_RARE_SHARE && Some(key) != styles.body_key {
        score += 1;
    }

    // 5) 단독 줄 · 이웃 대비 — 같은 쪽의 앞 · 뒤 덩어리
    let prev = neighbor(lines, units, unit_no, -1);
    let next = neighbor(lines, units, unit_no, 1);
    let prev_style = prev.and_then(|u| lines[u.lines[0]].style.as_ref());
    let next_style = next.and_then(|u| lines[u.lines[0]].style.as_ref());
    let differs_prev = prev_style.map(|s| !styles.same(s, style)).unwrap_or(true);
    let differs_next = next_style.map(|s| !styles.same(s, style)).unwrap_or(true);
    let gap_above = match prev {
        Some(u) => {
            let last_line = &lines[*u.lines.last().unwrap()];
            match &last_line.style {
                Some(s) => (s.bottom - style.top) as f64,
                None => 0.0,
            }
        }
        None => body_height, // 쪽 첫 덩어리는 위가 비어 있다
    };
    let is_alone = (differs_prev && differs_next) || gap_above >= body_height * GAP_ALONE;
    if is_alone {
        score += 1;
    }
    // 이웃 대비 — 위 · 아래 둘 다보다 굵거나 큼
    let stronger = |other: Option<&LineStyle>| -> bool {
        match other {
            Some(o) => {
                let bolder = style.bold == Some(true) && o.bold != Some(true);
                let taller = style.height as f64 >= o.height as f64 * STYLE_BIG;
                bolder || taller
            }
            None => true,
        }
    };
    if stronger(prev_style) && stronger(next_style) {
        score += 1;
    }
    score
}

// 같은 쪽의 앞(-1) · 뒤(+1) 덩어리
fn neighbor<'a>(lines: &[LineIn], units: &'a [Unit], unit_no: usize, step: i32) -> Option<&'a Unit> {
    let page = lines[units[unit_no].lines[0]].page;
    let other = unit_no as i64 + step as i64;
    if other < 0 || other as usize >= units.len() {
        return None;
    }
    let unit = &units[other as usize];
    if lines[unit.lines[0]].page != page {
        return None;
    }
    Some(unit)
}

//------------------------------------------------------------------
// 4) 수준 매기기 (설계서 3-4)
//=> 번호 제목: 문서에 나온 사다리 순위만 골라 1부터. 책갈피 제목: 깊이+1, 이때 나머지는 책갈피 아래로.
//   번호 없는 제목: 번호 제목 중 가장 큰 높이보다 확실히 크면 1(이때 번호 제목은 한 단 내려감),
//   아니면 높이가 같거나 작은 번호 제목 중 가장 높은 것과 같은 수준
//
// -in: heads = (덩어리 번호, 사다리 순위, 책갈피 깊이) 목록(문서 순서)
// -out: 수준 목록(heads 와 같은 순서)
//------------------------------------------------------------------
fn assign_levels(lines: &[LineIn], units: &[Unit], heads: &[(usize, Option<i64>, Option<i64>)], _styles: &DocStyles) -> Vec<i64> {
    // 0) [bong][2026-12-02] 순위를 사다리 열쇠로 바꿔 둔다 — 여러 단 번호는 단 수만큼 더 깊게(ladder_key)
    let mut keyed: Vec<(usize, Option<i64>, Option<i64>)> = Vec::with_capacity(heads.len());
    for (unit_no, rank, depth) in heads {
        let key = rank.map(|r| ladder_key(&units[*unit_no].text, r));
        keyed.push((*unit_no, key, *depth));
    }
    let heads = &keyed;
    // 1) 문서에 나온 사다리 순위 → 1부터 다시 번호
    let mut ranks: Vec<i64> = vec![];
    for (_, rank, depth) in heads {
        if depth.is_none() {
            if let Some(r) = rank {
                if !ranks.contains(r) {
                    ranks.push(*r);
                }
            }
        }
    }
    ranks.sort_unstable();
    let rank_level = |r: i64| -> i64 { ranks.iter().position(|x| *x == r).unwrap_or(0) as i64 + 1 };

    // 2) 번호 제목의 순위별 높이(가장 큰 것) — 번호 없는 제목 수준 정하기용
    let height_of = |unit_no: usize| -> f64 {
        match &lines[units[unit_no].lines[0]].style {
            Some(s) => s.height as f64,
            None => 0.0,
        }
    };
    let mut rank_height: Vec<(i64, f64)> = vec![]; // (수준, 높이)
    for (unit_no, rank, depth) in heads {
        if depth.is_none() {
            if let Some(r) = rank {
                rank_height.push((rank_level(*r), height_of(*unit_no)));
            }
        }
    }
    let max_numbered = rank_height.iter().map(|(_, h)| *h).fold(0.0, f64::max);

    // 3) 번호 없는 제목 중 번호 제목보다 확실히 큰 것이 있으면 번호 제목을 한 단 내린다
    let mut has_top = false;
    for (unit_no, rank, depth) in heads {
        if rank.is_none() && depth.is_none() && height_of(*unit_no) > max_numbered * STYLE_BIG {
            has_top = true;
        }
    }
    let shift = if has_top { 1 } else { 0 };

    // 4) 책갈피가 있으면 그 아래로
    let outline_base = heads.iter().filter_map(|(_, _, d)| *d).max().map(|d| d + 1).unwrap_or(0);

    // 4-1) [bong][2026-12-02] 번호 제목이 하나도 없으면 번호 없는 제목을 높이 묶음 순(큰 것이 위)으로 — 설계서 3-4 마지막 줄
    //      => 영문 매뉴얼처럼 번호 없이 크기로만 단을 나눈 문서가 모두 수준 1 로 나오던 것
    let mut plain_bins: Vec<f64> = vec![]; // 번호 없는 제목 높이 묶음(큰 순)
    if rank_height.is_empty() {
        let mut hs: Vec<f64> = vec![];
        for (unit_no, rank, depth) in heads {
            if rank.is_none() && depth.is_none() {
                hs.push(height_of(*unit_no));
            }
        }
        hs.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
        for h in hs {
            let starts_new = match plain_bins.last() {
                Some(top) => h * STYLE_BIG < *top, // 묶음 첫(가장 큰) 높이보다 5% 넘게 작으면 새 단
                None => true,
            };
            if starts_new {
                plain_bins.push(h);
            }
        }
    }
    let plain_level = |h: f64| -> i64 {
        let mut level: i64 = 1;
        for (k, top) in plain_bins.iter().enumerate() {
            if h * STYLE_BIG >= *top {
                return k as i64 + 1;
            }
            level = k as i64 + 2;
        }
        level
    };

    // 5) 수준
    let mut levels: Vec<i64> = vec![];
    for (unit_no, rank, depth) in heads {
        let level = if let Some(d) = depth {
            d + 1
        } else if let Some(r) = rank {
            rank_level(*r) + shift + outline_base
        } else {
            let height = height_of(*unit_no);
            if rank_height.is_empty() {
                (plain_level(height) + outline_base).min(MAX_PLAIN_LEVEL)
            } else if height > max_numbered * STYLE_BIG {
                1 + outline_base
            } else {
                // 높이가 같거나 작은 번호 제목 중 가장 높은 것의 수준(없으면 가장 깊은 수준 + 1)
                let mut best: Option<(i64, f64)> = None;
                for (lv, h) in rank_height.iter() {
                    if *h <= height + 0.25 {
                        let better = match best {
                            None => true,
                            Some((best_lv, best_h)) => *h > best_h || (*h == best_h && *lv < best_lv),
                        };
                        if better {
                            best = Some((*lv, *h));
                        }
                    }
                }
                let deepest = rank_height.iter().map(|(lv, _)| *lv).max().unwrap_or(0);
                match best {
                    Some((lv, _)) => lv + shift + outline_base,
                    None => deepest + 1 + shift + outline_base,
                }
            }
        };
        levels.push(level.max(1));
    }

    // 6) [bong][2026-12-02] 태그 PDF 제목 표시로 수준 바로잡기 — 책갈피가 없을 때만
    apply_tag_levels(lines, units, heads, &mut levels);
    // 7) [bong][2026-12-02] 표지 제목을 책갈피 제목 위로 — 책갈피가 있을 때만
    apply_cover_levels(lines, units, heads, &mut levels);
    levels
}

//------------------------------------------------------------------
// [bong][2026-12-02] 태그 PDF 제목 표시(/H1~/H6)로 수준 매기기
//=> 번호가 그림이라(NIST IR 8473 `1.1.`) 같은 모양 제목의 단을 못 나누던 것(영문 정답지 nir_p16 · nir_p20).
//   믿을 만할 때만 쓴다:
//     - 책갈피 깊이로 정한 제목이 하나라도 있으면 안 씀(책갈피가 우선)
//     - 잡힌 제목의 TAG_SHARE_MIN 이상이 표시를 갖고, 표시 단계가 두 가지 이상(모두 H1 같은 무성의한 태그는 안 믿음)
//   표시 단계를 작은 것부터 1, 2, … 로 다시 번호 매긴다. 표시 없는 제목은 원래 수준 그대로.
//   제목인지 아닌지에는 쓰지 않는다(태그가 틀린 문서가 있어 판정은 모양 · 번호로만).
// -in : lines · units · heads = assign_levels 와 같음 / levels = 원래 수준(바뀜)
//------------------------------------------------------------------
//------------------------------------------------------------------
// [bong][2026-12-02] 표지 제목 수준 — 책갈피 제목보다 앞에 있고 모든 책갈피 제목보다 확실히 큰 제목은 맨 위 단
//=> 책갈피에 없는 제목은 책갈피 단 아래로 두는 규칙(outline_base) 때문에 NIST IR 8473 표지 제목
//   `Cybersecurity Framework Profile …`(20pt)이 `Introduction`(책갈피 1단, 8.6) 보다 낮은 수준 4 로 나오던 것.
//   가장 큰 표지 제목 묶음만 1 단으로 하고, 나머지 제목은 모두 한 단 내린다. 표지의 작은 글(총서 이름
//   `NIST Interagency Report`)은 2 단 — 이것까지 단을 따로 주면 장 제목이 3 으로 밀린다.
//   첫 책갈피 제목보다 앞에 있어야 한다 — 본문 중간의 큰 글(그림 숫자 등)이 전체 단을 밀지 않게.
// -in : lines · units · heads = assign_levels 와 같음 / levels = 수준(바뀜)
//------------------------------------------------------------------
fn apply_cover_levels(lines: &[LineIn], units: &[Unit], heads: &[(usize, Option<i64>, Option<i64>)], levels: &mut [i64]) {
    // 줄 높이(모르면 0)
    let height_of = |unit_no: usize| -> f64 {
        match &lines[units[unit_no].lines[0]].style {
            Some(s) => s.height as f64,
            None => 0.0,
        }
    };
    // 1) 책갈피 제목 — 첫 위치와 가장 큰 높이
    let mut first_outline: Option<usize> = None;
    let mut max_outline_height: f64 = 0.0;
    for (unit_no, _, depth) in heads {
        if depth.is_none() {
            continue;
        }
        first_outline = Some(first_outline.map_or(*unit_no, |f| f.min(*unit_no)));
        max_outline_height = max_outline_height.max(height_of(*unit_no));
    }
    let first_outline = match first_outline {
        Some(f) => f,
        None => return, // 책갈피 없음
    };
    if max_outline_height <= 0.0 {
        return;
    }
    // 2) 표지 제목 — 책갈피 아닌 제목 중 첫 책갈피 제목보다 앞 · 모든 책갈피 제목보다 확실히 큼
    let mut is_cover: Vec<bool> = Vec::with_capacity(heads.len());
    let mut cover_heights: Vec<f64> = vec![];
    for (unit_no, _, depth) in heads {
        let height = height_of(*unit_no);
        let cover = depth.is_none() && *unit_no < first_outline && height > max_outline_height * STYLE_BIG;
        if cover {
            cover_heights.push(height);
        }
        is_cover.push(cover);
    }
    if cover_heights.is_empty() {
        return;
    }
    // 3) 가장 큰 표지 제목 높이
    let top_height = cover_heights.iter().copied().fold(0.0, f64::max);
    // 4) 가장 큰 묶음(5% 안)은 1, 작은 표지 글은 2, 나머지는 한 단 내림
    for (k, (unit_no, _, _)) in heads.iter().enumerate() {
        if is_cover[k] {
            let height = height_of(*unit_no);
            let is_top = height * STYLE_BIG >= top_height;
            levels[k] = if is_top { 1 } else { 2 };
        } else {
            levels[k] += 1;
        }
    }
}

const TAG_SHARE_MIN: f64 = 0.8; // 표시를 가진 제목 비율 하한
fn apply_tag_levels(lines: &[LineIn], units: &[Unit], heads: &[(usize, Option<i64>, Option<i64>)], levels: &mut [i64]) {
    // 1) 책갈피로 정한 제목이 있으면 그대로
    let has_outline = heads.iter().any(|(_, _, depth)| depth.is_some());
    if has_outline || heads.is_empty() {
        return;
    }
    // 2) 제목마다 표시 단계
    let mut tags: Vec<Option<u8>> = Vec::with_capacity(heads.len());
    for (unit_no, _, _) in heads {
        let first = &lines[units[*unit_no].lines[0]];
        let tag = match &first.style {
            Some(style) => style.tag_level,
            None => None,
        };
        tags.push(tag);
    }
    // 3) 믿을 만한지 — 비율 · 단계 수
    let tagged = tags.iter().filter(|t| t.is_some()).count();
    let mut distinct: Vec<u8> = tags.iter().flatten().copied().collect();
    distinct.sort_unstable();
    distinct.dedup();
    let share_ok = tagged as f64 >= heads.len() as f64 * TAG_SHARE_MIN;
    if !share_ok || distinct.len() < 2 {
        return;
    }
    // 4) 표시 단계 → 1부터 다시 번호
    for (k, tag) in tags.iter().enumerate() {
        if let Some(t) = tag {
            let rank = distinct.iter().position(|x| x == t).unwrap_or(0) as i64 + 1;
            levels[k] = rank;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 시험용 줄 — 높이 · 굵기 · 위쪽 y (줄 높이 = height, 아래 = top - height)
    // [bong][2026-12-02] 줄 폭은 글 길이에 맞춘다(글자당 줄 높이의 0.9배) — 실제 문서처럼, '흩어진 줄' 규칙에 걸리지 않게
    fn line(page: i64, idx: usize, text: &str, height: f32, bold: bool, top: f32) -> LineIn {
        let n = text.chars().filter(|c| !c.is_whitespace()).count() as f32;
        let x1 = (50.0 + n * height * 0.9).min(545.0);
        let style = LineStyle { height, bold: Some(bold), font: if bold { 2 } else { 1 }, x0: 50.0, x1, top, bottom: top - height, tag_level: None };
        LineIn { page, idx, text: text.to_string(), style: Some(style), skip: false }
    }

    // 본문 줄 여러 개(11pt, 보통) — 본문 스타일을 배우게
    fn body_lines(page: i64, from: usize, count: usize, top: f32) -> Vec<LineIn> {
        let mut out = vec![];
        for k in 0..count {
            let text = "자가학습 기반 솔루션의 전방산업은 의료 제조 금융 자율주행 서비스 등 기술이 활용되는 모든 산업분야가 될 수 있음";
            out.push(line(page, from + k, text, 11.0, false, top - k as f32 * 16.0));
        }
        out
    }

    // 번호 사다리 — 각 단의 순위
    // [bong][2026-12-02] 번호가 그림인 제목 — 책갈피 번호를 떼고 그 쪽에서만 맞춘다
    #[test]
    fn outline_matches_without_drawn_number() {
        let outline = vec![
            OutlineItem { title: "1. Introduction".into(), depth: 0, page: 1 },
            OutlineItem { title: "1.1. Purpose".into(), depth: 1, page: 1 },
            OutlineItem { title: "1.2. Scope".into(), depth: 1, page: 2 },
        ];
        let map = outline_plain_lookup(&outline);
        assert_eq!(map.get(&(1, "Purpose".to_string())), Some(&1));
        assert_eq!(map.get(&(1, "Scope".to_string())), None); // 다른 쪽이면 안 맞춤
        assert_eq!(map.get(&(2, "Scope".to_string())), Some(&1));
    }

    // [bong][2026-12-02] 첫 책갈피 제목보다 앞의 큰 표지 제목은 1, 책갈피 제목은 한 단 내림, 뒤의 큰 글은 표지 아님
    #[test]
    fn cover_title_above_outline() {
        let lines = vec![
            line(1, 0, "Cover Title Of The Report", 20.0, true, 700.0),
            line(2, 0, "Introduction", 9.0, true, 700.0),
            line(3, 0, "Huge Chart Number", 30.0, true, 700.0),
        ];
        let units = vec![
            Unit { lines: vec![0], text: lines[0].text.clone() },
            Unit { lines: vec![1], text: lines[1].text.clone() },
            Unit { lines: vec![2], text: lines[2].text.clone() },
        ];
        let heads = vec![(0, None, None), (1, None, Some(0)), (2, None, None)];
        let mut levels = vec![4, 1, 4];
        apply_cover_levels(&lines, &units, &heads, &mut levels);
        assert_eq!(levels, vec![1, 2, 5]);
    }

    // [bong][2026-12-02] 이름 꼴 줄이 3줄 이상 쌓이면 이름 목록, 혼자 있는 이름 꼴 제목은 아님
    #[test]
    fn name_list_on_cover() {
        assert!(is_name_like("Jim McCarthy"));
        assert!(is_name_like("Jim McCarthy*"));
        assert!(is_name_like("Ludwig van Beethoven"));
        assert!(!is_name_like("Purpose"));
        assert!(!is_name_like("Overview of the Cybersecurity Framework"));
        let cover = vec![
            line(1, 0, "Jim McCarthy", 12.0, false, 700.0),
            line(1, 1, "Nakia Grayson", 12.0, false, 684.0),
            line(1, 2, "Karen Quigg", 12.0, false, 668.0),
        ];
        let unit = Unit { lines: vec![2], text: "Karen Quigg".to_string() };
        assert!(in_name_list(&cover, &unit));
        let alone = vec![line(1, 0, "Intended Use", 12.0, true, 700.0), line(1, 1, "The profile is intended for a general audience.", 10.0, false, 684.0)];
        let unit = Unit { lines: vec![0], text: "Intended Use".to_string() };
        assert!(!in_name_list(&alone, &unit));
    }

    // [bong][2026-12-02] 바로 아래 이메일에 이름 · 소속 낱말이 있으면 저자 줄, 제목 낱말이 없으면(연락처 제목) 아님
    #[test]
    fn author_line_by_email_below() {
        let author = vec![line(1, 0, "Illia Polosukhin", 10.0, true, 700.0), line(1, 1, "illia.polosukhin@gmail.com", 10.0, false, 688.0)];
        let unit = Unit { lines: vec![0], text: "Illia Polosukhin".to_string() };
        assert!(is_author_line(&author, &unit));
        let contact = vec![line(1, 0, "Contact Us", 10.0, true, 700.0), line(1, 1, "info@agency.gov", 10.0, false, 688.0)];
        let unit = Unit { lines: vec![0], text: "Contact Us".to_string() };
        assert!(!is_author_line(&contact, &unit));
    }

    // [bong][2026-12-02] 여러 단 번호는 단이 늘수록 열쇠가 커진다(더 깊은 수준)
    #[test]
    fn ladder_key_deeper_numbers() {
        assert_eq!(ladder_key("3.3 Position-wise Feed-Forward Networks", 3), 30);
        assert_eq!(ladder_key("3.2.3 Applications of Attention", 3), 31);
        assert_eq!(ladder_key("4.3.2.1 Detail", 3), 32);
        assert_eq!(ladder_key("2-1 시장", 3), 30);
        assert_eq!(ladder_key("1. 개요", 2), 20);
    }

    #[test]
    fn ladder_ranks() {
        assert_eq!(ladder_rank("Ⅱ. 조사 결과"), Some(1));
        assert_eq!(ladder_rank("1. 개요"), Some(2));
        assert_eq!(ladder_rank("06 추정 및 표본오차"), Some(2));
        assert_eq!(ladder_rank("2-1 시장 규모"), Some(3));
        assert_eq!(ladder_rank("4.3.2 Alignment Tuning"), Some(3));
        assert_eq!(ladder_rank("5 Conclusion"), Some(2));
        assert_eq!(ladder_rank("314 Yarrow"), None);
        assert_eq!(ladder_rank("CHAPTER 7."), Some(1));
        assert_eq!(ladder_rank("가. 시장 분석"), Some(4));
        assert_eq!(ladder_rank("1) 정의"), Some(5));
        assert_eq!(ladder_rank("(2) 생태계 기술동향"), Some(7));
        assert_eq!(ladder_rank("① 요소기술 도출"), Some(9));
        assert_eq!(ladder_rank("◎ 시장전망 및 제품 동향"), Some(10));
        assert_eq!(ladder_rank("2023년 평균 채용"), None);
        assert_eq!(ladder_rank("1.5배 늘었다"), None);
    }

    // 캡션 꼴
    #[test]
    fn caption_patterns() {
        assert!(is_caption("[ 세계 AI 시장규모 및 전망 ]"));
        assert!(is_caption("표 3-4-1 해외 진출 시 애로사항"));
        assert!(is_caption("그림 4-2 전자문서산업 채용(예정) 현황 (Base : 전체)"));
        assert!(is_caption("(단위 : 억 원, %)"));
        assert!(is_caption("(Base : 전체, N=2,900, 단위 : 명)"));
        assert!(is_caption("* 출처: 자체작성"));
        assert!(is_caption("*출처: MARKETSANDMARKETS, 2022"));
        assert!(!is_caption("표준화 동향을 살펴보면"));
        assert!(!is_caption("(1) 세계시장"));
        assert!(!is_caption("[:STATe]"));     // SCPI 문법 표기
        assert!(!is_caption("<deviceName>"));
        assert!(!is_caption("표 5-2-1 전자문서사업 영위 시 주요 애로사항 ··········· 88")); // 표 목차 줄
        assert!(!is_caption("Table 1-2 Command Syntax . . . . . . . . . 35"));            // 띄운 점선 목차 줄
    }

    // 굵고 큰 번호 제목은 제목, 본문 문장은 아님, 수준은 사다리 순서
    #[test]
    fn numbered_bold_headings_get_ladder_levels() {
        let mut lines = vec![line(1, 0, "나. 범위 및 분류", 13.0, true, 760.0)];
        lines.push(line(1, 1, "(1) 가치사슬", 12.0, true, 730.0));
        lines.extend(body_lines(1, 2, 8, 700.0));
        lines.push(line(1, 10, "(2) 용도별 분류", 12.0, true, 560.0));
        lines.extend(body_lines(1, 11, 8, 530.0));
        let plan = plan(&lines, &[]);
        assert_eq!(plan.roles.get(&(1, 0)), Some(&Role::Heading(1)));
        assert_eq!(plan.roles.get(&(1, 1)), Some(&Role::Heading(2)));
        assert_eq!(plan.roles.get(&(1, 10)), Some(&Role::Heading(2)));
        assert_eq!(plan.roles.get(&(1, 2)), None);
    }

    // 일러두기 문장(번호 + 문장 끝 + 긴 줄)은 제목이 아니다
    #[test]
    fn numbered_sentence_is_not_heading() {
        let mut lines = body_lines(1, 0, 8, 760.0);
        lines.push(line(1, 8, "1. 본 보고서의 내용을 인용할 때는 반드시 출처를 밝혀야 합니다.", 11.0, false, 600.0));
        lines.push(line(1, 9, "2. 조사 결과값은 반올림한 값임.", 11.0, false, 584.0));
        let plan = plan(&lines, &[]);
        assert!(plan.roles.get(&(1, 8)).is_none());
        assert!(plan.roles.get(&(1, 9)).is_none());
    }

    // 굵은 글머리 항목(사설 영역 기호 · •)은 제목이 아니다
    #[test]
    fn bold_bullet_is_not_heading() {
        let mut lines = body_lines(1, 0, 8, 760.0);
        lines.push(line(1, 8, "\u{f03da} KT", 12.0, true, 600.0));
        lines.push(line(1, 9, "• 주요 기업 현황", 12.0, true, 580.0));
        let plan = plan(&lines, &[]);
        assert!(plan.roles.is_empty());
    }

    // 캡션 줄은 caption, 두 줄로 꺾인 출처는 한 덩어리
    #[test]
    fn caption_lines_and_wrapped_source() {
        let mut lines = body_lines(1, 0, 8, 760.0);
        lines.push(line(1, 8, "[ 세계 AI 시장규모 및 전망 ]", 10.0, true, 600.0));
        lines.push(line(1, 9, "* 출처: Cyber Security Market Size 2022-2030 (RESEARCH AND", 9.0, false, 400.0));
        lines.push(line(1, 10, "MARKETS, 2022) 자료를 재구성", 9.0, false, 389.0));
        let plan = plan(&lines, &[]);
        assert_eq!(plan.roles.get(&(1, 8)), Some(&Role::Caption));
        assert_eq!(plan.roles.get(&(1, 9)), Some(&Role::Caption));
        assert!(plan.absorbed.contains(&(1, 10)));
        assert!(plan.texts[&(1, 9)].ends_with("자료를 재구성"));
    }

    // 표지 제목이 두 줄로 쪼개져 있으면 한 제목으로, 번호 제목보다 크면 수준 1
    #[test]
    fn multi_line_cover_title_merges() {
        let mut lines = vec![line(1, 0, "AI 기반", 24.0, true, 700.0), line(1, 1, "교육서비스", 24.0, true, 672.0)];
        lines.push(line(2, 0, "1. 개요", 14.0, true, 760.0));
        lines.extend(body_lines(2, 1, 8, 730.0));
        lines.push(line(2, 9, "2. 동향", 14.0, true, 590.0));
        lines.extend(body_lines(2, 10, 8, 560.0));
        let plan = plan(&lines, &[]);
        assert_eq!(plan.roles.get(&(1, 0)), Some(&Role::Heading(1)));
        assert_eq!(plan.texts[&(1, 0)], "AI 기반 교육서비스");
        assert!(plan.absorbed.contains(&(1, 1)));
        assert_eq!(plan.roles.get(&(2, 0)), Some(&Role::Heading(2)));
    }

    // 책갈피가 3개 이상이면 책갈피 제목을 그 깊이로
    #[test]
    fn outline_first() {
        let mut lines = vec![line(1, 0, "개요", 11.0, false, 760.0)];
        lines.extend(body_lines(1, 1, 8, 740.0));
        lines.push(line(1, 9, "배경", 11.0, false, 600.0));
        let outline = vec![
            OutlineItem { title: "개요".into(), depth: 0, page: 1 },
            OutlineItem { title: "배경".into(), depth: 1, page: 1 },
            OutlineItem { title: "결론".into(), depth: 0, page: 2 },
        ];
        let plan = plan(&lines, &outline);
        assert_eq!(plan.roles.get(&(1, 0)), Some(&Role::Heading(1)));
        assert_eq!(plan.roles.get(&(1, 9)), Some(&Role::Heading(2)));
    }

    // [bong][2026-12-02] 같은 첫 낱말로 여러 번 시작하는 굵은 줄(정의표 칸 이름)은 제목이 아니다
    #[test]
    fn repeated_label_rows_are_not_headings() {
        let mut lines = vec![];
        let mut top = 760.0;
        for k in 0..10 {
            lines.extend(body_lines(k + 1, 0, 6, 760.0));
            lines.push(line(k + 1, 6, &format!("Key Entry Option {}", k), 12.0, true, 600.0));
            top -= 1.0;
        }
        let plan = plan(&lines, &[]);
        assert!(plan.roles.is_empty());
        let _ = top;
    }

    // [bong][2026-12-02] 번호 제목이 없는 문서는 번호 없는 제목을 높이 순으로 단을 나눈다
    #[test]
    fn unnumbered_levels_follow_height() {
        let mut lines = vec![line(1, 0, "Overview", 16.0, true, 760.0)];
        lines.extend(body_lines(1, 1, 6, 730.0));
        lines.push(line(1, 7, "Command Syntax", 12.0, true, 600.0));
        lines.extend(body_lines(1, 8, 6, 570.0));
        lines.push(line(2, 0, "Details", 12.0, true, 760.0));
        lines.extend(body_lines(2, 1, 6, 730.0));
        let plan = plan(&lines, &[]);
        assert_eq!(plan.roles.get(&(1, 0)), Some(&Role::Heading(1)));
        assert_eq!(plan.roles.get(&(1, 7)), Some(&Role::Heading(2)));
        assert_eq!(plan.roles.get(&(2, 0)), Some(&Role::Heading(2)));
    }

    // [bong][2026-12-02] 줄 안 문장 경계 · 수식 줄 · 낱말 판정
    #[test]
    fn sentence_inside_and_formula_lines() {
        assert!(SENTENCE_INSIDE.is_match("Ablation on the training datasets. We ablate"));
        assert!(!SENTENCE_INSIDE.is_match("◎ HEWLEFT-PACKARD DEVELOPMENT COMPANY. LP."));
        assert!(!SENTENCE_INSIDE.is_match("Print vs. Digital"));
        assert!(!has_word("f(x + h) − f(x)"));
        assert!(has_word("4 Results"));
        assert!(has_word("가. 정의"));
    }

    // [bong][2026-12-02] 좌우로 흩어진 줄(머리말)은 제목이 아니다
    #[test]
    fn sparse_header_line_is_not_heading() {
        let mut lines = vec![LineIn { page: 1, idx: 0, text: "MOHAVE COLLEGE BIO181".into(),
            style: Some(LineStyle { height: 10.0, bold: Some(true), font: 2, x0: 80.0, x1: 539.0, top: 760.0, bottom: 750.0, tag_level: None }), skip: false }];
        lines.extend(body_lines(1, 1, 8, 700.0));
        let plan = plan(&lines, &[]);
        assert!(plan.roles.get(&(1, 0)).is_none());
    }
}
