//------------------------------------------------------------------
// 파서·OCR 옵션 (설계서 §7 "열 때 옵션")
//=> SimpleRAG 의 config::cfg() 자리를 대신한다. 옮겨 온 코드가 `crate::config::cfg().ocr` 처럼
//   그대로 읽을 수 있게 같은 필드 이름을 쓴다.
//    1) 프로세스에 옵션 한 벌(sdp_open 이 정한다) — 핸들 여러 개는 같은 옵션을 함께 쓴다
//    2) 호출마다 덮어쓰기(call_opts.ocr.enabled)는 스레드별로 — 그 호출이 도는 스레드에서만 보인다
//------------------------------------------------------------------

use std::cell::Cell;
use std::sync::{Arc, RwLock};

// 추출 결과가 바뀌는 코드 변경마다 올린다 — 호스트는 이 값으로 재인덱싱을 판정한다(SimpleRAG BLOCKS_VERSION)
// 6 = OCR 구조 분석(ocr.layout) 기본 켬 — 스캔 문서 블록이 바뀐다(2026-11-17)
// 7 = 본문 밖 글(extra_text) 기본 켬 — PDF 글상자 · 서식 칸 · docx 메모 · SmartArt 블록이 더해진다(2026-11-18)
// 8 (0.5.0) = docx 목록 스타일("List Bullet" · "List Number n")만 쓴 문단을 list_item 으로
// 9 (0.5.1) = [bong][2026-12-02] PDF 글자층 줄 안 읽기 순서(글꼴 묶음 → x 순서) · 겹친 공백 정리 — PDF 블록 글이 바뀐다
// 10 (0.6.0) = [bong][2026-12-02] PDF 구조 개선 — 제목 판정 v2(기본 style) · caption · 상자 묶기 · 점선/가로선 · 선 없는 표 ·
//      쪽 안 읽기 순서 · 공백 접기. PDF 블록의 종류(제목 · 캡션 늘어남) · 순서 · 글(상자 묶음 · 공백)이 바뀐다
// 11 (0.7.0) = [bong][2026-12-05] PDF 조문 문서(규정 · 지침 · 학칙) 갈래 — 줄 머리 `제N조(제목)` 을 제목으로 떼고
//      본문은 문단으로, `1.` `가.` `①` 은 목록으로 내림 · 흰 채움 사각형을 상자 선에서 뺌. 규정류 PDF 블록이 바뀐다
// 12 (0.8.0) = [bong][2026-12-31] SDP-001 HWP 를 평문이 아니라 블록(표 · 머리말 · 개요)으로 · SDP-002 HWP · HWPX · DOC · DOCX 의
//      `제N조(제목)` 을 제목으로 나눔 · 출력 도장에 밀린 PDF 쪽 번호를 page_number 로. HWP 전부와 조문 문서의 블록이 바뀐다
pub const BLOCKS_VERSION: i64 = 12;

