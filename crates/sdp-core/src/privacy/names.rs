//------------------------------------------------------------------
// 이름표 옆의 실명 찾기 (SDP-003)
//=> MoAI-pii 는 사람 이름을 찾지 않는다. 사전만으로 찾으면 보통 낱말까지 가리므로,
//   `작성자` · `담당자` 같은 이름표 바로 뒤(문장) · 오른쪽 칸 · 아래 칸에 있을 때만 이름으로 본다.
//    1) 문장: `담당자: 홍길동 과장` · `담당자(홍길동, 010-…)` · `작성자 총무팀 홍길동`
//    2) 표  : 결재란의 이름표 칸 → 오른쪽 칸 · 아래 칸들
//   이름의 조건 = 성씨로 시작하는 한글 2~4자, 직급 · 부서 · 보통 낱말이 아님
//------------------------------------------------------------------

use std::collections::HashSet;

use once_cell::sync::Lazy;
use regex::Regex;

// 사람 이름표 — `담 당 자` 처럼 띄어 쓴 것도
const LABEL_PATTERN: &str = concat!(
    r"(?:작\s*성\s*자|기\s*안\s*자|입\s*안\s*자|검\s*토\s*자|결\s*재\s*자|승\s*인\s*자|담\s*당\s*자|협\s*조\s*자",
    r"|확\s*인\s*자|책\s*임\s*자|처\s*리\s*자|접\s*수\s*자|신\s*청\s*자|신\s*고\s*자|발\s*신\s*자|제\s*출\s*자",
    r"|성\s*명|이\s*름)",
);
// 문장 속 이름표 + 사이 글자 — `담당자:` · `담당자명 :` · `담당자(정):` · `[담당자]` · 빈칸 · 조사(`담당자는 홍길동 과장이며`)
static LABEL_IN_TEXT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&format!(r"{LABEL_PATTERN}(?:\s*(?:성\s*명|이\s*름)|명)?(?:\s*[(（][정부주][)）])?(?P<gap>[ \t\u{{a0}}]*[:：(（=·\-–|\]】][ \t\u{{a0}}]*|[ \t\u{{a0}}]+|(?:는|은|로|인|가|이)[ \t]+)")).unwrap()
});
// `담당: 홍길동` — `담당` 은 흔한 말이라 쌍점 · 괄호가 있을 때만. `재검토(이때` 가 걸리지 않게 나머지는 낱말 머리에서만.
// `보고자` 는 `살펴보고자 하였다` 가 훨씬 흔해 여기에 둔다
static LABEL_SHORT: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?:담당|(?:^|[^가-힣])(?:작성|기안|검토|승인|결재|보고자))(?P<gap>[ \t]*[:：(（][ \t]*)").unwrap());
// 칸 전체가 이름표인 것
static LABEL_CELL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&format!(r"^\s*[가-힣]{{0,6}}{LABEL_PATTERN}\s*(?:성\s*명|이\s*름|명)?\s*(?:[(（][^()（）]{{0,8}}[)）])?\s*[:：]?\s*$")).unwrap()
});
// 이름표가 있기만 하면 되는 곳(전화번호 예외 판단)
static LABEL_ANYWHERE: Lazy<Regex> = Lazy::new(|| Regex::new(LABEL_PATTERN).unwrap());
// 띄어 쓴 이름 `홍 길 동`
static SPACED_NAME: Lazy<Regex> = Lazy::new(|| Regex::new(r"^([가-힣]) {1,2}([가-힣]) {1,2}([가-힣])(?:[^가-힣]|$)").unwrap());
// 이름과 이름 사이
static NAME_SEPARATOR: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\s*(?:[,，、/·ㆍ]|및|에서|과|와)\s*").unwrap());

const SURNAMES: &str = concat!(
    "김이박최정강조윤장임한오서신권황안송류유전홍고문양손배백허남심노하곽성차주우구라진민나지엄채원천방공현함변염여추도소",
    "석선설마길연위표명기반왕금옥육인맹제모탁국어은편용예봉경부복태목형피두빈호범좌팽승갈견당단감음간묵빙",
);
const COMPOUND_SURNAMES: &[&str] = &["남궁", "황보", "제갈", "사공", "선우", "서문", "독고", "동방"];

