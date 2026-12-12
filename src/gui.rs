#![allow(non_snake_case)]
use notion_to_obsidian::{Converter, Report, ExportPreview, options::ConversionOptions};
#[path = "settings.rs"]
mod settings;
use std::{
    ffi::c_void,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
        Arc,
    },
    thread,
};
type H = isize;
#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}
// Windows x64 PAINTSTRUCT. Drawing is double-buffered to keep animations flicker-free.
#[repr(C)]
struct Paint {
    dc: H,
    erase: i32,
    area: Rect,
    restore: i32,
    inc_update: i32,
    reserved: [u8; 32],
}
// TRACKMOUSEEVENT, used by native Win32 folder buttons (x64 alignment).
#[repr(C)]
struct TrackMouse {
    size: u32,
    flags: u32,
    hwnd: H,
    hover_time: u32,
}
// DRAWITEMSTRUCT on Win64. Used by BS_OWNERDRAW for native dark buttons.
#[repr(C)]
struct DrawItem {
    control_type: u32,
    control_id: u32,
    item_id: u32,
    item_action: u32,
    item_state: u32,
    hwnd: H,
    dc: H,
    rect: Rect,
    item_data: usize,
}
#[repr(C)]
struct MeasureItem {
    control_type: u32,
    control_id: u32,
    item_id: u32,
    item_width: u32,
    item_height: u32,
    item_data: usize,
}
// TOOLINFOW / comctl32 tooltip ABI on Windows x64.
#[repr(C)]
struct ToolInfo {
    size: u32,
    flags: u32,
    owner: H,
    id: usize,
    rect: Rect,
    instance: H,
    text: *mut u16,
    param: isize,
    reserved: *mut c_void,
}
const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}
const BG: u32 = rgb(19, 21, 29);
const FIELD: u32 = rgb(31, 35, 47);
const BORDER: u32 = rgb(57, 63, 81);
const TEXT: u32 = rgb(242, 241, 244);
const MUTED: u32 = rgb(177, 185, 206);
const ACCENT: u32 = rgb(102, 79, 212);
const TRACK: u32 = rgb(43, 48, 65);
// Keep the dark field background independent from the smaller, vertically
// centered native EDIT control. Win32 one-line EDIT does not center its text
// within a tall window, even when the height matches the painted field.
const FIELD_TOPS: [i32; 2] = [126, 222];
const FIELD_HEIGHT: i32 = 44;
const EDIT_HEIGHT: i32 = 24;
const BROWSE_HEIGHT: i32 = 34;
const IDLE_WINDOW_HEIGHT: i32 = 515;
const STATUS_WINDOW_HEIGHT: i32 = 615;
const ZIP_HELP: &str = "В Notion выберите экспорт Markdown & CSV.\nВключите Include subpages и Create folders for subpages.\nСкачайте ZIP-архив, затем укажите его в этом поле.\nИсходный архив не изменяется. Для обратных ссылок включите в ZIP обе связанные страницы.";
#[repr(C)]
struct Msg {
    hwnd: H,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt: Point,
    private: u32,
}
#[repr(C)]
struct Class {
    size: u32,
    style: u32,
    proc: Option<unsafe extern "system" fn(H, u32, usize, isize) -> isize>,
    cls: i32,
    win: i32,
    instance: H,
    icon: H,
    cursor: H,
    brush: H,
    menu: *const u16,
    name: *const u16,
    small_icon: H,
}
#[repr(C)]
struct OpenFile {
    size: u32,
    owner: H,
    instance: H,
    filter: *const u16,
    custom: *mut u16,
    max_custom: u32,
    filter_index: u32,
    file: *mut u16,
    max_file: u32,
    file_title: *mut u16,
    max_title: u32,
    initial_dir: *const u16,
    title: *const u16,
    flags: u32,
    offset: u16,
    extension: u16,
    def_ext: *const u16,
    cust: isize,
    hook: usize,
    template: *const u16,
    reserved: *mut c_void,
    reserved2: u32,
    flags_ex: u32,
}
// Native Explorer-style folder picker (IFileDialog with FOS_PICKFOLDERS).
// The vtables below follow the Windows SDK COM method order for x64.
#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}
const CLSID_FILE_OPEN_DIALOG: Guid = Guid {
    data1: 0xdc1c5a9c, data2: 0xe88a, data3: 0x4dde,
    data4: [0xa5, 0xa1, 0x60, 0xf8, 0x2a, 0x20, 0xae, 0xf7],
};
const IID_IFILE_DIALOG: Guid = Guid {
    data1: 0x42f85136, data2: 0xdb7e, data3: 0x439c,
    data4: [0x85, 0xf1, 0xe4, 0x07, 0x5d, 0x13, 0x5f, 0xc8],
};
#[repr(C)]
struct FileDialog {
    vtable: *const FileDialogVTable,
}
#[repr(C)]
struct FileDialogVTable {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut FileDialog) -> u32,
    show: unsafe extern "system" fn(*mut FileDialog, H) -> i32,
    set_file_types: usize,
    set_file_type_index: usize,
    get_file_type_index: usize,
    advise: usize,
    unadvise: usize,
    set_options: unsafe extern "system" fn(*mut FileDialog, u32) -> i32,
    get_options: unsafe extern "system" fn(*mut FileDialog, *mut u32) -> i32,
    set_default_folder: usize,
    set_folder: usize,
    get_folder: usize,
    get_current_selection: usize,
    set_file_name: usize,
    get_file_name: usize,
    set_title: unsafe extern "system" fn(*mut FileDialog, *const u16) -> i32,
    set_ok_button_label: unsafe extern "system" fn(*mut FileDialog, *const u16) -> i32,
    set_file_name_label: usize,
    get_result: unsafe extern "system" fn(*mut FileDialog, *mut *mut ShellItem) -> i32,
}
#[repr(C)]
struct ShellItem {
    vtable: *const ShellItemVTable,
}
#[repr(C)]
struct ShellItemVTable {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut ShellItem) -> u32,
    bind_to_handler: usize,
    get_parent: usize,
    get_display_name: unsafe extern "system" fn(*mut ShellItem, u32, *mut *mut u16) -> i32,
}
#[link(name = "user32")]
extern "system" {
    fn RegisterClassExW(c: *const Class) -> u16;
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        text: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: H,
        menu: H,
        instance: H,
        param: *mut c_void,
    ) -> H;
    fn DefWindowProcW(hwnd: H, msg: u32, w: usize, l: isize) -> isize;
    fn GetMessageW(msg: *mut Msg, hwnd: H, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const Msg) -> i32;
    fn DispatchMessageW(msg: *const Msg) -> isize;
    fn ShowWindow(hwnd: H, cmd: i32) -> i32;
    fn UpdateWindow(hwnd: H) -> i32;
    fn PostQuitMessage(code: i32);
    fn GetWindowLongPtrW(hwnd: H, index: i32) -> isize;
    fn SetWindowLongPtrW(hwnd: H, index: i32, value: isize) -> isize;
    fn CallWindowProcW(proc: isize, hwnd: H, msg: u32, w: usize, l: isize) -> isize;
    fn GetParent(hwnd: H) -> H;
    fn EnumChildWindows(hwnd: H, callback: Option<unsafe extern "system" fn(H, isize) -> i32>, param: isize) -> i32;
    fn GetClassNameW(hwnd: H, class_name: *mut u16, max: i32) -> i32;
    fn TrackMouseEvent(event: *mut TrackMouse) -> i32;
    fn SetCursor(cursor: H) -> H;
    fn SetFocus(hwnd: H) -> H;
    fn SendMessageW(hwnd: H, msg: u32, w: usize, l: isize) -> isize;
    fn SetWindowTextW(hwnd: H, text: *const u16) -> i32;
    fn GetWindowTextLengthW(hwnd: H) -> i32;
    fn GetWindowTextW(hwnd: H, text: *mut u16, max: i32) -> i32;
    fn IsWindowEnabled(hwnd: H) -> i32;
    fn EnableWindow(hwnd: H, enable: i32) -> i32;
    fn MoveWindow(hwnd: H, x: i32, y: i32, w: i32, h: i32, repaint: i32) -> i32;
    fn GetClientRect(hwnd: H, rect: *mut Rect) -> i32;
    fn GetDC(hwnd: H) -> H;
    fn GetWindowRect(hwnd: H, rect: *mut Rect) -> i32;
    fn ReleaseDC(hwnd: H, dc: H) -> i32;
    fn GetDpiForWindow(hwnd: H) -> u32;
    fn GetFocus() -> H;
    fn SetWindowPos(hwnd: H, after: H, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
    fn DestroyWindow(hwnd: H) -> i32;
    fn InvalidateRect(hwnd: H, rect: *const Rect, erase: i32) -> i32;
    fn FillRect(dc: H, rect: *const Rect, brush: H) -> i32;
    fn BeginPaint(hwnd: H, paint: *mut Paint) -> H;
    fn EndPaint(hwnd: H, paint: *const Paint) -> i32;
    fn DrawTextW(dc: H, text: *const u16, len: i32, rect: *mut Rect, format: u32) -> i32;
    fn MessageBoxW(hwnd: H, text: *const u16, title: *const u16, flags: u32) -> i32;
    fn SetTimer(hwnd: H, id: usize, ms: u32, callback: usize) -> usize;
    fn KillTimer(hwnd: H, id: usize) -> i32;
    fn LoadCursorW(instance: H, name: *const u16) -> H;
    fn LoadIconW(instance: H, name: *const u16) -> H;
    fn SetProcessDPIAware() -> i32;
    fn GetDpiForSystem() -> u32;
    fn IsDialogMessageW(hwnd: H, msg: *mut Msg) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
}
#[link(name = "comctl32")]
extern "system" {
    fn InitCommonControls();
}
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> H;
}
#[link(name = "gdi32")]
extern "system" {
    fn CreateFontW(
        height: i32,
        width: i32,
        escape: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike: u32,
        charset: u32,
        out: u32,
        clip: u32,
        quality: u32,
        pitch: u32,
        face: *const u16,
    ) -> H;
    fn DeleteObject(object: H) -> i32;
    fn CreateSolidBrush(color: u32) -> H;
    fn CreatePen(style: i32, width: i32, color: u32) -> H;
    fn SelectObject(dc: H, object: H) -> H;
    fn CreateCompatibleDC(dc: H) -> H;
    fn DeleteDC(dc: H) -> i32;
    fn CreateCompatibleBitmap(dc: H, width: i32, height: i32) -> H;
    fn BitBlt(dst: H, dx: i32, dy: i32, width: i32, height: i32,
              src: H, sx: i32, sy: i32, op: u32) -> i32;
    fn MoveToEx(dc: H, x: i32, y: i32, old: *mut Point) -> i32;
    fn LineTo(dc: H, x: i32, y: i32) -> i32;
    fn SetTextColor(dc: H, color: u32) -> u32;
    fn SetBkColor(dc: H, color: u32) -> u32;
    fn SetBkMode(dc: H, mode: i32) -> i32;
    fn RoundRect(dc: H, left: i32, top: i32, right: i32, bottom: i32, width: i32, height: i32) -> i32;
}
#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(hwnd: H, attribute: u32, value: *const i32, size: u32) -> i32;
}
#[link(name = "uxtheme")]
extern "system" {
    fn SetWindowTheme(hwnd: H, theme: *const u16, sub_id: *const u16) -> i32;
}
#[link(name = "comdlg32")]
extern "system" {
    fn GetOpenFileNameW(file: *mut OpenFile) -> i32;
}
#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        hwnd: H,
        op: *const u16,
        file: *const u16,
        params: *const u16,
        dir: *const u16,
        show: i32,
    ) -> H;
    fn DragAcceptFiles(hwnd: H, accept: i32);
    fn DragQueryFileW(drop: H, index: u32, file: *mut u16, size: u32) -> u32;
    fn DragFinish(drop: H);
}
#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(ptr: *mut c_void, flags: u32) -> i32;
    fn CoCreateInstance(clsid: *const Guid, outer: *mut c_void, context: u32,
        iid: *const Guid, object: *mut *mut c_void) -> i32;
    fn CoTaskMemFree(ptr: *mut c_void);
    fn CoUninitialize();
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
unsafe fn set(h: H, s: &str) {
    SetWindowTextW(h, wide(s).as_ptr());
}
unsafe fn get(h: H) -> String {
    let len = GetWindowTextLengthW(h);
    let mut s = vec![0; len as usize + 1];
    GetWindowTextW(h, s.as_mut_ptr(), len + 1);
    String::from_utf16_lossy(&s[..len as usize])
}
unsafe fn dialog(h: H, s: &str) {
    MessageBoxW(
        h,
        wide(s).as_ptr(),
        wide("Notion → Obsidian").as_ptr(),
        0x30,
    );
}
// GDI-only dark UI. No WebView, external theme DLLs, or runtime dependencies.
unsafe fn rounded(dc: H, rect: &Rect, fill: u32, outline: u32, radius: i32) {
    let brush = CreateSolidBrush(fill);
    let pen = CreatePen(0, 1, outline);
    let old_brush = SelectObject(dc, brush);
    let old_pen = SelectObject(dc, pen);
    RoundRect(dc, rect.left, rect.top, rect.right, rect.bottom, radius, radius);
    SelectObject(dc, old_pen);
    SelectObject(dc, old_brush);
    DeleteObject(pen);
    DeleteObject(brush);
}

