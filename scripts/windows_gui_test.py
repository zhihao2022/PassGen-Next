#!/usr/bin/env python3
"""Dynamic GUI smoke test for PassGen-Next (pure stdlib, ctypes Win32).

Drives the real Win32 GUI end to end and asserts, step by step:

  launch -> window appears (class PassGenNextMainWindow)
  initial state (slider 32, default checkboxes, Copy disabled,
                 length edit "32", entropy label contains "bit")
  Generate -> password shown only as fixed dots, Copy enabled
  parameter change -> password invalidated (display cleared, Copy off)
  Generate again -> select the 15 s clipboard-clear档 via
                    CB_SETCURSEL + CBN_SELCHANGE, then Copy
  clipboard: sequence number changed (read AFTER CloseClipboard,
             matching the app's own token semantics -- see
             clipboard.rs) and CF_UNICODETEXT is available
  timed clear: CF_UNICODETEXT disappears within the poll deadline
               (app timer is 15 s; deadline is 15 + 17*scale seconds)
  replacement: a second copy is externally overwritten with a test
               sentinel; when the app timer later expires it must
               NOT clear the sentinel (sequence-number ownership).
               --skip-replacement-wait only asserts the immediate
               state and skips waiting for the expiry.
  close window -> process exits with code 0

Safety rules (mirroring the app's own discipline):
  * The generated password is NEVER printed. The password display
    control is only ever reported as (length, all-bullets bool).
  * Clipboard *content* written by the app is NEVER read back.
    Only IsClipboardFormatAvailable(CF_UNICODETEXT) and the
    clipboard sequence number are inspected. The only text this
    script ever writes is its own sentinel (and it does not even
    read that back -- format + sequence number only).
  * This test overwrites the clipboard. On exit (pass or fail) it
    attempts a best-effort EmptyClipboard only if the clipboard may
    hold test data (app copy or sentinel); a failure before the
    first copy leaves the clipboard untouched.

Usage:
    python scripts/windows_gui_test.py --exe target/<triple>/release/PassGen-Next.exe
    python scripts/windows_gui_test.py --exe <path> [--timeout-scale N]
                                       [--skip-replacement-wait]

Exit codes: 0 = all steps passed, 1 = a step failed ("FAIL <step>: ..."),
2 = precondition/usage error (also printed as FAIL).

CI note: GitHub-hosted Windows runners may run steps in a
non-interactive session where a GUI window cannot be found even
though the process is alive. The find_window step distinguishes
exactly that case ("process still running but no window") from an
application crash ("process exited early").
"""

import argparse
import ctypes
import ctypes.wintypes as wt
import subprocess
import sys
import time
from pathlib import Path

# --------------------------------------------------------------------------
# Constants (mirror crates/passgen-windows/src/app.rs)
# --------------------------------------------------------------------------
CLASS_NAME = "PassGenNextMainWindow"
HIDDEN_DOTS_LEN = 12  # len("••••••••••••") in app.rs

ID_LENGTH_EDIT = 1001
ID_CHK_UPPER = 1002
ID_CHK_LOWER = 1003
ID_CHK_DIGITS = 1004
ID_CHK_SYMBOLS = 1005
ID_CHK_EXCLUDE = 1006
ID_CHK_REQUIRE = 1007
ID_CHK_SHOW = 1008
ID_BTN_GENERATE = 1009
ID_BTN_COPY = 1010
ID_TIMEOUT_COMBO = 1011
ID_TRACKBAR = 1012
ID_PASSWORD_DISPLAY = 1013

WM_GETTEXT = 0x000D
WM_GETTEXTLENGTH = 0x000E
WM_CLOSE = 0x0010
WM_COMMAND = 0x0111
WM_USER = 0x0400

BM_GETCHECK = 0x00F0
BM_CLICK = 0x00F5
BST_CHECKED = 1

CB_GETCURSEL = 0x0147
CB_SETCURSEL = 0x014E
CBN_SELCHANGE = 1
BN_CLICKED = 0

