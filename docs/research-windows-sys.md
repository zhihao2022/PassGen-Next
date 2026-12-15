# windows-sys 0.59 API 核查（GUI 子智能体用）

> 核查对象：`windows-sys 0.59.0`（本地缓存，无需下载）
> 源码路径：`~/.cargo/registry/src/index.crates.io-*/windows-sys-0.59.0/src/`
> 交叉核对：本机 Windows SDK 头文件 `C:\Program Files (x86)\Windows Kits\10\Include\10.0.26100.0\um\CommCtrl.h`（仅用于确认 windows-sys 未生成的常量）
> 现有 feature 清单取自 `crates/passgen-windows/Cargo.toml`（只读复核；其中 `Win32_UI_Shell_CommonControls` 已由主智能体修正为真实存在的 `Win32_UI_Shell_Common`，见 §0 第 1 条与 §13）。本子智能体未修改任何 Rust/Cargo 文件。
> 本文档只给确切路径/签名/常量，不含业务逻辑。

## 0. 先读：与任务假设不一致、会直接编译失败的项（必看）

| # | 任务中的写法/假设 | windows-sys 0.59.0 实际 | 后果/处理 |
|---|---|---|---|
| 1 | Cargo feature `Win32_UI_Shell_CommonControls` | **不存在**。全 crate 搜索无此字符串；0.59.0 中真实存在的正确名是 `Win32_UI_Shell_Common`（其 Cargo feature 定义为 `Win32_UI_Shell_Common = ["Win32_UI_Shell"]`，启用的是 `UI\Shell` 模块，与 ICC 无关）。主智能体已把 `Cargo.toml` 从 `..._CommonControls` 修正为 `Win32_UI_Shell_Common` | 旧写法 `..._CommonControls` 会在 cargo 解析 feature 阶段报错，现已消除。注意：`Win32_UI_Shell_Common` **不是** ICC 的来源，保留它无害但非必需（可删）；`InitCommonControlsEx`/`INITCOMMONCONTROLSEX`/`ICC_BAR_CLASSES`/`ICC_STANDARD_CLASSES` 均在 `windows_sys::Win32::UI::Controls`（`Win32_UI_Controls`，已启用），`dwICC` 类型为 `INITCOMMONCONTROLSEX_ICC`，见 §3 |
| 2 | 仅靠现有 10 个 feature 即可用 DPI API | DPI 函数在 `UI\HiDpi\mod.rs`，模块门控 `#[cfg(feature = "Win32_UI_HiDpi")]`（`UI\mod.rs:7-8`），现有清单**没有**它 | 必须**新增 `Win32_UI_HiDpi`**，否则 `SetProcessDpiAwarenessContext` 等全部 unresolved import |
| 3 | `MulDiv` 可直接用 | 在 `System\WindowsProgramming\mod.rs:110`，模块门控 `Win32_System_WindowsProgramming`，现有清单没有 | 用 `MulDiv` 就**新增 `Win32_System_WindowsProgramming`**；或代码里用 `(n * dpi) / 96` 公式代替（注意溢出/四舍五入差异） |
| 4 | `SS_LEFT` 可直接用 | 在 `System\SystemServices\mod.rs:2059`，门控 `Win32_System_SystemServices`，现有清单没有；值为 `0` | 要么**新增 `Win32_System_SystemServices`**，要么 STATIC 样式里直接用 `0u32` 不写 `SS_LEFT`（SS_LEFT 本就是默认左对齐，省略等价） |
| 5 | `ICC_BAR` / `ICC_STANDARD` | 实际名带后缀：`ICC_BAR_CLASSES = 4`、`ICC_STANDARD_CLASSES = 16384`，类型 `INITCOMMONCONTROLSEX_ICC = u32`（`UI\Controls\mod.rs:1278,1288,4585`） | 写 `ICC_BAR` 会编译失败，用全名 |
| 6 | `TBM_GETPOS` 常量 | **windows-sys 未生成**（全 crate 无匹配）。SDK 头文件证实 `#define TBM_GETPOS (WM_USER)` 即 `WM_USER = 1024` | 用 `WM_USER`（`WindowsAndMessaging`，u32=1024）向 trackbar 发 `SendMessageW`，或本地 `const TBM_GETPOS: u32 = WM_USER;` |
| 7 | `TBN_THUMBPOSITIONING` 通知码 | **不存在**（SDK 与 windows-sys 均无）。`TBN_*` 是工具栏（toolbar）的 `WM_NOTIFY` 码；trackbar 滑动通知走 `WM_HSCROLL`/`WM_VSCROLL`，`LOWORD(wParam)` 为 `TB_THUMBTRACK=5` / `TB_THUMBPOSITION=4` / `TB_ENDTRACK=8`（`UI\Controls`） | 不要按 TBN 写。见 §11 |
| 8 | `GetModuleHandleW(None)` | windows-sys 0.59 的 `PCWSTR = *const u16`（`src\core\mod.rs:10`），不是 `Option<PCWSTR>` | 传 `std::ptr::null()`，写 `None` 编译失败。所有 `PCWSTR`/`PWSTR` 参数同理：传裸指针/空指针 |
| 9 | 控件样式常量可直接 `\|` 拼 | `WS_*` 是 `WINDOW_STYLE = u32`；但 `BS_*`、`CBS_*`、`ES_*` 是**裸 `i32`**；`TBS_*` 是 u32；`SS_LEFT` 是 `STATIC_STYLES = u32`（在 SystemServices） | 拼 `CreateWindowExW` 的 `dwstyle: WINDOW_STYLE` 时：`WS_CHILD \| WS_VISIBLE \| BS_AUTOCHECKBOX as u32`，裸 i32 常量必须 `as u32` |
| 10 | `GetWindowLongW` 存指针 | 0.59 中 `Ptr` 版与非 Ptr 版**都存在**：`GetWindowLongPtrW -> isize`、`GetWindowLongW -> i32`（`WindowsAndMessaging\mod.rs:212-213`）；`WindowLong.rs` 仅在 32 位下把 W 版别名为 Ptr 版 | ARM64（64 位）存 `GWLP_USERDATA` 指针**必须用 `*PtrW` 版**，W 版会截断指针 |

## 1. 基础类型（所有签名都建立在它们之上）

| API/类型 | 完整路径 | 关键签名/定义 | feature |
|---|---|---|---|
| `BOOL` | `windows_sys::Win32::Foundation::BOOL` | `type BOOL = i32`（`Foundation\mod.rs:10185`，非 bool） | `Win32_Foundation`（已启用） |
| `HWND` / `HINSTANCE` / `HMODULE` / `HANDLE` | `windows_sys::Win32::Foundation::{HWND,HINSTANCE,HMODULE,HANDLE}` | 均为 `type X = *mut core::ffi::c_void`（互为同一别名，`GetModuleHandleW` 返回 `HMODULE` 可直接赋给 `HINSTANCE` 字段） | 同上 |
| `WPARAM` / `LPARAM` / `LRESULT` | `windows_sys::Win32::Foundation::{WPARAM,LPARAM,LRESULT}` | `WPARAM = usize`，`LPARAM = isize`，`LRESULT = isize`（`Foundation\mod.rs:10244-10245,10314`） | 同上 |
| `RECT` | `windows_sys::Win32::Foundation::RECT` | `#[repr(C)] struct RECT { left: i32, top: i32, right: i32, bottom: i32 }` | 同上 |
| `POINT` | `windows_sys::Win32::Foundation::POINT` | `struct POINT { x: i32, y: i32 }` | 同上 |
| `PCWSTR` / `PWSTR` / `PCSTR` / `PSTR` | `windows_sys::core::{PCWSTR,PWSTR,PCSTR,PSTR}` | `PCWSTR = *const u16`，`PWSTR = *mut u16`，`PCSTR = *const u8`，`PSTR = *mut u8`（`core\mod.rs:7-10`）。W 版 API 一律宽字符（u16） | 无需 feature（core 恒可用） |

