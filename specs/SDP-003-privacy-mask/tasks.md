# Tasks: 개인정보 가리기 (MoAI-pii 연결 · 실명 · 대표번호 예외)

- **Feature ID**: SDP-003 · **스펙**: [spec.md](spec.md) · **계획**: [plan.md](plan.md)
- **작성일**: 2026-12-31 · **상태**: 구현함 (0.8.0) (25/27) · **기준 커밋**: `e7b4799` · **백로그 ID**: 없음
- **MVP**: Phase 1 ~ 3 (US1 연락처 · 고유번호). 운영에 켜는 것은 US3 까지 끝난 뒤

형식: `- [ ] T번호 [P] [US] 설명 — 파일` · [P] = 함께 해도 됨 · 주석은 `[bong][YYYY-MM-DD]` 와 SDP-003

## Phase 1: Setup

- [x] T001 0.7.0(또는 바로 앞 판) 기준 결과 저장 — work/sdp003_base (git 밖)
- [ ] T002 MoAI-pii 라이선스를 정하고 표기 — MoAI-pii 저장소 · third_party/README.md → **남음**: 표기는 했음(third_party/README.md). 라이선스는 사용자가 정해야 함
- [ ] T003 `moaipii` 의존성을 커밋 고정으로 넣고 세 운영체제 · 인터넷 없는 빌드 확인 — crates/sdp-core/Cargo.toml → **남음**: 커밋 고정, 세 운영체제 빌드, 소스를 미리 받아 둔(cargo vendor) 오프라인 빌드는 됨. 리눅스는 CentOS 7 에서 단위 시험 173개 통과, 문서 432개 결과가 macOS 와 같음. 윈도우는 처음 만든 DLL 이 여는 순간 멈춰 Rust 1.100.1 로 다시 빌드했다. Wine 에서 예시 문서 18개가 macOS 와 같고, 실제 윈도우(Server 2022, GitHub Actions)에서는 UNI-INDEX 시험을 통해 확인했다. 윈도우 단위 시험은 안 함
- [x] T004 [P] 지어낸 정답지: 번호 200개 · 실명 문장과 결재란 · 대표번호 · 조문 번호와 날짜, dev / holdout — tests/gold/privacy/

## Phase 2: Foundational

- [x] T005 [P] 시험: 펴고 되돌리면 원래 문서와 같음(표 · 여러 줄 · 이모지) — crates/sdp-core/src/privacy/flat.rs
- [x] T006 [P] 시험: 옵션 읽기 · 모르는 종류는 오류 · 끄면 옛 결과 — crates/sdp-core/src/api.rs
- [x] T007 `CallOpts.privacy` 와 설정 — crates/sdp-core/src/api.rs · privacy/mod.rs
- [x] T008 펴기 · 되돌림 지도 — crates/sdp-core/src/privacy/flat.rs

## Phase 3: User Story 1 — 연락처 · 고유번호 (P1) 🎯 MVP

- [x] T009 [P] [US1] 시험: 블록 · Markdown · 청크 · 제목 · 평문에 원문 0건 — crates/sdp-core/src/privacy/mod.rs
- [x] T010 [P] [US1] 시험: 머리글 아래 계좌, 칸을 넘는 검출은 그대로, 행 · 열 수 유지 — 같은 파일
- [x] T011 [P] [US1] 시험: 검사 실패면 오류이고 오류 글에 원문 없음 — 같은 파일
- [x] T012 [US1] 찾아서 바꾸기, 표 글 다시 만들기 — 같은 파일
- [x] T013 [US1] `parse` 의 두 길에 잇고 결과 요약 붙이기 — crates/sdp-core/src/api.rs
- [x] T014 [US1] CLI `--privacy` 와 파이썬 `privacy=` — crates/sdp-cli/src/main.rs · bindings/python/struct_docparse.py · struct_docparse_safe.py · struct_docparse_worker.py

**체크포인트**: SC-001 의 시험에서 원문 0건이면 MVP.

## Phase 4: User Story 3 — 대표번호 (P2)

- [x] T015 [P] [US3] 시험: 대표 · 콜센터는 남김, 휴대전화 · 담당자 직통은 가림, 남길 목록 — crates/sdp-core/src/privacy/phones.rs
- [x] T016 [US3] 예외 규칙 — 같은 파일
- [x] T017 [US3] 남긴 건수 요약 — crates/sdp-core/src/privacy/mod.rs

## Phase 5: User Story 2 — 실명 (P2)

- [x] T018 [P] [US2] 시험: 문장 · 오른쪽 칸 · 아래 칸 · 두 글자 · 복성 · 띄어 쓴 이름 — crates/sdp-core/src/privacy/names.rs
- [x] T019 [P] [US2] 시험: 직급 · 부서 · 조 제목 · 일반 낱말은 그대로 — 같은 파일
- [x] T020 [US2] 이름표 · 성씨 · 제외 낱말 — 같은 파일
- [x] T021 [US2] 표의 이웃 칸 찾기 — 같은 파일
- [x] T022 [US2] dev 정답지로 규칙 다듬기 — tests/gold/privacy/

## Phase 6: Polish

- [x] T023 holdout 한 번 재기, 공개 규정의 잘못 가림, 시간(SC-002 ~ SC-006) — tests/gold/privacy/
- [x] T024 로그 · 경고 · 오류에 원문이 없는지 찾기 — crates/sdp-core/src/
- [x] T025 자바 · PHP · Rust 바인딩 예제에 옵션 설명 — bindings/ · doc/
- [x] T026 평가보고서 · 사용설명서(놓칠 수 있음, OCR 캐시, 다시 색인), 위키 카드 — specs/SDP-003-privacy-mask/
- [x] T027 deepagent · UNI-INDEX 에 넘길 연결 안내 쓰기 — specs/SDP-003-privacy-mask/연결안내.md

## 의존 관계

Phase 1 → 2 → 3 → 4 · 5. Phase 4 와 5 는 따로 해도 되지만, 같은 문장의 이름표 판정(FR-006)은 T020 과 합쳐 다시 시험한다. 결재란이 든 HWP 는 SDP-001 의 US1 뒤에 확인한다.

**합계**: 27개. **예상 공수(사람이 할 때)**: 7 ~ 8인일, 이 가운데 정답지 만들기 약 2인일.