// 이름 뒤에 바로 붙거나 이름 앞에 오는 직급 — 긴 것부터 본다
const TITLES: &[&str] = &[
    "행정주사", "감사역", "연구관", "수석", "책임", "선임", "기사", "연구위원", "선임연구원", "책임연구원", "연구원", "사무관", "주무관", "서기관", "대표이사", "부사장", "위원장", "본부장", "센터장", "지사장", "담당관",
    "사원", "주임", "대리", "과장", "차장", "부장", "팀장", "실장", "국장", "처장", "소장", "원장", "이사", "상무", "전무", "사장", "회장", "감사",
    "계장", "반장", "파트장", "위원", "교수", "박사", "변호사", "선생님", "선생", "서기", "주사", "대표", "직원", "님", "씨",
];
// 이름 끝에 붙는 조사 — 긴 것부터
const PARTICLES: &[&str] = &["입니다", "이다", "에게서", "에게", "에서", "께서", "에", "으로", "이며", "이고", "은", "는", "이", "가", "을", "를", "의", "과", "와", "께", "로", "도", "인"];
// 부서 이름의 끝
const DEPARTMENT_ENDS: &[&str] = &["본부", "센터", "지사", "사업소", "사업단", "위원회", "팀", "부", "처", "실", "과", "국", "단", "소", "반", "청", "원", "관", "계"];
// 부서 이름의 앞 — `경영지원` · `전산` … (끝 글자만으로 가르면 `김은실` 같은 이름을 놓친다)
const DEPARTMENT_STEMS: &[&str] = &[
    "기획", "전산", "정보", "안전", "지원", "인사", "연구", "경영", "교육", "홍보", "사업", "민원", "시설", "재무", "회계", "총무", "운영", "관리", "감사", "법무",
    "예산", "계약", "구매", "기술", "개발", "영업", "보안", "행정", "정책", "조사", "평가", "품질", "고객", "복지", "환경", "건설", "설계", "공사", "자산", "전략",
    "혁신", "노무", "기록", "서무", "심사", "국제", "대외", "협력", "공무", "주거", "도시", "지역", "디지털", "데이터", "사무", "보호", "주무", "소관", "해당", "담당", "관련", "상담",
];
// 이름표 뒤에 오지만 이름이 아닌 말 — 성씨로 시작하는 2~4자 낱말
const NOT_NAMES: &[&str] = &[
    // 서식의 항목 이름
    "성명", "이름", "연락처", "전화", "전화번호", "주소", "이메일", "메일", "서명", "소속", "직급", "직위", "직책", "부서", "부서명", "생년월일", "주민번호", "주민등록번호",
    "사번", "사유", "사항", "구분", "비고", "내용", "의견", "일자", "일시", "기간", "기한", "기관", "기관명", "금액", "합계", "번호", "유형", "제목", "제출", "제출일", "제출처",
    "승인", "승인일", "기안", "기안일", "검토", "결재", "접수", "접수일", "신청", "신청일", "신고", "신고일", "신청서", "신고서", "인적사항", "유의사항", "주의사항", "조치사항",
    "조치", "조치일", "조사", "조회", "주관", "주기", "주의", "주체", "현황", "상태", "상호", "명칭", "명단", "목록", "목적", "표시", "표지", "서식", "양식", "공란", "생략",
    // 뒤에 이어지는 말
    "지정", "지정일", "지시", "지원", "변경", "변경일", "교육", "교체", "임명", "선임", "선정", "선택", "안내", "안전", "전결", "전체", "전원", "전자서명", "정보", "정함", "정보보호",
    "이하", "이상", "이외", "이동", "이력", "이해", "이관", "이용", "이용자", "인수", "인계", "인증", "인원", "인감", "인장", "도장", "날인", "명의", "명시", "외", "외부", "내부",
    "직접", "직무", "직원", "관리", "관련", "공무원", "공개", "공동", "공지", "공고", "기준", "기록", "기재", "기본", "기타", "각자", "가능", "가입", "강사", "강화", "경우", "경력",
    "권한", "권리", "고지", "고객", "고유", "배정", "배치", "배포", "방문", "방법", "방식", "보고", "보호", "부재", "부여", "부담", "부문", "사용", "사용자", "사전", "사후", "사진",
    "상담", "상급자", "상위", "상세", "상시", "선발", "설명", "설정", "성과", "성격", "소개", "소관", "소유", "송부", "수신", "시행", "시스템", "신규", "신분", "신분증", "신원",
    "안건", "양도", "여부", "연장", "연명", "예정", "예시", "오류", "온라인", "용도", "우선", "우편", "운영", "원본", "원칙", "위임", "위원", "위촉", "위치", "유무", "유지", "유선",
    "육성", "은행", "은행명", "의무", "임무", "임시", "자격", "장소", "장비", "전담", "전문", "전산", "전송", "조직", "조건", "종류", "주민", "주요", "주임", "지급", "지역", "지위",
    "진행", "차량", "차량번호", "책임", "처리", "천원", "최종", "추가", "추천", "통보", "통지", "편의", "평가", "표기", "피해", "하단", "한글", "한자", "해당", "해당없음", "해임", "허가",
    "현장", "협의", "협조", "확인", "환경", "회사", "후보", "홈페이지", "국적", "국가", "국민", "대리인", "대상", "대상자", "대표", "대표자", "대장", "동의", "동일", "본인", "본부",
    "당사자", "당해", "모두", "모집", "문서", "문서번호", "문의", "문의처", "민원", "민원인", "반드시", "반려", "반환", "석사", "박사", "채용", "채점", "제공", "제도", "제외", "제한",
    "미정", "미지정", "공석", "별도", "복수", "부책임자", "정책임자", "주담당자", "부담당자", "명부", "명함", "노트", "마감", "마감일", "인터뷰", "조사표", "인원수", "인구수", "연구진", "국문", "영문", "기입용", "전산에", "장애", "장애인", "진단", "유의", "감독", "감독자",
];

