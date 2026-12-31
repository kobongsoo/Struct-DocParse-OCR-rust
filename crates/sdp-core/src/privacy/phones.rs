//------------------------------------------------------------------
// 가리지 않을 전화번호 고르기 — 기관 대표번호 예외 (SDP-003)
//=> 규정에 적힌 신고 · 문의 번호까지 가리면 "어디로 신고해?"에 답할 수 없다. 번호마다 이 순서로 본다.
//    1) 휴대전화                                  → 늘 가린다
//    2) 부른 쪽이 준 남길 번호                    → 남긴다
//    3) 같은 문장 · 행 · 머리글에 사람 이름표     → 가린다
//    4) 15xx · 16xx · 18xx, 대표 · 민원 · 콜센터 · 고객센터 이름표 → 남긴다
//    5) 그 밖(부서만 적힌 유선 번호)              → 가린다
//------------------------------------------------------------------

use once_cell::sync::Lazy;
use regex::Regex;

use super::names;

// 기관 이름표 — `대표` 는 사람 직함(`대표 홍길동`)일 수 있어 전화 · 번호가 붙거나 바로 뒤가 번호일 때만
static ORG_LABEL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"대\s*표\s*(?:전\s*화|번\s*호|연\s*락\s*처|팩\s*스|(?i:tel|fax)|☎)|대\s*표\s*[:：(（☎]?\s*$|민\s*원|콜\s*센\s*터|고\s*객\s*센\s*터").unwrap()
});

//------------------------------------------------------------------
// 번호 둘레의 글
// -필드: sentence = 번호가 든 문장(표면 같은 행의 글)
// -필드: before   = 같은 문장에서 번호 바로 앞까지
// -필드: header   = 표의 같은 열 머리글(없으면 빈 글)
// -필드: headers  = 표의 머리글 행 전체(없으면 빈 글)
//------------------------------------------------------------------
#[derive(Default)]
pub struct Around<'a> {
    pub sentence: &'a str,
    pub before: &'a str,
    pub header: &'a str,
    pub headers: &'a str,
}

//------------------------------------------------------------------
// 남길 번호인지
//
// -in: number      = 찾은 번호 글(`02-1234-5000`)
// -in: around      = 둘레의 글
// -in: keep_phones = 부른 쪽이 준 남길 번호(digits 로 다듬은 것)
//------------------------------------------------------------------
pub fn is_kept(number: &str, around: &Around, keep_phones: &[String]) -> bool {
    let digits = digits(number);
    let is_mobile = digits.len() >= 10 && digits.starts_with("01");
    if is_mobile {
        return false;
    }
    if keep_phones.contains(&digits) {
        return true;
    }
    let is_personal = names::has_person_label(around.sentence) || names::has_person_label(around.headers);
    if is_personal {
        return false;
    }
    let has_org_label = ORG_LABEL.is_match(around.sentence) || ORG_LABEL.is_match(around.before) || ORG_LABEL.is_match(around.header);
    is_nationwide(&digits) || has_org_label
}

// 15xx · 16xx · 18xx 전국 대표번호인지
pub fn is_nationwide(digits: &str) -> bool {
    digits.len() == 8 && ["15", "16", "18"].iter().any(|head| digits.starts_with(head))
}

//------------------------------------------------------------------
// 번호의 숫자만 — 띄어쓰기 · 줄표가 달라도 같은 번호로. `+82-2-…` 는 `02…` 로
//------------------------------------------------------------------
pub fn digits(number: &str) -> String {
    let only: String = number.chars().filter(|c| c.is_ascii_digit()).collect();
    if number.trim_start().starts_with('+') {
        if let Some(local) = only.strip_prefix("82") {
            return format!("0{}", local.trim_start_matches('0'));
        }
    }
    only
}

//------------------------------------------------------------------
// 자리가 든 문장의 범위 — 줄바꿈 또는 `다. ` 같은 문장 끝에서 나눈다
//=> `02.1234.5678` 의 점에서 끊기지 않게, 한글 뒤의 마침표 + 빈칸만 문장 끝으로 본다
//
// -in: text · at = 글과 번호의 시작 자리
//------------------------------------------------------------------
pub fn sentence_range(text: &str, at: usize) -> (usize, usize) {
    static SENTENCE_END: Lazy<Regex> = Lazy::new(|| Regex::new(r"[\r\n]|[가-힣][.?!]\s").unwrap());
    let mut start = 0usize;
    // 앞쪽은 가까운 데만 본다(평문 문서는 글 전체가 한 조각이라 처음부터 훑으면 느리다)
    const WINDOW: usize = 600;
    let mut from = at.saturating_sub(WINDOW);
    while !text.is_char_boundary(from) {
        from -= 1;
    }
    for found in SENTENCE_END.find_iter(&text[from..at]) {
        start = from + found.end();
    }
    if start == 0 {
        start = from;
    }
    let mut to = (at + WINDOW).min(text.len());
    while !text.is_char_boundary(to) {
        to += 1;
    }
    let end = SENTENCE_END.find(&text[at..to]).map(|m| at + m.start()).unwrap_or(to);
    (start, end)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 문장 하나에서 번호를 남기는지
    fn kept(text: &str, number: &str, keep: &[String]) -> bool {
        let at = text.find(number).unwrap();
        let (start, end) = sentence_range(text, at);
        is_kept(number, &Around { sentence: &text[start..end], before: &text[start..at], ..Default::default() }, keep)
    }

    #[test]
    fn office_numbers_stay_and_personal_numbers_go() {
        for (text, number, expected) in [
            ("대표전화 02-1234-5678", "02-1234-5678", true),
            ("콜센터 1588-0000", "1588-0000", true),
            ("문의: 1899-0000", "1899-0000", true),
            ("민원실 전화 031-123-4567", "031-123-4567", true),
            ("대표: 02-1234-5678", "02-1234-5678", true),
            ("담당자 홍길동 02-1234-5679", "02-1234-5679", false),
            ("대표 홍길동 010-1234-5678", "010-1234-5678", false),
            ("대표 홍길동 02-1234-5679", "02-1234-5679", false),
            ("대표전화 010-1234-5678", "010-1234-5678", false),
            ("총무부 02-1234-5678", "02-1234-5678", false), // 정하기 전 기본 = 가림
            ("민원은 온라인으로 받는다. 총무부 02-1234-5678", "02-1234-5678", false), // 앞 문장의 이름표는 보지 않는다
        ] {
            assert_eq!(kept(text, number, &[]), expected, "{}", text);
        }
    }

    #[test]
    fn caller_list_ignores_spaces_and_dashes() {
        let keep = vec![digits("02-1234-5000")];
        assert!(kept("총무부 02) 1234 5000", "02) 1234 5000", &keep));
        assert!(kept("총무부 +82-2-1234-5000", "+82-2-1234-5000", &keep));
        assert!(!kept("총무부 02-1234-5001", "02-1234-5001", &keep));
    }
}
