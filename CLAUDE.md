# Struct-DocParse-OCR 작업 규칙

## 스펙 찾기

- 기능의 배경이나 스펙을 찾을 때는 `specs/index.md` 를 먼저 읽고, 거기서 고른 문서만 연다.
- `specs/wiki/` 의 카드와 개념 문서는 요약이다. 스펙과 다르면 스펙이 맞고, 지금 동작은 코드가 맞다.

## 스펙을 만들거나 바꿀 때

- 새 스펙은 `specs/SDP-번호-이름/` 에 `spec.md` · `plan.md` · `tasks.md` 로 만든다.
- 같은 작업 안에서 카드, `specs/index.md`, `specs/log.md` 도 고친다. 방법은 `specs/index.md` 의 "문서를 더하거나 고칠 때"에 있다.
- 구현으로 지금 동작이 바뀌면 관련 개념 문서(`specs/wiki/concept-*.md`)도 고친다.
- 진행 상태는 `spec.md` 머리말의 "상태"와 `tasks.md` 에만 적는다.

## 공개 저장소

- 이 저장소는 공개다. 사내 문서 · 고객 이름 · 실제 개인정보 · 사내 서버 주소를 스펙 · 시험 자료 · 보고서에 넣지 않는다.
- 실제 문서는 `tests/private/` 에만 둔다(git 에 올라가지 않음).
