#------------------------------------------------------------------
# struct_docparse 를 asyncio 프로그램에서 안전하게 부르는 껍데기
#=> struct_docparse.py(얇은 연결) 위에 아래 네 가지를 더한다.
#    1) 판 확인: 정한 판보다 낮은 라이브러리는 쓰지 않는다
#    2) 차례 세우기: 핸들 하나를 여러 작업이 동시에 쓰지 않게 한다
#    3) 시간 상한: 글 뽑기는 별도 프로세스에서 하고, 시간이 넘거나 취소되면 그 프로세스를 끝낸다
#    4) 환경변수 거르기: 그 프로세스에는 꼭 필요한 환경변수만 넘긴다(열쇠 · 비밀번호를 물려주지 않는다)
#
#   설치: pip install <이 저장소>/bindings/python      (표준 라이브러리만 씀)
#
#   사용 예:
#     from struct_docparse_safe import DocParseError, DocParseTimeout, SafeDocParser
#     parser = SafeDocParser("…/lib/libstruct_docparse.dylib", min_version="0.7.0",
#                            options={"chunk": {"tokenizer": "…/tokenizer.json", "tokens": 256}})
#     doc = await parser.parse("보고서.hwpx")                 # struct_docparse 의 결과 사전 그대로(청크 · markdown 포함)
#     out = await parser.read_text("스캔.pdf", timeout_sec=60, max_ocr_pages=10)      # {"text": …, "warnings": […]}
#     parser.close()
#------------------------------------------------------------------
import asyncio
import contextlib
import json
import os
import signal
import sys
import threading

import struct_docparse
from struct_docparse import DocParseError
from struct_docparse_worker import CODE_PACKAGE, version_numbers

__all__ = ["CODE_PACKAGE", "DocParseError", "DocParseTimeout", "SafeDocParser"]

#------------------------------------------------------------------
# 전역 변수들 선언
#------------------------------------------------------------------
WORKER_PATH = os.path.join(os.path.dirname(os.path.abspath(__file__)), "struct_docparse_worker.py")
WORKER_ENV_NAMES = ["PATH", "TMPDIR", "TEMP", "TMP", "SystemRoot", "LANG"]      # 글 뽑기 프로세스에 넘길 환경변수
DEFAULT_OPTIONS = {"ocr": {"enabled": True, "mode": "inline"},                  # 글자층 없는 PDF · 그림은 바로 OCR
                   "log": {"level": "warn"}}


#------------------------------------------------------------------
# 시간 상한을 넘음 — DocParseError 의 한 종류
#------------------------------------------------------------------
class DocParseTimeout(DocParseError):
    pass


