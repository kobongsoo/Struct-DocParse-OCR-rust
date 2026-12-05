//------------------------------------------------------------------
// pdfium.dll 직접 호출 (pypdfium2 대체)
//=> Python 판은 pypdfium2 의 PdfTextPage.get_text_range() 로 쪽 글자를 읽는다. 같은 글자가
//   나오도록 같은 pdfium API(FPDFText_GetText + 앞뒤 '제외 글자' 보정)를 그대로 부른다.
//   DLL 은 exe 옆 pdfium.dll(파이썬 배포본 pypdfium2_raw 의 것과 같은 파일)을 쓴다.
//   pdfium 은 스레드 안전하지 않으므로 전역 잠금 하나로 모든 호출을 줄 세운다.
//------------------------------------------------------------------

use std::ffi::c_void;
use std::os::raw::c_ulong;
use std::sync::{Mutex, OnceLock};

use libloading::{Library, Symbol};

type Doc = *mut c_void;
type Page = *mut c_void;
type TextPage = *mut c_void;

// 쓰는 함수 묶음 — 적재 때 한 번에 찾아 둔다
struct Api {
    _lib: Library,
    load_mem: unsafe extern "C" fn(*const c_void, usize, *const i8) -> Doc,
    close_doc: unsafe extern "C" fn(Doc),
    page_count: unsafe extern "C" fn(Doc) -> i32,
    load_page: unsafe extern "C" fn(Doc, i32) -> Page,
    close_page: unsafe extern "C" fn(Page),
    text_load: unsafe extern "C" fn(Page) -> TextPage,
    text_close: unsafe extern "C" fn(TextPage),
    count_chars: unsafe extern "C" fn(TextPage) -> i32,
    get_text: unsafe extern "C" fn(TextPage, i32, i32, *mut u16) -> i32,
    text_index_from_char: unsafe extern "C" fn(TextPage, i32) -> i32,
    font_size: unsafe extern "C" fn(TextPage, i32) -> f64,
    // 메타데이터 · 책갈피 · 오류 코드 (meta::extract 의 pdf_meta 용)
    get_meta_text: unsafe extern "C" fn(Doc, *const i8, *mut c_void, u32) -> u32,
    bm_first_child: unsafe extern "C" fn(Doc, *mut c_void) -> *mut c_void,
    bm_next_sibling: unsafe extern "C" fn(Doc, *mut c_void) -> *mut c_void,
    last_error: unsafe extern "C" fn() -> u32,
    // 표 검출(docmodel::pdftable) 용 — 경로 객체 · 글자 위치
    page_count_objects: unsafe extern "C" fn(Page) -> i32,
    page_get_object: unsafe extern "C" fn(Page, i32) -> *mut c_void,
    obj_get_type: unsafe extern "C" fn(*mut c_void) -> i32,
    obj_get_bounds: unsafe extern "C" fn(*mut c_void, *mut f32, *mut f32, *mut f32, *mut f32) -> i32,
    form_count_objects: unsafe extern "C" fn(*mut c_void) -> i32,
    form_get_object: unsafe extern "C" fn(*mut c_void, u32) -> *mut c_void,
    get_unicode: unsafe extern "C" fn(TextPage, i32) -> u32,
    get_char_box: unsafe extern "C" fn(TextPage, i32, *mut f64, *mut f64, *mut f64, *mut f64) -> i32,
    get_char_origin: unsafe extern "C" fn(TextPage, i32, *mut f64, *mut f64) -> i32,
    is_generated: unsafe extern "C" fn(TextPage, i32) -> i32, // [bong][2026-12-02] pdfium 이 만든 글자인지(1=만듦, 0=실제, -1=오류)
    // [bong][2026-12-02] 제목 판정 v2 — 글꼴 굵기 · 이름 · 표시, 책갈피 제목 · 쪽
    font_weight: unsafe extern "C" fn(TextPage, i32) -> i32,                                // 100~900, 모르면 -1
    font_info: unsafe extern "C" fn(TextPage, i32, *mut c_void, c_ulong, *mut i32) -> c_ulong, // 이름(UTF-8) + 표시(flags)
    bm_get_title: unsafe extern "C" fn(*mut c_void, *mut c_void, c_ulong) -> c_ulong,       // 책갈피 제목(UTF-16LE)
    bm_get_dest: unsafe extern "C" fn(Doc, *mut c_void) -> *mut c_void,                    // 책갈피 목적지
    dest_page_index: unsafe extern "C" fn(Doc, *mut c_void) -> i32,                         // 목적지 쪽(0부터, 모르면 -1)
    // [bong][2026-12-02] 태그 PDF 제목 표시(/H1~/H6) — 글자 → 글 객체 → 표시 이름
    text_get_object: unsafe extern "C" fn(TextPage, i32) -> *mut c_void,                      // 글자가 속한 글 객체(없으면 null)
    obj_count_marks: unsafe extern "C" fn(*mut c_void) -> i32,                                // 객체의 표시(marked content) 수
    obj_get_mark: unsafe extern "C" fn(*mut c_void, c_ulong) -> *mut c_void,                  // 표시 하나
    mark_get_name: unsafe extern "C" fn(*mut c_void, *mut c_void, c_ulong, *mut c_ulong) -> i32, // 표시 이름(UTF-16LE)
    // [bong][2026-12-05] 보이지 않는 흰 채움 사각형 거르기 — 경로 그리기 방식 · 채움 색
    path_get_draw_mode: unsafe extern "C" fn(*mut c_void, *mut i32, *mut i32) -> i32,          // (채움 방식 0=없음, 테두리 여부)
    obj_get_fill_color: unsafe extern "C" fn(*mut c_void, *mut u32, *mut u32, *mut u32, *mut u32) -> i32, // 채움 RGBA
    // OCR(스캔 쪽 판정 · 쪽 그리기) 용
    page_width: unsafe extern "C" fn(Page) -> f32,
    page_height: unsafe extern "C" fn(Page) -> f32,
    page_rotation: unsafe extern "C" fn(Page) -> i32,
    image_px_size: unsafe extern "C" fn(*mut c_void, *mut u32, *mut u32) -> i32,
    bitmap_create_ex: unsafe extern "C" fn(i32, i32, i32, *mut c_void, i32) -> *mut c_void,
    bitmap_fill_rect: unsafe extern "C" fn(*mut c_void, i32, i32, i32, i32, u32) -> i32,
    bitmap_buffer: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    bitmap_stride: unsafe extern "C" fn(*mut c_void) -> i32,
    bitmap_destroy: unsafe extern "C" fn(*mut c_void),
    render_page_bitmap: unsafe extern "C" fn(*mut c_void, Page, i32, i32, i32, i32, i32, i32),
    page_to_device: unsafe extern "C" fn(Page, i32, i32, i32, i32, i32, f64, f64, *mut i32, *mut i32) -> i32,
    // 본문 밖 글(extra_text) 용 — 주석 · 서식 칸 (본문밖글읽기 설계서 6-1)
    annot_count: unsafe extern "C" fn(Page) -> i32,
    annot_get: unsafe extern "C" fn(Page, i32) -> *mut c_void,
    annot_close: unsafe extern "C" fn(*mut c_void),
    annot_subtype: unsafe extern "C" fn(*mut c_void) -> i32,
    annot_flags: unsafe extern "C" fn(*mut c_void) -> i32,
    annot_string: unsafe extern "C" fn(*mut c_void, *const i8, *mut u16, c_ulong) -> c_ulong,
    annot_rect: unsafe extern "C" fn(*mut c_void, *mut RectF) -> i32,
    form_init: unsafe extern "C" fn(Doc, *mut c_void) -> *mut c_void,
    form_exit: unsafe extern "C" fn(*mut c_void),
    field_type: unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32,
    field_value: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut u16, c_ulong) -> c_ulong,
    field_name: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut u16, c_ulong) -> c_ulong,
}