TBM_GETPOS = WM_USER  # (WM_USER); windows-sys 0.59 does not export it

CF_UNICODETEXT = 13
GMEM_MOVEABLE = 0x0002
GMEM_ZEROINIT = 0x0040

SENTINEL = "PASSGEN_GUI_TEST_SENTINEL_NOT_A_SECRET_7c3e1a"

# --------------------------------------------------------------------------
# Win32 bindings (64-bit aware: LRESULT/WPARAM are pointer-sized)
# --------------------------------------------------------------------------
user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)

HWND_t = ctypes.c_void_p
LRESULT_t = ctypes.c_ssize_t

user32.FindWindowW.restype = HWND_t
user32.FindWindowW.argtypes = [ctypes.c_wchar_p, ctypes.c_wchar_p]
user32.EnumWindows.restype = wt.BOOL
user32.EnumWindows.argtypes = [ctypes.c_void_p, ctypes.c_ssize_t]
user32.EnumChildWindows.restype = wt.BOOL
user32.EnumChildWindows.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_ssize_t]
user32.GetClassNameW.restype = ctypes.c_int
user32.GetClassNameW.argtypes = [HWND_t, ctypes.c_wchar_p, ctypes.c_int]
user32.GetWindowThreadProcessId.argtypes = [HWND_t, ctypes.POINTER(ctypes.c_ulong)]
user32.GetDlgItem.restype = HWND_t
user32.GetDlgItem.argtypes = [HWND_t, ctypes.c_int]
user32.SendMessageW.restype = LRESULT_t
user32.SendMessageW.argtypes = [HWND_t, ctypes.c_uint, ctypes.c_size_t, LRESULT_t]
user32.PostMessageW.restype = wt.BOOL
user32.PostMessageW.argtypes = [HWND_t, ctypes.c_uint, ctypes.c_size_t, LRESULT_t]
user32.IsWindowEnabled.restype = wt.BOOL
user32.IsWindowEnabled.argtypes = [HWND_t]
user32.OpenClipboard.restype = wt.BOOL
user32.OpenClipboard.argtypes = [HWND_t]
user32.CloseClipboard.restype = wt.BOOL
user32.CloseClipboard.argtypes = []
user32.EmptyClipboard.restype = wt.BOOL
user32.EmptyClipboard.argtypes = []
user32.IsClipboardFormatAvailable.restype = wt.BOOL
user32.IsClipboardFormatAvailable.argtypes = [ctypes.c_uint]
user32.GetClipboardSequenceNumber.restype = ctypes.c_uint32
user32.GetClipboardSequenceNumber.argtypes = []
user32.SetClipboardData.restype = HWND_t
user32.SetClipboardData.argtypes = [ctypes.c_uint, HWND_t]

kernel32.GlobalAlloc.restype = HWND_t
kernel32.GlobalAlloc.argtypes = [ctypes.c_uint, ctypes.c_size_t]
kernel32.GlobalLock.restype = HWND_t
kernel32.GlobalLock.argtypes = [HWND_t]
kernel32.GlobalUnlock.restype = wt.BOOL
kernel32.GlobalUnlock.argtypes = [HWND_t]
kernel32.GlobalFree.restype = HWND_t
kernel32.GlobalFree.argtypes = [HWND_t]

WNDENUMPROC = ctypes.WINFUNCTYPE(ctypes.c_bool, HWND_t, ctypes.c_ssize_t)


class Fail(Exception):
    def __init__(self, step, message):
        super().__init__(f"{step}: {message}")
        self.step = step
        self.message = message


def check(condition, step, message):
    if not condition:
        raise Fail(step, message)


def ok(step, detail=""):
    suffix = f" {detail}" if detail else ""
    print(f"ok {step}:{suffix}", flush=True)


# --------------------------------------------------------------------------
# Generic Win32 helpers
# --------------------------------------------------------------------------
def send_message(hwnd, msg, wparam=0, lparam=0):
    return user32.SendMessageW(hwnd, msg, ctypes.c_size_t(wparam), LRESULT_t(lparam))


