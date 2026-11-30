#!/usr/bin/env bash
#------------------------------------------------------------------
# 릴리스 (Linux) — 시험 · 빌드 · 확인 · 배포 묶음(dist/...-linux-x64.tgz)
#=> 어디서 돌리느냐에 따라 두 길이 있다.
#    A. 리눅스에서 직접: 이 스크립트가 그 자리에서
#       1) Cargo.toml 버전 + git 해시로 판 이름(예: 0.5.0+af4e7ed, 커밋 안 한 변경이 있으면 -dirty)
#       2) cargo test --release -p sdp-core
#       3) cargo build --release -p sdp-ffi -p sdp-cli (libstruct_docparse.so · sdp)
#       4) 런타임(pdfium · onnxruntime) · OCR 모델을 target/release 옆에 두기
#       5) 확인: sdp version · docx parse · 그림 OCR(glibc 2.27 미만이면 건너뜀) · MD ↔ text 비교
#       6) python3 scripts/package.py linux-x64 → dist/struct_docparse-<판>-linux-x64.tgz
#    B. Windows(Git Bash)에서: 빌드서버로 scripts/linux-build.sh 를 부른다
#       (서버 빌드 · 시험 → Windows 결과와 글자 하나까지 비교 → 묶기, 설정은 scripts/server.env)
#
#   사용: bash scripts/release.sh [--skip-test] [--skip-compare]
#------------------------------------------------------------------
set -euo pipefail
cd "$(dirname "$0")/.."
die() { echo "[실패] $*" >&2; exit 1; }
step() { echo ""; echo "── $* ──"; }

SKIP_TEST=""; SKIP_CMP=""
for a in "$@"; do
    case "$a" in
        --skip-test) SKIP_TEST=1 ;;
        --skip-compare) SKIP_CMP=1 ;;
        *) die "모르는 옵션: $a" ;;
    esac
done

# B. Windows Git Bash(MINGW · MSYS)면 빌드서버 길로 — 리눅스 .so 는 리눅스에서만 만든다
case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*)
        echo "Windows 에서 실행 → 빌드서버 릴리스(scripts/linux-build.sh)"
        exec bash scripts/linux-build.sh ;;
esac

# ── A. 리눅스에서 직접 ──
PY=$(command -v python3 || command -v python) || die "python3 가 없습니다"

# 1) 판 이름 — linux-build.sh 와 같은 규칙
VER_CRATE="$(grep -m1 '^version' Cargo.toml | sed 's/.*"\(.*\)"/\1/')"
HASH="$(git rev-parse --short HEAD 2>/dev/null || echo nogit)"
if [ -n "$(git status --porcelain --untracked-files=no 2>/dev/null)" ]; then HASH="$HASH-dirty"; fi
VERSION="$VER_CRATE+$HASH"
echo "== 릴리스 $VERSION (linux-x64) · $(uname -sr) · $(ldd --version | head -1) =="

# 2) 단위 시험
if [ -n "$SKIP_TEST" ]; then
    step "단위 시험 건너뜀"
else
    step "단위 시험"
    mkdir -p target
    cargo test --release -p sdp-core > target/release-test.log 2>&1 || { tail -30 target/release-test.log; die "cargo test — target/release-test.log"; }
    grep 'test result' target/release-test.log | head -1
fi

# 3) 빌드
step "빌드"
cargo build --release -p sdp-ffi -p sdp-cli || die "cargo build"
R=target/release
[ -f "$R/libstruct_docparse.so" ] || die "$R/libstruct_docparse.so 가 없습니다"
# 요구하는 glibc 기호 버전 중 가장 높은 것 — 낮을수록 오래된 리눅스에서도 뜬다
if command -v objdump >/dev/null; then
    echo "  최고 요구 glibc: $(objdump -T $R/libstruct_docparse.so | grep -o 'GLIBC_[0-9.]*' | sort -t. -k2 -n -u | tail -1)"
fi

# 4) 런타임 · 모델을 라이브러리 옆에 (라이브러리는 자기 옆에서 찾는다)
cp third_party/pdfium/linux-x64/libpdfium.so third_party/onnxruntime/linux-x64/*.so "$R/" || die "런타임 복사"
mkdir -p "$R/models/ocr" && cp models/ocr/* "$R/models/ocr/" || die "OCR 모델 복사"

# 5) 확인
step "확인"
mkdir -p work
"$R/sdp" version
"$R/sdp" parse tests/samples/보고서_예시.docx --out work/release_docx.json >/dev/null 2>&1 || die "docx parse"
echo "  parse docx: 성공"
# OCR — onnxruntime 1.22 는 glibc 2.27 이상이 필요하다. 더 낮으면 OCR 확인은 건너뛰고 비교도 --no-ocr
NOOCR=""
GV=$(ldd --version | head -1 | grep -o '[0-9]*\.[0-9]*$')
if [ "$(printf '%s\n' 2.27 "$GV" | sort -V | head -1)" != "2.27" ]; then
    NOOCR="--no-ocr"
    echo "  glibc $GV < 2.27 → OCR 확인 건너뜀 (rockylinux:8 같은 glibc 2.28 이상에서 다시 확인)"
else
    "$R/sdp" parse tests/samples/스캔_예시.jpg --out work/release_img.json >/dev/null 2>&1 || die "그림 OCR"
    grep -q '"source": "ocr"' work/release_img.json || die "그림에서 OCR 블록이 안 나왔습니다"
    echo "  OCR 그림: 성공"
fi
if [ -n "$SKIP_CMP" ]; then
    echo "  MD ↔ text 비교 건너뜀"
else
    SDP_LIB="$PWD/$R/libstruct_docparse.so" bash scripts/compare_md_text.sh --out work/release_md_vs_text $NOOCR >/dev/null \
        || die "MD ↔ text 비교 — work/release_md_vs_text/report.md"
    echo "  MD ↔ text 비교: 성공 (work/release_md_vs_text/report.md)"
fi

# 6) 묶기
step "묶기"
"$PY" scripts/package.py linux-x64 "$R/libstruct_docparse.so" "$VERSION" "$R/sdp" || die "package.py"
echo "[성공] 릴리스 $VERSION linux-x64"
case "$HASH" in *-dirty) echo "[주의] 커밋 안 한 변경이 있는 소스로 묶었습니다(-dirty) — 커밋한 뒤 다시 돌리면 깨끗한 판이 됩니다" ;; esac