// 공개 문서에서 모은 흔한 낱말 — words.txt 의 머리말 참고
static COMMON_WORDS: Lazy<HashSet<&'static str>> = Lazy::new(|| {
    include_str!("words.txt").lines().filter(|line| !line.starts_with('#')).flat_map(|line| line.split_whitespace()).collect()
});

// 이름 하나 — 글 안의 바이트 자리
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NameSpan {
    pub start: usize,
    pub end: usize,
}

//------------------------------------------------------------------
// 문장에서 이름표 뒤의 이름 찾기
//
// -in: text = 문단 · 칸 · 평문 글
//
// -out: 이름 자리들(순서대로, 겹치지 않음)
//------------------------------------------------------------------
pub fn in_text(text: &str) -> Vec<NameSpan> {
    let mut spans: Vec<NameSpan> = vec![];
    for label in [&*LABEL_IN_TEXT, &*LABEL_SHORT] {
        for found in label.captures_iter(text) {
            let gap = found.name("gap").map(|m| m.as_str()).unwrap_or("");
            // 쌍점 · 괄호 = 바로 뒤가 값이라는 뜻, 조사 = 이름보다 보통 말이 올 때가 훨씬 많음
            let trust = match gap.trim() {
                "" => Trust::Space,
                "는" | "은" | "로" | "인" | "가" | "이" => Trust::Particle,
                _ => Trust::Mark,
            };
            let start = found.get(0).map(|m| m.end()).unwrap_or(0);
            // 이름은 같은 줄에서만
            let line = text[start..].split(['\n', '\r']).next().unwrap_or("");
            for span in read_names(line, trust) {
                spans.push(NameSpan { start: start + span.start, end: start + span.end });
            }
        }
    }
    spans.extend(before_label(text));
    spans.sort_by_key(|s| (s.start, s.end));
    spans.dedup();
    spans
}