def get_text(hwnd):
    """WM_GETTEXT-based read (GetWindowTextLengthW returns 0 for EDITs)."""
    if not hwnd:
        return ""
    length = int(send_message(hwnd, WM_GETTEXTLENGTH, 0, 0))
    if length < 0:
        length = 0
    buf = ctypes.create_unicode_buffer(length + 1)
    copied = int(send_message(hwnd, WM_GETTEXT, length + 1,
                                ctypes.cast(buf, ctypes.c_void_p).value or 0))
    if copied < 0:
        copied = 0
    if copied > length:
        copied = length
    return buf.value[:copied]


def window_class(hwnd):
    buf = ctypes.create_unicode_buffer(256)
    n = user32.GetClassNameW(hwnd, buf, 256)
    return buf.value[:n] if n > 0 else ""


def window_pid(hwnd):
    pid = ctypes.c_ulong(0)
    user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    return int(pid.value)


def enum_windows(hwnds):
    def callback(hwnd, _lparam):
        hwnds.append(hwnd)
        return True

    user32.EnumWindows(WNDENUMPROC(callback), 0)
    return hwnds


def find_main_window(pid):
    """Top-level window with our class belonging to our process."""
    for hwnd in enum_windows([]):
        if window_class(hwnd) == CLASS_NAME and window_pid(hwnd) == pid:
            return hwnd
    return None


def child_hwnds(parent):
    hwnds = []

    def callback(hwnd, _lparam):
        hwnds.append(hwnd)
        return True

    user32.EnumChildWindows(parent, WNDENUMPROC(callback), 0)
    return hwnds


def find_child_text(main_hwnd, needle, exclude=()):
    """First child (excluding `exclude`) whose text contains `needle`."""
    for hwnd in child_hwnds(main_hwnd):
        if hwnd in exclude:
            continue
        try:
            text = get_text(hwnd)
        except Exception:
            continue
        if needle in text:
            return text
    return None


def is_enabled(hwnd):
    return bool(user32.IsWindowEnabled(hwnd))


def is_checked(hwnd):
    return int(send_message(hwnd, BM_GETCHECK, 0, 0)) == BST_CHECKED


def click(hwnd):
    send_message(hwnd, BM_CLICK, 0, 0)  # toggles auto-checkbox / presses button + BN_CLICKED


def password_display_state(hwnd):
    """(length, all-bullets) only -- the text itself is never exposed."""
    text = get_text(hwnd)
    return len(text), bool(text) and all(ch == "•" for ch in text)


# --------------------------------------------------------------------------
# Clipboard helpers (format + sequence number only; content never read)
# --------------------------------------------------------------------------
def open_clipboard_retry(owner, timeout_s):
    deadline = time.monotonic() + timeout_s
    while True:
        if user32.OpenClipboard(owner):
            return True
        if time.monotonic() >= deadline:
            return False
        time.sleep(0.05)


def clipboard_state(owner, open_timeout_s):
    """Return (has_cf_unicode, sequence_after_close) or (None, None)."""
    if not open_clipboard_retry(owner, open_timeout_s):
        return None, None
    try:
        has = bool(user32.IsClipboardFormatAvailable(CF_UNICODETEXT))
    finally:
        user32.CloseClipboard()
    # Sequence is only stable once the clipboard is closed again
    # (system-synthesised formats can bump it at close time) -- this
    # mirrors the app's own token semantics in clipboard.rs.
    seq = int(user32.GetClipboardSequenceNumber())
    return has, seq


def stable_clipboard_sequence(owner, open_timeout_s):
    """Sequence read after close, confirmed stable across a short settle."""
    _has, seq = clipboard_state(owner, open_timeout_s)
    if seq is None:
        return None
    time.sleep(0.15)
    return int(user32.GetClipboardSequenceNumber())