// FS_RECTF — pdfium 주석 사각형(쪽 좌표, 아래가 0)
#[repr(C)]
#[derive(Default)]
struct RectF {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

// 주석 종류 번호 (fpdf_annot.h FPDF_ANNOT_*)
const ANNOT_FREETEXT: i32 = 3;
const ANNOT_WIDGET: i32 = 20;
// 주석 표시 깃발 — Hidden(1<<1) · NoView(1<<5) 이면 화면 · 그림에 그려지지 않는다
const ANNOT_FLAG_HIDDEN: i32 = 1 << 1;
const ANNOT_FLAG_NOVIEW: i32 = 1 << 5;
// 서식 칸 종류 (fpdf_formfill.h FPDF_FORMFIELD_*) — 값이 뜻 있는 글인 것만
const FIELD_COMBOBOX: i32 = 4;
const FIELD_LISTBOX: i32 = 5;
const FIELD_TEXTFIELD: i32 = 6;

// pdfium 쪽 객체 종류 번호 (fpdf_edit.h)
const PAGEOBJ_PATH: i32 = 2;
const PAGEOBJ_IMAGE: i32 = 3;
const PAGEOBJ_FORM: i32 = 5;
// pypdfium2 get_objects(max_depth=5) 와 같게 — 폼 안 폼은 4단계까지 들어간다
const FORM_MAX_DEPTH: usize = 5;

// Api 는 잠금 안에서만 쓰므로 스레드 사이로 옮겨도 안전하다
unsafe impl Send for Api {}

static API: OnceLock<Result<Mutex<Api>, String>> = OnceLock::new();

//------------------------------------------------------------------
// pdfium 라이브러리 경로 찾기 (Windows pdfium.dll · 리눅스 libpdfium.so)
//=> 옵션 runtime.pdfium → SIMPLERAG_PDFIUM 환경변수 → DLL 옆 → exe 옆 → exe 옆 _internal\pypdfium2_raw (파이썬 배포본 모양)
//------------------------------------------------------------------
fn dll_path() -> std::path::PathBuf {
    // 호스트가 sdp_open 옵션으로 경로를 주면 그것을 먼저 쓴다
    if let Some(p) = crate::config::cfg().pdfium_path.clone() {
        return p.into();
    }
    if let Ok(p) = std::env::var("SIMPLERAG_PDFIUM") {
        return p.into();
    }
    // DLL 옆을 먼저, 그다음 exe 옆
    for dir in [crate::config::lib_dir(), crate::pyutil::exe_dir()] {
        let a = dir.join(crate::config::PDFIUM_LIB);
        if a.is_file() {
            return a;
        }
    }
    let dir = crate::pyutil::exe_dir();
    dir.join("_internal").join("pypdfium2_raw").join(crate::config::PDFIUM_LIB)
}

// DLL 적재 + 함수 찾기 + 라이브러리 초기화
fn load() -> Result<Mutex<Api>, String> {
    let path = dll_path();
    unsafe {
        let lib = Library::new(&path).map_err(|e| format!("{} 적재 실패({}): {}", crate::config::PDFIUM_LIB, path.display(), e))?;
        macro_rules! sym {
            ($name:expr) => {{
                let s: Symbol<*const c_void> = lib.get($name).map_err(|e| format!("pdfium 함수 없음: {}", e))?;
                std::mem::transmute(*s)
            }};
        }
        let init: unsafe extern "C" fn() = sym!(b"FPDF_InitLibrary\0");
        init();
        let api = Api {
            load_mem: sym!(b"FPDF_LoadMemDocument64\0"),
            close_doc: sym!(b"FPDF_CloseDocument\0"),
            page_count: sym!(b"FPDF_GetPageCount\0"),
            load_page: sym!(b"FPDF_LoadPage\0"),
            close_page: sym!(b"FPDF_ClosePage\0"),
            text_load: sym!(b"FPDFText_LoadPage\0"),
            text_close: sym!(b"FPDFText_ClosePage\0"),
            count_chars: sym!(b"FPDFText_CountChars\0"),
            get_text: sym!(b"FPDFText_GetText\0"),
            text_index_from_char: sym!(b"FPDFText_GetTextIndexFromCharIndex\0"),
            font_size: sym!(b"FPDFText_GetFontSize\0"),
            get_meta_text: sym!(b"FPDF_GetMetaText\0"),
            bm_first_child: sym!(b"FPDFBookmark_GetFirstChild\0"),
            bm_next_sibling: sym!(b"FPDFBookmark_GetNextSibling\0"),
            last_error: sym!(b"FPDF_GetLastError\0"),
            page_count_objects: sym!(b"FPDFPage_CountObjects\0"),
            page_get_object: sym!(b"FPDFPage_GetObject\0"),
            obj_get_type: sym!(b"FPDFPageObj_GetType\0"),
            obj_get_bounds: sym!(b"FPDFPageObj_GetBounds\0"),
            form_count_objects: sym!(b"FPDFFormObj_CountObjects\0"),
            form_get_object: sym!(b"FPDFFormObj_GetObject\0"),
            get_unicode: sym!(b"FPDFText_GetUnicode\0"),
            get_char_box: sym!(b"FPDFText_GetCharBox\0"),
            get_char_origin: sym!(b"FPDFText_GetCharOrigin\0"),
            is_generated: sym!(b"FPDFText_IsGenerated\0"), // [bong][2026-12-02] 만든 공백 빼기용
            text_get_object: sym!(b"FPDFText_GetTextObject\0"),    // [bong][2026-12-02] 태그 PDF 제목 표시
            obj_count_marks: sym!(b"FPDFPageObj_CountMarks\0"),
            obj_get_mark: sym!(b"FPDFPageObj_GetMark\0"),
            mark_get_name: sym!(b"FPDFPageObjMark_GetName\0"),
            path_get_draw_mode: sym!(b"FPDFPath_GetDrawMode\0"),   // [bong][2026-12-05] 흰 채움 사각형 거르기
            obj_get_fill_color: sym!(b"FPDFPageObj_GetFillColor\0"),
            font_weight: sym!(b"FPDFText_GetFontWeight\0"),         // [bong][2026-12-02] 제목 판정 v2
            font_info: sym!(b"FPDFText_GetFontInfo\0"),
            bm_get_title: sym!(b"FPDFBookmark_GetTitle\0"),
            bm_get_dest: sym!(b"FPDFBookmark_GetDest\0"),
            dest_page_index: sym!(b"FPDFDest_GetDestPageIndex\0"),
            page_width: sym!(b"FPDF_GetPageWidthF\0"),
            page_height: sym!(b"FPDF_GetPageHeightF\0"),
            page_rotation: sym!(b"FPDFPage_GetRotation\0"),
            image_px_size: sym!(b"FPDFImageObj_GetImagePixelSize\0"),
            bitmap_create_ex: sym!(b"FPDFBitmap_CreateEx\0"),
            bitmap_fill_rect: sym!(b"FPDFBitmap_FillRect\0"),
            bitmap_buffer: sym!(b"FPDFBitmap_GetBuffer\0"),
            bitmap_stride: sym!(b"FPDFBitmap_GetStride\0"),
            bitmap_destroy: sym!(b"FPDFBitmap_Destroy\0"),
            render_page_bitmap: sym!(b"FPDF_RenderPageBitmap\0"),
            page_to_device: sym!(b"FPDF_PageToDevice\0"),
            annot_count: sym!(b"FPDFPage_GetAnnotCount\0"),
            annot_get: sym!(b"FPDFPage_GetAnnot\0"),
            annot_close: sym!(b"FPDFPage_CloseAnnot\0"),
            annot_subtype: sym!(b"FPDFAnnot_GetSubtype\0"),
            annot_flags: sym!(b"FPDFAnnot_GetFlags\0"),
            annot_string: sym!(b"FPDFAnnot_GetStringValue\0"),
            annot_rect: sym!(b"FPDFAnnot_GetRect\0"),
            form_init: sym!(b"FPDFDOC_InitFormFillEnvironment\0"),
            form_exit: sym!(b"FPDFDOC_ExitFormFillEnvironment\0"),
            field_type: sym!(b"FPDFAnnot_GetFormFieldType\0"),
            field_value: sym!(b"FPDFAnnot_GetFormFieldValue\0"),
            field_name: sym!(b"FPDFAnnot_GetFormFieldName\0"),
            _lib: lib,
        };
        Ok(Mutex::new(api))
    }
}

fn api() -> Result<&'static Mutex<Api>, String> {
    match API.get_or_init(load) {
        Ok(m) => Ok(m),
        Err(e) => Err(e.clone()),
    }
}

//------------------------------------------------------------------
// 쪽 하나의 읽은 결과
// -필드: text  = get_text_range() 와 같은 글자
// -필드: sizes = 글자 위치별 글꼴 크기(count_chars 와 text 길이가 같을 때만 채운다, P-2 용)
//------------------------------------------------------------------
// -필드: tables = 테두리 표(want_tables 일 때만, 위 → 아래). used 는 text 안 글자 위치
// -필드: page_w · page_h = 회전 전 쪽 크기(pt) / images = 그림 객체(OCR 켬일 때만, 스캔 쪽 판정용)
// -필드: page_rot = 쪽 회전 표시(/Rotate) — 시계 방향 90° 단위 횟수(0~3). 보이는 쪽 크기는 홀수면 page_w · page_h 를 바꾼 것
// -필드: extra = 본문 밖 글(글상자 주석 · 서식 칸 값) — extra_text 켬일 때만. text 에는 섞지 않는다(스캔 판정이 text 만 보게)
// -필드: lines = [bong][2026-12-02] 줄마다 글자 모양(want_styles 일 때만, text 의 줄 번호와 같음). 잉크 없는 줄은 None,
//                글자 위치를 맞추지 못한 쪽은 빈 목록
pub struct PageText {
    pub text: String,
    pub n_chars: i32,
    pub sizes: Option<Vec<f64>>,
    pub tables: Vec<crate::docmodel::pdftable::Table>,
    pub boxes: Vec<crate::docmodel::pdftable::TextBox>, // [bong][2026-12-02] 표가 아닌 닫힌 테두리 상자(want_tables · pdf.boxes 일 때만)
    pub page_w: f32,
    pub page_h: f32,
    pub page_rot: i32,
    pub images: Vec<ImgObj>,
    pub extra: Vec<ExtraText>,
    pub lines: Vec<Option<crate::docmodel::pdfheading::LineStyle>>,
}

//------------------------------------------------------------------
// 본문 밖 글 하나 (본문밖글읽기 설계서 6-2)
// -필드: kind   = 글상자 주석(FreeText) | 서식 칸 값(FormField)
// -필드: text   = /Contents 또는 서식 칸 값 — 줄바꿈은 \n 으로 맞추고 앞뒤 공백은 뗀다
// -필드: hidden = 숨김(Hidden · NoView) 표시 — OCR 그림에 안 그려지므로 OCR 쪽에서도 글로 붙인다(설계서 6-3)
// -필드: rect   = [왼, 아래, 오른, 위] 쪽 좌표(pt) — 쪽 안 순서(위 → 아래, 왼 → 오른)용
//------------------------------------------------------------------
#[derive(Debug, Clone, PartialEq)]
pub struct ExtraText {
    pub kind: ExtraKind,
    pub text: String,
    pub hidden: bool,
    pub rect: [f32; 4],
}

// 본문 밖 글의 출처 종류
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtraKind {
    FreeText,
    FormField,
}

//------------------------------------------------------------------
// 쪽 안의 그림 객체 하나 (폼 안쪽 포함)
// -필드: b  = [왼, 아래, 오른, 위] 쪽 좌표(pt, 회전 전)
// -필드: px = 그림 픽셀 크기(가로, 세로) — 같은 그림이 여러 쪽에 반복되는지 볼 때 쓴다
//------------------------------------------------------------------
#[derive(Debug, Clone, PartialEq)]
pub struct ImgObj {
    pub b: [f32; 4],
    pub px: (u32, u32),
}

impl PageText {
    // 빈 쪽(열지 않았거나 열기 실패)
    fn empty() -> PageText {
        PageText { text: String::new(), n_chars: 0, sizes: None, tables: vec![], page_w: 0.0, page_h: 0.0, page_rot: 0, images: vec![], extra: vec![], lines: vec![], boxes: vec![] }
    }
}

//------------------------------------------------------------------
// PDF 를 쪽별 글자로 읽기 (핵심)
//    1) 파일을 메모리로 읽어 FPDF_LoadMemDocument64 — 경로 인코딩 문제가 없다
//    2) 쪽마다 텍스트 페이지를 열어 get_text_range 와 같은 방식으로 글자를 꺼낸다
//    3) on_page 가 false 를 돌려주면(시간·쪽 상한) 그만 읽는다
//
// -in: path       = PDF 경로
// -in: want_sizes = 글꼴 크기도 읽을지
// -in: want_tables = 테두리 표도 찾을지(docmodel::pdftable)
// -in: on_page    = 쪽 번호(0부터), 전체 쪽 수 → 계속 읽을지
//
// -out: Ok((쪽 결과 목록, 전체 쪽 수))
// -out: error = DLL·파일·열기 실패면 Err(오류문)
//------------------------------------------------------------------
pub fn read_pages(path: &str, want_sizes: bool, want_tables: bool, on_page: impl FnMut(usize, usize) -> bool)
                  -> Result<(Vec<PageText>, usize), String> {
    read_pages_keep(path, want_sizes, want_tables, false, None, on_page)
}

