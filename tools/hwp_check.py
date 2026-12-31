#----------------------------------------------------------------------
# HWP 구조 읽기 확인 도구 (SDP-001)
# - 설치 : pip install olefile
# - 실행 : python tools/hwp_check.py <새 dump 폴더> <0.7.0 dump 폴더> [--detail]
#          두 폴더는 같은 목록으로 만든 `sdp dump <목록> <폴더> --no-ocr` 결과
#          python tools/hwp_check.py --break <hwp 파일들…> --sdp <sdp 경로>   (일부러 깨뜨려 멈추는지)
# - 재는 것
#    1) 표 : 원본의 표 수 · 칸 수와, 원본의 칸 글이 결과의 표 칸에 그대로 있는지
#    2) 글 보존 : 0.7.0 평문의 한글 글자가 새 결과에 얼마나 남았는지
#    3) 미리보기 대조 : 한글이 저장하며 넣어 둔 PrvText 의 칸(`<글>`)이 결과의 표 칸에 있는지
#       => 우리 파서와 상관없이 만들어진 글이라 정답으로 쓸 수 있다(문서 앞 1천 자쯤만 있다)
# - 주의 : 문서 내용을 화면에 찍지 않는다(--detail 이면 다른 칸 몇 개만 찍는다)
#----------------------------------------------------------------------
import collections
import glob
import json
import os
import random
import re
import struct
import subprocess
import sys
import tempfile
import zlib

import olefile  # pip install olefile

HANGUL = re.compile(r"[가-힣]")


#----------------------------------------------------------------------
# 결과 폴더의 HWP 문서들 읽기
# -in : folder = 'work/new'
# -out: docs:dict = {번호: (원본 경로, 결과 JSON, 걸린 ms)}
#----------------------------------------------------------------------
def load_dump(folder:str)->dict:
    docs:dict = {}
    index = json.load(open(os.path.join(folder, "index.json"), encoding="utf-8"))
    for key, entry in index.items():
        is_hwp = entry["path"].lower().endswith(".hwp")
        if not is_hwp or entry["rc"] != 0:
            continue
        files = glob.glob(os.path.join(glob.escape(os.path.join(folder, key)), "*.json"))
        docs[key] = (entry["path"], json.load(open(files[0], encoding="utf-8")), entry["ms"])
    return docs


#----------------------------------------------------------------------
# 원본의 표 세기 (레코드 77 = 표 속성)
# -out: sizes:list = [(행 수, 열 수), …]
#----------------------------------------------------------------------
def raw_tables(path:str)->list:
    sizes:list = []
    ole = olefile.OleFileIO(path)
    flags = struct.unpack("<I", ole.openstream("FileHeader").read()[36:40])[0]
    for entry in ole.listdir():
        if entry[0] != "BodyText":
            continue
        data = ole.openstream(entry).read()
        if flags & 1:
            data = zlib.decompress(data, -15)
        at = 0
        while at + 4 <= len(data):
            head = struct.unpack("<I", data[at:at + 4])[0]
            at += 4
            size = head >> 20
            if size == 0xFFF:
                size = struct.unpack("<I", data[at:at + 4])[0]
                at += 4
            if head & 0x3FF == 77:
                sizes.append(struct.unpack("<HH", data[at + 4:at + 8]))
            at += size
    ole.close()
    return sizes


# 글 비교용 — 공백과 표 구분 글자를 뺀다
def squash(text:str)->str:
    return re.sub(r"[\s|｜\x00-\x1f]+", "", text)


# 결과 문서의 모든 글(평문이든 블록이든)
def all_text(doc:dict)->str:
    if doc["raw_text"] is not None:
        return doc["raw_text"]
    return "\n".join(block["text"] for block in doc["blocks"])