// Owner-drawn combo items use the same palette in the main window and settings.
unsafe fn draw_combo_item(item: &DrawItem, font: H, scale: f32) {
    let editing = item.item_state & 0x1000 != 0; // ODS_COMBOBOXEDIT
    let selected = item.item_state & 0x0001 != 0; // ODS_SELECTED
    let disabled = item.item_state & 0x0004 != 0; // ODS_DISABLED
    let fill = if selected && !editing { rgb(58, 50, 84) } else { FIELD };
    let brush = CreateSolidBrush(fill);
    FillRect(item.dc, &item.rect, brush);
    DeleteObject(brush);

    let index = if item.item_id == u32::MAX {
        SendMessageW(item.hwnd, 0x0147, 0, 0) // CB_GETCURSEL
    } else {
        item.item_id as isize
    };
    if index >= 0 {
        let length = SendMessageW(item.hwnd, 0x0149, index as usize, 0) // CB_GETLBTEXTLEN
            .max(0) as usize;
        if length > 0 {
            let mut label = vec![0u16; length + 1];
            SendMessageW(item.hwnd, 0x0148, index as usize, label.as_mut_ptr() as isize);
            let old_font = SelectObject(item.dc, font);
            SetBkMode(item.dc, 1);
            SetTextColor(item.dc, if disabled { MUTED } else { TEXT });
            let pad = (10.0 * scale).round() as i32;
            let mut text = item.rect;
            text.left += pad;
            text.right -= (editing as i32) * (28.0 * scale).round() as i32;
            DrawTextW(item.dc, label.as_ptr(), length as i32, &mut text,
                0x20 | 0x4 | 0x800 | 0x8000); // single line, centered, no prefix, ellipsis
            SelectObject(item.dc, old_font);
        }
    }
}

// CBS_DROPDOWNLIST may create an internal EDIT/STATIC child for the selected
// value. Disable its visual-style frame and strip all common edge styles:
 // the parent ComboBox paints the complete dark client frame after WM_PAINT.
unsafe extern "system" fn theme_combo_child(hwnd: H, _param: isize) -> i32 {
    let mut class_name = [0u16; 32];
    let length = GetClassNameW(hwnd, class_name.as_mut_ptr(), class_name.len() as i32);
    if length <= 0 {
        return 1;
    }
    let class_name = String::from_utf16_lossy(&class_name[..length as usize]);
    if class_name.eq_ignore_ascii_case("EDIT") || class_name.eq_ignore_ascii_case("STATIC") {
        // Empty theme names disable uxtheme for this child; a dark theme class
        // can still paint its own inset edge even after WS_BORDER is removed.
        SetWindowTheme(hwnd, wide("").as_ptr(), wide("").as_ptr());
        let style = GetWindowLongPtrW(hwnd, -16); // GWL_STYLE
        let ex_style = GetWindowLongPtrW(hwnd, -20); // GWL_EXSTYLE
        let dark_style = style & !0x00800000; // WS_BORDER
        let dark_ex_style = ex_style & !(0x00000200 | 0x00020000); // WS_EX_CLIENTEDGE | WS_EX_STATICEDGE
        let mut frame_changed = false;
        if dark_style != style {
            SetWindowLongPtrW(hwnd, -16, dark_style);
            frame_changed = true;
        }
        if dark_ex_style != ex_style {
            SetWindowLongPtrW(hwnd, -20, dark_ex_style);
            frame_changed = true;
        }
        if frame_changed {
            // SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED
            SetWindowPos(hwnd, 0, 0, 0, 0, 0, 0x37);
        }
        InvalidateRect(hwnd, null(), 1);
    }
    1
}

unsafe fn theme_combo_children(hwnd: H) {
    if hwnd != 0 {
        EnumChildWindows(hwnd, Some(theme_combo_child), 0);
    }
}

// The ComboBox itself must not use a themed frame: DarkMode_Explorer still
// paints a bright inset around CBS_DROPDOWNLIST's selected-value area.
// Disable UxTheme on the parent and its internal display child, then let the
// shared subclass paint the complete client chrome with our GDI palette.
unsafe fn apply_dark_combo(hwnd: H) {
    if hwnd == 0 {
        return;
    }
    let no_theme = wide("");
    SetWindowTheme(hwnd, no_theme.as_ptr(), no_theme.as_ptr());
    theme_combo_children(hwnd);
    let previous = SetWindowLongPtrW(hwnd, -4, dark_combo_proc as *const () as isize);
    if previous != 0 {
        SetWindowLongPtrW(hwnd, -21, previous);
    }
    InvalidateRect(hwnd, null(), 1);
}

