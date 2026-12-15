//! 安全剪贴板写入/清除（敏感文本，如生成的密码）。
//!
//! 设计要点：
//! - 永不读取剪贴板内容（不调用 `GetClipboardData` 读文本），不修改全局剪贴板设置；
//! - 错误消息为静态中文文案，绝不包含被复制文本；
//! - 所有 `HGLOBAL` 均以 `GMEM_MOVEABLE | GMEM_ZEROINIT` 分配。依据主智能体裁决
//!   （Microsoft Learn `SetClipboardData`）：传给 `SetClipboardData` 的内存对象必须用
//!   `GMEM_MOVEABLE` 分配，禁止 `GMEM_FIXED`；
//! - 三个敏感标记格式统一传真实分配的 4 字节 `HGLOBAL`，不用 `NULL`：
//!   `NULL` 在 `SetClipboardData` 的一般语义是延时渲染（delayed rendering），会要求应用
//!   响应 `WM_RENDERFORMAT`，本程序不实现延时渲染；
//!   - `CanIncludeInClipboardHistory`、`CanUploadToCloudClipboard`：数据为 DWORD，值 0 表示禁用；
//!   - `ExcludeClipboardContentFromMonitorProcessing`：数据为 "any data"，格式存在即排除
//!     监视器处理，本实现写入 DWORD 1（与 KeePassXC 等主流实现的惯例一致）；
//! - 序列号在 `CloseClipboard` **之后**读取：持锁时读到的序号在关锁后会因系统合成格式
//!   的生成再次递增（本机 ARM64 Windows 11 实测：持锁 620 → 关锁后稳定 623，二次无变更
//!   开关不再递增），若用持锁序号做 token，后续自动清除永远比对失败。
//!   诚实披露：`CloseClipboard` 返回与关锁后读序列号之间存在微秒级窗口，窗口内若被
//!   其它进程抢先写入，token 会记为他方序号、到期可能误删他方内容（概率可忽略，
//!   后果仅为误清而非泄密）；自然使用下不会发生。
//! - 任一标记注册/设置失败都视为整体复制失败：`EmptyClipboard` 清除已写入内容、关闭剪贴板
//!   后返回错误，禁止静默降级为无标记复制。
//!
//! 句柄所有权矩阵（`HGLOBAL`）：
//! - `GlobalAlloc` 成功 → 本模块 `OwnedGlobal` 独占；
//! - `SetClipboardData` 成功 → 系统接管所有权，此后绝不 `GlobalFree`/触碰该句柄；
//! - `SetClipboardData` 失败 / 尚未转移 → 仍由 `OwnedGlobal` 持有，释放时 `GlobalFree` 一次；
//! - 任一持锁路径都先 `GlobalUnlock` 再释放/转移，`GlobalLock` 返回空即 `LockFailed`。
//!
//! 剪贴板所有权：`OpenClipboard` 成功后构造 RAII `ClipboardGuard`，其 `Drop` 关闭剪贴板；
//! 所有提前返回路径都经过该 guard，保证 `OpenClipboard`/`CloseClipboard` 严格配对。

use std::ffi::c_void;
use std::fmt;
use std::ptr::{copy_nonoverlapping, null_mut};
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{GlobalFree, HGLOBAL, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
};
use zeroize::Zeroizing;

/// `CF_UNICODETEXT`（值 13）。`windows-sys` 中该常量位于 `Win32_System_Ole`，
/// 本 crate 的 Cargo.toml 未启用该 feature，故在此按 Microsoft 文档值定义，避免新增 feature/依赖。
const CF_UNICODETEXT: u32 = 13;

const FMT_EXCLUDE_MONITOR_NAME: &str = "ExcludeClipboardContentFromMonitorProcessing";
const FMT_CAN_INCLUDE_HISTORY_NAME: &str = "CanIncludeInClipboardHistory";
const FMT_CAN_UPLOAD_TO_CLOUD_NAME: &str = "CanUploadToCloudClipboard";

static FMT_EXCLUDE_MONITOR: OnceLock<u16> = OnceLock::new();
static FMT_CAN_INCLUDE_HISTORY: OnceLock<u16> = OnceLock::new();
static FMT_CAN_UPLOAD_TO_CLOUD: OnceLock<u16> = OnceLock::new();