## 2. DPI（⚠ 需新增 `Win32_UI_HiDpi`，见 §0 第 2 条）

| API/常量 | 完整路径 | 关键签名/常量 | feature |
|---|---|---|---|
| `SetProcessDpiAwarenessContext` | `windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext` | `fn SetProcessDpiAwarenessContext(value: DPI_AWARENESS_CONTEXT) -> BOOL`（`HiDpi\mod.rs:30`）。进程级，必须在创建任何窗口前调用；返回值 BOOL 失败常见原因是已设置过/清单冲突 | `Win32_UI_HiDpi`（⚠未启用） |
| `DPI_AWARENESS_CONTEXT`（类型） | `windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT` | `type DPI_AWARENESS_CONTEXT = *mut core::ffi::c_void`（`HiDpi\mod.rs:66`）——是指针不是结构体 | 同上 |
| `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2`（即 -4） | `windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2` | `pub const ...: DPI_AWARENESS_CONTEXT = -4i32 as _`（`HiDpi\mod.rs:42`）。直接把常量传给上行函数。其它：`_UN AWARE=-1`、`_SYSTEM_AWARE=-2`、`_PER_MONITOR_AWARE=-3`、`_UN AWARE_GDISCALED=-5`（以源码为准：依次 `-1,-2,-3,-5` 在 41/43/45 行，名字中间无空格） | 同上 |
| `GetDpiForWindow` | `windows_sys::Win32::UI::HiDpi::GetDpiForWindow` | `fn GetDpiForWindow(hwnd: HWND) -> u32`（`HiDpi\mod.rs:12`） | 同上 |
| `WM_DPICHANGED` | `windows_sys::Win32::UI::WindowsAndMessaging::WM_DPICHANGED` | `pub const WM_DPICHANGED: u32 = 736` 即 `0x02E0`（`WindowsAndMessaging\mod.rs:2396`）。`wParam` 低字 = 新 DPI（u32）；`lParam` = `*const RECT` 指向系统建议的新窗口矩形（屏幕坐标） | `Win32_UI_WindowsAndMessaging`（已启用） |
| `AdjustWindowRectExForDpi`（备查） | `windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi` | `fn(*mut RECT, WINDOW_STYLE, BOOL, WINDOW_EX_STYLE, dpi: u32) -> BOOL`，函数级 cfg 还需 `Win32_UI_WindowsAndMessaging`（已启用） | `Win32_UI_HiDpi`+`Win32_UI_WindowsAndMessaging` |

`WM_DPICHANGED` 处理（lParam 建议矩形必须用，否则窗口尺寸滞后）：

```rust
WM_DPICHANGED => {
    let dpi = wparam as u32;                       // 新 DPI，通常 = GetDpiForWindow(hwnd)
    let r = unsafe { &*(lparam as *const RECT) };  // 系统建议矩形（屏幕坐标）
    unsafe { SetWindowPos(hwnd, std::ptr::null_mut(), r.left, r.top,
             r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE); }
    0
}
```

## 3. Common Controls 初始化（在 Controls，已启用；与 Shell_Common 无关，旧名 Shell_CommonControls 不存在）

| API/类型 | 完整路径 | 关键签名/常量 | feature |
|---|---|---|---|
| `InitCommonControlsEx` | `windows_sys::Win32::UI::Controls::InitCommonControlsEx` | `fn InitCommonControlsEx(picce: *const INITCOMMONCONTROLSEX) -> BOOL`，链接 `comctl32.dll`（`Controls\mod.rs:232`，函数无额外 cfg，模块由 `Win32_UI_Controls` 门控） | `Win32_UI_Controls`（已启用） |
| `INITCOMMONCONTROLSEX`（结构体） | `windows_sys::Win32::UI::Controls::INITCOMMONCONTROLSEX` | `#[repr(C)] struct { dwSize: u32, dwICC: INITCOMMONCONTROLSEX_ICC }`（`Controls\mod.rs:5148-5151`） | 同上 |
| `INITCOMMONCONTROLSEX_ICC`（类型） | `windows_sys::Win32::UI::Controls::INITCOMMONCONTROLSEX_ICC` | `type ... = u32`（`:4585`） | 同上 |
| `ICC_BAR_CLASSES`（即 ICC_BAR=0x0004） | `windows_sys::Win32::UI::Controls::ICC_BAR_CLASSES` | `= 4u32`（`:1278`），含 trackbar/toolbar/status bar 类 | 同上 |
| `ICC_STANDARD_CLASSES`（即 ICC_STANDARD=0x4000） | `windows_sys::Win32::UI::Controls::ICC_STANDARD_CLASSES` | `= 16384u32`（`:1288`） | 同上 |

```rust
let icc = INITCOMMONCONTROLSEX {
    dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
    dwICC: ICC_STANDARD_CLASSES | ICC_BAR_CLASSES,
};
InitCommonControlsEx(&icc);
```

## 4. 窗口创建与消息循环

