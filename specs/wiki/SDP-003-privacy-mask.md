---
type: Spec
title: "SDP-003 개인정보 가리기 (MoAI-pii 연결 · 실명 · 대표번호 예외)"
description: 호출마다 켜는 옵션으로 청크로 자르기 전에 연락처 · 고유번호 · 담당자 실명을 가림. 기관 대표번호는 남기고 원래 값은 결과에 적지 않음.
resource: ../SDP-003-privacy-mask/spec.md
sources:
- id: s1
  resource: ../SDP-003-privacy-mask/spec.md
  title: SDP-003-privacy-mask spec.md
tags:
- 개인정보
- 비식별화
- 마스킹
- 가리기
- 실명
- 담당자
- 결재자
- 작성자
- 결재란
- 전화번호
- 주민등록번호
- 계좌번호
- 대표번호
- 콜센터
- MoAI-pii
- PII
- masking
- redaction
- privacy
---

# 언제 읽나

* 색인 전에 개인정보를 가리는 방법을 볼 때
* `홍길동 → 홍**` 이 되는 조건을 볼 때
* 대표번호를 남기는 규칙을 볼 때
* deepagent · UNI-INDEX 에서 켤 때 무엇을 함께 고쳐야 하는지 볼 때

# 핵심 결정

* 기본 꺼짐. 등급 판정과 서식 추출이 같은 파서를 쓰므로 색인할 때만 호출마다 켠다.
* 결과 JSON 을 만들기 전에 `Document` 를 가린다. 블록 · Markdown · 청크 · 지문이 함께 바뀐다.
* 번호는 MoAI-pii 를 Rust 의존성으로 넣어 찾는다. DLL 을 더 배포하지 않는다.
* 실명은 이름표(담당자 · 결재자 …)와 같은 문장 · 오른쪽 칸 · 아래 칸에 있을 때만 가린다.
* 휴대전화는 늘 가리고, 대표 · 민원 · 콜센터 유선 번호는 남긴다.
* 검사하지 못하면 원문을 주지 않고 오류를 낸다.
* 부르는 쪽은 색인 지문에 옵션과 `privacy_version` 을 넣어야 옛 색인이 다시 만들어진다.

# 문서

* [spec](<../SDP-003-privacy-mask/spec.md>) - 무엇을 왜 만드는지, 요구사항 · 성공 기준, 지금 상태(머리말)
* [plan](<../SDP-003-privacy-mask/plan.md>) - 결정과 근거, 흐름, 부르는 쪽이 할 일
* [tasks](<../SDP-003-privacy-mask/tasks.md>) - 작업 목록과 순서
* [사용설명서](<../SDP-003-privacy-mask/개인정보가리기_사용설명서_20261231.md>) - 켜고 끄는 법과 실제 출력 예시
* [평가보고서](<../SDP-003-privacy-mask/개인정보가리기_평가보고서_20261231.md>) - 측정 조건과 결과, 한계
* [연결 안내](<../SDP-003-privacy-mask/연결안내.md>) - deepagent · UNI-INDEX 에서 고칠 것

# 관련 문서

* [SDP-001 HWP 구조 읽기](<SDP-001-hwp-structure.md>) - HWP 결재란을 읽으려면 먼저 필요
* [처리 순서](<concept-pipeline.md>) - 가리기가 끼는 자리
* [판 번호와 다시 색인](<concept-versions.md>) - 규칙이 바뀐 뒤의 다시 색인
* [이 파서를 쓰는 프로그램](<concept-consumers.md>) - 켜면 안 되는 곳
