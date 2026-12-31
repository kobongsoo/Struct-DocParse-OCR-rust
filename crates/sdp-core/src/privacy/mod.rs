//------------------------------------------------------------------
// 개인정보 가리기 (SDP-003) — 결과를 만들기 전에 문서를 한 번 가린다
//=> 호출 옵션 `privacy` 를 준 때만 돈다(기본 꺼짐). 블록 · 표 칸 · 평문 · 제목 · 경고를 가리므로
//   그 뒤에 만드는 결과 JSON · Markdown · 청크 · 청크 지문은 모두 가린 글에서 나온다.
//    1) 문서를 글 하나로 편다(flat)
//    2) MoAI-pii 로 번호 · 이메일 …을, names 로 이름표 옆의 실명을 찾는다
//    3) 기관 대표번호(phones) · 연도 줄은 뺀다
//    4) 원래 자리로 되돌려 바꾼다 — `[전화번호 가림]` · `홍**`
//   가린 원래 값과 위치는 결과 · 경고 · 로그 · 오류 어디에도 남기지 않는다. 네트워크를 쓰지 않는다.
//
// 호출 예시
//   let conf = privacy::Conf::from_json(&json!({"types": ["PHONE", "NAME"]}))?;
//   let summary = privacy::mask_document(&mut doc, &conf)?;   // {"version":1,"counts":{"PHONE":2}, …}
//------------------------------------------------------------------

mod flat;
mod names;
mod phones;

use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Once;

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};

use crate::docmodel::blocks::Document;
use crate::docmodel::tables;
use flat::{Flat, Piece, Place};

// 가리기 규칙 판 — 찾는 규칙 · 가린 표시가 바뀌면 올린다. 부른 쪽은 이 값을 색인 지문에 넣어 다시 색인할지 정한다
pub const PRIVACY_VERSION: i64 = 1;

const NAME: &str = "NAME"; // 실명 — MoAI-pii 에 없는, 이 라이브러리의 종류
const PHONE: &str = "PHONE";
const FAILED: &str = "개인정보를 검사하지 못함";

// 종류 → 가린 표시에 쓰는 이름 (문서 커넥터(비공개)와 같은 말). 앞의 10개가 기본
const TYPES: &[(&str, &str)] = &[
    ("RRN", "주민등록번호"), ("FRN", "외국인등록번호"), ("PASSPORT", "여권번호"), ("DRIVER_LICENSE", "운전면허번호"),
    ("MEDICAL_INSURANCE", "건강보험번호"), ("CARD", "카드번호"), ("ACCOUNT", "계좌번호"), (PHONE, "전화번호"), ("EMAIL", "이메일"),
    (NAME, "실명"),
    // 여기부터는 골라야 켜진다 — 규정의 기관 주소 · 관용차까지 지울 수 있어서
    ("ADDRESS", "주소"), ("VEHICLE", "차량번호"), ("BUSINESS_REG", "사업자등록번호"), ("CORP_REG", "법인등록번호"),
    ("PRESCRIPTION_ID", "처방전번호"), ("PNU", "필지번호"), ("IP", "아이피주소"), ("URL", "인터넷주소"),
    ("NATIONALITY", "국적"), ("EDI_DRUG", "약품코드"), ("COURT_CASE", "사건번호"),
];
const DEFAULT_COUNT: usize = 10;

// 계좌라는 말 — 빈칸으로만 이어진 숫자 줄이 정말 계좌인지 볼 때
static ACCOUNT_LABEL: Lazy<Regex> = Lazy::new(|| Regex::new(r"계\s*좌|은\s*행|입\s*금").unwrap());
// `급여 계좌번호는 620-148392-01-057이다` — MoAI-pii 는 문장 속 이 모양을 놓친다(0.1.0)
static ACCOUNT_IN_TEXT: Lazy<Regex> = Lazy::new(|| Regex::new(r"계\s*좌(?:\s*번\s*호)?[^\d\n\t]{0,12}(\d{2,6}(?:-\d{1,8}){2,4})").unwrap());
// 전화가 아닌 모양 — `ISO15489` · `-0.18110.0706` 의 소수
static NOT_PHONE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[A-Za-z]|^\d{5}\.\d{4}$").unwrap());

