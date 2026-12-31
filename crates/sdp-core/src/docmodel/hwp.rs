//------------------------------------------------------------------
// HWP5(.hwp) → 블록 (SDP-001 HWP 구조 읽기)
//=> 한글 5.x 파일은 OLE 안의 BodyText/SectionN 에 "레코드"가 늘어선 모양이다. 레코드마다 깊이(level)가
//   있어서 문단 › 표 › 칸 › 칸 안 문단 의 포함 관계를 알 수 있다.
//    1) FileHeader 로 암호 · 배포용 문서를 가린다
//    2) DocInfo 의 문단 모양에서 개요(제목) · 번호 · 글머리표(목록)를 읽는다
//    3) 구역마다 레코드를 나무로 엮고, 문단을 차례로 돌며 글 · 표 · 글상자를 나온 순서대로 블록으로 낸다
//    4) 머리말 · 꼬리말 · 바탕쪽은 header/footer 로, 각주 · 미주 · 숨은 설명은 문서 끝 "각주" 아래로
//   결과 모양은 hwpx.rs 와 같다(표 펼치기는 tables.rs 를 함께 쓴다).
//
// - 출처 : 한글과컴퓨터 "한글 문서 파일 형식 5.0" 공개 문서(레코드 번호 · 비트 뜻)
// - 주의 : 배포용 문서는 본문이 따로 암호화되어 있어 읽지 못한다 → Err 로 돌려 기존 평문 추출로 간다
//------------------------------------------------------------------

use std::io::Read;

use super::blocks::{self as B, Block, Document};
use super::tables;
use crate::legacy;
use crate::pyutil;

//------------------------------------------------------------------
// 전역 상수 — 레코드 번호
//------------------------------------------------------------------
const TAG_PARA_SHAPE: u16 = 25;   // DocInfo: 문단 모양
const TAG_PARA_HEADER: u16 = 66;  // 문단 머리(문단 모양 번호가 들어 있다)
const TAG_PARA_TEXT: u16 = 67;    // 문단 글
const TAG_CTRL_HEADER: u16 = 71;  // 표 · 머리말 · 각주 · 글상자 같은 컨트롤 머리
const TAG_LIST_HEADER: u16 = 72;  // 문단 묶음 머리(칸 · 캡션 · 글상자 안)
const TAG_TABLE: u16 = 77;        // 표 속성(행 수 · 열 수)

//------------------------------------------------------------------
// 전역 상수 — 깨진 파일 · 압축 폭탄을 막는 상한
//=> 2026-12-31 업무 문서 28개의 최댓값(구역 1.3MB · 레코드 36,439개 · 표 한 개 750칸 · 레코드 깊이 9)보다 100배쯤 넉넉하다
//------------------------------------------------------------------
const MAX_SECTION_BYTES: u64 = 128 * 1024 * 1024; // 구역 하나를 푼 크기
const MAX_TOTAL_BYTES: usize = 512 * 1024 * 1024; // 문서 전체를 푼 크기
const MAX_RECORDS: usize = 4_000_000;             // 구역 하나의 레코드 수
const MAX_TABLE_CELLS: usize = 100_000;           // 표 하나의 행 × 열
const MAX_DEPTH: usize = 40;                      // 표 안의 표 … 가 겹치는 깊이(되부름이 스택을 넘지 않게)

const NONE: u32 = u32::MAX; // 나무에서 "없음"

//------------------------------------------------------------------
// 레코드 하나(나무의 마디) — 자식은 first_child → next_sibling 으로 잇는다
// -필드: tag   = 레코드 번호 / level = 깊이
// -필드: start · end = 구역 글자 안 내용 자리
//------------------------------------------------------------------
#[derive(Debug, Clone)]
struct Record {
    tag: u16,
    level: u16,
    start: u32,
    end: u32,
    first_child: u32,
    last_child: u32,
    next_sibling: u32,
}

//------------------------------------------------------------------
// 문단 모양에서 읽은 문단 종류
//------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq)]
enum ParaKind {
    Plain,        // 보통 문단
    Outline(i64), // 개요 n수준(1부터) → 제목
    Number(i64),  // 문단 번호 n수준 → 목록
    Bullet(i64),  // 글머리표 n수준 → 목록
}

//------------------------------------------------------------------
// 표의 칸 하나 (paragraphs = 칸 안 문단 레코드 번호)
//------------------------------------------------------------------
#[derive(Debug, Clone)]
struct Cell {
    row: i64,
    col: i64,
    row_span: i64,
    col_span: i64,
    is_title: bool,
    paragraphs: Vec<usize>,
}

