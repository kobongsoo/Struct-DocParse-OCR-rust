---
type: Spec
title: "SDP-001 HWP 구조 읽기 (표 · 머리말 · 조문)"
description: HWP5 문서의 표 · 머리말 · 꼬리말 · 각주 · 개요 제목 · 조문을 HWPX 와 같은 블록으로 읽음. 실패하면 지금의 평문 방식으로 돌아감.
resource: ../SDP-001-hwp-structure/spec.md
sources:
- id: s1
  resource: ../SDP-001-hwp-structure/spec.md
  title: SDP-001-hwp-structure spec.md
tags:
- HWP
- 한글 문서
- HWP5
- 표 추출
- 표 깨짐
- 합친 칸
- 병합 셀
- 여비 기준표
- 별표
- 별지 서식
- 머리말
- 꼬리말
- 각주
- 글상자
- 배포용 문서
- legacy
- hwp table
- merged cell
- header footer
---

# 언제 읽나

* HWP 의 표가 왜 풀려 나오는지 알아볼 때
* HWP5 레코드(태그 66 · 67 · 71 · 72 · 77)에서 무엇을 읽는지 볼 때
* `format` 이 `legacy` 에서 `hwp` 로 바뀌는 영향을 볼 때
* 암호 문서 · 배포용 문서 · 자동 번호의 처리를 볼 때

# 핵심 결정

* 새 파서 `docmodel/hwp.rs`. 새 의존성 없이 지금 쓰는 `cfb` · `flate2` 로 읽는다.
* 표는 칸 주소로 격자를 채우고 `docmodel/tables.rs` 의 HWPX 와 같은 규칙으로 펼친다.
* 읽기에 실패하면 옛 평문으로 돌아가고 경고를 남긴다. 암호 문서는 오류.
* 배포용 문서와 HWP 3.x, 자동 번호 되살리기는 1단계 범위 밖.
* 조문은 여기서 따로 만들지 않고 SDP-002 의 공통 단계를 쓴다.
* `hwp.structure` 를 끄면 0.7.0 과 같은 결과.

# 문서

* [spec](<../SDP-001-hwp-structure/spec.md>) - 무엇을 왜 만드는지, 요구사항 · 성공 기준, 지금 상태(머리말)
* [plan](<../SDP-001-hwp-structure/plan.md>) - 결정과 근거, 읽을 레코드 표, 고치는 곳
* [tasks](<../SDP-001-hwp-structure/tasks.md>) - 작업 목록과 순서
* [사용설명서](<../SDP-001-hwp-structure/HWP구조읽기_사용설명서_20261231.md>) - 켜고 끄는 법과 실제 출력 예시
* [평가보고서](<../SDP-001-hwp-structure/HWP구조읽기_평가보고서_20261231.md>) - 측정 조건과 결과, 한계

# 관련 문서

* [SDP-002 조문 인식](<SDP-002-article-headings.md>) - HWP 조문은 이 스펙의 공통 단계를 씀
* [SDP-003 개인정보 가리기](<SDP-003-privacy-mask.md>) - 결재란의 옆 칸 이름은 표 구조가 있어야 찾음
* [형식별 처리 지도](<concept-format-map.md>) - HWP 가 지나는 길
* [이 파서를 쓰는 프로그램](<concept-consumers.md>) - 결과 형식이 바뀔 때 살필 곳
