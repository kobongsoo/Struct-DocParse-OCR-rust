#----------------------------------------------------------------------
# 규정 정답지로 DOCX 조문 제목 채점 (SDP-002 SC-002)
#=> 사람이 쪽 그림을 보고 적은 규정 PDF 제목 정답지는 있지만 HWPX · DOC 정답지는 없다. 그래서
#    1) 같은 규정 PDF 의 글을 꺼내 조 제목과 본문을 한 문단으로 붙이고, 모양(굵기 · 크기 · 제목 스타일)을 모두 뺀 DOCX 를 만든다
#    2) 새 판 · 옛 판으로 DOCX 를 읽어, 정답지 쪽에서 온 문단의 제목을 정답과 견준다
# - 설치 : pip install python-docx
# - 실행 : python tools/article_gold.py <정답 폴더> <PDF 폴더> <새 sdp> <옛 sdp>
# - 주의 : 문단 나누기는 PDF 파싱 결과를 쓴다 → 실제 DOCX 보다 조건이 좋을 수 있다(대신 재는 값)
#----------------------------------------------------------------------
import json
import os
import re
import subprocess
import sys
import tempfile
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

import docx  # pip install python-docx


# 한글 · 영문 · 숫자만 (공백 · 문장부호 무시)
def norm(text:str)->str:
    return re.sub(r"[^0-9a-z가-힣]", "", text.lower())


# sdp 로 문서 하나 읽기
def parse(sdp:str, path:str, out:str)->dict:
    subprocess.run([sdp, "parse", path, "--no-ocr", "--out", out], capture_output=True)
    return json.load(open(out, encoding="utf-8"))


#----------------------------------------------------------------------
# PDF 블록 → DOCX 문단들 (제목 표시는 버리고 글만)
# -out: pages:list = 문단마다 온 쪽 번호
#----------------------------------------------------------------------
def make_docx(blocks:list, path:str)->list:
    document = docx.Document()
    pages:list = []
    article = re.compile(r"^제\s*\d+\s*조")
    waiting = None  # 본문을 붙여야 할 조 제목
    for block in blocks:
        if block["type"] in ("header", "footer", "page_number", "table", "toc"):
            continue
        text = block["text"]
        if waiting is not None:
            title, page = waiting
            waiting = None
            is_body = block["type"] == "paragraph"
            document.add_paragraph(f"{title} {text}" if is_body else title)
            pages.append(page)
            if is_body:
                continue
        if block["type"] == "heading" and article.match(text):
            waiting = (text, block["page"])
            continue
        document.add_paragraph(text)
        pages.append(block["page"])
    if waiting is not None:
        document.add_paragraph(waiting[0])
        pages.append(waiting[1])
    document.save(path)
    return pages


#----------------------------------------------------------------------
# 결과 블록 → 쪽별 제목. 글이 보존되므로 글자 수를 맞춰 원래 문단(=쪽)을 찾는다
#----------------------------------------------------------------------
def headings_by_page(doc:dict, source:str, pages:list)->dict:
    ends:list = []
    total = 0
    for paragraph in docx.Document(source).paragraphs:
        total += len(re.sub(r"\s", "", paragraph.text))
        ends.append(total)
    result:dict = {}
    at = 0; index = 0
    for block in doc["blocks"]:
        while index < len(ends) - 1 and at >= ends[index]:
            index += 1
        if block["type"] == "heading":
            result.setdefault(pages[index], []).append((block["text"], block.get("level", 0)))
        at += len(re.sub(r"\s", "", block["text"]))
    return result


def main(gold_folder:str, pdf_folder:str, new_sdp:str, old_sdp:str):
    index = json.load(open(os.path.join(gold_folder, "index.json"), encoding="utf-8"))
    names = sorted({entry["doc"] for entry in index.values()})
    scores:dict = {}
    with tempfile.TemporaryDirectory() as folder:
        # 문서마다 : PDF 읽기 → DOCX 만들기 → 두 판으로 읽기
        def work(number:int)->tuple:
            name = names[number]
            pdf = parse(new_sdp, os.path.join(pdf_folder, name), os.path.join(folder, f"{number}.pdf.json"))
            source = os.path.join(folder, f"{number}.docx")
            pages = make_docx(pdf["blocks"], source)
            found:dict = {}
            for label, sdp in (("옛", old_sdp), ("새", new_sdp)):
                found[label] = headings_by_page(parse(sdp, source, os.path.join(folder, f"{number}.{label}.json")), source, pages)
            # 문단 · 줄 머리에 있는 글 — PDF 문단 묶기에서 앞 문단 가운데로 들어간 조문은 DOCX 에서 찾을 수 없다
            starts = [norm(line) for paragraph in docx.Document(source).paragraphs for line in paragraph.text.split("\n")]
            return name, (found, starts)
        with ThreadPoolExecutor(4) as pool:
            results = dict(pool.map(work, range(len(names))))
    for key, entry in index.items():
        gold = json.load(open(os.path.join(gold_folder, "gold", key + ".json"), encoding="utf-8"))["headings"]
        wanted = Counter(norm(item["text"]) for item in gold)
        levels = {norm(item["text"]): item["level"] for item in gold}
        # 조 · 장 · 부칙 · 별표처럼 글 규칙으로 알 수 있는 제목만 따로 센다(문서 제목 · 서식 제목은 모양이 있어야 안다)
        rule = re.compile(r"^제\s*\d+\s*(조(\s*의\s*\d+)?\s*[(（]|편|장|절|관)|^부\s*칙|^[\[【<〔]?\s*(별\s*표|별\s*지)")
        ruled = Counter(norm(item["text"]) for item in gold if rule.match(item["text"]))
        found, starts = results[entry["doc"]]
        reachable = Counter({text: count for text, count in ruled.items() if any(start.startswith(text) for start in starts)})
        for label in ("옛", "새"):
            got_list = found[label].get(entry["page"], [])
            got = Counter(norm(text) for text, _ in got_list)
            score = scores.setdefault((entry["split"], label), Counter())
            score["정답"] += sum(wanted.values()); score["찾음"] += sum(got.values())
            score["맞음"] += sum((wanted & got).values())
            score["규칙정답"] += sum(ruled.values()); score["규칙맞음"] += sum((ruled & got).values())
            score["머리정답"] += sum(reachable.values()); score["머리맞음"] += sum((reachable & got).values())
            for text, level in got_list:
                if norm(text) in levels:
                    score["수준비교"] += 1
                    score["수준맞음"] += level == levels[norm(text)]
    for (split, label), score in sorted(scores.items()):
        precision = score["맞음"] / max(1, score["찾음"]); recall = score["맞음"] / max(1, score["정답"])
        f1 = 2 * precision * recall / max(1e-9, precision + recall)
        print(f"{split:8} {label}판  정답 {score['정답']} 찾음 {score['찾음']} 맞음 {score['맞음']} · 정밀 {precision:.3f} 재현 {recall:.3f} F1 {f1:.3f} · "
              f"글 규칙 제목 {score['규칙맞음']}/{score['규칙정답']} (줄 머리에 있는 것 {score['머리맞음']}/{score['머리정답']}) · 수준 {score['수준맞음']}/{score['수준비교']}")


if __name__ == "__main__":
    if len(sys.argv) != 5:
        sys.exit("사용법: article_gold.py <정답 폴더> <PDF 폴더> <새 sdp> <옛 sdp>")
    main(*sys.argv[1:])