//------------------------------------------------------------------
// HWP5 추출 (진입점)
//
// -in: path  = '/문서/여비규정.hwp'
// -in: title = 문서 제목
//
// -out: Ok(Document) — format "hwp"
// -out: error = 암호 · 배포용 · HWP5 가 아님 · 읽은 블록이 없음 → Err(사유). 부른 쪽(extract_document)이 평문으로 폴백한다
//               (암호 문서는 평문 추출도 같은 까닭으로 실패하므로 오류로 끝난다)
//------------------------------------------------------------------
pub fn extract(path: &str, title: &str) -> Result<Document, String> {
    // 1) 파일 머리 — 압축 · 암호 · 배포용 표시
    let mut file = cfb::open(path).map_err(|_| "HWP5(OLE) 형식 아님".to_string())?;
    let header = legacy::ole_stream(&mut file, "/FileHeader").ok_or("HWP5 FileHeader 없음")?;
    let flags = u32_at(&header, 36).unwrap_or(0);
    let is_compressed = flags & 1 != 0;     // 비트 0 = 본문 압축
    let is_encrypted = flags & 2 != 0;      // 비트 1 = 암호
    let is_distribution = flags & 4 != 0;   // 비트 2 = 배포용 문서
    if is_encrypted {
        return Err("HWP5 암호화 문서".into());
    }
    if is_distribution {
        return Err("배포용 문서라 구조를 읽지 못함".into());
    }

    let mut doc = Document::new("hwp", title);

    // 2) 문단 모양 번호 → 문단 종류
    let shapes = match read_stream(&mut file, "/DocInfo", is_compressed) {
        Ok(data) => para_kinds(&data),
        Err(reason) => {
            doc.warnings.push(format!("DocInfo {} — 제목 · 목록을 가리지 못함", reason));
            vec![]
        }
    };

    // 3) 구역마다 블록으로
    let mut notes: Vec<String> = vec![]; // 각주 · 미주 글(문서 끝에 모은다)
    let mut auto_numbered: usize = 0;    // 자동 번호가 붙는 문단 수(번호는 파일의 글에 없다)
    let mut total_bytes: usize = 0;
    for name in legacy::hwp5_section_names(&mut file) {
        let stream_name = format!("/BodyText/{}", name);
        let data = match read_stream(&mut file, &stream_name, is_compressed) {
            Ok(data) => data,
            Err(reason) => {
                doc.warnings.push(format!("{} {} — 건너뜀", name, reason));
                continue;
            }
        };
        total_bytes += data.len();
        if total_bytes > MAX_TOTAL_BYTES {
            doc.warnings.push(format!("{} 부터 건너뜀 — 본문이 너무 큼", name));
            break;
        }
        let (records, roots, is_whole) = build_tree(&data);
        if !is_whole {
            doc.warnings.push(format!("{} 레코드가 깨짐 — 읽은 데까지만", name));
        }
        let mut walker = Walker {
            data: &data,
            records: &records,
            shapes: &shapes,
            out: vec![],
            notes: vec![],
            warnings: vec![],
            auto_numbered: 0,
            depth: 0,
        };
        for root in roots {
            if records[root].tag == TAG_PARA_HEADER {
                walker.paragraph(root, None);
            }
        }
        doc.blocks.append(&mut walker.out);
        notes.append(&mut walker.notes);
        doc.warnings.append(&mut walker.warnings);
        auto_numbered += walker.auto_numbered;
    }

    // 4) 각주 모음 — hwpx.rs 와 같은 모양(합성 제목 "각주" + note)
    if !notes.is_empty() {
        let mut head = Block::new(B::HEADING, "각주").lv(1);
        head.synthetic = true;
        doc.blocks.push(head);
        for note in notes {
            doc.blocks.push(Block::new(B::NOTE, note));
        }
    }
    if doc.blocks.is_empty() {
        return Err("HWP5 본문에서 읽은 글이 없음".into());
    }
    if auto_numbered > 0 {
        doc.warnings.push(format!("자동 번호 문단 {}개 — 화면에 보이는 번호는 파일의 글에 없음", auto_numbered));
    }
    Ok(doc)
}

//------------------------------------------------------------------
// 스트림 하나 읽고 압축 풀기
// -in : name = "/BodyText/Section0" / is_compressed = 문서가 압축되어 있는지
// -out: Ok(푼 내용) / Err("압축이 깨짐" 같은 까닭)
//------------------------------------------------------------------
fn read_stream(file: &mut cfb::CompoundFile<std::fs::File>, name: &str, is_compressed: bool) -> Result<Vec<u8>, String> {
    let raw = legacy::ole_stream(file, name).ok_or("스트림을 읽지 못함")?;
    if !is_compressed {
        return Ok(raw);
    }
    let mut data: Vec<u8> = vec![];
    // 상한보다 한 바이트 더 읽어 넘쳤는지 안다
    let mut decoder = flate2::read::DeflateDecoder::new(&raw[..]).take(MAX_SECTION_BYTES + 1);
    if decoder.read_to_end(&mut data).is_err() {
        return Err("압축이 깨짐".into());
    }
    if data.len() as u64 > MAX_SECTION_BYTES {
        return Err("크기 상한 초과".into());
    }
    Ok(data)
}

//------------------------------------------------------------------
// 레코드 머리 하나 읽기 — 4바이트(번호 10비트 · 깊이 10비트 · 크기 12비트), 크기가 0xFFF 면 다음 4바이트가 진짜 크기
// -in : data = 스트림 내용 / at = 머리 자리
// -out: Some((번호, 깊이, 내용 시작, 내용 끝)) / 머리가 잘렸으면 None. 끝은 data 길이를 넘을 수 있다(잘린 레코드)
//------------------------------------------------------------------
fn record_header(data: &[u8], at: usize) -> Option<(u16, u16, usize, usize)> {
    let head = u32_at(data, at)?;
    let tag = (head & 0x3FF) as u16;
    let level = ((head >> 10) & 0x3FF) as u16;
    let mut size = ((head >> 20) & 0xFFF) as usize;
    let mut start = at + 4;
    if size == 0xFFF {
        size = u32_at(data, start)? as usize;
        start += 4;
    }
    Some((tag, level, start, start.saturating_add(size)))
}

//------------------------------------------------------------------
// 레코드 줄 → 나무
//=> 바로 앞에 나온 것 가운데 깊이가 더 얕은 레코드가 부모다. 되부르지 않고 "지금 열린 부모들" 목록으로 엮는다.
// -out: (레코드 목록, 맨 위 레코드 번호들, 끝까지 온전히 읽었는지)
//------------------------------------------------------------------
fn build_tree(data: &[u8]) -> (Vec<Record>, Vec<usize>, bool) {
    let mut records: Vec<Record> = vec![];
    let mut roots: Vec<usize> = vec![];
    let mut open: Vec<usize> = vec![]; // 지금 열려 있는 조상들(얕은 것부터)
    let mut at = 0usize;
    while at < data.len() {
        let Some((tag, level, start, end)) = record_header(data, at) else {
            return (records, roots, false);
        };
        let is_cut = end > data.len();
        if is_cut || records.len() >= MAX_RECORDS {
            return (records, roots, false);
        }
        let index = records.len();
        records.push(Record {
            tag,
            level,
            start: start as u32,
            end: end as u32,
            first_child: NONE,
            last_child: NONE,
            next_sibling: NONE,
        });
        // 깊이가 같거나 더 깊은 조상은 닫는다
        while let Some(&top) = open.last() {
            if records[top].level < level {
                break;
            }
            open.pop();
        }
        match open.last().copied() {
            None => roots.push(index),
            Some(parent) => {
                let last = records[parent].last_child;
                if last == NONE {
                    records[parent].first_child = index as u32;
                } else {
                    records[last as usize].next_sibling = index as u32;
                }
                records[parent].last_child = index as u32;
            }
        }
        open.push(index);
        at = end;
    }
    (records, roots, true)
}

