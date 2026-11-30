# -*- coding: utf-8 -*-
#------------------------------------------------------------------
# 문서 파싱 결과 MD 출력 ↔ text 출력 비교 시험 (0.5.0~)
#=> 같은 문서를 한 번만 파싱(OCR 포함)하고, 그 결과로 두 가지 모양을 나란히 만든다.
#    A. 추출 글   : text = 블록 글을 이은 평문(full_text) / md = parse(markdown=True) 의 "markdown"
#    B. 청크 글   : text = chunk.format "text"(기본)  / md = chunk.format "md"
#   문서마다 결과 파일을 남기고, 글자 수 · 청크 수 · MD 문법 수를 report.md 표로 정리한다.
#   덤으로 "옵션을 안 주면 0.4.0 과 같다"(markdown 키 없음 · 기본 청크 = text 청크)도 확인한다.
#
#   python scripts/compare_md_text.py [문서|폴더 ...] [--out <폴더>] [--no-ocr] [--tokens N]
#     문서를 안 주면 tests/samples 전부 · 결과 폴더 기본 work/md_vs_text
#     SDP_LIB       = 라이브러리 경로(없으면 target/release → 묶음 lib/)
#     SDP_TOKENIZER = tokenizer.json 경로(없으면 글자 수(chars)로 청킹)
#------------------------------------------------------------------
import argparse
import json
import os
import re
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, ".."))
# 바인딩(bindings/python/struct_docparse.py)을 불러올 수 있게 경로를 더한다
sys.path.insert(0, os.path.join(ROOT, "bindings", "python"))
from struct_docparse import DocParser, DocParseError  # noqa: E402

LIB = "struct_docparse.dll" if os.name == "nt" else "libstruct_docparse.so"
# 파싱할 수 있는 확장자 — 폴더를 줄 때 이것만 고른다
EXTS = {".pdf", ".docx", ".pptx", ".xlsx", ".hwp", ".hwpx", ".ppt", ".xls", ".doc",
        ".txt", ".md", ".html", ".htm", ".png", ".jpg", ".jpeg", ".tif", ".tiff", ".bmp", ".ipynb"}


#------------------------------------------------------------------
# 라이브러리 경로 찾기
#=> SDP_LIB 환경변수 → 저장소 빌드 결과(target/release) → 배포 묶음(lib/) 순서로 찾는다.
#
# -in: 없음
#
# -out: path = 라이브러리 파일 절대 경로
# -out: error = 못 찾으면 SystemExit
#------------------------------------------------------------------
def find_lib():
    cands = [os.environ.get("SDP_LIB", ""),
             os.path.join(ROOT, "target", "release", LIB),
             os.path.join(ROOT, "lib", LIB)]
    for c in cands:
        if c and os.path.isfile(c):
            return os.path.abspath(c)
    raise SystemExit("라이브러리를 찾지 못했습니다 — SDP_LIB 에 %s 경로를 주세요" % LIB)


#------------------------------------------------------------------
# 시험할 문서 목록 만들기
#=> 파일은 그대로, 폴더는 안의 파싱 가능한 파일(EXTS)을 이름 순으로 펼친다.
#
# -in: targets = 파일 · 폴더 경로 목록(비면 tests/samples)
#
# -out: paths = 문서 절대 경로 목록
# -out: error = 없는 경로는 경고만 찍고 건너뜀
#------------------------------------------------------------------
def collect(targets):
    if not targets:
        targets = [os.path.join(ROOT, "tests", "samples")]
    out = []
    for t in targets:
        if os.path.isdir(t):
            for n in sorted(os.listdir(t)):
                if os.path.splitext(n)[1].lower() in EXTS:
                    out.append(os.path.abspath(os.path.join(t, n)))
        elif os.path.isfile(t):
            out.append(os.path.abspath(t))
        else:
            print("  [건너뜀] 없는 경로: %s" % t)
    return out


