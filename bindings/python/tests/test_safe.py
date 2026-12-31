#------------------------------------------------------------------
# struct_docparse_safe 시험 — 가짜 연결 파일로(라이브러리 없이) + 진짜 라이브러리로(있을 때만)
# - 실행: python -m pytest bindings/python/tests
# - 진짜 라이브러리까지: STRUCT_DOCPARSE_LIB=<libstruct_docparse 경로> python -m pytest bindings/python/tests
#------------------------------------------------------------------
import ast
import asyncio
import os
import shutil
import sys
import threading
import time

import pytest

import struct_docparse
import struct_docparse_safe
from struct_docparse_safe import CODE_PACKAGE, DocParseError, DocParseTimeout, SafeDocParser
from struct_docparse_worker import version_numbers

PACKAGE_DIR = os.path.dirname(os.path.abspath(struct_docparse_safe.__file__))
SAMPLES_DIR = os.path.join(os.path.dirname(os.path.dirname(PACKAGE_DIR)), "tests", "samples")
REAL_LIB = os.environ.get("STRUCT_DOCPARSE_LIB", "")

# 느리거나 죽거나 실패하는 가짜 연결 파일 (글 뽑기 프로세스가 자기 옆에서 불러온다)
FAKE_BINDING = '''
import os, subprocess, sys, time
class DocParseError(Exception):
    def __init__(self, code, msg):
        super().__init__(f"[{code}] {msg}")
        self.code, self.msg = code, msg
class DocParser:
    def __init__(self, lib_path, options): self.options = options
    def version(self): return "0.7.0 fake"
    def parse(self, path, title="", markdown=False):
        print("라이브러리가 찍은 글")
        text = open(path, encoding="utf-8").read()
        if text == "느림":
            child = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)"])
            with open(path + ".pid", "w") as f: f.write(f"{os.getpid()} {child.pid}")
            time.sleep(60)
        if text == "죽음": os._exit(9)
        if text == "실패": raise DocParseError(-3, "못 읽음")
        if text == "환경": text = ",".join(sorted(os.environ))
        return {"markdown": f"{title}|{text}|{self.options['ocr']['max_pages']}", "warnings": ["경고"]}
'''


# 열 때 · 파싱할 때를 기록하는 가짜 파서 (같은 프로세스에서 쓰는 parse 시험용)
class FakeDocParser:
    version_text = "0.7.0 blocks=11"
    running = 0
    max_running = 0
    opened:list = []
    closed = 0

    def __init__(self, lib_path, options):
        FakeDocParser.opened.append(options)

    def version(self):
        return self.version_text

    def parse(self, path, title=None, chunk=None, markdown=None):
        FakeDocParser.running += 1
        FakeDocParser.max_running = max(FakeDocParser.max_running, FakeDocParser.running)
        time.sleep(0.05)
        FakeDocParser.running -= 1
        return {"title": title, "chunk": chunk, "markdown": markdown, "thread": threading.current_thread().name}

    def close(self):
        FakeDocParser.closed += 1


@pytest.fixture
def lib_path(tmp_path, monkeypatch):
    monkeypatch.setattr(struct_docparse, "DocParser", FakeDocParser)
    monkeypatch.setattr(FakeDocParser, "version_text", "0.7.0 blocks=11")
    FakeDocParser.opened, FakeDocParser.max_running, FakeDocParser.closed = [], 0, 0
    path = tmp_path / "libfake.so"
    path.write_bytes(b"")
    return str(path)


@pytest.fixture
def fake_worker(tmp_path):
    (tmp_path / "struct_docparse.py").write_text(FAKE_BINDING, encoding="utf-8")
    shutil.copy(os.path.join(PACKAGE_DIR, "struct_docparse_worker.py"), tmp_path)
    command = [sys.executable, "-I", str(tmp_path / "struct_docparse_worker.py")]
    return SafeDocParser(lib_path="가짜", min_version="0.7.0", worker_command=command)


def write(folder, name:str, text:str)->str:
    (folder / name).write_text(text, encoding="utf-8")
    return str(folder / name)


# 없거나 이미 끝난 프로세스인지
def is_gone(process_id:str)->bool:
    status = os.popen(f'ps -o stat= -p {process_id}').read().strip()
    return status == "" or status.startswith("Z")


#------------------------------------------------------------------
# 판 확인 · 열기
#------------------------------------------------------------------
@pytest.mark.parametrize("text, numbers", [("0.7.0 blocks=11 chunk=2", [0, 7, 0]), ("0.10.2", [0, 10, 2]), ("0.7.0+1feb569 x", [0, 7, 0])])
def test_version_numbers(text, numbers):
    assert version_numbers(text) == numbers