//------------------------------------------------------------------
// 이름이 앞에 오는 문장 — `이진서 주임이 이 사업의 담당자이다`
//=> 이름표 뒤가 `이다 · 입니다` 인 문장에서, 바로 뒤에 직급이 붙은 이름만 고른다
//------------------------------------------------------------------
fn before_label(text: &str) -> Vec<NameSpan> {
    static LABEL_IS: Lazy<Regex> = Lazy::new(|| Regex::new(&format!(r"{LABEL_PATTERN}(?:이다|입니다|이며|임)")).unwrap());
    static WORD_PAIR: Lazy<Regex> = Lazy::new(|| Regex::new(r"([가-힣]{2,4})\s+([가-힣]{2,6})").unwrap());
    let mut spans: Vec<NameSpan> = vec![];
    for label in LABEL_IS.find_iter(text) {
        // 같은 문장 안에서만
        let head = &text[..label.start()];
        let sentence_start = head.rfind(['\n', '.', '?', '!']).map(|at| at + 1).unwrap_or(0);
        let sentence = &head[sentence_start..];
        let mut at = 0usize;
        while let Some(pair) = WORD_PAIR.captures_at(sentence, at) {
            let (Some(name), Some(title)) = (pair.get(1), pair.get(2)) else {
                break;
            };
            if is_name(name.as_str()) && TITLES.iter().any(|t| title.as_str().starts_with(t)) {
                spans.push(NameSpan { start: sentence_start + name.start(), end: sentence_start + name.end() });
            }
            at = title.start(); // 뒤 낱말이 다음 짝의 앞이 될 수 있다
        }
    }
    spans
}

// 이름표와 이름 사이가 무엇이었는지 — 뒤로 갈수록 더 많은 근거가 있어야 이름으로 본다
#[derive(Clone, Copy, PartialEq, Eq)]
enum Trust {
    Mark,     // 쌍점 · 괄호 · 표의 칸
    Space,    // 빈칸만
    Particle, // 조사 + 빈칸
}

//------------------------------------------------------------------
// 표에서 이름표 칸의 오른쪽 · 아래 칸에 있는 이름 찾기
//=> 1) 칸 전체가 이름표인 칸을 찾는다
//   2) 오른쪽으로 처음 나오는 빈칸 아닌 칸이 이름이면 고른다
//   3) 아래로 내려가며 이름인 칸을 모두 고른다. 다른 이름표를 만나면 멈춘다
//
// -in: rows = 표의 행 × 칸 글
//
// -out: (행, 칸, 칸 글 안의 자리) 목록
//------------------------------------------------------------------
pub fn in_table(rows: &[Vec<String>]) -> Vec<(usize, usize, NameSpan)> {
    let mut found: Vec<(usize, usize, NameSpan)> = vec![];
    for (row, cells) in rows.iter().enumerate() {
        for (col, cell) in cells.iter().enumerate() {
            if !is_label_cell(cell) {
                continue;
            }
            // 오른쪽 칸
            for (right_col, right_cell) in cells.iter().enumerate().skip(col + 1) {
                let word = right_cell.trim();
                add_cell(right_cell, row, right_col, &mut found);
                // `기안자 | 총무팀 | 조한결` — 빈칸 · 부서 · 직급 칸은 지나 다음 칸을 본다
                let can_pass = word.is_empty() || is_department(word) || TITLES.contains(&word);
                if !can_pass {
                    break;
                }
            }
            // 아래 칸들
            for (below, below_cells) in rows.iter().enumerate().skip(row + 1) {
                let Some(below_cell) = below_cells.get(col) else {
                    break;
                };
                if is_label_cell(below_cell) {
                    break;
                }
                add_cell(below_cell, below, col, &mut found);
            }
        }
    }
    found.sort_by_key(|(row, col, span)| (*row, *col, span.start));
    found.dedup();
    found
}