#------------------------------------------------------------------
# MD 글에서 문법 요소 세기
#=> MD 모양이 실제로 살아 있는지 숫자로 보려고 제목 · 목록 · 표 줄 · 인용 줄을 센다.
#
# -in: s = MD 글
#
# -out: dict = {"제목", "목록", "표줄", "인용"} 개수
# -out: error = 예외 없음
#------------------------------------------------------------------
def md_marks(s):
    lines = s.splitlines()
    return {
        "제목": sum(1 for l in lines if re.match(r"^#{1,6} ", l)),
        "목록": sum(1 for l in lines if re.match(r"^\s*(- |\d+[.)] )", l)),
        "표줄": sum(1 for l in lines if l.startswith("|")),
        "인용": sum(1 for l in lines if l.startswith("> ")),
    }


#------------------------------------------------------------------
# parse 결과 → 문서 전체 text 글 (라이브러리 Document::full_text 와 같은 규칙)
#=> sdp_extract_text 는 OCR 을 하지 않아 스캔 · 그림 문서가 비므로, 같은 parse 결과에서 만든다.
#    1) raw_text 가 있으면(평문 형식 · 폴백) 그것 그대로
#    2) 없으면 빈 글 · 합성 제목("슬라이드 3" 등)을 뺀 블록 글을 줄바꿈으로 잇는다
#
# -in: doc = parse() 결과 사전
#
# -out: s = 문서 전체 평문
# -out: error = 예외 없음
#------------------------------------------------------------------
def full_text(doc):
    if doc.get("raw_text"):
        return doc["raw_text"]
    return "\n".join(b["text"] for b in doc.get("blocks", []) if b.get("text") and not b.get("synthetic"))


#------------------------------------------------------------------
# 청크 목록 요약
#=> 청크 수 · 평균 · 최대 글자 수를 낸다(크기 비교용).
#
# -in: chunks = 청크 사전 목록(각각 "text" 키)
#
# -out: (개수, 평균 글자, 최대 글자)
# -out: error = 예외 없음 (빈 목록이면 0, 0, 0)
#------------------------------------------------------------------
def chunk_stats(chunks):
    lens = [len(c.get("text", "")) for c in chunks]
    if not lens:
        return 0, 0, 0
    return len(lens), round(sum(lens) / len(lens)), max(lens)


#------------------------------------------------------------------
# 글을 파일로 쓰기 (UTF-8, 줄바꿈 \n 그대로)
#
# -in: path = 파일 경로 / s = 글
#
# -out: 없음
# -out: error = 쓰기 실패 시 OSError 전파
#------------------------------------------------------------------
def write(path, s):
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(s)


#------------------------------------------------------------------
# 청크 두 모양을 나란히 보는 글 만들기
#=> 같은 순번의 text 청크와 md 청크를 위아래로 붙여 눈으로 비교하게 한다.
#
# -in: name = 문서 이름 / ct = text 청크 목록 / cm = md 청크 목록
#
# -out: s = 비교용 MD 글
# -out: error = 예외 없음
#------------------------------------------------------------------
def side_by_side(name, ct, cm):
    out = ["# %s — 청크 text ↔ md\n\n" % name,
           "text %d개 · md %d개\n" % (len(ct), len(cm))]
    for i in range(max(len(ct), len(cm))):
        a = ct[i]["text"] if i < len(ct) else "(없음)"
        b = cm[i]["text"] if i < len(cm) else "(없음)"
        out.append("\n## 청크 %d\n\n### text (%d자)\n\n````text\n%s\n````\n\n### md (%d자)\n\n````markdown\n%s\n````\n"
                   % (i + 1, len(a), a, len(b), b))
    return "".join(out)


