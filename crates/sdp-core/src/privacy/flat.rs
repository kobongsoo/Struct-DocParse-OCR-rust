//------------------------------------------------------------------
// 문서 ↔ 한 줄로 편 글 (SDP-003)
//=> 개인정보 검출기(MoAI-pii)는 평문만 받는다. 표의 `계좌번호` 머리글 아래 숫자처럼 옆 글을 봐야 아는 값이 있어
//   칸마다 따로 검사하지 않고, 문서 전체를 글 하나로 펴서 검사한 뒤 원래 자리로 되돌린다.
//    - 블록 사이 · 표의 행 사이 = 줄바꿈, 표의 칸 사이 = 탭
//    - 조각(Piece)마다 어디서 왔는지와 편 글 안의 바이트 자리를 적는다
//   편 글의 조각은 원래 글과 바이트 길이가 같다(칸 안의 줄바꿈 · 탭만 빈칸 한 글자로 바꾼다)
//   → 편 글에서 찾은 자리를 원래 글에 그대로 쓸 수 있다.
//------------------------------------------------------------------

use crate::docmodel::blocks::Document;

// 조각이 온 자리
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Raw,                                                // 평문 문서의 raw_text
    Block { block: usize },                             // 블록 글
    Cell { block: usize, row: usize, col: usize },      // 표의 칸
}

// 조각 하나 — start..end 는 편 글의 바이트 자리
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    pub place: Place,
    pub start: usize,
    pub end: usize,
}

// 편 글과 되돌림 지도(조각은 자리 순서)
pub struct Flat {
    pub text: String,
    pub pieces: Vec<Piece>,
}

impl Flat {
    // 조각의 글
    pub fn piece_text(&self, piece: &Piece) -> &str {
        &self.text[piece.start..piece.end]
    }

    //------------------------------------------------------------------
    // start..end 와 겹치는 조각 번호들 — 하나면 그 조각 안에 든 값, 둘 이상이면 칸 · 문단을 넘는 값
    //------------------------------------------------------------------
    pub fn touched(&self, start: usize, end: usize) -> std::ops::Range<usize> {
        let first = self.pieces.partition_point(|p| p.end <= start);
        let last = self.pieces.partition_point(|p| p.start < end);
        first..last.max(first)
    }
}

//------------------------------------------------------------------
// 문서 펴기
//
// -in: doc = 추출을 모두 마친 문서
//
// -out: Flat
//------------------------------------------------------------------
pub fn flatten(doc: &Document) -> Flat {
    let mut flat = Flat { text: String::new(), pieces: vec![] };
    if let Some(raw) = &doc.raw_text {
        push(&mut flat, Place::Raw, raw);
        flat.text.push('\n');
    }
    for (block, item) in doc.blocks.iter().enumerate() {
        let Some(rows) = &item.rows else {
            push(&mut flat, Place::Block { block }, &item.text);
            flat.text.push('\n');
            continue;
        };
        for (row, cells) in rows.iter().enumerate() {
            for (col, cell) in cells.iter().enumerate() {
                if col > 0 {
                    flat.text.push('\t');
                }
                // 칸 안의 줄바꿈 · 탭은 칸 · 행의 경계로 보이지 않게 빈칸으로(모두 1바이트라 자리가 그대로다)
                push(&mut flat, Place::Cell { block, row, col }, &cell.replace(['\n', '\r', '\t'], " "));
            }
            flat.text.push('\n');
        }
    }
    flat
}

// 조각 하나 붙이기
fn push(flat: &mut Flat, place: Place, text: &str) {
    let start = flat.text.len();
    flat.text.push_str(text);
    flat.pieces.push(Piece { place, start, end: flat.text.len() });
}

//------------------------------------------------------------------
// 글의 여러 자리를 한 번에 바꾸기 — 뒤에서부터 바꿔 앞의 자리가 밀리지 않게 한다
//
// -in: text  = 원래 글
// -in: edits = (시작, 끝, 새 글) — 겹치지 않고 자리 순서로
//------------------------------------------------------------------
pub fn replace_all(text: &str, edits: &[(usize, usize, String)]) -> String {
    let mut result = text.to_string();
    for (start, end, new_text) in edits.iter().rev() {
        result.replace_range(*start..*end, new_text);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docmodel::blocks::{self as B, Block};

    // 펴고 되돌리면 원래 글 — 표 · 여러 줄 · 이모지
    #[test]
    fn flatten_keeps_byte_positions() {
        let mut doc = Document::new("docx", "시험");
        doc.blocks.push(Block::new(B::PARAGRAPH, "첫 줄\n둘째 줄 😀"));
        doc.blocks.push(Block::table(vec![vec!["가\n나".into(), "".into()], vec!["다".into(), "라\t마".into()]], 1));
        let flat = flatten(&doc);
        assert_eq!(flat.text, "첫 줄\n둘째 줄 😀\n가 나\t\n다\t라 마\n");
        for piece in &flat.pieces {
            let original = match piece.place {
                Place::Block { block } => doc.blocks[block].text.clone(),
                Place::Cell { block, row, col } => doc.blocks[block].rows.as_ref().unwrap()[row][col].clone(),
                Place::Raw => unreachable!(),
            };
            assert_eq!(flat.piece_text(piece).len(), original.len());
        }
        let at = flat.text.find('다').unwrap();
        let touched = flat.touched(at, at + 3);
        assert_eq!(flat.pieces[touched.start].place, Place::Cell { block: 1, row: 1, col: 0 });
        assert_eq!(touched.len(), 1);
        let across = flat.touched(at, flat.text.find('라').unwrap() + 3);
        assert_eq!(across.len(), 2);
        assert_eq!(replace_all("가나다라", &[(0, 3, "A".into()), (6, 9, "BC".into())]), "A나BC라");
    }
}
