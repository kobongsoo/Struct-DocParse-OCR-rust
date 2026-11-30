@echo off
rem ------------------------------------------------------------------
rem  릴리스 (Windows) — 시험 · 빌드 · 확인 · 배포 묶음(dist\...-windows-x64.zip)
rem  => 1) Cargo.toml 버전 + git 해시로 판 이름(예: 0.5.0+af4e7ed, 커밋 안 한 변경이 있으면 -dirty)
rem     2) cargo test --release -p sdp-core
rem     3) cargo build --release (struct_docparse.dll · sdp.exe)
rem     4) 런타임(pdfium · onnxruntime) · OCR 모델을 target\release 옆에 두기
rem     5) 확인: sdp version · docx parse · 그림 OCR · MD ↔ text 비교(scripts\compare_md_text.bat)
rem     6) python scripts\package.py windows-x64 → dist\struct_docparse-<판>-windows-x64.zip
rem
rem  사용: scripts\release.bat [--skip-test] [--skip-compare]
rem  리눅스 묶음: Git Bash 에서 bash scripts/release.sh (빌드서버) 또는 리눅스에서 직접 bash scripts/release.sh
rem ------------------------------------------------------------------
setlocal EnableDelayedExpansion
chcp 65001 >nul
set PYTHONUTF8=1
set PYTHONIOENCODING=utf-8
cd /d "%~dp0.."

set SKIP_TEST=
set SKIP_CMP=
for %%a in (%*) do (
    if "%%a"=="--skip-test" set SKIP_TEST=1
    if "%%a"=="--skip-compare" set SKIP_CMP=1
)

rem 파이썬 — python 이 없으면 py 런처
set PY=python
where python >nul 2>nul || set PY=py -3

rem ── 1) 판 이름 ──
set VER=
for /f "tokens=2 delims==" %%v in ('findstr /b /c:"version" Cargo.toml') do if not defined VER set VER=%%v
set VER=%VER: =%
set VER=%VER:"=%
if not defined VER (echo [실패] Cargo.toml 에서 버전을 못 읽었습니다 & exit /b 1)
set HASH=nogit
for /f %%h in ('git rev-parse --short HEAD 2^>nul') do set HASH=%%h
rem 커밋 안 한 변경(추적 중인 파일)이 있으면 -dirty — 묶음이 어느 소스인지 헷갈리지 않게
rem (for /f 명령 안의 = 는 cmd 가 구분자로 읽으므로 ^= 로 막는다)
for /f %%s in ('git status --porcelain --untracked-files^=no 2^>nul') do set DIRTY=1
if defined DIRTY set HASH=%HASH%-dirty
set VERSION=%VER%+%HASH%
echo == 릴리스 %VERSION% (windows-x64) ==

rem ── 2) 단위 시험 ──
if defined SKIP_TEST (
    echo -- 단위 시험 건너뜀
) else (
    echo -- 단위 시험
    cargo test --release -p sdp-core > target\release-test.log 2>&1
    if errorlevel 1 (powershell -NoProfile -Command "Get-Content target\release-test.log -Tail 30" & echo [실패] cargo test - target\release-test.log & exit /b 1)
    findstr /c:"test result" target\release-test.log
)

rem ── 3) 빌드 ──
echo -- 빌드
cargo build --release
if errorlevel 1 (echo [실패] cargo build & exit /b 1)
set R=target\release
if not exist %R%\struct_docparse.dll (echo [실패] %R%\struct_docparse.dll 이 없습니다 & exit /b 1)

rem ── 4) 런타임 · 모델을 DLL 옆에 (라이브러리는 자기 옆에서 찾는다) ──
copy /y third_party\pdfium\windows-x64\pdfium.dll %R%\ >nul || (echo [실패] pdfium.dll 복사 & exit /b 1)
copy /y third_party\onnxruntime\windows-x64\*.dll %R%\ >nul || (echo [실패] onnxruntime 복사 & exit /b 1)
if not exist %R%\models\ocr mkdir %R%\models\ocr
copy /y models\ocr\* %R%\models\ocr\ >nul || (echo [실패] OCR 모델 복사 & exit /b 1)

rem ── 5) 확인 ──
echo -- 확인
%R%\sdp.exe version
%R%\sdp.exe parse tests\samples\보고서_예시.docx --out work\release_docx.json >nul 2>&1 || (echo [실패] docx parse & exit /b 1)
echo   parse docx: 성공
%R%\sdp.exe parse tests\samples\스캔_예시.jpg --out work\release_img.json >nul 2>&1 || (echo [실패] 그림 OCR & exit /b 1)
findstr /c:"\"source\": \"ocr\"" work\release_img.json >nul || (echo [실패] 그림에서 OCR 블록이 안 나왔습니다 & exit /b 1)
echo   OCR 그림: 성공
if defined SKIP_CMP (
    echo   MD ↔ text 비교 건너뜀
) else (
    call scripts\compare_md_text.bat --out work\release_md_vs_text >nul
    if errorlevel 1 (echo [실패] MD ↔ text 비교 - work\release_md_vs_text\report.md & exit /b 1)
    echo   MD ↔ text 비교: 성공 ^(work\release_md_vs_text\report.md^)
)

rem ── 6) 묶기 ──
echo -- 묶기
%PY% scripts\package.py windows-x64 %R%\struct_docparse.dll %VERSION% %R%\sdp.exe
if errorlevel 1 (echo [실패] package.py & exit /b 1)
echo [성공] 릴리스 %VERSION% windows-x64
if defined DIRTY echo [주의] 커밋 안 한 변경이 있는 소스로 묶었습니다(-dirty) - 커밋한 뒤 다시 돌리면 깨끗한 판이 됩니다
exit /b 0