//------------------------------------------------------------------
// 옵션 한 벌
// -필드: ocr                = OCR 켬(기본 true). 모델 파일이 없으면 켜져 있어도 꺼진 것처럼 동작
// -필드: ocr_images         = 그림 파일도 OCR (ocr 이 꺼지면 함께 꺼진 것으로 본다)
// -필드: ocr_inline         = true = 파싱 안에서 바로 OCR / false = 캐시만 보고 남은 쪽을 알려 줌(deferred)
// -필드: ocr_dir            = OCR 모델 폴더
// -필드: ocr_cache_dir      = OCR 캐시 폴더(None 이면 프로세스 메모리에만)
// -필드: ocr_threads        = ONNX 계산 스레드 수
// -필드: ocr_max_pages      = 문서 하나에서 OCR 할 최대 쪽 수
// -필드: ocr_layout         = OCR 줄 구조 분석(다단·문단·제목·목록·머리말) — 끄면 줄 하나가 문단 하나(OCR 구조분석 1단계 설계서)
// -필드: ocr_arena          = OCR 세션 메모리 아레나 켬 + 실행마다 줄이기(OCR 속도개선 설계서 3장). false 면 아레나 끔(0.1.0 과 같음)
// -필드: ocr_page_cap       = A4 보다 큰 PDF 쪽 · 그림 파일을 A4 크기(200dpi 기준 2339×1654)로 줄여 OCR (설계서 4장)
// -필드: ocr_image_cap      = 그림 파일에도 위 상한을 쓰나(기본 false — 4K 화면 캡처 작은 글자가 나빠짐. ocr_page_cap 이 켜져 있을 때만 뜻이 있다)
// -필드: ocr_page_up        = A4 보다 작은 PDF 쪽(A5 · A6 등)을 최대 1.4배 해상도로 그려 OCR (OCR 쪽방향보정 설계서 5장). 그림 파일은 해당 없음
// -필드: ocr_orient         = 쪽 방향 판별 · 보정 — 누운 · 뒤집힌 스캔 쪽을 바로 세워 OCR (OCR 쪽방향보정 설계서). false 면 이전과 같음
// -필드: ocr_orient_flip    = 선 쪽도 뒤집힘(180°)을 확인하나(기본 false) — 끄면 누운 쪽(90 · 270°)만 판별해 바로 선 쪽에 붙는 시간이 0
// -필드: pdf_tables         = PDF 테두리 표 검출
// -필드: pdf_infer_headings = PDF 제목 판정 방식 — [bong][2026-12-02] Style(기본, 글자 모양 + 번호 패턴 점수제 · 캡션) ·
//                             Size(0.5.1 까지의 글자 크기 1.12배 규칙) · Off(끔). JSON 값 "style" · "size" · true(= "size") · false
// -필드: pdf_borderless_tables = [bong][2026-12-02] 선을 긋지 않은 표를 글 배치(세로 빈 띠)로 찾기(기본 true)
// -필드: pdf_reading_order  = [bong][2026-12-02] 쪽 안 줄을 배치 순서(2단은 왼쪽 단 먼저)로 다시 놓기(기본 true, 제목 판정 style 일 때)
// -필드: pdf_article_headings = [bong][2026-12-05] 조문 문서(규정 · 지침)면 줄 머리 `제N조(제목)` 을 제목으로 떼고
//                               `1.` `가.` `①` 은 눈에 띌 때만 제목(기본 true, 제목 판정 style 일 때)
// -필드: pdf_boxes          = [bong][2026-12-02] PDF 테두리 상자(표가 아닌 1열 틀) 글을 블록 하나로 묶기(기본 true)
// -필드: hwp_structure      = [bong][2026-12-31] SDP-001 HWP5(.hwp)를 블록(표 · 머리말 · 각주 · 개요)으로 읽기(기본 true).
//                             false 면 0.7.0 처럼 평문(format = "legacy")
// -필드: article_headings   = [bong][2026-12-31] SDP-002 HWP · HWPX · DOC · DOCX 조문 문서의 `제N조(제목)` 을 제목으로 떼기(기본 true).
//                             PDF 는 위 pdf_article_headings 를 쓴다
// -필드: extra_text         = 본문 밖 글 읽기(기본 true) — PDF 글상자(숨김 포함) · 서식 칸 값 · docx 메모 · pptx/docx SmartArt
//                             (본문밖글읽기 설계서). false 면 0.1.x 와 같은 본문
// -필드: cso_snf            = 문서 보안(DRM) 풀기 도구 경로(없으면 SIMPLERAG_SNF_EXE 환경변수)
// -필드: pdfium_path        = pdfium.dll 경로(None 이면 DLL·exe 옆)
// -필드: ort_path           = onnxruntime.dll 경로(None 이면 ORT_DYLIB_PATH 또는 exe 옆)
// -필드: chunk              = 청킹 기본값(0.3.0~, 블록청킹 설계서) — 켜는 것은 호출마다(call_opts.chunk)
//------------------------------------------------------------------
//------------------------------------------------------------------
// [bong][2026-12-02] PDF 제목 판정 방식 (PDF구조개선 설계서 3-7)
// -값: Off   = 제목 판정 안 함(정규식 폴백만)
// -값: Size  = 0.5.1 까지의 규칙 — 본문보다 1.12배 큰 짧은 줄
// -값: Style = 제목 판정 v2 — 글자 모양 + 번호 사다리 + 캡션(docmodel::pdfheading)
//------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadingMode {
    Off,
    Size,
    Style,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub ocr: bool,
    pub ocr_images: bool,
    pub ocr_inline: bool,
    pub ocr_dir: String,
    pub ocr_cache_dir: Option<String>,
    pub ocr_threads: i64,
    pub ocr_max_pages: i64,
    pub ocr_layout: bool,
    pub ocr_arena: bool,
    pub ocr_page_cap: bool,
    pub ocr_image_cap: bool,
    pub ocr_page_up: bool,
    pub ocr_orient: bool,
    pub ocr_orient_flip: bool,
    pub pdf_tables: bool,
    pub pdf_infer_headings: HeadingMode,
    pub pdf_boxes: bool,
    pub pdf_borderless_tables: bool,
    pub pdf_reading_order: bool,
    pub pdf_article_headings: bool, // [bong][2026-12-05] 조문 문서 제목 갈래
    pub hwp_structure: bool,    // [bong][2026-12-31] SDP-001 HWP 구조 읽기
    pub article_headings: bool, // [bong][2026-12-31] SDP-002 PDF 밖 형식의 조문 제목
    pub extra_text: bool,
    pub cso_snf: Option<String>,
    pub pdfium_path: Option<String>,
    pub ort_path: Option<String>,
    pub chunk: crate::chunk::ChunkConf,
}