def write_sentinel(owner, open_timeout_s):
    """Overwrite the clipboard with our own sentinel text (never read back)."""
    if not open_clipboard_retry(owner, open_timeout_s):
        return False
    handle = None
    locked = False
    try:
        if not user32.EmptyClipboard():
            return False
        buf = ctypes.create_unicode_buffer(SENTINEL)
        nbytes = ctypes.sizeof(buf)
        handle = kernel32.GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, nbytes)
        if not handle:
            return False
        ptr = kernel32.GlobalLock(handle)
        if not ptr:
            return False
        locked = True
        ctypes.memmove(ptr, buf, nbytes)
        kernel32.GlobalUnlock(handle)
        locked = False
        result = user32.SetClipboardData(CF_UNICODETEXT, handle)
        if not result:
            return False
        handle = None  # ownership transferred to the system
        return True
    finally:
        if locked and handle:
            kernel32.GlobalUnlock(handle)
        if handle:
            kernel32.GlobalFree(handle)
        user32.CloseClipboard()


def empty_clipboard_best_effort(owner):
    try:
        if open_clipboard_retry(owner, 1.0):
            user32.EmptyClipboard()
            user32.CloseClipboard()
    except Exception:
        pass


# --------------------------------------------------------------------------
# Test driver
# --------------------------------------------------------------------------
class GuiTest:
    def __init__(self, exe, timeout_scale, skip_replacement_wait):
        self.exe = exe
        self.scale = timeout_scale
        self.skip_replacement_wait = skip_replacement_wait
        self.proc = None
        self.main = None
        self.clipboard_may_hold_test_secret = False
        self.controls = {}

    # -- timeout helpers ---------------------------------------------------
    def scaled(self, seconds):
        return seconds * self.scale

    def wait_until(self, step, seconds, predicate, what):
        deadline = time.monotonic() + self.scaled(seconds)
        while True:
            value = predicate()
            if value:
                return value
            if self.proc.poll() is not None:
                raise Fail(step, f"process exited (code {self.proc.returncode}) while waiting for {what}")
            if time.monotonic() >= deadline:
                raise Fail(step, f"timed out after {self.scaled(seconds):.1f}s waiting for {what}")
            time.sleep(0.1)

    # -- control access ----------------------------------------------------
    def ctrl(self, cid):
        hwnd = self.controls.get(cid)
        if not hwnd:
            raise Fail("controls", f"control id {cid} not found")
        return hwnd

    # -- steps ---------------------------------------------------------------
    def step_launch(self):
        step = "launch"
        if not self.exe.is_file():
            raise Fail(step, f"exe not found: {self.exe}")
        try:
            self.proc = subprocess.Popen([str(self.exe)], cwd=str(self.exe.parent))
        except OSError as exc:
            raise Fail(step, f"failed to start exe ({type(exc).__name__})")
        ok(step, f"pid={self.proc.pid}")

    def step_find_window(self):
        step = "find_window"
        timeout = self.scaled(15)
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            rc = self.proc.poll()
            if rc is not None:
                raise Fail(step, f"process exited with code {rc} before window '{CLASS_NAME}' appeared (application crash/startup failure)")
            hwnd = find_main_window(self.proc.pid)
            if hwnd:
                self.main = hwnd
                ok(step, f"hwnd=0x{hwnd:X} pid={self.proc.pid}")
                return
            time.sleep(0.1)
        raise Fail(step, f"process (pid={self.proc.pid}) is still running but no '{CLASS_NAME}' window appeared within {timeout:.1f}s -- likely a non-interactive/isolated runner session (no usable window station), not necessarily an application crash")

    def resolve_controls(self):
        step = "controls"
        for cid in (ID_LENGTH_EDIT, ID_CHK_UPPER, ID_CHK_LOWER, ID_CHK_DIGITS,
                    ID_CHK_SYMBOLS, ID_CHK_EXCLUDE, ID_CHK_REQUIRE, ID_CHK_SHOW,
                    ID_BTN_GENERATE, ID_BTN_COPY, ID_TIMEOUT_COMBO,
                    ID_TRACKBAR, ID_PASSWORD_DISPLAY):
            hwnd = user32.GetDlgItem(self.main, cid)
            check(bool(hwnd), step, f"GetDlgItem({cid}) returned null")
            self.controls[cid] = hwnd
        ok(step, "18 controls resolved via GetDlgItem")

    def step_initial_state(self):
        step = "initial_state"
        slider = int(send_message(self.ctrl(ID_TRACKBAR), TBM_GETPOS, 0, 0))
        check(slider == 32, step, f"slider position={slider}, expected 32")
        expected = {
            ID_CHK_UPPER: True,
            ID_CHK_LOWER: True,
            ID_CHK_DIGITS: True,
            ID_CHK_SYMBOLS: True,
            ID_CHK_EXCLUDE: False,
            ID_CHK_REQUIRE: True,
            ID_CHK_SHOW: False,
        }
        for cid, want in expected.items():
            got = is_checked(self.ctrl(cid))
            check(got == want, step, f"checkbox id={cid} checked={got}, expected {want}")
        check(not is_enabled(self.ctrl(ID_BTN_COPY)), step, "copy button should start disabled")
        length_text = get_text(self.ctrl(ID_LENGTH_EDIT))
        check(length_text == "32", step, f"length edit len={len(length_text)} value_ok={length_text == '32'}")
        cur = int(send_message(self.ctrl(ID_TIMEOUT_COMBO), CB_GETCURSEL, 0, 0))
        check(cur == 1, step, f"timeout combo cursel={cur}, expected 1 (30s default)")
        dlen, _dots = password_display_state(self.ctrl(ID_PASSWORD_DISPLAY))
        check(dlen == 0, step, f"password display should start empty, len={dlen}")
        entropy = find_child_text(self.main, "bit",
                                  exclude={self.ctrl(ID_PASSWORD_DISPLAY)})
        check(entropy is not None, step, "entropy label containing 'bit' not found")
        ok(step, f"slider=32 checkboxes=default copy_enabled=False entropy_has_bit=True entropy_text={entropy!r}")

    def expect_generated(self, step):
        def ready():
            dlen, dots = password_display_state(self.ctrl(ID_PASSWORD_DISPLAY))
            return dlen == HIDDEN_DOTS_LEN and dots and is_enabled(self.ctrl(ID_BTN_COPY))

        self.wait_until(step, 5, ready, "hidden-dot password display + enabled copy button")
        dlen, dots = password_display_state(self.ctrl(ID_PASSWORD_DISPLAY))
        ok(step, f"display_len={dlen} all_dots={dots} copy_enabled=True show_checked={is_checked(self.ctrl(ID_CHK_SHOW))}")

    def step_generate(self):
        step = "generate"
        click(self.ctrl(ID_BTN_GENERATE))
        self.expect_generated(step)

    def step_param_invalidate(self):
        step = "param_invalidate"
        was_checked = is_checked(self.ctrl(ID_CHK_EXCLUDE))
        click(self.ctrl(ID_CHK_EXCLUDE))  # BM_CLICK -> BN_CLICKED -> invalidate

        def invalidated():
            dlen, _dots = password_display_state(self.ctrl(ID_PASSWORD_DISPLAY))
            return dlen == 0 and not is_enabled(self.ctrl(ID_BTN_COPY))

        self.wait_until(step, 5, invalidated, "password display cleared + copy disabled after parameter change")
        now_checked = is_checked(self.ctrl(ID_CHK_EXCLUDE))
        ok(step, f"exclude_toggled={was_checked != now_checked} display_len=0 copy_enabled=False")

    def step_select_15s(self):
        step = "select_15s"
        combo = self.ctrl(ID_TIMEOUT_COMBO)
        send_message(combo, CB_SETCURSEL, 0, 0)  # index 0 = 15 seconds
        # CB_SETCURSEL alone sends no notification; deliver CBN_SELCHANGE
        # exactly as a user selection would, so the app adopts 15 s.
        wparam = (CBN_SELCHANGE << 16) | ID_TIMEOUT_COMBO
        send_message(self.main, WM_COMMAND, wparam, combo)
        time.sleep(self.scaled(0.2))
        cur = int(send_message(combo, CB_GETCURSEL, 0, 0))
        check(cur == 0, step, f"combo cursel={cur}, expected 0 (15s)")
        ok(step, "cursel=0")

    def copy_and_verify(self, step):
        """Click Copy; return (copy_time_monotonic, seq_after_close)."""
        owner = self.main
        _has, seq_before = clipboard_state(owner, self.scaled(2))
        check(seq_before is not None, step, "could not open clipboard to record sequence before copy")
        click(self.ctrl(ID_BTN_COPY))
        copied_at = time.monotonic()

        def copied():
            has, seq = clipboard_state(owner, self.scaled(1))
            return seq is not None and has and seq != seq_before

        self.wait_until(step, 8, copied, "clipboard sequence change + CF_UNICODETEXT after copy")
        has, seq_after = clipboard_state(owner, self.scaled(2))
        # Settle, then re-read after lock release (app token semantics).
        time.sleep(self.scaled(0.25))
        seq_after = stable_clipboard_sequence(owner, self.scaled(2))
        check(has and seq_after is not None and seq_after != seq_before,
              step, "CF_UNICODETEXT missing or sequence unchanged after copy")
        self.clipboard_may_hold_test_secret = True
        delta = (seq_after - seq_before) & 0xFFFFFFFF
        ok(step, f"seq_before={seq_before} seq_after_close={seq_after} delta={delta} cf_unicode=True")
        return copied_at, seq_after

    def step_copy_first(self):
        step = "copy"
        copied_at, _seq = self.copy_and_verify(step)
        status = find_child_text(self.main, "15秒",
                                 exclude={self.ctrl(ID_PASSWORD_DISPLAY)})
        # Status text is non-secret; assert it reflects the 15 s档.
        status_ok = bool(status) and "15秒" in status
        check(status_ok, step, "status does not report the 15s clear time after copy")
        ok(step, "status_reports_15s=True")
        return copied_at

    def step_timed_clear(self, copied_at):
        step = "timed_clear"
        # App timer is 15 s from the copy; poll up to 15 + 17*scale.
        deadline = copied_at + 15 + self.scaled(17)
        start = time.monotonic()
        while time.monotonic() < deadline:
            if self.proc.poll() is not None:
                raise Fail(step, f"process exited (code {self.proc.returncode}) while waiting for timed clipboard clear")
            has, _seq = clipboard_state(self.main, self.scaled(1))
            if has is False:
                ok(step, f"cf_unicode_absent_after_s={time.monotonic() - start:.1f}")
                return
            time.sleep(0.25)
        raise Fail(step, f"CF_UNICODETEXT still present {15 + self.scaled(17):.1f}s after copy; timed clear did not happen")

    def step_replacement_not_cleared(self):
        step = "replacement_not_cleared"
        # Second generation + copy gives the app a fresh pending token.
        click(self.ctrl(ID_BTN_GENERATE))
        self.expect_generated("regenerate_for_replacement")
        copied_at, _seq_app = self.copy_and_verify("copy_for_replacement")
        self.clipboard_may_hold_test_secret = True

        # External writer overwrites the clipboard with our sentinel.
        check(write_sentinel(self.main, self.scaled(3)), step, "failed to write sentinel to clipboard")
        seq_sentinel = stable_clipboard_sequence(self.main, self.scaled(2))
        check(seq_sentinel is not None, step, "could not read clipboard sequence after sentinel write")
        has, seq_now = clipboard_state(self.main, self.scaled(2))
        check(has and seq_now == seq_sentinel, step, "sentinel not in place immediately after write")

        if self.skip_replacement_wait:
            ok(step, f"skip_replacement_wait=True state_asserted=True seq={seq_sentinel}")
            return

        # Wait until past the app's 15 s expiry (15 + 3*scale from copy):
        # the app must observe the sequence mismatch and leave the
        # sentinel untouched.
        wait_until = copied_at + 15 + self.scaled(3)
        while time.monotonic() < wait_until:
            if self.proc.poll() is not None:
                raise Fail(step, f"process exited (code {self.proc.returncode}) during replacement wait")
            has, seq_now = clipboard_state(self.main, self.scaled(1))
            if has is not True or seq_now != seq_sentinel:
                raise Fail(step, "sentinel was cleared/changed before the app timer expired (ownership check failed)")
            time.sleep(0.5)
        has, seq_now = clipboard_state(self.main, self.scaled(2))
        check(has and seq_now == seq_sentinel, step,
              f"sentinel not intact after app expiry (has_cf={has} seq_match={seq_now == seq_sentinel})")
        ok(step, f"sentinel_intact_after_expiry=True seq={seq_sentinel}")

    def step_close(self):
        step = "close_exit"
        user32.PostMessageW(self.main, WM_CLOSE, 0, 0)
        try:
            rc = self.proc.wait(timeout=self.scaled(10) + 5)
        except subprocess.TimeoutExpired:
            raise Fail(step, "process still running 10s+ after WM_CLOSE (possible modal dialog blocking close, e.g. clipboard-clear failure prompt)")
        check(rc == 0, step, f"exit code={rc}, expected 0")
        ok(step, f"exit_code={rc}")

    # -- cleanup -------------------------------------------------------------
    def cleanup(self):
        if self.proc is not None and self.proc.poll() is None:
            # Prefer a graceful close (lets the app clear its own
            # clipboard token); escalate only if it does not exit.
            try:
                if self.main:
                    user32.PostMessageW(self.main, WM_CLOSE, 0, 0)
                self.proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.proc.terminate()
                try:
                    self.proc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    self.proc.kill()
                    self.proc.wait(timeout=3)
            except Exception:
                pass
        if self.clipboard_may_hold_test_secret:
            # Owner hwnd must be alive; after the process has exited
            # OpenClipboard(NULL) is used instead.
            owner = self.main if (self.proc is not None and self.proc.poll() is None) else None
            empty_clipboard_best_effort(owner)

    # -- driver ---------------------------------------------------------------
    def run(self):
        try:
            self.step_launch()
            self.step_find_window()
            self.resolve_controls()
            self.step_initial_state()
            self.step_generate()
            self.step_param_invalidate()
            self.step_generate()  # regenerate after invalidation
            self.step_select_15s()
            copied_at = self.step_copy_first()
            self.step_timed_clear(copied_at)
            self.step_replacement_not_cleared()
            self.step_close()
        finally:
            self.cleanup()