//------------------------------------------------------------------
// DocInfo → 문단 모양 번호별 문단 종류
//=> 문단 모양 속성(4바이트)의 23~24비트 = 머리 종류(0 없음 · 1 개요 · 2 번호 · 3 글머리표), 25~27비트 = 수준(0부터)
//------------------------------------------------------------------
fn para_kinds(data: &[u8]) -> Vec<ParaKind> {
    let mut kinds: Vec<ParaKind> = vec![];
    let mut at = 0usize;
    while let Some((tag, _, start, end)) = record_header(data, at) {
        if end > data.len() {
            break;
        }
        if tag == TAG_PARA_SHAPE {
            let property = u32_at(&data[start..end], 0).unwrap_or(0);
            let level = ((property >> 25) & 7) as i64 + 1;
            let kind = match (property >> 23) & 3 {
                1 => ParaKind::Outline(level),
                2 => ParaKind::Number(level),
                3 => ParaKind::Bullet(level),
                _ => ParaKind::Plain,
            };
            kinds.push(kind);
        }
        at = end;
    }
    kinds
}

// 리틀엔디언 정수 읽기(범위를 벗어나면 None)
fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

//------------------------------------------------------------------
// 문단 훑개 — 구역 하나의 블록 · 각주 · 경고를 모은다
//------------------------------------------------------------------
struct Walker<'a> {
    data: &'a [u8],
    records: &'a [Record],
    shapes: &'a [ParaKind],
    out: Vec<Block>,
    notes: Vec<String>,
    warnings: Vec<String>,
    auto_numbered: usize,
    depth: usize, // 지금 겹친 깊이
}