#----------------------------------------------------------------------
# 미리보기 글의 칸 → 결과 표 칸 대조
#=> 칸이 하나뿐인 표는 문단으로 내므로 이어 붙인 문단 글에서도 찾고, 미리보기 끝에서 잘린 칸은 앞부분만 견준다
# -out: (미리보기 칸 수, 맞은 수, 없는 칸 글 목록)
#----------------------------------------------------------------------
def preview_cells(path:str, doc:dict)->tuple:
    ole = olefile.OleFileIO(path)
    if not ole.exists("PrvText"):
        ole.close()
        return 0, 0, []
    preview = ole.openstream("PrvText").read().decode("utf-16-le", "ignore")
    ole.close()
    # 결과 칸 글 모으기 — 한 칸짜리 표는 문단이 되므로 문단도 넣는다
    cells = collections.Counter()
    for block in doc["blocks"]:
        for row in block.get("rows") or [[block["text"]]]:
            for cell in row:
                cells[squash(cell)] += 1
    # 표가 아닌 블록 글을 이어 붙인 것 — 한 칸짜리 표의 글이 여기에 이어져 있다
    flowing = squash("\n".join(block["text"] for block in doc["blocks"] if block["type"] != "table"))
    # 미리보기 맨 끝 칸은 글자 수 제한으로 잘려 있을 수 있다
    tail = squash(preview.rstrip("\x00\r\n").rsplit("<", 1)[-1].rstrip(">"))
    missing:list = []
    total = 0
    # 한 줄(\r\n)이 표의 한 행, 칸은 <…>. 칸 안에 줄바꿈이 있거나 끝에서 잘린 칸은 뺀다
    for line in preview.split("\r\n"):
        if not re.fullmatch(r"(?:<[^<>]*>)+", line):
            continue
        for text in re.findall(r"<([^<>]*)>", line):
            wanted = squash(text)
            if not wanted:
                continue
            total += 1
            is_cell = cells[wanted] > 0
            is_flowing = len(wanted) >= 2 and wanted in flowing
            is_cut_tail = wanted == tail and any(cell.startswith(wanted) for cell in cells)
            if not (is_cell or is_flowing or is_cut_tail):
                missing.append(text)
    return total, total - len(missing), missing


#----------------------------------------------------------------------
# 일부러 깨뜨린 파일로 멈춤 · 비정상 종료 확인 (SC-006)
#=> 압축된 본문을 풀어 레코드 머리 · 칸 주소를 바꾼 뒤 다시 압축해 넣거나, 파일을 자르거나 바이트를 뒤집는다
# -in : files = HWP 파일들 / sdp = 실행 파일 / count = 만들 수
#----------------------------------------------------------------------
def break_test(files:list, sdp:str, count:int=100)->int:
    random.seed(20261231)
    bad = 0
    kinds = collections.Counter()
    with tempfile.TemporaryDirectory() as folder:
        paths:list = []
        for number in range(count):
            source = files[number % len(files)]
            data = bytearray(open(source, "rb").read())
            target = os.path.join(folder, f"{number:03d}.hwp")
            way = number % 4
            if way == 0:      # 뒤를 자름
                data = data[:random.randrange(600, len(data))]
            elif way == 1:    # 아무 바이트나 바꿈
                for _ in range(30):
                    data[random.randrange(512, len(data))] = random.randrange(256)
            open(target, "wb").write(data)
            if way >= 2:      # 본문을 풀어 레코드를 망가뜨리고 같은 크기로 되돌림
                damage_section(target, way)
            paths.append(target)
        list_path = os.path.join(folder, "list.txt")
        open(list_path, "w").write("\n".join(paths))
        out = os.path.join(folder, "out")
        run = subprocess.run([sdp, "dump", list_path, out, "--no-ocr", "--chunk", "--chars"], capture_output=True, text=True, timeout=300)
        if run.returncode != 0:
            print("[error] 비정상 종료", run.returncode, run.stderr[-300:])
            bad += 1
        else:
            index = json.load(open(os.path.join(out, "index.json"), encoding="utf-8"))
            for key, entry in index.items():
                if entry["rc"] != 0:
                    kinds["오류로 끝남"] += 1
                    continue
                doc = json.load(open(glob.glob(os.path.join(out, key, "*.json"))[0], encoding="utf-8"))
                kinds[doc["format"] + (" (경고)" if doc["warnings"] else "")] += 1
            slowest = max(entry["ms"] for entry in index.values())
            print(f"*깨진 파일:{len(index)}개 {dict(kinds)} · 가장 느린 것 {slowest:.0f}ms")
    return bad


