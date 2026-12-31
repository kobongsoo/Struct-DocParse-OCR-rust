# Struct-DocParse-OCR (struct_docparse.dll)

구조화 문서 파서 + OCR. 파일 하나를 받아 **블록 단위 글 + 라벨**(heading · paragraph · list_item · table · caption · code · header · footer · page_number · toc · note)을 JSON 으로 돌려준다.
0.3.0 부터는 원하면 그 블록을 **검색(RAG)용 청크**로 잘라 함께 돌려준다(SimpleRAG 와 같은 규칙 — 아래 '블록 단위 청킹').
SimpleRAG Rust 판의 `docmodel` · `ocr` · `pdfium` · 폴백 추출기를 로직 그대로 옮겨 DLL 로 분리했다(설계서: `SimpleRAG/plan/구조화문서파서_DLL분리_설계서_20261116.html`).

| 형식 | 경로 |
|---|---|
| docx · pptx · xlsx · hwpx · **hwp** · doc · pdf · html · md · ipynb | 블록(라벨 포함). hwp 는 0.8.0 부터 — 그전 판과 HWP 3.x · 배포용 문서는 폴백 평문 |
| ppt · xls · txt · csv 등 | 폴백 평문(`format: "legacy"`, `raw_text`) |
| png · jpg · tif · bmp · 스캔 PDF 쪽 | OCR (켜고 끌 수 있음, 기본 켬) |

## 받기 — 빌드 없이 바로 쓰기

