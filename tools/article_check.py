#----------------------------------------------------------------------
# 조문 제목 확인 도구 (SDP-002)
# - 실행 : python tools/article_check.py <새 dump 폴더> <옛 dump 폴더> [--detail]
#          두 폴더는 같은 목록으로 만든 `sdp dump <목록> <폴더> --no-ocr` 결과
# - 재는 것 : 문서마다 (1) 결과가 바뀌었는지 (2) `제N조(제목)` 으로 시작하는 블록 수와 제목이 된 수
#            (3) 공백을 뺀 글이 옛 결과와 같은지
# - 주의 : --detail 은 제목 줄을 화면에 찍는다(공개 문서에만 쓴다)
#----------------------------------------------------------------------
import collections
import glob
import json
import os
import re
import sys

ARTICLE = re.compile(r"^\s*제\s*\d{1,3}\s*조(?:\s*의\s*\d{1,2})?\s*[(（][^()（）]{1,40}[)）]")
BODY_KINDS = ("heading", "paragraph", "list_item")  # 조문을 찾아볼 블록 종류


# 결과 폴더의 문서 하나 읽기
def load(folder:str, key:str)->dict:
    files = glob.glob(os.path.join(folder, key, "*.json"))
    return json.load(open(files[0], encoding="utf-8")) if files else {}


# 조문 머리 줄 수와 그중 제목 블록 수
def count_articles(doc:dict)->tuple:
    total = 0
    headings = 0
    for block in doc["blocks"]:
        if block["type"] not in BODY_KINDS:
            continue
        for line in block["text"].split("\n"):
            if ARTICLE.match(line):
                total += 1
                headings += block["type"] == "heading"
    return total, headings


# 공백을 뺀 문서 글
def ink(doc:dict)->str:
    if doc["raw_text"] is not None:
        return re.sub(r"\s+", "", doc["raw_text"])
    return re.sub(r"\s+", "", "".join(block["text"] for block in doc["blocks"] if not block.get("synthetic")))


def main(new_folder:str, old_folder:str, is_detail:bool):
    index = json.load(open(os.path.join(new_folder, "index.json"), encoding="utf-8"))
    changed = collections.Counter(); formats = collections.Counter()
    for key, entry in index.items():
        new_doc = load(new_folder, key); old_doc = load(old_folder, key)
        if not new_doc or not old_doc:
            if bool(new_doc) != bool(old_doc):
                print(key, "한쪽만 실패")
            continue
        extension = os.path.splitext(entry["path"])[1].lower()
        formats[extension] += 1
        if (new_doc["blocks"], new_doc["raw_text"], new_doc["format"], new_doc["warnings"]) == (old_doc["blocks"], old_doc["raw_text"], old_doc["format"], old_doc["warnings"]):
            continue
        changed[extension] += 1
        if extension == ".hwp" and old_doc["raw_text"] is not None:
            continue  # HWP 는 평문 → 블록이라 늘 바뀐다(hwp_check.py 로 본다)
        total, headings = count_articles(new_doc)
        _, old_headings = count_articles(old_doc)
        kinds = collections.Counter(block["type"] for block in new_doc["blocks"])
        old_kinds = collections.Counter(block["type"] for block in old_doc["blocks"])
        print(f"{key} {extension} 조문머리 {total} · 제목 {old_headings} → {headings} · 글같음 {ink(new_doc) == ink(old_doc)} · "
              f"전체 제목 {old_kinds['heading']} → {kinds['heading']} · 쪽번호 {old_kinds['page_number']} → {kinds['page_number']}")
        if is_detail:
            for block in new_doc["blocks"]:
                if block["type"] == "heading":
                    print("     ", block.get("level"), block["text"][:70])
    print(f"*바뀐 문서:{dict(changed)} / 전체 {dict(formats)}")


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit("사용법: article_check.py <새 dump 폴더> <옛 dump 폴더> [--detail]")
    main(new_folder=sys.argv[1], old_folder=sys.argv[2], is_detail="--detail" in sys.argv)