# 본문 구역의 레코드를 망가뜨려 같은 스트림 크기로 되쓴다(way 2 = 칸 주소 · 크기, 3 = 레코드 머리)
def damage_section(path:str, way:int):
    ole = olefile.OleFileIO(path, write_mode=True)
    raw = ole.openstream("BodyText/Section0").read()
    try:
        data = bytearray(zlib.decompress(raw, -15))
    except zlib.error:
        ole.close()
        return
    for _ in range(40):
        at = random.randrange(0, len(data) - 4)
        if way == 2:
            data[at] = random.choice([0, 1, 255, 127])
        else:
            data[at:at + 4] = struct.pack("<I", random.getrandbits(32))
    # 다시 압축한 것이 원래 자리보다 길면 본문 뒤를 조금씩 잘라 맞춘다(그래야 망가뜨린 레코드까지 읽힌다)
    packed = b""
    while True:
        packer = zlib.compressobj(9, zlib.DEFLATED, -15)
        packed = packer.compress(bytes(data)) + packer.flush()
        if len(packed) <= len(raw):
            break
        data = data[:int(len(data) * 0.95)]
    # 짧으면 0 으로 채운다(압축 끝 뒤라 무시된다)
    packed = packed.ljust(len(raw), b"\0")
    ole.write_stream("BodyText/Section0", packed)
    ole.close()


#----------------------------------------------------------------------
# 결과 폴더 둘을 견줘 표로 찍는다
#----------------------------------------------------------------------
def compare(new_folder:str, old_folder:str, is_detail:bool):
    new_docs = load_dump(new_folder)
    old_docs = load_dump(old_folder)
    total = collections.Counter()
    times:dict = {"새": [], "옛": []}
    print("번호  형식  원본표 한칸 결과표 풀지못함 | 한글(옛) 빠짐 | 미리보기칸 맞음 | 머리말 제목 목록")
    for key, (path, doc, ms) in new_docs.items():
        old_doc = old_docs[key][1]
        sizes = raw_tables(path)
        singles = sum(1 for rows, cols in sizes if rows * cols == 1)
        kinds = collections.Counter(block["type"] for block in doc["blocks"])
        broken = sum(1 for warning in doc["warnings"] if "칸 주소" in warning)
        # 글자마다 센 수를 빼서 빠진 한글을 센다
        old_letters = collections.Counter(HANGUL.findall(all_text(old_doc)))
        new_letters = collections.Counter(HANGUL.findall(all_text(doc)))
        lost = sum((old_letters - new_letters).values())
        cells, hit, missing = preview_cells(path, doc)
        print(f"{key}  {doc['format']:6} {len(sizes):4} {singles:4} {kinds['table']:5} {broken:5} | {sum(old_letters.values()):7} {lost:4} | "
              f"{cells:5} {hit:5} | {kinds['header'] + kinds['footer']:4} {kinds['heading']:4} {kinds['list_item']:4}")
        if is_detail:
            for text in missing[:5]:
                print("      없는 칸:", repr(text[:60]))
            for warning in doc["warnings"]:
                print("      경고:", warning)
        total.update(tables=len(sizes), singles=singles, out=kinds["table"], broken=broken,
                     letters=sum(old_letters.values()), lost=lost, cells=cells, hit=hit)
        times["새"].append(ms)
        times["옛"].append(old_docs[key][2])
    print("=" * 80)
    print(f"*문서:{len(new_docs)}개 · 표 {total['tables']}개(한 칸 {total['singles']}) → table 블록 {total['out']}개 · 격자를 풀지 못한 표 {total['broken']}개")
    print(f"*글 보존:{100 * (1 - total['lost'] / max(1, total['letters'])):.3f}% (한글 {total['letters']}자 중 {total['lost']}자 빠짐)")
    print(f"*미리보기 칸:{total['hit']}/{total['cells']}")
    for name, values in times.items():
        ordered = sorted(values)
        print(f"*시간({name}):중앙 {ordered[len(ordered) // 2]:.1f}ms · p90 {ordered[int(len(ordered) * 0.9)]:.1f}ms · 합계 {sum(ordered):.0f}ms")


if __name__ == "__main__":
    arguments = sys.argv[1:]
    if arguments and arguments[0] == "--break":
        sdp_at = arguments.index("--sdp")
        sys.exit(break_test(files=arguments[1:sdp_at], sdp=arguments[sdp_at + 1]))
    if len(arguments) < 2:
        sys.exit("사용법: hwp_check.py <새 dump 폴더> <0.7.0 dump 폴더> [--detail]")
    compare(new_folder=arguments[0], old_folder=arguments[1], is_detail="--detail" in arguments)