| API/类型 | 完整路径 | 关键签名/常量 | feature |
|---|---|---|---|
| `GetModuleHandleW` | `windows_sys::Win32::System::LibraryLoader::GetModuleHandleW` | `fn GetModuleHandleW(lpmodulename: PCWSTR) -> HMODULE`（`LibraryLoader\mod.rs:32`）。取本进程实例：传 `std::ptr::null()`（见 §0 第 8 条）。返回 `HMODULE` 与 `HINSTANCE` 同为 `*mut c_void`，可直接赋给 WNDCLASSW 的 `hInstance` | `Win32_System_LibraryLoader`（已启用） |
| `WNDCLASSW`（结构体） | `windows_sys::Win32::UI::WindowsAndMessaging::WNDCLASSW` | `#[repr(C)] #[cfg(Win32_Graphics_Gdi)] struct { style: WNDCLASS_STYLES, lpfnWndProc: WNDPROC, cbClsExtra: i32, cbWndExtra: i32, hInstance: HINSTANCE, hIcon: HICON, hCursor: HCURSOR, hbrBackground: HBRUSH, lpszMenuName: PCWSTR, lpszClassName: PCWSTR }`（`WindowsAndMessaging\mod.rs:3720-3731`）。注意结构体本身 cfg 于 `Win32_Graphics_Gdi`（已启用）才存在 | `Win32_UI_WindowsAndMessaging` + `Win32_Graphics_Gdi` |
| `WNDCLASS_STYLES` | `windows_sys::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES` | `type = u32`（`:2775`），一般填 `0` | `Win32_UI_WindowsAndMessaging` |
| `WNDPROC`（回调类型） | `windows_sys::Win32::UI::WindowsAndMessaging::WNDPROC` | `type WNDPROC = Option<unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT>`（`:3759`） | 同上 |
| `COLOR_WINDOW` | `windows_sys::Win32::Graphics::Gdi::COLOR_WINDOW` | `pub const COLOR_WINDOW: SYS_COLOR_INDEX = 5`，`SYS_COLOR_INDEX = i32`（`Gdi\mod.rs:558,2157`）。`hbrBackground` 填 `(COLOR_WINDOW + 1) as HBRUSH`（`HBRUSH = *mut c_void`，`Gdi\mod.rs:3351`），系统预定义画刷句柄传法，不要 `DeleteObject` 它 | `Win32_Graphics_Gdi`（已启用） |
| `RegisterClassW` | `windows_sys::Win32::UI::WindowsAndMessaging::RegisterClassW` | `fn RegisterClassW(lpwndclass: *const WNDCLASSW) -> u16`（ATOM）（`WindowsAndMessaging\mod.rs:342`）。返回 0 = 失败 | `Win32_UI_WindowsAndMessaging` |
| `CreateWindowExW` | `windows_sys::Win32::UI::WindowsAndMessaging::CreateWindowExW` | `fn(dwexstyle: WINDOW_EX_STYLE, lpclassname: PCWSTR, lpwindowname: PCWSTR, dwstyle: WINDOW_STYLE, x: i32, y: i32, nwidth: i32, nheight: i32, hwndparent: HWND, hmenu: HMENU, hinstance: HINSTANCE, lpparam: *const c_void) -> HWND`（`:71`）。`WINDOW_EX_STYLE`/`WINDOW_STYLE` 均为 `u32` 别名（`:2771,2774`）；`HMENU = *mut c_void`（`:3161`），子控件时此参数复用为控件 ID：`id as HMENU`（如 `1001usize as HMENU`）；顶层窗口传 `null_mut()`。`lpparam` 即 `WM_NCCREATE` 里 `CREATESTRUCTW.lpCreateParams` 的来源 | 同上 |
| `DefWindowProcW` | `windows_sys::Win32::UI::WindowsAndMessaging::DefWindowProcW` | `fn(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT`（`:79`），未处理消息一律转调它 | 同上 |
| `DestroyWindow` | `windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow` | `fn(hwnd: HWND) -> BOOL`（`:90`） | 同上 |
| `ShowWindow` | `windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow` | `fn(hwnd: HWND, ncmdshow: SHOW_WINDOW_CMD) -> BOOL`，`SHOW_WINDOW_CMD = i32`（`:2758`），返回此前可见状态（`:426`） | 同上 |
| `SW_SHOWNORMAL` | `windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL` | `pub const SW_SHOWNORMAL: SHOW_WINDOW_CMD = 1`（`:2239`） | 同上 |
| `UpdateWindow` | `windows_sys::Win32::Graphics::Gdi::UpdateWindow`（⚠不在 WindowsAndMessaging） | `fn(hwnd: HWND) -> BOOL`（`Gdi\mod.rs:391`） | `Win32_Graphics_Gdi`（已启用） |
| `SetFocus` | `windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus`（⚠不在 WindowsAndMessaging） | `fn(hwnd: HWND) -> HWND` 返回原焦点窗口（`KeyboardAndMouse\mod.rs:36`） | `Win32_UI_Input_KeyboardAndMouse`（已启用） |
| `MSG`（结构体） | `windows_sys::Win32::UI::WindowsAndMessaging::MSG` | `#[repr(C)] struct MSG { hwnd: HWND, message: u32, wParam: WPARAM, lParam: LPARAM, time: u32, pt: POINT }`（`WindowsAndMessaging\mod.rs:3438-3445`） | `Win32_UI_WindowsAndMessaging` |
| `GetMessageW` | `windows_sys::Win32::UI::WindowsAndMessaging::GetMessageW` | `fn(lpmsg: *mut MSG, hwnd: HWND, wmsgfiltermin: u32, wmsgfiltermax: u32) -> BOOL`（`:186`）。返回 `BOOL(i32)` 语义：`>0` 有消息、`0` 是 `WM_QUIT`、`-1` 出错。主循环写 `while GetMessageW(&mut msg, null_mut(), 0, 0) > 0`；`hwnd` 传 null = 本线程全部消息 | 同上 |
| `TranslateMessage` | `windows_sys::Win32::UI::WindowsAndMessaging::TranslateMessage` | `fn(lpmsg: *const MSG) -> BOOL`（`:438`），TRUE 表示产生了 `WM_CHAR` 等字符消息（结果一般忽略，不影响循环） | 同上 |
| `DispatchMessageW` | `windows_sys::Win32::UI::WindowsAndMessaging::DispatchMessageW` | `fn(lpmsg: *const MSG) -> LRESULT`（`:97`） | 同上 |
| `PostQuitMessage` | `windows_sys::Win32::UI::WindowsAndMessaging::PostQuitMessage` | `fn(nexitcode: i32)`（`:327`），无返回值；在 `WM_DESTROY` 里调用（见 §11） | 同上 |

```rust
// 注册类（hInstance 取本进程模块；窗口类名/标题需是带 \0 的宽字符串 Vec<u16>，指针在调用期间必须有效）
let wc = WNDCLASSW {
    style: 0,
    lpfnWndProc: Some(wnd_proc),
    cbClsExtra: 0, cbWndExtra: 0,
    hInstance: unsafe { GetModuleHandleW(std::ptr::null()) },
    hIcon: std::ptr::null_mut(), hCursor: std::ptr::null_mut(),
    hbrBackground: (COLOR_WINDOW + 1) as HBRUSH,
    lpszMenuName: std::ptr::null(), lpszClassName: class_name.as_ptr(),
};
RegisterClassW(&wc);

// 主消息循环
let mut msg: MSG = unsafe { std::mem::zeroed() };
while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
    unsafe { TranslateMessage(&msg); DispatchMessageW(&msg); }
}
```

## 5. 控件类名与样式常量

| API/常量 | 完整路径 | 关键签名/常量/类型 | feature |
|---|---|---|---|
| `WC_BUTTON`（"Button"） | `windows_sys::Win32::UI::Controls::WC_BUTTON` | `pub const WC_BUTTON: PCWSTR = w!("Button")`（`Controls\mod.rs:4188`）。常量本身就是 `PCWSTR`，直接传给 `CreateWindowExW` 的类名参数，无需手动造宽字符串 | `Win32_UI_Controls`（已启用） |
| `WC_STATIC`（"Static"） | `windows_sys::Win32::UI::Controls::WC_STATIC` | `PCWSTR = w!("Static")`（`:4220`） | 同上 |
| `WC_EDIT`（"Edit"） | `windows_sys::Win32::UI::Controls::WC_EDIT` | `PCWSTR = w!("Edit")`（`:4195`） | 同上 |
| `WC_COMBOBOX`（"ComboBox"） | `windows_sys::Win32::UI::Controls::WC_COMBOBOX` | `PCWSTR = w!("ComboBox")`（`:4189`） | 同上 |
| `TRACKBAR_CLASS`（"msctls_trackbar32"） | `windows_sys::Win32::UI::Controls::TRACKBAR_CLASS` | `PCWSTR = w!("msctls_trackbar32")`（`:3620`；另有 `TRACKBAR_CLASSW` 同值）。**没有**名为 `MSCTLS_TRACKBAR32` 的常量，用这个 | 同上 |
| `WS_CHILD` / `WS_VISIBLE` / `WS_TABSTOP` / `WS_BORDER` / `WS_VSCROLL` | `windows_sys::Win32::UI::WindowsAndMessaging::{WS_CHILD,WS_VISIBLE,WS_TABSTOP,WS_BORDER,WS_VSCROLL}` | 均为 `WINDOW_STYLE = u32`：`WS_CHILD=0x40000000`、`WS_VISIBLE=0x10000000`、`WS_TABSTOP=0x00010000`、`WS_BORDER=0x00800000`、`WS_VSCROLL=0x00200000`（`:2667,2663,2615,2668,2617` 附近） | `Win32_UI_WindowsAndMessaging` |
| `BS_AUTOCHECKBOX` / `BS_PUSHBUTTON` / `BS_DEFPUSHBUTTON` | `windows_sys::Win32::UI::WindowsAndMessaging::{BS_AUTOCHECKBOX,BS_PUSHBUTTON,BS_DEFPUSHBUTTON}` | **裸 `i32`**：`3 / 0 / 1`（`:507,523,513`）。拼样式要 `BS_AUTOCHECKBOX as u32`；`BS_PUSHBUTTON=0` 加不加都一样 | 同上 |
| `ES_AUTOHSCROLL` | `windows_sys::Win32::UI::WindowsAndMessaging::ES_AUTOHSCROLL` | **裸 `i32` = 128**（`:761`），拼样式写 `ES_AUTOHSCROLL as u32` | 同上 |
| `SS_LEFT` | `windows_sys::Win32::System::SystemServices::SS_LEFT`（⚠） | `pub const SS_LEFT: STATIC_STYLES = 0u32`，`STATIC_STYLES = u32`（`SystemServices\mod.rs:2059,2640`）。无该 feature 时 import 失败 → 改用字面 `0u32`（见 §0 第 4 条） | `Win32_System_SystemServices`（⚠未启用） |
| `CBS_DROPDOWNLIST` | `windows_sys::Win32::UI::WindowsAndMessaging::CBS_DROPDOWNLIST` | **裸 `i32` = 3**（`:548`），拼样式写 `CBS_DROPDOWNLIST as u32`，常配 `\| WS_VSCROLL` | `Win32_UI_WindowsAndMessaging` |
| `TBS_AUTOTICKS` / `TBS_BOTH` | `windows_sys::Win32::UI::Controls::{TBS_AUTOTICKS,TBS_BOTH}` | `u32 = 1 / 8`（`Controls\mod.rs:2991-2992`），可直接与 `WINDOW_STYLE(u32)` 相或 | `Win32_UI_Controls` |

