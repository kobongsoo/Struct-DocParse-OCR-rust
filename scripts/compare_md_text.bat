@echo off
rem ------------------------------------------------------------------
rem  문서 파싱 MD 출력 ↔ text 출력 비교 시험 (Windows)
rem  => scripts\compare_md_text.py 를 부른다. 결과는 work\md_vs_text\report.md
rem
rem  사용: scripts\compare_md_text.bat [문서|폴더 ...] [--out 폴더] [--no-ocr] [--tokens N]
rem    문서를 안 주면 tests\samples 전부
rem    SDP_LIB       = struct_docparse.dll 경로 (없으면 target\release)
rem    SDP_TOKENIZER = tokenizer.json 경로 (없으면 글자 수로 청킹)
rem ------------------------------------------------------------------
setlocal
chcp 65001 >nul
set PYTHONUTF8=1
set PYTHONIOENCODING=utf-8
cd /d "%~dp0.."

rem 파이썬 찾기 — python 이 없으면 py 런처
set PY=python
where python >nul 2>nul || set PY=py -3

if not defined SDP_LIB if exist "target\release\struct_docparse.dll" set SDP_LIB=%CD%\target\release\struct_docparse.dll
if not defined SDP_LIB (
    echo [실패] struct_docparse.dll 이 없습니다 - cargo build --release 먼저 하거나 SDP_LIB 를 주세요
    exit /b 2
)

%PY% scripts\compare_md_text.py %*
set RC=%ERRORLEVEL%
if %RC%==0 (echo [성공] 비교 끝) else (echo [확인 필요] 실패 문서 또는 기본값 확인 실패 - report.md 참고)
exit /b %RC%