//------------------------------------------------------------------
// 가리기 설정
// -필드: types       = 가릴 종류
// -필드: keep_phones = 남길 전화번호(숫자만)
//------------------------------------------------------------------
#[derive(Debug, Clone)]
pub struct Conf {
    pub types: Vec<&'static str>,
    keep_phones: Vec<String>,
}

impl Conf {
    //------------------------------------------------------------------
    // 호출 옵션 → 설정
    //
    // -in: v = true(기본 종류) | false(끔) | {"types": ["PHONE", …], "keep_phones": ["02-1234-5000"]}
    //
    // -out: Ok(None) = 끔 / Ok(Some(설정))
    // -out: error = 모르는 키 · 모르는 종류 · 빈 종류면 Err(사유) — 켰는데 아무것도 가리지 않는 일이 없게
    //------------------------------------------------------------------
    pub fn from_json(v: &Value) -> Result<Option<Conf>, String> {
        let default_types: Vec<&'static str> = TYPES[..DEFAULT_COUNT].iter().map(|t| t.0).collect();
        let mut conf = Conf { types: default_types, keep_phones: vec![] };
        if let Some(on) = v.as_bool() {
            return Ok(on.then_some(conf));
        }
        let options = v.as_object().ok_or("privacy 는 true · false 또는 객체")?;
        for (key, value) in options {
            match key.as_str() {
                "types" => {
                    conf.types = vec![];
                    for item in value.as_array().ok_or("privacy.types 는 배열")? {
                        let name = item.as_str().unwrap_or("");
                        let known = TYPES.iter().find(|t| t.0 == name);
                        let known = known.ok_or_else(|| format!("모르는 개인정보 종류: {}", name))?;
                        if !conf.types.contains(&known.0) {
                            conf.types.push(known.0);
                        }
                    }
                    if conf.types.is_empty() {
                        return Err("privacy.types 가 비어 있음 — 끄려면 privacy 를 빼거나 false".into());
                    }
                }
                "keep_phones" => {
                    for item in value.as_array().ok_or("privacy.keep_phones 는 배열")? {
                        let digits = phones::digits(item.as_str().unwrap_or(""));
                        if digits.is_empty() {
                            return Err("privacy.keep_phones 는 전화번호 글의 배열".into());
                        }
                        conf.keep_phones.push(digits);
                    }
                }
                _ => return Err(format!("모르는 호출 옵션: privacy.{}", key)),
            }
        }
        Ok(Some(conf))
    }
}

// 세는 그릇
#[derive(Default)]
struct Tally {
    counts: BTreeMap<&'static str, usize>,
    kept: BTreeMap<&'static str, usize>,
    skipped: usize,
}

// 찾은 것 하나 — 편 글의 자리
struct Hit {
    start: usize,
    end: usize,
    kind: &'static str,
}

//------------------------------------------------------------------
// 문서 가리기 (진입점)
//=> 검사하다 패닉이 나면 문서를 쓰지 말라고 Err 를 준다. 가리지 않은 글이 나가지 않는다.
//
// -in: doc  = 추출 · OCR · 숫자 고치기를 모두 마친 문서(제자리에서 바꾼다)
// -in: conf = 설정
//
// -out: Ok(요약 JSON) = {"version","types","counts","kept","skipped"} — 원래 값은 없음
// -out: error = Err("개인정보를 검사하지 못함")
//------------------------------------------------------------------
pub fn mask_document(doc: &mut Document, conf: &Conf) -> Result<Value, String> {
    guarded(|| mask(doc, conf))
}

