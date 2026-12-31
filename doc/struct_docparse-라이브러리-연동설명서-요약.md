# struct_docparse 라이브러리 연동 요약

> 원본: `struct_docparse-라이브러리-연동설명서.html` (2026-11-16 · 라이브러리 0.1.0 · ABI 1 · 2026-11-27 라이브러리 0.3.0 — 블록 단위 청킹 · 0.3.1 — 청크 지문 `hash` · `body_hash` · 0.4.0 — 청킹 다듬기 옵션 · 글자층 숫자 고치기)

문서(docx · pptx · xlsx · hwpx · doc · hwp · pdf · html · md · 그림 등)를 넣으면 **블록 단위 글 + 라벨**(heading · paragraph · table · header · footer 등)을 JSON으로 돌려주는 라이브러리다. 함수가 C ABI라서 C 함수를 부를 수 있는 언어라면 어디서든 붙일 수 있다.

## 1. 언어별 연동 방식

| 언어 | 방식 | 준비물 | 시험 여부 |
|---|---|---|---|
| Python 3 | ctypes | `bindings/python/struct_docparse.py` | Windows · 리눅스(3.9) 시험함 |
| Rust | libloading (실행 중에 열기) | `bindings/rust/struct_docparse.rs` + `libloading` · `serde_json` | Windows · 리눅스 시험함 |
| C / C++ | 헤더 + 링크 | `include/struct_docparse.h`, Windows는 `.dll.lib` | MSVC · gcc 4.8 시험함 |
| Java 8+ | JNA 5 | `bindings/java/structdocparse/*.java` + `jna-5.14.0.jar` | Java 21 · 8 시험함 |
| PHP 7.4+ | FFI 확장 | `bindings/php/StructDocParse.php` | **미시험** |
| C# · Node.js · Go | P/Invoke · koffi · cgo | 원본 9장의 코드 조각 | **미시험** |

**공통 호출 흐름:** 라이브러리 열기 → `sdp_open(옵션)` → `sdp_parse(파일)` → 결과 JSON 읽기 → `sdp_free` → `sdp_close`

## 2. 배포 묶음 구성

```
struct_docparse-<버전>-{windows-x64|linux-x64|macos-arm64}/   ← [bong][2026-11-30] macos-arm64 추가 (lib/ 에 .dylib)
├─ lib/        ← 폴더째 둔다 (파일끼리 같은 폴더에 있어야 함)
│  ├─ struct_docparse.dll / libstruct_docparse.so (+ Windows: .dll.lib)
│  ├─ sdp(.exe)              시험용 CLI
│  ├─ pdfium                 PDF
│  ├─ onnxruntime 1.22.0     OCR 계산
│  └─ models/ocr/            OCR 모델 3개
├─ include/struct_docparse.h
├─ bindings/   python · rust · java · php
├─ examples/   python · rust · c · java · php
└─ doc/ · README.md · VERSION · SHA256SUMS
```

먼저 CLI로 동작을 확인한다: `./lib/sdp version`, `./lib/sdp parse 문서.hwpx --out result.json`

## 3. 모든 언어에 공통인 규칙

- **`lib/` 폴더는 통째로 둔다.** 라이브러리가 pdfium · onnxruntime · 모델을 자기 옆에서 먼저 찾는다. 다른 곳에 두었다면 `runtime.pdfium`, `runtime.onnxruntime`, `ocr.model_dir` 옵션으로 경로를 알려 준다.
- **onnxruntime 버전:** 1.22 이상이어야 한다(1.22 미만은 거절, 더 새 버전은 경고만). Windows에서 시스템 폴더의 다른 버전이 먼저 잡히면 OCR이 실패한다. `ORT_DYLIB_PATH`가 있으면 그 값을 따른다.
- **문자열은 모두 UTF-8(끝에 0).**
  - Windows C/C++의 `argv`는 CP949라서 한글 경로를 그대로 넘기면 `-1`이 난다. `GetCommandLineW` + `WideCharToMultiByte(CP_UTF8)`로 바꿔 넘긴다.
  - Java 바인딩은 `byte[]`(UTF-8 + 0)로 넘긴다.
- **결과 문자열은 반드시 `sdp_free`로 해제한다.** 언어 쪽 free를 쓰면 안 된다. 단, `sdp_version()`과 `sdp_last_error()`의 반환값은 해제하지 않는다.
- **ABI 확인:** 열자마자 `sdp_abi_version() == 1`인지 확인한다.
- **스레드:** 핸들 하나를 여러 스레드가 함께 써도 된다. 옵션은 프로세스에 한 벌이라 핸들을 여럿 열면 마지막에 연 옵션이 적용된다.

### 반환 코드

| 코드 | 이름 | 뜻 |
|---|---|---|
| 0 | `SDP_OK` | 성공 (평문 폴백도 0, `format: "legacy"`) |
| -1 | `SDP_EINVAL` | 널 포인터 · 잘못된 JSON · 모르는 옵션 · UTF-8 아님 |
| -2 | `SDP_EIO` | 파일 없음 · 열 수 없음 |
| -3 | `SDP_EPARSE` | 구조 파싱과 평문 추출이 모두 실패 |
| -4 | `SDP_EUNSUPPORTED` | 지원 안 하는 형식, OCR 끈 상태의 그림 |
| -5 | `SDP_EOCR` | OCR 사용 불가 또는 OCR 실패 |
| -7 | `SDP_ERUNTIME` | pdfium 적재 실패 |
| -99 | `SDP_EPANIC` | 라이브러리 내부 오류를 잡음 (프로그램은 계속 돈다) |

0이 아니면 `sdp_last_error()`로 사유를 읽는다.

### 열 때 옵션 JSON (빠진 키는 기본값)

| 키 | 기본 | 설명 |
|---|---|---|
| `ocr.enabled` | true | OCR 켬/끔 |
| `ocr.images` | true | 그림 파일도 OCR |
| `ocr.mode` | inline | `inline` = 파싱 중 OCR / `deferred` = 캐시만 보고 남은 쪽은 `ocr.pending`으로 |
| `ocr.model_dir`, `ocr.cache_dir` | 라이브러리 옆 / 메모리 | 모델 · 캐시 폴더 |
| `ocr.threads`, `ocr.max_pages` | 4, 100 | |
| `ocr.layout` | true | OCR 줄 구조 분석 (다단 · 문단 · 제목 등) |
| `ocr.arena` (0.1.1~) | true | OCR 메모리 아레나 |
| `ocr.page_cap` (0.1.1~) | "a4" | A4보다 큰 쪽을 A4로 줄여 OCR (`"none"`이면 원래 크기) |
| `ocr.image_cap` (0.1.1~) | false | 그림 파일에도 page_cap 적용 |
| `ocr.page_up` (0.1.1~) | true | A4보다 작은 쪽을 최대 1.4배 해상도로 OCR |
| `ocr.orient` (0.1.1~) | true | 누운 · 뒤집힌 스캔 쪽 방향 보정 |
| `ocr.orient_flip` (0.1.1~) | false | 바로 선 쪽도 180° 뒤집힘 확인 (쪽마다 0.02~0.31초 추가) |
| `pdf.tables` | true | PDF 테두리 표 검출 |
| `pdf.article_headings` (0.7.0~) | true | PDF 조문 문서(규정 · 지침 · 학칙 — 줄 머리 `제N조(제목)` 의 조 번호가 4걸음 이상 차례로 이어지는 문서)면 `제N조(제목)` 을 `heading` 으로 떼고 본문은 `paragraph`, `1.` `가.` `①` 은 눈에 띌 때만 제목. 제목 판정 `"style"` 일 때 ([bong][2026-12-05]) |
| `pdf.reading_order` (0.6.0~) | true | PDF 쪽 안 줄을 배치 순서로(2단은 왼쪽 단 먼저 · 캡션 · 각주 제자리) — 제목 판정 `"style"` 일 때 ([bong][2026-12-02]) |
| `pdf.borderless_tables` (0.6.0~) | true | 선을 긋지 않은 표를 글 배치(세로 빈 띠)로 찾기 ([bong][2026-12-02]) |
| `pdf.boxes` (0.6.0~) | true | PDF 테두리 상자(표가 아닌 1열 틀 — 단계 상자 · 글 상자)를 문단 블록 하나로 묶기(줄 사이 `\n`). 한 줄짜리 넓은 제목 띠는 `caption` ([bong][2026-12-02]) |
| `pdf.infer_headings` | "style" (0.6.0~ — 0.5.1 까지 false) | PDF 제목 판정. `"style"` = 글자 모양 + 번호 사다리 점수제 · 그림/표 제목은 `caption`, `"size"`(또는 `true`) = 옛 글자 크기 규칙, `false` = 끔 ([bong][2026-12-02]) |
| `hwp.structure` (0.8.0) | true | HWP 의 표 · 머리말 · 각주 · 개요를 블록으로 읽기. 끄면 0.7.0 처럼 평문(`legacy`) ([bong][2026-12-31] SDP-001) |
| `article_headings` (0.8.0) | true | HWP · HWPX · DOC · DOCX 조문 문서의 `제N조(제목)` 을 `heading` 으로 떼기 ([bong][2026-12-31] SDP-002) |
| `log.level` | warn | warn · info · off |
| `extra_text` (0.2.0~) | true | 본문 밖 글(PDF 글상자 · 서식 칸 · docx 메모 · SmartArt) 읽기 |
| `chunk.*` (0.3.0~) | 아래 "청크로 받기" | 청킹 기본값. 여기 적어도 켜지지 않는다(켜는 것은 호출마다) |

