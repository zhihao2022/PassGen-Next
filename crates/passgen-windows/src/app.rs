//! 原生 Win32 GUI（单窗口精简中文界面，仅 windows-sys）。
//!
//! 安全要点：真密码只存于 `Option<Zeroizing<String>>`；显示区为不可编辑
//! `STATIC`，隐藏态恒显示固定圆点串（不含真实密码或其长度信息），仅显示态
//! 才把真密码写入该控件；参数变更/重新生成/关闭窗口时立即清空显示并 drop
//! 旧密码（`Zeroizing` 擦除）。本模块不写文件/日志、不输出密码到 Debug。

use std::ffi::c_void;
use std::ptr::null_mut;
use std::time::{Duration, Instant};

use passgen_core::{
    entropy_bits, generate, strength_for_entropy, Config, PassgenError, MAX_LENGTH, MIN_LENGTH,
};
use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontW, DeleteObject, UpdateWindow, CLIP_DEFAULT_PRECIS, COLOR_WINDOW, DEFAULT_CHARSET,
    DEFAULT_PITCH, DEFAULT_QUALITY, FW_NORMAL, HBRUSH, HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::SS_LEFT;
use windows_sys::Win32::System::WindowsProgramming::MulDiv;
use windows_sys::Win32::UI::Controls::{
    InitCommonControlsEx, BST_CHECKED, BST_UNCHECKED, ICC_BAR_CLASSES, ICC_STANDARD_CLASSES,
    INITCOMMONCONTROLSEX, TBM_SETPOS, TBM_SETRANGE, TBS_AUTOTICKS, TB_BOTTOM, TB_ENDTRACK,
    TB_LINEDOWN, TB_LINEUP, TB_PAGEDOWN, TB_PAGEUP, TB_THUMBPOSITION, TB_THUMBTRACK, TB_TOP,
    TRACKBAR_CLASS, WC_BUTTON, WC_COMBOBOX, WC_EDIT, WC_STATIC,
};
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus, VK_ESCAPE};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetSystemMetrics, GetWindowLongPtrW, IsDialogMessageW, KillTimer, LoadCursorW, LoadIconW,
    MessageBoxW, PostQuitMessage, RegisterClassExW, SendMessageW, SetTimer, SetWindowLongPtrW,
    SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage, BM_GETCHECK, BM_SETCHECK,
    BN_CLICKED, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CBN_SELCHANGE, CBS_DROPDOWNLIST,
    CBS_HASSTRINGS, CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CREATESTRUCTW, CS_HREDRAW,
    CS_VREDRAW, EN_CHANGE, EN_KILLFOCUS, ES_AUTOHSCROLL, GWLP_USERDATA, HMENU, IDCANCEL, IDC_ARROW,
    IDOK, MB_ICONERROR, MB_ICONWARNING, MB_OK, MINMAXINFO, MSG, SM_CXSCREEN, SM_CYSCREEN,
    SWP_NOACTIVATE, SWP_NOZORDER, SW_SHOW, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_DESTROY,
    WM_DPICHANGED, WM_GETMINMAXINFO, WM_GETTEXT, WM_GETTEXTLENGTH, WM_HSCROLL, WM_KEYDOWN,
    WM_NCCREATE, WM_SETFONT, WM_SIZE, WM_TIMER, WM_USER, WNDCLASSEXW, WS_BORDER, WS_CHILD,
    WS_CLIPSIBLINGS, WS_DISABLED, WS_OVERLAPPEDWINDOW, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
use zeroize::Zeroizing;

// windows-sys 0.59 未导出 TBM_GETPOS；SDK 定义为 (WM_USER)。
const TBM_GETPOS: u32 = WM_USER;

const ID_LENGTH_EDIT: isize = 1001;
const ID_CHK_UPPER: isize = 1002;
const ID_CHK_LOWER: isize = 1003;
const ID_CHK_DIGITS: isize = 1004;
const ID_CHK_SYMBOLS: isize = 1005;
const ID_CHK_EXCLUDE: isize = 1006;
const ID_CHK_REQUIRE: isize = 1007;
const ID_CHK_SHOW: isize = 1008;
const ID_BTN_GENERATE: isize = 1009;
const ID_BTN_COPY: isize = 1010;
const ID_TIMEOUT_COMBO: isize = 1011;
const ID_TRACKBAR: isize = 1012;
const ID_PASSWORD_DISPLAY: isize = 1013;

const TIMER_ID: usize = 1;
const CLASS_NAME: &str = "PassGenNextMainWindow";
const WINDOW_TITLE: &str = "PassGen-Next 密码生成器";
/// 隐藏态显示的固定圆点串：不含真实密码，也不泄露其长度。
const HIDDEN_DOTS: &str = "••••••••••••";
const COMBO_TIMEOUTS_SECS: [u64; 3] = [15, 30, 60];

struct AppState {
    config: Config,
    password: Option<Zeroizing<String>>,
    show_password: bool,
    dpi: u32,
    font: HFONT,
    clipboard_token: Option<crate::clipboard::ClipboardToken>,
    clipboard_copied_at: Option<Instant>,
    clipboard_timeout_secs: u64,
    /// 同步控件时置位，防止程序化 SetWindowText/TBM_SETPOS 同步回送的
    /// EN_CHANGE / WM_HSCROLL 通知递归处理。
    updating: bool,
    hwnd_length_label: HWND,
    hwnd_trackbar: HWND,
    hwnd_length_edit: HWND,
    hwnd_upper: HWND,
    hwnd_lower: HWND,
    hwnd_digits: HWND,
    hwnd_symbols: HWND,
    hwnd_exclude: HWND,
    hwnd_require: HWND,
    hwnd_password_label: HWND,
    hwnd_password_display: HWND,
    hwnd_show: HWND,
    hwnd_generate: HWND,
    hwnd_copy: HWND,
    hwnd_timeout_label: HWND,
    hwnd_timeout_combo: HWND,
    hwnd_entropy: HWND,
    hwnd_status: HWND,
}

