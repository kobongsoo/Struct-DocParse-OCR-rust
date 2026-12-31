---
type: Concept
title: "이 파서를 쓰는 프로그램"
description: 결과를 바꿀 때 영향을 살필 프로그램과 까닭
checked: e7b4799 + SDP-001 · 002 · 003 작업본 (2026-12-31)
sources:
- ../../README.md
tags:
- deepagent
- UNI-INDEX
- moai_decide
- SimpleRAG
- AgenticRAG
- 영향 범위
- consumers
---

# 쓰는 곳

2026-12-31 에 같은 상위 폴더의 저장소에서 `struct_docparse` 를 찾아 정리했다. 각 저장소의 지금 코드가 맞다.

| 프로그램 | 쓰는 일 | 살필 것 |
|---|---|---|
| deepagent | 색인 · 파일 바로 읽기 · 서식 항목 추출 · 파싱 보기 | 서식 추출은 연락처 칸이 필요하므로 가리기를 켜면 안 됨 |
| UNI-INDEX | 색인 | 파서 옵션이 `rust/src/parser.rs` 에 적혀 있음 |
| moai_decide (`cli_decide`) | 문서 등급 판정 | `legacy` 를 따로 다룸. HWP 가 블록으로 바뀌면 판정을 다시 재야 함. 개인정보가 판정 근거라 가리기를 켜면 안 됨 |
| AgenticRAG | 색인 (설정에 파서 경로가 있음) | 판을 올리면 다시 색인하고 정답률을 다시 잼 |
| SimpleRAG | 색인 | 옛 결과와 글자 하나까지 같은지 견주는 도구가 있음(README '같음 검증') |
| 문서 커넥터(비공개) | 문서 읽기 | 밖으로 주는 글을 따로 가리고 있음 |

# 결과를 바꾸기 전에

1. 바뀌는 형식과 `format` 값을 위 표에서 찾는다.
2. 끄는 옵션을 둔다.
3. 릴리스 글에 다시 재야 할 프로그램을 적는다.

관련 스펙: [SDP-001](<SDP-001-hwp-structure.md>) · [SDP-003](<SDP-003-privacy-mask.md>)