- 실제 JSON에는 주석을 넣으면 안 된다. **모르는 키는 `-1`로 거절**하므로, 새 옵션을 이전 버전 라이브러리에 넘기면 열기가 실패한다.

### 개인정보 가리기 — 호출마다 (0.8.0)

[bong][2026-12-31] SDP-003. `sdp_parse` 의 호출 옵션에만 있고 기본은 꺼짐이다. 열 때 주는 옵션이 아니다.

| 언어 | 켜기 |
|---|---|
| C | `sdp_parse(h, path, "{\"privacy\":true}", &out)` |
| Python | `p.parse(path, privacy=True)` |
| Java | `sdp.parse(path, "{\"privacy\":true}")` |
| PHP | `$sdp->parse($path, ['privacy' => true])` |
| Rust | `sdp.parse(path, Some(r#"{"privacy":true}"#))` |

고르기: `{"privacy":{"types":["PHONE","EMAIL","NAME"],"keep_phones":["02-1234-5000"]}}`. 결과에 `privacy`(규칙 판 · 종류별 건수)가 붙는다. 검사하지 못하면 원문을 주지 않고 `-3` 을 돌려준다.
자세한 것은 `specs/SDP-003-privacy-mask/개인정보가리기_사용설명서_20261231.md`.

### OCR 켜기·끄기 (세 단계)

- 열 때: `{"ocr":{"enabled":false}}`
- 실행 중: `sdp_set_option(h, "ocr.enabled", "false")` (끄면 엔진도 내려 메모리를 돌려준다)
- 호출마다: `sdp_parse(h, path, "{\"ocr\":{\"enabled\":false}}", &out)`

모델 파일이 없으면 꺼진 것처럼 동작하고, `sdp_get_status`의 `ocr.reason`이 `"models_missing"`이 된다.

### 결과 JSON

```json
{
  "schema": 1, "blocks_version": 7, "parser": "struct_docparse 0.2.0",
  "format": "docx", "title": "보고서_예시", "pages": null, "warnings": [], "raw_text": null,
  "ocr": {"enabled": true, "reason": null, "pending": [], "done": [], "whole": false},
  "blocks": [
    {"type": "heading", "text": "1. 개요", "level": 2},
    {"type": "table", "text": "| 항목 | 금액 |…", "rows": [["항목","금액"]], "header_rows": 1, "page": 2},
    {"type": "paragraph", "text": "그림에서 읽은 글", "page": 3, "source": "ocr"}
  ]
}
```

- **블록 type:** heading(level 1~9) · paragraph · list_item · table(rows · header_rows) · caption · code · header · footer · page_number · toc · note
- **source:** 없음 = 파서가 읽은 글, `ocr`, `inferred`(글자 크기로 짐작한 제목), `extra`(본문 밖 글)
- **legacy 형식**(ppt · xls · txt · csv 등)은 `blocks`가 빈 배열이고 `raw_text`에 평문이 온다. 실패가 아니다. hwp 는 0.7.0 까지 여기에 들었고 0.8.0 부터 `format: "hwp"` 블록으로 온다(HWP 3.x · 배포용 · 읽기 실패는 그대로 평문).
- `blocks_version`이 바뀌면 결과 모양이 달라진 것이다(저장한 결과를 다시 만들지 판단할 때 쓴다).

### 청크로 받기 — 블록 단위 청킹 (0.3.0~)

> **0.3.0부터** 쓸 수 있다. 0.2.x 라이브러리에 `chunk` 옵션을 넘기면 `-1`이 나고 `sdp_chunk` 함수도 없다 — 라이브러리와 바인딩을 함께 올린다. 설계 · 시험: `plan/블록청킹_DLL옵션_설계서_20261127.md`

블록을 검색(RAG)용 청크로 자르는 일을 라이브러리가 대신 한다. 규칙은 SimpleRAG와 같다.

- 제목 수준으로 절을 나눈다(머리글 · 바닥글 · 쪽 번호 · 목차는 뺌).
- 작은 절은 크기 안에서 이어 묶고, 큰 절은 제목 · 블록 · 표 행 단위로 자른다.
- 표는 행 경계에서 자르고 조각마다 머리글 행을 다시 붙인다. 작은 표(`table_whole` 이하)는 통째로 둔다.
- 청크 앞에 `[문서 제목 > 절]` 접두를 붙이고, 청크가 시작하는 쪽을 찾는다.
- 510토큰(`hard_max`)을 넘는 청크는 다시 자르고, `min_tokens`보다 짧은 청크는 버린다.

**켜기 — 호출마다.** 열 때 옵션의 `chunk`는 기본값일 뿐이다.

```c
sdp_open("{\"chunk\":{\"tokenizer\":\"models/e5-small-ko/tokenizer.json\"}}", NULL, NULL, &h);
sdp_parse(h, path, "{\"chunk\":true}", &out);                              /* 켜기만 */
sdp_parse(h, path, "{\"chunk\":{\"tokens\":256}}", &out);                 /* 이 호출만 크기 256 */
sdp_set_option(h, "chunk.tokens", "256");                                   /* 실행 중 기본값 바꾸기 */
```

- 호출 옵션 `chunk`: `true`(켬) · 객체(켬 + 이 호출만 덮어쓰기, `"enabled": false`면 끔) · `false`(끔).
- `tokens`만 바꾸고 `overlap`을 안 주면 `overlap` = max(8, tokens/8)로 따라간다(SimpleRAG 규칙).
- 어긋난 값(`overlap` ≥ `tokens`, `hard_max` < `tokens` 등) · 모르는 키는 `-1`.

| `chunk` 키 | 기본 | 설명 |
|---|---|---|
| `tokenizer` | 없음 | e5 `tokenizer.json` 경로. `unit`이 tokens면 필요 (못 읽으면 첫 청킹 호출이 `-1`) |
| `unit` | tokens | tokens = 토큰 수 / chars = 글자 수(이때 크기 값은 모두 글자 수 뜻) |
| `mode` | structured | structured = 절 단위 / fixed = 고정 크기 |
| `tokens`, `overlap`, `min_tokens` | 128, 16, 16 | 청크 크기 · 긴 줄을 자를 때 겹침 · 이보다 짧으면 버림 |
| `table_header_max_tokens` | 64 | 이보다 긴 표 머리글은 다시 붙이지 않음 |
| `table_whole` | 384 | 표 전체가 이 이하면 행으로 나누지 않음(0 = 끔) |
| `overflow_ratio` | 1.0 | 크기 × 이 값 안이면 단위를 통째로 |
| `sentence_split` | false | 넘치는 줄을 문장 경계로도 나눔 |
| `hard_max` | 510 | 절대 상한(e5 입력 한계) |
| `prefix`, `prefix_max_chars` | true, 80 | 청크 앞 `[문서 > 절]` 접두 · 그 길이 상한 |

**결과** — 청킹을 켠 호출에만 붙는다. `blocks`는 그대로다.

```json
{
  "chunk_version": 2,
  "chunking": {"unit": "tokens", "mode": "structured", "tokens": 128, "...": "..."},
  "chunks": [
    {"no": 0, "tokens": 121, "section_id": 0, "path": ["제1장 총칙"], "source": "parser",
     "page": 1, "page_from": 1, "page_to": 2, "hash": "…(16자리)", "body_hash": "…(16자리)",
     "text": "[인사규정 > 제1장 총칙]\n제1조(목적) …"}
  ]
}
```

