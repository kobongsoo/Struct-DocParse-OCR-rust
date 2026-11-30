# -*- coding: utf-8 -*-
#------------------------------------------------------------------
# 배포 묶음 만들기 — dist/struct_docparse-<버전>-<플랫폼>.(zip|tgz)
#=> 다른 프로그램이 받아 바로 쓸 수 있게 라이브러리 · 런타임 · OCR 모델 · 헤더 · 바인딩 · 예제 · 설명서를 한 폴더로 묶는다.
#    1) lib/ 에 라이브러리 + sdp(시험 CLI) + pdfium + onnxruntime + models/ocr — 라이브러리는 "자기 옆"에서 런타임을 찾는다
#    2) include/ · bindings/ · examples/ · doc/ · README.md · licenses/(pdfium · onnxruntime 라이선스)
#    3) VERSION · SHA256SUMS
#    4) windows-x64 는 zip, linux-x64 · macos-arm64 는 tgz(실행 권한 유지)
#
#   사용: python scripts/package.py <windows-x64|linux-x64|macos-arm64> <라이브러리 파일> <버전> [sdp 실행 파일]
#
# [bong][2026-11-30] macos-arm64(Apple Silicon) 묶음 추가.
#=> 런타임: third_party/pdfium/macos-arm64/libpdfium.dylib · third_party/onnxruntime/macos-arm64/libonnxruntime.dylib
#=> macOS 에서만 만들 수 있다 — 라이브러리 설치 이름을 @rpath 로 바꾸고(install_name_tool) 다시 서명(codesign)해야 하기 때문.
#   예) python3 scripts/package.py macos-arm64 target/release/libstruct_docparse.dylib 0.5.0+<커밋> target/release/sdp
#------------------------------------------------------------------
import hashlib
import os
import shutil
import subprocess  # [bong][2026-11-30] macOS 설치 이름 바꾸기 · 서명(install_name_tool · codesign) 호출용
import sys
import tarfile
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OCR_MODELS = os.environ.get("OCR_MODELS", os.path.join(ROOT, "models", "ocr"))  # 저장소에 든 OCR 모델(Apache-2.0)

# 플랫폼별 런타임 파일(원본 경로, 묶음 안 이름)
RUNTIME = {
    "windows-x64": [
        (os.path.join(ROOT, "third_party", "pdfium", "windows-x64", "pdfium.dll"), "pdfium.dll"),
        (os.path.join(ROOT, "third_party", "onnxruntime", "windows-x64", "onnxruntime.dll"), "onnxruntime.dll"),
        (os.path.join(ROOT, "third_party", "onnxruntime", "windows-x64", "onnxruntime_providers_shared.dll"),
         "onnxruntime_providers_shared.dll"),
    ],
    "linux-x64": [
        (os.path.join(ROOT, "third_party", "pdfium", "linux-x64", "libpdfium.so"), "libpdfium.so"),
        (os.path.join(ROOT, "third_party", "onnxruntime", "linux-x64", "libonnxruntime.so"), "libonnxruntime.so"),
        (os.path.join(ROOT, "third_party", "onnxruntime", "linux-x64", "libonnxruntime_providers_shared.so"),
         "libonnxruntime_providers_shared.so"),
    ],
    # [bong][2026-11-30] macOS Apple Silicon — 라이브러리가 이 이름(config.rs PDFIUM_LIB · ORT_LIB)으로 자기 옆에서 찾는다.
    # => onnxruntime 은 CPU 만 쓰므로 providers_shared 가 필요 없다(휠에도 없음).
    "macos-arm64": [
        (os.path.join(ROOT, "third_party", "pdfium", "macos-arm64", "libpdfium.dylib"), "libpdfium.dylib"),
        (os.path.join(ROOT, "third_party", "onnxruntime", "macos-arm64", "libonnxruntime.dylib"), "libonnxruntime.dylib"),
    ],
}

