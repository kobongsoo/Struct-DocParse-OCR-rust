#------------------------------------------------------------------
# 글 뽑기 전용 프로세스 — 파일 하나를 파싱하고 끝난다 (struct_docparse_safe.SafeDocParser.read_text 가 띄움)
#=> 왜 따로 띄우나: 라이브러리에는 파싱을 도중에 멈추는 기능이 없다. 프로세스를 끝내야 시간 상한을 지킬 수 있다.
#   또 라이브러리 옵션은 프로세스에 한 벌이라, 여기서 OCR 쪽 수를 바꿔도 부른 쪽의 파서에는 영향이 없다.
#
#   입력: 표준 입력으로 JSON {"lib_path", "min_version", "path", "max_ocr_pages"}
#   출력: 표준 출력에 JSON {"ok": true, "text", "warnings"} 또는 {"ok": false, "code", "msg"}
#   주의: 빨리 뜨도록 표준 라이브러리만 쓴다.
#------------------------------------------------------------------
import importlib.util
import json
import os
import sys

__all__ = ["CODE_PACKAGE", "version_numbers", "main"]

CODE_PACKAGE = 0        # 라이브러리가 아니라 이 패키지가 낸 오류의 코드 (라이브러리의 오류는 모두 음수)


#------------------------------------------------------------------
# 판 글자 → 비교할 수 있는 숫자 목록
#
# -in: version_text = '0.7.0 blocks=11 …'
#
# -out: numbers:list = [0, 7, 0]
#------------------------------------------------------------------
def version_numbers(version_text:str)->list:
    first_word = version_text.split()[0]        # '0.7.0'
    first_word = first_word.split("+")[0]       # '0.7.0+1feb569' 처럼 커밋이 붙은 판
    numbers:list = []
    for part in first_word.split("."):
        numbers.append(int(part))
    return numbers


#------------------------------------------------------------------
# 라이브러리 연결 파일(struct_docparse.py) 불러오기
#=> 자기 옆에 있는 파일을 먼저 쓴다. '-I' 로 띄우면 자기 폴더에서 import 할 수 없기 때문이다.
#   실행 파일 하나로 묶인 프로그램 안에서는 옆에 파일이 없으므로 보통의 import 를 쓴다.
#
# -in: 없음
#
# -out: binding = 모듈 (DocParser · DocParseError 가 들어 있음)
#------------------------------------------------------------------
def load_binding():
    binding_path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "struct_docparse.py")
    if not os.path.isfile(binding_path):
        import struct_docparse
        return struct_docparse
    spec = importlib.util.spec_from_file_location("struct_docparse", binding_path)
    binding = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(binding)
    return binding


#------------------------------------------------------------------
# 파일 하나 파싱
#
# -in: request = 위 입력 JSON
#
# -out: result:dict = {'ok': True, 'text': '# 제목…', 'warnings': []}
#------------------------------------------------------------------
def read_file(request:dict)->dict:
    # 1) 파서 열기 (청크를 만들지 않으므로 토크나이저가 필요 없음)
    binding = load_binding()
    options = {"ocr": {"enabled": True, "mode": "inline", "max_pages": request["max_ocr_pages"]},
               "log": {"level": "warn"}}
    parser = binding.DocParser(request["lib_path"], options)

    # 2) 판 확인
    version_text = parser.version()
    if version_numbers(version_text) < version_numbers(request["min_version"]):
        return {"ok": False, "code": CODE_PACKAGE, "msg": f'파서 판이 낮음: {version_text} (최소 {request["min_version"]})'}

    # 3) 파싱 (제목 = 확장자 뺀 파일 이름)
    title = os.path.splitext(os.path.basename(request["path"]))[0]
    try:
        # [bong][2026-12-31] SDP-003 개인정보 가리기 — 요청에 있을 때만 넘긴다
        privacy_option:dict = {}
        if "privacy" in request:
            privacy_option["privacy"] = request["privacy"]
        parsed = parser.parse(request["path"], title=title, markdown=True, **privacy_option)
    except binding.DocParseError as e:
        return {"ok": False, "code": e.code, "msg": e.msg}
    warnings = [str(warning) for warning in parsed.get("warnings") or []]   # 경고를 글자로
    return {"ok": True, "text": parsed.get("markdown") or "", "warnings": warnings}


#------------------------------------------------------------------
# 표준 입력의 요청 하나를 처리 (실행 파일로 묶은 프로그램은 이 함수를 바로 부른다)
#------------------------------------------------------------------
def main():
    # 결과를 보낼 통로를 따로 빼고, 라이브러리가 화면에 찍는 글은 버린다 => 결과 JSON 과 섞이지 않게
    result_channel = os.dup(1)
    null_device = os.open(os.devnull, os.O_WRONLY)
    os.dup2(null_device, 1)

    request = json.loads(sys.stdin.buffer.read().decode("utf-8"))
    try:
        result = read_file(request)
    except Exception as e:
        result = {"ok": False, "code": CODE_PACKAGE, "msg": f'{type(e).__name__}: {e}'}
    output = json.dumps(result, ensure_ascii=False).encode("utf-8", errors="replace")
    with os.fdopen(result_channel, "wb") as f:
        f.write(output)


if __name__ == "__main__":
    main()