// 패닉 → 오류. 패닉 글에는 문서 글이 섞일 수 있어 버리고 정한 말만 준다
fn guarded<T>(work: impl FnOnce() -> T) -> Result<T, String> {
    let _quiet = Quiet::new();
    catch_unwind(AssertUnwindSafe(work)).map_err(|_| FAILED.to_string())
}

//------------------------------------------------------------------
// 이 스레드의 패닉 글을 표준 오류에 찍지 않게 — 살아 있는 동안만
//=> Rust 는 잡은 패닉도 글을 먼저 찍는다. `byte index … of "담당자 홍길동…"` 처럼 문서 글이 들어갈 수 있다.
//------------------------------------------------------------------
pub struct Quiet {
    before: bool,
}

thread_local! {
    static IS_QUIET: Cell<bool> = const { Cell::new(false) };
}

impl Quiet {
    pub fn new() -> Quiet {
        static HOOK: Once = Once::new();
        HOOK.call_once(|| {
            let previous = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                if !IS_QUIET.with(|quiet| quiet.get()) {
                    previous(info); // 다른 스레드 · 가리기를 켜지 않은 호출은 하던 대로
                }
            }));
        });
        Quiet { before: IS_QUIET.with(|quiet| quiet.replace(true)) }
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        IS_QUIET.with(|quiet| quiet.set(self.before));
    }
}

// 가리기 본체
fn mask(doc: &mut Document, conf: &Conf) -> Value {
    let mut tally = Tally::default();

    // 1) 본문 — 편 글에서 찾아 조각별로 바꾼다
    let flat = flat::flatten(doc);
    let hits = find(&flat, doc, conf, &mut tally);
    apply(doc, &flat, &hits);

    // 2) 제목(청크 앞 줄에 붙는다) · 경고(시트 이름이 들어간다) — 본문과 따로
    doc.title = mask_line(&doc.title, conf, &mut tally);
    for warning in doc.warnings.iter_mut() {
        *warning = mask_line(warning, conf, &mut tally);
    }

    json!({
        "version": PRIVACY_VERSION, "types": conf.types, "counts": tally.counts, "kept": tally.kept, "skipped": tally.skipped,
    })
}

// 글 한 줄 가리기 — 문단 하나짜리 문서로 보고 같은 길을 지난다
fn mask_line(text: &str, conf: &Conf, tally: &mut Tally) -> String {
    let mut line = Document::new("legacy", "");
    line.raw_text = Some(text.to_string());
    let flat = flat::flatten(&line);
    let hits = find(&flat, &line, conf, tally);
    apply(&mut line, &flat, &hits);
    line.raw_text.unwrap_or_default()
}