impl AppState {
    fn new() -> Self {
        Self {
            config: Config::default(),
            password: None,
            show_password: false,
            dpi: 96,
            font: null_mut(),
            clipboard_token: None,
            clipboard_copied_at: None,
            clipboard_timeout_secs: 30,
            updating: false,
            hwnd_length_label: null_mut(),
            hwnd_trackbar: null_mut(),
            hwnd_length_edit: null_mut(),
            hwnd_upper: null_mut(),
            hwnd_lower: null_mut(),
            hwnd_digits: null_mut(),
            hwnd_symbols: null_mut(),
            hwnd_exclude: null_mut(),
            hwnd_require: null_mut(),
            hwnd_password_label: null_mut(),
            hwnd_password_display: null_mut(),
            hwnd_show: null_mut(),
            hwnd_generate: null_mut(),
            hwnd_copy: null_mut(),
            hwnd_timeout_label: null_mut(),
            hwnd_timeout_combo: null_mut(),
            hwnd_entropy: null_mut(),
            hwnd_status: null_mut(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClearOutcome {
    Cleared,
    NotOwned,
    Failed,
    None,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0u16)).collect()
}

/// 敏感文本专用：编码进 `Zeroizing` 缓冲，释放时擦除（供显示真密码时使用）。
fn wide_zeroizing(text: &str) -> Zeroizing<Vec<u16>> {
    Zeroizing::new(wide(text))
}

/// 小型 helper：MulDiv 包装。安全前提：调用方仅传小数值（坐标/字号，千级以内）
/// 与非零分母，乘积远未溢出 i32。
fn mul_div(number: i32, numerator: i32, denominator: i32) -> i32 {
    if denominator == 0 {
        return number;
    }
    // SAFETY: 见函数注释，纯整数运算不解引用指针。
    unsafe { MulDiv(number, numerator, denominator) }
}

fn scale(value: i32, dpi: u32) -> i32 {
    let dpi = if dpi == 0 { 96 } else { dpi };
    mul_div(value, dpi as i32, 96)
}

fn loword(value: usize) -> u16 {
    (value & 0xFFFF) as u16
}

fn hiword(value: usize) -> u16 {
    ((value >> 16) & 0xFFFF) as u16
}

/// 调用方责任：hwnd 须为已创建控件的有效句柄；指针型 lparam 须指向本次
/// 调用期间存活且满足该消息读写约定的内存。此包装把窗口过程重入风险
/// 限定在标准控件消息内（不回调本窗口 wnd_proc）。
fn send_message(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if hwnd.is_null() {
        return 0;
    }
    // SAFETY: 前提见函数文档。
    unsafe { SendMessageW(hwnd, msg, wparam, lparam) }
}

fn set_text(hwnd: HWND, text: &str) {
    if hwnd.is_null() {
        return;
    }
    let buf = wide(text);
    // SAFETY: buf 以 NUL 结尾且在调用期间存活于本函数栈上；SetWindowTextW 只读该字符串。
    let _ = unsafe { SetWindowTextW(hwnd, buf.as_ptr()) };
}

/// 敏感文本专用 set_text：宽字符副本放 `Zeroizing`，调用后立即擦除释放。
/// 仅供密码显示区写入真密码时使用；其余非敏感标签仍用 `set_text`。
fn set_text_sensitive(hwnd: HWND, text: &str) {
    if hwnd.is_null() {
        return;
    }
    let buf = wide_zeroizing(text);
    // SAFETY: buf 以 NUL 结尾且在调用期间存活；SetWindowTextW 只读该字符串。
    let _ = unsafe { SetWindowTextW(hwnd, buf.as_ptr()) };
}

/// 读取（非敏感）编辑框文本。仅用于长度数值框，禁止用于密码显示控件。
/// 注意：GetWindowTextLengthW 对 EDIT 子控件返回 0（实测），故必须用
/// WM_GETTEXTLENGTH/WM_GETTEXT 消息读取，此为控件文本的规范方式。
fn get_text_zeroizing(hwnd: HWND) -> Zeroizing<String> {
    if hwnd.is_null() {
        return Zeroizing::new(String::new());
    }
    let len = send_message(hwnd, WM_GETTEXTLENGTH, 0, 0).max(0) as usize;
    let mut buf = vec![0u16; len + 1];
    // SAFETY: buf 容量为 len+1（先由 WM_GETTEXTLENGTH 取得文本长度），
    // WM_GETTEXT 按 wParam 容量写入且不会超界；实际复制数以返回值（已夹取）为准。
    let copied = send_message(hwnd, WM_GETTEXT, buf.len(), buf.as_mut_ptr() as LPARAM);
    let copied = copied.clamp(0, len as LRESULT) as usize;
    Zeroizing::new(String::from_utf16_lossy(&buf[..copied]))
}

/// 调用方责任：parent 须为创建中的有效父窗口；class 须为静态 NUL 结尾
/// 类名（如 WC_* / TRACKBAR_CLASS）。返回 NULL 表示创建失败，调用方须检查。
fn create_control(parent: HWND, class: PCWSTR, text: &str, style: u32, id: isize) -> HWND {
    let class_ptr: PCWSTR = class;
    let text_buf = wide(text);
    // SAFETY: parent 为正在创建的主窗口句柄（WM_CREATE 期间有效）；
    // class 为 WC_*/TRACKBAR_CLASS 等静态 NUL 结尾类名或调用方保证的指针，
    // text_buf 以 NUL 结尾且在本调用期间存活；子窗口初始位置 (0,0,120,24)
    // 只是占位，WM_SIZE 到达后由 layout 重排（窗口尚不可见，无闪烁问题）。
    unsafe {
        CreateWindowExW(
            0,
            class_ptr,
            text_buf.as_ptr(),
            style,
            0,
            0,
            120,
            24,
            parent,
            id as HMENU,
            GetModuleHandleW(std::ptr::null()),
            null_mut(),
        )
    }
}

fn set_checked(hwnd: HWND, checked: bool) {
    let state = if checked { BST_CHECKED } else { BST_UNCHECKED };
    let _ = send_message(hwnd, BM_SETCHECK, state as WPARAM, 0);
}

fn is_checked(hwnd: HWND) -> bool {
    send_message(hwnd, BM_GETCHECK, 0, 0) == BST_CHECKED as LRESULT
}

fn enable_control(hwnd: HWND, enabled: bool) {
    if hwnd.is_null() {
        return;
    }
    // SAFETY: hwnd 有效时 EnableWindow 仅改变该控件的启用状态。
    let _ = unsafe { EnableWindow(hwnd, enabled as i32) };
}

fn place(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) {
    if hwnd.is_null() {
        return;
    }
    // SAFETY: hwnd 为已创建子控件；仅移动/改尺寸，不改 Z 序、不激活。
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            x,
            y,
            w.max(0),
            h.max(0),
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
}

fn create_font(dpi: u32) -> HFONT {
    let dpi = if dpi == 0 { 96 } else { dpi };
    let face = wide("Segoe UI");
    let height = -mul_div(9, dpi as i32, 72);
    // SAFETY: face 以 NUL 结尾且在调用期间存活；其余参数为纯数值/枚举。
    // FW_NORMAL 与 *_PRECIS/*_CHARSET 等是 u8/u32 别名常量，按签名类型转换。
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            FW_NORMAL as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            DEFAULT_QUALITY as u32,
            DEFAULT_PITCH as u32,
            face.as_ptr(),
        )
    }
}

