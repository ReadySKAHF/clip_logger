#![windows_subsystem = "windows"]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{
    GetLastError, GlobalFree, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT,
    SYSTEMTIME, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateBitmap, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, FrameRect,
    GetMonitorInfoW, InvalidateRect, MonitorFromPoint, SelectObject, SetBkMode, SetTextColor,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_EDITCONTROL,
    DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_TOP, DT_WORDBREAK,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData,
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RemoveClipboardFormatListener, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::{CreateMutexW, Sleep};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SendInput, SetCapture, UnregisterHotKey, INPUT, INPUT_0,
    INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, MOD_ALT, MOD_NOREPEAT, VK_CONTROL,
    VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP, VK_V,
};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyMenu, DestroyWindow, DispatchMessageW, GetClientRect, GetCursorPos,
    GetForegroundWindow, GetMessageW, LoadCursorW, LoadIconW, PostQuitMessage, RegisterClassW,
    SetForegroundWindow, SetWindowPos, ShowWindow, TrackPopupMenu, TranslateMessage, HICON,
    HWND_TOPMOST, ICONINFO, IDC_ARROW, IDI_APPLICATION, MF_STRING, MSG, SWP_NOZORDER, SW_HIDE,
    SW_SHOW, SW_SHOWNORMAL, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_ACTIVATE, WM_CLIPBOARDUPDATE,
    WM_COMMAND, WM_DESTROY, WM_ERASEBKGND, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONUP, WM_USER,
    WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const CF_UNICODETEXT: u32 = 13;
const WM_TRAY: u32 = WM_USER + 1;
const TRAY_ICON_ID: u32 = 1;
const HOTKEY_ID: i32 = 1;
const ID_OPEN: u16 = 1001;
const ID_EXIT: u16 = 1002;
const WA_INACTIVE: u32 = 0;

const MAX_HISTORY_ITEMS: usize = 100;
const POPUP_WIDTH: i32 = 368;
const POPUP_HEIGHT: i32 = 460;
const HEADER_HEIGHT: i32 = 38;
const PADDING: i32 = 10;
const CARD_HEIGHT: i32 = 76;
const CARD_GAP: i32 = 8;
const SCROLLBAR_WIDTH: i32 = 8;
const SCROLLBAR_MARGIN: i32 = 4;
const CARD_RIGHT_MARGIN: i32 = 18;

const SEPARATOR: &str = "----------------------------------------";

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

#[derive(Clone)]
struct HistoryEntry {
    timestamp: String,
    text: String,
}

struct AppState {
    main_hwnd: HWND,
    popup_hwnd: HWND,
    prev_hwnd: HWND,
    log_path: PathBuf,
    current_date: String,
    last_seq: u32,
    last_text: String,
    entries: VecDeque<HistoryEntry>,
    selected_idx: usize,
    hover_idx: Option<usize>,
    scroll_y: i32,
    dragging_scrollbar: bool,
    hover_scrollbar: bool,
    drag_offset_y: i32,
}

impl AppState {
    fn new(log_path: PathBuf) -> Self {
        let today = today_date();
        let entries = load_recent_history(&log_path, MAX_HISTORY_ITEMS, &today);
        let last_text = entries.front().map(|e| e.text.clone()).unwrap_or_default();
        Self {
            main_hwnd: std::ptr::null_mut(),
            popup_hwnd: std::ptr::null_mut(),
            prev_hwnd: std::ptr::null_mut(),
            log_path,
            current_date: today,
            last_seq: 0,
            last_text,
            entries,
            selected_idx: 0,
            hover_idx: None,
            scroll_y: 0,
            dragging_scrollbar: false,
            hover_scrollbar: false,
            drag_offset_y: 0,
        }
    }

    fn sync_day(&mut self) {
        let today = today_date();
        if self.current_date != today {
            self.current_date = today;
            self.entries.clear();
            self.last_text.clear();
        }
    }