// 칸이 이름으로 시작하면 넣는다
fn add_cell(cell: &str, row: usize, col: usize, found: &mut Vec<(usize, usize, NameSpan)>) {
    if is_label_cell(cell) {
        return;
    }
    let lead = cell.len() - cell.trim_start().len();
    let one_line = cell[lead..].replace(['\n', '\r', '\t'], " ");
    for span in read_names(&one_line, Trust::Mark) {
        found.push((row, col, NameSpan { start: lead + span.start, end: lead + span.end }));
    }
}

// 칸 전체가 이름표인지
pub fn is_label_cell(cell: &str) -> bool {
    LABEL_CELL.is_match(cell)
}

// 글 어딘가에 사람 이름표가 있는지
pub fn has_person_label(text: &str) -> bool {
    LABEL_ANYWHERE.is_match(text)
}

// 칸 글이 이름인지(머리글 행인지 가릴 때 쓴다)
pub fn is_name_cell(cell: &str) -> bool {
    !read_names(cell.trim(), Trust::Mark).is_empty()
}

//------------------------------------------------------------------
// 가린 이름 — 첫 글자만 남기고 나머지를 글자 수만큼 `*` 로. 띄어 쓴 이름의 빈칸은 둔다
//------------------------------------------------------------------
pub fn masked(name: &str) -> String {
    let mut result = String::new();
    for (order, letter) in name.chars().enumerate() {
        if order == 0 || letter == ' ' {
            result.push(letter);
        } else {
            result.push('*');
        }
    }
    result
}

//------------------------------------------------------------------
// 글 맨 앞에서 이름 읽기 — `총무팀 대리 홍길동 과장, 김철수` 처럼 부서 · 직급을 건너뛰고 이름이 이어지면 모두
//
// -in: text   = 이름표 바로 뒤의 글(한 줄)
// -in: trust  = 이름표와 이 글 사이가 무엇이었는지 — 쌍점 · 칸이 아니면 is_supported 의 근거가 있을 때만 이름으로 본다
//------------------------------------------------------------------
fn read_names(text: &str, trust: Trust) -> Vec<NameSpan> {
    const MAX_SKIP: usize = 3; // 이름 앞에 건너뛸 부서 · 직급 낱말 수
    let mut spans: Vec<NameSpan> = vec![];
    let mut at = 0usize;
    let mut skipped = 0usize;
    while at < text.len() {
        let rest = &text[at..];
        // 띄어 쓴 이름
        if let Some(spaced) = SPACED_NAME.captures(rest) {
            let first = spaced.get(1).map(|m| m.as_str()).unwrap_or("");
            let end = spaced.get(3).map(|m| m.end()).unwrap_or(0);
            let compact: String = rest[..end].chars().filter(|c| *c != ' ').collect();
            let is_family = is_surname(first) || COMPOUND_SURNAMES.iter().any(|s| compact.starts_with(s));
            if is_family && !is_ordinary(&compact) && !is_spaced_phrase(&rest[end..]) {
                spans.push(NameSpan { start: at, end: at + end });
                at += end;
                match NAME_SEPARATOR.find(&text[at..]) {
                    Some(mark) => at += mark.end(),
                    None => break,
                }
                continue;
            }
        }
        // 한글 낱말 하나
        let word_len: usize = rest.chars().take_while(|c| ('가'..='힣').contains(c)).map(|c| c.len_utf8()).sum();
        if word_len == 0 {
            break;
        }
        let word = &rest[..word_len];
        let after = &rest[word_len..];
        if let Some(name_len) = name_in_word(word) {
            if trust == Trust::Mark || is_supported(word, name_len, after, trust) {
                spans.push(NameSpan { start: at, end: at + name_len });
                // 직급을 지나 다음 이름으로 — `홍길동 과장, 김철수 대리`
                at += word_len;
                let mut tail = text[at..].trim_start();
                for title in TITLES {
                    if let Some(rest_of_title) = tail.strip_prefix(title) {
                        tail = rest_of_title;
                        break;
                    }
                }
                at = text.len() - tail.len();
                if word.ends_with(['과', '와']) && name_len < word_len {
                    continue; // `홍길동과 김철수` — 조사가 이음말이다
                }
                match NAME_SEPARATOR.find(&text[at..]) {
                    Some(mark) => at += mark.end(),
                    None => break,
                }
                continue;
            }
            break;
        }
        // 이름이 아니면 부서 · 직급일 때만 건너뛴다
        let gap: usize = after.chars().take_while(|c| matches!(*c, ' ' | '\u{a0}' | '/')).map(|c| c.len_utf8()).sum();
        let can_skip = (is_department(word) || TITLES.contains(&word)) && gap > 0 && skipped < MAX_SKIP;
        if !can_skip {
            break;
        }
        skipped += 1;
        at += word_len + gap;
    }
    spans
}