impl<'a> Walker<'a> {
    // 레코드 내용
    fn body(&self, index: usize) -> &'a [u8] {
        let record = &self.records[index];
        &self.data[record.start as usize..record.end as usize]
    }

    // 자식 레코드 번호들
    fn children(&self, index: usize) -> Vec<usize> {
        let mut list = vec![];
        let mut child = self.records[index].first_child;
        while child != NONE {
            list.push(child as usize);
            child = self.records[child as usize].next_sibling;
        }
        list
    }

    // 컨트롤 이름 — 파일에는 뒤집혀 있다(" lbt" → "tbl ")
    fn control_id(&self, index: usize) -> [u8; 4] {
        let body = self.body(index);
        match body.get(0..4) {
            Some(b) => [b[3], b[2], b[1], b[0]],
            None => [0; 4],
        }
    }

    //------------------------------------------------------------------
    // 문단 하나 → 블록
    //=> 글을 모으다가 표 · 글상자 자리를 만나면 앞의 글을 먼저 내고 그 자리에서 처리한다(원본 순서 유지)
    // -in: index    = 문단 머리 레코드
    // -in: kind_out = Some(header|footer …) 면 이 종류로만 낸다 / None 이면 문단 모양에 따라
    //------------------------------------------------------------------
    fn paragraph(&mut self, index: usize, kind_out: Option<&'static str>) {
        // 0) 너무 깊이 겹친 문서 — 구조는 버리고 글만 남긴다
        if self.depth >= MAX_DEPTH {
            self.flat_text(index, kind_out);
            return;
        }
        self.depth += 1;

        // 1) 문단 종류 — 문단 머리 8바이트부터 문단 모양 번호
        let shape_no = u16_at(self.body(index), 8).unwrap_or(u16::MAX) as usize;
        let kind = self.shapes.get(shape_no).copied().unwrap_or(ParaKind::Plain);

        // 2) 자식에서 글과 컨트롤 고르기
        let mut texts: Vec<usize> = vec![];
        let mut controls: Vec<usize> = vec![];
        for child in self.children(index) {
            match self.records[child].tag {
                TAG_PARA_TEXT => texts.push(child),
                TAG_CTRL_HEADER => controls.push(child),
                _ => {}
            }
        }

        // 3) 글자를 차례로 — 컨트롤 글자를 만나면 그 순서의 컨트롤을 처리한다
        let mut buffer: Vec<u16> = vec![]; // 아직 블록으로 내지 않은 글(UTF-16)
        let mut next_control = 0usize;
        for text in texts {
            let body = self.body(text);
            let mut at = 0usize;
            while let Some(unit) = u16_at(body, at) {
                match unit {
                    // 글자 하나짜리 컨트롤 — 줄바꿈 · 문단 끝 · 붙임표 · 묶음 빈칸
                    0 => at += 2,
                    10 | 13 => {
                        buffer.push(10);
                        at += 2;
                    }
                    24 => {
                        buffer.push('-' as u16);
                        at += 2;
                    }
                    25..=31 => {
                        buffer.push(' ' as u16);
                        at += 2;
                    }
                    // 탭 — 16바이트짜리지만 글로는 탭 하나
                    9 => {
                        buffer.push(9);
                        at += 16;
                    }
                    // 딸린 레코드가 없는 16바이트 컨트롤(필드 끝 등)
                    4..=8 | 19 | 20 => at += 16,
                    // 딸린 컨트롤 레코드가 있는 16바이트 컨트롤
                    1..=23 => {
                        at += 16;
                        if let Some(&control) = controls.get(next_control) {
                            self.control(control, &mut buffer, kind, kind_out);
                        }
                        next_control += 1;
                    }
                    _ => {
                        buffer.push(unit);
                        at += 2;
                    }
                }
            }
        }

        // 4) 글과 짝이 맞지 않아 남은 컨트롤 — 버리지 않고 뒤에 붙인다
        for &control in controls.iter().skip(next_control) {
            self.control(control, &mut buffer, kind, kind_out);
        }
        self.flush(&mut buffer, kind, kind_out);
        self.depth -= 1;
    }

    //------------------------------------------------------------------
    // 모아 둔 글 → 블록 하나(빈 글이면 내지 않음)
    //------------------------------------------------------------------
    fn flush(&mut self, buffer: &mut Vec<u16>, kind: ParaKind, kind_out: Option<&'static str>) {
        let units = std::mem::take(buffer);
        let decoded = String::from_utf16_lossy(&units);
        // 문단 끝 글자(13)가 만든 마지막 줄바꿈은 뗀다
        let text = decoded.trim_end_matches('\n');
        if pyutil::strip(text).is_empty() {
            return;
        }
        if let Some(fixed_kind) = kind_out {
            self.out.push(Block::new(fixed_kind, text));
            return;
        }
        let block = match kind {
            ParaKind::Plain => Block::new(B::PARAGRAPH, text),
            ParaKind::Outline(level) => {
                self.auto_numbered += 1;
                Block::new(B::HEADING, text).lv(level)
            }
            ParaKind::Number(level) => {
                self.auto_numbered += 1;
                Block::new(B::LIST_ITEM, text).lv(level)
            }
            ParaKind::Bullet(level) => Block::new(B::LIST_ITEM, text).lv(level),
        };
        self.out.push(block);
    }

    //------------------------------------------------------------------
    // 컨트롤 하나 — 표 · 머리말 · 꼬리말 · 각주 · 글상자
    // -in: buffer = 문단에서 모으던 글(본문 자리에 놓이는 컨트롤이면 먼저 블록으로 낸다)
    //------------------------------------------------------------------
    fn control(&mut self, index: usize, buffer: &mut Vec<u16>, kind: ParaKind, kind_out: Option<&'static str>) {
        match &self.control_id(index) {
            b"tbl " => {
                self.flush(buffer, kind, kind_out);
                self.table(index, kind_out);
            }
            b"head" => self.paragraphs_under(index, Some(B::HEADER)),
            b"foot" => self.paragraphs_under(index, Some(B::FOOTER)),
            // 구역 정의 안의 글 = 바탕쪽(모든 쪽에 깔리는 글) → 머리말처럼 청크에서 뺀다
            b"secd" => self.paragraphs_under(index, Some(B::HEADER)),
            // 각주 · 미주 · 숨은 설명
            b"fn  " | b"en  " | b"tcmt" => {
                let text = self.captured_text(&[index]);
                if !pyutil::strip(&text).is_empty() {
                    self.notes.push(text);
                }
            }
            // 글상자(gso)와 그 밖 — 안에 문단이 있으면 그 자리에 문단으로
            _ => {
                if self.has_paragraph(index) {
                    self.flush(buffer, kind, kind_out);
                    self.paragraphs_under(index, kind_out);
                }
            }
        }
    }

    // 아래 어딘가에 문단이 있는지(되부르지 않고 훑는다)
    fn has_paragraph(&self, index: usize) -> bool {
        let mut waiting = self.children(index);
        while let Some(record) = waiting.pop() {
            if self.records[record].tag == TAG_PARA_HEADER {
                return true;
            }
            waiting.extend(self.children(record));
        }
        false
    }

    //------------------------------------------------------------------
    // 아래에 있는 문단들(처음 만나는 층만) — 묶은 그림은 여러 층 아래에 글상자가 있다
    // -out: 문단 레코드 번호(문서 순서)
    //------------------------------------------------------------------
    fn nearest_paragraphs(&self, index: usize) -> Vec<usize> {
        let mut found: Vec<usize> = vec![];
        let mut waiting = self.children(index);
        waiting.reverse(); // 뒤에서 꺼내므로 뒤집어 문서 순서를 지킨다
        while let Some(record) = waiting.pop() {
            if self.records[record].tag == TAG_PARA_HEADER {
                found.push(record);
                continue;
            }
            let mut inner = self.children(record);
            inner.reverse();
            waiting.extend(inner);
        }
        found
    }

    fn paragraphs_under(&mut self, index: usize, kind_out: Option<&'static str>) {
        for paragraph in self.nearest_paragraphs(index) {
            self.paragraph(paragraph, kind_out);
        }
    }

    //------------------------------------------------------------------
    // 레코드들 아래 문단을 따로 읽어 글 하나로(칸 · 각주용)
    //=> 안쪽 표는 행을 한 줄로 잇는다(hwpx.rs cell_text 와 같은 규칙)
    // -in : roots = 문단 레코드들, 또는 문단을 품은 컨트롤
    //------------------------------------------------------------------
    fn captured_text(&mut self, roots: &[usize]) -> String {
        let saved = std::mem::take(&mut self.out); // 바깥 블록을 잠시 치워 두고
        for &root in roots {
            if self.records[root].tag == TAG_PARA_HEADER {
                self.paragraph(root, None);
            } else {
                self.paragraphs_under(root, None);
            }
        }
        let inner = std::mem::replace(&mut self.out, saved); // 안쪽 블록만 꺼낸다
        let mut lines: Vec<String> = vec![];
        for block in inner {
            match block.rows {
                Some(rows) => lines.extend(row_lines(&rows)),
                None => lines.push(block.text),
            }
        }
        lines.join("\n")
    }

    //------------------------------------------------------------------
    // 표 하나 → table 블록
    //    1) 캡션 · 행 열 수 · 칸을 읽는다
    //    2) 칸이 하나뿐이면(글상자처럼 쓴 표) 안의 글을 그 자리에 그대로 낸다
    //    3) 칸 주소가 겹치거나 벗어나면 표로 만들지 않고 읽은 순서대로 글만 낸다
    //    4) 병합 칸은 tables.rs 규칙(세로는 되풀이, 가로는 첫 칸만)
    //------------------------------------------------------------------
    fn table(&mut self, index: usize, kind_out: Option<&'static str>) {
        // 1) 표 아래 레코드 읽기
        let (caption, is_caption_above, n_rows, n_cols, cells) = self.read_table(index);
        if is_caption_above {
            self.caption(&caption, kind_out);
        }

        // 2) 한 칸짜리 표
        let is_single = cells.len() == 1;
        let is_marginal = matches!(kind_out, Some(B::HEADER) | Some(B::FOOTER)); // 머리말 · 꼬리말 안의 표
        if is_single {
            // 안쪽에 진짜 표가 있으면 그 표도 살아난다(바깥 칸은 테두리일 뿐)
            let fixed_kind = kind_out.or(Some(B::PARAGRAPH));
            for &paragraph in &cells[0].paragraphs {
                self.paragraph(paragraph, fixed_kind);
            }
        } else if !is_sound_grid(n_rows, n_cols, &cells) {
            // 3) 칸 주소가 이상한 표
            if !cells.is_empty() {
                self.warnings.push(format!("표 {}행 {}열의 칸 주소를 풀지 못해 글만 남김", n_rows, n_cols));
            }
            for cell in &cells {
                for &paragraph in &cell.paragraphs {
                    self.paragraph(paragraph, kind_out);
                }
            }
        } else {
            // 4) 격자에 칸 놓기
            let mut grid = tables::new_grid(n_rows, n_cols);
            for cell in &cells {
                let text = self.captured_text(&cell.paragraphs);
                tables::place(&mut grid, cell.row, cell.col, &text, cell.row_span, cell.col_span);
            }
            let rows = tables::finish(&grid);
            if is_marginal {
                // 머리말 안의 표 — table 로 내면 본문에 섞이므로 행을 한 줄로 이어 머리말로 낸다
                let fixed_kind = kind_out.unwrap_or(B::HEADER);
                for line in row_lines(&rows) {
                    self.out.push(Block::new(fixed_kind, line));
                }
            } else if !rows.is_empty() {
                self.out.push(Block::table(rows, title_rows(&cells)));
            }
        }
        if !is_caption_above {
            self.caption(&caption, kind_out);
        }
    }

    //------------------------------------------------------------------
    // 표 레코드 읽기
    //=> 순서: [캡션 묶음 머리 · 캡션 문단…] · 표 속성 · [칸 묶음 머리 · 칸 문단…] × 칸 수
    // -out: (캡션 문단들, 캡션이 위인지, 행 수, 열 수, 칸들)
    //------------------------------------------------------------------
    fn read_table(&self, index: usize) -> (Vec<usize>, bool, usize, usize, Vec<Cell>) {
        const CAPTION_TOP: u32 = 2;      // 캡션 방향 0 왼쪽 · 1 오른쪽 · 2 위 · 3 아래
        const TITLE_CELL_BIT: u32 = 18;  // 칸 묶음 머리 속성의 "제목 셀" 비트
        let mut caption: Vec<usize> = vec![];
        let mut is_caption_above = false;
        let mut size: Option<(usize, usize)> = None; // 표 속성을 읽기 전이면 None
        let mut cells: Vec<Cell> = vec![];
        for child in self.children(index) {
            let body = self.body(child);
            match self.records[child].tag {
                TAG_TABLE => {
                    let n_rows = u16_at(body, 4).unwrap_or(0) as usize;
                    let n_cols = u16_at(body, 6).unwrap_or(0) as usize;
                    size = Some((n_rows, n_cols));
                }
                TAG_LIST_HEADER if size.is_none() => {
                    is_caption_above = u32_at(body, 8).unwrap_or(0) & 3 == CAPTION_TOP;
                }
                TAG_LIST_HEADER => {
                    let property = u32_at(body, 4).unwrap_or(0);
                    // 주소를 못 읽으면 -1 → is_sound_grid 가 걸러 글만 남긴다
                    let number = |at: usize| u16_at(body, at).map(|n| n as i64).unwrap_or(-1);
                    cells.push(Cell {
                        col: number(8),
                        row: number(10),
                        col_span: number(12),
                        row_span: number(14),
                        is_title: (property >> TITLE_CELL_BIT) & 1 == 1,
                        paragraphs: vec![],
                    });
                }
                TAG_PARA_HEADER => match cells.last_mut() {
                    Some(cell) => cell.paragraphs.push(child),
                    None => caption.push(child),
                },
                _ => {}
            }
        }
        let (n_rows, n_cols) = size.unwrap_or((0, 0));
        (caption, is_caption_above, n_rows, n_cols, cells)
    }

    // 표 캡션 → caption 블록(머리말 안이면 머리말로)
    fn caption(&mut self, paragraphs: &[usize], kind_out: Option<&'static str>) {
        let fixed_kind = kind_out.or(Some(B::CAPTION));
        for &paragraph in paragraphs {
            self.paragraph(paragraph, fixed_kind);
        }
    }

    //------------------------------------------------------------------
    // 겹친 깊이가 상한을 넘은 곳 — 되부르지 않고 글만 모아 문단 하나로
    //------------------------------------------------------------------
    fn flat_text(&mut self, index: usize, kind_out: Option<&'static str>) {
        let mut parts: Vec<String> = vec![];
        let mut waiting = vec![index];
        while let Some(record) = waiting.pop() {
            if self.records[record].tag == TAG_PARA_TEXT {
                parts.push(legacy::decode_para_text(self.body(record)));
            }
            let mut inner = self.children(record);
            inner.reverse();
            waiting.extend(inner);
        }
        let joined = parts.join("\n");
        let text = pyutil::strip(&joined);
        if !text.is_empty() {
            self.out.push(Block::new(kind_out.unwrap_or(B::PARAGRAPH), text));
        }
        let message = "너무 깊이 겹친 표가 있어 글만 남김".to_string();
        if !self.warnings.contains(&message) {
            self.warnings.push(message);
        }
    }
}