    fn on_clipboard_update(&mut self) {
        self.sync_day();

        let seq = unsafe { GetClipboardSequenceNumber() };
        if seq != 0 && seq == self.last_seq {
            return;
        }
        self.last_seq = seq;

        if let Some(text) = read_clipboard_text(self.main_hwnd) {
            if text.is_empty() || text == self.last_text {
                return;
            }
            let ts = current_timestamp();
            if append_log(&self.log_path, &ts, &text).is_ok() {
                self.last_text = text.clone();
                self.entries.push_front(HistoryEntry {
                    timestamp: ts,
                    text,
                });
                if self.entries.len() > MAX_HISTORY_ITEMS {
                    self.entries.pop_back();
                }
            }
        }
    }

    fn max_scroll(&self) -> i32 {
        let content_h = self.entries.len() as i32 * (CARD_HEIGHT + CARD_GAP) + PADDING;
        let view_h = POPUP_HEIGHT - HEADER_HEIGHT;
        (content_h - view_h).max(0)
    }

    fn ensure_selected_visible(&mut self) {
        let item_top = PADDING + self.selected_idx as i32 * (CARD_HEIGHT + CARD_GAP);
        let item_bottom = item_top + CARD_HEIGHT;
        let view_h = POPUP_HEIGHT - HEADER_HEIGHT;

        if item_top - self.scroll_y < PADDING {
            self.scroll_y = (item_top - PADDING).max(0);
        } else if item_bottom - self.scroll_y > view_h - PADDING {
            self.scroll_y = (item_bottom - (view_h - PADDING)).min(self.max_scroll());
        }
    }

    fn scrollbar_rects(&self) -> Option<(RECT, RECT)> {
        let max_s = self.max_scroll();
        if max_s <= 0 {
            return None;
        }
        let track = RECT {
            left: POPUP_WIDTH - SCROLLBAR_MARGIN - SCROLLBAR_WIDTH,
            top: HEADER_HEIGHT + 4,
            right: POPUP_WIDTH - SCROLLBAR_MARGIN,
            bottom: POPUP_HEIGHT - 4,
        };
        let track_h = track.bottom - track.top;
        let view_h = POPUP_HEIGHT - HEADER_HEIGHT;
        let content_h = view_h + max_s;

        let thumb_h = ((view_h as i64 * track_h as i64) / content_h as i64)
            .max(28)
            .min(track_h as i64) as i32;
        let movable = (track_h - thumb_h).max(1);
        let thumb_top =
            track.top + ((self.scroll_y as i64 * movable as i64) / max_s as i64) as i32;

        let thumb = RECT {
            left: track.left,
            top: thumb_top,
            right: track.right,
            bottom: thumb_top + thumb_h,
        };
        Some((track, thumb))
    }

    fn scroll_from_thumb_top(&mut self, desired_top: i32) {
        if let Some((track, thumb)) = self.scrollbar_rects() {
            let max_s = self.max_scroll();
            let track_h = track.bottom - track.top;
            let thumb_h = thumb.bottom - thumb.top;
            let movable = (track_h - thumb_h).max(1);
            let rel = (desired_top - track.top).clamp(0, movable);
            self.scroll_y = ((rel as i64 * max_s as i64) / movable as i64) as i32;
        }
    }

    fn hit_test(&self, x: i32, y: i32) -> Option<usize> {
        if x < PADDING || x > POPUP_WIDTH - CARD_RIGHT_MARGIN || y < HEADER_HEIGHT {
            return None;
        }
        let rel_y = (y - HEADER_HEIGHT) + self.scroll_y - PADDING;
        if rel_y < 0 {
            return None;
        }
        let stride = CARD_HEIGHT + CARD_GAP;
        let idx = (rel_y / stride) as usize;
        let in_card_y = rel_y % stride;
        if idx < self.entries.len() && in_card_y < CARD_HEIGHT {
            Some(idx)
        } else {
            None
        }
    }
}

thread_local! {
    static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

fn pt_in_rect(rc: &RECT, x: i32, y: i32) -> bool {
    x >= rc.left && x < rc.right && y >= rc.top && y < rc.bottom
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn today_date() -> String {
    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut st) };
    format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay)
}

fn current_timestamp() -> String {
    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut st) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

