# Tasks: HWPX · DOC 조문 인식과 남는 쪽 번호 제거

- **Feature ID**: SDP-002 · **스펙**: [spec.md](spec.md) · **계획**: [plan.md](plan.md)
- **작성일**: 2026-12-31 · **상태**: 구현함 (0.8.0) (16/19) · **기준 커밋**: `e7b4799` · **백로그 ID**: 없음
- **MVP**: Phase 1 ~ 3 (US1 조문 인식)

형식: `- [ ] T번호 [P] [US] 설명 — 파일` · [P] = 함께 해도 됨 · 주석은 `[bong][YYYY-MM-DD]` 와 SDP-002

## Phase 1: Setup

- [x] T001 0.7.0 기준 결과와 PDF 정답지 점수 저장 — work/sdp002_base (git 밖)
- [ ] T002 [P] 공개 HWPX · DOC · DOCX 규정 12건 이상으로 제목 정답지 만들기, 기관 단위로 dev / holdout 나누기 — tests/gold/article/ → **남음**: 만들지 않음. PDF 정답지로 만든 DOCX 로 대신 잼
- [x] T003 [P] 철도공사 PDF 에서 쪽 번호가 남는 까닭 확인하고 plan 고치기 — specs/SDP-002-article-headings/plan.md

## Phase 2: Foundational

- [x] T004 [P] 시험: 옵션을 끄면 0.7.0 과 같음 — crates/sdp-core/src/api.rs
- [x] T005 `article_headings` 옵션 — crates/sdp-core/src/config.rs · api.rs · crates/sdp-cli/src/main.rs
- [x] T006 블록 ↔ 줄 목록 바꾸기 — crates/sdp-core/src/docmodel/article.rs · mod.rs

## Phase 3: User Story 1 — 조문 인식 (P1) 🎯 MVP

- [x] T007 [P] [US1] 시험: 한 줄 조문 나누기 · 장 · 부칙 · 별표 수준 · 부칙의 되풀이 번호 — crates/sdp-core/src/docmodel/article.rs
- [x] T008 [P] [US1] 시험: 보고서 인용 · 조사가 붙은 인용 · 표 칸은 그대로 — 같은 파일
- [x] T009 [P] [US1] 시험: 나누기 전후의 글이 같음 — 같은 파일
- [x] T010 [US1] 조문 나누기와 수준 매기기 — 같은 파일
- [x] T011 [US1] `finalize` 에 잇기, 조문 문서면 정규식 폴백 건너뛰기 — crates/sdp-core/src/docmodel/postprocess.rs
- [x] T012 [US1] dev 정답지로 확인하고 틀린 것 고치기 — tests/gold/article/

**체크포인트**: 법령 HWPX 56 / 56, 조문 문서가 아닌 문서의 차이 0건이면 MVP. SDP-001 의 US3 을 시작할 수 있다.

## Phase 4: User Story 2 — 쪽 번호 (P2)

- [x] T013 [P] [US2] 시험: 이어지는 쪽 번호는 지움, 본문 숫자 · 표 · 연도는 남김 — crates/sdp-core/src/docmodel/pdf.rs
- [x] T014 [US2] `edge_kinds` 고치기 — 같은 파일
- [x] T015 [US2] PDF 전체 결과를 견줘 사라진 줄을 하나씩 보기 — work/sdp002_pdf

## Phase 5: Polish

- [ ] T016 holdout 한 번 재기, PDF 정답지 회귀, 시간(SC-002 · SC-006 · SC-007) — tests/gold/article/ → **남음**: 대신 만든 DOCX 의 holdout 과 시간은 쟀음. PDF 정답지로 다시 채점하지 않고, 쪽 번호 말고는 결과가 같은 것으로 확인함
- [x] T017 판 번호 올리기 — crates/sdp-core/src/config.rs
- [ ] T018 세 운영체제 시험 — scripts/release.sh → **남음**: 리눅스는 CentOS 7 에서 단위 시험 173개 통과, 문서 432개 결과가 macOS 와 같음. 윈도우는 처음 만든 DLL 이 여는 순간 멈춰 Rust 1.100.1 로 다시 빌드했다. Wine 에서 예시 문서 18개가 macOS 와 같고, 실제 윈도우(Server 2022, GitHub Actions)에서는 UNI-INDEX 시험을 통해 확인했다. 윈도우 단위 시험은 안 함
- [x] T019 평가보고서 · 사용설명서, README, 위키 카드 고치기 — specs/SDP-002-article-headings/ · README.md

## 의존 관계

Phase 1 → 2 → 3. Phase 4 는 T003 뒤면 Phase 3 과 따로 해도 된다. Phase 5 는 마지막.

**합계**: 19개. **예상 공수(사람이 할 때)**: 4 ~ 5인일, 이 가운데 정답지 만들기 약 1.5인일.