fn apply_font(state: &AppState) {
    if state.font.is_null() {
        return;
    }
    let controls: [HWND; 18] = [
        state.hwnd_length_label,
        state.hwnd_trackbar,
        state.hwnd_length_edit,
        state.hwnd_upper,
        state.hwnd_lower,
        state.hwnd_digits,
        state.hwnd_symbols,
        state.hwnd_exclude,
        state.hwnd_require,
        state.hwnd_password_label,
        state.hwnd_password_display,
        state.hwnd_show,
        state.hwnd_generate,
        state.hwnd_copy,
        state.hwnd_timeout_label,
        state.hwnd_timeout_combo,
        state.hwnd_entropy,
        state.hwnd_status,
    ];
    for hwnd in controls {
        // SAFETY: font 为本程序 CreateFontW 创建（或空，已在上方排除）；
        // WM_SETFONT 不转移所有权，lParam=1 表示重绘。
        let _ = send_message(hwnd, WM_SETFONT, state.font as WPARAM, 1);
    }
}

fn show_message_box(owner: HWND, title: &str, text: &str, style: u32) {
    let title_buf = wide(title);
    let text_buf = wide(text);
    // SAFETY: 两个宽字符串均以 NUL 结尾且在调用期间存活；owner 为主窗口
    // 句柄（可为 null，模态消息框仍可显示）。
    let _ = unsafe { MessageBoxW(owner, text_buf.as_ptr(), title_buf.as_ptr(), style) };
}

fn length_range() -> (i32, i32) {
    (MIN_LENGTH as i32, MAX_LENGTH as i32)
}

fn friendly_error(error: &PassgenError) -> String {
    match error {
        PassgenError::EmptyCharset => "请至少选择一种字符类型".to_string(),
        PassgenError::LengthOutOfRange { .. } => {
            format!("密码长度应在 {MIN_LENGTH} 到 {MAX_LENGTH} 之间")
        }
        PassgenError::UnsatisfiableConstraint => {
            "当前参数无法满足约束，请调整长度或字符类型设置".to_string()
        }
        PassgenError::RetryLimitExceeded => "重试次数已达上限，请调整参数后重试".to_string(),
        PassgenError::RandomSourceFailed => "随机数生成失败，请重试".to_string(),
    }
}

fn set_status(state: &AppState, text: &str) {
    set_text(state.hwnd_status, text);
}

/// 按当前 Config 重算熵标签；成功返回 true。失败时只显示友好错误，
/// 不向上抛出、不崩溃。
fn refresh_entropy(state: &mut AppState) -> bool {
    match entropy_bits(&state.config) {
        Ok(bits) if bits.is_finite() && bits >= 0.0 => {
            let label = strength_for_entropy(bits).label();
            set_text(state.hwnd_entropy, &format!("熵：{bits:.1} bit（{label}）"));
            true
        }
        Ok(_) => {
            set_text(state.hwnd_entropy, "熵：不可用");
            set_status(state, "熵计算失败，请调整参数后重试");
            false
        }
        Err(error) => {
            set_text(state.hwnd_entropy, "熵：不可用");
            set_status(state, &friendly_error(&error));
            false
        }
    }
}

fn refresh_password_display(state: &AppState) {
    match &state.password {
        Some(password) if state.show_password => {
            set_text_sensitive(state.hwnd_password_display, password.as_str());
        }
        Some(_) => set_text(state.hwnd_password_display, HIDDEN_DOTS),
        None => set_text(state.hwnd_password_display, ""),
    }
    enable_control(state.hwnd_copy, state.password.is_some());
}

/// 参数实际变更后调用：旧密码立即失效（Zeroizing drop 擦除）、显示清空、
/// 复制禁用、熵按新参数重算。
fn invalidate_password(state: &mut AppState) {
    state.password = None;
    state.show_password = false;
    set_checked(state.hwnd_show, false);
    refresh_password_display(state);
    if refresh_entropy(state) {
        set_status(state, "参数已变更，请重新生成");
    }
}

fn kill_clipboard_timer(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    // SAFETY: hwnd 有效，与 SetTimer 使用同一 TIMER_ID 配对 KillTimer；
    // 定时器不存在时该调用仅返回失败，无副作用。
    let _ = unsafe { KillTimer(hwnd, TIMER_ID) };
}

fn clear_owned_clipboard(hwnd: HWND, state: &mut AppState) -> ClearOutcome {
    kill_clipboard_timer(hwnd);
    let Some(token) = state.clipboard_token else {
        return ClearOutcome::None;
    };
    match crate::clipboard::clear_if_owned(hwnd, &token) {
        Ok(true) => {
            state.clipboard_token = None;
            state.clipboard_copied_at = None;
            ClearOutcome::Cleared
        }
        Ok(false) => {
            // 序列号不匹配：内容已不是本程序所有，不再需要 token。
            state.clipboard_token = None;
            state.clipboard_copied_at = None;
            ClearOutcome::NotOwned
        }
        Err(_) => {
            // 失败（如剪贴板被占用）：保留 token 与复制时刻，供关窗时重试；
            // 若连关窗重试也失败，由 WM_CLOSE 向用户发出手动清除提示。
            ClearOutcome::Failed
        }
    }
}

/// 关闭路径清理（WM_CLOSE 与 WM_DESTROY 共用，幂等）：停定时器、
/// 尽力清除仍自有的剪贴板内容、清空密码与显示区。字体只在 WM_DESTROY 删除。
/// 返回 true 表示剪贴板清除失败、本程序内容可能仍滞留（token 仍在）。
fn cleanup_on_close(hwnd: HWND, state: &mut AppState) -> bool {
    let failed = matches!(clear_owned_clipboard(hwnd, state), ClearOutcome::Failed);
    state.password = None;
    state.show_password = false;
    set_text(state.hwnd_password_display, "");
    failed
}

fn get_slider_pos(state: &AppState) -> i32 {
    send_message(state.hwnd_trackbar, TBM_GETPOS, 0, 0) as i32
}

fn set_slider_pos(state: &mut AppState, pos: i32) {
    state.updating = true;
    let _ = send_message(state.hwnd_trackbar, TBM_SETPOS, 1, pos as LPARAM);
    state.updating = false;
}