@pytest.mark.parametrize("version_text, min_version, is_ok", [("0.7.0 x", "0.7.0", True), ("0.10.0 x", "0.9.0", True), ("0.6.9 x", "0.7.0", False)])
def test_old_library_is_refused(lib_path, monkeypatch, version_text, min_version, is_ok):
    monkeypatch.setattr(FakeDocParser, "version_text", version_text)
    parser = SafeDocParser(lib_path, min_version=min_version)
    if is_ok:
        assert parser.version() == version_text             # 라이브러리가 준 글자 그대로
        return
    with pytest.raises(DocParseError, match="판이 낮음") as caught:
        parser.version()
    assert caught.value.code == CODE_PACKAGE and FakeDocParser.closed == 1


def test_open_once_with_options(lib_path, tmp_path):
    tokenizer = write(tmp_path, "tokenizer.json", "{}")
    parser = SafeDocParser(lib_path, min_version="0.7.0", options={"chunk": {"tokenizer": tokenizer, "tokens": 256}})
    assert FakeDocParser.opened == []                       # 처음 쓸 때 연다
    parser.version()
    assert asyncio.run(parser.parse("/a.md"))["chunk"] is True
    assert FakeDocParser.opened == [{"ocr": {"enabled": True, "mode": "inline"}, "log": {"level": "warn"},
                                     "chunk": {"tokenizer": tokenizer, "tokens": 256}}]
    parser.close()
    parser.close()
    assert FakeDocParser.closed == 1


def test_missing_files(lib_path, tmp_path):
    for parser in [SafeDocParser(str(tmp_path / "없음.so"), min_version="0.7.0"),
                   SafeDocParser(lib_path, min_version="0.7.0", options={"chunk": {"tokenizer": str(tmp_path / "없음.json")}})]:
        with pytest.raises(DocParseError, match="파일 없음"):
            parser.version()


# 라이브러리가 아닌 파일이면 ctypes 의 오류가 아니라 DocParseError
def test_broken_library(tmp_path):
    with pytest.raises(DocParseError, match="열기 실패"):
        SafeDocParser(write(tmp_path, "lib.so", "라이브러리가 아님"), min_version="0.7.0").version()


#------------------------------------------------------------------
# 차례 세우기
#------------------------------------------------------------------
def test_parse_takes_turns(lib_path):
    parser = SafeDocParser(lib_path, min_version="0.7.0")

    async def run():
        return await asyncio.gather(*[parser.parse(f'/글/문서{number}.md') for number in range(4)], parser.parse("/글/a.md", title="내 제목"))
    results = asyncio.run(run())
    assert FakeDocParser.max_running == 1 and len(FakeDocParser.opened) == 1
    assert [result["title"] for result in results] == ["문서0", "문서1", "문서2", "문서3", "내 제목"]
    assert results[0]["chunk"] is None and results[0]["markdown"] is True and results[0]["thread"] != "MainThread"


# 취소한 파싱이 스레드에서 아직 도는 동안 닫거나 다시 파싱해도 겹치지 않음
def test_cancelled_parse_still_blocks_next(lib_path):
    parser = SafeDocParser(lib_path, min_version="0.7.0")

    async def run():
        task = asyncio.create_task(parser.parse("/a.md"))
        await asyncio.sleep(0.01)
        task.cancel()
        await parser.parse("/b.md")
    asyncio.run(run())
    assert FakeDocParser.max_running == 1
    parser.close()


#------------------------------------------------------------------
# 글 뽑기 프로세스
#------------------------------------------------------------------
def test_read_text(fake_worker, tmp_path):
    result = asyncio.run(fake_worker.read_text(write(tmp_path, "가.md", "본문"), timeout_sec=10, max_ocr_pages=3))
    assert result == {"text": "가|본문|3", "warnings": ["경고"]}     # 라이브러리가 찍은 글은 섞이지 않음


# 꼭 필요한 환경변수만 넘어감 (LC_CTYPE · __CF_USER_TEXT_ENCODING 은 파이썬과 macOS 가 스스로 넣는 것)
def test_worker_gets_only_listed_environment(fake_worker, tmp_path, monkeypatch):
    monkeypatch.setenv("SECRET_KEY", "비밀값")
    monkeypatch.setenv("STRUCT_DOCPARSE_OPTION", "바꾸기")
    result = asyncio.run(fake_worker.read_text(write(tmp_path, "가.md", "환경"), timeout_sec=10, max_ocr_pages=1))
    names = set(result["text"].split("|")[1].split(","))
    assert names <= set(struct_docparse_safe.WORKER_ENV_NAMES) | {"LC_CTYPE", "__CF_USER_TEXT_ENCODING"} and "PATH" in names


@pytest.mark.parametrize("text, code, reason", [("죽음", CODE_PACKAGE, "비정상"), ("실패", -3, "못 읽음")])
def test_read_text_failures(fake_worker, tmp_path, text, code, reason):
    with pytest.raises(DocParseError, match=reason) as caught:
        asyncio.run(fake_worker.read_text(write(tmp_path, "가.md", text), timeout_sec=10, max_ocr_pages=1))
    assert caught.value.code == code and not isinstance(caught.value, DocParseTimeout)