// 표 행 → 한 줄 글(빈 칸은 뺀다)
fn row_lines(rows: &[Vec<String>]) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for row in rows {
        let mut filled: Vec<&str> = vec![];
        for cell in row {
            if !cell.is_empty() {
                filled.push(cell);
            }
        }
        lines.push(filled.join(" "));
    }
    lines
}

//------------------------------------------------------------------
// 칸들이 격자 안에 들어가고 서로 겹치지 않는지
//=> 빈자리는 괜찮다(그 칸만 빈다). 겹치면 한쪽 글이 사라지므로 표로 만들지 않는다.
//------------------------------------------------------------------
fn is_sound_grid(n_rows: usize, n_cols: usize, cells: &[Cell]) -> bool {
    let area = n_rows.saturating_mul(n_cols);
    if cells.is_empty() || area == 0 || area > MAX_TABLE_CELLS {
        return false;
    }
    let mut taken = vec![false; area];
    for cell in cells {
        let has_address = cell.row >= 0 && cell.col >= 0;
        let has_span = cell.row_span >= 1 && cell.col_span >= 1;
        let is_inside = cell.row + cell.row_span <= n_rows as i64 && cell.col + cell.col_span <= n_cols as i64;
        if !has_address || !has_span || !is_inside {
            return false;
        }
        for row in cell.row..cell.row + cell.row_span {
            for col in cell.col..cell.col + cell.col_span {
                let slot = row as usize * n_cols + col as usize;
                if taken[slot] {
                    return false;
                }
                taken[slot] = true;
            }
        }
    }
    true
}

