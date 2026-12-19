# struct_docparse 파이썬 패키지

| 파일 | 무엇 |
|---|---|
| `struct_docparse.py` | 라이브러리를 그대로 부르는 얇은 연결(ctypes). 파일 하나만 가져다 써도 된다 |
| `struct_docparse_safe.py` | `asyncio` 프로그램용. 판 확인, 차례 세우기, 시간 상한, 환경변수 거르기를 더한다 |
| `struct_docparse_worker.py` | 시간 상한을 지키려고 따로 띄우는 글 뽑기 프로세스 |

표준 라이브러리만 쓴다. 라이브러리 파일(`.dylib` · `.so` · `.dll`)은 들어 있지 않으므로 배포 묶음의 `lib/` 에 있는 것을 경로로 준다.

```bash
pip install bindings/python
python -m pytest bindings/python/tests                                    # 라이브러리 없이
STRUCT_DOCPARSE_LIB=<라이브러리 경로> python -m pytest bindings/python/tests   # 진짜 라이브러리까지
```

```python
from struct_docparse_safe import DocParseError, DocParseTimeout, SafeDocParser

parser = SafeDocParser(lib_path, min_version="0.7.0", options={"chunk": {"tokenizer": "tokenizer.json", "tokens": 256}})
doc = await parser.parse("보고서.hwpx")          # struct_docparse 의 결과 사전 그대로. 시간 상한이 없다
out = await parser.read_text("스캔.pdf", timeout_sec=60, max_ocr_pages=10)      # {"text": …, "warnings": […]}
parser.close()
```

- 시간이 넘으면 `DocParseTimeout`, 그 밖의 실패는 `DocParseError(code, msg)` 이다. `code` 가 0이면 라이브러리가 아니라 이 패키지가 낸 오류다.
- 실행 파일 하나로 묶은 프로그램에서는 파이썬이 따로 없다. `worker_command` 에 자기를 다시 띄우는 명령을 주고, 그 명령에서 `struct_docparse_worker.main()` 을 부른다.