//------------------------------------------------------------------
// 빈칸으로만 이어진 자리(`담당자 홍길동 …`)에서 이름으로 볼 근거가 있는지
//=> 두 글자는 보통 낱말일 수 있어 뒤에 직급 · 번호 · 괄호 · 줄 끝이 있을 때만 이름으로 본다
//------------------------------------------------------------------
fn is_supported(word: &str, name_len: usize, after: &str, trust: Trust) -> bool {
    let name_letters = word[..name_len].chars().count();
    if trust == Trust::Particle {
        // `담당자는 신속히 처리한다` 를 피하려고 직급 · `이다` · 쉼표가 바로 뒤에 있을 때만
        let tail = &word[name_len..];
        let has_copula = ["이다", "입니다", "이며", "이고", "으로", "로"].contains(&tail);
        let next = after.trim_start();
        let has_title = TITLES.iter().any(|title| next.starts_with(title) || tail.starts_with(title));
        return name_letters >= 3 && (has_copula || has_title || (tail.is_empty() && next.starts_with([',', '(', '（'])));
    }
    if name_letters >= 3 {
        // `담당자 지정은 부서장이` — 보통 낱말 + 조사가 세 글자 이름처럼 보이는 것
        let is_word_and_particle = PARTICLES.iter().filter_map(|p| word[..name_len].strip_suffix(p)).any(|head| NOT_NAMES.contains(&head));
        return !is_word_and_particle;
    }
    if name_len < word.len() {
        return false; // 두 글자 + 조사 = `담당자 지정은`
    }
    let next = after.trim_start();
    let has_title = TITLES.iter().any(|title| next.starts_with(title));
    let ends_or_mark = next.is_empty() || next.starts_with(['(', '（', ',', '/', '0', '☎']);
    has_title || ends_or_mark
}

//------------------------------------------------------------------
// 낱말 앞쪽의 이름 길이(바이트) — `홍길동` · `홍길동과장` · `홍길동은` · `남궁민수에게`
//
// -out: None = 이름이 아님
//------------------------------------------------------------------
fn name_in_word(word: &str) -> Option<usize> {
    if is_name(word) {
        // `홍길동은` 이 네 글자 이름으로 보이는 일은 없다(한 글자 성은 세 글자까지). `김철은` 은 이름으로 본다
        return Some(word.len());
    }
    for tail in TITLES.iter().chain(PARTICLES) {
        if let Some(head) = word.strip_suffix(tail) {
            if is_name(head) {
                return Some(head.len());
            }
            if is_ordinary(head) {
                return None; // `기관으로` = 기관 + 으로. 짧은 조사(`로`)로 다시 떼어 `기관으` 를 이름으로 보지 않게
            }
            // `홍길동과장은` — 직급 뒤의 조사
            for title in TITLES {
                if let Some(name) = head.strip_suffix(title) {
                    if is_name(name) {
                        return Some(name.len());
                    }
                }
            }
        }
    }
    None
}

