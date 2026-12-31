#----------------------------------------------------------------------
# 개인정보 가리기 채점 (SDP-003 SC-001 ~ SC-003)
#=> 정답지 항목마다 DOCX 를 하나 만들어 실제 명령(sdp)으로 --privacy 를 켜고 읽은 뒤, 결과 JSON 전체와 견준다
#    - 가려야 할 값이 결과 JSON 어디에라도 남았으면 놓침
#    - 남겨야 할 글이 본문에 없거나, 정답에 없는 자리가 가려졌으면 잘못 가림
# - 설치 : pip install python-docx
# - 실행 : python tools/privacy_check.py <정답지.json> <sdp 경로> [--show]
# - 정답지 : [{"id","group","text" 또는 "rows","mask_names":[],"mask_values":[],"keep":[]}]
# - 주의 : --show 는 틀린 항목을 화면에 찍는다. holdout 은 점수를 정한 뒤에만 쓴다
#----------------------------------------------------------------------
import collections
import glob
import json
import os
import re
import subprocess
import sys
import tempfile

import docx  # pip install python-docx

NAME_MARK = re.compile(r"[가-힣](?: *\*)+")           # 홍** · 홍 * *
VALUE_MARK = re.compile(r"\[[가-힣]+ 가림\]")          # [전화번호 가림]


# 이름 → 가린 모양 (홍길동 → 홍**, 홍 길 동 → 홍 * *)
def masked_name(name:str)->str:
    return name[0] + re.sub(r"[^ ]", "*", name[1:])


# 항목 하나 → DOCX
def make_docx(item:dict, path:str):
    document = docx.Document()
    if "rows" in item:
        table = document.add_table(rows=len(item["rows"]), cols=len(item["rows"][0]))
        for row_no, row in enumerate(item["rows"]):
            for col_no, cell in enumerate(row):
                table.cell(row_no, col_no).text = cell
    else:
        document.add_paragraph(item["text"])
    document.save(path)


# 결과 JSON 의 본문 글(표는 칸을 줄로)
def body(result:dict)->str:
    parts:list = []
    for block in result["blocks"]:
        if block.get("rows"):
            for row in block["rows"]:
                parts.extend(row)
        else:
            parts.append(block["text"])
    return "\n".join(parts)


def main(gold_path:str, sdp:str, is_show:bool):
    items = json.load(open(gold_path, encoding="utf-8"))
    total = collections.Counter(); groups:dict = {}
    with tempfile.TemporaryDirectory() as folder:
        # 1) 문서 만들기 → 2) 한 번에 읽기
        with open(os.path.join(folder, "list.txt"), "w", encoding="utf-8") as listing:
            for number, item in enumerate(items):
                path = os.path.join(folder, f"{number}.docx")
                make_docx(item=item, path=path)
                listing.write(path + "\n")
        subprocess.run([sdp, "dump", os.path.join(folder, "list.txt"), os.path.join(folder, "out"), "--no-ocr", "--privacy", "--chunk", "--chars"],
                       capture_output=True, check=True)
        # 3) 항목마다 채점
        for number, item in enumerate(items):
            result = json.load(open(glob.glob(os.path.join(folder, "out", f"{number:04}", "*.json"))[0], encoding="utf-8"))
            whole = json.dumps(result, ensure_ascii=False); text = body(result)
            score = groups.setdefault(item["group"], collections.Counter())
            # 실명
            wanted = collections.Counter(masked_name(name) for name in item["mask_names"])
            got = collections.Counter(NAME_MARK.findall(text))
            hit = sum((wanted & got).values())
            wrong_names = sum(got.values()) - hit
            # 번호 — 결과 JSON 전체에 원문이 남았는지
            left = [value for value in item["mask_values"] if value in whole]
            extra_values = max(0, len(VALUE_MARK.findall(text)) - len(item["mask_values"]))
            lost = [keep for keep in item["keep"] if keep not in text and re.sub(r"\s+", " ", keep) not in text]
            score.update({"항목": 1, "이름정답": sum(wanted.values()), "이름맞음": hit, "이름잘못": wrong_names, "번호정답": len(item["mask_values"]),
                          "번호남음": len(left), "번호잘못": extra_values, "보존실패": len(lost)})
            is_wrong = hit < sum(wanted.values()) or wrong_names or left or extra_values or lost
            if is_show and is_wrong:
                print(item["id"], item["group"], item.get("text", item.get("rows")), "\n    →", text.replace("\n", " ⏎ "), "| 남음", left, "| 보존실패", lost)
    for group, score in groups.items():
        total.update(score)
        print(f"{group:15}", dict(score))
    precision = total["이름맞음"] / max(1, total["이름맞음"] + total["이름잘못"])
    recall = total["이름맞음"] / max(1, total["이름정답"])
    print(f"*실명: 정밀도 {precision:.3f} · 재현율 {recall:.3f} (맞음 {total['이름맞음']} · 잘못 {total['이름잘못']} · 정답 {total['이름정답']})")
    print(f"*번호: 정답 {total['번호정답']} · 원문 남음 {total['번호남음']} · 잘못 가림 {total['번호잘못']} · 남겨야 할 글이 사라짐 {total['보존실패']}")


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit("사용법: privacy_check.py <정답지.json> <sdp 경로> [--show]")
    main(gold_path=sys.argv[1], sdp=sys.argv[2], is_show="--show" in sys.argv)