控件创建示例（子控件样式 = `WS_CHILD|WS_VISIBLE|...`，`hmenu` 参数传控件 ID）：

```rust
CreateWindowExW(0, WC_BUTTON, text.as_ptr(), WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
    x, y, w, h, hwnd_parent, ID_CHECK as HMENU, h_instance, std::ptr::null())
```

## 6. SendMessage 与各控件消息

| API/常量 | 完整路径 | 关键签名/常量/参数转法 | feature |
|---|---|---|---|
| `SendMessageW` | `windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW` | `fn(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT`（`WindowsAndMessaging\mod.rs:365`）。转法：数值 → `v as WPARAM`（WPARAM=usize）或 `v as LPARAM`（LPARAM=isize，负值如 -1 直接 `(-1isize) as WPARAM`）；指针 → `ptr as LPARAM` / `ptr as WPARAM`；返回 `LRESULT(isize)`，错误码与合法值重叠的要按控件语义判（如 CB_ADDSTRING 失败 -1） | `Win32_UI_WindowsAndMessaging` |
| `TBM_SETRANGE` | `windows_sys::Win32::UI::Controls::TBM_SETRANGE` | `u32 = 1030`（`Controls\mod.rs:2904`）。`wParam` = 是否重绘（非 0 为 TRUE）；`lParam` = 打包范围 `((max as u16 as u32) << 16 \| (min as u16 as u32)) as LPARAM`（min/max 各占 32 位中的 16 位有符号短整型） | `Win32_UI_Controls`（已启用，确认在 Controls 而非 WindowsAndMessaging） |
| `TBM_GETPOS` | **windows-sys 无此常量** | 用 `WM_USER` 代替：`windows_sys::Win32::UI::WindowsAndMessaging::WM_USER = 1024`（`:2598`），SDK 定义即 `#define TBM_GETPOS (WM_USER)`。`SendMessageW(trackbar, WM_USER, 0, 0) as i32` 取当前值 | `Win32_UI_WindowsAndMessaging` |
| `TBM_SETPOS` | `windows_sys::Win32::UI::Controls::TBM_SETPOS` | `u32 = 1029`（`Controls\mod.rs:2902`）。`wParam` = 是否同步重绘；`lParam` = 位置（LPARAM 直装整数） | `Win32_UI_Controls` |
| `TBM_SETPAGESIZE` | `windows_sys::Win32::UI::Controls::TBM_SETPAGESIZE` | `u32 = 1045`（`:2901`）。`wParam` = 0（保留）；`lParam` = 页步长。另 `TBM_GETPAGESIZE=1046`（`:2887`）可查 | 同上 |
| `CB_ADDSTRING` | `windows_sys::Win32::UI::WindowsAndMessaging::CB_ADDSTRING` | `u32 = 323 (0x0143)`（`:558`）。`wParam`=0；`lParam`=字符串 `PCWSTR as LPARAM`；返回新项索引，`CB_ERR(-1)` 为失败 | `Win32_UI_WindowsAndMessaging` |
| `CB_SETCURSEL` | `windows_sys::Win32::UI::WindowsAndMessaging::CB_SETCURSEL` | `u32 = 334 (0x014E)`（`:588`）。`wParam`=索引（`(idx as isize) as WPARAM`，-1 清除选中）；`lParam`=0 | 同上 |
| `CB_GETCURSEL` | `windows_sys::Win32::UI::WindowsAndMessaging::CB_GETCURSEL` | `u32 = 327 (0x0147)`（`:567`）。`wParam/lParam`=0；返回选中索引，**-1 = 无选中** | 同上 |
| `CB_RESETCONTENT` | `windows_sys::Win32::UI::WindowsAndMessaging::CB_RESETCONTENT` | `u32 = 331 (0x014B)`（`:586`）。`wParam/lParam`=0，清空全部项 | 同上 |
| `EM_LIMITTEXT` | `windows_sys::Win32::UI::Controls::EM_LIMITTEXT` | `u32 = 197 (0x00C5)`（`Controls\mod.rs:890`）。`wParam`=最大字符数（usize）；`lParam`=0 | `Win32_UI_Controls` |
| `WM_GETTEXTLENGTH` | `windows_sys::Win32::UI::WindowsAndMessaging::WM_GETTEXTLENGTH` | `u32 = 14`（`:2427`）。返回文本长（TCHAR 个数，**不含**结尾 `\0`；W 版即 u16 个数） | `Win32_UI_WindowsAndMessaging` |
| `WM_GETTEXT` | `windows_sys::Win32::UI::WindowsAndMessaging::WM_GETTEXT` | `u32 = 13`（`:2426`）。`wParam`=缓冲区容量（TCHAR 个数，含结尾 `\0` 的空间）；`lParam`=缓冲区 `PWSTR as LPARAM`；返回实际复制的 TCHAR 数（不含 `\0`） | 同上 |
| `SetWindowTextW` | `windows_sys::Win32::UI::WindowsAndMessaging::SetWindowTextW` | `fn(hwnd: HWND, lpstring: PCWSTR) -> BOOL`（`:417`）。STATIC/EDIT/BUTTON 设文本都走它（内部即 `WM_SETTEXT=12`） | 同上 |
| `GetWindowTextW` | `windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW` | `fn(hwnd: HWND, lpstring: PWSTR, nmaxcount: i32) -> i32`（`:221`）。语义：`nmaxcount` = 缓冲区 TCHAR 总容量（**含**结尾 `\0`）；返回复制的 TCHAR 数（不含 `\0`），返回 `nmaxcount-1` 附近要怀疑截断并扩容重读。典型：先 `WM_GETTEXTLENGTH`/`SendMessageW` 取长，分配 `len+1` 再调本函数。TCHAR 在 W 版恒为 u16 | 同上 |
| `BM_GETCHECK` / `BM_SETCHECK`（备查，复选框读写） | `windows_sys::Win32::UI::WindowsAndMessaging::{BM_GETCHECK,BM_SETCHECK}` | `u32 = 240 / 241`（`:478,481`）。`BM_GETCHECK` 返回 `BST_CHECKED(1)/BST_UNCHECKED(0)`，但 `BST_CHECKED` 常量在 `UI\Controls`（`DLG_BUTTON_CHECK_STATE = u32`，`=1/0`，`Controls\mod.rs:373,377,4501`），比较写 `result == BST_CHECKED as isize`；`BM_SETCHECK` 的 `wParam` 传 `BST_CHECKED as WPARAM` | `Win32_UI_WindowsAndMessaging` / `Win32_UI_Controls` |
| `WM_SETFONT`（备查，字体下发子控件） | `windows_sys::Win32::UI::WindowsAndMessaging::WM_SETFONT` | `u32 = 48 (0x0030)`（`:2565`）。`SendMessageW(child, WM_SETFONT, font as WPARAM, 1)`，`lParam=1` 表示重绘 | `Win32_UI_WindowsAndMessaging` |