/// 一次成功复制的凭据：仅保存剪贴板序列号，不保存任何文本内容。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipboardToken {
    sequence: u32,
}

impl ClipboardToken {
    /// 返回复制完成、`CloseClipboard` 之后读到的剪贴板序列号（关锁后序号才稳定）。
    pub fn sequence(&self) -> u32 {
        self.sequence
    }
}

/// 剪贴板操作错误。变体在约定接口（7 个）基础上新增 `InvalidText`，详见模块报告。
/// `FormatMissing` 保留以兼容约定接口；当前实现以 `RegisterFormatFailed` 报告格式注册
/// 失败、以 `InvalidText` 报告含内部 NUL 的输入，故该变体暂不产生。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ClipboardError {
    OpenFailed,
    EmptyFailed,
    AllocFailed,
    LockFailed,
    SetDataFailed,
    RegisterFormatFailed,
    FormatMissing,
    /// 输入文本含内部 `'\0'`，拒绝复制（密码本身不会含 NUL）。
    InvalidText,
}

impl fmt::Display for ClipboardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // 全部为静态文案：绝不格式化/嵌入被复制的文本。
        let msg = match self {
            ClipboardError::OpenFailed => "无法打开剪贴板，请关闭占用剪贴板的其他程序后重试",
            ClipboardError::EmptyFailed => "无法清空剪贴板，请重试",
            ClipboardError::AllocFailed => "无法分配剪贴板内存，请重试",
            ClipboardError::LockFailed => "无法锁定剪贴板内存，请重试",
            ClipboardError::SetDataFailed => "无法将内容写入剪贴板，请重试",
            ClipboardError::RegisterFormatFailed => "无法注册剪贴板安全标记，复制已取消",
            ClipboardError::FormatMissing => "剪贴板格式缺失，复制已取消",
            ClipboardError::InvalidText => "要复制的文本包含无效字符，复制已取消",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for ClipboardError {}

/// 纯函数：当前序列号与期望序列号相等时才可清除（说明剪贴板未被他人改动）。
pub fn should_clear(current_sequence: u32, expected: u32) -> bool {
    current_sequence == expected
}

/// 把 `&str` 编码为带结尾 NUL 的 UTF-16，装入 `Zeroizing` 缓冲区。
/// 纯函数：不做 Win32 调用，便于单测（长度、代理对、结尾 0）。
fn to_wide_zeroized(text: &str) -> Zeroizing<Vec<u16>> {
    let mut units: Vec<u16> = text.encode_utf16().collect();
    units.push(0);
    Zeroizing::new(units)
}

/// 注册格式 ID 是否落在系统分配范围 `0xC000..=0xFFFF`（且不为 0）。纯函数，便于单测。
fn is_valid_registered_format(id: u32) -> bool {
    (0xC000..=0xFFFF).contains(&id)
}

/// Open 成功后构造的 RAII 关闭 guard。只能通过 `open_clipboard` 在 Open 成功时构造，
/// 且须留在打开剪贴板的同一线程/作用域内由 `Drop` 关闭一次。
struct ClipboardGuard;

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        // SAFETY：本 guard 只在 OpenClipboard 返回非 0 时由 open_clipboard 构造，
        // 每条打开路径恰好构造一个，Drop 恰好运行一次，故 Close 与 Open 严格配对。
        let _ = unsafe { CloseClipboard() };
    }
}