- `text`는 접두 포함 글이다. 임베딩 · 검색 · LLM에 그대로 넣는다.
- `hash` · `body_hash`(0.3.1~)는 중복 알아보기 지문이다. `hash`는 임베딩 재사용, `body_hash`는 검색 결과 중복 합치기에 쓴다(아래 "중복 청크 알아보기").
- 평문(legacy) · 고정 크기 청크는 `section_id`가 `null`, `path`가 `[]`이고, `source`는 각각 `"legacy"` · `""`이다.
- 청크 0개는 오류가 아니다. OCR이 `deferred`면 아직 OCR 안 한 쪽의 글은 청크에 없다.
- **다시 자르기:** `sdp_chunk(h, doc_json, chunk_opts_json, &out)` — 저장한 `sdp_parse` 결과로 파싱 · OCR 없이 크기만 바꿔 자른다.
- **지원 확인:** `sdp_version()`에 `chunk=`가 있으면 된다(예: `"0.3.0 blocks=7 chunk=1 ocr=…"`). ABI는 1 그대로다. `sdp_get_status`의 `chunk`에 기본값 · 토크나이저가 나온다.
- **재사용 판단:** 청크를 저장하면 `blocks_version`과 `chunk_version`을 함께 적어 두고, 하나라도 바뀌면 다시 자른다.

| 언어 | 청크까지 파싱 | 다시 자르기 |
|---|---|---|
| Python | `p.parse(path, chunk=True)` · `p.parse(path, chunk={"tokens": 256})` | `p.chunk(doc, {"tokens": 64})` |
| Rust | `sdp.parse(path, Some(r#"{"chunk":true}"#))` | `sdp.chunk(&json_text, Some(r#"{"tokens":64}"#))` |
| Java | `sdp.parse(path, "{\"chunk\":true}")` | `sdp.chunk(jsonText, "{\"tokens\":64}")` |
| PHP | `$sdp->parse($path, ['chunk' => true])` | `$sdp->chunk($doc, ['tokens' => 64])` |

```python
opts = {"chunk": {"tokenizer": r"D:\models\e5-small-ko\tokenizer.json"}}
with DocParser(r"lib\struct_docparse.dll", opts) as p:
    doc = p.parse("인사규정.docx", chunk=True)
    for c in doc["chunks"]:
        print(c["no"], c["tokens"], c["page"], c["text"][:40])
```

**CLI:** `sdp parse 문서.docx --chunk --tokenizer <tokenizer.json>` (결과에 청크), `sdp chunk <목록.txt> <폴더> --tokenizer <…> [--chunk-tokens N] [--chars]` → 문서마다 `<이름>.chunks.json`. 토크나이저 경로는 `SDP_TOKENIZER` 환경변수로도 준다.

#### 토크나이저는 왜 · 어디서

- **하는 일:** ① 길이 재기 — `tokens` · `hard_max` · `min_tokens` · `table_whole` 등과 비교, 결과의 `tokens` 값. ② 긴 줄 자르기 — 한 줄이 크기를 넘거나 청크가 상한을 넘으면 토큰 창으로 잘라 글로 되돌린다. 그래서 SimpleRAG와 같은 청크를 내려면 같은 토크나이저가 필요하다.
- **왜 토큰인가:** 청크가 들어갈 임베딩 모델(e5)이 512토큰까지만 읽는다(`hard_max` 510 = 512 − 시작·끝 표시 2). 임베딩·검색에는 쓰지 않으므로 `model.onnx`는 필요 없고 `tokenizer.json` 하나면 된다.
- **받기:** 배포 묶음에는 없다. Hugging Face `dragonkue/multilingual-e5-small-ko`(Apache-2.0)의 `tokenizer.json` 하나만 받는다 — SimpleRAG `models/e5-small-ko/tokenizer.json`과 같은 파일(SHA-256 확인). 설치·Python 불필요.

```powershell
New-Item -ItemType Directory -Force .\models\e5-small-ko | Out-Null
Invoke-WebRequest https://huggingface.co/dragonkue/multilingual-e5-small-ko/resolve/main/tokenizer.json -OutFile .\models\e5-small-ko\tokenizer.json
(Get-FileHash .\models\e5-small-ko\tokenizer.json -Algorithm SHA256).Hash
```

```bash
mkdir -p models/e5-small-ko
curl -L -o models/e5-small-ko/tokenizer.json https://huggingface.co/dragonkue/multilingual-e5-small-ko/resolve/main/tokenizer.json
sha256sum models/e5-small-ko/tokenizer.json
```

- 크기 17,083,053바이트, SHA-256 `ef04f2b385d1514f500e779207ace0f53e30895ce37563179e29f4022d28ca38`.
- 인터넷이 막힌 서버는 다른 PC에서 받아 파일만 복사한다. SimpleRAG가 깔린 PC면 그 폴더의 파일을 가리키면 된다.
- 경로는 **절대 경로**가 안전하다(상대 경로는 실행 중인 프로그램의 현재 폴더 기준).
- 기반 모델 `intfloat/multilingual-e5-small`의 tokenizer.json은 해시가 다르다 — SimpleRAG와 같은 청크가 필요하면 dragonkue 쪽.
- **다른 임베딩 모델**(bge-m3 등)을 쓰면 그 모델의 `tokenizer.json`을 준다. `hard_max`는 그 모델 입력 한계를 넘지 않게만 둔다(아래).

> **모델 입력 한계 ≠ 청크 크기.** `tokens`(기본 128)는 **실제로 자르는 크기**, `hard_max`(기본 510)는 **넘으면 안 되는 상한**(안전장치)이다. 모델 한계가 정하는 것은 `hard_max` 하나뿐 — 8k · 10k 토큰 모델이라도 문서를 그 크기로 한꺼번에 자르지 않는다. 청크 하나가 벡터 하나라서, 크게 자르면 여러 주제가 한 벡터에 섞여 검색이 흐려지고 근거 쪽 · 조항도 흐려지며 답변 LLM 프롬프트도 금방 찬다. 긴 입력 모델도 `tokens`는 보통 256~512.
>
> ```json
> {"chunk": {"tokenizer": "…/bge-m3/tokenizer.json", "tokens": 256, "hard_max": 8190}}
> ```
>
> 청크는 256 안팎으로 나오고 8190은 상한일 뿐이다. `hard_max`를 510 그대로 둬도 된다.

#### 토크나이저 없이 — 글자 수 (`"unit": "chars"`)

```json
{"chunk": {"unit": "chars", "tokens": 500}}
```

이때는 `tokens` · `overlap` · `min_tokens` · `table_whole` · `hard_max` 등 **모든 크기 값이 글자 수** 뜻이다. 실제 업무 문서 62건의 청크 2,614개를 e5로 재 본 값:

| 구간 | 1토큰당 글자 | 500글자일 때 토큰 |
|---|---|---|
| 가장 빽빽한 청크(상담사례집 PDF) | 1.27 | 약 395 |
| 하위 1%(표가 많은 xlsx) | 1.40 | 약 357 |
| 하위 5% | 1.52 | 약 329 |
| 중앙값(규정 hwp) | 1.88 | 약 266 |
| 상위 5% | 2.54 | 약 197 |

- **512토큰 한계:** 일반 한국어 업무 문서는 500글자가 400토큰 아래라 넘을 걱정이 거의 없다. 숫자·영문·기호가 많을수록 토큰이 늘고, 이모지·드문 한자가 많으면 보장은 아니다.
- **크기가 고르지 않다:** 같은 500글자가 약 200~400토큰으로 벌어진다.
- **SimpleRAG와 같은 청크가 아니다:** 토큰 기준 색인과 섞지 않고, 바꾸면 다시 색인한다.
- `hard_max` 기본 510은 510**글자**가 된다. `tokens`는 `hard_max` 이하여야 하므로(아니면 `-1`) 600글자 이상은 `hard_max`도 올리되, 1.27로 나눠 512토큰을 넘지 않게 — 대략 650글자까지.
- `overlap`을 안 주면 tokens/8(500 → 62글자).

| 경우 | 권장 |
|---|---|
| SimpleRAG와 같은 청크 · 크기를 정확히 | 토크나이저 |
| 처음 써 보기 · 파일 두기 번거로움 · 일반 한국어 문서 | `unit: chars`, `tokens` 400~500 |
| 표·숫자·영문이 아주 많은 문서를 글자 수로 | `tokens` 400 이하 |

### 부모-자식으로 쓰기 — 검색은 청크, LLM에는 절 (0.3.0~)

청크는 검색이 잘 되도록 작게 자른 것이라 그대로 LLM에 넘기면 문맥이 모자랄 수 있다. **검색은 작은 청크(자식)로 하고, LLM에는 그 청크가 속한 절(부모)을 넓혀 넘긴다.** `section_id`가 같은 청크끼리가 같은 절이므로, 검색된 청크의 `section_id`로 묶어 같은 절 형제 청크를 붙이면 된다. SimpleRAG가 이렇게 한다(`retrieve.rs`의 `expand` · `build_parent`, 설정 `generation.parent: section` · `parent_max_tokens: 400`).