//------------------------------------------------------------------
// 가릴 것 찾기
//
// -in: flat · doc = 편 글과 원래 문서(표의 이웃 칸을 볼 때)
// -in: tally      = 건수(여기서 센다)
//
// -out: 자리 순서로, 겹치지 않는 목록. 모두 조각 하나 안에 든다
//------------------------------------------------------------------
fn find(flat: &Flat, doc: &Document, conf: &Conf, tally: &mut Tally) -> Vec<Hit> {
    let mut hits: Vec<Hit> = vec![];

    // 1) 번호 · 이메일 … — 글 전체를 한 번에
    let mut wanted: HashSet<String> = HashSet::new();
    for kind in &conf.types {
        if *kind != NAME {
            wanted.insert(kind.to_string());
        }
    }
    if !wanted.is_empty() {
        for hit in scan(&flat.text, 0, &wanted) {
            let touched = flat.touched(hit.start, hit.end);
            if touched.len() == 1 {
                hits.push(hit);
                continue;
            }
            // 두 칸 · 두 문단에 걸친 것은 우연히 이어진 숫자다 — 그대로 두고 센다.
            // 다만 그 안에 진짜 번호가 묻혔을 수 있어 닿은 조각만 따로 다시 본다
            tally.skipped += 1;
            for piece in &flat.pieces[touched] {
                hits.extend(scan(flat.piece_text(piece), piece.start, &wanted));
            }
        }
    }
    if conf.types.contains(&"ACCOUNT") {
        for piece in &flat.pieces {
            for found in ACCOUNT_IN_TEXT.captures_iter(flat.piece_text(piece)) {
                if let Some(number) = found.get(1) {
                    hits.push(Hit { start: piece.start + number.start(), end: piece.start + number.end(), kind: "ACCOUNT" });
                }
            }
        }
    }
    hits.sort_by_key(|hit| (hit.start, hit.end));
    hits.dedup_by(|next, kept| next.start < kept.end); // 다시 본 조각이 다른 검출과 겹치면 앞의 것만

    // 2) 예외 — 대표번호 · 번호가 아닌 것 · 지역 이름만 있는 주소
    hits.retain(|hit| {
        let value = &flat.text[hit.start..hit.end];
        let is_region = hit.kind == "ADDRESS" && !value.chars().any(|c| c.is_ascii_digit());
        if is_region || is_not_a_number(&flat.text, hit) {
            return false;
        }
        if hit.kind == PHONE && is_office_phone(flat, doc, hit, conf) {
            *tally.kept.entry(PHONE).or_insert(0) += 1;
            return false;
        }
        true
    });

    // 3) 실명 — 번호와 겹치면 번호를 따른다
    if conf.types.contains(&NAME) {
        let numbers = hits.len();
        for (start, end) in find_names(flat, doc) {
            let after = hits[..numbers].partition_point(|hit| hit.end <= start);
            let is_overlapped = after < numbers && hits[after].start < end;
            if !is_overlapped {
                hits.push(Hit { start, end, kind: NAME });
            }
        }
        hits.sort_by_key(|hit| (hit.start, hit.end));
        hits.dedup_by(|next, kept| next.start < kept.end);
    }
    for hit in &hits {
        *tally.counts.entry(hit.kind).or_insert(0) += 1;
    }
    hits
}

//------------------------------------------------------------------
// 번호처럼 생겼지만 아닌 것 — 공개 보고서 1,290건에서 실제로 잘못 잡힌 모양(2026-12-31)
//------------------------------------------------------------------
fn is_not_a_number(text: &str, hit: &Hit) -> bool {
    let value = &text[hit.start..hit.end];
    match hit.kind {
        // 연도 줄 `2019 2020 2021 2022` · 주소창의 날짜 번호 `20210402000146` — 19 · 20 으로 시작하는 카드는 없다
        "CARD" => value.starts_with("19") || value.starts_with("20"),
        // 표를 글로 읽은 `141 140 139 133` — 줄에 계좌라는 말이 없고 빈칸으로만 네 묶음 이상 이어진 것
        "ACCOUNT" => {
            let is_number_row = !value.contains('-') && value.split_whitespace().count() >= 4;
            let line_start = text[..hit.start].rfind('\n').map(|at| at + 1).unwrap_or(0);
            is_number_row && !ACCOUNT_LABEL.is_match(&text[line_start..hit.start])
        }
        PHONE => {
            // 여덟 자리 전국 번호는 15 · 16 · 18 뿐 — `1729-1745` 는 논문 쪽수
            let digits = phones::digits(value);
            let is_page_range = digits.len() == 8 && digits.starts_with('1') && !phones::is_nationwide(&digits);
            NOT_PHONE.is_match(value) || is_page_range
        }
        _ => false,
    }
}

// MoAI-pii 로 글 하나 검사 — base = 편 글 안에서 이 글이 시작하는 자리
fn scan(text: &str, base: usize, wanted: &HashSet<String>) -> Vec<Hit> {
    // values: false = 원래 값을 결과에 싣지 않는다
    let options = moaipii::Opts { items: true, values: false, offsets: moaipii::Offsets::Byte, today: None };
    let found = moaipii::scan(text, wanted, &options);
    found.items.into_iter().map(|item| Hit { start: base + item.start, end: base + item.end, kind: item.label }).collect()
}