def test_worker_refuses_old_library(fake_worker, tmp_path):
    fake_worker.min_version = "0.8.0"
    with pytest.raises(DocParseError, match="판이 낮음"):
        asyncio.run(fake_worker.read_text(write(tmp_path, "가.md", "본문"), timeout_sec=10, max_ocr_pages=1))


@pytest.mark.skipif(sys.platform == "win32", reason="프로세스 확인 방법이 다름")
@pytest.mark.parametrize("is_cancelled", [False, True])
def test_stopped_worker_leaves_no_process(fake_worker, tmp_path, is_cancelled):
    path = write(tmp_path, "가.md", "느림")
    pid_path = path + ".pid"

    async def run():
        task = asyncio.create_task(fake_worker.read_text(path, timeout_sec=60 if is_cancelled else 1.5, max_ocr_pages=1))
        if is_cancelled:
            while not os.path.exists(pid_path) or os.path.getsize(pid_path) == 0:       # 자식까지 뜰 때까지
                await asyncio.sleep(0.02)
            task.cancel()
        await task
    start_time = time.monotonic()
    with pytest.raises(asyncio.CancelledError if is_cancelled else DocParseTimeout):
        asyncio.run(run())
    assert time.monotonic() - start_time < 10
    time.sleep(0.3)
    with open(pid_path, encoding="utf-8") as f:
        process_ids = f.read().split()
    assert len(process_ids) == 2 and all(is_gone(process_id) for process_id in process_ids)


# 실행 파일로 묶은 프로그램에서 명령을 정하지 않으면, 자기 자신을 엉뚱하게 다시 띄우지 않고 알림
def test_frozen_program_needs_command(tmp_path, monkeypatch):
    monkeypatch.setattr(sys, "frozen", True, raising=False)
    with pytest.raises(DocParseError, match="worker_command"):
        asyncio.run(SafeDocParser("가짜", min_version="0.7.0").read_text("/a.md", timeout_sec=1, max_ocr_pages=1))


#------------------------------------------------------------------
# 이 패키지의 모습
#------------------------------------------------------------------
def test_only_standard_library():
    for name in ["struct_docparse", "struct_docparse_safe", "struct_docparse_worker"]:
        with open(os.path.join(PACKAGE_DIR, name + ".py"), encoding="utf-8") as f:
            tree = ast.parse(f.read())
        for node in ast.walk(tree):
            modules:list = []
            if isinstance(node, ast.Import):
                modules = [alias.name for alias in node.names]
            elif isinstance(node, ast.ImportFrom):
                modules = [node.module]
            for module in modules:
                top_name = module.split(".")[0]
                assert top_name in sys.stdlib_module_names or top_name.startswith("struct_docparse"), (name, module)


#------------------------------------------------------------------
# 진짜 라이브러리
#------------------------------------------------------------------
@pytest.mark.skipif(REAL_LIB == "", reason="STRUCT_DOCPARSE_LIB 를 정하지 않음")
def test_real_library_gives_same_text_both_ways():
    parser = SafeDocParser(REAL_LIB, min_version="0.7.0")

    async def run():
        for name in ["문서_예시.md", "보고서_예시.docx", "스캔_예시.pdf"]:
            path = os.path.join(SAMPLES_DIR, name)
            parsed = await parser.parse(path)
            read = await parser.read_text(path, timeout_sec=60, max_ocr_pages=10)
            assert parsed["markdown"] == read["text"] != ""
    asyncio.run(run())
    parser.close()


#------------------------------------------------------------------
# [bong][2026-12-31] SDP-003 개인정보 가리기 — 두 길(같은 프로세스 · 별도 프로세스)이 옵션을 넘기는지, 진짜 라이브러리로
#------------------------------------------------------------------
@pytest.mark.skipif(REAL_LIB == "", reason="STRUCT_DOCPARSE_LIB 없음")
def test_real_privacy_option(tmp_path):
    path = tmp_path / "연락망.txt"
    path.write_text("담당자: 홍길동 (010-1234-5678)\n대표전화 02-1234-5000\n", encoding="utf-8")
    parser = SafeDocParser(lib_path=REAL_LIB, min_version="0.7.0", options={"ocr": {"enabled": False}})
    plain = asyncio.run(parser.parse(str(path)))
    masked = asyncio.run(parser.parse(str(path), privacy=True))
    text = asyncio.run(parser.read_text(str(path), timeout_sec=30, max_ocr_pages=1, privacy={"types": ["NAME"]}))["text"]
    assert "홍길동" in plain["markdown"] and "privacy" not in plain
    assert "홍길동" not in str(masked) and "010-1234-5678" not in str(masked) and "02-1234-5000" in masked["markdown"]
    assert masked["privacy"]["counts"] == {"NAME": 1, "PHONE": 1}
    assert "홍**" in text and "010-1234-5678" in text
    with pytest.raises(DocParseError):
        asyncio.run(parser.parse(str(path), privacy={"types": ["없는종류"]}))