## 7. 字体 / GDI / MulDiv

| API/类型 | 完整路径 | 关键签名/常量 | feature |
|---|---|---|---|
| `CreateFontW` | `windows_sys::Win32::Graphics::Gdi::CreateFontW` | `fn(cheight: i32, cwidth: i32, cescapement: i32, corientation: i32, cweight: i32, bitalic: u32, bunderline: u32, bstrikeout: u32, icharset: u32, ioutprecision: u32, iclipprecision: u32, iquality: u32, ipitchandfamily: u32, pszfacename: PCWSTR) -> HFONT`（`Gdi\mod.rs:54`）。注意参数类型与 LOGFONTW 字段类型**不同**：这里 icharset 等是 u32，而 `DEFAULT_CHARSET` 等常量是 u8 别名 → 必须 `as u32`；`cweight` 是 i32 而 `FW_*` 是 `FONT_WEIGHT = u32` → `FW_SEMIBOLD as i32`。`cheight` 负值 = 按逻辑像素高度（常用 `-MulDiv(9, dpi, 72)` 取 9pt） | `Win32_Graphics_Gdi`（已启用） |
| `CreateFontIndirectW` | `windows_sys::Win32::Graphics::Gdi::CreateFontIndirectW` | `fn(lplf: *const LOGFONTW) -> HFONT`（`Gdi\mod.rs:52`） | 同上 |
| `LOGFONTW`（结构体） | `windows_sys::Win32::Graphics::Gdi::LOGFONTW` | `#[repr(C)] struct { lfHeight: i32, lfWidth: i32, lfEscapement: i32, lfOrientation: i32, lfWeight: i32, lfItalic: u8, lfUnderline: u8, lfStrikeOut: u8, lfCharSet: FONT_CHARSET, lfOutPrecision: FONT_OUTPUT_PRECISION, lfClipPrecision: FONT_CLIP_PRECISION, lfQuality: FONT_QUALITY, lfPitchAndFamily: u8, lfFaceName: [u16; 32] }`（`Gdi\mod.rs:3402-3417`）。常量类型：`FONT_CHARSET/FONT_OUTPUT_PRECISION/FONT_CLIP_PRECISION/FONT_QUALITY/FONT_PITCH/FONT_FAMILY` 均为 `u8`（`:2117-2123`），`FONT_WEIGHT = u32`（`:2125`）。`lfFaceName` 是定长 `[u16;32]`，需手动拷贝+补 0、最多 31 字符+`\0` | 同上 |
| `DEFAULT_GUI_FONT` | `windows_sys::Win32::Graphics::Gdi::DEFAULT_GUI_FONT` | `pub const DEFAULT_GUI_FONT: GET_STOCK_OBJECT_FLAGS = 17`，`GET_STOCK_OBJECT_FLAGS = i32`（`Gdi\mod.rs:609,2131`）。用法：`GetStockObject(DEFAULT_GUI_FONT) as HFONT`。系统库存对象**不可 `DeleteObject`** | 同上 |
| `GetStockObject`（备查） | `windows_sys::Win32::Graphics::Gdi::GetStockObject` | `fn(i: GET_STOCK_OBJECT_FLAGS) -> HGDIOBJ`（`Gdi\mod.rs:211`） | 同上 |
| `FW_NORMAL` / 字重常量（备查） | `windows_sys::Win32::Graphics::Gdi::{FW_NORMAL,FW_REGULAR,FW_SEMIBOLD,FW_BOLD,...}` | `FONT_WEIGHT(u32)`：`FW_NORMAL=400`、`FW_SEMIBOLD=600`、`FW_BOLD=700`（`Gdi\mod.rs:1314-1326`）。`CreateFontW` 传 `as i32`，LOGFONTW 的 `lfWeight: i32` 也要 `as i32` | 同上 |
| 字体字符集/精度常量（备查） | `windows_sys::Win32::Graphics::Gdi::{DEFAULT_CHARSET,OUT_DEFAULT_PRECIS,CLIP_DEFAULT_PRECIS,DEFAULT_QUALITY,DEFAULT_PITCH,FF_DECORATIVE}` | 均为 u8 别名常量：`DEFAULT_CHARSET=1`、`OUT_DEFAULT_PRECIS=0`、`CLIP_DEFAULT_PRECIS=0`、`DEFAULT_QUALITY=0`、`DEFAULT_PITCH=0`、`FF_DECORATIVE=80`（`Gdi\mod.rs:504,608,611-612,1282,1620`）。给 `CreateFontW` 时全部 `as u32`，且 `ipitchandfamily` 常写 `(DEFAULT_PITCH \| FF_DECORATIVE) as u32` 之类组合（先在 u8 或 u32 内或再转） | 同上 |
| `GetDC` | `windows_sys::Win32::Graphics::Gdi::GetDC` | `fn(hwnd: HWND) -> HDC`（`Gdi\mod.rs:161`，链接 user32.dll 但模块在 Gdi 下） | 同上 |
| `ReleaseDC` | `windows_sys::Win32::Graphics::Gdi::ReleaseDC` | `fn(hwnd: HWND, hdc: HDC) -> i32`（`:303`），必须与 `GetDC` 的 hwnd 配对 | 同上 |
| `SelectObject` | `windows_sys::Win32::Graphics::Gdi::SelectObject` | `fn(hdc: HDC, h: HGDIOBJ) -> HGDIOBJ`（`:320`），**返回被替换掉的旧对象**；恢复字体的标准做法：保存返回值 → 用新字体 → `SelectObject(dc, 旧字体)` 恢复 → 再 `DeleteObject(新字体)`。直接把新 `HFONT` 传参需转 `HGDIOBJ`（同一 `*mut c_void` 别名，可直接传或 `as HGDIOBJ`）；返回的 `HGDIOBJ` 恢复时同理 | 同上 |
| `DeleteObject` | `windows_sys::Win32::Graphics::Gdi::DeleteObject` | `fn(ho: HGDIOBJ) -> BOOL`（`:77`）。只删自己 `CreateFontW/Indirect` 创建的；库存字体（DEFAULT_GUI_FONT）与系统画刷（COLOR_WINDOW+1）禁止删；且不可删当前选入 DC 的对象（先恢复再删） | 同上 |
| `MulDiv` | `windows_sys::Win32::System::WindowsProgramming::MulDiv`（⚠） | `fn(nnumber: i32, nnumerator: i32, ndenominator: i32) -> i32`（`WindowsProgramming\mod.rs:110`，kernel32）。做 DPI 缩放：`MulDiv(value, dpi as i32, 96)`。返回实际是 `nnumber * nnumerator / ndenominator` 并四舍五入 | `Win32_System_WindowsProgramming`（⚠未启用） |