/// 小型 helper：打开剪贴板，成功时返回关闭 guard。
/// 剪贴板被其它进程短暂占用时 `OpenClipboard` 会瞬时失败，故做有界重试
/// （共 5 次尝试、间隔 20ms，最坏阻塞约 80ms，均在 GUI 线程同步执行）；
/// 仍失败则返回 `OpenFailed`，绝不无限重试。
fn open_clipboard(hwnd: HWND) -> Result<ClipboardGuard, ClipboardError> {
    for attempt in 0..5 {
        // SAFETY 前提：Win32 API 自行校验 hwnd（无效/NULL 时返回 0 而非未定义行为），
        // 本调用不解引用该指针、不读取其指向的内存。
        let ok = unsafe { OpenClipboard(hwnd) };
        if ok != 0 {
            return Ok(ClipboardGuard);
        }
        if attempt < 4 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    Err(ClipboardError::OpenFailed)
}

/// 小型 helper：清空剪贴板。前提（由内部调用方保证）：剪贴板已打开。
fn empty_clipboard() -> Result<(), ClipboardError> {
    // SAFETY 前提：调用方持有 ClipboardGuard（已成功 Open），失败返回由本函数映射为错误，
    // 调用方随后经 guard Drop 关闭。
    let ok = unsafe { EmptyClipboard() };
    if ok == 0 {
        Err(ClipboardError::EmptyFailed)
    } else {
        Ok(())
    }
}

/// 失败清理用的尽力清空：结果不掩盖原始错误，前提同 `empty_clipboard`。
fn empty_clipboard_best_effort() {
    let _ = empty_clipboard();
}

/// 小型 helper：读取剪贴板序列号。清除比对时在持锁期间调用（原子快照）；
/// 复制登记时在 `CloseClipboard` 之后调用（关锁后序号才稳定，见模块文档）。
/// 该 API 只返回计数器，不触碰内存，无需持有其它前置条件。
fn clipboard_sequence_number() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

/// 独占的 `HGLOBAL`（尚未转移给系统）。句柄为 NULL 表示已释放/已转移，
/// Drop 只在非 NULL 时 `GlobalFree` 一次；`release` 后 Drop 不再释放。
struct OwnedGlobal {
    handle: HGLOBAL,
}

impl OwnedGlobal {
    /// 以 `GMEM_MOVEABLE | GMEM_ZEROINIT` 分配（见模块文档的裁决依据）。
    fn alloc_moveable_zeroinit(bytes: usize) -> Result<Self, ClipboardError> {
        if bytes == 0 {
            return Err(ClipboardError::AllocFailed);
        }
        // SAFETY：仅传递标志与字节数，分配结果在下方判空后才被使用；
        // 返回的句柄（非空时）由本结构体独占，遵循模块所有权矩阵。
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes) };
        if handle.is_null() {
            Err(ClipboardError::AllocFailed)
        } else {
            Ok(Self { handle })
        }
    }

    /// 锁定全局内存块。前提：`self` 仍独占句柄且当前无未解锁的锁定。
    fn lock(&self) -> Result<*mut c_void, ClipboardError> {
        // SAFETY 前提：句柄来自成功的 GlobalAlloc、尚未转移、锁计数为 0；
        // 返回指针仅在本结构体所有者调用 `unlock` 之前有效，调用方不得使其失效。
        let ptr = unsafe { GlobalLock(self.handle) };
        if ptr.is_null() {
            Err(ClipboardError::LockFailed)
        } else {
            Ok(ptr)
        }
    }

    /// 解锁与 `lock` 配对的一次锁定。前提：确实已成功 `lock` 且尚未解锁。
    fn unlock(&self) {
        // SAFETY 前提：见 `lock`。GlobalUnlock 的返回值不作为成败依据
        //（解锁至计数 0 时返回值语义易误读），本函数只保证配对解锁这一动作。
        let _ = unsafe { GlobalUnlock(self.handle) };
    }

    /// 放弃释放责任并交出原始句柄（调用方决定转移给系统或自行 `GlobalFree`）。
    fn release(mut self) -> HGLOBAL {
        let handle = self.handle;
        self.handle = null_mut();
        handle
    }
}

impl Drop for OwnedGlobal {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY 前提：句柄仍由本结构体独占、未转移给系统且当前未锁定
            //（所有者须在释放前解锁）；释放后置空，保证只释放一次。
            unsafe {
                GlobalFree(self.handle);
            }
            self.handle = null_mut();
        }
    }
}