#------------------------------------------------------------------
# 문서 하나 비교
#=> 1) parse(markdown=True) 로 블록 + 문서 MD 를 한 번에 받는다(OCR 은 여기서 한 번만)
#    2) 같은 parse 결과에서 평문(text 추출)을 만든다(full_text 규칙)
#    3) 받은 parse 결과를 sdp_chunk 로 text · md · 기본(옵션 없음) 세 번 자른다
#    4) 파일을 남기고 요약 줄을 돌려준다
#
# -in: p    = DocParser
# -in: path = 문서 경로
# -in: out  = 결과 폴더
# -in: ocr  = False 면 이번 호출 OCR 끔, None 이면 열 때 설정대로
#
# -out: row = 요약 사전(실패면 {"name", "error"})
# -out: error = DocParseError 는 잡아서 row["error"] 로
#------------------------------------------------------------------
def compare_one(p, path, out, ocr):
    name = os.path.basename(path)
    base = os.path.join(out, name)
    t0 = time.time()
    try:
        doc = p.parse(path, ocr=ocr, markdown=True)
        # text 추출 — 같은 parse 결과에서(OCR 글 포함, 파싱 차이 없음)
        plain = full_text(doc)
        # 같은 parse 결과를 모양만 바꿔 다시 자른다 — 파싱 차이가 끼어들지 않게
        ct = p.chunk(doc, {"format": "text"})["chunks"]
        cm = p.chunk(doc, {"format": "md"})["chunks"]
        cd = p.chunk(doc)["chunks"]
        # 옵션을 안 준 parse 에는 markdown 키가 없어야 한다(0.4.0 과 같음)
        plain_parse = p.parse(path, ocr=ocr)
    except DocParseError as e:
        return {"name": name, "error": "%d %s" % (e.code, e.msg)}
    md = doc.get("markdown", "")
    write(base + ".text.txt", plain)
    write(base + ".md", md)
    write(base + ".chunks.compare.md", side_by_side(name, ct, cm))
    # 줄바꿈을 \n 으로 고정 — Windows · Linux 결과를 바이트 단위로 비교할 수 있게
    with open(base + ".chunks.json", "w", encoding="utf-8", newline="\n") as f:
        json.dump({"text": ct, "md": cm}, f, ensure_ascii=False, indent=1)
    nt, at, mt = chunk_stats(ct)
    nm, am, mm = chunk_stats(cm)
    return {
        "name": name, "format": doc.get("format"), "blocks": len(doc.get("blocks", [])),
        "text_chars": len(plain), "md_chars": len(md),
        "ct": (nt, at, mt), "cm": (nm, am, mm),
        "marks": md_marks(md),
        # 기본 청크가 text 청크와 글자 하나까지 같은지(지문 hash 로)
        "default_same": [c.get("hash") for c in cd] == [c.get("hash") for c in ct],
        "no_md_key": "markdown" not in plain_parse,
        "sec": round(time.time() - t0, 1),
    }


#------------------------------------------------------------------
# 요약 표(report.md) 만들기
#=> 문서마다 한 줄: 추출 글자 수 · 청크 수/평균/최대 · MD 문법 수 · 기본값 확인.
#
# -in: rows = compare_one 결과 목록 / meta = 머리말 정보 사전
#
# -out: s = report.md 글
# -out: error = 예외 없음
#------------------------------------------------------------------
def report(rows, meta):
    L = ["# MD 출력 ↔ text 출력 비교\n",
         "- 날짜: %s · 라이브러리: %s (%s)" % (meta["date"], meta["version"], meta["lib"]),
         "- 청크 단위: %s · OS: %s\n" % (meta["unit"], meta["os"]),
         "## A. 추출 글 (full_text ↔ markdown)\n",
         "| 문서 | 형식 | 블록 | text 글자 | md 글자 | md/text | 제목 | 목록 | 표줄 | 인용 |",
         "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|"]
    for r in rows:
        if "error" in r:
            L.append("| %s | 실패 | | | | | | | | |" % r["name"])
            continue
        ratio = "%.2f" % (r["md_chars"] / r["text_chars"]) if r["text_chars"] else "-"
        m = r["marks"]
        L.append("| %s | %s | %d | %d | %d | %s | %d | %d | %d | %d |" % (
            r["name"], r["format"], r["blocks"], r["text_chars"], r["md_chars"], ratio,
            m["제목"], m["목록"], m["표줄"], m["인용"]))
    L += ["\n## B. 청크 글 (chunk.format text ↔ md)\n",
          "| 문서 | text 개수 | text 평균 | text 최대 | md 개수 | md 평균 | md 최대 | 기본=text | markdown 키 없음 | 걸린 초 |",
          "|---|---:|---:|---:|---:|---:|---:|:-:|:-:|---:|"]
    for r in rows:
        if "error" in r:
            L.append("| %s | 실패: %s | | | | | | | | |" % (r["name"], r["error"].replace("|", "｜")))
            continue
        ok = lambda b: "O" if b else "**X**"  # noqa: E731 — 표에 쓸 O/X
        L.append("| %s | %d | %d | %d | %d | %d | %d | %s | %s | %s |" % (
            (r["name"],) + r["ct"] + r["cm"] + (ok(r["default_same"]), ok(r["no_md_key"]), r["sec"])))
    L += ["\n문서마다 남긴 파일: `<이름>.text.txt` (평문) · `<이름>.md` (문서 MD) · "
          "`<이름>.chunks.compare.md` (청크 나란히) · `<이름>.chunks.json`\n"]
    return "\n".join(L)