1. **색인:** 청크마다 `text`와 함께 문서 식별자 · `no` · `section_id` · `tokens`(· `page`)를 저장한다.
2. **검색:** 평소처럼 청크로 검색 · 리랭킹.
3. **묶기:** 검색된 청크마다 키 **(문서, `section_id`)**. 같은 키가 또 나오면 건너뛴다.
4. **넓히기:** 같은 키의 형제를 `no` 순서로 모아, 검색된 청크를 가운데 두고 뒤·앞을 번갈아 붙인다. 합이 상한(예: 400토큰)을 넘기 직전에 멈춘다.
5. **잇기:** 형제의 접두 `[문서 > 절]` 첫 줄은 떼고 맨 앞에 한 줄만.
6. 부모 글을 `top_k`개까지 LLM 컨텍스트로. 근거 표시는 자식 청크의 쪽·경로.

| 주의 | 까닭 |
|---|---|
| 키는 반드시 (문서, `section_id`) | `section_id`는 문서 안에서만 0, 1, 2… |
| 상한을 둔다(SimpleRAG 400) | 큰 절은 수천 토큰일 수 있다 |
| 검색된 청크를 가운데에서 넓힌다 | 상한에 걸려도 맞는 부분이 잘리지 않게 |
| `section_id`가 `null`이면 넓히지 않는다 | 평문·고정 크기는 절이 없다 — 자식만 넘기거나 `no` 앞뒤로 |
| 작은 절이 묶인 청크 | `section_id`는 첫 절 번호. 뒤 절은 이미 그 청크 안에 있다 |
| 긴 줄을 창으로 자른 형제 | `overlap`만큼 글이 조금 되풀이될 수 있다 |

```python
def split_prefix(text):
    """청크 첫 줄 "[문서 > 절]" 을 떼어 (접두, 본문) 으로"""
    first, _, rest = text.partition("\n")
    if first.startswith("[") and first.endswith("]"):
        return first, rest.strip()
    return "", text.strip()


def expand(hits, chunks_of, top_k=3, max_tokens=400):
    """hits = 검색 순서의 [(문서 id, 청크)], chunks_of = 문서 id → 그 문서의 chunks"""
    out, seen = [], set()
    for doc, c in hits:
        sid = c["section_id"]
        key = (doc, sid) if sid is not None else (doc, "no", c["no"])
        if key in seen:                       # 같은 절은 한 번만
            continue
        seen.add(key)
        sibs = [x for x in chunks_of[doc] if sid is not None and x["section_id"] == sid] or [c]
        sibs.sort(key=lambda x: x["no"])
        i = next(k for k, x in enumerate(sibs) if x["no"] == c["no"])
        prefix, _ = split_prefix(c["text"])
        chosen, total = {i}, sibs[i]["tokens"]
        lo, hi = i - 1, i + 1
        while True:                           # 뒤·앞을 번갈아, 상한 직전까지
            grew = False
            if hi < len(sibs) and total + sibs[hi]["tokens"] <= max_tokens:
                chosen.add(hi); total += sibs[hi]["tokens"]; hi += 1; grew = True
            if lo >= 0 and total + sibs[lo]["tokens"] <= max_tokens:
                chosen.add(lo); total += sibs[lo]["tokens"]; lo -= 1; grew = True
            if not grew:
                break
        keys = sorted(chosen)
        body = "\n".join(split_prefix(sibs[k]["text"])[1] for k in keys)
        out.append({"doc": doc, "section_id": sid, "child_no": c["no"],
                    "nos": [sibs[k]["no"] for k in keys], "tokens": total,
                    "text": f"{prefix}\n{body}" if prefix else body})
        if len(out) >= top_k:
            break
    return out


doc = p.parse("36_연구소안전관리규정.docx", chunk=True)
chunks_of = {"연구소안전관리규정": doc["chunks"]}
hits = [("연구소안전관리규정", doc["chunks"][n]) for n in (12, 13, 6)]   # 검색 결과라고 하자
for r in expand(hits, chunks_of):
    context = r["text"]                       # ← LLM 프롬프트의 근거로
```

**실제로 돌린 결과** — SimpleRAG 샘플 `36_연구소안전관리규정_모코엠시스.docx`(청크 19개). 제9조는 청크 11·12·13, 제5조는 5·6으로 잘려 있다.

| 검색 순위 | 자식 청크 | 절 | 부모로 넓힌 결과 |
|---|---|---|---|
| 1 | 12 (제9조 3~5항) | 9 | 청크 11·12·13 → 제9조 전체(310토큰) |
| 2 | 13 (제9조 6항) | 9 | **건너뜀** — 같은 절이 이미 들어감 |
| 3 | 6 (제5조 3항) | 5 | 청크 5·6 → 제5조 전체(161토큰) |

자식 청크 12는 3~5항만 들고 있었지만, LLM에는 `[… > 제 9 조【 안전사고 예방조치 등 】]` 아래 1~6항 전체가 넘어간다. 절이 상한보다 길면 검색된 청크를 가운데 두고 앞뒤 일부만 들어간다. 상한은 LLM 컨텍스트와 `top_k`로 정한다(예: 3개 × 400 ≈ 1,200토큰).

### 중복 청크 알아보기 — `hash`와 `body_hash` (0.3.1~)

0.3.1부터 청크마다 지문(해시) 두 개가 붙는다. 청크 글과 경계는 그대로라 `chunk_version`은 1 그대로이고, 0.3.0으로 만든 색인을 다시 만들 필요는 없다.

한 줄로 줄이면 **`hash`는 "임베딩에 들어가는 글이 똑같다"**, **`body_hash`는 "접두를 빼면 내용이 똑같다"**이다.

| | `hash` | `body_hash` |
|---|---|---|
| 무엇의 지문 | `text` **그대로**(접두 `[문서 > 절]` 포함, 한 글자도 안 바꿈) | 접두 줄을 떼고 공백을 정리한 **본문** |
| 같으면 | 임베딩 입력이 같다 → **벡터도 같다** | 본문 글이 같다(문서 이름 · 절 경로는 다를 수 있다) |
| 주로 쓰는 곳 | **임베딩 재사용**(다시 색인할 때 바뀌지 않은 청크 건너뛰기), 같은 이름의 사본 찾기 | **검색 결과 중복 합치기**(이름이 다른 사본, 여러 문서에 똑같이 든 조항) |
| 임베딩 재사용 키로 | 된다 | **안 된다** — 접두가 다르면 벡터가 다르다 |
| 파일 이름이 다른 사본 | 다르다(접두에 문서 제목이 들어간다) | 같다 |

**만드는 규칙** — 둘 다 SHA-256(UTF-8 바이트)의 앞 16자리(소문자 16진수, 64비트)다.

- `hash` = SHA-256(`text`) 앞 16자리. 정리하지 않는다.
- `body_hash` = SHA-256(본문) 앞 16자리. 본문은 이렇게 만든다.
  1. `text`를 줄(`\n`)로 나눈다.
  2. **접두 줄을 뺀다.** 접두 줄은 공백을 정리하면 `[제목]`이거나, `[제목 > `로 시작해 `]`로 끝나는 줄이다(제목 = 결과의 `title`). 작은 절을 묶은 청크는 접두 줄이 여러 개라 모두 뺀다. 본문의 `[별표 1]` 같은 줄은 남는다. 제목이 비었으면 첫 줄이 `[…]`일 때만 뺀다.
  3. 남은 줄을 이어 연속 공백(띄어쓰기 · 줄바꿈 · 탭)을 한 칸으로 줄이고 앞뒤를 자른다.
  4. 그래서 **빈 글이 되면**(목차처럼 접두 줄만 든 청크) 접두를 떼지 않은 `text`를 3처럼 정리해 쓴다. 떼면 상관없는 청크들이 모두 "빈 글" 하나의 지문으로 묶인다(샘플에서 실제로 17개가 묶였다).

```python
import hashlib

def sha16(s):
    return hashlib.sha256(s.encode("utf-8")).hexdigest()[:16]

def squash(s):                                    # 연속 공백 → 한 칸, 앞뒤 자르기
    return " ".join(s.split())

def body_of(text, title):
    t, kept = squash(title), []
    for i, line in enumerate(text.split("\n")):
        l = squash(line)
        bracket = l.startswith("[") and l.endswith("]")
        if t:
            prefix = bracket and (l == f"[{t}]" or l.startswith(f"[{t} > "))
        else:
            prefix = bracket and i == 0               # 제목이 없으면 첫 줄만 접두로
        if not prefix:
            kept.append(line)
    return squash(" ".join(kept)) or squash(text)  # 접두뿐이면 접두를 남긴 글로

assert c["hash"] == sha16(c["text"])
assert c["body_hash"] == sha16(body_of(c["text"], doc["title"]))
```