impl Default for Options {
    //------------------------------------------------------------------
    // 기본 옵션 — SimpleRAG config.yaml 기본값과 같게(설계서 §7)
    //=> OCR 켬 · 그림 켬 · inline · 스레드 4 · 최대 100쪽 · OCR 구조 분석 켬 · 표 검출 켬 · 제목 추론 끔
    //
    // -in: 없음
    //
    // -out: Options = 기본값
    // -out: error = 예외 없음
    //------------------------------------------------------------------
    fn default() -> Self {
        // OCR 모델 — DLL 옆 models\ocr (SimpleRAG 처럼 DLL 이 exe 옆에 있으면 exe 옆과 같다)
        let models = lib_dir().join("models").join("ocr");
        Options {
            ocr: true,
            ocr_images: true,
            ocr_inline: true,
            ocr_dir: models.to_string_lossy().into_owned(),
            ocr_cache_dir: None,
            ocr_threads: 4,
            ocr_max_pages: 100,
            // 다단 실문서 검증(2026-11-17) 후 기본 켬 — 끄면 이전(블록 버전 5)과 글자 하나까지 같다
            ocr_layout: true,
            // OCR 속도개선(2026-11-17) — 335쪽 연속 처리 쪽당 4.02→2.68초, 쥔 메모리는 쌓이지 않음
            ocr_arena: true,
            // 큰 쪽 상한 — 글자 F1 차이 0.0015, 큰 쪽 검출 −45% · 최대 메모리 −650MB
            ocr_page_cap: true,
            // 그림 파일은 끔 — 4K 화면 캡처를 줄이면 작은 글자 정확도가 0.958→0.913 으로 떨어졌다(2026-11-17 실측)
            ocr_image_cap: false,
            // 작은 쪽 확대 — A6 쪽(soak_a) 8쪽 실측: ×1.4 에서 글자 +14% · 시간 +31%, 그 위로는 글자 +3% 뿐(2026-11-17)
            ocr_page_up: true,
            // 쪽 방향 보정 — 반대로 누운 · 뒤집힌 쪽은 글자 16~25%만 읽히던 것을 바로 세워 읽는다(2026-11-17 실측)
            ocr_orient: true,
            // 뒤집힘 확인은 끔 — 켜면 바로 선 쪽마다 0.02~0.31초(글 적은 쪽 +16~26%)가 붙는다. 뒤집힌 스캔은 드물다
            ocr_orient_flip: false,
            pdf_tables: true,
            // [bong][2026-12-02] 제목 판정 v2 기본 켬 — 꺼져 있으면 개선이 기본 사용자에게 가지 않는다(설계서 8 · 정할 것 1)
            pdf_infer_headings: HeadingMode::Style,
            // [bong][2026-12-02] 상자 묶기 기본 켬 — 단계 상자 · 글 상자를 블록 하나로(설계서 4장 · 8장)
            pdf_boxes: true,
            // [bong][2026-12-02] 선 없는 표(글 배치로 칸 나누기) 기본 켬
            pdf_borderless_tables: true,
            // [bong][2026-12-02] 쪽 안 줄을 배치(XY 자르기)로 다시 놓기 기본 켬 — 2단 · 캡션 · 각주 순서
            pdf_reading_order: true,
            // [bong][2026-12-05] 조문 문서(규정 · 지침) 제목 갈래 기본 켬
            pdf_article_headings: true,
            // [bong][2026-12-31] SDP-001 HWP 구조 읽기 기본 켬 — 끄면 0.7.0 과 같은 평문
            hwp_structure: true,
            // [bong][2026-12-31] SDP-002 PDF 밖 형식의 조문 제목 기본 켬
            article_headings: true,
            // 사이냅(snf)이 읽는 본문 밖 글을 같이 읽는다 — 두 엔진의 본문을 맞춘다(2026-11-18 사이냅 비교)
            extra_text: true,
            cso_snf: std::env::var("SIMPLERAG_SNF_EXE").ok().filter(|s| !s.is_empty()),
            pdfium_path: None,
            ort_path: None,
            // 청킹 기본값 — SimpleRAG config.yaml chunk.* 와 같은 크기, 토크나이저는 호스트가 준다
            chunk: crate::chunk::ChunkConf::default(),
        }
    }
}