//------------------------------------------------------------------
// PDF 를 쪽별 글자로 읽기 — 고른 쪽만 (비슷한 문서 찾기의 큰 바깥 PDF)
//=> read_pages 와 같고, keep 이 false 인 쪽은 열지 않고 빈 쪽으로 둔다(쪽 번호는 그대로).
//   쪽을 여는 일(글자 · 표 검출)이 시간 대부분이라 고른 쪽만 열면 그만큼 빨라진다.
//
// -in: path · want_sizes · want_tables · on_page = read_pages 와 같음
// -in: keep = Some(쪽 번호(0부터), 전체 쪽 수 → 읽을지) / None 이면 전부
// -in: want_styles = [bong][2026-12-02] 줄마다 글자 모양(PageText.lines)도 읽을지 — 제목 판정 v2
//
// -out: Ok((쪽 결과 목록 — 읽지 않은 쪽은 빈 글, 전체 쪽 수))
// -out: error = DLL·파일·열기 실패면 Err(오류문)
//------------------------------------------------------------------
pub fn read_pages_keep(path: &str, want_sizes: bool, want_tables: bool, want_styles: bool, keep: Option<&dyn Fn(usize, usize) -> bool>,
                       mut on_page: impl FnMut(usize, usize) -> bool) -> Result<(Vec<PageText>, usize), String> {
    let data = std::fs::read(path).map_err(|e| format!("PDF 읽기 실패: {}", e))?;
    let m = api()?;
    let a = m.lock().unwrap_or_else(|p| p.into_inner());
    let want_images = crate::config::cfg().ocr;
    let want_extra = crate::config::cfg().extra_text;
    unsafe {
        let doc = (a.load_mem)(data.as_ptr() as *const c_void, data.len(), std::ptr::null());
        if doc.is_null() {
            return Err("PdfiumError".into());
        }
        let n = (a.page_count)(doc).max(0) as usize;
        // 서식 칸 값은 서식 환경으로만 읽힌다 — 본문 밖 글을 읽을 때만 문서마다 한 번 연다
        let form = if want_extra { FormEnv::open(&a, doc) } else { FormEnv::none() };
        // 같은 필드가 여러 위젯(쪽)에 나뉘어도 값은 한 번만 넣는다
        let mut seen_fields: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut out = vec![];
        for i in 0..n {
            if !on_page(i, n) {
                break;
            }
            // 고르지 않은 쪽은 열지 않는다 — 빈 쪽으로 자리만 지킨다
            if keep.map_or(false, |k| !k(i, n)) {
                out.push(PageText::empty());
                continue;
            }
            let page = (a.load_page)(doc, i as i32);
            if page.is_null() {
                out.push(PageText::empty());
                continue;
            }
            let tp = (a.text_load)(page);
            let mut pt = PageText::empty();
            // OCR 이 켜져 있으면 스캔 쪽 판정에 쓸 쪽 크기·그림 객체를 모은다
            if want_images {
                let (w, h) = ((a.page_width)(page), (a.page_height)(page));
                // 그림 위치는 회전 전 좌표라 쪽 크기도 회전 전으로 맞춘다(90°·270° 면 가로·세로 바꿈)
                let rot = (a.page_rotation)(page);
                (pt.page_w, pt.page_h) = if rot % 2 == 1 { (h, w) } else { (w, h) };
                // 회전 표시도 남긴다 — OCR 그림(회전 후 모습)과 맞출 때 보이는 쪽 크기로 되돌리려고
                pt.page_rot = rot;
                let _ = walk_images(&a, page, false, 0, &mut pt.images);
            }
            // 본문 밖 글 — 쪽을 연 김에 주석도 읽는다(쪽을 두 번 열지 않게)
            if want_extra {
                pt.extra = page_extra(&a, page, form.h, &mut seen_fields);
            }
            if !tp.is_null() {
                pt.n_chars = (a.count_chars)(tp);
                let raw_text = text_range(&a, tp, pt.n_chars);
                // 글자 번호(pdfium) 순 글꼴 크기 — 순서를 바로잡은 뒤 새 글 위치로 옮긴다
                // => 크기가 필요 없으면 비워 둔다(fix_reading_order 는 빈 목록이면 0 으로 채운다)
                let mut raw_sizes = Vec::with_capacity(pt.n_chars.max(0) as usize);
                if want_sizes {
                    for k in 0..pt.n_chars.max(0) {
                        raw_sizes.push((a.font_size)(tp, k));
                    }
                }
                //==============================================================
                // [bong][2026-12-02] 줄 안 읽기 순서 바로잡기(글꼴 묶음 순서 → x 순서) + NBSP 공백 정리
                // => 영문·숫자 글꼴 묶음이 줄 끝으로 밀리던 문제(docmodel::pdforder 머리말 참고).
                //    글자 위치를 맞출 수 없는 쪽(서로게이트 불일치 · 글자 상자 실패)은 예전 그대로 둔다.
                //==============================================================
                let mut chars: Option<Vec<crate::docmodel::pdftable::CharPos>> = None;
                match fix_reading_order(&a, tp, pt.n_chars, &raw_text, &raw_sizes, want_styles) {
                    Some(fixed) => {
                        // 예전에 글자 수와 글 길이가 같던 쪽만 새 길이로 맞춘다(line_sizes 가 크기를 쓰는 조건 유지)
                        let raw_len = raw_text.chars().count();
                        if pt.n_chars as usize == raw_len {
                            pt.n_chars = fixed.sizes.len() as i32;
                        }
                        pt.text = fixed.text;
                        if want_sizes {
                            pt.sizes = Some(fixed.sizes);
                        }
                        chars = Some(fixed.chars);
                        pt.lines = fixed.lines; // [bong][2026-12-02] 줄 모양(want_styles 일 때만 차 있다)
                    }
                    None => {
                        pt.text = raw_text;
                        if want_sizes {
                            pt.sizes = Some(raw_sizes);
                        }
                    }
                }
                //==============================================================
                // 표 검출 실패는 본문 추출을 막지 않는다 — 빈 목록이면 기존처럼 줄만 남는다
                if want_tables && !pt.text.is_empty() {
                    // [bong][2026-12-02] 새 글 기준 글자 위치를 넘긴다 · 상자도 함께(pdf.boxes)
                    let want_boxes = crate::config::cfg().pdf_boxes;
                    let (tables, boxes) = page_tables(&a, page, chars, want_boxes, &pt.text, &pt.lines);
                    pt.tables = tables;
                    pt.boxes = boxes;
                }
                (a.text_close)(tp);
            }
            (a.close_page)(page);
            out.push(pt);
        }
        // 서식 환경은 문서보다 먼저 닫는다
        form.close(&a);
        (a.close_doc)(doc);
        Ok((out, n))
    }
}

//------------------------------------------------------------------
// 서식 환경(FPDF_FORMHANDLE) 하나 — 서식 칸 값을 읽을 때만 연다
//=> FPDFDOC_InitFormFillEnvironment 는 FPDF_FORMFILLINFO 구조체를 환경이 닫힐 때까지 붙잡고 있으므로
//   구조체(콜백이 모두 빈 0 채움)도 여기 함께 둔다. 콜백이 비어 있으면 pdfium 은 부르지 않는다.
// -필드: h     = 환경 핸들(못 열었으면 null — 그때는 서식 칸 값을 건너뛴다)
// -필드: _info = FPDF_FORMFILLINFO 자리(version 1, 나머지 0). 넉넉히 1KB
//------------------------------------------------------------------
struct FormEnv {
    h: *mut c_void,
    _info: Box<[u64; 128]>,
}

impl FormEnv {
    //------------------------------------------------------------------
    // 서식 환경 열기
    //=> 빈 FPDF_FORMFILLINFO(version 1)로 연다. 서식이 없는 문서도 열리며, 실패하면 h 를 null 로 둔다.
    //
    // -in: a   = pdfium 함수 묶음
    // -in: doc = 연 문서
    //
    // -out: FormEnv (h 가 null 이면 서식 값 읽기를 건너뛴다)
    // -out: error = 예외 없음
    //------------------------------------------------------------------
    unsafe fn open(a: &Api, doc: Doc) -> FormEnv {
        let mut info = Box::new([0u64; 128]);
        // 구조체 첫 칸 int version = 1 (리틀 엔디언 — 첫 8바이트의 아래 4바이트)
        info[0] = 1;
        let h = (a.form_init)(doc, info.as_mut_ptr() as *mut c_void);
        FormEnv { h, _info: info }
    }

    // 열지 않은 환경(본문 밖 글을 읽지 않을 때)
    fn none() -> FormEnv {
        FormEnv { h: std::ptr::null_mut(), _info: Box::new([0u64; 128]) }
    }

    // 환경 닫기 — 문서를 닫기 전에 부른다
    unsafe fn close(self, a: &Api) {
        if !self.h.is_null() {
            (a.form_exit)(self.h);
        }
    }
}

//------------------------------------------------------------------
// pdfium 의 UTF-16LE 문자열 읽기 (길이를 먼저 묻고 다시 읽는 두 번 호출)
//=> f(버퍼, 바이트 수) 는 끝 NUL 을 포함한 바이트 수를 돌려준다. 짝 없는 서로게이트는 버린다.
//
// -in: f = 버퍼 · 크기를 받아 pdfium 을 부르는 함수
//
// -out: 글 (실패 · 빈 값이면 빈 문자열)
// -out: error = 예외 없음
//------------------------------------------------------------------
unsafe fn utf16_value(f: impl Fn(*mut u16, c_ulong) -> c_ulong) -> String {
    let need = f(std::ptr::null_mut(), 0) as usize;
    // 끝 NUL(2바이트)만 있으면 빈 값
    if need <= 2 {
        return String::new();
    }
    let mut buf = vec![0u16; need.div_ceil(2)];
    let got = f(buf.as_mut_ptr(), (buf.len() * 2) as c_ulong) as usize;
    // 끝 NUL 한 글자를 빼고 푼다
    let units = (got.min(need) / 2).saturating_sub(1).min(buf.len());
    char::decode_utf16(buf[..units].iter().copied()).filter_map(|r| r.ok()).collect()
}