이 코드의 값은 라이브러리 값과 12,075개 청크 모두 같았다(SimpleRAG 샘플 41건 × 설정 4가지). 연동에서는 라이브러리 값을 그대로 쓰고, 이 코드는 0.3.0 청크에 지문을 붙이거나 값을 검사할 때 쓴다.

**실제 예 — 이름이 다른 사본.** `14.유형자산관리지침_19.03.29`와 `58_유형자산 관리 지침-2019.03.29-변경안`의 3번 청크다. 본문이 같아 `body_hash`는 같고, 문서 제목이 달라 `hash`는 다르다.

```json
{"no": 3, "hash": "ea50b474b940ba6c", "body_hash": "1c4466a6c270a853", "text": "[14.유형자산관리지침_19.03.29 > 2. 내용연수와 폐기]\n2. 내용연수와 폐기\n가) 노트북, …"}
{"no": 3, "hash": "a13ab7896ad672fd", "body_hash": "1c4466a6c270a853", "text": "[58_유형자산 관리 지침-2019.03.29-변경안 > 2. 내용연수와 폐기]\n2. 내용연수와 폐기\n가) 노트북, …"}
```

샘플 41건(청크 4,072개, 기본 설정) 전체 결과:

| 무엇 | 결과 | 뜻 |
|---|---|---|
| 같은 `hash` | 22묶음 · 69개 | 모두 한 문서 안에서 같은 글이 되풀이된 것(`1. 제안요청서` 243번 = 276번). 임베딩은 한 번이면 된다 |
| 다른 문서끼리 같은 `hash` | 0묶음 | 샘플에 같은 이름의 사본이 없다 |
| 다른 문서끼리 같은 `body_hash` | 38묶음 · 76개 | 유형자산 두 문서 19개, `36_연구소안전관리규정_모코엠시스` ↔ `연구소안전관리규정` 19개(전부) |
| 유형자산 두 문서 중 다른 `body_hash` | 23 · 24개 중 4~5개 | 변경안에서 실제로 고친 곳과, 그 때문에 경계가 밀린 청크 |

**쓰기 1 — 임베딩 재사용(`hash`)**

```python
known = db.vectors_by_hash()                 # 이미 저장한 {hash: 벡터}
for c in doc["chunks"]:
    vec = known.get(c["hash"])
    if vec is None:                          # 처음 보는 글만 임베딩
        vec = known[c["hash"]] = embed(c["text"])
    db.save(doc_id, c, vec)
```

`body_hash`로 벡터를 재사용하면 안 된다. 임베딩에는 접두까지 붙은 `text`가 들어가서, `[인사규정 > 부칙]`과 `[보안규정 > 부칙]` 아래의 같은 문장은 `body_hash`는 같아도 벡터는 다르다.

**쓰기 2 — 검색 결과 중복 합치기(`body_hash`)** — 지우지 말고 "같은 내용: 다른 문서" 목록으로 출처를 남긴다. 어느 판이 최신인지는 지문이 알려 주지 않는다.

```python
def dedup(hits):
    """hits = 검색 순서의 [{"doc": 문서, "chunk": 청크}] → 같은 본문은 하나로, 나머지는 also 에"""
    out, first = [], {}
    for h in hits:
        k = h["chunk"]["body_hash"]
        if k in first:
            first[k]["also"].append(h["doc"])
            continue
        first[k] = dict(h, also=[])
        out.append(first[k])
    return out
```

부모-자식과 함께 쓰면 순서는 **검색 → `body_hash`로 중복 합치기 → (문서, `section_id`)로 묶기 → 절 확장 → LLM**이다. 중복을 먼저 합쳐야 같은 내용의 두 문서가 근거 자리 두 개를 차지하지 않는다.

**알아 둘 점**

| 주의 | 내용 |
|---|---|
| 같은 지문 ≠ 같은 문서 | `hash`가 같아도 한 문서 안의 다른 자리일 수 있다. `body_hash`가 같아도 "이 규정은 공포한 날부터 시행한다" 같은 상투 문구는 여러 문서에 똑같다. 쪽 · 절 · 문서 정보는 따로 남긴다 |
| 비슷한 글은 못 잡는다 | 한 글자만 달라도 지문이 완전히 다르다. docx · pdf 판, 고친 판은 일부만 같다. "거의 같은" 글은 SimHash · MinHash나 벡터 유사도로 |
| 설정이 같을 때만 비교 | `tokens` · `overlap` · `mode` · 토크나이저가 다르면 경계가 달라 지문도 다르다. `chunking`이 같은 청크끼리만 비교한다 |
| 공백만 다른 글 | `body_hash`는 띄어쓰기 · 줄바꿈 차이를 무시하고, `hash`는 무시하지 않는다(공백이 다르면 벡터도 다를 수 있다) |
| 접두를 끈 경우 | `"prefix": false`면 두 지문은 공백 정리 차이만 남는다 |
| 보안 용도 아님 | 64비트 지문은 중복 찾기용이다. 우연히 겹칠 확률은 청크 1억 개에서도 약 0.03%다 |

### 청킹 다듬기 옵션 (0.4.0~)

DecideRAG에 붙여 보며 찾은 기법(검토서 `plan/청킹기법_추가검토_DecideRAG_20261127.md`)을 청킹 옵션으로 더했다. **모두 기본 꺼짐**이라 켜지 않으면 0.3.x와 글자 하나까지 같은 청크 · `chunking` · `blocks`가 나온다(시험 문서 59건 × 설정 4가지, 청크 14,389개). 그래서 `chunk_version`은 1 그대로이고, 켠 옵션만 결과 `chunking`에 적힌다. 옵션은 다른 청킹 옵션과 같은 자리(열 때 · 호출마다 · `sdp_chunk` · `sdp_set_option`)에 준다.

| 옵션 (기본값) | 하는 일 |
|---|---|
| `heading_patterns` (`[]`) · `heading_max_chars` (60) · `heading_level` (`"child"`) | 정규식으로 시작하고 60자 이하인 문단 · 목록을 **제목**으로. `"child"` = 앞 제목의 한 단계 아래(사례끼리 형제), 1~9 = 그 수준. `source`는 `regex` |
| `demote_sentence_headings` (false) | 60자보다 길거나 "다." "함." "음." "임." "됨." "요."로 끝나는 제목을 **본문**으로. `heading_patterns`와 함께 켜면 문장형 문단은 제목으로 올리지도 않는다 |
| `heading_level_by_number` (false) | 제목 앞 번호로 수준 — `1.` → 1, `1.2` → 2, `13.1.2` → 3. `가.` · `1)` · `(1)` · `①` 등은 처음 나온 순서대로 한 단계씩 아래. 번호 없는 제목은 그대로 |
| `short` (`"drop"`) | `min_tokens` 미만 청크 — `"merge"`면 앞 청크 뒤에, 안 되면 다음 청크 앞에 붙인다(`hard_max` 이하일 때). 못 붙이면 짧은 채로 남긴다 |
| `carry_short_line_chars` (0) | 크기 때문에 끊을 때 마지막 줄이 이 글자 수 미만이면 다음 청크 앞에도("(단위 : 원)", 조항 머리 문장) |
| `sentence_endings` (`"basic"`) | `sentence_split`의 문장 끝 — `"ko"`면 마침표 없는 `다 · 요 · 음 · 함` 뒤 공백도 |
| `title_clean` (false) | 접두의 문서 제목에서 앞 번호 · 끝 날짜 · `[1]`을 뗀다("25.출장여비규정_16.04.01" → "출장여비규정"). `body_hash`도 이 제목으로 |

- 제목 옵션은 청킹용 **문서 사본**에만 쓰인다. 결과 `blocks`는 그대로다(`blocks_version` 7). 평문(legacy)에는 쓰이지 않는다.
- 순서: 문장형 제목 거르기 → 번호로 수준 → 패턴 제목. 정규식은 Rust `regex` 문법(앞보기 · 뒤보기 없음), 틀리면 `-1`.

```python
doc = p.parse("37_청탁금지법_Q&A_사례집.pdf", chunk={
    "unit": "chars", "tokens": 700, "hard_max": 900,
    "heading_patterns": [r"^\s*(사례|Q|질의)\s*\d+"],      # 숫자가 붙은 것만
    "demote_sentence_headings": True,
    "short": "merge", "min_tokens": 150,                # DecideRAG 의 "150자 미만 합침"
    "carry_short_line_chars": 200,
    "title_clean": True,
})
```