**빌드한 라이브러리(DLL · .so)는 저장소가 아니라 [GitHub Releases](https://github.com/kobongsoo/Struct-DocParse-OCR-rust/releases) 에 있다.** 최신 판을 받아 풀면 된다.

| 파일 | 플랫폼 |
|---|---|
| `struct_docparse-<버전>-<커밋>-windows-x64.zip` | Windows 10/11 64비트 |
| `struct_docparse-<버전>-<커밋>-linux-x64.tgz` | 리눅스 x86_64 (glibc 2.17 이상, OCR 은 glibc 2.27 이상) |
| `struct_docparse-<버전>-<커밋>-macos-arm64.tgz` | macOS Apple Silicon (macOS 14 이상 — onnxruntime 1.29.0 기준) · [bong][2026-11-30] 추가 |

풀면 `lib/` 에 라이브러리(`struct_docparse.dll` · `libstruct_docparse.so` · `libstruct_docparse.dylib`) · 시험 CLI(`sdp`) · pdfium · onnxruntime · OCR 모델이 함께 있다.
라이브러리가 **자기 옆 폴더**에서 런타임과 모델을 찾으므로 `lib/` 폴더째 둔다. 그 밖에 `include/`(C 헤더) · `bindings/` · `examples/` · `doc/`(설명서) · `licenses/`.

```bash
./lib/sdp version
./lib/sdp parse 문서.docx
```

저장소의 `third_party/`(pdfium · onnxruntime) · `models/ocr/` 는 소스에서 빌드할 때 쓰는 런타임 · 모델이다 — 이 프로젝트가 만든 DLL 은 저장소에 커밋하지 않는다(`target/` 은 git 에서 뺀다).

## 구성

```
crates/sdp-core   파서·OCR 본체 (rlib) — api.rs 가 바깥 입구
crates/sdp-ffi    C ABI DLL → target/release/struct_docparse.dll
crates/sdp-cli    시험·덤프·같음 비교 도구 → target/release/sdp.exe
include/struct_docparse.h     C 헤더 (ABI 1)
bindings/python/struct_docparse.py   ctypes 래퍼(측정용)
tools/            baseline.py(분리 전 기준 만들기) · compare_index.py(두 SimpleRAG 색인 비교)
tools/make_samples.py   시험용 합성 문서 만들기
tests/samples/    지어낸 시험 문서 10건(docx · xlsx · pptx · md · txt · PDF · 스캔 그림 · 스캔 PDF), 목록 tests/samples.txt
tests/private/    실제 업무 문서로 시험할 때 두는 곳 — git 에 올라가지 않는다
models/ocr/       OCR 모델 3개(PaddlePaddle PP-OCR, Apache-2.0) — 출처 · 체크섬은 models/ocr/README.md
third_party/      런타임 — Windows(pdfium.dll · onnxruntime.dll 1.29.0) · 리눅스(libpdfium.so · libonnxruntime.so 1.22.0) · JNA jar. 출처 · 라이선스는 third_party/README.md
```

## 빌드 (Windows)

### 1. 준비물

| 필요한 것 | 구하는 곳 |
|---|---|
| Rust stable + Visual Studio C++ 빌드 도구 | https://rustup.rs |
| `pdfium.dll` | **저장소에 들어 있다** — `third_party/pdfium/windows-x64/` |
| `onnxruntime.dll` · `onnxruntime_providers_shared.dll` | **저장소에 들어 있다** — `third_party/onnxruntime/windows-x64/`(1.29.0). 다른 판을 쓰려면 1.22 이상(ort 2.0.0-rc.10 은 1.22 미만만 거절) |
| OCR 모델 | 저장소 `models/ocr/` 에 들어 있다 |

그 밖에 Visual C++ 런타임(`vcruntime140.dll` 등)이 있어야 하는데 대부분의 PC 에 이미 있다. OCR 을 안 쓰면 onnxruntime 은 없어도 된다(OCR 이 저절로 꺼진다).

### 2. 빌드

```powershell
git clone https://github.com/kobongsoo/Struct-DocParse-OCR-rust.git
cd Struct-DocParse-OCR-rust
cargo build --release              # → target/release/struct_docparse.dll · struct_docparse.dll.lib · sdp.exe
cargo test --release -p sdp-core   # 단위 시험 53개
```

### 3. 런타임 · 모델을 옆에 두기

라이브러리는 **자기 옆 폴더**에서 런타임과 모델을 찾는다. 처음 한 번 `target/release/` 에 둔다.

```powershell
Copy-Item .\third_party\pdfium\windows-x64\pdfium.dll, .\third_party\onnxruntime\windows-x64\*.dll .\target\release\
New-Item -ItemType Directory -Force .\target\release\models\ocr | Out-Null
Copy-Item .\models\ocr\* .\target\release\models\ocr\
```

다른 곳에 두었다면 `sdp_open` 옵션(`runtime.pdfium` · `runtime.onnxruntime` · `ocr.model_dir`)으로 알려 준다.

### 4. 시험

```powershell
.\target\release\sdp.exe version
.\target\release\sdp.exe parse .\tests\samples\보고서_예시.docx
.\target\release\sdp.exe parse .\tests\samples\스캔_예시.jpg        # OCR
.\target\release\sdp.exe dump .\tests\samples.txt .\work\out          # 시험 문서 10건 한꺼번에
```

### 5. 배포 묶음

```powershell
python scripts\package.py windows-x64 target\release\struct_docparse.dll 0.5.0 target\release\sdp.exe
# → dist\struct_docparse-0.5.0-windows-x64.zip (lib\ 에 DLL · sdp · 런타임 · 모델, include · bindings · examples · doc)
```

`package.py` 는 런타임을 `third_party/`, 모델을 `models/ocr/` 에서 가져가고 라이선스 문서를 묶음의 `licenses/` 에 넣는다.

### 6. 릴리스 한 번에 (0.5.0~)

단위 시험 → 빌드 → 런타임 · 모델 두기 → 확인(version · docx · 그림 OCR · MD ↔ text 비교) → 묶기를 한 번에 한다.
판 이름은 `Cargo.toml` 버전 + git 해시(커밋 안 한 변경이 있으면 `-dirty`).

```powershell
scripts\release.bat                 # → dist\struct_docparse-<버전>-<해시>-windows-x64.zip
bash scripts/release.sh             # Git Bash 면 빌드서버로(linux-build.sh), 리눅스면 그 자리에서 → ...-linux-x64.tgz
```

`--skip-test` · `--skip-compare` 로 단계를 건너뛸 수 있다.

## 빌드 (리눅스)

리눅스 런타임(`third_party/`)과 모델(`models/ocr/`)이 저장소에 들어 있어 따로 받을 것이 없다.

**리눅스에서 직접** (Rust stable 필요):

```bash
cargo build --release -p sdp-ffi -p sdp-cli      # → target/release/libstruct_docparse.so · sdp
cp third_party/pdfium/linux-x64/libpdfium.so third_party/onnxruntime/linux-x64/*.so target/release/
mkdir -p target/release/models/ocr && cp models/ocr/* target/release/models/ocr/
target/release/sdp parse tests/samples/보고서_예시.docx
```

## 빌드 (macOS Apple Silicon) — [bong][2026-11-30] 추가

macOS 런타임(`third_party/pdfium/macos-arm64/libpdfium.dylib` · `third_party/onnxruntime/macos-arm64/libonnxruntime.dylib`)도 저장소에 들어 있다. 출처 · 해시는 `third_party/README.md`.

```bash
cargo build --release -p sdp-ffi -p sdp-cli      # → target/release/libstruct_docparse.dylib · sdp
cp third_party/pdfium/macos-arm64/libpdfium.dylib third_party/onnxruntime/macos-arm64/libonnxruntime.dylib target/release/
mkdir -p target/release/models/ocr && cp models/ocr/* target/release/models/ocr/
target/release/sdp parse tests/samples/보고서_예시.docx
# 묶음(macOS 에서만 — 설치 이름을 @rpath 로 바꾸고 ad-hoc 서명을 다시 붙인다)
python3 scripts/package.py macos-arm64 target/release/libstruct_docparse.dylib <버전>+<커밋> target/release/sdp
```

- 묶음 안 `libstruct_docparse.dylib` 의 설치 이름은 `@rpath/libstruct_docparse.dylib` 다. C/C++ 에서 링크할 때 `-L<lib> -lstruct_docparse -Wl,-rpath,<lib>` 를 준다. Python(ctypes) · Java(JNA) · Rust(libloading) 처럼 경로로 여는 쪽은 그대로 쓴다.
- 브라우저로 받은 tgz 는 macOS 격리 표시가 붙어 적재가 막힐 수 있다. 그때는 `xattr -dr com.apple.quarantine <푼 폴더>` 를 한 번 실행한다.
- 서명은 ad-hoc 이다(인증서 서명 · 공증 아님). 회사 배포에서 Gatekeeper 정책이 엄하면 Developer ID 서명이 따로 필요하다.

**Windows 에서 빌드서버로** (Git Bash · PuTTY plink/pscp):

- `bash scripts/linux-build.sh` — 빌드서버(CentOS 7)에 올려 빌드 · 단위 시험 · 시험 문서 비교(Windows 결과와 같아야 함) 후 `dist/…-linux-x64.tgz` 로 묶는다. 접속 정보는 `scripts/server.env`(견본 `server.env.sample`, git 에 안 올라감).
- `bash scripts/linux-examples.sh` — C · Python · Rust · Java 예제를 리눅스에서 실행

라이브러리는 glibc 2.17 이상이면 돈다(0.2.x 는 2.15 — 0.3.0 에서 청킹용 토크나이저가 들어가며 올랐다). OCR(onnxruntime 1.22)은 glibc 2.27 이상 — CentOS 7 에서는 OCR 만 안 된다(빌드서버에서는 컨테이너 rockylinux:8 로 시험).

## 설명서

- `doc/빌드_CLI시험_설명서.html` — 빌드하고 `sdp.exe` 로 시험하기
- `doc/struct_docparse-라이브러리-연동설명서.html` — Python · Rust · C/C++ · Java · PHP 등에서 붙이기, 리눅스, 함수 목록

## OCR 켜기·끄기

- 열 때: `{"ocr": {"enabled": false}}`
- 실행 중: `sdp_set_option(h, "ocr.enabled", "false")` — 끄면 엔진도 내린다
- 호출마다: `sdp_parse(h, path, "{\"ocr\":{\"enabled\":false}}", &out)`
- 모델 파일이 없으면 켜져 있어도 꺼진 것처럼 동작하고 `sdp_get_status` 의 `ocr.reason` 이 `"models_missing"`.
- `mode`: `inline`(기본 — 파싱 안에서 바로 OCR) / `deferred`(캐시만 보고 남은 쪽을 `ocr.pending` 으로 알려 줌 → `sdp_ocr_pages` 로 처리. SimpleRAG 가 쓰는 방식)
- `layout`: OCR 줄 구조 분석(기본 `true`, 블록 버전 6부터). 켜면 OCR 상자 좌표로 다단 순서 · 여러 줄 문단 · 제목 · 목록 · 목차 · 그림/표 설명 · 머리말/꼬리말/쪽번호를 가린다. 끄면 이전처럼 화면 한 줄이 `paragraph` 하나. 끄기: 열 때 `{"ocr":{"layout":false}}` · 실행 중 `sdp_set_option(h, "ocr.layout", "false")` · `sdp.exe … --no-layout`(끄면 블록 버전 5 출력과 같다). 설계 · 측정은 `plan/OCR구조분석_1단계_설계서_20261116.html`

## 본문 밖 글 읽기 (0.2.0, 기본 켬)

사이냅(snf)이 읽는 본문 밖 글을 같이 읽어 두 엔진의 본문을 맞춘다. 블록의 `source` 가 `"extra"` 다.

| 형식 | 읽는 것 | 자리 |
|---|---|---|
| PDF | 글상자(FreeText) 주석 `/Contents` — 숨긴 것도 · 서식 칸(글 칸 · 콤보 · 목록) 값 | 그 쪽의 글자층 줄 뒤, OCR 줄 앞 |
| docx | 메모(comment) | 문서 끝 합성 제목 "메모" 아래 `note` |
| pptx · docx | SmartArt 글(`*/diagrams/dataN.xml`) | 그 그림이 나온 자리 |

- OCR 하는 스캔 쪽은 보이는 주석이 그림에 그려져 OCR 이 읽으므로 숨긴 주석만 글로 붙인다(같은 글이 두 번 들어가지 않게).
- 쪽지(Text) 주석 · 도장 · 체크 상자 값은 읽지 않는다. 스캔 쪽 판정(OCR 할 쪽)은 옵션과 상관없이 같다.
- 끄기: 열 때 `{"extra_text": false}` · 실행 중 `sdp_set_option(h, "extra_text", "false")` · `sdp.exe … --no-extra-text`(끄면 0.1.x 본문과 같다).
- 옵션과 상관없이 고친 것: xlsx 셀 메모를 시트 관계로도 찾는다(openpyxl 이 저장한 `xl/comments/comment1.xml` 꼴).
- 설계 · 사이냅 비교: `plan/본문밖글읽기_설계서_20261118.html`

## HWP 구조 · 조문 제목 · 개인정보 가리기 (0.8.0, 블록 버전 12)

[bong][2026-12-31] 0.7.0 에서 올리면 HWP · HWPX · DOC · DOCX · PDF 를 다시 색인한다(`blocks_version` 11 → 12). HWP 의 `format` 이 `legacy` 에서 `hwp` 로 바뀐다.

| 기능 | 기본 | 켜고 끄기 | 설명서 |
|---|---|---|---|
| HWP 의 표 · 머리말 · 각주 · 개요를 블록으로 | 켬 | `{"hwp":{"structure":false}}` · `--no-hwp-structure` | [SDP-001](specs/SDP-001-hwp-structure/HWP구조읽기_사용설명서_20261231.md) |
| HWP · HWPX · DOC · DOCX 의 `제N조(제목)` 을 제목으로 | 켬 | `{"article_headings":false}` · `--no-article-headings` | [SDP-002](specs/SDP-002-article-headings/조문인식_사용설명서_20261231.md) |
| 전화 · 주민등록번호 등과 담당자 실명 가리기 | **끔** | 호출마다 `{"privacy":true}` · `--privacy` | [SDP-003](specs/SDP-003-privacy-mask/개인정보가리기_사용설명서_20261231.md) |

- 앞의 두 가지를 끄면 0.7.0 과 같은 결과가 나온다. PDF 에 남던 쪽 번호를 `page_number` 로 돌린 것은 끄는 옵션이 없다.
- 가리기는 모든 개인정보를 찾는다고 보장하지 않는다. `sdp_extract_text` · `sdp_ocr_file` · OCR 캐시에는 닿지 않는다.
- 스펙과 측정 결과는 [specs/index.md](specs/index.md) 에서 찾는다.

## 블록 단위 청킹 (0.3.0)

블록을 검색(RAG)용 청크로 잘라 준다. SimpleRAG(Rust 판) `chunk.rs` 의 규칙을 그대로 옮겼다 — 같은 문서 · 같은 설정이면 SimpleRAG 와 글자 하나까지 같은 청크가 나온다.

- 제목 수준으로 절을 나누고(머리글 · 바닥글 · 쪽 번호 · 목차는 뺌), 작은 절은 크기 안에서 이어 묶고, 큰 절은 제목 · 블록 · 표 행 단위로 자른다
- 표는 행 경계에서 자르고 조각마다 머리글 행을 다시 붙인다. 작은 표(`table_whole` 이하)는 통째로
- 청크 앞에 `[문서 제목 > 절]` 접두, 청크가 시작하는 쪽 · 걸친 쪽 범위
- 510 토큰(`hard_max`)을 넘는 청크는 다시 자르고, `min_tokens` 미만은 버린다
- 평문(legacy) 형식도 조문 · 번호 절을 찾아 자른다

길이는 **e5 토크나이저 토큰 수**로 잰다 — `tokenizer.json` 경로를 옵션으로 준다(묶음에는 들어 있지 않다. SimpleRAG 의 `models/e5-small-ko/tokenizer.json`). 토크나이저가 없으면 `"unit": "chars"` 로 글자 수로 잰다.

```c
sdp_open("{\"chunk\":{\"tokenizer\":\"models/e5-small-ko/tokenizer.json\"}}", NULL, NULL, &h);  // 기본값(켜지지는 않음)
sdp_parse(h, path, "{\"chunk\":true}", &out);                    // 이 호출에서 켜기 → 결과에 chunks
sdp_parse(h, path, "{\"chunk\":{\"tokens\":256}}", &out);         // 이 호출만 크기 256
sdp_chunk(h, saved_parse_json, "{\"tokens\":64}", &out);          // 저장한 파싱 결과를 다시 자르기(파싱 · OCR 없이)
```

- 결과: 청킹을 켠 호출에만 `chunk_version` · `chunking`(실제 쓴 설정) · `chunks`(`no` · `tokens` · `section_id` · `path` · `source` · `page` · `page_from` · `page_to` · `hash` · `body_hash` · `text`)가 붙는다. 끈 호출은 0.2.0 과 같다
- 중복 지문(0.3.1~): `hash` = `text` 그대로의 SHA-256 앞 16자리(임베딩 재사용 · 같은 사본), `body_hash` = 접두 줄을 떼고 공백을 정리한 본문의 지문(다른 문서에 든 같은 본문). 자세한 규칙은 연동설명서 3-11
- 옵션(`chunk.*`): `tokenizer` · `unit`(tokens | chars) · `mode`(structured | fixed) · `tokens`(128) · `overlap`(주지 않으면 max(8, tokens/8)) · `min_tokens`(16) · `table_header_max_tokens`(64) · `table_whole`(384) · `overflow_ratio`(1.0) · `sentence_split`(false) · `hard_max`(510) · `prefix`(true) · `prefix_max_chars`(80). 실행 중 `sdp_set_option(h, "chunk.tokens", "256")`
- 바인딩: Python `parse(path, chunk=True)` · `chunk(doc, opts)`, Rust `parse(path, Some(r#"{"chunk":true}"#))` · `chunk(json, opts)`, Java `parse(path, "{\"chunk\":true}")` · `chunk(json, opts)`, PHP `parse($path, ['chunk' => true])` · `chunk($doc, $opts)`
- CLI: `sdp parse 문서.docx --chunk --tokenizer <tokenizer.json>` · `sdp chunk <목록.txt> <폴더> --tokenizer <…> [--chunk-tokens N] [--chars]` → `<이름>.chunks.json`
- 지원 확인: `sdp_version()` 에 `chunk=` 가 있으면 된다. ABI 는 1 그대로
- 설계 · 시험: `plan/블록청킹_DLL옵션_설계서_20261127.md`

### 청킹 다듬기 · 글자층 고치기 (0.4.0)

DecideRAG 에 붙여 보며 찾은 기법을 옵션으로 더했다. **모두 기본 꺼짐**이라 켜지 않으면 0.3.x 와 글자 하나까지 같은 청크가 나온다(시험 문서 59건 × 설정 4가지 확인).

| 옵션 | 하는 일 |
|---|---|
| `chunk.heading_patterns` · `heading_max_chars`(60) · `heading_level`("child") | 이 정규식으로 시작하는 짧은 문단을 제목으로 — 사례집의 "사례 15 …" 마다 절이 생긴다 |
| `chunk.demote_sentence_headings` | 길거나 "다." "함." 으로 끝나는 제목을 본문으로 |
| `chunk.heading_level_by_number` | 제목 앞 번호(`1.` · `1.2` · `가.` · `1)` …)로 수준을 다시 매긴다 |
| `chunk.short`: `"merge"` | `min_tokens` 미만 청크를 버리지 않고 앞 · 뒤 청크와 합친다 |
| `chunk.carry_short_line_chars` | 크기 때문에 끊을 때 직전 짧은 줄("(단위 : 원)")을 다음 청크 앞에도 |
| `chunk.sentence_endings`: `"ko"` | `sentence_split` 의 문장 끝에 마침표 없는 "~다 · ~요 · ~음 · ~함" 을 더한다 |
| `chunk.title_clean` | 접두의 문서 제목에서 앞 번호 · 끝 날짜 · `[1]` 을 뗀다("25.출장여비규정_16.04.01" → "출장여비규정") |
| 호출 옵션 `ocr.force_pages` · `ocr.force_when`("missing_digits") · `ocr.force_mode`("fill" · "replace") | 글자층이 있어도 그 쪽을 OCR 해, 글자층에서 빠진 숫자를 채운다("제 조제 항" → "제8조제1항"). 고친 블록은 `source: "ocr_fix"` |

- `chunk_version` 은 1 그대로다 — 기본 설정의 청크가 바뀌지 않았다. 켠 옵션은 결과 `chunking` 에 적힌다(기본값인 옵션은 적지 않아 0.3.x 와 같은 모양)
- Python 바인딩 `parse(path, ocr={"force_when": "missing_digits"})` — `ocr` 에 사전을 주면 호출 옵션 그대로
- 자세한 규칙 · 측정: 연동설명서 3-12 · 3-13, 검토서 `plan/청킹기법_추가검토_DecideRAG_20261127.md`

### 마크다운(MD) 출력 (0.5.0)

블록(제목 · 목록 · 표 · 노트 · 코드)을 MD 글로 쓰는 렌더러 하나를 추출과 청킹이 함께 쓴다. **둘 다 기본 꺼짐**이다.

| | 켜는 법 | 결과 |
|---|---|---|
| 문서 MD | 호출 옵션 `"markdown": true` · CLI `sdp md <파일>` · `sdp parse <파일> --md` | 결과에 `"markdown"` (문서 전체 MD) |
| MD 청크 | 청킹 옵션 `chunk.format = "md"` · CLI `--chunk-format md` | 청크 `text` 가 MD — 자르는 기준은 블록 그대로, 표를 쪼개도 조각마다 MD 머리글 |

- 청크 크기는 MD 글(`#` · `- ` · `|---|` 포함)로 잰다 — 같은 크기면 md 가 조금 더 잘게 나뉠 수 있다
- 함께 바뀐 것: `blocks_version` 7 → 8 (docx 목록 스타일만 쓴 문단 → `list_item`), `chunk_version` 1 → 2 (머리글만 든 청크 없앰) — 저장한 결과 · 색인은 다시 만든다
- 비교 시험: `scripts\compare_md_text.bat` · `bash scripts/compare_md_text.sh` → `work/md_vs_text/report.md` (같은 parse 결과로 text ↔ md 추출 · 청크를 나란히, 옵션을 안 주면 0.4.0 과 같은지도 확인)
- 자세한 규칙: 연동설명서 요약 "마크다운(MD)으로 받기", 설계서 `plan/MD출력_설계서_20261129.md`

### PDF 구조 개선 — 제목 · 캡션 · 상자 · 점선 표 · 읽기 순서 · 공백 (0.6.0) — [bong][2026-12-02]

PDF 글자층 블록의 구조를 바로잡는다. 설계서 `plan/PDF구조개선_제목·상자·공백_설계서_20261202.md`. PDF 만 바뀌고 다른 형식은 그대로다.

| | 내용 | 끄는 법 |
|---|---|---|
| 제목 판정 v2 | 글자 모양(높이 · 굵기 · 글꼴) + 번호 사다리(`Ⅰ.` › `1.` › `1.1` › `1.1.1` › `가.` › `1)` › `(1)` › `①` › `◎`) + 단독 줄을 함께 보는 점수제. 문서마다 제목 스타일을 배우고, 같은 번호 꼴은 문서 안에서 늘 같은 수준. 책갈피가 있으면 책갈피 제목이 먼저(번호가 그림이라 글자층에 없는 제목도 번호를 떼고 맞춤), 표지 제목은 맨 위 단. 책갈피가 없으면 태그 PDF 의 `/H1`~`/H6` 표시로 단을 나눔. 글머리 항목 · 서술 문장(`…합니다.`) · 꺾인 문단 줄 · 표 행 · 굵은 라벨 뒤 본문이 이어지는 줄 · 여백의 세로 글(arXiv 도장) · 저자 · 소속 줄(아래 이메일과 맞음) · 저자 명단은 제목이 아니다 | `pdf.infer_headings`: `"style"`(기본) · `"size"`(= `true`, 0.5.1 까지의 글자 크기 규칙) · `false` |
| 캡션 | `[ … ]` · `표 1-2-1` · `그림 3` · `(단위 : …)` · `(Base : …)` · `* 출처:` 와 차트 위 제목 줄 · 제목 띠 → `caption` 블록 | 제목 판정과 함께 |
| 상자 묶기 | 표가 아닌 닫힌 테두리(단계 상자 · 글 상자) 안 글을 문단 블록 하나로(줄 사이 `\n`, 꺾인 글머리 잇기). 나란한 상자는 왼쪽 → 오른쪽. 상자 본문보다 확실히 큰(1.3배↑) 맨 앞 줄은 상자 제목으로 떼어 제목 판정에 맡긴다 | `pdf.boxes`: `false` |
| 점선 · 가로선 표 | 0.5pt 점 수천 개로 그린 점선을 선으로 이어 통계표를 찾고, 바깥 세로선 없는 가로선 표도 찾는다 | `pdf.tables`: `false`(표 전체) |
| 쪽 안 읽기 순서 | 줄을 배치(재귀 XY 자르기)로 다시 놓는다 — 2단은 왼쪽 단 먼저, 쪽 맨 위 캡션 · 맨 아래 각주는 제자리. pdfium 이 두 단 첫 줄을 한 줄로 붙여도 단을 나눈다 | `pdf.reading_order`: `false` |
| 선 없는 표 | 선을 긋지 않은 표를 글 배치(줄마다 낱말 덩어리 · 세로 빈 띠)로 찾는다. 줄글 · 점선 없는 목차 · 번호 목록 · 차트 글 · 여러 단 줄글은 거른다 | `pdf.borderless_tables`: `false` |
| 공백 접기 | 글 블록 줄 앞뒤 공백 · 2칸↑ 공백을 1칸으로(목차 꼴 줄 · 표 · 코드는 그대로) | — |

- 정답지 43쪽(`pdf-bench/gold`, OCR 끔): 제목 정밀도 · 재현율 75.0% · 4.2% → 100% · 100%, 수준 일치 100%, 캡션 재현율 0% → 94.7%, 상자 묶음 0% → 100%, 블록 보존율 94.5% → 100%, 점선 통계표 칸 0% → 99.4%(선 그린 표 99.6% 그대로)
- 정부 보고서 PDF 24개(1,963쪽): 줄보존율 0.9603 → 0.9610, 쪽당 시간 0.5.1 대비 +13% (1.28 → 1.44ms)
- 영문 제목 정답지 36쪽(`pdf-bench/en_gold`, 논문 · NIST · 연준 보고서 6개, OCR 끔): 제목 F1 0.994 · 수준 일치 1.000 (opendataloader-pdf local 0.865 · 0.735)
- opendataloader-bench 200문서(OCR 끔, dev / holdout): overall 0.866 / 0.828, 제목(MHS) 0.801 / 0.709, 표(TEDS) 0.621 / 0.507
- `blocks_version` 9 → 10 — PDF 결과를 저장한 호스트는 다시 만든다. `chunk_version` 2 · ABI 1 그대로
- 디버그: 환경변수 `SDP_DEBUG_HEADING=1`(덩어리 점수 · 뺀 저자 줄 `AUTHOR` · 이름 목록 `NAMES`) · `=all`(모든 줄 모양) · `SDP_DEBUG_BOXES=1`(상자 · 뗀 상자 제목 `BOX_TITLE`) · `SDP_DEBUG_TABLES=1`(표) 이 표준 오류에 찍힌다

### PDF 조문 문서(규정 · 지침 · 학칙) 제목 (0.7.0) — [bong][2026-12-05]

규정 · 지침 · 시행세칙 · 학칙 같은 **조문 문서**는 정부 보고서와 번호 체계가 반대다. 보고서는 `1.` 이 절 제목이지만 규정은 `제N장` › `제N절` › `제N조(제목) 본문…` › `①` 항 › `1.` 호 › `가.` 목이라 `1.` `가.` `①` 이 목록 항목이다. 그리고 조문은 제목과 본문이 한 줄(`제3조(감사의 종류) ① 감사는 …`)이라 글자 모양으로는 제목으로 보이지 않는다. 0.6.0 은 LH 규정 120개(2,459쪽)에서 호 · 목 · 항 3,585개를 제목으로 잘못 올리고 조문 3,426개 중 5개만 제목으로 잡았다. 0.7.0 은 문서가 조문 문서인지 먼저 보고, 맞으면 그 문법으로 제목을 정한다. PDF 만 바뀌고 다른 형식 · 조문 문서가 아닌 PDF 는 그대로다.

| | 내용 | 끄는 법 |
|---|---|---|
| 조문 문서 판정 | 줄 머리 `제N조(제목)` · `제N조의M(제목)` 의 조 번호가 차례로(제1조 → 제2조, 제3조 → 제3조의2) **4걸음 이상** 이어지면 조문 문서. 보고서가 법 조문을 띄엄띄엄 옮겨 적은 정도는 걸리지 않는다. 괄호 뒤에 조사가 붙은 인용(`제5조(정의)에 따른 …`)은 조문 머리로 보지 않는다 | `pdf.article_headings`: `false` |
| 조문 제목 떼기 | 줄 머리 `제N조(제목)` 을 `heading` 블록으로 떼어 내고 같은 줄 나머지(`① 감사는 …`)는 바로 뒤 `paragraph` 로. 조 제목이 줄 끝에서 꺾여 다음 줄 앞에서 괄호가 닫히면 두 줄을 이어 제목으로 | 위와 같음 |
| 구조 단위 | `제N편/장/절/관 …` 짧은 단독 줄 · `부칙` · `[별표 N]` · `[별지 제N호 서식]` 표지 줄은 글자 모양과 상관없이 제목. 표지 바로 아래 가운데 놓인 짧은 줄은 그 표 · 서식의 제목. 별표 · 별지 영역의 번호 없는 큰 줄은 가운데 놓였을 때만 제목(서식 안 큰 글 문장 제외) | 위와 같음 |
| 호 · 목 · 항 내림 | `1.` `가.` `①` `1)` … 로 시작하는 줄은 **조문 줄과 다른 눈에 띄는 모양(더 크거나 굵음)일 때만** 제목. 책갈피에 들어 있어도 같은 규칙 | 위와 같음 |
| 수준 | 글자 모양 대신 구조로: 문서 제목 1 › 편 › 장 › 절 › 관 › 조 (문서에 나온 단위만 차례로 — 장만 쓰면 장 2 · 조 3, 장도 없으면 조 2). 부칙 · 별표 · 별지 표지는 장과 같은 단, 그 아래 서식 · 표 제목은 한 단 아래 | 위와 같음 |
| 흰 채움 사각형 | 테두리 없이 흰색(또는 투명)으로 채우기만 한 경로는 흰 쪽 위에서 보이지 않는다 — **상자 판정**에서 뺀다. 본문 줄마다 흰 사각형을 깐 PDF 에서 줄 하나하나가 "제목 띠(caption)"로 빠지고 본문이 사라지던 것. 표 판정은 0.6.0 그대로(색 칸 사이 흰 띠를 칸 구분선으로 쓰는 표가 있다) | `pdf.boxes`: `false`(상자 전체) |

잰 결과 (`pdf-bench`, OCR 끔). 규칙은 dev 쪽만 보며 정했고 holdout 은 마지막에 한 번 쟀다.

| 정답지 | sdp 0.6.0 | **sdp 0.7.0** | opendataloader-pdf local |
|---|---:|---:|---:|
| LH 규정 dev 15쪽 (`lh_gold`, 규정 묶음 단위로 나눔) — 제목 F1 | 0.148 | **0.986** | 0.115 (조문 첫 문단 통째 제목 인정 시 0.462) |
| LH 규정 holdout 15쪽 — 제목 F1 | 0.242 | **0.938** | 0.197 (0.328) |
| LH 밖 규정 26쪽 (`lh_gold2`, 서울시설공단 · 한국철도공사 · 한국교육개발원 · 중앙대 · 우송대 학칙, 두 번째 holdout) — 제목 F1 | 0.135 | **0.752** (정밀도 0.917 · 재현율 0.638) | 0.187 |
| 맞힌 제목의 수준 정확도 (세 정답지 모두) | 0.30 ~ 0.39 | **1.000** | 0.30 ~ 0.50 |

- LH 규정 120개 전체(2,459쪽) 제목 종류: 조 5 → 3,238 (기준 줄 3,426), 장 502 → 515 (571), 호 `1.` 3,019 → 4, 항 `①` 243 → 20, 목 `가.` 323 → 0
- 회귀 없음: 한국어 정답지 43쪽 전 항목 같음(제목 100% · 캡션 94.7% · 상자 100% · 표 칸 99.5%), 영문 제목 정답지 F1 0.994 같음, opendataloader-bench dev / holdout overall 0.867 / 0.828 · 표(TEDS) 0.621 / 0.507 같음, 정부 보고서 24개 줄보존율 0.961 같음, 속도 0.6.0 대비 ×1.003
- 남은 한계: LH 밖 규정은 재현율이 0.64 — 기관마다 조 제목 · 부칙 · 별표 표기 꼴이 달라 놓치는 것이 있다(원인은 holdout 이라 아직 보지 않음). 조문이 4개 이하인 짧은 규정은 조문 문서로 판정되지 않는다(0.6.0 규칙 그대로). 한 별표 쪽의 둘째 표 제목, 서식 칸 이름(`① 담당 업무`)은 아직 틀린다
- `blocks_version` 10 → 11 — 규정류 PDF 결과를 저장한 호스트는 다시 만든다. `chunk_version` 2 · ABI 1 그대로
- 디버그: `SDP_DEBUG_HEADING=1` 이면 문서마다 `ARTICLE heads=<조문 줄 수> steps=<차례 걸음 수> parts=[Jang, …]` 줄이 표준 오류에 찍힌다(4걸음 이상이면 조문 문서)

## 같음 검증 (분리 전 SimpleRAG 와 글자 하나까지 같은지)

분리 전 SimpleRAG 는 OCR 구조 분석 · 본문 밖 글이 없으므로 `--no-layout --no-extra-text` 로 비교한다(블록 버전 5 출력).

```bash
python tools/baseline.py <분리 전 simplerag-rs.exe> <문서 목록.txt> work/base <SIMPLERAG_HOME>
target/release/sdp.exe dump <문서 목록.txt> work/new --mode deferred --no-layout --no-extra-text [--cache <HOME>/ocr_cache]
target/release/sdp.exe compare work/base work/new
```

문서 목록은 한 줄에 경로 하나(UTF-8). 공개 저장소에는 `tests/samples.txt`(합성 10건)만 있고, 실제 문서 목록은 `tests/private/` 에 둔다.

2026-11-16 결과: 실제 문서 84건(공개 저장소에는 없음) — 캐시 없음 84/84 · 캐시 있음 84/84 · inline 84/84 같음, OCR 줄(스캔 PDF 5쪽 193줄 · 그림 10줄) 같음.

## SimpleRAG 연결

SimpleRAG `rust/simplerag/src/docparse.rs` 가 exe 옆 `struct_docparse.dll`(또는 `SIMPLERAG_DOCPARSE`)을 적재한다.
`rust/build_dist.ps1` 이 이 저장소의 `target/release/struct_docparse.dll` 을 배포 폴더로 복사한다(`SDP_ROOT` 로 위치 변경).
그래서 SimpleRAG 를 빌드하기 전에 이 저장소에서 `cargo build --release -p sdp-ffi` 를 먼저 한다. 두 저장소를 같은 상위 폴더에 두면 따로 설정할 것이 없다.

## 버전

- DLL: `Cargo.toml` 의 workspace 버전 (0.7.0)
  - Windows: `struct_docparse.dll` · `sdp.exe` 파일 속성 '자세히' 탭에 파일 버전 · 제품 이름 · 저작권 · 언어(빌드 때 `crates/winres.rs` 가 VERSIONINFO 를 넣는다 — Windows SDK 의 `rc.exe` 필요, 없으면 경고만)
  - 리눅스: `readelf -n libstruct_docparse.so` 의 `struct_docparse` 노트, 또는 `strings libstruct_docparse.so | grep struct_docparse`
- ABI: `sdp_abi_version()` = 1 — 함수를 빼거나 인자를 바꿀 때만 올린다
- 추출 결과: `blocks_version` = 11 — 블록 결과가 바뀌는 변경마다 올린다(SimpleRAG 가 재인덱싱 판정에 쓴다). 7 = 본문 밖 글(0.2.0), 8 = docx 목록 스타일(0.5.0), 9 = PDF 줄 안 읽기 순서 · 겹친 공백 정리(0.5.1), 10 = PDF 구조 개선 — 제목 · 캡션 · 상자 · 점선 · 선 없는 표 · 읽기 순서 · 공백(0.6.0), 11 = PDF 조문 문서(규정 · 지침 · 학칙) 제목 · 흰 채움 사각형 상자 제외(0.7.0)
- 청크 결과: `chunk_version` = 2 — 청크 결과가 바뀌는 변경마다 올린다(0.3.0~). 청크를 저장하는 쪽은 `blocks_version` 과 함께 본다. 2 = 머리글만 든 청크 없앰(0.5.0)
- OCR 엔진: `ppocrv6-tiny-det+ko-ppocrv5-mobile-rec/1` — 바뀌면 옛 OCR 캐시를 버린다

## 라이선스

이 저장소의 코드(라이브러리 · CLI · 바인딩 · 예제 · 스크립트 · 설명서)는 [MIT 라이선스](LICENSE)를 따른다.

함께 든 바깥 파일은 각자의 라이선스를 따른다 — 자세한 것은 `third_party/README.md` · `models/ocr/README.md`.

| 파일 | 라이선스 |
|---|---|
| `third_party/pdfium/` | BSD-3-Clause · Apache-2.0 |
| `third_party/onnxruntime/` | MIT (Microsoft) |
| `third_party/java/jna-5.14.0.jar` | Apache-2.0 / LGPL-2.1 |
| `models/ocr/` (PaddlePaddle PP-OCR) | Apache-2.0 |
