# Implementation Plan: 개인정보 가리기 (MoAI-pii 연결 · 실명 · 대표번호 예외)

- **Feature ID**: SDP-003 · **스펙**: [spec.md](spec.md) · **작업**: [tasks.md](tasks.md)
- **작성일**: 2026-12-31 · **상태**: 구현함 (0.8.0) · **기준 커밋**: `e7b4799` · **백로그 ID**: 없음

## Summary

`api::parse` 에서 글 뽑기 · OCR · 숫자 고치기가 모두 끝난 뒤, 결과 JSON 을 만들기 **전에** `Document` 를 한 번 가린다. 그 뒤의 블록 JSON · Markdown · 청크는 모두 가려진 `Document` 에서 나오므로 따로 처리할 것이 없다. 번호는 MoAI-pii 본체를 Rust 의존성으로 넣어 찾고, 실명과 대표번호 예외는 표의 칸 위치를 아는 이 라이브러리에서 판단한다.

## Technical Context

- **언어**: Rust 2021
- **새 의존성**: `moaipii` 0.1.0. 이 크레이트가 쓰는 것은 `regex` · `once_cell` 뿐이고 둘 다 이미 있다
- **시험**: `cargo test -p sdp-core privacy`, 원문이 남았는지 결과 JSON 을 글자로 찾는 도구
- **제약**: ABI 1 유지, 네트워크 없음, 원래 값을 로그 · 오류에 남기지 않음

## Constitution Check

| 관례 (README · 지금 코드) | 이 계획 | 판정 |
|---|---|---|
| 새 기능은 기본 꺼짐, 끈 결과는 앞 판과 같음 | 호출 옵션이 있을 때만 돈다 | 맞음 |
| 함께 넣는 것의 라이선스를 밝힘 | **MoAI-pii 에 라이선스가 없음** | 배포 전에 풀어야 함(T002) |
| 빌드에 받을 것이 적음 | 커밋을 고정한 git 의존성. 인터넷이 없는 빌드서버는 `cargo vendor` | 확인 필요(T003) |
| 실제 문서를 올리지 않음 | 정답지의 이름 · 번호는 모두 지어냄 | 맞음 |
| 주석 `[bong][날짜]` · 한글 상세 주석 | 새 코드 전부 | 맞음 |

## Project Structure

```text
crates/sdp-core/
├── Cargo.toml              # 고침: moaipii 의존성 (커밋 고정)
└── src/
    ├── privacy/
    │   ├── mod.rs          # 새: 설정 · 요약 · 진입점 mask_document
    │   ├── flat.rs         # 새: 문서 ↔ 한 줄로 편 글과 되돌림 지도
    │   ├── names.rs        # 새: 이름표 옆 실명
    │   └── phones.rs       # 새: 대표번호 예외
    ├── api.rs              # 고침: CallOpts.privacy, parse 의 두 길(쪽 고르기 · 보통)에서 부름
    └── lib.rs              # 고침: 모듈 등록
crates/sdp-cli/src/main.rs          # 고침: --privacy
bindings/python/struct_docparse.py  # 고침: parse(privacy=…). struct_docparse_safe.py · struct_docparse_worker.py 도 옵션을 넘기는지 확인
tests/gold/privacy/                 # 새: 지어낸 정답지
third_party/README.md               # 고침: MoAI-pii 표기
```

## Phase 0 Research

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| 결과를 만들기 전에 가린다 | 블록 · Markdown · 청크 · 지문이 저절로 서로 맞음. 번호가 청크 경계에서 잘리지 않음 | 청크를 가리기: Markdown 에는 원문이 남음 |
| MoAI-pii 를 의존성으로 | DLL 을 하나 더 배포하지 않음. 둘 다 Rust | 실행할 때 불러오기: 파일이 없을 때의 처리와 배포가 늘어남 |
| 문서 전체를 펴서 한 번 검사 | MoAI-pii 는 탭으로 나뉜 표의 머리글을 보고 계좌를 찾음. 칸마다 검사하면 머리글을 잃음 | 칸마다 검사 |
| 실명 규칙은 이 저장소에 | 결재란은 오른쪽 · 아래 칸을 봐야 하고, 칸 위치는 파서만 앎 | MoAI-pii 에 라벨 추가: 평문만 받아 칸 위치를 모름 |
| 이름표가 있을 때만 실명 | 사전만으로 찾으면 일반 낱말을 많이 가림 | 이름 인식 모델: 크기 · 시간 · 배포가 늘어남. 재현율이 모자라면 2단계에서 검토 |
| 옵션이 있을 때만 켬 | 등급 판정 · 서식 추출이 같은 파서를 씀 | 라이브러리 전체에서 켜기 |