//------------------------------------------------------------------
// 머리글 행 수 — 맨 위 행부터 그 행의 칸이 모두 "제목 셀"인 동안
//------------------------------------------------------------------
fn title_rows(cells: &[Cell]) -> usize {
    let mut count = 0usize;
    loop {
        let mut has_cell = false;
        let mut is_all_title = true;
        for cell in cells {
            if cell.row == count as i64 {
                has_cell = true;
                is_all_title = is_all_title && cell.is_title;
            }
        }
        if !has_cell || !is_all_title {
            return count;
        }
        count += 1;
    }
}

//------------------------------------------------------------------
// 단위 시험 — 레코드를 직접 만들어 HWP5 파일을 지어낸다(실제 문서를 저장소에 넣지 않으려고)
//------------------------------------------------------------------
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    // 문단 모양 번호(sample_doc_info 가 이 순서로 넣는다)
    const PLAIN: u16 = 0;
    const OUTLINE_1: u16 = 1;
    const BULLET_2: u16 = 2;

    // 레코드를 차례로 쌓는 그릇
    #[derive(Default)]
    pub(crate) struct Maker {
        bytes: Vec<u8>,
    }

    impl Maker {
        // 레코드 하나 — 크기가 0xFFF 이상이면 긴 머리로
        fn record(&mut self, tag: u16, level: u16, body: &[u8]) {
            let short = body.len().min(0xFFF) as u32;
            let head = tag as u32 | (level as u32) << 10 | short << 20;
            self.bytes.extend(head.to_le_bytes());
            if short == 0xFFF {
                self.bytes.extend((body.len() as u32).to_le_bytes());
            }
            self.bytes.extend(body);
        }

        // 문단 — text 안의 '\u{1}' 은 컨트롤 자리(16바이트 컨트롤 글자로 바꾼다)
        fn para(&mut self, level: u16, shape: u16, text: &str) {
            let mut head = vec![0u8; 24];
            head[8..10].copy_from_slice(&shape.to_le_bytes());
            self.record(TAG_PARA_HEADER, level, &head);
            let mut body: Vec<u8> = vec![];
            for unit in text.encode_utf16() {
                if unit == 1 {
                    body.extend(11u16.to_le_bytes());
                    body.extend([0u8; 12]);
                    body.extend(11u16.to_le_bytes());
                } else {
                    body.extend(unit.to_le_bytes());
                }
            }
            body.extend(13u16.to_le_bytes()); // 문단 끝
            self.record(TAG_PARA_TEXT, level + 1, &body);
        }

        // 컨트롤 머리 — 이름은 뒤집어 넣는다
        fn control(&mut self, level: u16, id: &[u8; 4]) {
            self.record(TAG_CTRL_HEADER, level, &[id[3], id[2], id[1], id[0], 0, 0, 0, 0]);
        }

        // 문단 묶음 머리 — 칸이면 (행, 열, 행 병합, 열 병합, 제목 셀)
        fn list(&mut self, level: u16, cell: Option<(u16, u16, u16, u16, bool)>) {
            let mut body = vec![0u8; 34];
            if let Some((row, col, row_span, col_span, is_title)) = cell {
                let property: u32 = if is_title { 1 << 18 } else { 0 };
                body[4..8].copy_from_slice(&property.to_le_bytes());
                for (at, value) in [(8, col), (10, row), (12, col_span), (14, row_span)] {
                    body[at..at + 2].copy_from_slice(&value.to_le_bytes());
                }
            }
            self.record(TAG_LIST_HEADER, level, &body);
        }

        // 표 — level 은 표가 놓인 문단의 깊이. cells = (행, 열, 행 병합, 열 병합, 제목 셀, 글)
        fn table(&mut self, level: u16, n_rows: u16, n_cols: u16, cells: &[(u16, u16, u16, u16, bool, &str)]) {
            self.para(level, PLAIN, "\u{1}");
            self.control(level + 1, b"tbl ");
            self.table_size(level + 2, n_rows, n_cols);
            for &(row, col, row_span, col_span, is_title, text) in cells {
                self.list(level + 2, Some((row, col, row_span, col_span, is_title)));
                self.para(level + 2, PLAIN, text);
            }
        }

        fn table_size(&mut self, level: u16, n_rows: u16, n_cols: u16) {
            let mut body = vec![0u8; 22];
            body[4..6].copy_from_slice(&n_rows.to_le_bytes());
            body[6..8].copy_from_slice(&n_cols.to_le_bytes());
            self.record(TAG_TABLE, level, &body);
        }
    }

    // DocInfo — 문단 모양 셋: 보통 · 개요 1수준 · 글머리표 2수준
    fn sample_doc_info() -> Vec<u8> {
        let mut maker = Maker::default();
        for property in [0u32, 1 << 23, 3 << 23 | 1 << 25] {
            maker.record(TAG_PARA_SHAPE, 0, &property.to_le_bytes());
        }
        maker.bytes
    }

    // HWP5 파일 쓰기 — flags 비트 0 = 압축
    fn write_hwp(path: &std::path::Path, flags: u32, section: &[u8]) {
        let pack = |data: &[u8]| -> Vec<u8> {
            if flags & 1 == 0 {
                return data.to_vec();
            }
            let mut encoder = flate2::write::DeflateEncoder::new(vec![], flate2::Compression::default());
            encoder.write_all(data).unwrap();
            encoder.finish().unwrap()
        };
        let mut header = b"HWP Document File".to_vec();
        header.resize(32, 0);
        header.extend([0, 0, 5, 5]); // 판 5.5.0.0
        header.extend(flags.to_le_bytes());
        header.resize(256, 0);
        let mut file = cfb::create(path).unwrap();
        file.create_stream("/FileHeader").unwrap().write_all(&header).unwrap();
        file.create_stream("/DocInfo").unwrap().write_all(&pack(&sample_doc_info())).unwrap();
        file.create_storage("/BodyText").unwrap();
        file.create_stream("/BodyText/Section0").unwrap().write_all(&pack(section)).unwrap();
        file.flush().unwrap();
    }

    // 구역 글자 → 문서(임시 파일을 거쳐 진입점으로 읽는다)
    fn read(name: &str, flags: u32, section: &[u8]) -> Result<Document, String> {
        let path = std::env::temp_dir().join(format!("sdp_hwp_{}_{}.hwp", std::process::id(), name));
        write_hwp(&path, flags, section);
        let result = extract(&path.to_string_lossy(), "시험");
        std::fs::remove_file(&path).ok();
        result
    }

    // 블록 → (종류, 글) — 표는 행을 / 로, 칸을 , 로
    fn brief(doc: &Document) -> Vec<(&'static str, String)> {
        let mut list = vec![];
        for block in &doc.blocks {
            let text = match &block.rows {
                Some(rows) => rows.iter().map(|r| r.join(",")).collect::<Vec<_>>().join("/"),
                None => block.text.clone(),
            };
            list.push((block.kind, text));
        }
        list
    }

    // US1 — 병합 칸은 세로로 되풀이 · 가로로 첫 칸만, 문단 – 표 – 문단 순서, 제목 셀
    #[test]
    fn table_with_merged_cells_keeps_order() {
        let mut m = Maker::default();
        m.para(0, PLAIN, "앞 문단");
        m.table(0, 3, 3, &[
            (0, 0, 1, 1, true, "직급"), (0, 1, 1, 2, true, "금액"),
            (1, 0, 2, 1, false, "직원"), (1, 1, 1, 1, false, "20,000"), (1, 2, 1, 1, false, "가"),
            (2, 1, 1, 1, false, "25,000"), (2, 2, 1, 1, false, "나"),
        ]);
        m.para(0, PLAIN, "뒤 문단");
        for flags in [0, 1] {
            let doc = read(&format!("merged{}", flags), flags, &m.bytes).unwrap();
            assert_eq!(brief(&doc), vec![
                (B::PARAGRAPH, "앞 문단".to_string()),
                (B::TABLE, "직급,금액,/직원,20,000,가/직원,25,000,나".to_string()),
                (B::PARAGRAPH, "뒤 문단".to_string()),
            ]);
            assert_eq!(doc.blocks[1].header_rows, 1);
            assert!(doc.warnings.is_empty());
        }
    }

    // US1 — 문단 가운데 놓인 표: 앞의 글 › 표 › 뒤의 글
    #[test]
    fn table_inside_a_paragraph_splits_text() {
        let mut m = Maker::default();
        m.para(0, PLAIN, "앞글\u{1}뒷글");
        m.control(1, b"tbl ");
        m.table_size(2, 1, 2);
        for (col, text) in [(0, "가"), (1, "나")] {
            m.list(2, Some((0, col, 1, 1, false)));
            m.para(2, PLAIN, text);
        }
        let doc = read("inline", 1, &m.bytes).unwrap();
        assert_eq!(brief(&doc), vec![(B::PARAGRAPH, "앞글".into()), (B::TABLE, "가,나".into()), (B::PARAGRAPH, "뒷글".into())]);
    }

    // US1 — 한 칸짜리 표는 문단, 그 안의 진짜 표는 표로 살아난다. 여러 칸 표 안의 표는 행을 한 줄로
    #[test]
    fn single_cell_and_nested_tables() {
        let mut m = Maker::default();
        m.para(0, PLAIN, "\u{1}");
        m.control(1, b"tbl ");
        m.table_size(2, 1, 1);
        m.list(2, Some((0, 0, 1, 1, false)));
        m.para(2, OUTLINE_1, "상자 글");
        m.table(2, 1, 2, &[(0, 0, 1, 1, false, "가"), (0, 1, 1, 1, false, "나")]);
        m.para(0, PLAIN, "\u{1}");
        m.control(1, b"tbl ");
        m.table_size(2, 1, 2);
        m.list(2, Some((0, 0, 1, 1, false)));
        m.table(2, 1, 2, &[(0, 0, 1, 1, false, "다"), (0, 1, 1, 1, false, "라")]);
        m.list(2, Some((0, 1, 1, 1, false)));
        m.para(2, PLAIN, "마");
        let doc = read("nested", 1, &m.bytes).unwrap();
        assert_eq!(brief(&doc), vec![(B::PARAGRAPH, "상자 글".into()), (B::TABLE, "가,나".into()), (B::TABLE, "다 라,마".into())]);
    }

    // US1 — 칸 주소가 겹치거나 벗어나면 글만 남기고 경고한다
    #[test]
    fn broken_cell_address_keeps_text() {
        for (name, row, col) in [("overlap", 0, 0), ("outside", 7, 0)] {
            let mut m = Maker::default();
            m.table(0, 1, 2, &[(0, 0, 1, 1, false, "가"), (row, col, 1, 1, false, "나")]);
            let doc = read(name, 1, &m.bytes).unwrap();
            assert_eq!(brief(&doc), vec![(B::PARAGRAPH, "가".into()), (B::PARAGRAPH, "나".into())]);
            assert!(doc.warnings[0].contains("칸 주소"));
        }
    }

    // US2 — 머리말 · 꼬리말(표 포함)은 청크에서 빠지는 종류, 각주는 끝으로, 개요는 제목, 글상자는 제자리
    #[test]
    fn marginal_notes_outline_and_text_box() {
        let mut m = Maker::default();
        m.para(0, PLAIN, "\u{1}\u{1}본문\u{1}이다\u{1}");
        m.control(1, b"head");
        m.list(2, None);
        m.para(2, PLAIN, "○○공단 여비규정");
        m.table(2, 1, 2, &[(0, 0, 1, 1, false, "문서번호"), (0, 1, 1, 1, false, "가-1")]);
        m.control(1, b"foot");
        m.list(2, None);
        m.para(2, PLAIN, "꼬리말 글");
        m.control(1, b"fn  ");
        m.list(2, None);
        m.para(2, PLAIN, "각주 글");
        m.control(1, b"gso ");
        m.record(76, 2, &[0; 8]); // 그리기 개체 속성
        m.list(3, None);
        m.para(3, PLAIN, "글상자 글");
        m.para(0, OUTLINE_1, "개요 제목");
        m.para(0, BULLET_2, "글머리 항목");
        let doc = read("marginal", 1, &m.bytes).unwrap();
        assert_eq!(brief(&doc), vec![
            (B::HEADER, "○○공단 여비규정".into()), (B::HEADER, "문서번호 가-1".into()), (B::FOOTER, "꼬리말 글".into()),
            (B::PARAGRAPH, "본문이다".into()), (B::PARAGRAPH, "글상자 글".into()),
            (B::HEADING, "개요 제목".into()), (B::LIST_ITEM, "글머리 항목".into()),
            (B::HEADING, "각주".into()), (B::NOTE, "각주 글".into()),
        ]);
        assert_eq!((doc.blocks[5].level, doc.blocks[6].level), (1, 2));
        assert!(doc.blocks[7].synthetic);
        assert!(doc.warnings[0].starts_with("자동 번호 문단 1개"));
    }

    // 묶음 빈칸 · 붙임표 · 탭 — 옛 평문 추출은 묶음 빈칸을 16바이트로 잘못 보아 뒤 글자를 잃었다
    #[test]
    fn special_characters_do_not_eat_text() {
        let mut m = Maker::default();
        m.para(0, PLAIN, "가\u{1e}나\u{1f}다\u{18}라");
        let doc = read("special", 1, &m.bytes).unwrap();
        assert_eq!(doc.blocks[0].text, "가 나 다-라");
    }

    // 암호 · 배포용 문서는 Err, 긴 레코드는 읽고, 잘린 레코드는 읽은 데까지 + 경고
    #[test]
    fn protected_long_and_cut_files() {
        let mut m = Maker::default();
        m.para(0, PLAIN, &"가".repeat(5000)); // 1만 바이트 → 긴 머리
        assert_eq!(read("encrypted", 3, &m.bytes).unwrap_err(), "HWP5 암호화 문서");
        assert!(read("dist", 5, &m.bytes).unwrap_err().contains("배포용"));
        let doc = read("long", 1, &m.bytes).unwrap();
        assert_eq!(doc.blocks[0].text.chars().count(), 5000);
        m.record(TAG_PARA_HEADER, 0, &[0; 24]);
        m.bytes.truncate(m.bytes.len() - 3);
        let doc = read("cut", 1, &m.bytes).unwrap();
        assert_eq!(doc.blocks.len(), 1);
        assert!(doc.warnings[0].contains("레코드가 깨짐"));
    }

    // 표 안의 표가 수백 겹이어도 멈추지 않고 글을 남긴다
    #[test]
    fn very_deep_nesting_is_flattened() {
        let mut m = Maker::default();
        for depth in 0..300u16 {
            let level = depth * 2;
            m.para(level, PLAIN, "\u{1}");
            m.control(level + 1, b"tbl ");
            m.table_size(level + 2, 1, 1);
            m.list(level + 2, Some((0, 0, 1, 1, false)));
        }
        m.para(600, PLAIN, "맨 안쪽");
        let doc = read("deep", 1, &m.bytes).unwrap();
        assert_eq!(doc.blocks[0].text, "맨 안쪽");
        assert!(doc.warnings[0].contains("깊이"));
    }

    //------------------------------------------------------------------
    // 시험 문서 tests/samples/규정_예시.hwp 만들기 — 이름 · 번호는 모두 지어낸 것
    //=> 실행: cargo test -p sdp-core write_hwp_sample -- --ignored
    //   우리 파서 시험용으로 필요한 레코드만 넣었다. 한글 프로그램으로 여는 문서가 아니다.
    //------------------------------------------------------------------
    #[test]
    #[ignore]
    fn write_hwp_sample() {
        let mut m = Maker::default();
        m.para(0, PLAIN, "\u{1}여비규정");
        m.control(1, b"head");
        m.list(2, None);
        m.para(2, PLAIN, "○○공단 여비규정");
        m.table(0, 2, 3, &[
            (0, 0, 1, 1, false, "기안자"), (0, 1, 1, 1, false, "검토자"), (0, 2, 1, 1, false, "승인자"),
            (1, 0, 1, 1, false, "홍길동"), (1, 1, 1, 1, false, "김철수"), (1, 2, 1, 1, false, "남궁민수"),
        ]);
        m.para(0, PLAIN, "제1장 총칙");
        m.para(0, PLAIN, "제1조(목적) 이 규정은 임직원의 여비 지급에 관한 사항을 정함을 목적으로 한다.");
        m.para(0, PLAIN, "제2조(정의) ① 이 규정에서 “여비”란 운임 · 일비 · 숙박비 · 식비를 말한다.");
        m.para(0, PLAIN, "제3조(담당자의 책임) 담당자는 총무부장이 지정한다.");
        m.para(0, PLAIN, "제2장 국내여비");
        m.para(0, PLAIN, "제4조(신청) 여비는 담당자(홍길동, 010-1234-5678)에게 신청한다. 이메일은 travel@example.com 이다.");
        m.para(0, PLAIN, "제5조(문의) 대표전화 02-1234-5000 또는 콜센터 1588-0000 으로 문의한다.");
        m.para(0, PLAIN, "제6조(여비의 지급) 여비는 별표 1에 따라 지급한다.\u{1}");
        m.control(1, b"fn  ");
        m.list(2, None);
        m.para(2, PLAIN, "공무원 여비 규정을 참고하였다.");
        m.para(0, PLAIN, "부칙");
        m.para(0, PLAIN, "이 규정은 2027년 1월 1일부터 시행한다.");
        m.para(0, PLAIN, "[별표 1] 국내여비 지급기준표");
        m.table(0, 4, 4, &[
            (0, 0, 1, 1, true, "직급"), (0, 1, 1, 1, true, "일비"), (0, 2, 1, 1, true, "식비"), (0, 3, 1, 1, true, "숙박비"),
            (1, 0, 1, 1, false, "임원"), (1, 1, 1, 1, false, "25,000"), (1, 2, 1, 1, false, "25,000"), (1, 3, 3, 1, false, "실비"),
            (2, 0, 1, 1, false, "직원"), (2, 1, 1, 1, false, "20,000"), (2, 2, 1, 1, false, "20,000"),
            (3, 0, 1, 1, false, "계약직"), (3, 1, 1, 1, false, "20,000"), (3, 2, 1, 1, false, "20,000"),
        ]);
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/samples/규정_예시.hwp");
        write_hwp(std::path::Path::new(path), 1, &m.bytes);
    }
}