fn load_recent_history(path: &Path, limit: usize, today: &str) -> VecDeque<HistoryEntry> {
    let Ok(bytes) = std::fs::read(path) else {
        return VecDeque::new();
    };
    let content = String::from_utf8_lossy(&bytes);
    let content = content.strip_prefix('\u{FEFF}').unwrap_or(&content);

    let mut all = Vec::new();
    for block in content.split(SEPARATOR) {
        let block = block.trim_matches(['\r', '\n']);
        if block.is_empty() {
            continue;
        }
        if let Some((first_line, rest)) = block.split_once('\n') {
            let first = first_line.trim();
            if first.starts_with('[') && first.ends_with(']') {
                let ts = &first[1..first.len() - 1];
                if !ts.starts_with(today) {
                    continue;
                }
                let text = rest.trim_end_matches(['\r', '\n']).to_string();
                if !text.is_empty() {
                    all.push(HistoryEntry {
                        timestamp: ts.to_string(),
                        text,
                    });
                }
            }
        }
    }

    let mut deque = VecDeque::with_capacity(limit);
    for item in all.into_iter().rev().take(limit) {
        deque.push_back(item);
    }
    deque
}

fn read_clipboard_text(hwnd: HWND) -> Option<String> {
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
            return None;
        }

        let mut opened = false;
        for _ in 0..5 {
            if OpenClipboard(hwnd) != 0 {
                opened = true;
                break;
            }
            Sleep(10);
        }
        if !opened {
            return None;
        }

        let mut result = None;
        let handle = GetClipboardData(CF_UNICODETEXT);
        if !handle.is_null() {
            let ptr = GlobalLock(handle) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                result = Some(String::from_utf16_lossy(slice));
                GlobalUnlock(handle);
            }
        }

        CloseClipboard();
        result
    }
}

fn write_clipboard_text(hwnd: HWND, text: &str) -> bool {
    let wide = to_wide(text);
    let byte_len = wide.len() * std::mem::size_of::<u16>();

    unsafe {
        let mut opened = false;
        for _ in 0..5 {
            if OpenClipboard(hwnd) != 0 {
                opened = true;
                break;
            }
            Sleep(10);
        }
        if !opened {
            return false;
        }

        EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if hmem.is_null() {
            CloseClipboard();
            return false;
        }

        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            GlobalFree(hmem);
            CloseClipboard();
            return false;
        }

        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        GlobalUnlock(hmem);

        if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
            GlobalFree(hmem);
            CloseClipboard();
            return false;
        }

        CloseClipboard();
        true
    }
}

fn send_ctrl_v() {
    let make_key = |vk: u16, flags: u32| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };

    let inputs = [
        make_key(VK_CONTROL, 0),
        make_key(VK_V, 0),
        make_key(VK_V, KEYEVENTF_KEYUP),
        make_key(VK_CONTROL, KEYEVENTF_KEYUP),
    ];

    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        );
    }
}

fn paste_entry(idx: usize) {
    let payload = STATE.with(|s| {
        let mut guard = s.borrow_mut();
        let app = guard.as_mut()?;
        let text = app.entries.get(idx)?.text.clone();
        app.last_text = text.clone();
        app.dragging_scrollbar = false;
        Some((app.main_hwnd, app.popup_hwnd, app.prev_hwnd, text))
    });

    let Some((main_hwnd, popup_hwnd, prev_hwnd, text)) = payload else {
        return;
    };

    unsafe {
        ReleaseCapture();
        ShowWindow(popup_hwnd, SW_HIDE);
        write_clipboard_text(main_hwnd, &text);
        if !prev_hwnd.is_null() {
            SetForegroundWindow(prev_hwnd);
            Sleep(30);
            send_ctrl_v();
        }
    }
}