// 본문 밖 글 다듬기 — \r\n · \r 을 \n 으로, 앞뒤 공백 떼기
fn clean_extra(s: &str) -> String {
    crate::pyutil::strip(&s.replace("\r\n", "\n").replace('\r', "\n")).to_string()
}

//------------------------------------------------------------------
// 쪽 하나의 본문 밖 글 읽기 (본문밖글읽기 설계서 6-1 · 6-2)
//=> 쪽의 주석을 차례로 열어 아래 두 가지만 모은다. 숨긴 주석도 읽는다(사이냅과 같게) — hidden 표시만 단다.
//    1) 글상자(FreeText) — /Contents 글
//    2) 서식 칸(Widget) — 글 칸 · 콤보 · 목록 칸의 값(체크 상자 · 단추 값은 뜻 있는 글이 아니라 뺀다).
//       같은 필드 이름은 문서에서 한 번만
//   쪽지(Text) · 팝업 · 도장 등은 읽지 않는다. 끝으로 쪽 위 → 아래, 왼 → 오른 순서로 세운다
//   (주석이 저장된 순서는 편집한 순서라 보이는 순서와 다르다).
//
// -in: a    = pdfium 함수 묶음
// -in: page = 연 쪽
// -in: form = 서식 환경(null 이면 서식 칸은 건너뜀)
// -in: seen = 이미 넣은 서식 필드 이름(문서 전체)
//
// -out: 본문 밖 글 목록(없으면 빈 목록)
// -out: error = 예외 없음 — 주석 하나를 못 읽으면 그것만 건너뛴다
//------------------------------------------------------------------
unsafe fn page_extra(a: &Api, page: Page, form: *mut c_void, seen: &mut std::collections::HashSet<String>) -> Vec<ExtraText> {
    let mut out = vec![];
    let n = (a.annot_count)(page);
    for i in 0..n.max(0) {
        let an = (a.annot_get)(page, i);
        if an.is_null() {
            continue;
        }
        let kind = (a.annot_subtype)(an);
        // 숨김도 읽는다 — 다만 OCR 그림에 안 그려지는지를 표시해 둔다
        let hidden = (a.annot_flags)(an) & (ANNOT_FLAG_HIDDEN | ANNOT_FLAG_NOVIEW) != 0;
        let mut r = RectF::default();
        let rect = if (a.annot_rect)(an, &mut r) != 0 {
            [r.left.min(r.right), r.bottom.min(r.top), r.left.max(r.right), r.bottom.max(r.top)]
        } else {
            [0.0; 4]
        };
        let got = if kind == ANNOT_FREETEXT {
            // /Contents — 글상자에 적힌 글
            let t = utf16_value(|b, l| (a.annot_string)(an, b"Contents\0".as_ptr() as *const i8, b, l));
            Some((ExtraKind::FreeText, t))
        } else if kind == ANNOT_WIDGET && !form.is_null() {
            let ft = (a.field_type)(form, an);
            if matches!(ft, FIELD_TEXTFIELD | FIELD_COMBOBOX | FIELD_LISTBOX) {
                let name = utf16_value(|b, l| (a.field_name)(form, an, b, l));
                // 이름 없는 칸은 위젯마다 따로 본다(거를 열쇠가 없다)
                if !name.is_empty() && !seen.insert(name) {
                    None
                } else {
                    Some((ExtraKind::FormField, utf16_value(|b, l| (a.field_value)(form, an, b, l))))
                }
            } else {
                None
            }
        } else {
            None
        };
        (a.annot_close)(an);
        if let Some((k, t)) = got {
            let t = clean_extra(&t);
            if !t.is_empty() {
                out.push(ExtraText { kind: k, text: t, hidden, rect });
            }
        }
    }
    sort_extra(&mut out);
    out
}

//------------------------------------------------------------------
// 본문 밖 글을 쪽 위 → 아래, 같은 높이(2pt 안)면 왼 → 오른 순서로
//=> 좌표는 PDF 좌표(아래가 0)라 위쪽 변(rect[3])이 클수록 위다. 같은 줄의 글상자는 위쪽 변이 조금씩
//   어긋나므로 2pt 단위로 묶어 비교한다. 같은 자리면 원래 순서를 지킨다(안정 정렬).
//
// -in: v = 정렬할 목록
//
// -out: 없음(제자리 정렬)
// -out: error = 예외 없음
//------------------------------------------------------------------
pub fn sort_extra(v: &mut [ExtraText]) {
    v.sort_by(|x, y| {
        let (bx, by) = ((x.rect[3] / 2.0).round() as i64, (y.rect[3] / 2.0).round() as i64);
        by.cmp(&bx).then(x.rect[0].partial_cmp(&y.rect[0]).unwrap_or(std::cmp::Ordering::Equal))
    });
}

// [bong][2026-12-02] 가로선이 이보다 적으면 표 · 상자를 찾지 않는다(세로선은 가로선 표 때문에 1개면 된다)
const HLINE_ROWS_MIN: usize = 2;

//------------------------------------------------------------------
// 쪽 하나의 테두리 표 찾기 (Python pdftable.find_tables)
//=> 선이 없는 쪽은 선만 세고 바로 끝난다(대부분의 본문 쪽). 선이 서로 닿는 묶음이 있을 때만
//   글자 위치를 읽어 표를 만든다.
// -out: 표 목록 — pdfium 호출 실패·글자 위치 불일치면 빈 목록
//------------------------------------------------------------------
// [bong][2026-12-02] 글자 위치는 순서를 바로잡은 새 글 기준으로 받는다(fix_reading_order) — None 이면 표 없음
// [bong][2026-12-02] 상자(표가 아닌 닫힌 테두리)도 함께 돌려준다 — want_boxes 일 때만(설계서 4-1)
// -out: (표 목록, 상자 목록)
// [bong][2026-12-02] text · line_styles — 상자 제목 떼기(split_box_titles)용, 줄 모양이 없으면(제목 판정 v2 아님) 떼지 않는다
unsafe fn page_tables(a: &Api, page: Page, chars: Option<Vec<crate::docmodel::pdftable::CharPos>>, want_boxes: bool,
                      text: &str, line_styles: &[Option<crate::docmodel::pdfheading::LineStyle>])
                      -> (Vec<crate::docmodel::pdftable::Table>, Vec<crate::docmodel::pdftable::TextBox>) {
    use crate::docmodel::pdftable as T;
    // 글자 위치를 맞추지 못한 쪽은 표를 찾지 않는다
    let chars = match chars {
        Some(c) => c,
        None => return (vec![], vec![]),
    };
    let (mut h, mut v) = (vec![], vec![]);
    let mut n = 0usize;
    let mut dots: Vec<(f64, f64, f64)> = vec![]; // [bong][2026-12-02] 점선 조각
    // [bong][2026-12-02] 선이 있는 쪽만 선 기반 표 · 상자를 찾는다 — 선 없는 표(아래)는 선이 없어도 본다
    let mut hidden: (Vec<(f64, f64, f64)>, Vec<(f64, f64, f64)>) = (vec![], vec![]); // [bong][2026-12-05] 보이지 않는 흰 채움 사각형의 변
    let lines_ok = matches!(walk_paths(a, page, false, 0, &mut h, &mut v, &mut dots, &mut hidden, &mut n), Ok(true)); // 실패 · 경로 너무 많음(그림 쪽)이면 선은 안 본다
    // [bong][2026-12-05] 보이는 선만(상자 판정용) — 표 판정은 흰 채움 변까지 모두(0.6.0 과 같게)
    let visible_h = h.clone();
    let visible_v = v.clone();
    let has_hidden = !hidden.0.is_empty();
    h.extend(hidden.0.iter().copied());
    v.extend(hidden.1.iter().copied());
    let mut tables: Vec<T::Table> = vec![];
    let mut boxes: Vec<T::TextBox> = vec![];
    if lines_ok {
        // [bong][2026-12-02] 점선 잇기(설계서 6D-1) — 이은 뒤의 선 수로 그림 쪽을 거른다(6D-2)
        let (dot_h, dot_v) = T::join_dots(&dots);
        let (dot_h_copy, dot_v_copy) = (dot_h.clone(), dot_v.clone()); // [bong][2026-12-05] 상자 판정용 선 묶음에도 넣으려고
        h.extend(dot_h);
        v.extend(dot_v);
        // [bong][2026-12-02] 가로선 표는 세로선이 1개뿐이어도 될 수 있어 세로선 조건은 1개로 낮춘다
        let enough = h.len() + v.len() <= T::MAX_PATHS && h.len() >= HLINE_ROWS_MIN && !v.is_empty();
        if enough {
            let comps = T::components(&h, &v);
            tables = T::tables_from(&comps, &chars);
            // [bong][2026-12-02] 바깥 세로선 없는 가로선 표(설계서 6D-3) — 표로 받은 범위 밖의 가로선 무리에서
            let hline = T::hline_tables(&h, &v, &chars, &tables);
            tables.extend(hline);
            // 상자 — 쪽 크기(회전 전 좌표, 글자 · 경로 좌표와 같은 공간)로 쪽 테두리를 거른다
            if want_boxes {
                let (page_w, page_h) = ((a.page_width)(page) as f64, (a.page_height)(page) as f64);
                if has_hidden {
                    // 흰 채움 변을 뺀 선 묶음으로 — 점선 이은 선은 보이는 선이라 더한다
                    let (mut box_h, mut box_v) = (visible_h, visible_v);
                    box_h.extend(dot_h_copy.iter().copied());
                    box_v.extend(dot_v_copy.iter().copied());
                    let box_comps = T::components(&box_h, &box_v);
                    boxes = T::boxes_from(&box_comps, &chars, &tables, page_w, page_h);
                } else {
                    boxes = T::boxes_from(&comps, &chars, &tables, page_w, page_h);
                }
                // [bong][2026-12-02] 본문보다 확실히 큰 상자 제목 줄은 상자 밖 보통 줄로(제목 판정에 맡김)
                if !line_styles.is_empty() {
                    let heights: Vec<Option<f64>> = line_styles.iter().map(|s| s.as_ref().map(|s| s.height as f64)).collect(); // 줄마다 글자 높이
                    T::split_box_titles(&mut boxes, text, &heights);
                }
            }
        }
    }
    // [bong][2026-12-02] 선 없는 표 — 표 · 상자에 이미 들어간 글자는 빼고 글 배치로 찾는다(pdf.borderless_tables)
    if crate::config::cfg().pdf_borderless_tables {
        let mut taken: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
        for t in &tables {
            taken.extend(t.used.iter().copied());
        }
        for b in &boxes {
            taken.extend(b.used.iter().copied());
        }
        tables.extend(T::text_tables(&chars, &taken));
    }
    tables.sort_by(|a, b| b.bbox.3.partial_cmp(&a.bbox.3).unwrap_or(std::cmp::Ordering::Equal)); // 위 → 아래
    (tables, boxes)
}

