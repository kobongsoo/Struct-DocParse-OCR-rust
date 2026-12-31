# Implementation Plan: HWPX · DOC 조문 인식과 남는 쪽 번호 제거

- **Feature ID**: SDP-002 · **스펙**: [spec.md](spec.md) · **작업**: [tasks.md](tasks.md)
- **작성일**: 2026-12-31 · **상태**: 구현함 (0.8.0) · **기준 커밋**: `e7b4799` · **백로그 ID**: 없음

## Summary

`pdfarticle::detect` 는 줄 글만으로 조문 문서를 판정하고, 모양 정보가 없어도 된다(단위 시험이 이미 그렇게 부른다). 그래서 규칙은 그대로 두고, 블록을 줄 목록으로 바꿔 넘기는 공통 단계 `docmodel/article.rs` 를 만든다. 이 단계는 `postprocess::finalize` 에서 정규식 폴백보다 먼저 돈다. 쪽 번호는 `docmodel/pdf.rs` 의 `edge_kinds` 에서 고친다.

## Technical Context

- **언어**: Rust 2021, 새 의존성 없음
- **시험**: `cargo test -p sdp-core`, `sdp dump` · `sdp compare`, 제목 정답지
- **제약**: ABI 1 유지. PDF 의 제목 결과는 바뀌지 않아야 함(쪽 번호만 바뀜)

## Constitution Check

| 관례 (README · 지금 코드) | 이 계획 | 판정 |
|---|---|---|
| 결과가 바뀌면 `blocks_version` 을 올림 | SDP-001 과 함께 내면 12, 따로면 하나씩 | 맞음 |
| 끄는 옵션을 둠 | `article_headings` | 맞음 |
| 규칙은 dev, 점수는 holdout 한 번 | 새 정답지를 기관 단위로 나눔 | 맞음 |
| 주석 `[bong][날짜]` · 한글 상세 주석 | 새 코드 전부 | 맞음 |

## Project Structure

```text
crates/sdp-core/src/
├── docmodel/
│   ├── article.rs      # 새: 블록 → 줄 목록 → pdfarticle::detect → 블록 나누기 · 수준
│   ├── pdfarticle.rs   # 그대로 씀 (규칙의 유일한 자리)
│   ├── postprocess.rs  # 고침: finalize 에 조문 단계, 조문 문서면 heading_fallback 을 건너뜀
│   ├── pdf.rs          # 고침: edge_kinds 의 쪽 번호 판정
│   └── mod.rs          # 고침: 모듈 등록
├── config.rs · api.rs  # 고침: article_headings 옵션, 판 번호
crates/sdp-cli/src/main.rs   # 고침: --no-article-headings
tests/gold/article/          # 새: 공개 규정 정답지
```

## Phase 0 Research

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| `detect` 를 다시 쓴다 | 규칙이 한 곳에만 있어야 형식마다 다르게 자라지 않음 | `structure.rs` 정규식 넓히기: 인용문을 제목으로 잡는 문제를 다시 풀어야 함 |
| 후처리에서 한다 | HWPX · DOC · DOCX · HWP 가 모두 지나는 자리 | 파서마다 넣기: 네 번 만들고 네 번 고침 |
| 정규식 폴백보다 먼저 | 폴백은 제목이 3개 이상이면 돌지 않아 법령 HWPX 를 놓침 | 폴백 뒤: 폴백이 만든 잘못된 제목을 되돌려야 함 |
| 쪽 번호는 숫자가 이어지는지 봄 | 숫자만 보고 지우면 본문 숫자를 잃음 | 가장자리 줄 수만 늘리기: 본문 숫자를 지울 위험 |

**아직 모르는 것**: 철도공사 PDF 에서 `- 1 -` 이 남는 정확한 까닭. 정규식 `PAGE_NO` 는 이 꼴과 맞으므로 후보 줄 고르기(`EDGE_LINES` = 2, 출력 표시 줄이 함께 있음)에서 빠진 것으로 짐작한다. T003 에서 먼저 확인하고, 다르면 이 계획을 고친다.

## Phase 1 Design

### 공통 조문 단계

1. `paragraph` · `list_item` · `heading` 블록만 줄로 편다. 합성 제목과 OCR 블록은 뺀다. 줄마다 (블록 번호, 줄 번호)를 적어 둔다.
2. `LineIn { style: None, … }` 으로 `detect` 를 부른다. 조 제목이 다음 줄로 꺾인 경우는 PDF 줄에서만 생기므로, 블록이 다르면 이어 붙이지 않게 `page` 를 블록마다 다르게 준다.
3. `None` 이면 아무것도 바꾸지 않는다.
4. 조문 머리마다 `heading` 과 나머지 `paragraph` 로 나눈다. 편 · 장 · 절 · 관은 `part_level`, 조는 `article_level`, 부칙 · 별표 · 별지는 `appendix_level` 을 쓴다.
5. 새 제목의 출처는 `regex` 로 적는다. 부르는 프로그램이 이미 아는 값이라 호환된다.

### 쪽 번호

가장자리 후보를 조금 넓게 모으되, 넓힌 줄은 **3쪽 이상에서 숫자가 쪽과 같은 간격으로 늘 때만** `page_number` 로 표시한다. 지금 두 줄 안에서 잡던 것은 그대로 잡는다.

### 옵션

```json
{"article_headings": false}
```

### quickstart

```bash
cargo test --release -p sdp-core article
target/release/sdp md 규정.hwpx | grep '^#'
```

## Complexity Tracking

예외 없음.

## 위험과 대책

| 위험 | 대책 |
|---|---|
| 계약서(조 번호가 있음)의 청크가 달라짐 | 조문 문서로 읽는 것이 맞는 결과다. 릴리스 글에 적음 |
| 이미 잘 읽던 취업규칙 DOC 가 나빠짐 | 56 / 59 · 69 / 72 를 회귀 기준으로 둠 |
| 조마다 절이 생겨 짧은 청크가 늘어남 | 작은 절을 묶는 지금의 청킹 규칙을 쓰고 청크 수 · 길이를 함께 보고함 |
| 본문 숫자를 쪽 번호로 지움 | 연속 조건과 SC-005 |