static OPTS: RwLock<Option<Arc<Options>>> = RwLock::new(None);

// 운영체제별 런타임 라이브러리 파일 이름 (Windows .dll / 리눅스 lib*.so / macOS lib*.dylib)
// [bong][2026-11-30] macOS 는 libpdfium.dylib 를 찾도록 추가.
// => 전에는 macOS 에서도 libpdfium.so 를 찾아서 PDF 가 모두 -3(적재 실패)으로 끝났다.
// => 파일은 third_party/pdfium/macos-arm64/libpdfium.dylib (pypdfium2 5.13.0 휠, pdfium-binaries chromium/7999 — Windows 와 같은 빌드)
pub const PDFIUM_LIB: &str = if cfg!(windows) {
    "pdfium.dll" // Windows
} else if cfg!(target_os = "macos") {
    "libpdfium.dylib" // [bong][2026-11-30] macOS (Apple Silicon)
} else {
    "libpdfium.so" // 리눅스
};
// [bong][2026-11-30] macOS 는 libonnxruntime.dylib 를 찾도록 추가.
// => 전에는 macOS 에서도 libonnxruntime.so 를 찾아서 OCR 이 꺼진 것처럼 동작했다.
// => 파일은 third_party/onnxruntime/macos-arm64/libonnxruntime.dylib (PyPI onnxruntime 1.29.0 macOS arm64 휠 — Windows 와 같은 판)
pub const ORT_LIB: &str = if cfg!(windows) {
    "onnxruntime.dll" // Windows
} else if cfg!(target_os = "macos") {
    "libonnxruntime.dylib" // [bong][2026-11-30] macOS (Apple Silicon)
} else {
    "libonnxruntime.so" // 리눅스
};

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleExW(flags: u32, name: *const u16, module: *mut *mut std::ffi::c_void) -> i32;
    fn GetModuleFileNameW(module: *mut std::ffi::c_void, buf: *mut u16, size: u32) -> u32;
}

// dladdr 가 채우는 정보(glibc Dl_info)
#[cfg(unix)]
#[repr(C)]
struct DlInfo {
    dli_fname: *const std::ffi::c_char,
    dli_fbase: *mut std::ffi::c_void,
    dli_sname: *const std::ffi::c_char,
    dli_saddr: *mut std::ffi::c_void,
}

#[cfg(unix)]
#[link(name = "dl")]
extern "C" {
    fn dladdr(addr: *const std::ffi::c_void, info: *mut DlInfo) -> std::ffi::c_int;
}

//------------------------------------------------------------------
// 이 함수가 들어 있는 모듈 파일 경로 — 리눅스(dladdr)
//
// -in: 없음
//
// -out: Some(libstruct_docparse.so 또는 exe 경로) / None
// -out: error = 예외 없음
//------------------------------------------------------------------
#[cfg(unix)]
fn module_path() -> Option<std::path::PathBuf> {
    unsafe {
        let mut info: DlInfo = std::mem::zeroed();
        if dladdr(module_path as *const std::ffi::c_void, &mut info) == 0 || info.dli_fname.is_null() {
            return None;
        }
        let s = std::ffi::CStr::from_ptr(info.dli_fname).to_string_lossy().into_owned();
        // 상대 경로로 적재했으면 지금 폴더 기준으로 바꾼다
        std::path::absolute(s).ok()
    }
}