//------------------------------------------------------------------
// 남길 대표번호인지 — 번호가 든 조각(문장 또는 표의 행)의 둘레 글을 모아 phones 에 묻는다
//------------------------------------------------------------------
fn is_office_phone(flat: &Flat, doc: &Document, hit: &Hit, conf: &Conf) -> bool {
    let number = &flat.text[hit.start..hit.end];
    let piece: Piece = flat.pieces[flat.touched(hit.start, hit.end).start];
    let text = flat.piece_text(&piece);
    let at = hit.start - piece.start;
    let (start, end) = phones::sentence_range(text, at);

    if let Place::Cell { block, row, col } = piece.place {
        if let Some(rows) = &doc.blocks[block].rows {
            let row_text = rows[row].join(" ");
            let headers: &[String] = if row > 0 && is_header_row(&rows[0]) { &rows[0] } else { &[] };
            let around = phones::Around {
                sentence: &row_text,
                before: &text[start..at],
                header: headers.get(col).map(|h| h.as_str()).unwrap_or(""),
                headers: &headers.join(" "),
            };
            return phones::is_kept(number, &around, &conf.keep_phones);
        }
    }
    let around = phones::Around { sentence: &text[start..end], before: &text[start..at], ..Default::default() };
    phones::is_kept(number, &around, &conf.keep_phones)
}

// 표의 첫 행이 머리글인지 — `담당자 | 홍길동` 처럼 이름표 옆에 값이 있거나 숫자가 든 행은 머리글이 아니다
fn is_header_row(row: &[String]) -> bool {
    let mut filled = 0usize;
    for cell in row {
        if cell.trim().is_empty() {
            continue;
        }
        filled += 1;
        let has_digit = cell.chars().any(|c| c.is_ascii_digit());
        let is_value = !names::is_label_cell(cell) && names::is_name_cell(cell);
        if has_digit || is_value {
            return false;
        }
    }
    filled >= 2
}

// 실명 자리들(편 글 기준) — 조각마다 문장 규칙, 표마다 이웃 칸 규칙
fn find_names(flat: &Flat, doc: &Document) -> Vec<(usize, usize)> {
    let mut found: Vec<(usize, usize)> = vec![];
    for piece in &flat.pieces {
        for span in names::in_text(flat.piece_text(piece)) {
            found.push((piece.start + span.start, piece.start + span.end));
        }
    }
    // 표 — 칸의 편 글 자리는 조각 목록을 차례로 따라가며 얻는다
    let mut cursor = 0usize;
    for (block, item) in doc.blocks.iter().enumerate() {
        let Some(rows) = &item.rows else {
            continue;
        };
        for (row, col, span) in names::in_table(rows) {
            let place = Place::Cell { block, row, col };
            while cursor < flat.pieces.len() && flat.pieces[cursor].place != place {
                cursor += 1;
            }
            if let Some(piece) = flat.pieces.get(cursor) {
                found.push((piece.start + span.start, piece.start + span.end));
            }
        }
    }
    found.sort_unstable();
    found.dedup();
    found
}