#------------------------------------------------------------------
# 진입점
#=> 1) 인자 읽기 · 라이브러리 찾기 · 결과 폴더 만들기
#    2) OCR 캐시를 결과 폴더 안에 두고 열기(두 번째 읽기는 캐시에서)
#    3) 문서마다 compare_one → 화면 한 줄 + report.md
#
# -in: 없음 (명령줄 인자)
#
# -out: 종료 코드 = 0 전부 성공 · 1 실패 문서 있음 또는 기본값 확인 실패
# -out: error = 라이브러리를 못 찾으면 SystemExit
#------------------------------------------------------------------
def main():
    ap = argparse.ArgumentParser(description="MD 출력 ↔ text 출력 비교")
    ap.add_argument("targets", nargs="*", help="문서 · 폴더(없으면 tests/samples)")
    ap.add_argument("--out", default=os.path.join(ROOT, "work", "md_vs_text"), help="결과 폴더")
    ap.add_argument("--no-ocr", action="store_true", help="OCR 끔(빠르게)")
    ap.add_argument("--tokens", type=int, default=None, help="청크 크기(없으면 라이브러리 기본값 128)")
    a = ap.parse_args()

    lib = find_lib()
    os.makedirs(a.out, exist_ok=True)
    tok = os.environ.get("SDP_TOKENIZER", "")
    # 토크나이저가 있으면 토큰으로, 없으면 글자 수로 잰다
    chunk = {"tokenizer": tok} if tok and os.path.isfile(tok) else {"unit": "chars"}
    # 크기를 주면 두 모양 모두 같은 크기로 자른다(md 는 # · - · |---| 까지 세므로 조금 더 잘게 나뉠 수 있다)
    if a.tokens:
        chunk["tokens"] = a.tokens
        # 라이브러리는 hard_max(기본 510) < tokens 를 거절하므로 함께 올린다
        if a.tokens > 510:
            chunk["hard_max"] = a.tokens
    opts = {"ocr": {"cache_dir": os.path.join(a.out, "ocr_cache")}, "chunk": chunk}
    paths = collect(a.targets)
    if not paths:
        raise SystemExit("시험할 문서가 없습니다")

    rows = []
    with DocParser(lib, opts) as p:
        ver = p.version()
        print("라이브러리 %s · %s · 청크 단위 %s · 문서 %d개 → %s"
              % (ver, lib, "토큰" if "tokenizer" in chunk else "글자", len(paths), a.out))
        for path in paths:
            r = compare_one(p, path, a.out, False if a.no_ocr else None)
            rows.append(r)
            if "error" in r:
                print("  [실패] %s : %s" % (r["name"], r["error"]))
            else:
                print("  %-22s text %6d자 / md %6d자 · 청크 text %3d / md %3d · 기본=text %s · %ss"
                      % (r["name"], r["text_chars"], r["md_chars"], r["ct"][0], r["cm"][0],
                         "O" if r["default_same"] else "X", r["sec"]))

    meta = {"date": time.strftime("%Y-%m-%d %H:%M"), "version": ver, "lib": os.path.basename(lib),
            "unit": ("토큰(%s)" % os.path.basename(tok) if "tokenizer" in chunk else "글자(chars)")
                    + (" · 크기 %d" % a.tokens if a.tokens else " · 크기 기본값"),
            "os": sys.platform}
    rp = os.path.join(a.out, "report.md")
    write(rp, report(rows, meta))
    print("요약: %s" % rp)
    bad = [r for r in rows if "error" in r or not r["default_same"] or not r["no_md_key"]]
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