// 글 전체가 이름인지 — 한 글자 성 + 1~2자, 두 글자 성 + 1~2자
fn is_name(word: &str) -> bool {
    let letters: Vec<char> = word.chars().collect();
    let is_compound = letters.len() >= 3 && COMPOUND_SURNAMES.iter().any(|s| word.starts_with(s));
    let is_single = (2..=3).contains(&letters.len()) && is_surname(&letters[..1].iter().collect::<String>());
    let has_shape = (is_compound && letters.len() <= 4) || is_single;
    has_shape && !is_ordinary(word)
}

// 이름이 아닌 말인지 — 보통 낱말 · 직급(`사장이`) · 부서 · 다른 이름표
fn is_ordinary(word: &str) -> bool {
    let is_title = TITLES.contains(&word) || PARTICLES.iter().filter_map(|p| word.strip_suffix(p)).any(|head| TITLES.contains(&head));
    NOT_NAMES.contains(&word) || COMMON_WORDS.contains(word) || is_title || is_department(word) || is_label_cell(word)
}

//------------------------------------------------------------------
// 띄어 쓴 세 글자 뒤에도 한 글자씩 이어지는지 — `성 명 소 속 직 종` 의 `소 속 직` 은 이름이 아니다
//=> 이어진 글자가 직급이면(`홍 길 동 과 장`) 이름으로 본다
//------------------------------------------------------------------
fn is_spaced_phrase(after: &str) -> bool {
    static NEXT_LETTERS: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(?: {1,2}[가-힣])+(?:[^가-힣]|$)").unwrap());
    let Some(next) = NEXT_LETTERS.find(after) else {
        return false;
    };
    let letters: String = next.as_str().chars().filter(|c| ('가'..='힣').contains(c)).collect();
    !TITLES.iter().any(|title| letters.starts_with(title))
}

fn is_surname(letter: &str) -> bool {
    !letter.is_empty() && SURNAMES.contains(letter)
}

// 부서 · 지역 이름인지 — `총무팀` · `경영지원본부` · `안전관리실`. 부서장(`시설관리처장`)도 같이 본다
fn is_department(word: &str) -> bool {
    if let Some(office) = word.strip_suffix('장') {
        if DEPARTMENT_ENDS.iter().any(|end| office.ends_with(end)) && office.chars().count() >= 3 && is_department(office) {
            return true;
        }
    }
    for end in DEPARTMENT_ENDS {
        let Some(stem) = word.strip_suffix(end) else {
            continue;
        };
        if DEPARTMENT_STEMS.iter().any(|known| stem.ends_with(known)) {
            return true;
        }
    }
    // 세 글자 이름과 헷갈리지 않는 긴 이름 · `팀` 으로 끝나는 말
    let letters = word.chars().count();
    let is_place = letters >= 3 && word.ends_with(['시', '면', '읍']); // `강릉시` · `송악면`
    is_place || word.ends_with('팀') || (letters >= 5 && DEPARTMENT_ENDS.iter().any(|end| word.ends_with(end)))
}

#[cfg(test)]
mod tests {
    use super::*;

    // 글에서 이름을 가린 결과
    fn mask(text: &str) -> String {
        let edits: Vec<(usize, usize, String)> = in_text(text).iter().map(|s| (s.start, s.end, masked(&text[s.start..s.end]))).collect();
        super::super::flat::replace_all(text, &edits)
    }

