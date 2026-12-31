# Tasks: HWP 구조 읽기 (표 · 머리말 · 조문)

- **Feature ID**: SDP-001 · **스펙**: [spec.md](spec.md) · **계획**: [plan.md](plan.md)
- **작성일**: 2026-12-31 · **상태**: 구현함 (0.8.0) (22/27) · **기준 커밋**: `e7b4799` · **백로그 ID**: 없음
- **MVP**: Phase 1 ~ 3 (US1 표 읽기)

형식: `- [ ] T번호 [P] [US] 설명 — 파일` · [P] = 함께 해도 됨 · 주석은 `[bong][YYYY-MM-DD]` 와 SDP-001

## Phase 1: Setup

- [x] T001 0.7.0 기준 결과 저장(HWP 29개 + 공개 시험 문서) — work/sdp001_base (git 밖)
- [ ] T002 [P] 지어낸 시험 HWP 를 한글에서 직접 만들어 저장(사람 손 필요): 표 · 합친 칸 · 표 안의 표 · 머리말 · 꼬리말 · 각주 · 개요 · 글상자 — tests/samples/ → **남음**: 코드로 만든 표본으로 대신함(tests/samples/규정_예시.hwp). 한글에서 저장한 표본은 없음
- [ ] T003 [P] 공개 HWP 10개 이상으로 표 정답지 만들기, 문서 단위로 dev / holdout 나누기, 출처 적기 — tests/gold/hwp/ → **남음**: 만들지 않음. 한글이 넣어 둔 미리보기 글과 대조하는 것으로 대신함
- [ ] T004 수준 비트 · 제목 셀 비트를 T002 문서로 확인해 plan 의 표 고치기 — specs/SDP-001-hwp-structure/plan.md → **남음**: T002 가 없어 한글이 저장한 표본으로는 확인하지 못함

## Phase 2: Foundational

- [x] T005 [P] 시험: 레코드 읽기(긴 크기 · 잘린 끝 · 깊이) — crates/sdp-core/src/docmodel/hwp.rs
- [x] T006 [P] 시험: 옵션을 끄면 옛 결과와 같음 — crates/sdp-core/src/api.rs
- [x] T007 스트림 열기 · 압축 풀기 · 글자 풀기를 함께 쓰게 떼기(옛 결과 그대로) — crates/sdp-core/src/legacy.rs
- [x] T008 `hwp.structure` 옵션 — crates/sdp-core/src/config.rs · api.rs · crates/sdp-cli/src/main.rs
- [x] T009 레코드 나무 만들기 — crates/sdp-core/src/docmodel/hwp.rs
- [x] T010 크기 · 깊이 · 칸 수의 상한 재고 넣기 — crates/sdp-core/src/docmodel/hwp.rs

## Phase 3: User Story 1 — 표 (P1) 🎯 MVP

- [x] T011 [P] [US1] 시험: 4×5 표 · 합친 칸 · 한 칸 표 · 표 안의 표 · 문단과 표의 순서 — crates/sdp-core/src/docmodel/hwp.rs
- [x] T012 [P] [US1] 시험: 칸 주소가 겹치거나 범위를 벗어나면 경고하고 글을 잃지 않음 — 같은 파일
- [x] T013 [US1] 문단 훑기와 컨트롤 자리 맞추기 — 같은 파일
- [x] T014 [US1] 표 → `tables::place` · `finish` → `table` 블록 — 같은 파일
- [x] T015 [US1] `parser_for` 에 `.hwp` 잇기, 암호는 오류 · 배포용은 경고 뒤 폴백 — crates/sdp-core/src/docmodel/mod.rs
- [x] T016 [US1] 표 326개 격자와 글 보존율 재기(SC-001 · SC-003) — tools/hwp_check.py

**체크포인트**: `sdp md` 로 여비표가 표로 보이면 MVP.

## Phase 4: User Story 2 — 머리말 · 각주 · 개요 (P2)

- [x] T017 [P] [US2] 시험: 머리말 · 꼬리말이 청크에 없음, 각주는 끝에, 개요 수준 — crates/sdp-core/src/docmodel/hwp.rs
- [x] T018 [US2] 문단 모양 표 읽기 → `heading` · `list_item` — 같은 파일
- [x] T019 [US2] 머리말 · 꼬리말 · 각주 · 미주 · 글상자 — 같은 파일
- [x] T020 [US2] 자동 번호 문단 개수 경고 — 같은 파일

## Phase 5: User Story 3 — 조문 (P3)

SDP-002 의 Phase 1 ~ 3 이 끝나야 시작한다.

- [x] T021 [P] [US3] 시험: HWP 규정의 조 제목 · 별표 경로 — crates/sdp-core/src/docmodel/article.rs
- [x] T022 [US3] 공통 조문 단계의 대상에 `hwp` 넣기 — crates/sdp-core/src/docmodel/postprocess.rs

## Phase 6: Polish

- [x] T023 깨뜨린 HWP 100개로 멈춤 0건 확인(SC-006) — tools/hwp_check.py
- [x] T024 `BLOCKS_VERSION` 12, 다른 형식 결과 같음 확인(SC-005) — crates/sdp-core/src/config.rs
- [ ] T025 holdout 정답지 한 번 재기, 시간 중앙값 · p90 · 합계(SC-002 · SC-007) — tests/gold/hwp/ → **남음**: 시간은 쟀음. 정답지는 T003 이 없어 재지 못함
- [ ] T026 세 운영체제에서 단위 시험과 시험 문서 비교 — scripts/release.sh → **남음**: 리눅스는 CentOS 7 에서 단위 시험 173개 통과, 문서 432개 결과가 macOS 와 같음. 윈도우는 처음 만든 DLL 이 여는 순간 멈춰 Rust 1.100.1 로 다시 빌드했다. Wine 에서 예시 문서 18개가 macOS 와 같고, 실제 윈도우(Server 2022, GitHub Actions)에서는 UNI-INDEX 시험을 통해 확인했다. 윈도우 단위 시험은 안 함
- [x] T027 평가보고서 · 사용설명서, README 형식 표, 위키 카드 고치기 — specs/SDP-001-hwp-structure/ · README.md

## 의존 관계

Phase 1 → 2 → 3 → 4. Phase 5 는 Phase 3 과 SDP-002 의 MVP 뒤. T023 ~ T025 는 넣기로 한 스토리가 끝난 뒤.

**합계**: 27개. **예상 공수(사람이 할 때)**: 7 ~ 9인일, 이 가운데 정답지 만들기 약 2인일.