unsafe fn is_combo_descendant(hwnd: H, combo: H) -> bool {
    let mut parent = GetParent(hwnd);
    while parent != 0 {
        if parent == combo {
            return true;
        }
        parent = GetParent(parent);
    }
    false
}

// The system theme can still paint a light arrow/frame even for an owner-drawn
// combo. Paint that small chrome area after the native control has painted its
// text; the popup rows themselves are handled by draw_combo_item.
// ComboBox's selected-value area is owner-drawn, but the themed control still
// paints a bright inset frame around that area. Repaint the complete client
// chrome after the native WM_PAINT: outer edges, value-field boundary, arrow,
// separator and chevron all use the application's palette.
unsafe fn draw_combo_frame(dc: H, rect: &Rect, divider: i32, color: u32, thickness: i32) {
    if rect.right <= 0 || rect.bottom <= 0 || thickness <= 0 {
        return;
    }
    let t = thickness.min(rect.right / 2).min(rect.bottom / 2).max(1);
    let split = divider.clamp(t, rect.right - t);

    // The native theme leaves a one-pixel white inset around the selected
    // value area. Replace those inner bands with the field fill; the dark
    // outer border remains the only perimeter around the value area.
    let field_brush = CreateSolidBrush(FIELD);
    let inset_edges = [
        Rect { left: t, top: t, right: split, bottom: (2 * t).min(rect.bottom - t) },
        Rect { left: t, top: rect.bottom - 2 * t, right: split, bottom: rect.bottom - t },
        Rect { left: t, top: t, right: 2 * t, bottom: rect.bottom - t },
    ];
    for edge in &inset_edges {
        FillRect(dc, edge, field_brush);
    }
    DeleteObject(field_brush);

    let brush = CreateSolidBrush(color);
    let edges = [
        Rect { left: 0, top: 0, right: rect.right, bottom: t },
        Rect { left: 0, top: rect.bottom - t, right: rect.right, bottom: rect.bottom },
        Rect { left: 0, top: 0, right: t, bottom: rect.bottom },
        Rect { left: rect.right - t, top: 0, right: rect.right, bottom: rect.bottom },
        // Divider between the value area and dropdown button.
        Rect { left: split, top: t, right: (split + t).min(rect.right), bottom: rect.bottom - t },
    ];
    for edge in &edges {
        FillRect(dc, edge, brush);
    }
    DeleteObject(brush);
}

unsafe fn draw_combo_chrome(hwnd: H) {
    let dc = GetDC(hwnd);
    if dc == 0 { return; }
    let mut rect = Rect { left: 0, top: 0, right: 0, bottom: 0 };
    GetClientRect(hwnd, &mut rect);
    if rect.right <= 0 || rect.bottom <= 0 {
        ReleaseDC(hwnd, dc);
        return;
    }
    let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
    let p = |n: i32| (n as f32 * scale).round() as i32;
    let thickness = p(1).max(1).min(rect.right).min(rect.bottom);
    let arrow_width = p(26).min(rect.right.saturating_sub(thickness));
    let arrow_left = rect.right - arrow_width;
    let arrow = Rect {
        left: arrow_left,
        top: thickness,
        right: rect.right - thickness,
        bottom: rect.bottom - thickness,
    };
    let brush = CreateSolidBrush(FIELD);
    FillRect(dc, &arrow, brush);
    DeleteObject(brush);

    let enabled = IsWindowEnabled(hwnd) != 0;
    let focused = GetFocus() == hwnd;
    let border = if enabled && focused { ACCENT } else { BORDER };
    draw_combo_frame(dc, &rect, arrow_left, border, thickness);

    // The dropdown button is custom-painted as part of the same surface.
    let pen = CreatePen(0, thickness, border);
    let old_pen = SelectObject(dc, pen);
    let cx = arrow_left + arrow_width / 2;
    let cy = rect.bottom / 2;
    let half = p(4);
    MoveToEx(dc, cx - half, cy - p(2), null_mut());
    LineTo(dc, cx, cy + p(2));
    LineTo(dc, cx + half, cy - p(2));
    SelectObject(dc, old_pen);
    DeleteObject(pen);
    ReleaseDC(hwnd, dc);
}

// Store the original WNDPROC in this control's GWLP_USERDATA. This is isolated
// per combo and leaves the parent dialog's own state untouched.
unsafe extern "system" fn dark_combo_proc(hwnd: H, msg: u32, w: usize, l: isize) -> isize {
    let previous = GetWindowLongPtrW(hwnd, -21);
    let result = if previous != 0 {
        CallWindowProcW(previous, hwnd, msg, w, l)
    } else {
        DefWindowProcW(hwnd, msg, w, l)
    };
    match msg {
        0x000F => draw_combo_chrome(hwnd), // WM_PAINT: replace themed chrome after owner-drawn text
        0x0007 | 0x0008 | 0x000A | 0x0086 | 0x0201 | 0x0202 => {
            InvalidateRect(hwnd, null(), 0);
        }
        _ => {}
    }
    result
}

unsafe fn rule(dc: H, x1: i32, y: i32, x2: i32) {
    let pen = CreatePen(0, 1, BORDER);
    let previous = SelectObject(dc, pen);
    MoveToEx(dc, x1, y, null_mut());
    LineTo(dc, x2, y);
    SelectObject(dc, previous);
    DeleteObject(pen);
}

struct Columns {
    end: i32,
    options: i32,
    width: i32,
}

impl Columns {
    fn new(client: i32, scale: f32) -> Self {
        let v = |n: i32| (n as f32 * scale).round() as i32;
        let width = v(324);
        let options = client - v(26) - width;
        Self { end: options - v(48), options, width }
    }
}

unsafe fn background(hwnd: H, dc: H, app: &App) {
    let mut client = Rect { left: 0, top: 0, right: 0, bottom: 0 };
    GetClientRect(hwnd, &mut client);
    FillRect(dc, &client, app.bg_brush);
    let v = |n: i32| (n as f32 * app.scale).round() as i32;
    let m = v(26);
    let pane = Columns::new(client.right, app.scale);
    rule(dc, m, v(72), client.right - m);
    rule(dc, m, v(354), client.right - m);
    // Source and destination form one group, separate from the profile.
    let x = pane.options - v(24);
    let pen = CreatePen(0, v(1), BORDER);
    let previous = SelectObject(dc, pen);
    MoveToEx(dc, x, v(96), null_mut());
    LineTo(dc, x, v(330));
    SelectObject(dc, previous);
    DeleteObject(pen);
    rounded(dc, &Rect { left: m, top: v(18), right: m + v(38), bottom: v(56) },
        ACCENT, ACCENT, v(18));
    let old = SelectObject(dc, app.titlefont);
    SetBkMode(dc, 1);
    SetTextColor(dc, TEXT);
    let mut icon = Rect { left: m, top: v(16), right: m + v(38), bottom: v(56) };
    DrawTextW(dc, wide("↘").as_ptr(), 1, &mut icon, 0x20 | 0x4 | 1);
    SelectObject(dc, old);
    for y in FIELD_TOPS {
        rounded(dc, &Rect {
            left: m, top: v(y), right: pane.end,
            bottom: v(y + FIELD_HEIGHT),
        }, FIELD, BORDER, v(16));
    }
    if app.status_visible {
        rule(dc, m, v(456), client.right - m);
    }
    if app.progress_visible {
        let track = Rect {
            left: m, top: client.bottom - v(20),
            right: client.right - m, bottom: client.bottom - v(13),
        };
        rounded(dc, &track, TRACK, TRACK, v(7));
        let length = track.right - track.left;
        let progress = ((length as f32) * app.progress_display.clamp(0.0, 1.0)).round() as i32;
        if progress > 0 {
            rounded(dc, &Rect {
                right: (track.left + progress).min(track.right),
                ..track
            }, ACCENT, ACCENT, v(7));
        }
    }
}