## 8. 定时器

| API/类型 | 完整路径 | 关键签名/常量 | feature |
|---|---|---|---|
| `SetTimer` | `windows_sys::Win32::UI::WindowsAndMessaging::SetTimer` | `fn(hwnd: HWND, nidevent: usize, uelapse: u32, lptimerfunc: TIMERPROC) -> usize`（`WindowsAndMessaging\mod.rs:406`）。传 `TIMERPROC = None` 时到时给 `hwnd` 发 `WM_TIMER`，`wParam` = nidevent；返回实际定时器 ID（0 = 失败） | `Win32_UI_WindowsAndMessaging`（已启用） |
| `KillTimer` | `windows_sys::Win32::UI::WindowsAndMessaging::KillTimer` | `fn(hwnd: HWND, uidevent: usize) -> BOOL`（`:258`），传创建时同一个 ID；窗口销毁时系统自动清理，但手动调用更稳妥 | 同上 |
| `TIMERPROC`（类型） | `windows_sys::Win32::UI::WindowsAndMessaging::TIMERPROC` | `type = Option<unsafe extern "system" fn(HWND, u32, usize, u32)>`（`:3757`，参数依次 hwnd/消息/定时器ID/系统时间） | 同上 |
| `WM_TIMER` | `windows_sys::Win32::UI::WindowsAndMessaging::WM_TIMER` | `u32 = 275 (0x0113)`（`:2590`）。处理时 `wparam` 即定时器 ID | 同上 |

## 9. 消息框

| API/类型 | 完整路径 | 关键签名/常量 | feature |
|---|---|---|---|
| `MessageBoxW` | `windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW` | `fn(hwnd: HWND, lptext: PCWSTR, lpcaption: PCWSTR, utype: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT`（`WindowsAndMessaging\mod.rs:288`）。模式/无owner 时 hwnd 传 null；返回 `MESSAGEBOX_RESULT(i32)`，如 `IDOK=1`（`:1153`）、`IDCANCEL=2`（`:1110`） | `Win32_UI_WindowsAndMessaging`（已启用） |
| `MB_OK` / `MB_ICONWARNING` / `MB_ICONERROR` | `windows_sys::Win32::UI::WindowsAndMessaging::{MB_OK,MB_ICONWARNING,MB_ICONERROR}` | 均为 `MESSAGEBOX_STYLE = u32`（`:2737`）：`MB_OK=0`、`MB_ICONERROR=0x10 (16)`、`MB_ICONWARNING=0x30 (48)`（`:1305,1312,1316`）。拼法 `MB_OK \| MB_ICONWARNING`（u32 直接相或） | 同上 |

```rust
MessageBoxW(hwnd, text.as_ptr(), caption.as_ptr(), MB_OK | MB_ICONWARNING);
```

## 10. 窗口操作（EnableWindow / IsWindow / 定位）

| API/常量 | 完整路径 | 关键签名/常量 | feature |
|---|---|---|---|
| `EnableWindow` | `windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow`（⚠不在 WindowsAndMessaging） | `fn(hwnd: HWND, benable: BOOL) -> BOOL`（`KeyboardAndMouse\mod.rs:4`），返回窗口此前是否启用。禁用组装期控件防输入时用 | `Win32_UI_Input_KeyboardAndMouse`（已启用） |
| `IsWindow` | `windows_sys::Win32::UI::WindowsAndMessaging::IsWindow` | `fn(hwnd: HWND) -> BOOL`（`WindowsAndMessaging\mod.rs:252`） | `Win32_UI_WindowsAndMessaging` |
| `MapWindowPoints` | `windows_sys::Win32::Graphics::Gdi::MapWindowPoints`（⚠在 Gdi） | `fn(hwndfrom: HWND, hwndto: HWND, lppoints: *mut POINT, cpoints: u32) -> i32`（`Gdi\mod.rs:262`）。一端传 null 表示屏幕坐标 | `Win32_Graphics_Gdi` |
| `SetWindowPos` | `windows_sys::Win32::UI::WindowsAndMessaging::SetWindowPos` | `fn(hwnd: HWND, hwndinsertafter: HWND, x: i32, y: i32, cx: i32, cy: i32, uflags: SET_WINDOW_POS_FLAGS) -> BOOL`（`:415`）。移动+改尺寸+Z序三合一；`hwndinsertafter` 传 `HWND_TOP`（此处为 0，`:1101`，类型 HWND）或 null 均可理解为不改变相对 Z 序（配合 `SWP_NOZORDER`） | `Win32_UI_WindowsAndMessaging` |
| `SWP_*` 常量 | `windows_sys::Win32::UI::WindowsAndMessaging::{SWP_NOSIZE,SWP_NOMOVE,SWP_NOZORDER,SWP_NOACTIVATE,SWP_FRAMECHANGED,SWP_SHOWWINDOW,...}` | 均为 `SET_WINDOW_POS_FLAGS = u32`（`:2757`）：`SWP_NOSIZE=1`、`SWP_NOMOVE=2`、`SWP_NOZORDER=4`、`SWP_NOACTIVATE=16`、`SWP_FRAMECHANGED=32`、`SWP_SHOWWINDOW=64` 等（`:2210-2217` 附近），直接相或 | 同上 |
| `MoveWindow` | `windows_sys::Win32::UI::WindowsAndMessaging::MoveWindow` | `fn(hwnd: HWND, x: i32, y: i32, nwidth: i32, nheight: i32, brepaint: BOOL) -> BOOL`（`:291`）。只移位/改尺寸不碰 Z 序时比 SetWindowPos 简单 | 同上 |

## 11. 键盘、通知码、GWLP_USERDATA、WM_NCCREATE、关闭语义

