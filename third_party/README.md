# third_party — 실행에 필요한 바깥 라이브러리

저장소만 받아도 빌드 · 시험 · 묶기가 되도록, 라이브러리가 실행 중에 여는 바깥 라이브러리를 여기에 둔다.
**받은 그대로**이며 고치지 않았다. 묶음을 만들 때(`scripts/package.py`) 플랫폼에 맞는 것이 `lib/` 로 들어간다.

| 파일 | 하는 일 | 판 · 출처 | 라이선스 |
|---|---|---|---|
| `pdfium/windows-x64/pdfium.dll` | PDF 읽기 · 쪽 그리기 | pdfium-binaries chromium/7999 — Python `pypdfium2` 5.13.0 휠에 든 것(SimpleRAG 배포본과 같은 파일) | BSD-3-Clause · Apache-2.0 (`pdfium/LICENSES/`) |
| `pdfium/linux-x64/libpdfium.so` | 〃 (리눅스) | pdfium-binaries 리눅스 빌드 — DocParse-rust 저장소의 `third_party/pdfium` 과 같은 파일 | 〃 |
| `pdfium/macos-arm64/libpdfium.dylib` | 〃 (macOS Apple Silicon) — [bong][2026-11-30] 추가 | pdfium-binaries chromium/7999 (Windows 와 같은 빌드) — PyPI `pypdfium2-5.13.0-py3-none-macosx_13_0_arm64.whl` (휠 SHA-256 `da5c7b74eebf40b5c1fbe1de01aa1edc8827a79fb1efd999616bc20dcaf77ba4` 대조)의 `pypdfium2_raw/libpdfium.dylib` | 〃 |
| `onnxruntime/windows-x64/onnxruntime.dll` · `onnxruntime_providers_shared.dll` | OCR 모델 계산 | ONNX Runtime **1.29.0** — Python `onnxruntime` 1.29.0 휠에 든 것(SimpleRAG 배포본과 같은 파일) | MIT (`onnxruntime/windows-x64/LICENSE` · `ThirdPartyNotices.txt`) |
| `onnxruntime/linux-x64/libonnxruntime.so` · `libonnxruntime_providers_shared.so` | 〃 (리눅스) | ONNX Runtime **1.22.0** — [공식 릴리스](https://github.com/microsoft/onnxruntime/releases/tag/v1.22.0) `onnxruntime-linux-x64-1.22.0.tgz` 의 `lib/libonnxruntime.so.1.22.0` 을 이 이름으로 | MIT (`onnxruntime/linux-x64/LICENSE` · `ThirdPartyNotices.txt`) |
| `onnxruntime/macos-arm64/libonnxruntime.dylib` | 〃 (macOS Apple Silicon) — [bong][2026-11-30] 추가 | ONNX Runtime **1.29.0** (Windows 와 같은 판) — PyPI `onnxruntime-1.29.0-cp312-cp312-macosx_14_0_arm64.whl` (휠 SHA-256 `3a3814c041251d6a77fdf513fb282056538ee826d2f1178a0df3c549d3fff6ba` 대조)의 `onnxruntime/capi/libonnxruntime.1.29.0.dylib` 를 이 이름으로. macOS 14 이상, 시스템 프레임워크 말고 의존 없음 | MIT (`onnxruntime/macos-arm64/LICENSE` · `ThirdPartyNotices.txt`) |
| `java/jna-5.14.0.jar` | 자바 예제 · 바인딩(JNA) | Maven Central `net.java.dev.jna:jna:5.14.0` (SHA-1 `67bf3eaea4f0718cb376a181a629e5f88fa1c9dd` 대조) | Apache-2.0 / LGPL-2.1 |
| (소스 의존성) `moaipii` | 개인정보 번호 찾기 — [bong][2026-12-31] SDP-003. 파일을 여기에 두지 않고 Cargo 가 받아 라이브러리 안에 넣는다 | [kobongsoo/MoAI-pii](https://github.com/kobongsoo/MoAI-pii) 커밋 `4a7e9f87d011a709b1e35f288569414cd79a3f16` (0.1.0) | **라이선스 파일 없음 — 배포 전에 정해야 함** |

- onnxruntime 은 **1.22 이상**이면 된다(ort 2.0.0-rc.10 은 1.22 미만만 거절하고 더 새것은 경고만 낸다).
  리눅스 1.22.0 은 glibc 2.27 이상이 필요하다 — CentOS 7 에서는 OCR 이 안 된다.
- Windows 에서는 Visual C++ 런타임(`vcruntime140.dll` 등)이 있어야 한다 — 대부분의 PC 에 이미 있고, 없으면
  [Microsoft Visual C++ 재배포 패키지](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist) 를 설치한다.

SHA-256

```
fb898a1f5ace57805834f390407500bdb6ef93eff326a252ad334a8aae809d8e  pdfium/windows-x64/pdfium.dll
687dce861f959c7097d47c5864509d51a926a71b38322596a8ee3e7a99c6b96e  pdfium/linux-x64/libpdfium.so
33c98063af28c0b7cbf8227f4422bf5c15942df2455cf7f0a5dce3dc601d52b0  pdfium/macos-arm64/libpdfium.dylib
f9013e824c1dbc5b1874ffdabeedfd1cad4e2dabd9d93528f6ec6d21c2980d00  onnxruntime/windows-x64/onnxruntime.dll
e1d2b0678ad4eafedf6472b544d7d632c365ca48673269a174c817597a0e04a4  onnxruntime/windows-x64/onnxruntime_providers_shared.dll
3da6146e14e7b8aaec625dde11d6114c7457c87a5f93d744897da8781e35c673  onnxruntime/linux-x64/libonnxruntime.so
e4706ea02be3999167f000bb1ff7391c86e95d2d96f78eb33225c14b172a8451  onnxruntime/linux-x64/libonnxruntime_providers_shared.so
8ab8982e8fc0a3d5121bf95404dba7a15d70b7df49a8bab1ba481ff961d93dc8  onnxruntime/macos-arm64/libonnxruntime.dylib
```