//------------------------------------------------------------------
// 쪽(또는 폼)의 경로 객체를 선으로 모으기 (Python pdftable._segments)
//=> pypdfium2 get_objects 와 같은 순서(앞 순회, 폼 안으로 내려감)로 경로만 본다.
//   얇고 긴 것은 선, 사각형은 네 변을 선으로 넣는다(셀 테두리를 사각형으로 그리는 문서가 있다).
// -out: Ok(true) = 다 읽음 / Ok(false) = 경로가 MAX_PATHS 를 넘음 / Err = pdfium 실패
//------------------------------------------------------------------
// [bong][2026-12-02] dots = MIN_SEG 보다 작은 점 조각(가운데 x, y, 긴 변) — 점선 잇기용. 원본 경로 상한은 RAW_MAX_PATHS
#[allow(clippy::too_many_arguments)]
unsafe fn walk_paths(a: &Api, parent: *mut c_void, is_form: bool, level: usize,
                     h: &mut Vec<(f64, f64, f64)>, v: &mut Vec<(f64, f64, f64)>, dots: &mut Vec<(f64, f64, f64)>,
                     hidden: &mut (Vec<(f64, f64, f64)>, Vec<(f64, f64, f64)>), n: &mut usize) -> Result<bool, ()> {
    use crate::docmodel::pdftable::{RAW_MAX_PATHS, MIN_SEG, THIN};
    let count = if is_form { (a.form_count_objects)(parent) } else { (a.page_count_objects)(parent) };
    if count < 0 {
        return Err(());
    }
    for i in 0..count {
        let obj = if is_form { (a.form_get_object)(parent, i as u32) } else { (a.page_get_object)(parent, i) };
        if obj.is_null() {
            return Err(());
        }
        let kind = (a.obj_get_type)(obj);
        if kind == PAGEOBJ_PATH {
            *n += 1;
            if *n > RAW_MAX_PATHS {
                return Ok(false);
            }
            let (mut l, mut b, mut r, mut t) = (0f32, 0f32, 0f32, 0f32);
            if (a.obj_get_bounds)(obj, &mut l, &mut b, &mut r, &mut t) == 0 {
                return Err(());
            }
            // pypdfium2 는 c_float 를 파이썬 float 로 바꿔 계산한다 — f64 로 넓힌 뒤 계산
            let (l, b, r, t) = (l as f64, b as f64, r as f64, t as f64);
            // [bong][2026-12-05] 테두리 없이 흰색으로 채우기만 한 경로는 흰 쪽 위에서 보이지 않는다 — 따로 모은다.
            //   표 판정은 0.6.0 처럼 모두 쓰고(색 칸 사이 흰 띠를 칸 구분선으로 쓰는 표가 있다 — opendataloader-bench holdout teds),
            //   상자 판정에서만 뺀다(LH 성희롱 · 부정청탁 지침은 본문 줄마다 흰 사각형을 깔아 줄 하나하나가 제목 띠로 잡혔다, LH 정답지 d10)
            if is_invisible_fill(a, obj) {
                let (w, ht) = (r - l, t - b);
                if w >= THIN && ht >= THIN {
                    hidden.0.push((b, l, r));
                    hidden.0.push((t, l, r));
                    hidden.1.push((l, b, t));
                    hidden.1.push((r, b, t));
                    continue;
                }
            }
            let (w, ht) = (r - l, t - b);
            if ht < THIN && w > MIN_SEG {
                h.push(((b + t) / 2.0, l, r));
            } else if w < THIN && ht > MIN_SEG {
                v.push(((l + r) / 2.0, b, t));
            } else if w >= THIN && ht >= THIN {
                h.push((b, l, r));
                h.push((t, l, r));
                v.push((l, b, t));
                v.push((r, b, t));
            } else if w <= MIN_SEG && ht <= MIN_SEG {
                // [bong][2026-12-02] 점 · 짧은 줄 조각 — 점선 잇기에 넘긴다
                dots.push(((l + r) / 2.0, (b + t) / 2.0, w.max(ht)));
            }
        }
        if kind == PAGEOBJ_FORM && level < FORM_MAX_DEPTH - 1 && !walk_paths(a, obj, true, level + 1, h, v, dots, hidden, n)? {
            return Ok(false);
        }
    }
    Ok(true)
}

//------------------------------------------------------------------
// [bong][2026-12-05] 보이지 않는 채움 경로인지 — 테두리가 없고 채움이 흰색(또는 투명)
//=> 흰 쪽 위의 흰 사각형은 눈에 보이는 선이 아니다(글 뒤 배경 · 지우개 틀). 테두리를 긋거나 색을 채운 것은 그대로 선.
// -in : obj = 경로 객체
// -out: true = 선으로 쓰지 않음 / 모르면(pdfium 실패) false
//------------------------------------------------------------------
const WHITE_MIN: u32 = 250;   // RGB 각각 이 이상이면 흰색
unsafe fn is_invisible_fill(a: &Api, obj: *mut c_void) -> bool {
    // 1) 그리기 방식 — 테두리를 그으면 보인다
    let (mut fill_mode, mut stroke) = (0i32, 0i32);
    if (a.path_get_draw_mode)(obj, &mut fill_mode, &mut stroke) == 0 {
        return false;
    }
    if stroke != 0 {
        return false;
    }
    if fill_mode == 0 {
        return true; // 테두리도 채움도 없음 — 자르기 경로 등(보이지 않음)
    }
    // 2) 채움 색 — 흰색이거나 완전 투명이면 보이지 않음
    let (mut r, mut g, mut b, mut alpha) = (0u32, 0u32, 0u32, 0u32);
    if (a.obj_get_fill_color)(obj, &mut r, &mut g, &mut b, &mut alpha) == 0 {
        return false;
    }
    let is_white = r >= WHITE_MIN && g >= WHITE_MIN && b >= WHITE_MIN;
    let is_clear = alpha == 0;
    is_white || is_clear
}

//------------------------------------------------------------------
// 쪽(또는 폼)의 그림 객체 모으기 — 스캔 쪽 판정용 (OCR 설계서 §4)
//=> walk_paths 와 같은 앞 순회로 폼 안까지 내려가며 그림 객체의 범위·픽셀 크기를 모은다.
// -out: Ok(()) / Err = pdfium 실패(그때까지 모은 것은 남는다)
//------------------------------------------------------------------
unsafe fn walk_images(a: &Api, parent: *mut c_void, is_form: bool, level: usize, out: &mut Vec<ImgObj>) -> Result<(), ()> {
    let count = if is_form { (a.form_count_objects)(parent) } else { (a.page_count_objects)(parent) };
    if count < 0 {
        return Err(());
    }
    for i in 0..count {
        let obj = if is_form { (a.form_get_object)(parent, i as u32) } else { (a.page_get_object)(parent, i) };
        if obj.is_null() {
            return Err(());
        }
        let kind = (a.obj_get_type)(obj);
        if kind == PAGEOBJ_IMAGE {
            let (mut l, mut b, mut r, mut t) = (0f32, 0f32, 0f32, 0f32);
            if (a.obj_get_bounds)(obj, &mut l, &mut b, &mut r, &mut t) != 0 {
                let (mut pw, mut ph) = (0u32, 0u32);
                (a.image_px_size)(obj, &mut pw, &mut ph);
                out.push(ImgObj { b: [l, b, r, t], px: (pw, ph) });
            }
        }
        if kind == PAGEOBJ_FORM && level < FORM_MAX_DEPTH - 1 {
            walk_images(a, obj, true, level + 1, out)?;
        }
    }
    Ok(())
}

//------------------------------------------------------------------
// 쪽 하나를 그림으로 그린 결과
// -필드: img   = 흰 바탕 BGR 그림
// -필드: chars = 글자층 글자(공백 제외) 상자 [x0, y0, x1, y1] — 그림 픽셀 좌표(겹친 OCR 줄 빼기용)
// -필드: dpi   = 실제로 그린 해상도 — 상한(render_page_capped)에 걸리면 요청한 dpi 보다 낮다
//------------------------------------------------------------------
pub struct Rendered {
    pub img: crate::ocr::Bgr,
    pub chars: Vec<[f32; 4]>,
    pub dpi: f32,
}

//------------------------------------------------------------------
// PDF 쪽 하나를 그림으로 그리기 (OCR 설계서 §5-1)
//=> 1) 문서를 메모리에서 열고 쪽을 연다(쪽마다 열고 닫아 잠금을 짧게 쥔다 — OCR 계산 동안
//      다른 PDF 추출이 기다리지 않게)
//   2) dpi 에 맞는 크기의 BGR 비트맵을 흰색으로 채우고 쪽을 그린다(주석 포함)
//   3) 글자층 글자 상자를 같은 그림 좌표로 바꿔 함께 돌려준다(쪽 회전도 FPDF_PageToDevice 가 맞춘다)
//
// -in: data = PDF 파일 바이트 / index = 쪽 번호(0부터) / dpi = 해상도
//
// -out: Ok(Rendered)
// -out: error = 열기·쪽·비트맵 실패면 Err(오류문)
//------------------------------------------------------------------
pub fn render_page(data: &[u8], index: usize, dpi: f32) -> Result<Rendered, String> {
    render_page_capped(data, index, dpi, false, false)
}