# [bong][2026-11-30] 묶음 안의 macOS 라이브러리 설치 이름(install name)
# => cargo 가 만든 dylib 의 설치 이름은 빌드 폴더 절대경로(target/release/build/.../libstruct_docparse.dylib)라서
#    C/C++ 프로그램이 링크해 쓰면 다른 PC 에서 그 경로를 찾다가 실패한다. @rpath 로 바꿔 두면
#    링크하는 쪽이 -Wl,-rpath,<lib 폴더> 로 위치를 정할 수 있다. (ctypes · JNA · libloading 처럼 경로로 여는 쪽은 상관없음)
MAC_INSTALL_NAME = "@rpath/libstruct_docparse.dylib"


#------------------------------------------------------------------
# git 에 커밋된 파일 목록(저장소 기준 상대 경로, '/' 구분)
#=> 묶음에는 커밋된 파일만 넣는다 — 작업 폴더에 잠시 둔 파일(다른 작업의 보고서 · 시험 도구 등)이
#   공개 묶음에 섞여 들어가지 않게.
#
# -in: 없음
#
# -out: set(경로)
# -out: error = git 이 없거나 저장소가 아니면 CalledProcessError 전파
#------------------------------------------------------------------
def tracked_files():
    import subprocess
    out = subprocess.run(["git", "ls-files", "-z"], cwd=ROOT, capture_output=True, check=True).stdout
    return {p.decode("utf-8") for p in out.split(b"\0") if p}


TRACKED = None


#------------------------------------------------------------------
# 폴더 복사 — 그 아래의 git 에 커밋된 파일만 (__pycache__ · 빌드 찌꺼기 · 커밋 안 한 파일은 빠진다)
#
# -in: src = 원본 폴더 / dst = 대상 폴더
#
# -out: 없음
# -out: error = 원본이 없으면 조용히 넘어간다
#------------------------------------------------------------------
def copy_tree(src, dst):
    global TRACKED
    if not os.path.isdir(src):
        return
    if TRACKED is None:
        TRACKED = tracked_files()
    for base, _, files in os.walk(src):
        for fn in files:
            p = os.path.join(base, fn)
            rel = os.path.relpath(p, ROOT).replace("\\", "/")
            if rel not in TRACKED:
                continue
            d = os.path.join(dst, os.path.relpath(p, src))
            os.makedirs(os.path.dirname(d), exist_ok=True)
            shutil.copy2(p, d)


#------------------------------------------------------------------
# 파일 SHA-256 (16진수)
#
# -in: path = 파일
#
# -out: 64자 16진수
# -out: error = 읽기 실패 시 예외 전파
#------------------------------------------------------------------
def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


#------------------------------------------------------------------
# [bong][2026-11-30] macOS 라이브러리 설치 이름을 @rpath 로 바꾸고 다시 서명
#=> install_name_tool 로 고치면 링커가 붙인 ad-hoc 서명이 깨진다. Apple Silicon 은 서명이 깨진
#   코드를 적재하지 않으므로(killed: 9) codesign -s - 로 ad-hoc 서명을 다시 붙인다.
#
# -in: path = 묶음 안의 libstruct_docparse.dylib 경로
#
# -out: 없음
# -out: error = macOS 가 아니거나 도구 실행이 실패하면 SystemExit
#------------------------------------------------------------------
def fix_mac_dylib(path):
    assert os.path.isfile(path), f'dylib not found: {path}'
    if sys.platform != "darwin":  # install_name_tool · codesign 은 macOS 에만 있다
        raise SystemExit("macos-arm64 묶음은 macOS 에서 만들어야 합니다 (install_name_tool · codesign 필요)")
    try:
        # 설치 이름 바꾸기: 빌드 폴더 절대경로 → @rpath/libstruct_docparse.dylib
        subprocess.run(["install_name_tool", "-id", MAC_INSTALL_NAME, path], check=True, capture_output=True)
        # ad-hoc 서명 다시 붙이기(-s - = 인증서 없이 ad-hoc, --force = 기존 서명 덮어쓰기)
        subprocess.run(["codesign", "--force", "-s", "-", path], check=True, capture_output=True)
        # 확인: 설치 이름이 바뀌었는지
        out = subprocess.run(["otool", "-D", path], check=True, capture_output=True, text=True).stdout
        if MAC_INSTALL_NAME not in out:
            raise SystemExit("설치 이름 바꾸기 실패: %s" % out.strip())
    except subprocess.CalledProcessError as e:
        raise SystemExit("[error]fix_mac_dylib=>%s %s" % (e.cmd[0], (e.stderr or b"").decode("utf-8", "replace").strip()))