//------------------------------------------------------------------
// 찾은 자리를 원래 문서에서 바꾸기 — 표는 칸을 바꾼 뒤 표 글을 다시 만든다(행 · 열 수는 그대로)
//------------------------------------------------------------------
fn apply(doc: &mut Document, flat: &Flat, hits: &[Hit]) {
    let mut changed_tables: Vec<usize> = vec![];
    let mut at = 0usize;
    for piece in &flat.pieces {
        // 이 조각 안의 바꿀 자리
        let mut edits: Vec<(usize, usize, String)> = vec![];
        while at < hits.len() && hits[at].start < piece.end {
            let hit = &hits[at];
            let original = &flat.text[hit.start..hit.end];
            edits.push((hit.start - piece.start, hit.end - piece.start, replacement(hit.kind, original)));
            at += 1;
        }
        if edits.is_empty() {
            continue;
        }
        match piece.place {
            Place::Raw => {
                let raw = doc.raw_text.take().unwrap_or_default();
                doc.raw_text = Some(flat::replace_all(&raw, &edits));
            }
            Place::Block { block } => {
                doc.blocks[block].text = flat::replace_all(&doc.blocks[block].text, &edits);
            }
            Place::Cell { block, row, col } => {
                if let Some(rows) = doc.blocks[block].rows.as_mut() {
                    rows[row][col] = flat::replace_all(&rows[row][col], &edits);
                }
                if changed_tables.last() != Some(&block) {
                    changed_tables.push(block);
                }
            }
        }
    }
    for block in changed_tables {
        let text = doc.blocks[block].rows.as_ref().map(|rows| tables::render(rows));
        doc.blocks[block].text = text.unwrap_or_default();
    }
}

// 가린 글 — 실명은 `홍**`, 나머지는 `[전화번호 가림]`
fn replacement(kind: &str, original: &str) -> String {
    if kind == NAME {
        return names::masked(original);
    }
    let shown = TYPES.iter().find(|t| t.0 == kind).map(|t| t.1).unwrap_or("개인정보");
    format!("[{} 가림]", shown)
}

//------------------------------------------------------------------
// 단위 시험 — 이름 · 번호는 모두 지어낸 것
//------------------------------------------------------------------
#[cfg(test)]
mod tests {
    use super::*;
    use crate::docmodel::blocks::{self as B, Block};

    // 기본 종류로 가리기
    fn run(doc: &mut Document) -> Value {
        let conf = Conf::from_json(&json!(true)).unwrap().unwrap();
        mask_document(doc, &conf).unwrap()
    }

    fn cells(table: &[&[&str]]) -> Vec<Vec<String>> {
        table.iter().map(|row| row.iter().map(|cell| cell.to_string()).collect()).collect()
    }

    fn table(rows: &[&[&str]]) -> Block {
        let mut block = Block::table(cells(rows), 1);
        block.text = tables::render(&cells(rows));
        block
    }

    #[test]
    fn every_place_is_masked() {
        let mut doc = Document::new("docx", "담당자 홍길동 010-1234-5678");
        doc.warnings.push("시트 a@example.com XML 손상".into());
        doc.blocks.push(Block::new(B::PARAGRAPH, "담당자: 홍길동 (010-1234-5678), a@example.com"));
        doc.blocks.push(Block::new(B::HEADER, "주민등록번호 900101-1234568"));
        doc.blocks.push(table(&[&["성명", "계좌번호", "연락처"], &["홍길동", "110-123-456789", "010-2345-6789"]]));
        let summary = run(&mut doc);
        let whole = format!("{}{}{}", doc.to_json(), summary, crate::docmodel::markdown::document_md(&doc));
        for secret in ["홍길동", "1234-5678", "a@example.com", "1234568", "456789", "2345-6789"] {
            assert!(!whole.contains(secret), "{} 가 남음", secret);
        }
        assert_eq!(doc.blocks[0].text, "담당자: 홍** ([전화번호 가림]), [이메일 가림]");
        assert_eq!(doc.blocks[2].rows.as_ref().unwrap()[1], vec!["홍**", "[계좌번호 가림]", "[전화번호 가림]"]);
        assert!(doc.blocks[2].text.ends_with("| 홍** | [계좌번호 가림] | [전화번호 가림] |"));
        assert_eq!(summary["counts"], json!({"ACCOUNT": 1, "EMAIL": 2, "NAME": 3, "PHONE": 3, "RRN": 1}));
    }

    #[test]
    fn plain_text_documents() {
        let mut doc = Document::new("legacy", "시험");
        doc.raw_text = Some("작성자: 홍길동\n대표전화 02-1234-5000\n직통 02-1234-5001".into());
        let summary = run(&mut doc);
        assert_eq!(doc.raw_text.as_deref(), Some("작성자: 홍**\n대표전화 02-1234-5000\n직통 [전화번호 가림]"));
        assert_eq!(summary["kept"], json!({"PHONE": 1}));
    }

