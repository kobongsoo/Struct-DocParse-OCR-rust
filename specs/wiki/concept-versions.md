---
type: Concept
title: "판 번호와 다시 색인"
description: 무엇이 바뀌면 어떤 번호를 올리고 부르는 쪽은 무엇을 해야 하는지
checked: e7b4799 + SDP-001 · 002 · 003 작업본 (2026-12-31)
sources:
- ../../README.md
- ../../crates/sdp-core/src/config.rs
tags:
- 판 번호
- 버전
- 다시 색인
- 재색인
- 지문
- blocks_version
- chunk_version
- ABI
- fingerprint
---

# 번호

| 번호 | 지금 | 올리는 때 |
|---|---|---|
| 라이브러리 | 0.8.0 | 릴리스마다 |
| `blocks_version` | 12 (0.7.0 은 11) | 블록 결과가 바뀔 때 |
| `chunk_version` | 2 | 같은 블록에서 청크 결과가 바뀔 때 |
| ABI | 1 | C 함수를 빼거나 인자를 바꿀 때만 |
| `privacy_version` | 1 | [SDP-003](<SDP-003-privacy-mask.md>) 의 가리기 규칙이 바뀔 때 |

# 0.8.0 에서 바뀐 것

* [SDP-001](<SDP-001-hwp-structure.md>) · [SDP-002](<SDP-002-article-headings.md>) 는 블록 결과를 바꾼다. 같은 판에 내므로 `blocks_version` 을 12 로 한 번만 올렸다.
* SDP-003 은 끄면 결과가 같으므로 `blocks_version` 을 올리지 않았다. 규칙 판은 `sdp_get_status` 의 `privacy_version` 으로 읽는다.

# 부르는 쪽

* 판이 오르면 저장한 결과와 색인을 다시 만든다. deepagent 와 UNI-INDEX 의 지문에는 파서 판과 청킹 옵션이 들어 있어 판이 바뀌면 다시 색인된다.
* **호출 옵션은 지문에 저절로 들어가지 않는다.** 새 옵션을 켤 때는 지문에도 넣어야 한다.