//------------------------------------------------------------------
// PDF 쪽 하나를 그림으로 그리기 — 큰 쪽 상한 · 작은 쪽 확대 판 (OCR 속도개선 설계서 4장 · 쪽방향보정 설계서 5장)
//=> render_page 와 같고, cap 이 켜져 있으면 dpi 로 그린 크기가 A4(200dpi 기준 2339×1654)보다 클 때
//   두 변이 그 안에 들어오게 해상도를 낮춰 그린다. 다시 그리므로 픽셀을 줄이는 것보다 글자가 깨끗하다.
//   up 이 켜져 있으면 반대로 A4 보다 작은 쪽(A5 · A6 등)을 최대 1.4배까지 높은 해상도로 그린다(ocr::up_scale).
//   실제 해상도는 Rendered.dpi 로 돌려준다 — 호출자가 좌표를 200dpi 기준으로 되돌릴 때 쓴다.
//
// -in: data = PDF 파일 바이트 / index = 쪽 번호(0부터) / dpi = 해상도 / cap = 큰 쪽 상한 켬 / up = 작은 쪽 확대 켬
//
// -out: Ok(Rendered)
// -out: error = 열기·쪽·비트맵 실패면 Err(오류문)
//------------------------------------------------------------------
pub fn render_page_capped(data: &[u8], index: usize, dpi: f32, cap: bool, up: bool) -> Result<Rendered, String> {
    let m = api()?;
    let a = m.lock().unwrap_or_else(|p| p.into_inner());
    unsafe {
        let doc = (a.load_mem)(data.as_ptr() as *const c_void, data.len(), std::ptr::null());
        if doc.is_null() {
            return Err("PdfiumError".into());
        }
        let page = (a.load_page)(doc, index as i32);
        if page.is_null() {
            (a.close_doc)(doc);
            return Err(format!("PDF {}쪽 열기 실패", index + 1));
        }
        let mut scale = dpi / 72.0;
        // 큰 쪽 상한 — 쪽 크기(pt)로 미리 재 보고, A4 보다 크면 해상도를 낮춘다(A4 이하는 그대로)
        if cap {
            scale *= crate::ocr::cap_scale((a.page_width)(page) * scale, (a.page_height)(page) * scale);
        }
        // 작은 쪽 확대 — A4 보다 작은 쪽은 글자가 작게 그려져 놓친다. A4 를 넘지 않고 1.4배까지만 키운다
        if up {
            scale *= crate::ocr::up_scale((a.page_width)(page) * scale, (a.page_height)(page) * scale);
        }
        let w = (((a.page_width)(page) * scale).round() as i32).max(1);
        let h = (((a.page_height)(page) * scale).round() as i32).max(1);
        // 너무 큰 쪽(포스터·도면)은 긴 변 10000px 로 묶는다 — 비트맵 하나가 수백 MB 가 되지 않게
        let (w, h) = if w.max(h) > 10000 {
            let k = 10000.0 / w.max(h) as f32;
            (((w as f32 * k) as i32).max(1), ((h as f32 * k) as i32).max(1))
        } else {
            (w, h)
        };
        // 2 = FPDFBitmap_BGR (3바이트)
        let bmp = (a.bitmap_create_ex)(w, h, 2, std::ptr::null_mut(), 0);
        if bmp.is_null() {
            (a.close_page)(page);
            (a.close_doc)(doc);
            return Err("PDF 쪽 비트맵 만들기 실패".into());
        }
        (a.bitmap_fill_rect)(bmp, 0, 0, w, h, 0xFFFF_FFFF);
        // 0x01 = FPDF_ANNOT (도장·메모 같은 주석도 그린다)
        (a.render_page_bitmap)(bmp, page, 0, 0, w, h, 0, 0x01);
        let stride = (a.bitmap_stride)(bmp) as usize;
        let buf = (a.bitmap_buffer)(bmp) as *const u8;
        let (wu, hu) = (w as usize, h as usize);
        let mut img = crate::ocr::Bgr::white(wu, hu);
        for y in 0..hu {
            let row = std::slice::from_raw_parts(buf.add(y * stride), wu * 3);
            img.data[y * wu * 3..(y + 1) * wu * 3].copy_from_slice(row);
        }
        (a.bitmap_destroy)(bmp);
        // 글자층 글자 상자 → 그림 좌표
        let mut chars = vec![];
        let tp = (a.text_load)(page);
        if !tp.is_null() {
            let n = (a.count_chars)(tp);
            for i in 0..n.max(0) {
                let u = (a.get_unicode)(tp, i);
                if u == 0 || char::from_u32(u).map_or(true, |c| c.is_whitespace()) {
                    continue;
                }
                let (mut l, mut r, mut b, mut t) = (0f64, 0f64, 0f64, 0f64);
                if (a.get_char_box)(tp, i, &mut l, &mut r, &mut b, &mut t) == 0 {
                    continue;
                }
                let (mut x0, mut y0, mut x1, mut y1) = (0i32, 0i32, 0i32, 0i32);
                (a.page_to_device)(page, 0, 0, w, h, 0, l, t, &mut x0, &mut y0);
                (a.page_to_device)(page, 0, 0, w, h, 0, r, b, &mut x1, &mut y1);
                chars.push([x0.min(x1) as f32, y0.min(y1) as f32, x0.max(x1) as f32, y0.max(y1) as f32]);
            }
            (a.text_close)(tp);
        }
        (a.close_page)(page);
        (a.close_doc)(doc);
        Ok(Rendered { img, chars, dpi: scale * 72.0 })
    }
}

// PDF 쪽 수 — 그림 파일·OCR 대기열에서 쓴다
pub fn page_count(data: &[u8]) -> Result<usize, String> {
    let m = api()?;
    let a = m.lock().unwrap_or_else(|p| p.into_inner());
    unsafe {
        let doc = (a.load_mem)(data.as_ptr() as *const c_void, data.len(), std::ptr::null());
        if doc.is_null() {
            return Err("PdfiumError".into());
        }
        let n = (a.page_count)(doc).max(0) as usize;
        (a.close_doc)(doc);
        Ok(n)
    }
}

//------------------------------------------------------------------
// 쪽 글자 상자 읽기 (예전 page_chars — Python pdftable._page_chars 와 같은 맞추기)
//=> pdfium 글자 번호와 쪽 글(text)의 글자 위치를 맞춰 가며 상자를 읽는다. pdfium 은 UTF-16
//   단위로 세서 기본 평면 밖 글자는 두 번호(상·하위 서로게이트)를 차지하지만 글에서는 한
//   글자다 — 하위 번호는 건너뛴다. 끝까지 맞춰 봐서 길이가 다르면 위치를 믿을 수 없어 None.
// [bong][2026-12-02] 표 검출만 쓰던 page_chars 를 순서 바로잡기용으로 넓힘 — 상자 전체 · 만든 글자 표시 · 글자 번호까지 돌려준다
//
// -in: tp = 텍스트 페이지 / n = 글자 수(count_chars) / text = 쪽 글
//
// -out: (글 위치마다 상자(줄바꿈은 None), 글 위치마다 pdfium 글자 번호)
// -out: error = 맞출 수 없거나 글자 상자 실패면 None
//------------------------------------------------------------------
unsafe fn page_glyphs(a: &Api, tp: TextPage, n: i32, text: &[char])
                      -> Option<(Vec<Option<crate::docmodel::pdforder::Glyph>>, Vec<i32>)> {
    use crate::docmodel::pdforder::Glyph;
    let mut glyphs: Vec<Option<Glyph>> = Vec::with_capacity(text.len());
    let mut index_of: Vec<i32> = Vec::with_capacity(text.len());
    let (mut i, mut pos) = (0i32, 0usize);
    while i < n {
        if pos >= text.len() {
            return None;
        }
        let u = (a.get_unicode)(tp, i);
        let ch = text[pos];
        if ch == '\r' || ch == '\n' {
            glyphs.push(None); // 줄바꿈은 상자 없음
        } else {
            let (mut l, mut r, mut b, mut t) = (0f64, 0f64, 0f64, 0f64);
            if (a.get_char_box)(tp, i, &mut l, &mut r, &mut b, &mut t) == 0 {
                return None;
            }
            let (mut x, mut y) = (0f64, 0f64);
            (a.get_char_origin)(tp, i, &mut x, &mut y);
            let generated = (a.is_generated)(tp, i) == 1; // pdfium 이 만든 글자(낱말 사이 공백 등)
            glyphs.push(Some(Glyph { ch, l, r, b, t, oy: y, generated }));
        }
        index_of.push(i);
        // 상위 서로게이트면 다음 번호(하위)는 같은 글자 — 건너뛴다
        i += if (0xD800..0xDC00).contains(&u) { 2 } else { 1 };
        pos += 1;
    }
    if pos == text.len() { Some((glyphs, index_of)) } else { None }
}

//------------------------------------------------------------------
// 순서를 바로잡은 쪽 글 묶음
// -필드: text  = 새 쪽 글
// -필드: sizes = 새 글 글자 위치마다 글꼴 크기(다시 만든 공백은 0)
// -필드: chars = 표 검출용 글자 위치(줄바꿈 제외, pos 는 새 글 기준)
//------------------------------------------------------------------
struct FixedPage {
    text: String,
    sizes: Vec<f64>,
    chars: Vec<crate::docmodel::pdftable::CharPos>,
    lines: Vec<Option<crate::docmodel::pdfheading::LineStyle>>, // [bong][2026-12-02] 줄마다 글자 모양
}

//------------------------------------------------------------------
// [bong][2026-12-02] 쪽 글 읽기 순서 바로잡기 — pdfium 상자를 읽어 docmodel::pdforder 로 넘긴다
//=> 1) 글 위치마다 상자 · pdfium 글자 번호 읽기(page_glyphs)
//   2) 줄마다 x 순서로 다시 놓기 + NBSP 공백 정리(pdforder::reorder_page)
//   3) 글꼴 크기 · 표 글자 위치를 새 글 위치로 옮기기
//
// -in: tp = 텍스트 페이지 / n = 글자 수 / raw_text = pdfium 쪽 글 / raw_sizes = 글자 번호 순 글꼴 크기
//
// -out: Some(FixedPage) / 위치를 맞출 수 없으면 None(예전 글 그대로 쓴다)
//------------------------------------------------------------------
unsafe fn fix_reading_order(a: &Api, tp: TextPage, n: i32, raw_text: &str, raw_sizes: &[f64], want_styles: bool) -> Option<FixedPage> {
    use crate::docmodel::pdftable::CharPos;
    // 1) 상자 읽기
    let raw_chars: Vec<char> = raw_text.chars().collect();
    let (glyphs, index_of) = page_glyphs(a, tp, n, &raw_chars)?;

    // 2) 줄마다 바로잡기
    let reordered = crate::docmodel::pdforder::reorder_page(&raw_chars, &glyphs);

    // 3) 새 글 · 글꼴 크기 · 표 글자 위치 만들기
    let mut text = String::with_capacity(raw_text.len());
    let mut sizes: Vec<f64> = Vec::with_capacity(reordered.len());
    let mut chars: Vec<CharPos> = Vec::with_capacity(reordered.len());
    for (new_pos, out_char) in reordered.iter().enumerate() {
        text.push(out_char.ch);
        // 옛 글자면 그 글자 번호의 크기, 다시 만든 공백이면 0(공백은 크기 계산에서 빠진다)
        let size = match out_char.src {
            Some(old_pos) => raw_sizes.get(index_of[old_pos] as usize).copied().unwrap_or(0.0),
            None => 0.0,
        };
        sizes.push(size);
        // 표 검출은 줄바꿈을 뺀 글자만 본다(예전 page_chars 와 같음)
        let is_break = out_char.ch == '\r' || out_char.ch == '\n';
        if !is_break {
            // [bong][2026-12-02] 글자 상자 좌우(선 없는 표용) — 옛 글자면 그 상자, 다시 만든 공백이면 가운데 한 점
            let (x0, x1) = match out_char.src.and_then(|old_pos| glyphs[old_pos]) {
                Some(g) => (g.l, g.r),
                None => (out_char.cx, out_char.cx),
            };
            chars.push(CharPos { ch: out_char.ch, cx: out_char.cx, y: out_char.y, pos: new_pos, x0, x1 });
        }
    }
    // 4) [bong][2026-12-02] 줄 모양 — 제목 판정 v2 를 켰을 때만(줄마다 글자 3개만 글꼴을 묻는다)
    let mut lines: Vec<Option<crate::docmodel::pdfheading::LineStyle>> = vec![];
    if want_styles {
        let geoms = crate::docmodel::pdforder::line_geoms(&reordered, &glyphs);
        for geom in geoms {
            let style = geom.map(|g| line_style(a, tp, &g, &index_of));
            lines.push(style);
        }
    }
    Some(FixedPage { text, sizes, chars, lines })
}