    #[test]
    fn names_after_a_label() {
        for (before, after) in [
            ("담당자: 홍길동 과장", "담당자: 홍** 과장"),
            ("담당자(홍길동, 010-1234-5678)", "담당자(홍**, 010-1234-5678)"),
            ("작성자 : 총무팀 대리 홍길동", "작성자 : 총무팀 대리 홍**"),
            ("담당자 홍길동은 매월 보고한다", "담당자 홍**은 매월 보고한다"),
            ("기안자 홍길동과장이 검토자 김철수에게", "기안자 홍**과장이 검토자 김**에게"),
            ("담당: 홍길", "담당: 홍*"),
            ("담 당 자 : 홍 길 동", "담 당 자 : 홍 * *"),
            ("승인자: 남궁민수", "승인자: 남***"),
            ("담당자: 홍길동 과장, 김철수/이영희", "담당자: 홍** 과장, 김**/이**"),
            ("신청자 성명: 김은실", "신청자 성명: 김**"),
            ("작성자는 박하준이다.", "작성자는 박**이다."),
            ("담당자(정): 정기태, 담당자(부): 옥수민", "담당자(정): 정**, 담당자(부): 옥**"),
            ("승인자 - 시설관리처장 육성호", "승인자 - 시설관리처장 육**"),
            ("[담당자] 추민혁 연구관", "[담당자] 추** 연구관"),
            ("담당자가 민도하 주무관에서 전유담 주무관으로 변경", "담당자가 민** 주무관에서 전** 주무관으로 변경"),
            ("이진서 주임이 이 사업의 담당자이다", "이** 주임이 이 사업의 담당자이다"),
            ("담당자 홍길동과 김철수가", "담당자 홍**과 김**가"),
            ("결재자 홍 길 동 과 장", "결재자 홍 * * 과 장"),
        ] {
            assert_eq!(mask(before), after);
        }
    }

    #[test]
    fn ordinary_words_stay() {
        for text in [
            "담당자는 총무부장이 지정한다", "제3조(담당자의 책임)", "담당자 지정 및 변경", "담당자 지정은 부서장이 한다", "담당자: 정보보안팀", "담당자: 기획실",
            "담당자 연락처: 02-1234-5678", "작성자 서명", "승인자 확인", "담당자 교육을 한다", "신청자 성명 및 주소", "담당: 안전관리실", "담당자: 주무관",
            "홍길동은 규정을 만들었다", "제8조(담당자) ① 부서장은", "검토자\n이영희", "책임자 이상의 직원",
            "성 명 소 속 직 종", "성 명 · 주 민 등 록 번 호", "업 무 담 당 자 가 된 다", "재검토(이때 해당 기관)", "관리책임자 : 사장이 총괄",
            "성명 고용일 임금", "담당자 안내에 따라", "담당자는 신속히 처리한다", "담당자가 이용자에게 알린다", "담당자는 정보보호팀장으로 한다", "담당자인 직원은",
            "담당자는 소속 부서의 장이", "담당자로 지정한다", "부서장이 담당자이다", "영향을 살펴보고자 하였다", "문서담당자가 기관으로 보낸다", "담당자 간담회 개최", "해당 과장이 책임자이다", "담당자: 위원회",
        ] {
            assert_eq!(mask(text), text);
        }
    }

    #[test]
    fn neighbours_of_a_label_cell() {
        let rows = |table: &[&[&str]]| -> Vec<Vec<String>> { table.iter().map(|r| r.iter().map(|c| c.to_string()).collect()).collect() };
        let picked = |table: &[Vec<String>]| -> Vec<(usize, usize, String)> {
            in_table(table).into_iter().map(|(r, c, s)| (r, c, table[r][c][s.start..s.end].to_string())).collect()
        };
        // 결재란 — 아래 칸
        let approval = rows(&[&["기안자", "검토자", "승인자"], &["홍길동", "대리 김철수", "남궁민수"], &["2026-01-02", "전결", ""]]);
        assert_eq!(picked(&approval), vec![(1, 0, "홍길동".into()), (1, 1, "김철수".into()), (1, 2, "남궁민수".into())]);
        // 항목 | 값 — 오른쪽 칸. 아래 칸의 다른 항목 이름은 그대로
        let form = rows(&[&["담당자", "홍길동"], &["연락처", "010-1234-5678"], &["주소", "서울"], &["소속", "기획실"]]);
        assert_eq!(picked(&form), vec![(0, 1, "홍길동".into())]);
        // 명단 — 머리글 아래 전부
        let list = rows(&[&["부서", "담당자", "전화"], &["총무부", "홍길동", "02-1234-5678"], &["전산실", "김은실", ""], &["감사실", "미정", ""]]);
        assert_eq!(picked(&list), vec![(1, 1, "홍길동".into()), (2, 1, "김은실".into())]);
    }
}