unsafe fn draw_button(item: &DrawItem, app: &App) {
    let id = item.control_id;
    let browse = id == 102 || id == 104;
    let hovered = app.hover_button == Some(id);
    let help = id == 112;
    FillRect(item.dc, &item.rect,
        if browse { app.field_brush } else { app.bg_brush });
    let disabled = item.item_state & 0x4 != 0;
    let down = item.item_state & 0x1 != 0;
    let focused = item.item_state & 0x10 != 0;
    let check = matches!(id, 110 | 111 | 121);
    let primary = id == 106 && !app.busy;
    let foreground = if disabled { rgb(114, 111, 121) } else { TEXT };

    if help {
        let p = |n: i32| (n as f32 * app.scale).round() as i32;
        let mut circle = item.rect;
        circle.left += p(1);
        circle.top += p(1);
        circle.right -= p(1);
        circle.bottom -= p(1);
        rounded(item.dc, &circle,
            if hovered || focused { rgb(52, 46, 71) } else { BG },
            if hovered || focused { ACCENT } else { MUTED }, p(20));
        SetBkMode(item.dc, 1);
        SetTextColor(item.dc, if hovered || focused { TEXT } else { MUTED });
        let old = SelectObject(item.dc, app.font);
        let question = wide("?");
        let mut r = item.rect;
        DrawTextW(item.dc, question.as_ptr(), 1, &mut r, 0x20 | 0x4 | 0x1);
        SelectObject(item.dc, old);
        return;
    }

    if browse {
        let x = item.rect.left + (18.0 * app.scale).round() as i32;
        let y = (item.rect.top + item.rect.bottom) / 2;
        let z = app.scale;
        let p = |n: i32| (n as f32 * z).round() as i32;
        // Draw hover/focus surface FIRST: drawing it after the icon erased the icon.
        let fill = if disabled { FIELD } else if down {
            rgb(65, 58, 91)
        } else if hovered {
            rgb(55, 50, 73)
        } else {
            FIELD
        };
        let outline = if disabled { FIELD } else if focused {
            ACCENT
        } else if hovered {
            rgb(90, 78, 144)
        } else {
            FIELD
        };
        rounded(item.dc, &item.rect, fill, outline, p(10));
        let color = if disabled { rgb(113, 110, 122) } else if hovered || down {
            TEXT
        } else {
            MUTED
        };
        let pen = CreatePen(0, p(2).max(1), color);
        let previous = SelectObject(item.dc, pen);
        MoveToEx(item.dc, x - p(9), y - p(3), null_mut());
        LineTo(item.dc, x - p(9), y - p(6));
        LineTo(item.dc, x - p(2), y - p(6));
        LineTo(item.dc, x + p(1), y - p(3));
        LineTo(item.dc, x + p(9), y - p(3));
        LineTo(item.dc, x + p(9), y + p(7));
        LineTo(item.dc, x - p(9), y + p(7));
        LineTo(item.dc, x - p(9), y - p(3));
        SelectObject(item.dc, previous);
        DeleteObject(pen);
        SetBkMode(item.dc, 1);
        SetTextColor(item.dc, if disabled { MUTED } else { TEXT });
        let old = SelectObject(item.dc, app.font);
        let caption = wide("Обзор");
        let mut label_rect = item.rect;
        label_rect.left += p(33);
        DrawTextW(item.dc, caption.as_ptr(), (caption.len() - 1) as i32,
            &mut label_rect, 0x20 | 0x4 | 0x8000);
        SelectObject(item.dc, old);
        return;
    }

    if check {
        let side = (16.0 * app.scale).round() as i32;
        let left = item.rect.left + (2.0 * app.scale).round() as i32;
        let center = (item.rect.top + item.rect.bottom) / 2;
        let check_rect = Rect {
            left, top: center - side / 2,
            right: left + side, bottom: center + side / 2,
        };
        let checked = match id {
            110 => app.skip_missing, 111 => app.write_report, _ => app.update_existing,
        };
        rounded(item.dc, &check_rect,
            if checked { ACCENT } else { BG },
            if checked { ACCENT } else { MUTED },
            (5.0 * app.scale).round() as i32);
        if checked {
            SetBkMode(item.dc, 1);
            SetTextColor(item.dc, TEXT);
            let tick = wide("✓");
            let mut r = check_rect;
            DrawTextW(item.dc, tick.as_ptr(), (tick.len() - 1) as i32,
                &mut r, 0x1 | 0x4 | 0x20);
        }
        SetBkMode(item.dc, 1);
        SetTextColor(item.dc, if disabled { MUTED } else { TEXT });
        let old = SelectObject(item.dc, app.font);
        let label = wide(&get(item.hwnd));
        let mut r = item.rect;
        r.left += (27.0 * app.scale).round() as i32;
        DrawTextW(item.dc, label.as_ptr(), (label.len() - 1) as i32,
            &mut r, 0x20 | 0x4 | 0x8000);
        SelectObject(item.dc, old);
        return;
    }

    let (fill, stroke) = if primary && !disabled {
        (if down { rgb(100, 76, 207) } else if hovered {
            rgb(137, 111, 245)
        } else { ACCENT }, ACCENT)
    } else if id == 109 {
        (if hovered { rgb(55, 48, 79) } else { rgb(34, 31, 46) },
         if focused || hovered { ACCENT } else { BORDER })
    } else {
        (if down { FIELD } else if hovered { rgb(43, 40, 53) } else { BG },
         if focused { ACCENT } else if hovered { rgb(94, 81, 156) } else { BORDER })
    };
    let radius = (15.0 * app.scale).round() as i32;
    rounded(item.dc, &item.rect, if disabled { BG } else { fill },
        if disabled { BORDER } else { stroke }, radius);
    SetBkMode(item.dc, 1);
    SetTextColor(item.dc, foreground);
    let old = SelectObject(item.dc, app.font);
    let label = wide(&get(item.hwnd));
    let mut text_rect = item.rect;
    DrawTextW(item.dc, label.as_ptr(), (label.len() - 1) as i32,
        &mut text_rect, 0x20 | 0x4 | 0x8000 | 0x1);
    SelectObject(item.dc, old);
}

fn count_event(message: &str, prefix: &str) -> Option<(usize, usize)> {
    let counts = message.strip_prefix(prefix)?;
    let (done, total) = counts.split_once('/')?;
    let done = done.trim().parse().ok()?;
    let total = total.trim().parse().ok()?;
    Some((done, total))
}

enum Event {
    Message(String),
    Done(std::result::Result<Report, String>),
    Preview(std::result::Result<ExportPreview, String>),
}
struct App {
    hwnd: H,
    controls: Vec<H>,
    font: H,
    titlefont: H,
    bg_brush: H,
    field_brush: H,
    button_procs: [isize; 7],
    hover_button: Option<u32>,
    tooltip: H,
    help_text: Vec<u16>,
    status_visible: bool,
    skip_missing: bool,
    write_report: bool,
    update_existing: bool,
    committing: bool,
    options: ConversionOptions,
    open_ready: bool,
    rx: Option<Receiver<Event>>,
    stop: Arc<AtomicBool>,
    busy: bool,
    cancel_requested: bool,
    progress_visible: bool,
    progress_target: f32,
    progress_display: f32,
    last_output: PathBuf,
    scale: f32,
}
impl App {
    unsafe fn create(&mut self) {
        self.bg_brush = CreateSolidBrush(BG);
        self.field_brush = CreateSolidBrush(FIELD);
        self.font = CreateFontW(
            -(15.0 * self.scale) as i32, 0, 0, 0, 500,
            0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr()
        );
        self.titlefont = CreateFontW(
            -(23.0 * self.scale) as i32, 0, 0, 0, 600,
            0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr()
        );
        // Keep original control indices; append help control after checkboxes.
        let defs = [
            ("STATIC", "Перенос в Obsidian", 0u32, 0),
            ("STATIC", "Notion   /   Markdown и CSV", 2, 0),
            ("STATIC", "ZIP-экспорт Notion", 0, 0),
            ("EDIT", "", 0x80 | 0x10000, 101),
            ("BUTTON", "Выбрать ZIP", 0x10000, 102),
            ("STATIC", "Папка нового хранилища", 0, 0),
            ("EDIT", "", 0x80 | 0x10000, 103),
            ("BUTTON", "Выбрать папку", 0x10000, 104),
            ("STATIC", "Будет создана новая папка.", 0, 0),
            ("STATIC", "Для обратных ссылок включите в ZIP обе связанные страницы.", 0, 0),
            ("BUTTON", "Конвертировать", 0x10000, 106),
            ("BUTTON", "Создавать отчёт о переносе", 0x10000, 111),
            ("STATIC", "", 0, 0), // status is populated only during conversion
            ("STATIC", "", 0, 0), // no idle explanation in the footer
            ("BUTTON", "Открыть папку", 0x10000, 109),
            ("BUTTON", "Пропускать отсутствующие страницы", 0x10000, 110),
            ("BUTTON", "Справка по ZIP", 0x10000, 112),
            ("STATIC", "Профиль экспорта", 0, 0),
            ("COMBOBOX", "", 0x10000 | 0x00200000 | 0x3 | 0x10 | 0x200, 118),
            ("BUTTON", "Настроить…", 0x10000, 119),
            ("BUTTON", "Предпросмотр", 0x10000, 120),
            ("BUTTON", "Обновить существующее хранилище", 0x10000, 121),
        ];
        for (class, text, style, id) in defs {
            let style = if class == "BUTTON" { (style & !0x0f) | 0xB } else { style };
            let h = CreateWindowExW(
                0, wide(class).as_ptr(), wide(text).as_ptr(),
                0x40000000 | 0x10000000 | style,
                0, 0, 0, 0, self.hwnd, id,
                GetModuleHandleW(null()), null_mut()
            );
            SendMessageW(h, 0x30,
                if self.controls.is_empty() { self.titlefont as usize }
                else { self.font as usize }, 1);
            self.controls.push(h);
        }
        for label in ["Универсальный", "База знаний", "Пользовательский"] {
            SendMessageW(self.controls[18], 0x0143, 0, wide(label).as_ptr() as isize);
        }
        SendMessageW(self.controls[18], 0x014E, 1, 0);
        apply_dark_combo(self.controls[18]);
        let default = std::env::var_os("USERPROFILE")
            .map(PathBuf::from).unwrap_or(PathBuf::from("."))
            .join("Documents").join("Notion_Obsidian");
        set(self.controls[6], &fresh_path(default).to_string_lossy());
        // EM_SETCUEBANNER: a visible hint when the ZIP path is empty.
        SendMessageW(self.controls[3], 0x1501, 0,
            wide("Нажмите «Обзор» или перетащите ZIP").as_ptr() as isize);
        ShowWindow(self.controls[12], 0);
        ShowWindow(self.controls[13], 0);
        ShowWindow(self.controls[14], 0);
        for i in [3usize, 6] {
            // EM_SETMARGINS is horizontal only. Vertical alignment comes from
            // centering a single-line EDIT in the larger painted field.
            let margin = (8.0 * self.scale).round() as usize;
            SendMessageW(self.controls[i], 0x00D3, 3,
                ((margin << 16) | margin) as isize);
            SetWindowTheme(self.controls[i], wide("DarkMode_Explorer").as_ptr(), null());
        }
        // Native Windows tooltip: TTF_SUBCLASS handles mouse hover on the help button.
        self.tooltip = CreateWindowExW(
            0x00000008, wide("tooltips_class32").as_ptr(), null(),
            0x80000000 | 0x1 | 0x2, 0, 0, 0, 0,
            self.hwnd, 0, GetModuleHandleW(null()), null_mut(),
        );
        if self.tooltip != 0 {
            let mut info = ToolInfo {
                size: std::mem::size_of::<ToolInfo>() as u32,
                flags: 0x1 | 0x10, // TTF_IDISHWND | TTF_SUBCLASS
                owner: self.hwnd,
                id: self.controls[16] as usize,
                rect: Rect { left: 0, top: 0, right: 0, bottom: 0 },
                instance: 0,
                text: self.help_text.as_mut_ptr(),
                param: 0,
                reserved: null_mut(),
            };
            SendMessageW(self.tooltip, 0x0432, 0, &mut info as *mut ToolInfo as isize); // TTM_ADDTOOLW
            SendMessageW(self.tooltip, 0x0418, 0, (360.0 * self.scale) as isize); // TTM_SETMAXTIPWIDTH
        }
        // Hover feedback and a pointing-hand cursor for action and help buttons.
        for (slot, index) in [4usize, 7, 10, 14, 16, 19, 20].iter().enumerate() {
            self.button_procs[slot] =
                SetWindowLongPtrW(self.controls[*index], -4, button_proc as *const () as isize);
        }
        DragAcceptFiles(self.hwnd, 1);
        SetTimer(self.hwnd, 1, 33, 0);
        self.layout();
    }