#------------------------------------------------------------------
# 묶음 만들기 (핵심)
#
# -in: plat    = "windows-x64" | "linux-x64" | "macos-arm64"   ([bong][2026-11-30] macos-arm64 추가)
# -in: libfile = 빌드한 라이브러리(struct_docparse.dll · libstruct_docparse.so · libstruct_docparse.dylib)
# -in: version = "0.1.0+해시"
# -in: sdp     = 시험 CLI 실행 파일(없으면 None)
#
# -out: 만든 압축 파일 경로
# -out: error = 런타임 · 모델이 없으면 SystemExit
#------------------------------------------------------------------
def package(plat, libfile, version, sdp=None):
    if plat not in RUNTIME:
        raise SystemExit("모르는 플랫폼: %s (windows-x64 · linux-x64 · macos-arm64)" % plat)
    tag = version.replace("+", "-")
    name = "struct_docparse-%s-%s" % (tag, plat)
    out = os.path.join(ROOT, "dist", name)
    if os.path.isdir(out):
        shutil.rmtree(out)
    lib = os.path.join(out, "lib")
    os.makedirs(os.path.join(lib, "models", "ocr"))
    # 1) 라이브러리 · CLI · 런타임 · 모델 — 모두 lib/ 한곳에(라이브러리가 자기 옆에서 찾는다)
    shutil.copy2(libfile, lib)
    # Windows C/C++ 에서 링크할 때 쓰는 가져오기 라이브러리(struct_docparse.dll.lib)
    if plat == "windows-x64" and os.path.isfile(libfile + ".lib"):
        shutil.copy2(libfile + ".lib", lib)
    if sdp:
        shutil.copy2(sdp, lib)
    #==============================================================
    # [bong][2026-11-30] macOS — 묶음 안 dylib 의 설치 이름을 @rpath 로 (원본 target/ 파일은 건드리지 않는다)
    #==============================================================
    if plat == "macos-arm64":
        fix_mac_dylib(os.path.join(lib, os.path.basename(libfile)))
    #==============================================================
    for src, dst in RUNTIME[plat]:
        if not os.path.isfile(src):
            raise SystemExit("런타임 파일이 없습니다: %s" % src)
        shutil.copy2(src, os.path.join(lib, dst))
    # 모델 세 파일 + 라이선스 · 출처 안내(Apache-2.0 은 라이선스 문서를 함께 배포해야 한다)
    for f in ("PP-OCRv6_tiny_det.onnx", "korean_PP-OCRv5_mobile_rec.onnx", "korean_PP-OCRv5_mobile_rec.dict.txt", "LICENSE", "README.md"):
        src = os.path.join(OCR_MODELS, f)
        if not os.path.isfile(src):
            raise SystemExit("OCR 모델이 없습니다: %s (OCR_MODELS 로 지정)" % src)
        shutil.copy2(src, os.path.join(lib, "models", "ocr", f))
    # 2) 헤더 · 바인딩 · 예제 · 설명서
    for d in ("include", "bindings", "examples", "doc"):
        copy_tree(os.path.join(ROOT, d), os.path.join(out, d))
    shutil.copy2(os.path.join(ROOT, "README.md"), out)
    # 이 라이브러리 자체의 라이선스(MIT)
    shutil.copy2(os.path.join(ROOT, "LICENSE"), out)
    # 바깥 라이브러리 라이선스 — pdfium · onnxruntime(이 플랫폼 것) · 출처 안내
    lic = os.path.join(out, "licenses")
    copy_tree(os.path.join(ROOT, "third_party", "pdfium", "LICENSES"), os.path.join(lic, "pdfium"))
    copy_tree(os.path.join(ROOT, "third_party", "onnxruntime", plat), os.path.join(lic, "onnxruntime"))
    for base, _, files in os.walk(os.path.join(lic, "onnxruntime")):
        # 라이브러리 파일은 lib/ 에 있으므로 라이선스 폴더에서는 뺀다
        for fn in files:
            if fn.endswith((".dll", ".so", ".dylib")):  # [bong][2026-11-30] macOS .dylib 도 뺀다
                os.remove(os.path.join(base, fn))
    # [bong][2026-11-30] 라이선스가 빠지면 묶음을 만들지 않는다
    # => copy_tree 는 git 에 커밋된 파일만 넣으므로, 새 플랫폼 파일을 커밋하지 않고 묶으면 라이선스 없이 배포될 수 있다(MIT · Apache-2.0 위반).
    for need in (os.path.join(lic, "pdfium", "BSD-3-Clause.txt"), os.path.join(lic, "onnxruntime", "LICENSE")):
        if not os.path.isfile(need):
            raise SystemExit("라이선스 파일이 묶음에 없습니다: %s — third_party 의 %s 파일을 git 에 커밋했는지 확인" % (os.path.relpath(need, out), plat))
    shutil.copy2(os.path.join(ROOT, "third_party", "README.md"), os.path.join(lic, "THIRD_PARTY.md"))
    # 3) 판 · 체크섬
    with open(os.path.join(out, "VERSION"), "w", encoding="utf-8", newline="\n") as f:
        f.write(version + "\n")
    lines = []
    for base, _, files in os.walk(lib):
        for fn in sorted(files):
            p = os.path.join(base, fn)
            lines.append("%s  %s" % (sha256(p), os.path.relpath(p, out).replace("\\", "/")))
    with open(os.path.join(out, "SHA256SUMS"), "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(sorted(lines, key=lambda l: l[66:])) + "\n")
    # 4) 압축 — 리눅스 · macOS 는 실행 권한(sdp · .so · .dylib)을 살린다
    if plat in ("linux-x64", "macos-arm64"):  # [bong][2026-11-30] macos-arm64 도 tgz
        arc = out + ".tgz"
        with tarfile.open(arc, "w:gz") as t:
            # 실행 파일 · 공유 라이브러리는 755, 나머지 644
            def mode(ti):
                ti.mode = 0o755 if (ti.isdir() or ti.name.endswith((".so", ".dylib")) or ti.name.endswith("/sdp")) else 0o644
                ti.uid = ti.gid = 0
                ti.uname = ti.gname = "root"
                return ti
            t.add(out, arcname=name, filter=mode)
    else:
        arc = out + ".zip"
        with zipfile.ZipFile(arc, "w", zipfile.ZIP_DEFLATED) as z:
            for base, _, files in os.walk(out):
                for fn in files:
                    p = os.path.join(base, fn)
                    z.write(p, os.path.join(name, os.path.relpath(p, out)))
    print("묶음: %s (%.1f MB)" % (arc, os.path.getsize(arc) / 1048576))
    return arc


if __name__ == "__main__":
    if len(sys.argv) < 4:
        raise SystemExit("사용: python scripts/package.py <windows-x64|linux-x64|macos-arm64> <라이브러리 파일> <버전> [sdp 실행 파일]")
    package(sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4] if len(sys.argv) > 4 else None)