fn set_length_edit_text(state: &mut AppState, length: i32) {
    state.updating = true;
    set_text(state.hwnd_length_edit, &length.to_string());
    state.updating = false;
}

/// 生成处理。失败时返回 (标题, 文案) 由 `wnd_proc` 在释放 AppState 借用
/// 后再弹模态消息框（见 CommandAftermath 的说明），此处不直接弹窗。
fn on_generate(state: &mut AppState) -> Option<(String, String)> {
    let (min_len, max_len) = length_range();
    let length = state.config.length as i32;
    if !(min_len..=max_len).contains(&length) {
        let msg = format!("密码长度应在 {min_len} 到 {max_len} 之间");
        set_status(state, &msg);
        return Some(("生成失败".into(), msg));
    }

    match generate(&state.config) {
        Ok(password) => {
            state.password = Some(password);
            state.show_password = false;
            set_checked(state.hwnd_show, false);
            refresh_password_display(state);
            if refresh_entropy(state) {
                set_status(state, "已生成");
            }
            None
        }
        Err(error) => {
            // 生成失败不保留旧密码，避免把旧密码误认为本次生成结果。
            let friendly = friendly_error(&error);
            state.password = None;
            state.show_password = false;
            set_checked(state.hwnd_show, false);
            refresh_password_display(state);
            if refresh_entropy(state) {
                set_status(state, &friendly);
            }
            Some(("生成失败".into(), friendly))
        }
    }
}

fn on_copy(hwnd: HWND, state: &mut AppState) -> Option<(String, String)> {
    let Some(password) = &state.password else {
        enable_control(state.hwnd_copy, false);
        return None;
    };
    let result = crate::clipboard::copy_text(hwnd, password.as_str());
    match result {
        Ok(token) => {
            let timeout = state.clipboard_timeout_secs;
            let now = Instant::now();
            state.clipboard_token = Some(token);
            state.clipboard_copied_at = Some(now);
            kill_clipboard_timer(hwnd);
            let millis = (timeout.saturating_mul(1000)).min(u32::MAX as u64) as u32;
            // SAFETY: hwnd 有效、TIMERPROC=None 表示到时向该窗口发送 WM_TIMER。
            let timer_id = unsafe { SetTimer(hwnd, TIMER_ID, millis, None) };
            if timer_id == 0 {
                // 定时器设置失败：保留 token，关闭窗口时仍会尽力清除，
                // 同时明确提示用户手动清除。
                set_status(state, "已复制，但自动清除设置失败，请手动清除剪贴板");
            } else {
                set_status(state, &format!("已复制，将在{timeout}秒后清除剪贴板"));
            }
            None
        }
        Err(_) => {
            // 不置新 token；若先前有成功复制的 token 仍保留其清理路径。
            // 固定友好文案，不显示错误细节；弹窗由 wnd_proc 在借用释放后执行。
            set_status(state, "复制失败");
            Some((
                "复制失败".into(),
                "复制失败，剪贴板可能被占用，密码未写入剪贴板".into(),
            ))
        }
    }
}

fn on_timeout_changed(hwnd: HWND, state: &mut AppState) {
    let index = send_message(state.hwnd_timeout_combo, CB_GETCURSEL, 0, 0);
    let Some(&secs) = COMBO_TIMEOUTS_SECS.get(index as usize) else {
        return;
    };
    state.clipboard_timeout_secs = secs;
    // 若已有自有剪贴板内容在等待清除，按“复制时刻+新时长”重排定时器。
    if state.clipboard_token.is_some() {
        if let Some(copied_at) = state.clipboard_copied_at {
            let deadline = copied_at + Duration::from_secs(secs);
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .unwrap_or(Duration::from_millis(1));
            let millis = remaining.as_millis().clamp(1, u32::MAX as u128) as u32;
            kill_clipboard_timer(hwnd);
            // SAFETY: 同 on_copy，hwnd 有效、TIMERPROC=None。
            let timer_id = unsafe { SetTimer(hwnd, TIMER_ID, millis, None) };
            if timer_id == 0 {
                set_status(state, "自动清除时间更新失败，请手动清除剪贴板");
            } else {
                // 按重排后的剩余时间播报（向上取整到整秒，至少 1 秒）；
                // 已过期时 remaining 为 1ms，定时器立即到期走清除路径。
                let remaining_secs = (millis as u64).div_ceil(1000).max(1);
                set_status(
                    state,
                    &format!("已复制，将在{remaining_secs}秒后清除剪贴板"),
                );
            }
        }
    }
}

fn layout(state: &AppState, client_w: i32, client_h: i32) {
    if client_w <= 0 || client_h <= 0 {
        return;
    }
    let dpi = state.dpi;
    let margin = scale(16, dpi);
    let gap = scale(8, dpi);
    let content_w = (client_w - margin * 2).max(scale(200, dpi));
    let mut y = scale(12, dpi);

    // 长度行：标签 + 滑块 + 数值框。
    let label_w = scale(80, dpi);
    let edit_w = scale(56, dpi);
    let row_h = scale(24, dpi);
    place(state.hwnd_length_label, margin, y, label_w, row_h);
    let slider_x = margin + label_w + gap;
    let slider_w = (content_w - label_w - gap - edit_w - gap).max(scale(80, dpi));
    place(state.hwnd_trackbar, slider_x, y, slider_w, row_h);
    place(
        state.hwnd_length_edit,
        slider_x + slider_w + gap,
        y,
        edit_w,
        row_h,
    );
    y += row_h + gap;

    // 四个类型复选框：两行两列。
    let half_w = (content_w - gap) / 2;
    let check_h = scale(24, dpi);
    let step = check_h + scale(6, dpi);
    place(state.hwnd_upper, margin, y, half_w, check_h);
    place(state.hwnd_lower, margin + half_w + gap, y, half_w, check_h);
    y += step;
    place(state.hwnd_digits, margin, y, half_w, check_h);
    place(
        state.hwnd_symbols,
        margin + half_w + gap,
        y,
        half_w,
        check_h,
    );
    y += step;

    place(state.hwnd_exclude, margin, y, content_w, check_h);
    y += step;
    place(state.hwnd_require, margin, y, content_w, check_h);
    y += step;

    // 密码标签 + 显示区（STATIC）+ 显示切换。
    place(
        state.hwnd_password_label,
        margin,
        y,
        content_w,
        scale(18, dpi),
    );
    y += scale(22, dpi);
    place(
        state.hwnd_password_display,
        margin,
        y,
        content_w,
        scale(36, dpi),
    );
    y += scale(42, dpi);
    place(state.hwnd_show, margin, y, content_w, check_h);
    y += step + gap;

    // 按钮行：生成（默认按钮）/ 复制（初始禁用），各占一半宽。
    let btn_w = (content_w - gap) / 2;
    let btn_h = scale(32, dpi);
    place(state.hwnd_generate, margin, y, btn_w, btn_h);
    place(state.hwnd_copy, margin + btn_w + gap, y, btn_w, btn_h);
    y += btn_h + gap;

    // 剪贴板清除时间：标签 + 只读下拉（列表高度给足，关闭时显示部分由系统决定）。
    let timeout_label_w = scale(140, dpi);
    place(state.hwnd_timeout_label, margin, y, timeout_label_w, row_h);
    place(
        state.hwnd_timeout_combo,
        margin + timeout_label_w + gap,
        y,
        scale(150, dpi),
        scale(100, dpi),
    );
    y += row_h + gap;

    place(state.hwnd_entropy, margin, y, content_w, scale(22, dpi));
    y += scale(26, dpi);
    place(state.hwnd_status, margin, y, content_w, scale(40, dpi));
}