    unsafe fn layout(&self) {
        let mut client = Rect { left: 0, top: 0, right: 0, bottom: 0 };
        GetClientRect(self.hwnd, &mut client);
        let w = client.right;
        let v = |n: i32| (n as f32 * self.scale).round() as i32;
        let m = v(26);
        let roww = w - 2 * m;
        let browse_w = v(88);
        let pane = Columns::new(w, self.scale);
        let left = pane.end - m;
        let right = pane.options;
        let browse_x = pane.end - browse_w - v(6);
        let edit_x = m + v(6);
        let edit_w = (browse_x - v(12) - edit_x).max(v(180));
        let status_w = (roww - v(188)).max(v(280));
        let field_h = v(FIELD_HEIGHT);
        let edit_h = v(EDIT_HEIGHT);
        let browse_h = v(BROWSE_HEIGHT);
        let zip_top = v(FIELD_TOPS[0]);
        let output_top = v(FIELD_TOPS[1]);
        // Both controls share the same field center at every display scale.
        let centered_y = |top: i32, child_height: i32| {
            top + (field_h - child_height) / 2
        };
        let rows = [
            (m + v(52), v(19), roww - v(308), v(36)),
            (w - m - v(246), v(26), v(246), v(24)),
            (m, v(96), v(152), v(24)),
            (edit_x, centered_y(zip_top, edit_h), edit_w, edit_h),
            (browse_x, centered_y(zip_top, browse_h), browse_w, browse_h),
            (m, v(192), left, v(24)),
            (edit_x, centered_y(output_top, edit_h), edit_w, edit_h),
            (browse_x, centered_y(output_top, browse_h), browse_w, browse_h),
            (m, v(310), left, v(40)),
            (right, v(278), pane.width, v(68)),
            (w - m - v(216), v(380), v(216), v(46)),
            (right, v(218), pane.width, v(34)),
            (m, v(473), status_w, v(24)),
            (m, v(501), status_w, v(42)),
            (w - m - v(173), v(478), v(173), v(38)),
            (right, v(178), pane.width, v(34)),
            (m + v(154), v(95), v(22), v(22)),
            (right, v(96), pane.width, v(24)),
            (right, v(131), pane.width - v(128), v(215)),
            (w - m - v(118), v(131), v(118), v(32)),
            (w - m - v(390), v(380), v(160), v(46)),
            (m, v(275), left, v(32)),
        ];
        for (i, (x, y, width, height)) in rows.iter().enumerate() {
            if *width > 0 {
                MoveWindow(self.controls[i], *x, *y, *width, *height, 1);
            }
        }
        InvalidateRect(self.hwnd, null(), 0);
    }

    // Keep the initial window compact; reveal a dedicated status section
    // only during processing and after completion (or an error).
    unsafe fn set_status_visible(&mut self, visible: bool) {
        if self.status_visible == visible { return; }
        self.status_visible = visible;
        ShowWindow(self.controls[12], visible as i32);
        ShowWindow(self.controls[13], visible as i32);
        if !visible {
            self.progress_visible = false;
            self.progress_target = 0.0;
            self.progress_display = 0.0;
            self.open_ready = false;
            ShowWindow(self.controls[14], 0);
        }
        let mut bounds = Rect { left: 0, top: 0, right: 0, bottom: 0 };
        GetWindowRect(self.hwnd, &mut bounds);
        let height = if visible { STATUS_WINDOW_HEIGHT } else { IDLE_WINDOW_HEIGHT };
        SetWindowPos(self.hwnd, 0, 0, 0, bounds.right - bounds.left,
            (height as f32 * self.scale).round() as i32,
            0x0002 | 0x0004 | 0x0010); // SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE
        InvalidateRect(self.hwnd, null(), 0);
    }

    unsafe fn invalidate_progress(&self) {
        let mut client = Rect { left: 0, top: 0, right: 0, bottom: 0 };
        GetClientRect(self.hwnd, &mut client);
        let v = |n: i32| (n as f32 * self.scale).round() as i32;
        let track = Rect {
            left: v(10), top: client.bottom - v(23),
            right: client.right - v(10), bottom: client.bottom - v(10),
        };
        // Only redraw the progress strip: painting the whole window on every
        // animation tick used to cover child controls and cause visible flashes.
        InvalidateRect(self.hwnd, &track, 0);
    }

    unsafe fn set_busy(&mut self, busy: bool) {
        self.busy = busy;
        self.hover_button = None;
        for i in [4usize, 7, 10, 14, 19, 20] {
            InvalidateRect(self.controls[i], null(), 0);
        }
        for i in [3, 4, 6, 7, 11, 15, 18, 19, 20, 21] {
            EnableWindow(self.controls[i], (!busy) as i32);
        }
        self.cancel_requested = false;
        self.committing = false;
        EnableWindow(self.controls[10], 1);
        set(self.controls[10], if busy { "Отменить" } else if self.update_existing { "Обновить хранилище" } else { "Конвертировать" });
        InvalidateRect(self.controls[10], null(), 1);
    }