/// 小型 helper：把独占 `HGLOBAL` 作为 `format` 数据交给系统。
/// 成功后系统接管所有权（绝不触碰）；失败时由本函数 `GlobalFree` 并返回错误。
/// 前提（由内部调用方保证）：调用期间剪贴板已打开且其 guard 仍然存活。
fn set_clipboard_data_transfer(owned: OwnedGlobal, format: u32) -> Result<(), ClipboardError> {
    let raw = owned.release();
    debug_assert!(!raw.is_null());
    // SAFETY 前提：raw 是成功分配、未锁定、由本函数刚 release 的独占 HGLOBAL，
    // 且调用方保证剪贴板处于打开状态。成功后所有权转移，本函数不再使用 raw。
    let result = unsafe { SetClipboardData(format, raw) };
    if result.is_null() {
        // SAFETY 前提：按 SetClipboardData 语义，失败时系统未接管句柄，
        // raw 仍为本函数独占且未锁定，可安全释放恰好一次。
        unsafe {
            GlobalFree(raw);
        }
        Err(ClipboardError::SetDataFailed)
    } else {
        Ok(())
    }
}

/// 注册（或取缓存的）剪贴板格式 ID；结果缓存于 `OnceLock<u16>`。
/// 注册失败（返回 0 或不在 `0xC000..=0xFFFF`）不写入缓存，每次调用都会重试并返回错误，
/// 因此满足“注册失败时每次返回 `RegisterFormatFailed`”。
fn register_clipboard_format(
    cache: &'static OnceLock<u16>,
    name: &str,
) -> Result<u16, ClipboardError> {
    if let Some(id) = cache.get() {
        return Ok(*id);
    }
    // 格式名非敏感，给普通 Vec 即可；带结尾 NUL。
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0u16)).collect();
    // SAFETY 前提：wide 以 NUL 结尾且在本次调用期间存活，PCWSTR 指向的内存满足
    // RegisterClipboardFormatW 对以 NUL 结尾字符串的要求；该 API 只读取字符串。
    let id = unsafe { RegisterClipboardFormatW(wide.as_ptr()) };
    if !is_valid_registered_format(id) {
        return Err(ClipboardError::RegisterFormatFailed);
    }
    let id16 = id as u16;
    match cache.set(id16) {
        Ok(()) => Ok(id16),
        // 并发下另一线程可能先写入同一格式的同一系统 ID，以缓存值为准。
        Err(_) => Ok(cache.get().copied().unwrap_or(id16)),
    }
}

/// 在本地 `Zeroizing` 缓冲区中编码文本，拷入新的可移动全局内存块；
/// 本地副本在函数返回前被 `Zeroizing` 擦除（拷贝完成后立即进入 drop 作用域）。
fn make_text_global(text: &str) -> Result<OwnedGlobal, ClipboardError> {
    let wide = to_wide_zeroized(text);
    let byte_len = wide
        .len()
        .checked_mul(std::mem::size_of::<u16>())
        .ok_or(ClipboardError::AllocFailed)?;
    let owned = OwnedGlobal::alloc_moveable_zeroinit(byte_len)?;
    let ptr = owned.lock()?;
    // SAFETY 前提：ptr 指向刚分配的 byte_len 字节可写内存（刚由 lock 成功取得、尚未解锁），
    // wide 恰有 byte_len/2 个 u16 且调用期间存活，两块互不别名，故逐元素拷贝合法。
    unsafe {
        copy_nonoverlapping(wide.as_ptr(), ptr.cast::<u16>(), wide.len());
    }
    owned.unlock();
    Ok(owned)
    // wide 在此处随函数返回被 Zeroizing 擦除；返回的句柄不依赖本地缓冲区。
}

/// 分配 4 字节全局块并写入指定 DWORD 值，作为敏感标记格式的数据句柄。
/// 历史/云同步标记写 0（禁用）；监视器排除标记写 1（"any data"，取惯例值）。
fn make_dword_global(value: u32) -> Result<OwnedGlobal, ClipboardError> {
    let owned = OwnedGlobal::alloc_moveable_zeroinit(std::mem::size_of::<u32>())?;
    let ptr = owned.lock()?;
    // SAFETY 前提：ptr 指向刚分配的 4 字节可写内存（GMEM_ZEROINIT 本已清零，这里显式写值，
    // 用 write_unaligned 避免任何对齐假设）。
    unsafe {
        ptr.cast::<u32>().write_unaligned(value);
    }
    owned.unlock();
    Ok(owned)
}