fn create_controls(parent: HWND, state: &mut AppState) {
    let child = WS_CHILD | WS_VISIBLE;
    let static_style = child | SS_LEFT;

    // 创建顺序即 Tab 顺序（静态标签不可聚焦，不占 Tab 位）。
    state.hwnd_length_label = create_control(parent, WC_STATIC, "密码长度", static_style, -1);
    state.hwnd_trackbar = create_control(
        parent,
        TRACKBAR_CLASS,
        "",
        child | WS_TABSTOP | TBS_AUTOTICKS,
        ID_TRACKBAR,
    );
    state.hwnd_length_edit = create_control(
        parent,
        WC_EDIT,
        "",
        child | WS_TABSTOP | ES_AUTOHSCROLL as u32,
        ID_LENGTH_EDIT,
    );
    state.hwnd_upper = create_control(
        parent,
        WC_BUTTON,
        "大写字母",
        child | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        ID_CHK_UPPER,
    );
    state.hwnd_lower = create_control(
        parent,
        WC_BUTTON,
        "小写字母",
        child | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        ID_CHK_LOWER,
    );
    state.hwnd_digits = create_control(
        parent,
        WC_BUTTON,
        "数字",
        child | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        ID_CHK_DIGITS,
    );
    state.hwnd_symbols = create_control(
        parent,
        WC_BUTTON,
        "特殊符号",
        child | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        ID_CHK_SYMBOLS,
    );
    state.hwnd_exclude = create_control(
        parent,
        WC_BUTTON,
        "排除易混淆字符 0O1lIo",
        child | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        ID_CHK_EXCLUDE,
    );
    state.hwnd_require = create_control(
        parent,
        WC_BUTTON,
        "保证每种类型至少出现一个",
        child | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        ID_CHK_REQUIRE,
    );
    state.hwnd_password_label = create_control(parent, WC_STATIC, "密码", static_style, -1);
    state.hwnd_password_display = create_control(
        parent,
        WC_STATIC,
        "",
        static_style | WS_BORDER,
        ID_PASSWORD_DISPLAY,
    );
    state.hwnd_show = create_control(
        parent,
        WC_BUTTON,
        "显示密码",
        child | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        ID_CHK_SHOW,
    );
    state.hwnd_generate = create_control(
        parent,
        WC_BUTTON,
        "生成密码",
        child | WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
        ID_BTN_GENERATE,
    );
    state.hwnd_copy = create_control(
        parent,
        WC_BUTTON,
        "复制密码",
        child | WS_TABSTOP | WS_DISABLED | BS_PUSHBUTTON as u32,
        ID_BTN_COPY,
    );
    state.hwnd_timeout_label =
        create_control(parent, WC_STATIC, "剪贴板清除时间", static_style, -1);
    state.hwnd_timeout_combo = create_control(
        parent,
        WC_COMBOBOX,
        "",
        child | WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32 | CBS_HASSTRINGS as u32,
        ID_TIMEOUT_COMBO,
    );
    state.hwnd_entropy = create_control(parent, WC_STATIC, "", static_style, -1);
    state.hwnd_status = create_control(parent, WC_STATIC, "", static_style, -1);

    apply_font(state);

    // 滑块范围与初值，数值框初值（与 Config::default 的 32 一致）。
    let (min_len, max_len) = length_range();
    let packed_range = ((max_len as u16 as u32) << 16 | (min_len as u16 as u32)) as LPARAM;
    let _ = send_message(state.hwnd_trackbar, TBM_SETRANGE, 1, packed_range);
    let initial_len = (state.config.length as i32).clamp(min_len, max_len);
    state.config.length = initial_len as usize;
    set_slider_pos(state, initial_len);
    set_text(state.hwnd_length_edit, &initial_len.to_string());

    // 复选框初值与 Config 默认镜像。
    set_checked(state.hwnd_upper, state.config.include_upper);
    set_checked(state.hwnd_lower, state.config.include_lower);
    set_checked(state.hwnd_digits, state.config.include_digits);
    set_checked(state.hwnd_symbols, state.config.include_symbols);
    set_checked(state.hwnd_exclude, state.config.exclude_ambiguous);
    set_checked(state.hwnd_require, state.config.require_each_type);
    set_checked(state.hwnd_show, false);

    // 下拉项：15秒/30秒/60秒，默认 30 秒（索引 1）。
    for label in ["15秒", "30秒", "60秒"] {
        let buf = wide(label);
        // SAFETY: buf 以 NUL 结尾且在本次 SendMessage 期间存活；CB_ADDSTRING 只读字符串。
        let _ = send_message(
            state.hwnd_timeout_combo,
            CB_ADDSTRING,
            0,
            buf.as_ptr() as LPARAM,
        );
    }
    let _ = send_message(state.hwnd_timeout_combo, CB_SETCURSEL, 1, 0);

    enable_control(state.hwnd_copy, false);
    if refresh_entropy(state) {
        set_status(state, "就绪");
    }
}

/// 命令处理后需要由 `wnd_proc` 在释放 AppState 借用后执行的操作。
/// 模态消息框在消息泵送期间会重入分发 WM_TIMER 等消息，DestroyWindow
/// 会同步触发 WM_DESTROY；二者都必须在 &mut AppState 借用结束之后进行，
/// 避免嵌套 wnd_proc 构造第二个 &mut 与外层别名存活。
enum CommandAftermath {
    None,
    ShowMessage { title: String, text: String },
    DestroyWindow,
}

