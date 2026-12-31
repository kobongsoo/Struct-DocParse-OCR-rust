---
type: Concept
title: "처리 순서"
description: 파일에서 청크까지의 단계와 새 기능을 끼울 자리
checked: e7b4799 + SDP-001 · 002 · 003 작업본 (2026-12-31)
sources:
- ../../crates/sdp-core/src/api.rs
- ../../crates/sdp-core/src/docmodel/postprocess.rs
- ../../crates/sdp-core/src/chunk/mod.rs
tags:
- 처리 순서
- 후처리
- 청킹
- OCR
- pipeline
- postprocess
---

# 단계

1. **형식 고르기** — `docmodel::extract_document` 가 확장자와 파일 머리로 파서를 고른다.
2. **블록 만들기** — 형식별 파서.
3. **후처리** — `postprocess::finalize`: 글자 정리 → 표 정리 → 목차 표시 → PDF 공백 접기 → 조문 나누기(`article.rs`) → 제목 폴백(조문 문서면 건너뜀) → 무손실 검사.
4. **OCR** — `api::parse`: 남은 스캔 쪽을 읽고 다시 뽑는다. 옵션을 켜면 빠진 숫자도 채운다(`ocr/fix.rs`).
5. **개인정보 가리기** — 호출 옵션 `privacy` 를 켰을 때만 `privacy::mask_document` 가 `Document` 를 바꾼다.
6. **결과 만들기** — `doc_json` → Markdown(`attach_markdown`) → 청크(`attach_chunks`).

# 기능이 끼어 있는 자리

| 기능 | 자리 | 까닭 |
|---|---|---|
| HWP 구조 ([SDP-001](<SDP-001-hwp-structure.md>)) | 2 | 다른 형식과 같은 후처리를 받음 |
| 공통 조문 ([SDP-002](<SDP-002-article-headings.md>)) | 3, 제목 폴백 앞 | 여러 형식이 모두 지남 |
| 개인정보 가리기 ([SDP-003](<SDP-003-privacy-mask.md>)) | 5 | 블록 · Markdown · 청크가 같은 글에서 나옴 |

쪽을 골라 읽는 호출(`keep_pages`)은 `api::parse` 안에서 따로 돌아간다. 결과를 만들기 전에 넣는 기능은 두 길에 모두 넣어야 한다(가리기도 두 길에 있다).