    unsafe fn start(&mut self) {
        if self.busy { return; }
        let archive = PathBuf::from(get(self.controls[3]).trim());
        let output = PathBuf::from(get(self.controls[6]).trim());
        let skip_missing = self.skip_missing;
        let write_report = self.write_report;
        let options = self.options.clone();
        let update_existing = self.update_existing;
        if !archive.is_file() {
            dialog(self.hwnd, "Выберите существующий ZIP-файл.");
            return;
        }
        if update_existing {
            if get(self.controls[6]).trim().is_empty() || !output.is_dir() {
                dialog(self.hwnd, "Выберите папку существующего хранилища.");
                return;
            }
            let message = format!(
                "Обновить хранилище?\n\n{}\n\nЗаметки, базы и вложения, которых нет в новом ZIP, будут убраны из хранилища. Закройте Obsidian и приостановите синхронизацию до завершения обновления.\n\nНастройки Obsidian и служебные файлы синхронизации сохранятся. Прежние версии заменённых и убранных файлов останутся в резервной папке рядом.",
                output.display()
            );
            // MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2: the safe default is No.
            if MessageBoxW(self.hwnd, wide(&message).as_ptr(),
                wide("Обновление существующего хранилища").as_ptr(), 0x134) != 6 {
                return;
            }
        } else if get(self.controls[6]).trim().is_empty() || output.exists() {
            dialog(self.hwnd,
                "Укажите новую папку, которой ещё нет. Существующие файлы не перезаписываются.");
            return;
        }
        self.open_ready = false;
        self.set_status_visible(true);
        self.progress_visible = true;
        self.progress_target = 0.0;
        self.progress_display = 0.0;
        ShowWindow(self.controls[14], 0);
        set(self.controls[12], "Подготавливаем конвертацию…");
        set(self.controls[13], "Проверяем исходные файлы");
        self.set_busy(true);
        self.last_output = output.clone();
        self.stop = Arc::new(AtomicBool::new(false));
        let stop = self.stop.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        thread::spawn(move || {
            let progress = tx.clone();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let c = Converter::new(
                    move |s| { let _ = progress.send(Event::Message(s.into())); }, stop,
                ).skip_missing_pages(skip_missing).write_report(write_report).options(options);
                if update_existing { c.update_existing(&archive, &output) } else { c.run(&archive, &output) }
            })).unwrap_or_else(|_|
                Err(if update_existing {
                    "Внутренняя ошибка. Перед возобновлением синхронизации проверьте хранилище и резервную папку рядом.".into()
                } else {
                    "Внутренняя ошибка. Итоговая папка не опубликована.".into()
                }));
            let _ = tx.send(Event::Done(result));
        });
        InvalidateRect(self.hwnd, null(), 0);
    }

    unsafe fn preview(&mut self) {
        if self.busy { return; }
        let archive = PathBuf::from(get(self.controls[3]).trim());
        if !archive.is_file() {
            dialog(self.hwnd, "Выберите ZIP-файл для предпросмотра.");
            return;
        }
        let options = self.options.clone();
        let skip_missing = self.skip_missing;
        self.set_status_visible(true);
        self.progress_visible = false;
        self.open_ready = false;
        ShowWindow(self.controls[14], 0);
        set(self.controls[12], "Анализ структуры ZIP…");
        set(self.controls[13], "Хранилище не создаётся");
        self.set_busy(true);
        self.stop = Arc::new(AtomicBool::new(false));
        let stop = self.stop.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                Converter::new(|_| {}, stop)
                    .options(options).skip_missing_pages(skip_missing).preview(&archive)
            })).unwrap_or_else(|_| Err("Не удалось построить предпросмотр.".into()));
            let _ = tx.send(Event::Preview(result));
        });
    }

    unsafe fn on_message(&mut self, s: &str) {
        if s == "Применяем обновление…" {
            self.committing = true;
            EnableWindow(self.controls[10], 0);
            set(self.controls[10], "Обновляем…");
            set(self.controls[12], "Применяем обновление");
            set(self.controls[13], "Сохраняем предыдущие файлы");
            return;
        }
        if self.cancel_requested { return; }
        if let Some((done, total)) = count_event(s, "Сопоставлено баз: ") {
            let fraction = if total == 0 { 1.0 } else { (done as f32 / total as f32).min(1.0) };
            self.progress_target = 0.18 + 0.09 * fraction;
            set(self.controls[12], "Сопоставляем таблицы");
            set(self.controls[13], &format!("{done} из {total} баз"));
        } else if let Some((done, total)) = count_event(s, "Обработано страниц: ") {
            let fraction = if total == 0 { 1.0 } else { (done as f32 / total as f32).min(1.0) };
            self.progress_target = 0.28 + 0.54 * fraction;
            set(self.controls[12], "Переносим страницы");
            set(self.controls[13], &format!("{done} из {total} страниц"));
        } else if let Some((done, total)) = count_event(s, "Сохранено файлов: ") {
            let fraction = if total == 0 { 1.0 } else { (done as f32 / total as f32).min(1.0) };
            self.progress_target = 0.90 + 0.09 * fraction;
            set(self.controls[12], "Сохраняем хранилище");
            set(self.controls[13], &format!("{done} из {total} файлов"));
        } else if s.starts_with("Чтение ZIP") {
            self.progress_target = 0.06;
            set(self.controls[12], "Читаем архив");
            set(self.controls[13], "Проверяем ZIP и вложения");
        } else if s.starts_with("Сопоставление CSV") {
            self.progress_target = 0.18;
            set(self.controls[12], "Сопоставляем таблицы");
            set(self.controls[13], "Находим записи и базы данных");
        } else if s.starts_with("Преобразование страниц") {
            self.progress_target = 0.28;
            set(self.controls[12], "Переносим страницы");
            set(self.controls[13], "Обрабатываем Markdown и ссылки");
        } else if s.starts_with("Проверка ссылок") {
            self.progress_target = 0.84;
            set(self.controls[12], "Проверяем ссылки и вложения");
            set(self.controls[13], "Сверяем структуру и контрольные суммы");
        } else if s.starts_with("Сохранение хранилища") {
            self.progress_target = 0.90;
            set(self.controls[12], "Сохраняем хранилище");
            set(self.controls[13], "Записываем готовые файлы");
        } else if s.starts_with("Готово.") {
            self.progress_target = 0.99;
            set(self.controls[12], "Завершаем перенос…");
        }
    }

    unsafe fn poll(&mut self) {
        let events = self.rx.as_ref()
            .map(|r| r.try_iter().collect::<Vec<_>>()).unwrap_or_default();
        for event in events {
            match event {
                Event::Message(s) => self.on_message(&s),
                Event::Preview(result) => {
                    let cancelled = self.cancel_requested;
                    self.set_busy(false);
                    self.rx = None;
                    match result {
                        Ok(preview) if !cancelled => {
                            set(self.controls[12], "Предпросмотр готов");
                            set(self.controls[13], &format!(
                                "{} страниц · {} баз · {} вложений", preview.pages, preview.databases, preview.attachments
                            ));
                            let mut explanation = format!(
                                "Предварительная структура (без записи файлов)\n\nСтраниц: {}\nБаз данных: {}\nЗаписей: {}\nВложений: {}\nФайлов в дереве: {}\nПредупреждений: {}\n\nПервые пути:\n",
                                preview.pages, preview.databases, preview.records, preview.attachments,
                                preview.total_paths, preview.warnings.len());
                            for path in preview.paths.iter().take(32) {
                                explanation.push_str(path);
                                explanation.push('\n');
                            }
                            MessageBoxW(self.hwnd, wide(&explanation).as_ptr(),
                                wide("Предпросмотр экспорта").as_ptr(), 0x40);
                        }
                        Ok(_) => {
                            set(self.controls[12], "Анализ отменён");
                            set(self.controls[13], "Хранилище не создавалось");
                        }
                        Err(error) => {
                            set(self.controls[12], "Не удалось проверить структуру");
                            set(self.controls[13], "Хранилище не создавалось");
                            if !cancelled { dialog(self.hwnd, &error); }
                        }
                    }
                }
                Event::Done(result) => {
                    let cancelled = self.cancel_requested;
                    self.set_busy(false);
                    self.rx = None;
                    match result {
                        Ok(r) if !cancelled => {
                            self.progress_visible = true;
                            self.progress_target = 1.0;
                            self.progress_display = 1.0;
                            set(self.controls[12], if self.update_existing { "Хранилище обновлено" } else { "Хранилище готово" });
                            let pages = r.stats.get("source_pages").copied().unwrap_or(0);
                            let dbs = r.stats.get("source_databases").copied().unwrap_or(0);
                            let rows = r.stats.get("source_rows").copied().unwrap_or(0);
                            let warnings = r.warnings.len();
                            let links = r.stats.get("backlinks").copied().unwrap_or(0);
                            set(self.controls[13], &format!(
                                "{pages} страниц · {dbs} баз · {rows} записей · обратных связей {links} · предупреждений {warnings}"));
                            self.open_ready = true;
                            ShowWindow(self.controls[14], 1);
                            EnableWindow(self.controls[14], 1);
                            if let Some(backup) = &r.backup_folder {
                                let message = format!("Предыдущие файлы сохранены в:\n{}\n\nТеперь можно возобновить синхронизацию.", backup.display());
                                MessageBoxW(self.hwnd, wide(&message).as_ptr(),
                                    wide("Хранилище обновлено").as_ptr(), 0x40);
                            }
                        }
                        Ok(_) => {
                            // A cancellation after publication cannot remove a completed Vault.
                            // Report actual success rather than pretending it was rolled back.
                            self.progress_target = 1.0;
                            self.progress_display = 1.0;
                            self.open_ready = true;
                            set(self.controls[12], "Хранилище готово");
                            set(self.controls[13], "Операция завершилась до обработки запроса отмены");
                            ShowWindow(self.controls[14], 1);
                        }
                        Err(e) => {
                            self.progress_visible = false;
                            self.progress_target = 0.0;
                            self.progress_display = 0.0;
                            if e.contains("отменено") || (cancelled && !self.update_existing) {
                                set(self.controls[12], "Операция отменена");
                                set(self.controls[13], if self.update_existing { "Хранилище не изменено" } else { "Итоговая папка не создана" });
                            } else {
                                set(self.controls[12], "Ошибка конвертации");
                                set(self.controls[13], "Подробности в сообщении об ошибке");
                                dialog(self.hwnd, &e);
                            }
                        }
                    }
                    InvalidateRect(self.hwnd, null(), 0);
                }
            }
        }
    }

    unsafe fn tick(&mut self) {
        self.poll();
        let delta = self.progress_target - self.progress_display;
        if self.progress_visible && delta.abs() > 0.001 {
            self.progress_display += delta * 0.22;
            if (self.progress_target - self.progress_display).abs() < 0.002 {
                self.progress_display = self.progress_target;
            }
            self.invalidate_progress();
        }
    }

    unsafe fn choose_zip(&self) {
        let mut file = vec![0u16; 32768];
        let filter = wide("Notion ZIP (*.zip)\0*.zip\0Все файлы\0*.*\0");
        let title = wide("Выберите экспорт Notion (Markdown & CSV)");
        let mut of: OpenFile = std::mem::zeroed();
        of.size = std::mem::size_of::<OpenFile>() as u32;
        of.owner = self.hwnd;
        of.file = file.as_mut_ptr();
        of.max_file = file.len() as u32;
        of.filter = filter.as_ptr();
        of.title = title.as_ptr();
        of.flags = 0x1000 | 0x800 | 0x80000;
        of.filter_index = 1;
        if GetOpenFileNameW(&mut of) != 0 {
            let end = file.iter().position(|&x| x == 0).unwrap();
            set(self.controls[3], &String::from_utf16_lossy(&file[..end]));
            // EN_CHANGE resets any previous conversion result and collapses status.
        }
        SetFocus(self.hwnd);
    }
    unsafe fn choose_output(&self) {
        // The legacy SHBrowseForFolder tree did not behave like File Explorer.
        // IFileDialog with FOS_PICKFOLDERS uses the current Windows Explorer UI.
        let mut object: *mut c_void = null_mut();
        if CoCreateInstance(&CLSID_FILE_OPEN_DIALOG, null_mut(), 1,
            &IID_IFILE_DIALOG, &mut object) < 0 || object.is_null()
        {
            dialog(self.hwnd, "Не удалось открыть системный выбор папки.");
            return;
        }
        let picker = object as *mut FileDialog;
        let methods = &*(*picker).vtable;
        let mut options = 0u32;
        // FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST
        if (methods.get_options)(picker, &mut options) < 0 ||
            (methods.set_options)(picker, options | 0x20 | 0x40 | 0x800) < 0
        {
            dialog(self.hwnd, "Не удалось настроить выбор папки.");
        } else {
            let title = if self.update_existing { "Выберите существующее хранилище" } else { "Выберите папку для нового хранилища" };
            (methods.set_title)(picker, wide(title).as_ptr());
            (methods.set_ok_button_label)(picker, wide("Выбрать").as_ptr());
            if (methods.show)(picker, self.hwnd) >= 0 {
                let mut item: *mut ShellItem = null_mut();
                if (methods.get_result)(picker, &mut item) >= 0 && !item.is_null() {
                    let item_methods = &*(*item).vtable;
                    let mut path: *mut u16 = null_mut();
                    // SIGDN_FILESYSPATH: produce a real file-system path.
                    if (item_methods.get_display_name)(item, 0x80058000, &mut path) >= 0
                        && !path.is_null()
                    {
                        let mut len = 0;
                        while len < 32768 && *path.add(len) != 0 { len += 1; }
                        let folder = PathBuf::from(String::from_utf16_lossy(
                            std::slice::from_raw_parts(path, len),
                        ));
                        let target = if self.update_existing { folder } else { fresh_path(folder.join("Notion_Obsidian")) };
                        set(self.controls[6], &target.to_string_lossy());
                        // EN_CHANGE clears any stale completion status.
                        CoTaskMemFree(path as *mut c_void);
                    }
                    (item_methods.release)(item);
                }
            }
        }
        (methods.release)(picker);
        SetFocus(self.hwnd);
    }
}
fn fresh_path(path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let parent = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    for i in 2.. {
        let next = parent.join(format!("{name}_{i}"));
        if !next.exists() {
            return next;
        }
    }
    unreachable!()
}
// Subclass action buttons only; keep edit fields and the checkbox native.
unsafe extern "system" fn button_proc(hwnd: H, msg: u32, w: usize, l: isize) -> isize {
    let parent = GetParent(hwnd);
    let ptr = GetWindowLongPtrW(parent, -21) as *mut App;
    if ptr.is_null() { return DefWindowProcW(hwnd, msg, w, l); }
    let app = &mut *ptr;
    let (slot, id) = if hwnd == app.controls[4] { (0, 102) }
        else if hwnd == app.controls[7] { (1, 104) }
        else if hwnd == app.controls[10] { (2, 106) }
        else if hwnd == app.controls[14] { (3, 109) }
        else if hwnd == app.controls[16] { (4, 112) }
        else if hwnd == app.controls[19] { (5, 119) }
        else if hwnd == app.controls[20] { (6, 120) }
        else { return DefWindowProcW(hwnd, msg, w, l); };
    match msg {
        0x0200 if IsWindowEnabled(hwnd) != 0 => { // WM_MOUSEMOVE
            if app.hover_button != Some(id) {
                app.hover_button = Some(id);
                let mut track = TrackMouse {
                    size: std::mem::size_of::<TrackMouse>() as u32,
                    flags: 0x2, // TME_LEAVE
                    hwnd,
                    hover_time: 0,
                };
                TrackMouseEvent(&mut track);
                InvalidateRect(hwnd, null(), 0);
            }
        }
        0x02A3 => { // WM_MOUSELEAVE
            if app.hover_button == Some(id) {
                app.hover_button = None;
                InvalidateRect(hwnd, null(), 0);
            }
        }
        0x0020 if IsWindowEnabled(hwnd) != 0 => { // WM_SETCURSOR
            SetCursor(LoadCursorW(0, 32649usize as *const u16)); // IDC_HAND
            return 1;
        }
        _ => {}
    }
    let previous = app.button_procs[slot];
    if previous == 0 { DefWindowProcW(hwnd, msg, w, l) }
    else { CallWindowProcW(previous, hwnd, msg, w, l) }
}