def main(argv=None):
    parser = argparse.ArgumentParser(description="PassGen-Next dynamic GUI test (never prints the generated password)")
    parser.add_argument("--exe", required=True, help="path to PassGen-Next.exe")
    parser.add_argument("--timeout-scale", type=float, default=1.0,
                        help="multiplier for harness timeouts (default 1.0)")
    parser.add_argument("--skip-replacement-wait", action="store_true",
                        help="after writing the sentinel, only assert immediate state; "
                             "skip waiting for the app timer expiry")
    args = parser.parse_args(argv)

    try:
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
        sys.stderr.reconfigure(encoding="utf-8", errors="replace")
    except Exception:
        pass

    if not (args.timeout_scale > 0):
        print("FAIL launch: --timeout-scale must be > 0", file=sys.stderr)
        return 2

    test = GuiTest(Path(args.exe), args.timeout_scale, args.skip_replacement_wait)
    try:
        test.run()
    except Fail as exc:
        print(f"FAIL {exc.step}: {exc.message}", file=sys.stderr, flush=True)
        return 1
    except Exception as exc:  # harness error: still name the phase generically
        print(f"FAIL harness: unexpected {type(exc).__name__}: {exc}", file=sys.stderr, flush=True)
        return 1
    print("PASS windows_gui_test: all steps ok", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
