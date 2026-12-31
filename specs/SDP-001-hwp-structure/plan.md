# Implementation Plan: HWP 구조 읽기 (표 · 머리말 · 조문)

- **Feature ID**: SDP-001 · **스펙**: [spec.md](spec.md) · **작업**: [tasks.md](tasks.md)
- **작성일**: 2026-12-31 · **상태**: 구현함 (0.8.0) · **기준 커밋**: `e7b4799` · **백로그 ID**: 없음

## Summary

새 파서 `docmodel/hwp.rs` 를 만들어 확장자 표(`docmodel/mod.rs` 의 `parser_for`)에 `.hwp` 를 더한다. HWP5 레코드의 깊이를 따라 문단과 컨트롤을 훑고, 표는 이미 있는 `docmodel/tables.rs` 로 펼친다. 실패하면 지금처럼 `legacy.rs` 의 `hwp5_text` 로 돌아간다.

## Technical Context

- **언어**: Rust 2021. **새 의존성 없음**(`cfb` · `flate2` 를 이미 씀)
- **대상**: Windows x64 · 리눅스 x64 · macOS arm64
- **시험**: `cargo test -p sdp-core`, `sdp dump` · `sdp compare`
- **제약**: ABI 1 유지. 문서 글을 밖으로 보내지 않음. 실제 문서는 `tests/private/` 에만

## Constitution Check

이 저장소에는 따로 정한 원칙 문서가 없어 README 와 지금 코드의 관례를 따른다.

| 관례 | 이 계획 | 판정 |
|---|---|---|
| 결과가 바뀌면 `blocks_version` 을 올림 | 11 → 12 | 맞음 |
| 끄는 옵션을 두어 옛 결과와 견줌 | `hwp.structure` | 맞음 |
| 규칙은 dev 로 정하고 holdout 은 마지막에 한 번 | 정답지를 문서 단위로 나눔 | 맞음 |
| 구조 파서 실패 → 기존 추출 | `extract_document` 의 흐름 그대로 | 맞음 |
| 주석 `[bong][날짜]` · 한글 상세 주석 | 새 코드 전부 | 맞음 |

## Project Structure

```text
crates/sdp-core/src/
├── docmodel/
│   ├── hwp.rs          # 새: HWP5 → 블록 (레코드 훑기 · 문단 · 표 · 컨트롤)
│   ├── mod.rs          # 고침: parser_for 에 .hwp, 옵션 확인, 암호 문서는 폴백하지 않음
│   └── tables.rs       # 그대로 씀: new_grid · place · finish · header_rows
├── legacy.rs           # 고침: hwp5_text 의 스트림 열기 · 글자 풀기를 hwp.rs 와 함께 쓰게 뗌 (결과는 그대로)
├── config.rs           # 고침: Options.hwp_structure (기본 true), BLOCKS_VERSION 12
└── api.rs              # 고침: hwp.structure 옵션 읽기
crates/sdp-cli/src/main.rs     # 고침: --no-hwp-structure
tests/samples/                 # 새 파일: 표 · 머리말 · 각주 · 개요가 든 지어낸 HWP (만드는 도구가 없어 한글에서 직접 저장)
README.md · doc/               # 고침: 형식 표에서 hwp 를 블록 쪽으로
```

## Phase 0 Research

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| 직접 읽는다 | 지금 코드가 이미 스트림을 풀고 레코드를 돈다. 칸 주소로 326 / 326 복원을 확인함 | HWP → HWPX 변환: 한글 설치나 다른 프로그램이 필요함 |
| 레코드의 깊이로 묶는다 | 표 안의 표 · 칸 속 문단이 깊이로 드러남 | 레코드를 평평하게 읽고 추측: 지금의 문제가 그대로 남음 |
| 합친 칸은 `tables.rs` 규칙 | HWPX 와 결과가 같아야 함 | HTML 표로 합침 유지: 청킹 · Markdown 을 모두 바꿔야 함 |
| 배포용 문서는 뒤로 | 표본이 없어 확인할 수 없음 | 함께 구현: 시험하지 못한 코드가 됨 |

### 읽을 레코드

| 태그 | 이름 | 쓰는 것 |
|---|---|---|
| 25 (DocInfo) | PARA_SHAPE | 속성의 23 ~ 24비트 = 없음 · 개요 · 번호 · 글머리표, 25 ~ 27비트 = 수준 |
| 66 | PARA_HEADER | 문단 모양 번호 |
| 67 | PARA_TEXT | 글, 컨트롤이 놓인 자리 |
| 71 | CTRL_HEADER | `tbl ` · `head` · `foot` · `fn  ` · `en  ` · `gso ` |
| 72 | LIST_HEADER | 칸이면 8바이트부터 열 · 행 · 합친 열 수 · 합친 행 수 (각 2바이트) |
| 77 | TABLE | 4바이트부터 행 수 · 열 수 (각 2바이트) |

표의 레코드와 칸 주소, 문단 종류 비트는 시험 코드로 읽어 봤다. **수준 비트와 '제목 셀' 표시는 아직 확인하지 못했으므로** T004 에서 한글이 저장한 문서로 먼저 확인한다. 제목 셀을 읽지 못하면 `tables::header_rows` 의 추측을 쓴다.

## Phase 1 Design

### 흐름

1. `FileHeader` 를 보고 암호 → 오류, 배포용 → 경고 뒤 폴백.
2. `DocInfo` 에서 문단 모양 번호 → (종류, 수준) 표를 만든다.
3. `BodyText/SectionN` 을 번호 순서로 풀어 레코드 나무를 만든다.
4. 문단을 돌며 글을 모으다가 컨트롤 자리를 만나면 앞의 글을 블록으로 내고 컨트롤을 처리한다. `hwpx.rs` 의 `Walker` 와 같은 모양이다.
5. 끝에 각주를 붙이고 `postprocess::finalize` 로 넘긴다.

### 안전

- 레코드 크기 · 깊이 · 칸 주소를 쓰기 전에 모두 범위를 확인한다.
- 상한: 압축을 푼 크기, 겹친 깊이, 표의 칸 수. 값은 T010 에서 기준 문서의 최댓값을 재고 정한다.
- `extract_document` 가 이미 파서의 패닉을 잡는다. 메모리 고갈은 잡지 못하므로 위 상한이 필요하다.

### 옵션

```json
{"hwp": {"structure": false}}
```

### quickstart

```bash
cargo test --release -p sdp-core hwp
target/release/sdp md tests/samples/규정_예시.hwp
```

표가 `| … |` 로 나오고 머리말이 보이지 않으면 된다.

## Complexity Tracking

예외 없음. 새 파일 하나와 옵션 하나를 더한다.

## 위험과 대책

| 위험 | 대책 |
|---|---|
| HWP 를 `legacy` 로 가정한 프로그램의 결과가 달라짐 | 릴리스 글에 적고 옵션으로 되돌릴 수 있게 함. 등급 판정은 판을 올리기 전에 다시 잼 |
| 처음 보는 컨트롤에서 글을 놓침 | 모르는 컨트롤도 속의 문단은 읽음. SC-003 으로 옛 평문과 견줌 |
| 칸 주소가 겹치거나 빠진 파일 | 격자를 채우지 못하면 경고하고 읽은 순서대로 문단으로 냄 |
| 정답지가 dev 문서에 맞춰짐 | 문서 단위로 나누고 holdout 은 한 번만 잼 |
