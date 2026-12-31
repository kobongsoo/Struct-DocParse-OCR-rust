---
okf_version: '0.3'
title: Struct-DocParse-OCR 스펙 위키
description: 문서 파서 스펙과 개념 문서의 목록, 찾는 법. 먼저 이 파일을 읽고 필요한 문서만 연다.
---

# 스펙

* [SDP-001 HWP 구조 읽기](<wiki/SDP-001-hwp-structure.md>) - HWP 의 표 · 머리말 · 각주 · 조문을 HWPX 처럼 블록으로 읽음. 실패하면 평문으로 돌아감.
* [SDP-002 HWPX · DOC 조문 인식과 남는 쪽 번호 제거](<wiki/SDP-002-article-headings.md>) - PDF 에만 있는 조문 규칙을 형식 공통 단계로 옮겨 조 단위 절을 만들고, 일부 PDF 에 남던 쪽 번호를 지움.
* [SDP-003 개인정보 가리기](<wiki/SDP-003-privacy-mask.md>) - MoAI-pii 를 붙여 청크로 자르기 전에 연락처와 담당자 실명을 가림. 기관 대표번호는 남김. 기본 꺼짐.

# 개념 문서

여러 스펙이 함께 쓰는 사실을 한 곳에 적은 것.

* [형식별 처리 지도](<wiki/concept-format-map.md>) - 형식마다 어느 코드가 읽고 무엇이 나오는지
* [처리 순서](<wiki/concept-pipeline.md>) - 파일에서 청크까지의 단계와 새 기능을 끼울 자리
* [판 번호와 다시 색인](<wiki/concept-versions.md>) - 무엇이 바뀌면 어떤 번호를 올리고, 부르는 쪽은 무엇을 해야 하나
* [이 파서를 쓰는 프로그램](<wiki/concept-consumers.md>) - 결과를 바꿀 때 살필 곳
* [예전 설계서 찾기](<wiki/concept-old-designs.md>) - 스펙 폴더가 생기기 전의 `plan/` 문서

# 하고 싶은 일로 찾기

| 알고 싶은 것 | 문서 |
|---|---|
| HWP 표가 깨짐 · 여비 기준표 · 별지 서식 | [SDP-001](<wiki/SDP-001-hwp-structure.md>) |
| 머리말 · 꼬리말 · 각주가 본문에 섞임 | HWP 는 [SDP-001](<wiki/SDP-001-hwp-structure.md>), 다른 형식은 [형식별 처리 지도](<wiki/concept-format-map.md>) |
| 몇 조인지 청크에 안 붙음 · 장 · 부칙 · 별표 수준 | [SDP-002](<wiki/SDP-002-article-headings.md>) |
| `- 12 -` 같은 쪽 번호가 남음 | [SDP-002](<wiki/SDP-002-article-headings.md>) |
| 전화번호 · 주민등록번호 · 이름 가리기, 대표번호 남기기 | [SDP-003](<wiki/SDP-003-privacy-mask.md>) |
| deepagent · UNI-INDEX 에서 가리기 켜기 | [연결 안내](<SDP-003-privacy-mask/연결안내.md>) |
| 켜고 끄는 옵션과 예시 | 각 스펙 폴더의 `*_사용설명서_*.md` |
| 새 단계를 어디에 넣을지 | [처리 순서](<wiki/concept-pipeline.md>) |
| 파서를 올리면 다시 색인해야 하나 | [판 번호와 다시 색인](<wiki/concept-versions.md>) |
| OCR · 청킹 · Markdown · PDF 제목의 설계 배경 | [예전 설계서 찾기](<wiki/concept-old-designs.md>) |

# 구현 순서

2026-12-31 에 아래 순서로 구현했다. 남은 작업은 각 `tasks.md` 의 "남음"에 있다.

1. SDP-001 의 US1 · US2 (HWP 표 · 머리말)
2. SDP-002 (공통 조문 단계 · 쪽 번호)
3. SDP-001 의 US3 (HWP 에 조문 단계 잇기)
4. SDP-003 (개인정보 가리기). US1 은 앞의 것을 기다리지 않아도 된다

# 읽는 법 (에이전트용)

1. 위 목록에서 고른다. 못 고르면 낱말로 찾는다: `grep -ril "찾는 말" specs/wiki`
2. 카드의 "언제 읽나"와 "핵심 결정"을 본다.
3. 자세한 내용은 `spec.md` → `plan.md` → `tasks.md` 순서로, 필요한 것만 연다.

카드와 개념 문서는 요약이다. 내용이 다르면 스펙이 맞고, 지금 동작은 코드가 맞다. 진행 상태는 카드에 적지 않는다.

```bash
grep -m1 "상태\*\*" specs/SDP-*/spec.md
```

# 문서를 더하거나 고칠 때

1. 스펙은 `specs/SDP-번호-이름/` 에 `spec.md` · `plan.md` · `tasks.md` 로 만든다. 번호는 마지막 번호 다음.
2. `wiki/SDP-번호-이름.md` 카드를 만든다. `tags` 에는 사람이 찾을 말을 한글 · 영어로 넣는다.
3. 이 파일의 "스펙"에 한 줄, 필요하면 "하고 싶은 일로 찾기"에 한 줄을 더한다.
4. 두 스펙 이상이 함께 쓰는 사실은 `wiki/concept-이름.md` 에 한 번만 적고 카드에서 잇는다.
5. 구현으로 사실이 달라지면 관련 카드와 개념 문서를 같은 작업에서 고친다.
6. [log.md](log.md) 끝에 날짜와 한 일을 한 줄 더한다.