**실제로 잰 것** — 검토서와 같은 시험 문서 18건, 글자 700 · 상한 900, OCR 끔(기본 청크 516개).

| 옵션 | 결과 |
|---|---|
| `heading_patterns` (사례 · Q · 질의) | 청탁금지법 사례집: 청크 190 → 240, 경로에 "사례"가 든 청크 9 → 224, 경로 종류 22 → 116. 다른 16건은 그대로. 김영란법 사례집은 "사례금에 포함되지 않는다."도 제목이 됐다 — 숫자 필수 패턴이나 `demote_sentence_headings`로 빠진다 |
| `demote_sentence_headings` | 4건의 제목 68개가 본문으로(출장여비규정 40 · 동호회규정 25 등). 조항 문장이 곧 소제목인 문서는 윗 절 본문으로 합쳐지니 문서 모양을 보고 켠다 |
| `heading_level_by_number` | 2건이 바뀜. PDF에서 글자 크기로 추론한 가짜 제목("28. 선고 … 결정)")도 맨 위로 — 번호가 곧 구조인 규정 문서에 쓴다 |
| `short: "merge"` | 기본 `min_tokens` 16으로는 59건 어디서도 버려지는 청크가 없었다. `min_tokens` 150(글자)이면 20개가 버려지는데 merge는 20개 모두 이웃에 붙여 남겼다 |
| `carry_short_line_chars: 200` | 청크 516 → 531, 마지막 줄이 다음 청크 앞에 다시 들어간 곳 278 |
| `sentence_endings: "ko"` | 700자에서는 변화 없음. 토큰 128에서는 SimpleRAG 샘플 41건 중 5건이 바뀜 |
| `title_clean` | "03.경조사지원규정_12.01.01" → "경조사지원규정" 등, 번호 · 날짜 없는 pptx 3건은 그대로 |

검색 · 정답률 효과는 아직 재지 않았다(청크 모양만 확인).

### 글자층에서 빠진 숫자 고치기 — 강제 OCR (0.4.0~)

어떤 PDF는 글자층에서 숫자가 빠져 있다("제8조제1항" → "제 조제 항"). 글자층이 있어 스캔 쪽 판정에 걸리지 않으므로, 호출 옵션으로 쪽을 골라 **글자층이 있어도 OCR**하고 그 글로 고친다. 기본은 꺼짐.

| 호출 옵션 `ocr.*` | 뜻 |
|---|---|
| `force_pages` | OCR할 쪽 번호(1부터) 배열 |
| `force_when` | `"missing_digits"` = 숫자 빠짐 흔적(`제 조` · `조제 항` · ` 회 만원` · ` 만원 ` 등)이 있는 쪽을 스스로 고른다. `force_pages`와 합친다 |
| `force_mode` | `"fill"`(기본) = 빠진 숫자 틈만 OCR 글로 채움, 띄어쓰기는 글자층 것 / `"replace"` = 그 쪽 본문 블록을 OCR 줄 문단으로 바꿈(제목 구조 사라짐) |

```python
doc = p.parse("청탁금지법_Q&A_사례집.pdf", ocr={"force_when": "missing_digits"}, chunk=True)
print(doc["ocr"]["forced"])        # {"pages": [...], "mode": "fill", "fixed": 1007, "tried": 3203}
```

**fill 규칙**(DecideRAG `ocrfix.py`와 같다): 쪽 전체 OCR(글자층과 겹친 줄도 남김, 캐시의 따로 칸에 저장) → 블록과 쪽 OCR의 글자(한글 · 영문 · 한자)만 맞춤 → 맞은 글자 90% 미만이거나 흩어지면 그대로 → 이웃한 두 글자가 OCR에서도 이웃하고 그 틈에 숫자가 있을 때만 그 틈을 바꿈. 표 · OCR 글 블록은 건드리지 않고, 고친 블록은 `source: "ocr_fix"`.

결과 `ocr.forced` = `{"pages", "mode", "fixed", "tried"}`. PDF가 아니거나 OCR을 쓸 수 없으면 `skipped`(파싱은 성공). `deferred` 모드여도 고른 쪽은 이 호출 안에서 OCR한다.

**실제 결과** — `37_청탁금지법_Q&A_사례집[1].pdf`(213쪽), `force_when: "missing_digits"`, fill:

| 무엇 | 결과 |
|---|---|
| 고른 쪽 · 시간 | 155쪽, 처음 458초(쪽당 약 3초) · 캐시가 찬 두 번째 2.3초(결과 같음) |
| 흔적 패턴이 있던 블록 | 707개 중 679개 고침(96.0%, DecideRAG 94.5%) |
| 고친 블록 전체 | 1,007개 — 흔적 패턴엔 안 걸리던 "인원이 명이라고" → "10명이라고" 등 325개 포함 |
| 잘못 바꾼 글자 | 한글 · 영문 글자가 바뀐 곳 0(숫자 틈만 바뀜) |
| 남은 28개 | 숫자가 블록 맨 앞 · 끝에 있거나 블록이 아주 짧은 것("제 조") |

- `replace`는 띄어쓰기 빠진 OCR 글이 그대로 들어가므로 숫자만 문제인 PDF는 `fill`을 쓴다.
- OCR은 쪽마다 수 초 — 쪽을 알면 `force_pages`로 좁히고, `ocr.cache_dir`를 주면 다음에 다시 쓴다.

### 마크다운(MD)으로 받기 (0.5.0~)

> 설계: `plan/MD출력_설계서_20261129.md`. 0.4.x 라이브러리에 아래 옵션을 넘기면 `-1`(모르는 옵션)이다.

블록(제목 · 목록 · 표 …)을 MD 글로 쓰는 렌더러 하나를 두 곳에서 쓴다. **둘 다 기본 꺼짐**이고, 켜지 않으면 0.4.x와 글자 하나까지 같다.

| | 켜는 법 | 결과 |
|---|---|---|
| **문서 MD** | 호출 옵션 `"markdown": true` | 결과에 `"markdown": "<문서 전체 MD>"` |
| **MD 청크** | 청킹 옵션 `"format": "md"` (열 때 · 호출마다 · `sdp_chunk` · `sdp_set_option("chunk.format", "\"md\"")`) | 청크 `text`가 MD. 결과 `chunking`에 `"format": "md"` |

```python
doc = p.parse("보고서.docx", markdown=True)                    # doc["markdown"]
doc = p.parse("보고서.docx", chunk={"format": "md"})            # 청크 text 가 MD
```

| 블록 | MD |
|---|---|
| heading (level n) | `#`×n (7~9는 `######`) |
| list_item (level n) | 들여쓰기 2×(n−1) + `- ` (글머리표 `•` 등은 떼고, `1.` `2)`로 시작하면 그 번호를 그대로). 깊이 5 이상은 4 |
| table | `\| 머리 \|` + `\|---\|` + 값 행. 머리글 2행 이상은 열마다 ` / `로 이음, 머리글 0행(첫 행이 머리글처럼 보이지 않는 표 — PDF 표에 많다)은 빈 머리글 |
| note | `> ` |
| code | ```` ``` ```` 울타리 |
| paragraph · caption | 그대로(줄 머리 `#`만 `\#`) |
| header · footer · page_number · toc | 내지 않음(청크와 같다) |

- **자르는 기준은 MD 글이 아니라 블록이다.** 그래서 큰 표를 쪼개도 조각마다 MD 머리글 + 구분 줄이 다시 붙고, 쪽(`page`)도 찾는다. MD 글을 `#`로 잘라 쓰면 둘째 조각부터 머리글 · 쪽을 잃는다.
- MD 청크의 크기(`tokens`)는 MD 글로 잰다 — `#` · `- ` · `|---|`만큼 본문이 조금 덜 들어간다. `hash`도 text 판과 다르다.
- **권하는 쓰임**: 임베딩 · 검색용은 기본 `text`(기호는 검색을 거의 돕지 않고 토큰만 쓴다), LLM에 보여 줄 글이 필요하면 `md`. 둘 다 필요하면 `sdp_chunk`로 한 번 더 자른다(파싱 없이 빠르다).
- 폴백 평문(legacy — hwp · ppt · xls · txt …)은 블록이 없어 `markdown` = `raw_text` 그대로, 청크도 평문 그대로다.
- PDF 제목은 글자 크기로 **추론**한 것이라 `#` 수준이 틀릴 수 있다. 굵게 · 링크 · 그림은 블록에 없어 MD에도 없다. 자동 번호 목록(docx 1. 가.)은 문서 글에 번호가 없어 `- `로 나온다.
- CLI: `sdp md <파일> [--out x.md]` · `sdp parse <파일> --md` · `--chunk-format md`.