fn msg_aftermath(msg: Option<(String, String)>) -> CommandAftermath {
    match msg {
        Some((title, text)) => CommandAftermath::ShowMessage { title, text },
        None => CommandAftermath::None,
    }
}

fn handle_command(
    hwnd: HWND,
    state: &mut AppState,
    wparam: WPARAM,
    lparam: LPARAM,
) -> CommandAftermath {
    let id = loword(wparam) as i32;
    let code = hiword(wparam) as u32;

    // IsDialogMessage 在按 Enter 激活默认按钮/Esc 时合成的 IDOK/IDCANCEL。
    if id == IDOK {
        return msg_aftermath(on_generate(state));
    }
    if id == IDCANCEL {
        return CommandAftermath::DestroyWindow;
    }
    if state.updating {
        return CommandAftermath::None;
    }

    match id as isize {
        ID_BTN_GENERATE if code == BN_CLICKED => msg_aftermath(on_generate(state)),
        ID_BTN_COPY if code == BN_CLICKED => msg_aftermath(on_copy(hwnd, state)),
        ID_CHK_SHOW if code == BN_CLICKED => {
            state.show_password = is_checked(state.hwnd_show);
            refresh_password_display(state);
            CommandAftermath::None
        }
        ID_CHK_UPPER | ID_CHK_LOWER | ID_CHK_DIGITS | ID_CHK_SYMBOLS | ID_CHK_EXCLUDE
        | ID_CHK_REQUIRE
            if code == BN_CLICKED =>
        {
            let upper = is_checked(state.hwnd_upper);
            let lower = is_checked(state.hwnd_lower);
            let digits = is_checked(state.hwnd_digits);
            let symbols = is_checked(state.hwnd_symbols);
            let exclude = is_checked(state.hwnd_exclude);
            let require = is_checked(state.hwnd_require);
            if upper != state.config.include_upper
                || lower != state.config.include_lower
                || digits != state.config.include_digits
                || symbols != state.config.include_symbols
                || exclude != state.config.exclude_ambiguous
                || require != state.config.require_each_type
            {
                state.config.include_upper = upper;
                state.config.include_lower = lower;
                state.config.include_digits = digits;
                state.config.include_symbols = symbols;
                state.config.exclude_ambiguous = exclude;
                state.config.require_each_type = require;
                invalidate_password(state);
            }
            CommandAftermath::None
        }
        ID_LENGTH_EDIT if code == EN_CHANGE => {
            let text = get_text_zeroizing(state.hwnd_length_edit);
            let trimmed = text.trim();
            match trimmed.parse::<i32>() {
                Ok(value) => {
                    let (min_len, max_len) = length_range();
                    if (min_len..=max_len).contains(&value) {
                        if value != state.config.length as i32 {
                            state.config.length = value as usize;
                            set_slider_pos(state, value);
                            invalidate_password(state);
                        }
                    } else if !trimmed.is_empty() {
                        // 越界中间态：保持旧 Config 与滑块，仅状态栏提示。
                        set_status(state, "长度无效，已保持原设置");
                    }
                }
                Err(_) => {
                    if !trimmed.is_empty() {
                        set_status(state, "长度无效，已保持原设置");
                    }
                }
            }
            // 空文本：不提示，EN_KILLFOCUS 时纠正文本。
            CommandAftermath::None
        }
        ID_LENGTH_EDIT if code == EN_KILLFOCUS => {
            let length = state.config.length as i32;
            set_length_edit_text(state, length);
            CommandAftermath::None
        }
        ID_TIMEOUT_COMBO if code == CBN_SELCHANGE => {
            on_timeout_changed(hwnd, state);
            CommandAftermath::None
        }
        _ => {
            let _ = lparam;
            CommandAftermath::None
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        // SAFETY: WM_NCCREATE 的 lParam 指向 CREATESTRUCTW，其在本次调用
        // 期间有效；lpCreateParams 是 run() 传入的 *mut AppState。
        let create_struct = unsafe { &*(lparam as *const CREATESTRUCTW) };
        let state_ptr = create_struct.lpCreateParams as *mut AppState;
        if state_ptr.is_null() {
            return 0;
        }
        // SAFETY: 指针来自 run() 中存活的 Box<AppState>（窗口存活期不释放），
        // 转 isize 存入 GWLP_USERDATA；返回 TRUE 允许创建继续。
        let _ = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize) };
        return 1;
    }

    // SAFETY: GWLP_USERDATA 在 WM_NCCREATE 已存入 *mut AppState，且该 Box
    // 在整个窗口生命周期（run() 的消息循环期间）存活、只释放一次。
    let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut AppState;
    if state_ptr.is_null() {
        // SAFETY: 用户数据尚未就绪（极早期消息），走默认窗口过程。
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // 分段借用纪律（指针来源见上方说明）：每个需要状态的分支内部才构造
    // &mut AppState；会同步重入本窗口过程的操作（DestroyWindow 触发
    // WM_DESTROY、模态消息框泵送期间的 WM_TIMER、DefWindowProc 处理
    // WM_CLOSE 触发的销毁）一律放在借用作用域之外执行，避免嵌套调用
    // 构造第二个 &mut 与外层借用别名存活。

    match msg {
        WM_CREATE => {
            // SAFETY: state_ptr 来源见函数上方说明，本分支内短暂借用。
            let state = unsafe { &mut *state_ptr };
            // SAFETY: GetDpiForWindow 对有效 hwnd 返回该窗口的 DPI（纯查询）。
            let dpi = unsafe { GetDpiForWindow(hwnd) };
            if dpi != 0 {
                state.dpi = dpi;
            }
            state.font = create_font(state.dpi);
            create_controls(hwnd, state);
            // 任一控件创建失败都中止窗口创建，避免半残界面继续运行。
            if state.hwnd_length_label.is_null()
                || state.hwnd_trackbar.is_null()
                || state.hwnd_length_edit.is_null()
                || state.hwnd_upper.is_null()
                || state.hwnd_lower.is_null()
                || state.hwnd_digits.is_null()
                || state.hwnd_symbols.is_null()
                || state.hwnd_exclude.is_null()
                || state.hwnd_require.is_null()
                || state.hwnd_password_label.is_null()
                || state.hwnd_password_display.is_null()
                || state.hwnd_show.is_null()
                || state.hwnd_generate.is_null()
                || state.hwnd_copy.is_null()
                || state.hwnd_timeout_label.is_null()
                || state.hwnd_timeout_combo.is_null()
                || state.hwnd_entropy.is_null()
                || state.hwnd_status.is_null()
            {
                return -1;
            }
            0
        }
        WM_SIZE => {
            // SAFETY: state_ptr 来源见函数上方说明，本分支内短暂借用。
            let state = unsafe { &mut *state_ptr };
            let width = loword(lparam as usize) as i32;
            let height = hiword(lparam as usize) as i32;
            layout(state, width, height);
            0
        }
        WM_GETMINMAXINFO => {
            // SAFETY: state_ptr 来源见函数上方说明，本分支内短暂借用。
            let state = unsafe { &mut *state_ptr };
            // SAFETY: lParam 指向 MINMAXINFO（系统保证本次调用期间有效），
            // 仅写 ptMinTrackSize 两个整数（按当前 DPI 缩放的最小外框尺寸）。
            let info = unsafe { &mut *(lparam as *mut MINMAXINFO) };
            info.ptMinTrackSize = POINT {
                x: scale(500, state.dpi),
                y: scale(430, state.dpi),
            };
            0
        }
        WM_DPICHANGED => {
            // SAFETY: state_ptr 来源见函数上方说明，本分支内短暂借用。
            let state = unsafe { &mut *state_ptr };
            let new_dpi = loword(wparam) as u32;
            if new_dpi != 0 && new_dpi != state.dpi {
                state.dpi = new_dpi;
                let new_font = create_font(new_dpi);
                if !new_font.is_null() {
                    let old_font = state.font;
                    state.font = new_font;
                    apply_font(state);
                    if !old_font.is_null() {
                        // SAFETY: old_font 是先前 CreateFontW 的自有句柄，
                        // 已由 apply_font 从全部控件撤下，不再被任何控件引用。
                        let _ = unsafe { DeleteObject(old_font as HGDIOBJ) };
                    }
                }
            } else if new_dpi != 0 {
                state.dpi = new_dpi;
            }
            if lparam != 0 {
                // SAFETY: WM_DPICHANGED 的 lParam 指向系统提供的建议 RECT，
                // 在本次调用期间有效；按此矩形 SetWindowPos（不改 Z 序/不激活）。
                let suggested = unsafe { &*(lparam as *const RECT) };
                let (x, y) = (suggested.left, suggested.top);
                let (w, h) = (suggested.right - x, suggested.bottom - y);
                let _ = unsafe {
                    SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE)
                };
            }
            0
        }
        WM_COMMAND => {
            // 借用作用域内只做命令处理；销毁窗口与模态消息框（均会同步
            // 重入/pump 消息）放到作用域结束、借用释放之后执行。
            let action = {
                // SAFETY: state_ptr 来源见函数上方说明，本分支内短暂借用。
                let state = unsafe { &mut *state_ptr };
                handle_command(hwnd, state, wparam, lparam)
            };
            match action {
                CommandAftermath::None => {}
                CommandAftermath::ShowMessage { title, text } => {
                    show_message_box(hwnd, &title, &text, MB_OK | MB_ICONERROR);
                }
                CommandAftermath::DestroyWindow => {
                    // SAFETY: hwnd 有效；销毁后 WM_DESTROY 负责收尾与退出循环。
                    let _ = unsafe { DestroyWindow(hwnd) };
                }
            }
            0
        }
        WM_HSCROLL => {
            // SAFETY: state_ptr 来源见函数上方说明，本分支内短暂借用。
            let state = unsafe { &mut *state_ptr };
            // 横向轨道条通知：lParam 为轨道条 HWND，LOWORD(wParam) 为
            // TB_THUMBTRACK(5)/TB_THUMBPOSITION/TB_ENDTRACK/翻页步进等码。
            let code = loword(wparam) as u32;
            let is_trackbar = lparam as HWND == state.hwnd_trackbar;
            let is_track_code = matches!(
                code,
                TB_THUMBTRACK
                    | TB_THUMBPOSITION
                    | TB_ENDTRACK
                    | TB_LINEUP
                    | TB_LINEDOWN
                    | TB_PAGEUP
                    | TB_PAGEDOWN
                    | TB_TOP
                    | TB_BOTTOM
            );
            if is_trackbar && is_track_code && !state.updating {
                let pos = get_slider_pos(state);
                let (min_len, max_len) = length_range();
                if (min_len..=max_len).contains(&pos) && pos != state.config.length as i32 {
                    state.config.length = pos as usize;
                    set_length_edit_text(state, pos);
                    invalidate_password(state);
                }
            }
            0
        }
        WM_TIMER => {
            // SAFETY: state_ptr 来源见函数上方说明，本分支内短暂借用。
            let state = unsafe { &mut *state_ptr };
            if wparam == TIMER_ID {
                match clear_owned_clipboard(hwnd, state) {
                    ClearOutcome::Cleared => set_status(state, "剪贴板已清除"),
                    ClearOutcome::NotOwned => set_status(state, "剪贴板已被其他内容替换，未清除"),
                    ClearOutcome::Failed => set_status(state, "清除剪贴板失败，请手动清除"),
                    ClearOutcome::None => {}
                }
            }
            0
        }
        WM_KEYDOWN => {
            if wparam == VK_ESCAPE as WPARAM {
                // SAFETY: hwnd 有效；销毁后 WM_DESTROY 负责收尾与退出循环。
                let _ = unsafe { DestroyWindow(hwnd) };
                0
            } else {
                // SAFETY: 透传给默认窗口过程处理其余按键。
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
        WM_CLOSE => {
            // 借用作用域内清理（含关窗时清除自有剪贴板）；清除失败时
            // token 已保留，弹窗提示在借用释放后、默认销毁之前进行，
            // WM_DESTROY 还会再重试一次。
            let clear_failed = {
                // SAFETY: state_ptr 来源见函数上方说明，本分支内短暂借用。
                let state = unsafe { &mut *state_ptr };
                cleanup_on_close(hwnd, state)
            };
            if clear_failed {
                show_message_box(
                    hwnd,
                    "关闭提示",
                    "关闭时未能清除剪贴板，密码可能仍在剪贴板中，请立即手动清除。",
                    MB_OK | MB_ICONWARNING,
                );
            }
            // SAFETY: 默认处理将销毁窗口，随后同步进入 WM_DESTROY 收尾；
            // 调用时本分支的 AppState 借用已释放，嵌套的 WM_DESTROY 可安全再借用。
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_DESTROY => {
            {
                // SAFETY: state_ptr 来源见函数上方说明，本分支内短暂借用。
                let state = unsafe { &mut *state_ptr };
                cleanup_on_close(hwnd, state);
                if !state.font.is_null() {
                    // SAFETY: font 是 CreateFontW 自有句柄；WM_SETFONT 不转移
                    // 所有权，窗口销毁期删除恰好一次并置空防重复删除。
                    let _ = unsafe { DeleteObject(state.font as HGDIOBJ) };
                    state.font = null_mut();
                }
            }
            // AppState 的 Box 由 run() 在循环结束后唯一释放，此处仅清指针，
            // 避免 WM_CLOSE→DefWindowProc→WM_DESTROY 嵌套时的重复释放。
            let _ = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
            // SAFETY: 纯系统调用，向本线程消息队列投递退出请求。
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => {
            // SAFETY: 其余消息（含未识别码）走默认窗口过程。
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}

pub fn run() -> i32 {
    // 1) 建窗口前先设每监视器 DPI 感知 V2。返回值失败（已设置过等）不致命，
    //    窗口仍按系统/清单行为创建；后续经 WM_DPICHANGED 持续校正 DPI。
    // SAFETY: 纯上下文设置调用，不解引用指针（该上下文是哨兵值）。
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };

    // 2) 初始化通用控件（轨道条等 ICC_BAR_CLASSES），失败不阻止窗口创建。
    let icc = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_BAR_CLASSES | ICC_STANDARD_CLASSES,
    };
    // SAFETY: icc 为栈上有效结构体，本次调用期间存活。
    let _ = unsafe { InitCommonControlsEx(&icc) };

    // 3) 注册窗口类。类名/标题缓冲在本次调用期间必须存活，故保留到 CreateWindow 之后。
    let class_name = wide(CLASS_NAME);
    let window_title = wide(WINDOW_TITLE);
    // SAFETY: 传 null 表示取当前 exe 模块句柄，不解引用字符串。
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    // SAFETY: LoadCursorW 的 IDC_ARROW 是系统预置光标指针常量。
    let cursor = unsafe { LoadCursorW(instance, IDC_ARROW) };
    // 应用图标（资源 ID 1，见 icon.rc / build.rs）：加载失败时为 null，
    // 窗口类以无图标方式注册（资源缺失不影响功能，仅外观降级）。
    // SAFETY: 1 as PCWSTR 是 MAKEINTRESOURCE(1) 惯例的资源 ID 指针，
    // 不解引用该地址；instance 为当前 exe 模块句柄。
    let icon = unsafe { LoadIconW(instance, 1 as PCWSTR) };
    let window_class = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: icon,
        hCursor: cursor,
        hbrBackground: (COLOR_WINDOW + 1) as HBRUSH,
        lpszMenuName: std::ptr::null(),
        lpszClassName: class_name.as_ptr(),
        hIconSm: icon,
    };
    // SAFETY: window_class 栈上有效且类名字符串在本调用期间存活。
    let atom = unsafe { RegisterClassExW(&window_class) };
    if atom == 0 {
        return 1;
    }

    // 4) AppState 由 Box 持有至消息循环结束（唯一释放点）；裸指针经
    //    WM_NCCREATE 的 lpCreateParams 存入 GWLP_USERDATA。
    let mut state_box = Box::new(AppState::new());
    // SAFETY: GetDpiForSystem 纯查询，返回 0 时回退 96。
    let system_dpi = unsafe { GetDpiForSystem() };
    if system_dpi != 0 {
        state_box.dpi = system_dpi;
    }
    let state_ptr: *mut AppState = &mut *state_box;

    let initial_dpi = state_box.dpi;
    let win_w = scale(560, initial_dpi);
    let win_h = scale(460, initial_dpi);
    // SAFETY: 纯系统指标查询；返回 <=0 时回退常见屏幕尺寸。
    let (screen_w, screen_h) =
        unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let screen_w = if screen_w > 0 { screen_w } else { 1280 };
    let screen_h = if screen_h > 0 { screen_h } else { 800 };
    let start_x = ((screen_w - win_w) / 2).max(0);
    let start_y = ((screen_h - win_h) / 2).max(0);

    // SAFETY: 类名/标题缓冲存活到调用返回；lpparam 指向 state_ptr，
    // 该 Box 在整个窗口存活期均不释放（见上）。
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            window_title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPSIBLINGS,
            start_x,
            start_y,
            win_w,
            win_h,
            null_mut(),
            null_mut(),
            instance,
            state_ptr as *const c_void,
        )
    };
    if hwnd.is_null() {
        return 1;
    }
    // 创建参数已带标题；再显式设置一次，确保各种 WM_NCCREATE 处理时序下
    // 标题栏都有文本（set_text 对空句柄有保护）。
    set_text(hwnd, WINDOW_TITLE);

    // SAFETY: hwnd 有效，显示并绘制后把焦点放主按钮（生成）。
    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    let _ = unsafe { UpdateWindow(hwnd) };
    if !state_box.hwnd_generate.is_null() {
        // SAFETY: 生成按钮已在 WM_CREATE 创建，指针来自同一存活的 AppState。
        let _ = unsafe { SetFocus(state_box.hwnd_generate) };
    }

    // 5) 消息循环：IsDialogMessageW 提供标准 Tab 导航与默认按钮（Enter 生成）、
    //    Esc→IDCANCEL（关闭）；未消费的消息再翻译/分发。Esc 兜底处理焦点在
    //    主窗口本身、IsDialogMessage 未消费的情形。
    let mut msg: MSG = MSG {
        hwnd: null_mut(),
        message: 0,
        wParam: 0,
        lParam: 0,
        time: 0,
        pt: POINT { x: 0, y: 0 },
    };
    let mut exit_code: i32 = 0;
    loop {
        // SAFETY: msg 为本函数栈上缓冲；NULL hwnd 表示取本线程全部消息。
        let ret = unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) };
        if ret == 0 {
            exit_code = msg.wParam as i32;
            break;
        }
        if ret < 0 {
            break;
        }
        // SAFETY: msg 在本次迭代期间有效且不跨迭代被系统修改（GetMessage 重填）。
        let consumed = unsafe { IsDialogMessageW(hwnd, &msg) };
        if consumed != 0 {
            continue;
        }
        if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as WPARAM {
            // SAFETY: hwnd 有效；销毁后 WM_DESTROY 投递 WM_QUIT 结束循环。
            let _ = unsafe { DestroyWindow(hwnd) };
            continue;
        }
        // SAFETY: 同上，msg 本次迭代有效。
        let _ = unsafe { TranslateMessage(&msg) };
        let _ = unsafe { DispatchMessageW(&msg) };
    }

    // state_box 在此唯一释放：密码（若有）经 Zeroizing 擦除，
    // 字体已在 WM_DESTROY 删除并置空，剪贴板 token 已在关闭清理中处理。
    drop(state_box);
    exit_code
}