unsafe extern "system" fn procedure(hwnd: H, msg: u32, w: usize, l: isize) -> isize {
    if msg == 1 {
        let ptr = *(l as *const *mut App);
        SetWindowLongPtrW(hwnd, -21, ptr as isize);
        (*ptr).hwnd = hwnd;
        (*ptr).create();
        return 0;
    }
    let ptr = GetWindowLongPtrW(hwnd, -21) as *mut App;
    if ptr.is_null() { return DefWindowProcW(hwnd, msg, w, l); }
    let app = &mut *ptr;
    match msg {
        0x14 => 1, // WM_ERASEBKGND: WM_PAINT handles all drawing without flicker
        0x0F => { // WM_PAINT
            let mut paint: Paint = std::mem::zeroed();
            let screen = BeginPaint(hwnd, &mut paint);
            if screen != 0 {
                let mut client = Rect { left: 0, top: 0, right: 0, bottom: 0 };
                GetClientRect(hwnd, &mut client);
                if client.right > 0 && client.bottom > 0 {
                    let memory = CreateCompatibleDC(screen);
                    let bitmap = CreateCompatibleBitmap(screen, client.right, client.bottom);
                    if memory != 0 && bitmap != 0 {
                        let previous = SelectObject(memory, bitmap);
                        background(hwnd, memory, app);
                        BitBlt(screen, 0, 0, client.right, client.bottom, memory, 0, 0, 0x00CC0020);
                        SelectObject(memory, previous);
                    }
                    if bitmap != 0 { DeleteObject(bitmap); }
                    if memory != 0 { DeleteDC(memory); }
                }
                EndPaint(hwnd, &paint);
            }
            0
        }
        0x133 | 0x134 | 0x138 => { // WM_CTLCOLOREDIT / WM_CTLCOLORLISTBOX / WM_CTLCOLORSTATIC
            let dc = w as H;
            let index = app.controls.iter().position(|&h| h == l as H);
            let list = msg == 0x134;
            let combo_part = l != 0 && app.controls.get(18)
                .is_some_and(|&combo| is_combo_descendant(l as H, combo));
            let edit = index == Some(3) || index == Some(6) || combo_part;
            SetBkColor(dc, if edit || list { FIELD } else { BG });
            SetBkMode(dc, if edit { 2 } else { 1 });
            SetTextColor(dc, if index == Some(8) && app.update_existing { rgb(255, 195, 115) } else if edit || list || matches!(index, Some(0 | 2 | 5 | 12 | 17)) { TEXT } else { MUTED });
            if edit || list { app.field_brush } else { app.bg_brush }
        }
        0x2b => { // WM_DRAWITEM
            if l != 0 {
                let item = &*(l as *const DrawItem);
                if item.control_type == 4 {
                    draw_button(item, app);
                    return 1;
                }
                // ODT_COMBOBOX=3 (ODT_LISTBOX=2); the old value made every item blank.
                if item.control_type == 3 && item.control_id == 118 {
                    draw_combo_item(item, app.font, app.scale);
                    return 1;
                }
            }
            DefWindowProcW(hwnd, msg, w, l)
        }
        0x2c => { // WM_MEASUREITEM
            if l != 0 {
                let measure = &mut *(l as *mut MeasureItem);
                if measure.control_type == 3 && measure.control_id == 118 {
                    measure.item_height = (28.0 * app.scale).round() as u32;
                    return 1;
                }
            }
            DefWindowProcW(hwnd, msg, w, l)
        }
        0x24 => { // WM_GETMINMAXINFO
            let points = l as *mut Point;
            (*points.add(3)).x = (810.0 * app.scale).round() as i32;
            let min_height = if app.status_visible { 610.0 } else { 510.0 };
            (*points.add(3)).y = (min_height * app.scale).round() as i32;
            0
        }
        5 => { // WM_SIZE
            if !app.controls.is_empty() { app.layout(); }
            0
        }
        0x111 => { // WM_COMMAND
            // EN_CHANGE on a path field invalidates any previous conversion summary.
            if ((w & 0xffff) == 101 || (w & 0xffff) == 103)
                && ((w >> 16) & 0xffff) == 0x0300 && !app.busy {
                app.set_status_visible(false);
            }
            match w & 0xffff {
                102 => if !app.busy { app.choose_zip() },
                104 => if !app.busy { app.choose_output() },
                112 => dialog(hwnd, ZIP_HELP),
                118 if !app.busy && ((w >> 16) & 0xffff) == 1 => {
                    let choice = SendMessageW(app.controls[18], 0x0147, 0, 0);
                    match choice {
                        0 => app.options = ConversionOptions::universal(),
                        1 => app.options = ConversionOptions::knowledge(),
                        _ => {}
                    }
                    app.set_status_visible(false);
                },
                119 if !app.busy => {
                    if let Some(options) = settings::show(hwnd, &app.options, app.scale) {
                        app.options = options;
                        SendMessageW(app.controls[18], 0x014E, 2, 0);
                        app.set_status_visible(false);
                    }
                },
                120 if !app.busy => app.preview(),
                106 => {
                    if app.busy {
                        if !app.cancel_requested && !app.committing {
                            app.cancel_requested = true;
                            app.stop.store(true, Ordering::Relaxed);
                            set(app.controls[10], "Отменяем…");
                            EnableWindow(app.controls[10], 0);
                            set(app.controls[12], "Отменяем операцию…");
                            set(app.controls[13], "Очищаем временные файлы");
                        }
                    } else {
                        app.start();
                    }
                }
                121 if !app.busy => {
                    app.update_existing = !app.update_existing;
                    set(app.controls[8], if app.update_existing {
                        "Файлы заменятся. Резервная копия сохранится рядом."
                    } else { "Будет создана новая папка." });
                    set(app.controls[5], if app.update_existing { "Папка существующего хранилища" } else { "Папка нового хранилища" });
                    set(app.controls[10], if app.update_existing { "Обновить хранилище" } else { "Конвертировать" });
                    InvalidateRect(app.controls[21], null(), 1);
                    InvalidateRect(app.controls[10], null(), 1);
                    app.set_status_visible(false);
                }
                110 if !app.busy => {
                    app.skip_missing = !app.skip_missing;
                    InvalidateRect(app.controls[15], null(), 1);
                }
                111 if !app.busy => {
                    app.write_report = !app.write_report;
                    InvalidateRect(app.controls[11], null(), 1);
                }
                109 if app.open_ready => {
                    ShellExecuteW(
                        hwnd, wide("open").as_ptr(),
                        wide(&app.last_output.to_string_lossy()).as_ptr(),
                        null(), null(), 1,
                    );
                }
                _ => {}
            }
            0
        }
        0x113 => { app.tick(); 0 } // WM_TIMER
        0x233 => { // WM_DROPFILES
            if !app.busy {
                let mut buf = vec![0u16; 32768];
                let len = DragQueryFileW(w as H, 0, buf.as_mut_ptr(), buf.len() as u32);
                if len > 0 {
                    set(app.controls[3], &String::from_utf16_lossy(&buf[..len as usize]));
                }
            }
            DragFinish(w as H);
            0
        }
        0x10 => { // WM_CLOSE
            if app.committing {
                0
            } else if app.busy {
                app.stop.store(true, Ordering::Relaxed);
                app.cancel_requested = true;
                set(app.controls[10], "Отменяем…");
                EnableWindow(app.controls[10], 0);
                set(app.controls[12], "Отменяем операцию…");
                set(app.controls[13], "Дождитесь завершения отмены");
                0
            } else {
                DefWindowProcW(hwnd, msg, w, l)
            }
        }
        2 => {
            KillTimer(hwnd, 1);
            if app.tooltip != 0 { DestroyWindow(app.tooltip); }
            DeleteObject(app.font);
            DeleteObject(app.titlefont);
            for brush in [app.bg_brush, app.field_brush] { DeleteObject(brush); }
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}
pub fn launch(archive: Option<PathBuf>) {
    unsafe {
        SetProcessDPIAware();
        InitCommonControls();
        let scale = GetDpiForSystem() as f32 / 96.0;
        CoInitializeEx(null_mut(), 2);
        let instance = GetModuleHandleW(null());
        let name = wide("NotionObsidianRustWindow");
        let cls = Class {
            size: std::mem::size_of::<Class>() as u32,
            style: 3,
            proc: Some(procedure),
            cls: 0,
            win: 0,
            instance,
            icon: LoadIconW(instance, 1usize as *const u16),
            cursor: LoadCursorW(0, 32512usize as *const u16),
            brush: 0,
            menu: null(),
            name: name.as_ptr(),
            small_icon: LoadIconW(instance, 1usize as *const u16),
        };
        RegisterClassExW(&cls);
        let app = Box::new(App {
            hwnd: 0,
            controls: vec![],
            font: 0,
            titlefont: 0,
            bg_brush: 0,
            field_brush: 0,
            button_procs: [0; 7],
            hover_button: None,
            tooltip: 0,
            help_text: wide(ZIP_HELP),
            status_visible: false,
            skip_missing: true,
            write_report: false,
            update_existing: false,
            committing: false,
            options: ConversionOptions::knowledge(),
            open_ready: false,
            rx: None,
            stop: Arc::new(AtomicBool::new(false)),
            busy: false,
            cancel_requested: false,
            progress_visible: false,
            progress_target: 0.0,
            progress_display: 0.0,
            last_output: PathBuf::new(),
            scale,
        });
        let ptr = Box::into_raw(app);
        let width = (904.0 * scale) as i32;
        let height = (IDLE_WINDOW_HEIGHT as f32 * scale) as i32;
        let x = ((GetSystemMetrics(0) - width) / 2).max(0);
        let y = ((GetSystemMetrics(1) - height) / 2).max(0);
        let hwnd = CreateWindowExW(
            0,
            name.as_ptr(),
            wide("Notion → Obsidian").as_ptr(),
            0x00cf0000 | 0x02000000, // WS_CLIPCHILDREN: do not paint over controls
            x,
            y,
            width,
            height,
            0,
            0,
            instance,
            ptr as *mut c_void,
        );
        if hwnd == 0 {
            dialog(0, "Не удалось создать окно приложения.");
            drop(Box::from_raw(ptr));
            CoUninitialize();
            return;
        }
        // Windows 10 1809+ / 11: opt into a dark native titlebar, if supported.
        let dark = 1i32;
        if DwmSetWindowAttribute(hwnd, 20, &dark, 4) != 0 {
            DwmSetWindowAttribute(hwnd, 19, &dark, 4);
        }
        if let Some(archive) = archive {
            set((&(*ptr).controls)[3], &archive.to_string_lossy());
        }
        ShowWindow(hwnd, 1);
        UpdateWindow(hwnd);
        let mut msg: Msg = std::mem::zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            if IsDialogMessageW(hwnd, &mut msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        drop(Box::from_raw(ptr));
        CoUninitialize();
    }
}

// ABI sizes are checked against the Windows x64 SDK structures.
const _: [(); 80] = [(); std::mem::size_of::<Class>()];
const _: [(); 48] = [(); std::mem::size_of::<Msg>()];
const _: [(); 152] = [(); std::mem::size_of::<OpenFile>()];
const _: [(); 16] = [(); std::mem::size_of::<Guid>()];
const _: [(); 64] = [(); std::mem::size_of::<DrawItem>()];
const _: [(); 72] = [(); std::mem::size_of::<ToolInfo>()];