**0.5.0에서 함께 바뀐 것 — 저장한 결과 · 색인은 다시 만든다**

| 값 | 바뀜 | 까닭 |
|---|---|---|
| `blocks_version` | 7 → 8 | docx에서 번호 매기기(`numPr`) 없이 `List Bullet` · `List Number` 스타일만 쓴 문단이 `paragraph` → `list_item`(level = 스타일 끝 숫자). text 청크 글은 그대로 |
| `chunk_version` | 1 → 2 | 표 머리글 + 첫 행이 청크 크기를 넘을 때 **머리글만 든 청크**가 나오던 것을 없앴다(text · md 모두). 머리글은 첫 행과 함께 담긴다. 다른 청크는 그대로 |

SimpleRAG처럼 두 값으로 재색인을 정하는 호스트는 0.5.0으로 올리면 색인을 다시 만든다.

**0.5.1에서 바뀐 것 — PDF 결과가 바뀌므로 색인을 다시 만든다** ([bong][2026-12-02])

| 값 | 바뀜 | 까닭 |
|---|---|---|
| `blocks_version` | 8 → 9 | PDF 글자층에서 한글과 글꼴이 다른 영문 · 숫자 · 문장부호가 줄 끝으로 밀리던 것을 x 좌표 순서로 바로잡았다(`자가학습 기반 솔루션은 의 … AI AI , AI` → `자가학습 기반 AI 솔루션은 AI의 …`). 낱말 사이 겹친 공백(NBSP + pdfium 이 만든 공백)도 하나로 줄였다. PDF 외 형식은 그대로 |

`chunk_version`은 그대로(2)다 — 청크 규칙은 같고 청크 글은 블록 글을 따라 바뀐다.

**0.7.0에서 바뀐 것 — PDF 조문 문서 제목, 규정류 색인을 다시 만든다** ([bong][2026-12-05])

| 값 · 블록 | 바뀜 | 내용 |
|---|---|---|
| `blocks_version` | 10 → 11 | 아래 PDF 블록 변화 때문. 조문 문서가 아닌 PDF · PDF 외 형식의 결과는 그대로 |
| `heading` (조문 문서) | 조 제목이 생기고 호 · 목 · 항 제목이 사라짐 | 줄 머리 `제N조(제목)` 이 `heading`(편 › 장 › 절 › 관 › 조 순 `level`, 문서에 나온 단위만), 같은 줄 본문은 바로 뒤 `paragraph`. `제N장/절` · `부칙` · `[별표 N]` · `[별지 제N호 서식]` 표지 줄은 제목(장과 같은 단), 표지 아래 가운데 짧은 줄은 표 · 서식 제목(한 단 아래). `1.` `가.` `①` 줄은 조문 줄보다 크거나 굵을 때만 제목 — 청크 머리글(`[문서 > 절]`)이 호 단위가 아니라 장 › 조 단위가 된다 |
| `paragraph` · `caption` | 되살아남 | 본문 줄마다 테두리 없는 흰 사각형을 깐 PDF 에서 줄이 `caption`(제목 띠)으로 빠지던 것 → 보통 본문 줄로(상자 판정에서 흰 채움 경로를 뺌) |

옛 결과가 필요하면 `{"pdf": {"article_headings": false}}` 로 연다(흰 채움 사각형 변화는 남는다). `chunk_version` 2 · ABI 1 그대로.

**0.6.0에서 바뀐 것 — PDF 구조 개선, 색인을 다시 만든다** ([bong][2026-12-02], 설계서 `plan/PDF구조개선_제목·상자·공백_설계서_20261202.md`)

| 값 · 블록 | 바뀜 | 내용 |
|---|---|---|
| `blocks_version` | 9 → 10 | 아래 PDF 블록 변화 때문. PDF 외 형식의 결과는 그대로 |
| `heading` | 크게 늘어남 | 제목 판정 v2 가 기본(`pdf.infer_headings: "style"`). 정부 보고서 번호 체계(`1.` › `가.` › `(1)` › `◎`)를 잡고 같은 꼴은 문서 안에서 늘 같은 `level`. 번호 없는 제목은 글자 높이 순. 책갈피가 3개 이상이면 책갈피 제목 · 깊이가 먼저(번호가 그림이라 글자층에 없는 제목도 번호를 떼고 맞춤), 그보다 앞의 큰 표지 제목은 `level` 1. 책갈피가 없으면 태그 PDF 의 `/H1`~`/H6` 표시로 단을 나눔. 저자 · 소속 줄 · 저자 명단 · 여백 세로 글 · 굵은 라벨 뒤 본문이 이어지는 줄은 제목이 아니다. `source` 는 `inferred` |
| `caption` | 새로 나옴 | 그림 · 표 제목(`[ … ]` · `표 1-2-1 …` · `그림 3 …`), 단위 · 출처 줄(`(단위 : …)` · `(Base : …)` · `* 출처:`), 차트 위 제목 줄 · 제목 띠. 청크에는 다른 글 블록처럼 들어간다 |
| `paragraph` (상자) | 묶임 | 표가 아닌 닫힌 테두리 상자 하나 = 문단 블록 하나, 상자 안 줄은 `\n` 으로 잇는다(꺾인 글머리는 한 줄로). 상자 안 줄은 제목으로 올리지 않는다 — 상자 하나가 절이 되어 청크가 잘게 쪼개지지 않게. 다만 상자 본문보다 확실히 큰(1.3배↑) 맨 앞 1~3줄은 상자 제목으로 떼어 상자 블록 앞에 두고 제목 판정에 맡긴다(옆 상자 제목 · `Box 5.2 …`) |
| `table` | 늘어남 | 점선으로 그린 통계표 · 바깥 세로선 없는 가로선 표 · 선 없는 표(글 배치)를 찾는다. 병합 셀은 지금처럼 행마다 펼친다 |
| 읽기 순서 | 바뀜 | 쪽 안 줄을 배치(재귀 XY 자르기) 순서로 — 2단은 왼쪽 단 먼저, 쪽 맨 위 캡션 · 맨 아래 각주는 제자리, 여백 세로 글은 맨 뒤(`pdf.reading_order`) |
| 글 공백 | 접힘 | PDF 글 블록 줄 앞뒤 공백을 떼고 2칸↑ 공백을 1칸으로(목차 꼴 줄은 그대로) |

옛 결과가 필요하면 `{"pdf": {"infer_headings": false, "boxes": false}}` 로 연다(표 · 공백 변화는 남는다). `chunk_version` 2 · ABI 1 그대로.

## 4. 언어별 핵심 사용법

### Python

```python
from struct_docparse import DocParser, DocParseError

with DocParser("lib/libstruct_docparse.so", {"ocr": {"enabled": True}}) as p:   # Windows: r"lib\struct_docparse.dll"
    doc = p.parse("보고서.hwpx")                       # dict
    for b in doc["blocks"]:
        print(b["type"], b["text"][:40])
```

메서드: `version()` · `status()` · `parse(path, title=, keep_pages=, ocr=, chunk=)` · `chunk(doc, opts)` · `extract_text` · `set_option` · `ocr_pages` · `ocr_file` · `pdf_info` · `close()`

### Rust

- 필요한 것: `bindings/rust/struct_docparse.rs`(src/에 복사), `lib/` 폴더 통째, 크레이트 `libloading = "0.8"`, `serde_json = "1"`
- 헤더와 `.dll.lib`는 필요 없다(실행 중에 DLL을 연다).
- 가장 빠른 확인: `cd examples/rust` 후 `cargo run --release -- "문서 경로"`

```rust
let sdp = StructDocParse::open(dll_path, r#"{"ocr":{"enabled":true}}"#)?;
let doc = sdp.parse(path, None)?;                 // serde_json::Value
// blocks가 비어 있으면 raw_text를 본다 (legacy 형식)
```

메서드: `open` · `version` · `parse(path, call_opts)` · `chunk(doc_json, opts)` · `extract_text` · `status` · `pdf_info` · `set_option`. 오류 `SdpError`는 `code`와 `msg`를 가진다. Drop될 때 자동으로 닫힌다. Rust 프로젝트는 `sdp-core` crate를 직접 의존해 DLL 없이 쓸 수도 있다.

**자주 막히는 곳:** 인자에 `parse`를 넣으면 파일로 보고 `-2`가 난다. legacy 형식에서 블록이 0개인 것은 정상이다. lib 안 파일을 흩어 놓으면 pdfium · OCR이 실패한다.