| API/常量 | 完整路径 | 关键签名/常量/语义 | feature |
|---|---|---|---|
| `WM_KEYDOWN` | `windows_sys::Win32::UI::WindowsAndMessaging::WM_KEYDOWN` | `u32 = 256 (0x0100)`（`WindowsAndMessaging\mod.rs:2456`）。`wParam` = 虚拟键码，`lParam` = 按键重复次数/扫描码等低位信息 | `Win32_UI_WindowsAndMessaging`（已启用） |
| `VK_ESCAPE` | `windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE` | `pub const VK_ESCAPE: VIRTUAL_KEY = 27`，`VIRTUAL_KEY = u16`（`KeyboardAndMouse\mod.rs:267,487`）。与 `wParam` 比较：`wparam == VK_ESCAPE as WPARAM`（usize 转换）。另 `VK_RETURN=13` 同文件同类型（`:429`） | `Win32_UI_Input_KeyboardAndMouse`（已启用） |
| `WM_COMMAND` | `windows_sys::Win32::UI::WindowsAndMessaging::WM_COMMAND` | `u32 = 273 (0x0111)`（`:2373`）。解码：控件ID = `LOWORD(wParam)`，通知码 = `HIWORD(wParam)`，控件 HWND = `lParam`。按钮/EDIT/COMBOBOX 的通知都走这里 | 同上 |
| `BN_CLICKED` / `EN_CHANGE` / `EN_KILLFOCUS` / `CBN_SELCHANGE` | `windows_sys::Win32::UI::WindowsAndMessaging::{BN_CLICKED,EN_CHANGE,EN_KILLFOCUS,CBN_SELCHANGE}` | 均为 `u32`：`BN_CLICKED=0`（`:486`）、`CBN_SELCHANGE=1`（`:541`，CBN 族）、`EN_CHANGE=768 (0x0300)`（`:753`）、`EN_KILLFOCUS=512 (0x0200)`（`:756`，EN 族）。判断：`HIWORD(wparam) as u32 == EN_CHANGE` 等 | 同上（均已启用） |
| `WM_HSCROLL` / `WM_VSCROLL` / `TB_THUMBTRACK` 等 | `WM_HSCROLL`/`WM_VSCROLL` 在 `WindowsAndMessaging`；`TB_*` 在 `UI\Controls` | `WM_HSCROLL = 276 (0x0114)`、`WM_VSCROLL = 277`（`:2433,2601`）；`TB_THUMBPOSITION=4`、`TB_THUMBTRACK=5`、`TB_TOP=6`、`TB_ENDTRACK=8` 均 `u32`（`Controls\mod.rs:3129-3131,3029`）。trackbar 横向时父窗口收 `WM_HSCROLL`，`LOWORD(wParam)` 为上述 TB_* 码，`lParam` = trackbar 的 HWND，据此识别是哪个 trackbar，位置用 TBM_GETPOS（即 WM_USER）取。**不存在 `TBN_THUMBPOSITIONING`**（见 §0 第 7 条） | 控件已启用 / WindowsAndMessaging 已启用 |
| `GWLP_USERDATA` | `windows_sys::Win32::UI::WindowsAndMessaging::GWLP_USERDATA` | `pub const GWLP_USERDATA: WINDOW_LONG_PTR_INDEX = -21`，`WINDOW_LONG_PTR_INDEX = i32`（`:967,2772`）。同值别名 `GWL_USERDATA = -21` 也在同文件（`:974`），存指针时两者数值相同，但语义上配 Ptr 版 API | `Win32_UI_WindowsAndMessaging` |
| `GetWindowLongPtrW` | `windows_sys::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW` | `fn(hwnd: HWND, nindex: WINDOW_LONG_PTR_INDEX) -> isize`（`:212`） | 同上 |
| `SetWindowLongPtrW` | `windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW` | `fn(hwnd: HWND, nindex: WINDOW_LONG_PTR_INDEX, dwnewlong: isize) -> isize`（`:412`），返回旧值。存 `*mut State`：`state as isize`；取回：`ptr as *mut State`。ARM64 必须用 Ptr 版（另有 `GetWindowLongW -> i32`/`SetWindowLongW(i32) -> i32` 在 `:213,:413`，会截断指针，禁止存 userdata） | 同上 |
| `WM_NCCREATE` | `windows_sys::Win32::UI::WindowsAndMessaging::WM_NCCREATE` | `u32 = 129 (0x0081)`（`:2496`）。其 `lParam` = `*const CREATESTRUCTW`；窗口过程若返回 FALSE 创建失败，故存 userdata 后必须返回 TRUE(1) | 同上 |
| `CREATESTRUCTW`（结构体） | `windows_sys::Win32::UI::WindowsAndMessaging::CREATESTRUCTW` | `#[repr(C)] struct { lpCreateParams: *mut c_void, hInstance: HINSTANCE, hMenu: HMENU, hwndParent: HWND, cy: i32, cx: i32, y: i32, x: i32, style: i32, lpszName: PCWSTR, lpszClass: PCWSTR, dwExStyle: WINDOW_EX_STYLE }`（`:2857-2870`）。`lpCreateParams` 即 `CreateWindowExW` 的 `lpparam`，是把 Rust 状态指针带进窗口过程的唯一入口 | 同上 |
| `WM_CREATE`（备查，与上衔接） | `windows_sys::Win32::UI::WindowsAndMessaging::WM_CREATE` | `u32 = 1`（`:2380`）。到这一步 userdata 已可在 `WM_NCCREATE` 存好；`GetWindowLongPtrW(hwnd, GWLP_USERDATA)` 取的是先前存入的指针 | 同上 |
| `WM_CLOSE` / `WM_DESTROY` | `windows_sys::Win32::UI::WindowsAndMessaging::{WM_CLOSE,WM_DESTROY}` | `WM_CLOSE = 16 (0x0010)`（`:2372`）：用户请求关闭（点 X/Alt+F4；系统也可能发）→ 默认处理是 `DefWindowProcW` 调 `DestroyWindow`。`WM_DESTROY = 2 (0x0002)`（`:2391`）：窗口已销毁完毕 → 主窗口在此 `PostQuitMessage(0)`。不要在 WM_CLOSE 里直接 PostQuit（窗口还没真销毁，子控件清理不走）；主窗口在 WM_DESTROY 退消息循环；子窗口在 WM_DESTROY 一般不退 | 同上 |

```rust
// WM_NCCREATE：从 CREATESTRUCTW 取 lpCreateParams 存入 GWLP_USERDATA（必须在创建早期，否则后续消息取不到状态）
WM_NCCREATE => unsafe {
    let cs = &*(lparam as *const CREATESTRUCTW);
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
    1 // TRUE：创建继续；返回 0 则 CreateWindowExW 失败
},
// WM_CLOSE 不拦截：交给 DefWindowProcW 走默认销毁路径；
WM_CLOSE => return DefWindowProcW(hwnd, msg, wparam, lparam),
WM_DESTROY => { PostQuitMessage(0); 0 }
```

## 12. 客户区与坐标（简查）

| API/类型 | 完整路径 | 关键签名 | feature |
|---|---|---|---|
| `GetClientRect` | `windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect` | `fn(hwnd: HWND, lprect: *mut RECT) -> BOOL`（`WindowsAndMessaging\mod.rs:143`） | `Win32_UI_WindowsAndMessaging` |
| `RECT` | `windows_sys::Win32::Foundation::RECT` | 见 §1，`left/top/right/bottom: i32`。客户区矩形恒以 (0,0) 为左上 | `Win32_Foundation` |
| `ClientToScreen` | `windows_sys::Win32::Graphics::Gdi::ClientToScreen`（⚠在 Gdi） | `fn(hwnd: HWND, lppoint: *mut POINT) -> BOOL`（`Gdi\mod.rs:21`） | `Win32_Graphics_Gdi` |

## 13. Feature 对照：现有清单够不够

现有（`crates/passgen-windows/Cargo.toml`，只读复核；`..._CommonControls` 已由主智能体修正为下列 `Win32_UI_Shell_Common`）：

```
Win32_Foundation, Win32_Graphics_Gdi, Win32_System_DataExchange, Win32_System_Memory,
Win32_System_LibraryLoader, Win32_System_Threading, Win32_UI_Controls,
Win32_UI_Shell_Common, Win32_UI_WindowsAndMessaging, Win32_UI_Input_KeyboardAndMouse
```