#------------------------------------------------------------------
# 안전한 파서
# -필드: lib_path · min_version · options · worker_command = 받은 값 / _parser = 열린 파서(처음 쓸 때 연다)
#------------------------------------------------------------------
class SafeDocParser:

    #------------------------------------------------------------------
    # 만들기 => 라이브러리는 처음 쓸 때 연다
    #
    # -in: lib_path       = 라이브러리 파일 경로(.dylib · .so · .dll)
    # -in: min_version    = '0.7.0' 보다 낮으면 거부
    # -in: options        = 열 때 옵션 사전(예: {"chunk": {…}}). 적지 않은 것은 DEFAULT_OPTIONS
    # -in: worker_command = 글 뽑기 프로세스를 띄우는 명령. None 이면 지금 파이썬으로 struct_docparse_worker.py 를 띄운다.
    #                       실행 파일 하나로 묶은 프로그램은 파이썬이 따로 없으므로 반드시 정한다
    #
    # -out: 없음
    #------------------------------------------------------------------
    def __init__(self, lib_path:str, min_version:str, options:dict | None=None, worker_command:list | None=None):
        assert lib_path, f'lib_path is empty'
        assert min_version, f'min_version is empty'
        self.lib_path = lib_path
        self.min_version = min_version
        self.options:dict = {**DEFAULT_OPTIONS, **(options or {})}
        self.worker_command = worker_command
        self._parser = None
        self._version_text:str = ""
        # 취소해도 파싱 스레드는 끝까지 돌므로 asyncio 잠금이 아니라 스레드 잠금을 쓴다
        self._lock = threading.RLock()

    #------------------------------------------------------------------
    # 열기(한 번만) — parse · version 이 스스로 부르므로 보통은 부를 필요가 없다
    #
    # -out: error = 파일이 없음 · 열기 실패 · 판이 낮음이면 DocParseError
    #------------------------------------------------------------------
    def open(self):
        with self._lock:
            if self._parser is None:
                self._open_locked()

    def _open_locked(self):
        # 1) 필요한 파일이 있는지
        needed_paths = [self.lib_path]
        chunk_options = self.options.get("chunk") or {}
        if "tokenizer" in chunk_options:
            needed_paths.append(chunk_options["tokenizer"])
        for needed_path in needed_paths:
            if not os.path.isfile(needed_path):
                raise DocParseError(CODE_PACKAGE, f'파일 없음:{needed_path}')

        # 2) 라이브러리 열기
        try:
            parser = struct_docparse.DocParser(self.lib_path, self.options)
        except Exception as e:
            raise DocParseError(CODE_PACKAGE, f'DLL 열기 실패: {e}') from e

        # 3) 판 확인
        version_text = parser.version()
        if version_numbers(version_text) < version_numbers(self.min_version):
            parser.close()
            raise DocParseError(CODE_PACKAGE, f'파서 판이 낮음: {version_text} (최소 {self.min_version})')
        self._parser = parser
        self._version_text = version_text

    # 라이브러리의 판 글자 그대로 ('0.7.0 blocks=11 …')
    def version(self)->str:
        self.open()
        return self._version_text

    #------------------------------------------------------------------
    # 문서 하나 파싱 — markdown 까지. 만들 때 options 에 "chunk" 를 주었으면 청크도
    #=> 시간 상한이 없다. 믿을 수 없는 파일을 읽을 때는 아래 read_text 를 쓴다.
    #
    # -in: path  = 파일 경로
    # -in: title = 문서 제목(None 이면 확장자 뺀 파일 이름)
    # -in: privacy = [bong][2026-12-31] SDP-003 개인정보 가리기 — True 또는 {"types": […], "keep_phones": […]} (None 이면 안 함)
    #
    # -out: 결과 사전(struct_docparse 의 것 그대로)
    # -out: error = 실패면 DocParseError
    #------------------------------------------------------------------
    async def parse(self, path:str, title:str | None=None, privacy=None)->dict:
        assert path, f'path is empty'
        if title is None:
            title = os.path.splitext(os.path.basename(path))[0]
        return await asyncio.to_thread(self._parse_sync, path, title, privacy)

    def _parse_sync(self, path:str, title:str, privacy=None)->dict:
        chunk = None                                # 청킹 안 함 (토크나이저가 없으면 라이브러리가 청킹을 거절한다)
        if "chunk" in self.options:
            chunk = True
        privacy_option:dict = {}                    # [bong][2026-12-31] SDP-003 켤 때만 넘긴다
        if privacy is not None and privacy is not False:
            privacy_option["privacy"] = privacy
        with self._lock:
            self.open()
            return self._parser.parse(path, title=title, chunk=chunk, markdown=True, **privacy_option)

    #------------------------------------------------------------------
    # 글만 뽑기 — 별도 프로세스에서. 시간이 넘거나 이 작업이 취소되면 그 프로세스를 자식까지 끝낸다
    #
    # -in: path          = 파일 경로
    # -in: timeout_sec   = 시간 상한(초)
    # -in: max_ocr_pages = 스캔 쪽을 글자 인식할 최대 쪽 수
    # -in: privacy       = [bong][2026-12-31] SDP-003 개인정보 가리기 — 위 parse 와 같음
    #
    # -out: {"text": '# 제목…', "warnings": ['…']}
    # -out: error = 실패면 DocParseError, 시간이 넘으면 DocParseTimeout
    #------------------------------------------------------------------
    async def read_text(self, path:str, timeout_sec:float, max_ocr_pages:int, privacy=None)->dict:
        assert path, f'path is empty'
        request = {"lib_path": self.lib_path, "min_version": self.min_version, "path": path, "max_ocr_pages": max_ocr_pages}
        if privacy is not None and privacy is not False:    # [bong][2026-12-31] SDP-003
            request["privacy"] = privacy
        output = await self._run_worker(request=request, timeout_sec=timeout_sec)
        try:
            result = json.loads(output.decode("utf-8"))
        except ValueError as e:
            raise DocParseError(CODE_PACKAGE, "파서가 비정상으로 끝남") from e
        if not result["ok"]:
            raise DocParseError(result["code"], result["msg"])
        return {"text": result["text"], "warnings": result["warnings"]}

    # 글 뽑기 프로세스를 띄우는 명령
    def _make_command(self)->list:
        if self.worker_command is not None:
            return self.worker_command
        if getattr(sys, "frozen", False):           # 묶은 프로그램에서 sys.executable 은 파이썬이 아니라 그 프로그램 자신
            raise DocParseError(CODE_PACKAGE, "worker_command 를 정해야 함 (실행 파일로 묶은 프로그램)")
        return [sys.executable, "-I", WORKER_PATH]  # -I : 지금 폴더나 환경변수에서 코드를 불러오지 않음

    # 넘겨도 되는 환경변수만
    @staticmethod
    def _make_env()->dict:
        clean_env:dict = {}
        for name in WORKER_ENV_NAMES:
            if name in os.environ:
                clean_env[name] = os.environ[name]
        return clean_env

    async def _run_worker(self, request:dict, timeout_sec:float)->bytes:
        # start_new_session : 자식까지 한꺼번에 끝내려고
        process = await asyncio.create_subprocess_exec(
            *self._make_command(), stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.DEVNULL, env=self._make_env(), start_new_session=True)
        try:
            input_bytes = json.dumps(request, ensure_ascii=False).encode("utf-8")
            output, _ = await asyncio.wait_for(process.communicate(input_bytes), timeout=timeout_sec)
            return output
        except TimeoutError as e:
            raise DocParseTimeout(CODE_PACKAGE, f'시간 상한 {timeout_sec:g}초를 넘어 읽기를 멈춤') from e
        finally:
            if process.returncode is None:          # 시간 초과 · 취소
                self._kill_worker(process)
                await process.wait()

    @staticmethod
    def _kill_worker(process):
        with contextlib.suppress(ProcessLookupError, PermissionError):
            if sys.platform == "win32":
                process.kill()
            else:
                os.killpg(process.pid, signal.SIGKILL)

    # 닫기(두 번 불러도 됨) => 파싱 중이면 끝날 때까지 기다린다
    def close(self):
        with self._lock:
            if self._parser is not None:
                self._parser.close()
                self._parser = None
