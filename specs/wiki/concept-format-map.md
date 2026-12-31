---
type: Concept
title: "형식별 처리 지도"
description: 형식마다 어느 코드가 읽고 무엇이 나오는지 (0.8.0 기준)
checked: e7b4799 + SDP-001 · 002 · 003 작업본 (2026-12-31)
sources:
- ../../crates/sdp-core/src/docmodel/mod.rs
- ../../crates/sdp-core/src/docmodel/blocks.rs
- ../../crates/sdp-core/src/legacy.rs
tags:
- 지원 형식
- 블록
- legacy
- 폴백
- header
- footer
- 표
- format map
---

# 지금의 길

| 형식 | 코드 (`crates/sdp-core/src/`) | 결과 | 표 | 머리말 · 꼬리말 | 조문 |
|---|---|---|---|---|---|
| PDF | `docmodel/pdf.rs` 와 `pdf*.rs` | 블록 | 됨 | 되풀이되는 줄로 판정 | 됨 (`pdfarticle.rs`) |
| HWPX | `docmodel/hwpx.rs` | 블록 | 됨 | 됨 | 됨 (`article.rs`, [SDP-002](<SDP-002-article-headings.md>)) |
| DOCX | `docmodel/docx.rs` | 블록 | 됨 | 됨 | 됨 |
| DOC | `docmodel/doc_bin.rs` | 블록 | 됨 | 됨 | 됨 |
| XLSX · PPTX · HTML · MD | `docmodel/xlsx.rs` · `pptx.rs` · `html_md.rs` | 블록 | 됨 | PPTX · HTML 만 | 다루지 않음 |
| HWP 5.x | `docmodel/hwp.rs` ([SDP-001](<SDP-001-hwp-structure.md>)) | 블록 | 됨 | 됨 | 됨 |
| HWP 3.x · 배포용 · 읽기 실패 | `legacy.rs` | 평문 | 안 됨 | 구별 못 함 | 평문 정규식 |
| PPT · XLS · TXT | `legacy.rs` | 평문 | 안 됨 (일부는 줄 모양으로 복원) | 구별 못 함 | 평문 정규식 |
| 그림 · 스캔 PDF | `ocr/` | 블록 | OCR 줄 | 자리로 판정 | 다루지 않음 |

# 알아 둘 것

* 0.7.0 까지 HWP 는 모두 평문이었다. `hwp.structure` 를 끄면 그때와 같다.
* 구조 파서가 실패하면 평문으로 돌아간다. 이때 `format` 은 `legacy` 이고 까닭은 `warnings` 에 있다.
* `header` · `footer` · `page_number` · `toc` 는 청크와 Markdown 에서 빠진다(`blocks::excluded`).
* 합친 칸은 세로로는 글을 되풀이하고 가로로는 첫 칸에만 둔다(`docmodel/tables.rs`).
* CP949 글 파일은 자동으로 읽는다(`legacy::decode_text`). 글자가 깨졌는지 스스로 알아내는 기능은 없다.