fn show_popup() {
    let handles = STATE.with(|s| {
        let mut guard = s.borrow_mut();
        let app = guard.as_mut()?;
        app.sync_day();
        app.prev_hwnd = unsafe { GetForegroundWindow() };
        app.selected_idx = 0;
        app.hover_idx = None;
        app.scroll_y = 0;
        app.dragging_scrollbar = false;
        app.hover_scrollbar = false;
        Some(app.popup_hwnd)
    });

    let Some(popup_hwnd) = handles else {
        return;
    };

    unsafe {
        let mut pt: POINT = std::mem::zeroed();
        GetCursorPos(&mut pt);

        let mut x = pt.x;
        let mut y = pt.y;

        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(hmon, &mut mi) != 0 {
            let work = mi.rcWork;
            if x + POPUP_WIDTH > work.right {
                x = work.right - POPUP_WIDTH - 8;
            }
            if y + POPUP_HEIGHT > work.bottom {
                y = work.bottom - POPUP_HEIGHT - 8;
            }
            if x < work.left {
                x = work.left + 8;
            }
            if y < work.top {
                y = work.top + 8;
            }
        }

        SetWindowPos(
            popup_hwnd,
            HWND_TOPMOST,
            x,
            y,
            POPUP_WIDTH,
            POPUP_HEIGHT,
            SWP_NOZORDER,
        );
        ShowWindow(popup_hwnd, SW_SHOW);
        SetForegroundWindow(popup_hwnd);
        InvalidateRect(popup_hwnd, std::ptr::null(), 0);
    }
}

fn append_log(path: &Path, ts: &str, text: &str) -> std::io::Result<()> {
    let is_new = match std::fs::metadata(path) {
        Ok(meta) => meta.len() == 0,
        Err(_) => true,
    };

    let file: File = OpenOptions::new().create(true).append(true).open(path)?;
    let mut writer = BufWriter::new(file);

    if is_new {
        writer.write_all(&[0xEF, 0xBB, 0xBF])?;
    }

    writeln!(writer, "[{}]", ts)?;
    writeln!(writer, "{}", text.trim_end_matches(['\r', '\n']))?;
    writeln!(writer, "{}", SEPARATOR)?;
    writer.flush()
}