//------------------------------------------------------------------
// 이 함수가 들어 있는 모듈 파일 경로 — Windows(GetModuleHandleExW)
//
// -in: 없음
//
// -out: Some(struct_docparse.dll 또는 exe 경로) / None
// -out: error = 예외 없음
//------------------------------------------------------------------
#[cfg(windows)]
fn module_path() -> Option<std::path::PathBuf> {
    unsafe {
        // FROM_ADDRESS(4) | UNCHANGED_REFCOUNT(2) — 참조 수는 늘리지 않는다
        let mut m: *mut std::ffi::c_void = std::ptr::null_mut();
        let addr = module_path as *const () as *const u16;
        if GetModuleHandleExW(6, addr, &mut m) == 0 || m.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let n = GetModuleFileNameW(m, buf.as_mut_ptr(), buf.len() as u32) as usize;
        if n == 0 || n >= buf.len() {
            return None;
        }
        Some(std::path::PathBuf::from(String::from_utf16_lossy(&buf[..n])))
    }
}

//------------------------------------------------------------------
// 이 코드가 들어 있는 모듈(struct_docparse.dll, 또는 정적으로 묶인 exe)의 폴더
//=> 기본 런타임(pdfium.dll · onnxruntime.dll)과 OCR 모델은 "DLL 옆"에서 찾는다(설계서 §7).
//   exe 폴더를 쓰면 다른 프로그램(예: python.exe)에서 불렀을 때 엉뚱한 곳 — 시스템 폴더의 다른 버전
//   onnxruntime.dll — 을 집는다(2026-11-16 파이썬 래퍼 시험에서 1.17 을 집어 OCR 실패).
//    1) 이 코드가 든 모듈 파일 경로를 얻는다(Windows GetModuleHandleExW · 리눅스 dladdr)
//    2) 그 경로에서 폴더를 뗀다
//
// -in: 없음
//
// -out: 폴더 경로 (실패하면 exe 폴더)
// -out: error = 예외 없음
//------------------------------------------------------------------
pub fn lib_dir() -> std::path::PathBuf {
    static DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        module_path().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_else(crate::pyutil::exe_dir)
    }).clone()
}

thread_local! {
    // 이 스레드에서만 보이는 OCR 켬/끔 덮어쓰기(호출마다 옵션)
    static OCR_OVERRIDE: Cell<Option<bool>> = const { Cell::new(None) };
}

//------------------------------------------------------------------
// 지금 옵션 읽기 (옮겨 온 코드의 cfg() 자리)
//=> 1) 정한 옵션이 없으면 기본값
//   2) 이 스레드에 OCR 덮어쓰기가 있으면 그 값으로 바꾼 사본을 돌려준다
//
// -in: 없음
//
// -out: Arc<Options> = 지금 옵션
// -out: error = 예외 없음(잠금이 깨져도 안의 값을 쓴다)
//------------------------------------------------------------------
pub fn cfg() -> Arc<Options> {
    let base = {
        let g = OPTS.read().unwrap_or_else(|p| p.into_inner());
        g.clone()
    };
    let base = base.unwrap_or_else(|| Arc::new(Options::default()));
    match OCR_OVERRIDE.with(|c| c.get()) {
        Some(on) if on != base.ocr => {
            let mut o = (*base).clone();
            o.ocr = on;
            Arc::new(o)
        }
        _ => base,
    }
}

//------------------------------------------------------------------
// 옵션 바꾸기 — sdp_open · sdp_set_option 이 부른다
//
// -in: o = 새 옵션
//
// -out: 없음
// -out: error = 예외 없음
//------------------------------------------------------------------
pub fn set(o: Options) {
    *OPTS.write().unwrap_or_else(|p| p.into_inner()) = Some(Arc::new(o));
}

//------------------------------------------------------------------
// 이 스레드에서만 OCR 켬/끔을 덮어쓰고 f 를 돈다 (호출마다 옵션)
//=> 끝나면(패닉이어도) 원래 값으로 되돌린다.
//
// -in: on = Some(켬/끔) / None 이면 덮어쓰지 않음
// -in: f  = 그동안 할 일
//
// -out: f 의 결과
// -out: error = f 의 패닉은 그대로 전파(되돌리기는 한다)
//------------------------------------------------------------------
pub fn with_ocr_override<T>(on: Option<bool>, f: impl FnOnce() -> T) -> T {
    // 패닉이 나도 덮어쓰기를 되돌리는 지킴이
    struct Reset(Option<bool>);
    impl Drop for Reset {
        fn drop(&mut self) {
            let v = self.0;
            OCR_OVERRIDE.with(|c| c.set(v));
        }
    }
    let prev = OCR_OVERRIDE.with(|c| c.replace(on.or(c.get())));
    let _r = Reset(prev);
    f()
}
