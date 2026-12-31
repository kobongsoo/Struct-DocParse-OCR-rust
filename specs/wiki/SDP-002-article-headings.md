---
type: Spec
title: "SDP-002 HWPX · DOC 조문 인식과 남는 쪽 번호 제거"
description: PDF 에만 있는 조문 규칙을 HWPX · DOC · DOCX 가 함께 쓰는 후처리 단계로 옮기고, 일부 PDF 에 남는 쪽 번호를 숫자가 이어지는지 보고 지움.
resource: ../SDP-002-article-headings/spec.md
sources:
- id: s1
  resource: ../SDP-002-article-headings/spec.md
  title: SDP-002-article-headings spec.md
tags:
- 조문
- 제N조
- 장
- 절
- 부칙
- 별표
- 별지
- 규정
- 학칙
- 시행세칙
- 법령
- HWPX
- DOC
- DOCX
- 쪽 번호
- 페이지 번호
- 제목 수준
- article heading
- page number
- heading level
---

# 언제 읽나

* HWPX · DOC 규정의 청크에 몇 조인지 붙지 않을 때
* 조문 문서로 판정하는 조건을 볼 때
* 장 · 절 · 조 · 부칙 · 별표의 수준을 볼 때
* PDF 본문에 `- 12 -` 같은 쪽 번호가 남을 때

# 핵심 결정

* 규칙은 `docmodel/pdfarticle.rs` 의 `detect` 하나만 둔다. 형식마다 새로 만들지 않는다.
* 새 단계 `docmodel/article.rs` 는 `postprocess::finalize` 에서 정규식 폴백보다 먼저 돈다.
* 조 번호가 차례로 4걸음 이상 이어질 때만 조문 문서로 본다. 표 · 머리말 · 각주는 보지 않는다.
* 제목과 본문이 한 줄이면 `heading` 과 `paragraph` 로 나누고 글은 잃지 않는다.
* 쪽 번호는 넓힌 후보에서 숫자가 쪽을 따라 이어질 때만 지운다.
* `article_headings` 를 끄면 PDF 밖의 결과는 0.7.0 과 같다.

# 문서

* [spec](<../SDP-002-article-headings/spec.md>) - 무엇을 왜 만드는지, 요구사항 · 성공 기준, 지금 상태(머리말)
* [plan](<../SDP-002-article-headings/plan.md>) - 결정과 근거, 공통 단계의 흐름, 아직 모르는 것
* [tasks](<../SDP-002-article-headings/tasks.md>) - 작업 목록과 순서
* [사용설명서](<../SDP-002-article-headings/조문인식_사용설명서_20261231.md>) - 켜고 끄는 법과 실제 출력 예시
* [평가보고서](<../SDP-002-article-headings/조문인식_평가보고서_20261231.md>) - 측정 조건과 결과, 한계

# 관련 문서

* [SDP-001 HWP 구조 읽기](<SDP-001-hwp-structure.md>) - HWP 블록도 이 단계를 지나게 됨
* [처리 순서](<concept-pipeline.md>) - 조문 단계가 끼는 자리
* [판 번호와 다시 색인](<concept-versions.md>) - 결과가 바뀔 때 올릴 번호
* [예전 설계서 찾기](<concept-old-designs.md>) - PDF 제목 판정의 배경