fn open_history_file(hwnd: HWND, path: &Path) {
    if !path.exists() {
        let _ = File::create(path);
    }
    let op = to_wide("open");
    let file = to_wide(&path.to_string_lossy());
    unsafe {
        ShellExecuteW(
            hwnd,
            op.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

fn create_clipboard_icon() -> HICON {
    const W: i32 = 32;
    const H: i32 = 32;
    let mut pixels = [0u32; (W * H) as usize];

    let set_px = |buf: &mut [u32], x: i32, y: i32, r: u8, g: u8, b: u8, a: u8| {
        if x >= 0 && x < W && y >= 0 && y < H {
            buf[(y * W + x) as usize] =
                ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
        }
    };

    let fill_round_rect =
        |buf: &mut [u32], x0: i32, y0: i32, x1: i32, y1: i32, rad: i32, r: u8, g: u8, b: u8| {
            for y in y0..y1 {
                for x in x0..x1 {
                    let dx = if x < x0 + rad {
                        x0 + rad - x
                    } else if x >= x1 - rad {
                        x - (x1 - rad - 1)
                    } else {
                        0
                    };
                    let dy = if y < y0 + rad {
                        y0 + rad - y
                    } else if y >= y1 - rad {
                        y - (y1 - rad - 1)
                    } else {
                        0
                    };
                    if dx * dx + dy * dy <= rad * rad {
                        set_px(buf, x, y, r, g, b, 255);
                    }
                }
            }
        };

    fill_round_rect(&mut pixels, 5, 5, 27, 30, 3, 20, 95, 175);
    fill_round_rect(&mut pixels, 6, 6, 26, 29, 2, 38, 150, 240);
    fill_round_rect(&mut pixels, 8, 9, 24, 27, 1, 244, 247, 252);
    fill_round_rect(&mut pixels, 11, 14, 21, 16, 0, 70, 95, 125);
    fill_round_rect(&mut pixels, 11, 18, 21, 20, 0, 70, 95, 125);
    fill_round_rect(&mut pixels, 11, 22, 18, 24, 0, 70, 95, 125);
    fill_round_rect(&mut pixels, 12, 2, 20, 6, 1, 130, 145, 165);
    fill_round_rect(&mut pixels, 13, 3, 19, 6, 1, 215, 225, 236);
    fill_round_rect(&mut pixels, 10, 4, 22, 10, 1, 120, 135, 155);
    fill_round_rect(&mut pixels, 11, 5, 21, 9, 1, 220, 230, 240);

    unsafe {
        let hbm_color = CreateBitmap(W, H, 1, 32, pixels.as_ptr() as *const _);
        let mask = [0u8; (W * H / 8) as usize];
        let hbm_mask = CreateBitmap(W, H, 1, 1, mask.as_ptr() as *const _);

        let ii = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let hicon = CreateIconIndirect(&ii);
        DeleteObject(hbm_color);
        DeleteObject(hbm_mask);

        if hicon.is_null() {
            LoadIconW(std::ptr::null_mut(), IDI_APPLICATION)
        } else {
            hicon
        }
    }
}

unsafe fn add_tray_icon(hwnd: HWND) {
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ICON_ID;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = create_clipboard_icon();

    let tip = to_wide("Буфер обмена (Alt+V)");
    let len = tip.len().min(nid.szTip.len() - 1);
    nid.szTip[..len].copy_from_slice(&tip[..len]);

    Shell_NotifyIconW(NIM_ADD, &nid);
}

unsafe fn remove_tray_icon(hwnd: HWND) {
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ICON_ID;
    Shell_NotifyIconW(NIM_DELETE, &nid);
}

unsafe fn show_tray_menu(hwnd: HWND) {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }

    let open_label = to_wide("Открыть всю историю (.txt)");
    let exit_label = to_wide("Выход");
    AppendMenuW(menu, MF_STRING, ID_OPEN as usize, open_label.as_ptr());
    AppendMenuW(menu, MF_STRING, ID_EXIT as usize, exit_label.as_ptr());

    let mut pt: POINT = std::mem::zeroed();
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    TrackPopupMenu(
        menu,
        TPM_LEFTALIGN | TPM_BOTTOMALIGN,
        pt.x,
        pt.y,
        0,
        hwnd,
        std::ptr::null(),
    );
    DestroyMenu(menu);
}

unsafe fn paint_popup(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);

    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut rc);
    let width = rc.right - rc.left;
    let height = rc.bottom - rc.top;

    let mem_dc = CreateCompatibleDC(hdc);
    let mem_bmp = CreateCompatibleBitmap(hdc, width, height);
    let old_bmp = SelectObject(mem_dc, mem_bmp);

    let bg_brush = CreateSolidBrush(rgb(31, 31, 31));
    let header_brush = CreateSolidBrush(rgb(25, 25, 25));
    let border_brush = CreateSolidBrush(rgb(56, 56, 56));
    let card_brush = CreateSolidBrush(rgb(43, 43, 43));
    let active_brush = CreateSolidBrush(rgb(54, 54, 54));
    let accent_brush = CreateSolidBrush(rgb(96, 205, 255));
    let track_brush = CreateSolidBrush(rgb(38, 38, 38));
    let thumb_brush = CreateSolidBrush(rgb(92, 92, 92));
    let thumb_hot_brush = CreateSolidBrush(rgb(135, 135, 135));

    let font_face = to_wide("Segoe UI");
    let make_font = |f_height: i32, weight: i32| {
        CreateFontW(
            f_height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            DEFAULT_PITCH as u32,
            font_face.as_ptr(),
        )
    };
    let font_bold = make_font(-14, 600);
    let font_text = make_font(-13, 400);
    let font_small = make_font(-11, 400);

    SetBkMode(mem_dc, TRANSPARENT as i32);

    // 1. Фон окна
    FillRect(mem_dc, &rc, bg_brush);

    let old_font = SelectObject(mem_dc, font_text);
    let mut total_count = 0usize;

    // 2. Карточки и скроллбар (рисуем ДО заголовка, чтобы при скролле не залезали на шапку)
    STATE.with(|s| {
        let guard = s.borrow();
        let Some(app) = guard.as_ref() else {
            return;
        };
        total_count = app.entries.len();

        if app.entries.is_empty() {
            SelectObject(mem_dc, font_text);
            SetTextColor(mem_dc, rgb(140, 140, 140));
            let mut empty_rc = RECT {
                left: 20,
                top: HEADER_HEIGHT + 40,
                right: width - 20,
                bottom: height - 20,
            };
            let mut msg =
                to_wide("За сегодня записей пока нет.\nСкопируйте любой текст через Ctrl+C.");
            DrawTextW(
                mem_dc,
                msg.as_mut_ptr(),
                (msg.len() - 1) as i32,
                &mut empty_rc,
                DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
            );
            return;
        }

        for (i, entry) in app.entries.iter().enumerate() {
            let top = HEADER_HEIGHT + PADDING + i as i32 * (CARD_HEIGHT + CARD_GAP) - app.scroll_y;
            let bottom = top + CARD_HEIGHT;

            if bottom <= HEADER_HEIGHT || top >= height {
                continue;
            }

            let card_rc = RECT {
                left: PADDING,
                top,
                right: width - CARD_RIGHT_MARGIN,
                bottom,
            };

            let is_active = i == app.selected_idx || app.hover_idx == Some(i);
            FillRect(
                mem_dc,
                &card_rc,
                if is_active { active_brush } else { card_brush },
            );
            FrameRect(
                mem_dc,
                &card_rc,
                if i == app.selected_idx {
                    accent_brush
                } else {
                    border_brush
                },
            );

            SelectObject(mem_dc, font_small);
            SetTextColor(mem_dc, rgb(155, 155, 155));
            let mut ts_rc = RECT {
                left: card_rc.left + 10,
                top: card_rc.top + 6,
                right: card_rc.right - 10,
                bottom: card_rc.top + 22,
            };
            let mut ts = to_wide(&entry.timestamp);
            DrawTextW(
                mem_dc,
                ts.as_mut_ptr(),
                (ts.len() - 1) as i32,
                &mut ts_rc,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
            );

            SelectObject(mem_dc, font_text);
            SetTextColor(mem_dc, rgb(242, 242, 242));
            let mut text_rc = RECT {
                left: card_rc.left + 10,
                top: card_rc.top + 24,
                right: card_rc.right - 10,
                bottom: card_rc.bottom - 8,
            };
            let preview: String = entry
                .text
                .chars()
                .take(240)
                .map(|c| if c == '\r' || c == '\n' || c == '\t' { ' ' } else { c })
                .collect();
            let mut wtext = to_wide(&preview);
            DrawTextW(
                mem_dc,
                wtext.as_mut_ptr(),
                (wtext.len() - 1) as i32,
                &mut text_rc,
                DT_LEFT | DT_TOP | DT_WORDBREAK | DT_EDITCONTROL | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
        }

        // Боковой скроллбар
        if let Some((track, thumb)) = app.scrollbar_rects() {
            FillRect(mem_dc, &track, track_brush);
            let brush = if app.dragging_scrollbar {
                accent_brush
            } else if app.hover_scrollbar {
                thumb_hot_brush
            } else {
                thumb_brush
            };
            FillRect(mem_dc, &thumb, brush);
        }
    });

    // 3. Заголовок рисуется поверх прокрученных карточек
    let header_rc = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: HEADER_HEIGHT,
    };
    FillRect(mem_dc, &header_rc, header_brush);
    let divider_rc = RECT {
        left: 0,
        top: HEADER_HEIGHT - 1,
        right: width,
        bottom: HEADER_HEIGHT,
    };
    FillRect(mem_dc, &divider_rc, border_brush);

    SelectObject(mem_dc, font_bold);
    SetTextColor(mem_dc, rgb(240, 240, 240));
    let mut title_rc = RECT {
        left: PADDING + 2,
        top: 9,
        right: width - 75,
        bottom: HEADER_HEIGHT - 4,
    };
    let mut title = to_wide("Буфер за сегодня (Ctrl+Shift+V)");
    DrawTextW(
        mem_dc,
        title.as_mut_ptr(),
        (title.len() - 1) as i32,
        &mut title_rc,
        DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
    );

    SelectObject(mem_dc, font_small);
    SetTextColor(mem_dc, rgb(150, 150, 150));
    let mut count_rc = RECT {
        left: width - 80,
        top: 11,
        right: width - 10,
        bottom: HEADER_HEIGHT - 4,
    };
    let mut count_w = to_wide(&format!("{} шт.", total_count));
    DrawTextW(
        mem_dc,
        count_w.as_mut_ptr(),
        (count_w.len() - 1) as i32,
        &mut count_rc,
        DT_RIGHT | DT_SINGLELINE | DT_NOPREFIX,
    );

    // 4. Внешняя рамка окна
    FrameRect(mem_dc, &rc, border_brush);
    BitBlt(hdc, 0, 0, width, height, mem_dc, 0, 0, SRCCOPY);

    SelectObject(mem_dc, old_font);
    SelectObject(mem_dc, old_bmp);
    DeleteObject(font_bold);
    DeleteObject(font_text);
    DeleteObject(font_small);
    DeleteObject(bg_brush);
    DeleteObject(header_brush);
    DeleteObject(border_brush);
    DeleteObject(card_brush);
    DeleteObject(active_brush);
    DeleteObject(accent_brush);
    DeleteObject(track_brush);
    DeleteObject(thumb_brush);
    DeleteObject(thumb_hot_brush);
    DeleteObject(mem_bmp);
    DeleteDC(mem_dc);

    EndPaint(hwnd, &ps);
}