//------------------------------------------------------------------
// [bong][2026-12-02] 줄 하나의 글자 모양 — 표본 글자(최대 3개)의 굵기 · 글꼴을 묻고 다수결
//=> 굵게 = 굵기 600 이상, 또는 글꼴 이름이 Bold 류, 또는 ForceBold 표시. 셋 다 모르면 None.
//   글꼴 열쇠는 첫 표본 글자의 글꼴 이름(부분집합 접두어 'ABCDEF+' 뗀 것) 해시.
//
// -in: geom = 줄 범위 · 높이 · 표본(옛 글 위치) / index_of = 옛 글 위치 → pdfium 글자 번호
// -out: LineStyle
//------------------------------------------------------------------
unsafe fn line_style(a: &Api, tp: TextPage, geom: &crate::docmodel::pdforder::LineGeom, index_of: &[i32])
                     -> crate::docmodel::pdfheading::LineStyle {
    let mut bold_votes: i32 = 0;   // 굵다 표
    let mut known_votes: i32 = 0;  // 굵기를 알아낸 표
    let mut font: u32 = 0;
    let mut first_bold: Option<bool> = None; // [bong][2026-12-02] 첫 표본 글자가 굵은지(모르면 None)
    let mut last_bold: Option<bool> = None;  // [bong][2026-12-02] 끝 표본 글자가 굵은지(모르면 None)
    let mut last_is_letter = false;          // [bong][2026-12-02] 끝 표본 글자가 문자인지(각주 번호 · 기호 아님)
    let n_samples = geom.samples.len();
    for (k, old_pos) in geom.samples.iter().enumerate() {
        let index = index_of[*old_pos];
        let (name, flags) = font_name(a, tp, index);
        let weight = (a.font_weight)(tp, index);
        // 굵기 판정 — 굵기 값 · 이름 · ForceBold(글꼴 설명 flags 19번째 비트)
        let force_bold = flags >= 0 && (flags & (1 << 18)) != 0;
        let name_bold = is_bold_name(&name);
        let knows = weight > 0 || !name.is_empty() || flags >= 0;
        let is_bold = weight >= 600 || name_bold || force_bold; // 이 글자가 굵은지
        if knows {
            known_votes += 1;
            if is_bold {
                bold_votes += 1;
            }
            if k == 0 {
                first_bold = Some(is_bold);
            }
            if k + 1 == n_samples {
                last_bold = Some(is_bold);
            }
        }
        if k + 1 == n_samples {
            let code = (a.get_unicode)(tp, index);
            last_is_letter = char::from_u32(code).map(|c| c.is_alphabetic()).unwrap_or(false);
        }
        if k == 0 {
            font = fnv1a(&name);
        }
    }
    let mut bold = if known_votes == 0 { None } else { Some(bold_votes * 2 > known_votes) };
    // [bong][2026-12-02] 태그 PDF 제목 표시 — 첫 표본 글자의 글 객체가 /H1~/H6 안에 있으면 그 단계
    let tag_level = match geom.samples.first() {
        Some(old_pos) => heading_tag_level(a, tp, index_of[*old_pos]),
        None => None,
    };
    //==============================================================
    // [bong][2026-12-02] 굵은 라벨 + 같은 줄 본문(run-in) — `Next Sentence Prediction The next sentence …`
    //=> 굵은 라벨이 길어 표본 셋 중 둘이 굵으면 줄 전체가 굵음으로 잡혀 제목이 되던 것(영문 정답지 bert_p13).
    //   첫 글자는 굵고 끝 글자(문자)는 보통이면 본문이 이어지는 줄이므로 굵지 않음으로 둔다.
    //   끝이 각주 번호 · 기호(`Introduction¹`)인 제목은 끝 글자가 문자가 아니라 해당하지 않는다.
    //==============================================================
    let is_run_in = n_samples >= 3 && first_bold == Some(true) && last_bold == Some(false) && last_is_letter;
    if is_run_in {
        bold = Some(false);
    }
    crate::docmodel::pdfheading::LineStyle {
        height: geom.height as f32,
        bold,
        font,
        x0: geom.x0 as f32,
        x1: geom.x1 as f32,
        top: geom.top as f32,
        bottom: geom.bottom as f32,
        tag_level,
    }
}

//------------------------------------------------------------------
// [bong][2026-12-02] 글자가 태그 PDF 제목 표시(/H1~/H6) 안에 있으면 그 단계
//=> Word 등에서 태그를 달아 내보낸 PDF 는 제목 줄을 `/H2 <</MCID 2>> BDC … EMC` 로 감싼다.
//   번호가 그림으로 박혀(NIST IR 8473) 번호 사다리로 단을 못 나누는 문서도 이 표시로 단을 나눌 수 있다.
// -in : tp = 글 쪽 / index = 글자 번호(pdfium)
// -out: Some(1~6) / 표시가 없거나 못 읽으면 None
//------------------------------------------------------------------
unsafe fn heading_tag_level(a: &Api, tp: TextPage, index: i32) -> Option<u8> {
    let obj = (a.text_get_object)(tp, index);
    if obj.is_null() {
        return None;
    }
    let count = (a.obj_count_marks)(obj);
    for k in 0..count.max(0) {
        let mark = (a.obj_get_mark)(obj, k as c_ulong);
        if mark.is_null() {
            continue;
        }
        // 이름 읽기 — 먼저 길이를 묻고, 그 길이로 읽는다(UTF-16LE, 끝 NUL 포함)
        let mut need: c_ulong = 0;
        if (a.mark_get_name)(mark, std::ptr::null_mut(), 0, &mut need) == 0 || need < 2 {
            continue;
        }
        let mut buf = vec![0u16; (need as usize).div_ceil(2)];
        let mut got: c_ulong = 0;
        if (a.mark_get_name)(mark, buf.as_mut_ptr() as *mut c_void, (buf.len() * 2) as c_ulong, &mut got) == 0 {
            continue;
        }
        let units = ((got as usize) / 2).saturating_sub(1).min(buf.len());
        let name: String = char::decode_utf16(buf[..units].iter().copied()).filter_map(|r| r.ok()).collect();
        // `H1` ~ `H6` 만 (`H` · `Heading` 같은 다른 이름은 역할 지도 없이 알 수 없어 안 씀)
        let bytes = name.as_bytes();
        if bytes.len() == 2 && bytes[0] == b'H' && (b'1'..=b'6').contains(&bytes[1]) {
            return Some(bytes[1] - b'0');
        }
    }
    None
}

// 글자의 글꼴 이름(부분집합 접두어 뗀 것) · 표시(flags, 모르면 -1)
unsafe fn font_name(a: &Api, tp: TextPage, index: i32) -> (String, i32) {
    let mut flags: i32 = -1;
    let need = (a.font_info)(tp, index, std::ptr::null_mut(), 0, &mut flags) as usize;
    if need == 0 {
        return (String::new(), flags);
    }
    let mut buf = vec![0u8; need];
    let got = (a.font_info)(tp, index, buf.as_mut_ptr() as *mut c_void, need as c_ulong, &mut flags) as usize;
    let used = got.min(need).saturating_sub(1); // 끝 NUL 빼기
    let full = String::from_utf8_lossy(&buf[..used]).to_string();
    // 'ABCDEF+NanumGothicBold' → 'NanumGothicBold'
    let name = match full.split_once('+') {
        Some((prefix, rest)) if prefix.len() == 6 => rest.to_string(),
        _ => full,
    };
    (name, flags)
}

// 글꼴 이름이 굵은 글꼴인지 — Bold · Black · Heavy · ExtraBold · SemiBold · HeadLine(HY견고딕 류)
fn is_bold_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    let words = ["bold", "black", "heavy", "headline", "gothic-extra", "gothicextra", "굵은"];
    for word in words {
        if lower.contains(word) {
            return true;
        }
    }
    false
}

// 글꼴 이름 해시(FNV-1a 32비트) — 스타일 열쇠용
fn fnv1a(text: &str) -> u32 {
    let mut hash: u32 = 0x811c9dc5;
    for byte in text.as_bytes() {
        hash ^= *byte as u32;
        hash = hash.wrapping_mul(0x01000193);
    }
    hash
}

//------------------------------------------------------------------
// [bong][2026-12-02] 책갈피(outline) 읽기 — 제목 판정 v2 의 책갈피 우선(설계서 3-6)
//=> 깊이 우선으로 모두 돈다(순환 방지 · 최대 깊이 8). 쪽은 목적지 쪽(1부터, 모르면 0)
//
// -in: path = PDF 경로
// -out: 책갈피 목록(문서 순서) / 열기 실패면 빈 목록
//------------------------------------------------------------------
pub fn read_outline(path: &str) -> Vec<crate::docmodel::pdfheading::OutlineItem> {
    let mut out = vec![];
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(_) => return out,
    };
    let m = match api() {
        Ok(m) => m,
        Err(_) => return out,
    };
    let a = m.lock().unwrap_or_else(|p| p.into_inner());
    unsafe {
        let doc = (a.load_mem)(data.as_ptr() as *const c_void, data.len(), std::ptr::null());
        if doc.is_null() {
            return out;
        }
        let mut seen: std::collections::HashSet<usize> = std::collections::HashSet::new();
        walk_outline(&a, doc, std::ptr::null_mut(), 0, &mut seen, &mut out);
        (a.close_doc)(doc);
    }
    out
}