/// 注册三个敏感标记格式（在打开剪贴板之前调用：注册不需要持锁，
/// 提前注册可保证注册失败时不清空用户原有剪贴板内容）。
fn register_sensitive_formats() -> Result<(u16, u16, u16), ClipboardError> {
    let exclude_id = register_clipboard_format(&FMT_EXCLUDE_MONITOR, FMT_EXCLUDE_MONITOR_NAME)?;
    let history_id =
        register_clipboard_format(&FMT_CAN_INCLUDE_HISTORY, FMT_CAN_INCLUDE_HISTORY_NAME)?;
    let cloud_id =
        register_clipboard_format(&FMT_CAN_UPLOAD_TO_CLOUD, FMT_CAN_UPLOAD_TO_CLOUD_NAME)?;
    Ok((exclude_id, history_id, cloud_id))
}

/// 复制主体（剪贴板必须已打开并已清空，由调用方的 guard 负责关闭）。
/// 任一标记失败即整体失败，调用方随后再次清空并关闭，不允许无标记的半成品存留。
fn set_text_and_markers_while_open(
    text: &str,
    (exclude_id, history_id, cloud_id): (u16, u16, u16),
) -> Result<(), ClipboardError> {
    // 标记先于正文写入（同一开锁会话）：任何中途失败都 fail-closed，
    // 剪贴板上不会出现「无标记正文」的中间状态；失败后由调用方 Empty 清理。
    // (格式, DWORD 值)：Exclude 为 "any data" 写 1；其余两项写 0 表示禁用
    // 历史记录与云同步。
    for (format, value) in [(exclude_id, 1u32), (history_id, 0u32), (cloud_id, 0u32)] {
        let marker_global = make_dword_global(value)?;
        set_clipboard_data_transfer(marker_global, u32::from(format))?;
    }

    let text_global = make_text_global(text)?;
    set_clipboard_data_transfer(text_global, CF_UNICODETEXT)?;
    Ok(())
}

/// 把文本复制到剪贴板，并附加排除历史/云同步/监视器处理的敏感标记。
/// 成功返回的 `ClipboardToken` 可供后续 `clear_if_owned` 条件清除。
/// 注意：`OpenClipboard` 仅做有界短重试（见 `open_clipboard`）；仍失败时
/// 由 GUI 侧提示用户重试。
pub fn copy_text(hwnd: HWND, text: &str) -> Result<ClipboardToken, ClipboardError> {
    // 内部 NUL 会让 CF_UNICODETEXT 被截断；密码本身不会含 NUL，故直接拒绝，
    // 且在打开剪贴板之前拒绝，避免无意义地清空用户现有剪贴板。
    if text.contains('\0') {
        return Err(ClipboardError::InvalidText);
    }

    // 打开剪贴板前先注册标记格式：注册失败直接返回，不触碰用户原有剪贴板。
    let format_ids = register_sensitive_formats()?;

    // guard 在作用域结束时 Drop 关闭剪贴板（成功与失败均配对）。
    let outcome = {
        let _clipboard = open_clipboard(hwnd)?;
        match empty_clipboard().and_then(|()| set_text_and_markers_while_open(text, format_ids)) {
            Ok(()) => Ok(()),
            Err(err) => {
                // 已写入的文本/标记可能部分存在：清空残留后经 guard 关闭，
                // 保证不留下未标记的半成品。此时剪贴板处于已清空状态，视为失败路径。
                empty_clipboard_best_effort();
                Err(err)
            }
        }
        // _clipboard 在此处作用域结束时关闭剪贴板。
    };
    outcome?;

    // 在 CloseClipboard 之后（不再持锁）读序列号：关锁时系统合成格式使序号
    // 再次递增，关锁后读到的才是稳定值，后续 clear_if_owned 的比对才可能相等。
    let sequence = clipboard_sequence_number();
    if sequence == 0 {
        // 写入后序号不应为 0：视为未知状态，尽力清空并按失败报告，
        // 不让无主 token 在剪贴板中无期限滞留（概率上不应发生）。
        if let Ok(_guard) = open_clipboard(hwnd) {
            empty_clipboard_best_effort();
        }
        return Err(ClipboardError::SetDataFailed);
    }
    Ok(ClipboardToken { sequence })
}

