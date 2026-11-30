#!/usr/bin/env bash
#------------------------------------------------------------------
# 문서 파싱 MD 출력 ↔ text 출력 비교 시험 (Linux)
#=> scripts/compare_md_text.py 를 부른다. 결과는 work/md_vs_text/report.md
#    저장소(target/release) 에서도, 배포 묶음(lib/) 에서도 돌 수 있다 —
#    묶음에서 돌릴 때는 scripts/compare_md_text.py 와 bindings/python 을 함께 두거나 SDP_LIB 를 준다.
#
#   사용: bash scripts/compare_md_text.sh [문서|폴더 ...] [--out 폴더] [--no-ocr] [--tokens N]
#     문서를 안 주면 tests/samples 전부
#     SDP_LIB       = libstruct_docparse.so 경로 (없으면 target/release → lib/)
#     SDP_TOKENIZER = tokenizer.json 경로 (없으면 글자 수로 청킹)
#------------------------------------------------------------------
set -uo pipefail
cd "$(dirname "$0")/.."

# 파이썬 찾기 — RHEL/Rocky 최소 설치에는 python3 대신 platform-python 만 있을 수 있다
PY=$(command -v python3 || command -v python || ls /usr/libexec/platform-python 2>/dev/null) \
    || { echo "[실패] python3 가 없습니다" >&2; exit 2; }

if [ -z "${SDP_LIB:-}" ]; then
    for c in target/release/libstruct_docparse.so lib/libstruct_docparse.so; do
        [ -f "$c" ] && { export SDP_LIB="$PWD/$c"; break; }
    done
fi
[ -n "${SDP_LIB:-}" ] || { echo "[실패] libstruct_docparse.so 가 없습니다 — 빌드하거나 SDP_LIB 를 주세요" >&2; exit 2; }

"$PY" scripts/compare_md_text.py "$@"
rc=$?
if [ $rc -eq 0 ]; then echo "[성공] 비교 끝"; else echo "[확인 필요] 실패 문서 또는 기본값 확인 실패 — report.md 참고"; fi
exit $rc