// 책갈피 한 단 돌기
unsafe fn walk_outline(a: &Api, doc: Doc, parent: *mut c_void, depth: i64, seen: &mut std::collections::HashSet<usize>,
                       out: &mut Vec<crate::docmodel::pdfheading::OutlineItem>) {
    const MAX_DEPTH: i64 = 8;     // 이보다 깊은 책갈피는 보지 않는다
    const MAX_ITEMS: usize = 5000; // 책갈피가 이보다 많으면 그만(속도 방어)
    if depth > MAX_DEPTH {
        return;
    }
    let mut bm = (a.bm_first_child)(doc, parent);
    while !bm.is_null() && out.len() < MAX_ITEMS {
        // 같은 책갈피를 두 번 만나면(순환) 그만
        if !seen.insert(bm as usize) {
            break;
        }
        let title = utf16_value(|buf, len| (a.bm_get_title)(bm, buf as *mut c_void, len));
        let dest = (a.bm_get_dest)(doc, bm);
        let page = if dest.is_null() { 0 } else { (a.dest_page_index)(doc, dest) as i64 + 1 };
        out.push(crate::docmodel::pdfheading::OutlineItem { title: title.trim().to_string(), depth, page: page.max(0) });
        walk_outline(a, doc, bm, depth + 1, seen, out);
        bm = (a.bm_next_sibling)(doc, bm);
    }
}

//------------------------------------------------------------------
// get_text_range(index=0, count=-1) 그대로
//=> 앞뒤에 '텍스트에 안 나오는 글자'가 있으면 범위를 줄인 뒤 FPDFText_GetText 로 읽고
//   UTF-16LE 를 errors="ignore" 로 푼다(짝 없는 서로게이트는 버린다).
//------------------------------------------------------------------
unsafe fn text_range(a: &Api, tp: TextPage, count_all: i32) -> String {
    if count_all <= 0 {
        return String::new();
    }
    let (mut c_start, mut c_end) = (0i32, count_all - 1);
    let (mut l_passive, mut r_passive) = (0i32, 0i32);
    let (t_start, t_end);
    loop {
        if c_start > c_end {
            return String::new();
        }
        let ts = (a.text_index_from_char)(tp, c_start);
        if ts == -1 {
            c_start += 1;
            l_passive += 1;
            continue;
        }
        let te = (a.text_index_from_char)(tp, c_end);
        if te == -1 {
            c_end -= 1;
            r_passive += 1;
            continue;
        }
        t_start = ts;
        t_end = te;
        break;
    }
    let index = l_passive;
    let count = count_all - l_passive - r_passive;
    let in_count = (t_end + 2 - t_start).max(1) as usize;
    let mut buf = vec![0u16; in_count];
    let out_count = (a.get_text)(tp, index, count, buf.as_mut_ptr());
    let used = if out_count > 0 { (out_count as usize - 1).min(buf.len()) } else { 0 };
    char::decode_utf16(buf[..used].iter().copied()).filter_map(|r| r.ok()).collect()
}

//------------------------------------------------------------------
// PDF 속성 묶음 (meta::extract::pdf_meta 용 — pypdfium2 로 읽던 값과 같다)
// -필드: info       = Info 사전 (키, 값) — 값이 빈 것은 뺀다(get_metadata_dict(skip_empty=True))
// -필드: pages      = 쪽 수 / toc = 책갈피 수(깊이 2까지, get_toc(max_depth=2))
// -필드: text_chars = 앞 3쪽 글자 중 공백이 아닌 글자 수(스캔 판정)
//------------------------------------------------------------------
pub struct PdfMeta {
    pub info: Vec<(String, String)>,
    pub pages: i64,
    pub toc: i64,
    pub text_chars: i64,
}

// pypdfium2 ErrorToStr 와 같은 오류 이름
fn err_str(code: u32) -> &'static str {
    match code {
        0 => "Success",
        1 => "Unknown error",
        2 => "File access error",
        3 => "Data format error",
        4 => "Incorrect password error",
        5 => "Unsupported security scheme error",
        6 => "Page not found or content error",
        _ => "Unknown error",
    }
}

//------------------------------------------------------------------
// PDF 속성 읽기 — Info 사전 · 쪽 수 · 책갈피 수 · 앞 3쪽 글자 수
//=> pypdfium2 판과 같은 순서 · 같은 실패 문구로 읽는다.
//    1) 문서 열기 — 쪽 수가 1 미만이면 "Failed to load document (PDFium: …)."
//    2) Title · Author · Subject · Keywords · Creator · Producer · CreationDate · ModDate 중
//       Python 이 쓰는 여섯 개만 FPDF_GetMetaText 로(UTF-16LE 엄격 풀기 — 틀리면 실패)
//    3) 책갈피 — 같은 책갈피를 다시 만나면 멈춘다(순환 참조), 깊이 0 · 1 만 센다
//    4) 앞 3쪽 get_text_range() 에서 공백(파이썬 \s)을 뺀 글자 수
//
// -in: path = PDF 경로
//
// -out: Ok(PdfMeta)
// -out: error = DLL 적재 실패 · 열기 실패 · 쪽 열기 실패면 Err("PdfiumError: …" 꼴)
//------------------------------------------------------------------
pub fn meta_info(path: &str) -> Result<PdfMeta, String> {
    let data = std::fs::read(path).map_err(|e| format!("OSError: {}", e))?;
    let m = api()?;
    let a = m.lock().unwrap_or_else(|p| p.into_inner());
    unsafe {
        let doc = (a.load_mem)(data.as_ptr() as *const c_void, data.len(), std::ptr::null());
        if doc.is_null() || (a.page_count)(doc) < 1 {
            let code = (a.last_error)();
            if !doc.is_null() {
                (a.close_doc)(doc);
            }
            return Err(format!("PdfiumError: Failed to load document (PDFium: {}).", err_str(code)));
        }
        let res = (|| -> Result<PdfMeta, String> {
            let mut info = vec![];
            for key in ["Title", "Author", "Creator", "Producer", "CreationDate", "ModDate"] {
                let k = format!("{}\0", key);
                let n = (a.get_meta_text)(doc, k.as_ptr() as *const i8, std::ptr::null_mut(), 0);
                if n <= 2 {
                    continue;
                }
                let mut buf = vec![0u8; n as usize];
                (a.get_meta_text)(doc, k.as_ptr() as *const i8, buf.as_mut_ptr() as *mut c_void, n);
                let units: Vec<u16> = buf[..n as usize - 2].chunks(2)
                    .map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect();
                if (n as usize - 2) % 2 != 0 {
                    return Err("UnicodeDecodeError: 'utf-16-le' codec can't decode byte: truncated data".into());
                }
                let s: String = char::decode_utf16(units.iter().copied()).collect::<Result<String, _>>()
                    .map_err(|_| "UnicodeDecodeError: 'utf-16-le' codec can't decode bytes: illegal UTF-16 surrogate".to_string())?;
                if !s.is_empty() {
                    info.push((key.to_string(), s));
                }
            }
            let pages = (a.page_count)(doc) as i64;
            // 책갈피 수 — get_toc(max_depth=2)
            let mut seen: std::collections::HashSet<usize> = std::collections::HashSet::new();
            fn walk(a: &Api, doc: Doc, parent: *mut c_void, level: i32, seen: &mut std::collections::HashSet<usize>) -> i64 {
                let mut n = 0;
                let mut bm = unsafe { (a.bm_first_child)(doc, parent) };
                while !bm.is_null() {
                    if !seen.insert(bm as usize) {
                        break;
                    }
                    n += 1;
                    if level < 1 {
                        n += walk(a, doc, bm, level + 1, seen);
                    }
                    bm = unsafe { (a.bm_next_sibling)(doc, bm) };
                }
                n
            }
            let toc = walk(&a, doc, std::ptr::null_mut(), 0, &mut seen);
            let mut chars = 0i64;
            for i in 0..pages.min(3) {
                let page = (a.load_page)(doc, i as i32);
                if page.is_null() {
                    return Err("PdfiumError: Failed to load page.".into());
                }
                let tp = (a.text_load)(page);
                if tp.is_null() {
                    (a.close_page)(page);
                    return Err("PdfiumError: Failed to load text page.".into());
                }
                let n = (a.count_chars)(tp);
                let t = text_range(&a, tp, n);
                // 공백만 있는 글자층은 스캔본과 같으니 공백을 빼고 센다
                chars += t.chars().filter(|c| !crate::pyutil::is_space(*c)).count() as i64;
                (a.text_close)(tp);
                (a.close_page)(page);
            }
            Ok(PdfMeta { info, pages, toc, text_chars: chars })
        })();
        (a.close_doc)(doc);
        res
    }
}

//------------------------------------------------------------------
// pdfium 을 쓸 수 있는가 (status·진단용)
//------------------------------------------------------------------
pub fn available() -> Result<(), String> {
    api().map(|_| ())
}

// 시험용 빈 쪽 — 다른 모듈의 시험이 PageText 를 만들 때 쓴다
#[cfg(test)]
pub fn read_pages_empty_for_test() -> PageText {
    PageText::empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    // 쪽 좌표 [왼, 아래, 오른, 위] 로 글 하나 만들기
    fn at(text: &str, left: f32, top: f32) -> ExtraText {
        ExtraText { kind: ExtraKind::FreeText, text: text.into(), hidden: false, rect: [left, top - 10.0, left + 50.0, top] }
    }

    // 위 → 아래(위쪽 변이 큰 것 먼저), 같은 높이(2pt 안)면 왼 → 오른
    #[test]
    fn extra_order_is_top_down_left_right() {
        let mut v = vec![at("아래", 10.0, 100.0), at("위 오른", 300.0, 700.4), at("위 왼", 20.0, 700.0)];
        sort_extra(&mut v);
        let got: Vec<&str> = v.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(got, vec!["위 왼", "위 오른", "아래"]);
    }

    // \r\n · \r 줄바꿈을 \n 으로, 앞뒤 공백 떼기
    #[test]
    fn clean_extra_normalizes_newlines() {
        assert_eq!(clean_extra("  가\r\n나\r다 \n"), "가\n나\n다");
    }
}