unsafe extern "system" fn main_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLIPBOARDUPDATE => {
            STATE.with(|s| {
                if let Some(app) = s.borrow_mut().as_mut() {
                    app.on_clipboard_update();
                }
            });
            0
        }
        WM_HOTKEY => {
            if wparam as i32 == HOTKEY_ID {
                show_popup();
            }
            0
        }
        WM_TRAY => {
            let event = lparam as u32;
            if event == WM_RBUTTONUP {
                show_tray_menu(hwnd);
            } else if event == WM_LBUTTONDBLCLK {
                STATE.with(|s| {
                    if let Some(app) = s.borrow().as_ref() {
                        open_history_file(hwnd, &app.log_path);
                    }
                });
            }
            0
        }
        WM_COMMAND => {
            match (wparam & 0xFFFF) as u16 {
                ID_OPEN => {
                    STATE.with(|s| {
                        if let Some(app) = s.borrow().as_ref() {
                            open_history_file(hwnd, &app.log_path);
                        }
                    });
                }
                ID_EXIT => {
                    DestroyWindow(hwnd);
                }
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            UnregisterHotKey(hwnd, HOTKEY_ID);
            remove_tray_icon(hwnd);
            RemoveClipboardFormatListener(hwnd);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn popup_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_popup(hwnd);
            0
        }
        WM_ACTIVATE => {
            if (wparam & 0xFFFF) as u32 == WA_INACTIVE {
                STATE.with(|s| {
                    if let Some(app) = s.borrow_mut().as_mut() {
                        app.dragging_scrollbar = false;
                    }
                });
                ReleaseCapture();
                ShowWindow(hwnd, SW_HIDE);
            }
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let started = STATE.with(|s| {
                let mut guard = s.borrow_mut();
                let Some(app) = guard.as_mut() else {
                    return false;
                };
                if let Some((track, thumb)) = app.scrollbar_rects() {
                    if pt_in_rect(&thumb, x, y) {
                        app.dragging_scrollbar = true;
                        app.drag_offset_y = y - thumb.top;
                        return true;
                    } else if pt_in_rect(&track, x, y) {
                        let thumb_h = thumb.bottom - thumb.top;
                        app.scroll_from_thumb_top(y - thumb_h / 2);
                        app.dragging_scrollbar = true;
                        app.drag_offset_y = thumb_h / 2;
                        return true;
                    }
                }
                false
            });
            if started {
                SetCapture(hwnd);
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_MOUSEMOVE => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let changed = STATE.with(|s| {
                let mut guard = s.borrow_mut();
                let Some(app) = guard.as_mut() else {
                    return false;
                };
                if app.dragging_scrollbar {
                    let offset = app.drag_offset_y;
                    app.scroll_from_thumb_top(y - offset);
                    return true;
                }
                let on_bar = app
                    .scrollbar_rects()
                    .map(|(track, _)| pt_in_rect(&track, x, y))
                    .unwrap_or(false);
                let hit = if on_bar { None } else { app.hit_test(x, y) };
                if hit != app.hover_idx || on_bar != app.hover_scrollbar {
                    app.hover_idx = hit;
                    app.hover_scrollbar = on_bar;
                    true
                } else {
                    false
                }
            });
            if changed {
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xFFFF) as u16 as i16 as i32;
            STATE.with(|s| {
                if let Some(app) = s.borrow_mut().as_mut() {
                    let step = -(delta / 120) * 36;
                    app.scroll_y = (app.scroll_y + step).clamp(0, app.max_scroll());
                }
            });
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }
        WM_LBUTTONUP => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;

            let was_dragging = STATE.with(|s| {
                let mut guard = s.borrow_mut();
                let Some(app) = guard.as_mut() else {
                    return false;
                };
                if app.dragging_scrollbar {
                    app.dragging_scrollbar = false;
                    true
                } else {
                    false
                }
            });

            if was_dragging {
                ReleaseCapture();
                InvalidateRect(hwnd, std::ptr::null(), 0);
                return 0;
            }

            let clicked = STATE.with(|s| {
                let guard = s.borrow();
                guard.as_ref().and_then(|app| app.hit_test(x, y))
            });
            if let Some(idx) = clicked {
                paste_entry(idx);
            }
            0
        }
        WM_KEYDOWN => {
            let vk = wparam as u16;
            match vk {
                VK_ESCAPE => {
                    ShowWindow(hwnd, SW_HIDE);
                }
                VK_DOWN => {
                    STATE.with(|s| {
                        if let Some(app) = s.borrow_mut().as_mut() {
                            if !app.entries.is_empty() && app.selected_idx + 1 < app.entries.len() {
                                app.selected_idx += 1;
                                app.ensure_selected_visible();
                            }
                        }
                    });
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                VK_UP => {
                    STATE.with(|s| {
                        if let Some(app) = s.borrow_mut().as_mut() {
                            if app.selected_idx > 0 {
                                app.selected_idx -= 1;
                                app.ensure_selected_visible();
                            }
                        }
                    });
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                VK_RETURN => {
                    let idx = STATE.with(|s| {
                        let guard = s.borrow();
                        let app = guard.as_ref()?;
                        if app.entries.is_empty() {
                            None
                        } else {
                            Some(app.selected_idx)
                        }
                    });
                    if let Some(i) = idx {
                        paste_entry(i);
                    }
                }
                _ => {}
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    unsafe {
        let mutex_name = to_wide("Local\\RustClipLoggerMutex");
        let _mutex = CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }

        let log_path = std::env::current_exe()
            .unwrap_or_else(|_| PathBuf::from("."))
            .with_file_name("clipboard_history.txt");

        STATE.with(|s| {
            *s.borrow_mut() = Some(AppState::new(log_path));
        });

        let hinstance = GetModuleHandleW(std::ptr::null());

        let main_class = to_wide("RustClipLoggerMain");
        let main_wc = WNDCLASSW {
            lpfnWndProc: Some(main_wndproc),
            hInstance: hinstance,
            lpszClassName: main_class.as_ptr(),
            ..std::mem::zeroed()
        };
        if RegisterClassW(&main_wc) == 0 {
            return;
        }

        let main_hwnd = CreateWindowExW(
            0,
            main_class.as_ptr(),
            main_class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        if main_hwnd.is_null() {
            return;
        }

        let popup_class = to_wide("RustClipLoggerPopup");
        let popup_wc = WNDCLASSW {
            lpfnWndProc: Some(popup_wndproc),
            hInstance: hinstance,
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            lpszClassName: popup_class.as_ptr(),
            ..std::mem::zeroed()
        };
        if RegisterClassW(&popup_wc) == 0 {
            return;
        }

        let popup_hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            popup_class.as_ptr(),
            popup_class.as_ptr(),
            WS_POPUP,
            0,
            0,
            POPUP_WIDTH,
            POPUP_HEIGHT,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        if popup_hwnd.is_null() {
            return;
        }

        STATE.with(|s| {
            if let Some(app) = s.borrow_mut().as_mut() {
                app.main_hwnd = main_hwnd;
                app.popup_hwnd = popup_hwnd;
            }
        });

        if AddClipboardFormatListener(main_hwnd) == 0 {
            DestroyWindow(main_hwnd);
            return;
        }

        RegisterHotKey(
            main_hwnd,
            HOTKEY_ID,
            MOD_ALT | MOD_NOREPEAT,
            VK_V as u32,
        );

        add_tray_icon(main_hwnd);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}