| feature | 0.59.0 中存在？ | 本文档清单所需 | 结论 |
|---|---|---|---|
| `Win32_Foundation` | ✅ | HWND/RECT/WPARAM 等基础类型，几乎所有路径的根 | 保留（已启用） |
| `Win32_Graphics_Gdi` | ✅ | Gdi 模块：COLOR_WINDOW/GetDC/字体/SelectObject/DeleteObject，及 WNDCLASSW 的 cfg、UpdateWindow/MapWindowPoints/ClientToScreen | 保留（已启用） |
| `Win32_System_DataExchange` | ✅ 存在 | 本清单无任何 API 落在该模块（剪贴板不在清单内） | 可留可删：不报错，但对本清单无用，建议删以减小面（删前确认 GUI 子智能体没私下用剪贴板） |
| `Win32_System_Memory` | ✅ 存在 | 本清单无直接落点 | 同上，可删（无害保留亦可） |
| `Win32_System_LibraryLoader` | ✅ | `GetModuleHandleW` | 保留（已启用） |
| `Win32_System_Threading` | ✅ | 本清单无直接落点 | 可留可删（无害） |
| `Win32_UI_Controls` | ✅ | InitCommonControlsEx/ICC_*/WC_*/TRACKBAR_CLASS/TBM_*/TBS_*/EM_LIMITTEXT | 保留（已启用） |
| `Win32_UI_Shell_CommonControls`（旧写法） | ❌ **不存在于 0.59.0**，正确存在名是 `Win32_UI_Shell_Common` | —（ICC 不在此模块） | 主智能体已修正为 `Win32_UI_Shell_Common`（真实存在，启用 `UI\Shell`）。该 feature 对本清单非必需：ICC 所需的 `InitCommonControlsEx` 等在 `Win32_UI_Controls` 下（见 §3）；留着 `Shell_Common` 无害（仅多编译 Shell 模块），可删可留，切勿再写回 `..._CommonControls` |
| `Win32_UI_WindowsAndMessaging` | ✅ | 窗口创建/消息循环/样式/通知码/定时器/消息框/SetWindowPos/SWP_* 等绝大多数 | 保留（已启用） |
| `Win32_UI_Input_KeyboardAndMouse` | ✅（自动带 `Win32_UI_Input` 等父级） | EnableWindow/SetFocus/VK_ESCAPE | 保留（已启用） |
| `Win32_UI_HiDpi` | ✅ | SetProcessDpiAwarenessContext/GetDpiForWindow/DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 | **新增（必需）** |
| `Win32_System_WindowsProgramming` | ✅ | MulDiv | **新增（条件必需）**：代码 import MulDiv 就加；改走 `(x*dpi)/96` 公式则可不加 |
| `Win32_System_SystemServices` | ✅ | SS_LEFT（STATIC_STYLES） | **新增（条件必需）**：代码 import SS_LEFT 就加；样式里用字面 `0u32` 替代则可不加 |

结论：原清单「不存在的 feature」问题已由主智能体修正（`Win32_UI_Shell_CommonControls` → `Win32_UI_Shell_Common`）；但现有清单仍**不够**——DPI/MulDiv/SS_LEFT 三处落点尚缺 feature。仍待主智能体处理的改动（本核查未改动任何 Cargo/Rust 文件）：

1. ~~删除 `"Win32_UI_Shell_CommonControls"`~~：已修正为 `"Win32_UI_Shell_Common"`（真实存在但对本清单非必需，可留可删）；
2. 新增 `"Win32_UI_HiDpi"`（必需）；
3. 二选一新增 `"Win32_System_WindowsProgramming"`（要用 MulDiv）；
4. 二选一新增 `"Win32_System_SystemServices"`（要用 SS_LEFT 常量名）；
5. `Win32_System_DataExchange`/`Win32_System_Memory`/`Win32_System_Threading` 本清单无落点，可删（删前与 GUI 子智能体对齐）或保留，无正确性影响。

建议改后清单（保留无落点三项的极简版）：

```toml
windows-sys = { version = "0.59", features = [
    "Win32_Foundation",
    "Win32_Graphics_Gdi",
    "Win32_System_LibraryLoader",
    "Win32_System_SystemServices",       # 新增：SS_LEFT（或代码改 0u32 后可省）
    "Win32_System_WindowsProgramming",   # 新增：MulDiv（或代码改公式后可省）
    "Win32_UI_Controls",
    "Win32_UI_HiDpi",                    # 新增：DPI API（必需）
    "Win32_UI_WindowsAndMessaging",
    "Win32_UI_Input_KeyboardAndMouse",
] }
```

## 14. 缺失 / 不确定项汇总（给主智能体）

| 项 | 分类 | 出处依据 | 替代方案 |
|---|---|---|---|
| `Win32_UI_Shell_CommonControls` feature | ❌ 不存在（0.59.0 全 crate 无匹配；正确存在名 `Win32_UI_Shell_Common`，主智能体已在 Cargo.toml 修正为该名）。⚠ 但 Shell_Common 只启用 `UI\Shell`，并非 ICC 来源 | `windows-sys-0.59.0\Cargo.toml` features 段（`Win32_UI_Shell_Common = ["Win32_UI_Shell"]`）；`InitCommonControlsEx` 定义在 `windows_sys::Win32::UI::Controls`（`UI\Controls\mod.rs:232`，`dwICC: INITCOMMONCONTROLSEX_ICC`） | 保持主智能体的修正名即可（或删此无落点 feature）；ICC API 由 `Win32_UI_Controls` 提供，见 §3 |
| `TBM_GETPOS` 常量 | ❌ windows-sys 未生成（全 crate 搜索 0 匹配；相邻 TBM_GETPAGESIZE 等均有） | `UI\Controls\mod.rs` TBM_ 全表（2881-2915）；SDK `CommCtrl.h:2663` `#define TBM_GETPOS (WM_USER)` | 用 `WM_USER(=1024)` 发消息，或本地定义 `const TBM_GETPOS: u32 = 1024;` |
| `TBN_THUMBPOSITIONING` | ❌ 不存在（SDK 与 windows-sys 均无；系任务描述笔误） | SDK CommCtrl.h 无此宏（TBN_ 全是 toolbar）；trackbar 通知见 `TB_THUMBTRACK` 等 | 用 `WM_HSCROLL` + `LOWORD(wParam)==TB_THUMBTRACK(5)`，位置用 WM_USER 取 |
| `ICC_BAR` / `ICC_STANDARD` 简写名 | ❌ 不存在，须全名 `ICC_BAR_CLASSES`/`ICC_STANDARD_CLASSES` | `Controls\mod.rs:1278,1288` | 直接用全名 |
| `MSCTLS_TRACKBAR32` 常量名 | ❌ 无此常量名，值在 `TRACKBAR_CLASS` | `Controls\mod.rs:3620` | 用 `TRACKBAR_CLASS`（PCWSTR，直接可用） |
| `Win32_UI_HiDpi` feature 缺失 | ⚠️ 模块存在但未启用 | `UI\mod.rs:7-8` 门控；`HiDpi\mod.rs:12,30,42,66` | 新增 feature（§13） |
| `Win32_System_WindowsProgramming`（MulDiv）缺失 | ⚠️ 函数存在但未启用 | `WindowsProgramming\mod.rs:110`；`System\mod.rs:129-130` 门控 | 新增 feature，或公式替代 |
| `Win32_System_SystemServices`（SS_LEFT）缺失 | ⚠️ 常量存在但未启用，值为 0 | `SystemServices\mod.rs:2059,2640`；`System\mod.rs:115-116` 门控 | 新增 feature，或用字面 `0u32` |

说明：除上述外，本清单其余 API（§1-§12 共逐项列出者）均已在本地 0.59.0 源码中定位到定义行（函数签名为 `windows_targets::link!(...)` 行内形式，常量为 `pub const` 行），路径、参数类型、返回值与上表一致，无“查不到”的未核项。`WM_CLOSE`/`WM_DESTROY`、`GetWindowTextW` 长度语义、`WM_DPICHANGED` 的 lParam 矩形语义属 Win32 行为约定，源码只给签名/数值，语义按 SDK 文档口径写入文档（已在对应行注明）。