    // 두 칸의 숫자가 이어져 보여도 칸은 그대로, 행 · 열 수도 그대로
    #[test]
    fn neighbouring_cells_are_not_joined() {
        let rows: &[&[&str]] = &[&["연도", "가", "나", "다"], &["2019 2020", "2021 2022", "1234", "5678"], &["010", "1234", "5678", "1"]];
        let mut doc = Document::new("xlsx", "시험");
        doc.blocks.push(table(rows));
        run(&mut doc);
        assert_eq!(doc.blocks[0].rows.as_ref().unwrap(), &cells(rows));
    }

    // 표의 대표번호 — 열 머리글 · 항목 이름을 본다
    #[test]
    fn office_phone_in_tables() {
        let mut doc = Document::new("docx", "시험");
        doc.blocks.push(table(&[&["기관", "대표번호"], &["본사", "02-1234-5000"]]));
        doc.blocks.push(table(&[&["담당자", "홍길동"], &["대표전화", "02-1234-5000"], &["직통", "02-1234-5001"]]));
        doc.blocks.push(table(&[&["부서", "담당자", "전화"], &["민원실", "김철수", "02-1234-5002"]]));
        run(&mut doc);
        let cell = |block: usize, row: usize, col: usize| doc.blocks[block].rows.as_ref().unwrap()[row][col].clone();
        assert_eq!(cell(0, 1, 1), "02-1234-5000");
        assert_eq!(cell(1, 1, 1), "02-1234-5000");
        assert_eq!(cell(1, 2, 1), "[전화번호 가림]");
        assert_eq!(cell(2, 1, 2), "[전화번호 가림]");
    }

    #[test]
    fn options_are_checked() {
        assert!(Conf::from_json(&json!(false)).unwrap().is_none());
        assert_eq!(Conf::from_json(&json!({})).unwrap().unwrap().types.len(), DEFAULT_COUNT);
        for wrong in [json!({"types": ["PHONES"]}), json!({"types": []}), json!({"kind": 1}), json!("PHONE"), json!({"keep_phones": [1]})] {
            assert!(Conf::from_json(&wrong).is_err());
        }
        let conf = Conf::from_json(&json!({"types": ["PHONE"], "keep_phones": ["02 1234 5000"]})).unwrap().unwrap();
        let mut doc = Document::new("docx", "시험");
        doc.blocks.push(Block::new(B::PARAGRAPH, "담당자: 홍길동 총무부 02-1234-5000, 02-1234-5001"));
        mask_document(&mut doc, &conf).unwrap();
        assert_eq!(doc.blocks[0].text, "담당자: 홍길동 총무부 02-1234-5000, [전화번호 가림]");
        // 검출기의 종류 이름을 모두 안다
        for label in moaipii::LABELS {
            assert!(TYPES.iter().any(|t| t.0 == *label), "{}", label);
        }
    }

    // 검사하다 패닉 → 정한 말만
    #[test]
    fn failure_hides_the_text() {
        let result: Result<(), String> = guarded(|| panic!("담당자 홍길동"));
        assert_eq!(result.unwrap_err(), FAILED);
    }

    #[test]
    fn article_numbers_dates_and_money_stay() {
        let text = "제12조(여비) 2026.12.31. 개정 1,234,567원 · 제2026-123호 · 2019 2020 2021 2022 · 02조 1588항 · ISO15489 · 1729-1745 · 141 140 139 133 141";
        let mut doc = Document::new("docx", "여비규정(2026.09.07. 개정)");
        doc.blocks.push(Block::new(B::PARAGRAPH, text));
        run(&mut doc);
        assert_eq!(doc.blocks[0].text, text);
        assert_eq!(doc.title, "여비규정(2026.09.07. 개정)");
    }
}