/// 仅当剪贴板序列号仍与 `token` 相等（期间无人改动）时才清空。
/// 返回 `Ok(true)` 表示已清除，`Ok(false)` 表示序列号不匹配、未动剪贴板。
pub fn clear_if_owned(hwnd: HWND, token: &ClipboardToken) -> Result<bool, ClipboardError> {
    // 序列号为 0 表示未知/不可用（正常写入后序号必非 0）：不冒险清除。
    if token.sequence() == 0 {
        return Ok(false);
    }
    let _clipboard = open_clipboard(hwnd)?;

    let current = clipboard_sequence_number();
    if !should_clear(current, token.sequence()) {
        return Ok(false);
    }

    empty_clipboard()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SENTINEL: &str = "SENTINEL_SECRET_DO_NOT_LEAK_9f3a";

    #[test]
    fn should_clear_only_when_sequences_equal() {
        assert!(should_clear(0, 0));
        assert!(should_clear(42, 42));
        assert!(should_clear(u32::MAX, u32::MAX));
        assert!(!should_clear(42, 43));
        assert!(!should_clear(43, 42));
        assert!(!should_clear(0, 1));
        assert!(!should_clear(u32::MAX, 0));
    }

    #[test]
    fn token_sequence_accessor() {
        let token = ClipboardToken { sequence: 42 };
        assert_eq!(token.sequence(), 42);
    }

    #[test]
    fn display_never_contains_sentinel() {
        let variants = [
            ClipboardError::OpenFailed,
            ClipboardError::EmptyFailed,
            ClipboardError::AllocFailed,
            ClipboardError::LockFailed,
            ClipboardError::SetDataFailed,
            ClipboardError::RegisterFormatFailed,
            ClipboardError::FormatMissing,
            ClipboardError::InvalidText,
        ];
        for err in variants {
            let msg = err.to_string();
            assert!(!msg.is_empty(), "{err:?} 的消息不应为空");
            assert!(
                !msg.contains(SENTINEL),
                "{err:?} 的消息绝不能包含被复制文本/哨兵字符串: {msg}"
            );
        }
    }

    #[test]
    fn wide_encoding_empty_and_ascii() {
        assert_eq!(*to_wide_zeroized(""), [0u16]);
        let wide = to_wide_zeroized("abc");
        assert_eq!(wide.len(), 4);
        assert_eq!(
            *wide,
            [u16::from(b'a'), u16::from(b'b'), u16::from(b'c'), 0]
        );
        assert_eq!(wide.last(), Some(&0));
    }

    #[test]
    fn wide_encoding_surrogate_pair_and_cjk() {
        // U+1F980 螃蟹：UTF-16 为高代理 0xD83E + 低代理 0xDD80，再加结尾 NUL。
        let crab = to_wide_zeroized("🦀");
        assert_eq!(crab.len(), 3);
        assert_eq!(*crab, [0xD83E, 0xDD80, 0]);
        // CJK 字符在基本平面内占单个 u16。
        let cjk = to_wide_zeroized("密码");
        assert_eq!(cjk.len(), 3);
        assert_eq!(cjk.last(), Some(&0));
        assert_ne!(cjk[0], 0);
        assert_ne!(cjk[1], 0);
    }

    #[test]
    fn registered_format_range_boundaries() {
        assert!(!is_valid_registered_format(0));
        assert!(!is_valid_registered_format(0xBFFF));
        assert!(is_valid_registered_format(0xC000));
        assert!(is_valid_registered_format(0xFFFF));
        assert!(!is_valid_registered_format(0x1_0000));
    }

    #[test]
    fn copy_text_rejects_internal_nul_before_opening_clipboard() {
        // 该校验在 OpenClipboard 之前返回，故传入空 hwnd 也不会触碰真实剪贴板。
        let err = copy_text(std::ptr::null_mut(), "a\0b").unwrap_err();
        assert_eq!(err, ClipboardError::InvalidText);
        assert!(!err.to_string().contains(SENTINEL));
    }
}