### C / C++

- Windows(MSVC): `cl /utf-8 /I include example.c lib\struct_docparse.dll.lib shell32.lib`. 실행 시 DLL이 보이도록 `lib\`에 두거나 PATH에 넣는다.
- 리눅스(gcc): `gcc -std=c99 -I include example.c -L lib -lstruct_docparse -Wl,-rpath,'$ORIGIN/lib'`
- 링크 없이 `LoadLibraryW`/`dlopen`으로 열어도 된다.

### Java

JNA 5.x(Java 8+)를 쓴다. `bindings/java/structdocparse/`를 소스에 넣는다(Maven: `net.java.dev.jna:jna:5.14.0`).

```java
try (StructDocParse sdp = StructDocParse.load("lib/libstruct_docparse.so", "{}")) {
    Map<String, Object> doc = sdp.parse("보고서.hwpx", null);
}
```

Java 22 이상은 JNA 없이 표준 FFM으로도 붙일 수 있다.

### PHP (미시험)

PHP 7.4+ FFI 확장이 필요하다(`extension=ffi`, FPM에서는 `ffi.enable=true`). `StructDocParse::load(경로, 옵션배열)` → `parse()` → 연관 배열.

### C# · Node.js · Go (미시험)

각각 P/Invoke(`LPUTF8Str` 마샬링), koffi, cgo로 같은 C 함수를 부른다. 원본 9장에 시작용 코드 조각이 있다.

## 5. 리눅스

| 부분 | 필요 glibc | 되는 배포판 예 |
|---|---|---|
| 문서 파싱 (`libstruct_docparse.so` · `libpdfium.so`) | 2.15 이상 | CentOS 7 / RHEL 7 이상, Ubuntu 14.04 이상 |
| OCR (`libonnxruntime.so` 1.22) | 2.27 이상 | RHEL/Rocky/Alma 8 이상, Ubuntu 18.04 이상, Debian 10 이상 |

- **0.3.0부터 문서 파싱 요구 glibc가 2.15 → 2.17**로 오른다(청킹용 토크나이저). CentOS 7 / RHEL 7 이상은 그대로 돈다.
- **CentOS 7에서는 OCR이 안 된다** (`-5`). glibc 2.27 이상 서버나 rockylinux:8 같은 컨테이너를 쓴다. OCR을 안 쓰면 `{"ocr":{"enabled":false}}`로 연다.
- 직접 빌드: `bash scripts/linux-build.sh` (빌드서버에서 빌드 · 시험 · Windows 결과와 비교 · 묶기까지), `bash scripts/linux-examples.sh` (예제 실행)

## 6. 문제 해결

| 증상 | 원인 | 해결 |
|---|---|---|
| 라이브러리를 못 연다 | 경로 오류 또는 32비트 | 절대 경로 사용, x64만 지원 |
| 한글 경로가 모두 `-1` | UTF-8이 아님 | UTF-8로 바꿔 넘긴다 |
| 그림 · 스캔 PDF가 `-5` | onnxruntime 버전 · glibc 2.27 미만 · 모델 없음 | `ocr.reason`과 오류문 확인 |
| 그림이 `-4` | OCR 꺼짐 | 정상 동작, OCR을 켠다 |
| PDF가 `-3` + "pdfium 적재 실패" | pdfium이 옆에 없음 | lib/ 통째로 두거나 `runtime.pdfium` 지정 |
| 메모리가 계속 늘어 보임 | OCR 엔진이 올라가 있음 | 다 쓴 뒤 `sdp_ocr_unload` |
| `-99` | 라이브러리 내부 오류 | 해당 파일을 보내 수정 요청 (다른 파일은 계속 처리됨) |

## 7. C 함수 목록 (`include/struct_docparse.h`)

| 함수 | 하는 일 |
|---|---|
| `sdp_abi_version()` | 함수 모양 버전 (1) |
| `sdp_version()` | 버전 문자열 (해제 안 함) |
| `sdp_open(opts, log_cb, user, &h)` | 옵션 설정 · 핸들 생성 |
| `sdp_close(h)` | 핸들 닫기 (OCR 엔진도 내림) |
| `sdp_set_option(h, key, value)` | 실행 중 옵션 변경 |
| `sdp_get_status(h, &out)` | OCR 상태 · 이유 · 모델 위치 · pdfium 적재 여부 |
| `sdp_supports(h, path)` | 1 블록 / 2 평문 / 0 미지원 (확장자 기준) |
| `sdp_parse(h, path, call_opts, &out)` | 문서 파싱 → 결과 JSON (호출 옵션 `chunk`로 청크도 — 0.3.0~, `markdown`으로 문서 MD도 — 0.5.0~) |
| `sdp_chunk(h, doc_json, chunk_opts, &out)` | 0.3.0~ 저장한 파싱 결과를 다시 청킹 |
| `sdp_extract_text(h, path, fix_tables, &out)` | 블록 없이 평문만 |
| `sdp_ocr_pages(...)` | 쪽 OCR → 캐시 (deferred 방식) |
| `sdp_ocr_file(h, path, pages, &out)` | OCR 결과만 (캐시 안 씀) |
| `sdp_ocr_unload(h)` | OCR 엔진 내리기 |
| `sdp_ocr_cache_remove(h, hash)` | OCR 캐시 한 건 삭제 |
| `sdp_pdf_info(h, path, &out)` | PDF 속성 · 쪽 수 · 책갈피 수 |
| `sdp_pdf_page_texts(h, path, &out)` | PDF 쪽별 글자층 글 |
| `sdp_last_error()` | 이 스레드의 마지막 오류문 (해제 안 함) |
| `sdp_free(p)` | 결과 문자열 해제 |

## 8. 시험 기록 (2026-11-16)

- 리눅스 빌드(CentOS 7.9): Rust 단위 시험 15개 통과, `.so` 5.2MB, 요구 glibc 2.15
- 리눅스와 Windows 결과 비교: 합성 문서 10/10, 실제 업무 문서 13/13 일치
- Windows와 분리 전 SimpleRAG 결과 비교: 실제 문서 84/84 일치
- 예제 실행: Python · Rust · C · Java는 시험함, PHP · C# · Node.js · Go는 돌려 보지 않음
- CentOS 7에서 OCR은 안 됨 (glibc 2.27 필요)

**청킹 시험 (2026-11-27 · 0.3.0)**

- 청킹 단위 시험 11개 통과 (sdp-core 전체 49개 통과)
- SimpleRAG 청크와 비교: 실제 문서 62건 × 설정 4가지(기본 · 크기 256 · 통째 표 끔 · 약한 초과 1.2) 모두 청크 모든 필드가 같음
- 토크나이저 리눅스 빌드(CentOS 7 · gcc 4.8.5): 빌드됨, 토큰 결과 Windows와 같음, `.so` +2.1MB, 요구 glibc 2.17
- DLL을 거쳐(`sdp chunk`) 같은 62건 × 4가지 설정도 SimpleRAG 청크와 모두 같음
- 청킹을 켜지 않은 결과 = 0.2.0 결과 (시험 문서 16/16, `parser` 버전 글만 다름)
- Python 바인딩(`parse(chunk=True)` · `chunk()` · 글자 단위 · 오류 `-1`) · Rust 바인딩 예제 빌드 · Java 바인딩 `parse` · `chunk()` 확인 (Windows). PHP는 돌려 보지 않음

**청크 지문 시험 (2026-11-27 · 0.3.1)**

- 단위 시험(SHA-256 표준값 · 접두 줄 여러 개 · `[별표 1]` 남기기 · 제목 없음 · 접두뿐인 청크 · 다른 문서 같은 본문) 통과 (sdp-core 전체 54개 통과)
- Python 재현 코드 = 라이브러리 값: SimpleRAG 샘플 41건 × 설정 4가지(기본 · 접두 끔 · 글자 400 · 고정 크기), 12,075개 청크 모두 같음
- 청크 글 · 경계는 0.3.0과 같고 지문 두 필드만 늘었다(`chunk_version` 1 그대로)

**청킹 다듬기 · 강제 OCR 시험 (2026-11-27 · 0.4.0)**

- 단위 시험(새 청킹 옵션 7가지 · 강제 OCR fill · replace · 쪽 고르기) 통과 (sdp-core 전체 64개 통과)
- 옵션을 켜지 않은 결과 = 0.3.1 결과: 59건 × 설정 4가지, 청크 · chunking · blocks 236/236 같음(청크 14,389개)
- 강제 OCR fill: 청탁금지법 사례집 155쪽, 흔적 블록 707개 중 679개(96.0%) 고침, 글자가 바뀐 곳 0