## Phase 1 Design

### 흐름

1. **펴기**: 블록 사이는 줄바꿈, 표의 행은 줄바꿈 · 칸은 탭으로 이어 글 하나를 만든다. 조각마다 (블록, 행, 칸, 시작, 끝)을 적는다. 평문이면 `raw_text` 를, 제목은 따로 검사한다.
2. **번호 찾기**: `moaipii::scan(text, wanted, Opts { values: false, offsets: Byte, .. })`.
3. **예외**: 전화번호마다 휴대전화인지 → 남길 목록 → 사람 이름표 → 기관 이름표 순서로 본다. 연도만 이어진 카드번호 모양은 문서 커넥터(비공개)의 규칙처럼 뺀다.
4. **실명 찾기**: 문장은 이름표 뒤를, 표는 오른쪽 칸과 아래 칸을 본다. 성씨로 시작하는 한글 2 ~ 4자이고 직급 · 부서 · 일반 낱말이 아니어야 한다.
5. **바꾸기**: 겹치면 번호를 먼저 하고, 조각마다 뒤에서부터 바꾼다. 조각을 넘는 검출은 바꾸지 않고 센다.
6. **표 글 다시 만들기**: `rows` 를 바꾼 뒤 `tables::render` 로 `text` 를 맞춘다.

HWP 가 평문으로 나오는 동안에도 문장 규칙은 된다. 결재란의 옆 칸 · 아래 칸은 SDP-001 이 끝나야 된다.

### 호출과 결과

```json
{"privacy": {"types": ["PHONE", "EMAIL", "NAME"], "keep_phones": ["02-1234-5000"]}}
```

`"privacy": true` 는 기본 종류를 뜻한다. 켠 호출의 결과에만 붙는다.

```json
{"privacy": {"version": 1, "types": ["…"], "counts": {"PHONE": 2, "NAME": 1}, "kept": {"PHONE": 1}, "skipped": 0}}
```

### 실패

검사 중의 패닉을 잡아 `EPARSE` 와 "개인정보를 검사하지 못함"만 돌려준다. 글이나 값은 넣지 않는다.

### 부르는 쪽이 할 일 (다른 저장소, 이 스펙의 작업에 넣지 않음)

| 저장소 | 할 일 |
|---|---|
| deepagent | 색인할 때만 옵션을 넘김. `docparse.py` 의 `fingerprint` 에 옵션과 `privacy_version` 을 넣음. 원본 바로 읽기에도 켤지 정함 |
| UNI-INDEX | `parser.rs` 의 `parse` 와 `fingerprint` 에 같은 것을 넣음 |

지문에 넣지 않으면 가리기를 켜도 이미 색인한 문서가 원문 그대로 남는다. 켠 뒤에는 옛 색인 파일과 백업도 확인해야 한다.

### quickstart

```bash
cargo test --release -p sdp-core privacy
target/release/sdp parse tests/samples/규정_예시.hwp --privacy --md --chunk --chars
```

## Complexity Tracking

| 늘어난 것 | 까닭 |
|---|---|
| 외부 저장소 의존 하나 | 20종 검출기를 다시 만들지 않으려고 |

## 위험과 대책

| 위험 | 대책 |
|---|---|
| "모두 가려진다"고 믿음 | 설명서와 결과에 놓칠 수 있음을 적고 정밀도 · 재현율을 공개 |
| 조문 번호 · 날짜를 가림 | SC-004 로 공개 규정에서 확인 |
| 규칙을 고친 뒤 옛 색인이 남음 | `privacy_version` 과 부르는 쪽의 지문 |
| 이름이 아닌 말을 가림 | 이름표 조건, 제외 낱말, 비슷한 말을 넣은 정답지 |
| OCR 캐시의 원문 | 설명서에 적고 캐시를 끄는 방법 안내 |
