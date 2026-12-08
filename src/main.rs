//! THE SCRIBE // AUTONOMOUS DOCUMENT ENGINE & SOVEREIGN SCRIPTORIUM
//! Centennial Standard 2098 | ENMEICORP Doneware Invariance
//!
//! Master Single-Window Application Lifecycle:
//! - Windows: Borderless maximized via WS_OVERLAPPEDWINDOW + WM_NCCALCSIZE work-area clamp,
//!   GWLP_USERDATA RefCell ownership (zero static mut), modal-safe comdlg32 FFI,
//!   0% idle CPU via caret-aligned SetTimer + WaitMessage, CLI file association args.
//! - Linux (x86_64 / aarch64 / riscv64gc musl): Pure-Rust X11 wire-protocol runner via x11rb
//!   over UNIX socket (zero C/Xlib .so dependencies, zero-copy little-endian blit).
//! - Frame Pacer: High-precision hybrid sleep-spin pacer locked to 120.00 FPS (8,333 us).

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::time::{Duration, Instant};

const TARGET_FRAME_DURATION: Duration = Duration::from_micros(8_333);

#[inline]
fn pace_frame(frame_start: Instant) {
    let elapsed = frame_start.elapsed();
    if elapsed < TARGET_FRAME_DURATION {
        let remaining = TARGET_FRAME_DURATION - elapsed;
        if remaining > Duration::from_micros(1_500) {
            std::thread::sleep(remaining - Duration::from_micros(1_200));
        }
        while frame_start.elapsed() < TARGET_FRAME_DURATION {
            std::hint::spin_loop();
        }
    }
}

#[cfg(windows)]
mod runner {
    use super::pace_frame;
    use std::cell::RefCell;
    use std::ffi::{OsString, c_void};
    use std::os::windows::ffi::OsStringExt;
    use std::path::{Path, PathBuf};
    use std::ptr::null_mut;
    use std::time::{Duration, Instant};
    use the_scribe::nodes::codec;
    use the_scribe::nodes::editor::{
        DocFormat, DragTarget, EditorAction, EditorState, clipboard,
    };
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, DIB_RGB_COLORS, EndPaint,
        GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
        MonitorFromWindow, PAINTSTRUCT, RGBQUAD, SRCCOPY, StretchDIBits, UpdateWindow,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetKeyState(nVirtKey: i32) -> i16;
    }

    #[link(name = "winmm")]
    unsafe extern "system" {
        fn timeBeginPeriod(uPeriod: u32) -> u32;
        fn timeEndPeriod(uPeriod: u32) -> u32;
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct OPENFILENAMEW {
        lStructSize: u32,
        hwndOwner: HWND,
        hInstance: *mut c_void,
        lpstrFilter: *const u16,
        lpstrCustomFilter: *mut u16,
        nMaxCustFilter: u32,
        nFilterIndex: u32,
        lpstrFile: *mut u16,
        nMaxFile: u32,
        lpstrFileTitle: *mut u16,
        nMaxFileTitle: u32,
        lpstrInitialDir: *const u16,
        lpstrTitle: *const u16,
        Flags: u32,
        nFileOffset: u16,
        nFileExtension: u16,
        lpstrDefExt: *const u16,
        lCustData: LPARAM,
        lpfnHook: Option<unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> usize>,
        lpTemplateName: *const u16,
        pvReserved: *mut c_void,
        dwReserved: u32,
        FlagsEx: u32,
    }

    #[link(name = "comdlg32")]
    unsafe extern "system" {
        fn GetOpenFileNameW(lpofn: *mut OPENFILENAMEW) -> i32;
        fn GetSaveFileNameW(lpofn: *mut OPENFILENAMEW) -> i32;
    }

    const OFN_OVERWRITEPROMPT: u32 = 0x0000_0002;
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
    const OFN_EXPLORER: u32 = 0x0008_0000;

    const VK_SHIFT: i32 = 0x10;
    const VK_CONTROL: i32 = 0x11;
    const VK_MENU: i32 = 0x12;
    const VK_ESCAPE: u16 = 0x1B;
    const VK_END: u16 = 0x23;
    const VK_HOME: u16 = 0x24;
    const VK_LEFT: u16 = 0x25;
    const VK_UP: u16 = 0x26;
    const VK_RIGHT: u16 = 0x27;
    const VK_DOWN: u16 = 0x28;
    const VK_DELETE: u16 = 0x2E;
    const SC_DRAG_MOVE: usize = 0xF012;
    const IDLE_TIMER_ID: usize = 1;
    const ACTIVE_BURST_MS: u64 = 180;

    struct WinAppState {
        editor: EditorState,
        framebuffer: Vec<u32>,
        fb_w: usize,
        fb_h: usize,
        mouse_x: isize,
        mouse_y: isize,
        needs_paint: bool,
        active_until: Instant,
        watch_background_until: Instant,
    }

    impl WinAppState {
        #[inline]
        fn mark_active(&mut self) {
            self.needs_paint = true;
            self.active_until = Instant::now() + Duration::from_millis(ACTIVE_BURST_MS);
        }
    }

    #[inline]
    fn key_down(vk: i32) -> bool {
        (unsafe { GetKeyState(vk) } as u16 & 0x8000) != 0
    }

    #[inline]
    unsafe fn get_app_state<'a>(hwnd: HWND) -> Option<&'a RefCell<WinAppState>> {
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const RefCell<WinAppState>;
        unsafe { ptr.as_ref() }
    }

    fn pick_file_dialog(
        hwnd: HWND,
        is_save: bool,
        title_utf8: &str,
        filter_utf8: &str,
        default_name: Option<&str>,
        default_ext: Option<&str>,
    ) -> Option<PathBuf> {
        let mut file_buf = [0u16; 1024];
        if let Some(name) = default_name {
            for (dst, src) in file_buf.iter_mut().zip(name.encode_utf16()) {
                *dst = src;
            }
        }

        let filter: Vec<u16> = filter_utf8.encode_utf16().collect();
        let title: Vec<u16> = title_utf8
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let def_ext_w: Option<Vec<u16>> =
            default_ext.map(|e| e.encode_utf16().chain(std::iter::once(0)).collect());

        let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = hwnd;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = file_buf.as_mut_ptr();
        ofn.nMaxFile = file_buf.len() as u32;
        ofn.lpstrTitle = title.as_ptr();
        ofn.lpstrDefExt = def_ext_w
            .as_ref()
            .map_or(std::ptr::null(), |v| v.as_ptr());
        ofn.Flags = if is_save {
            OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR
        } else {
            OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR
        };

        let success = unsafe {
            if is_save {
                GetSaveFileNameW(&mut ofn)
            } else {
                GetOpenFileNameW(&mut ofn)
            }
        };

        if success != 0 {
            let len = file_buf
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(file_buf.len());
            Some(PathBuf::from(OsString::from_wide(&file_buf[..len])))
        } else {
            None
        }
    }

    fn save_or_export_win(
        hwnd: HWND,
        cell: &RefCell<WinAppState>,
        tab_idx: usize,
        forced_fmt: Option<DocFormat>,
    ) -> bool {
        let (existing_path, cur_fmt, title) = {
            let Ok(st) = cell.try_borrow() else { return false };
            let Some(tab) = st.editor.session.tabs.get(tab_idx) else { return false };
            (tab.file_path.clone(), tab.format, tab.title.clone())
        };

        if forced_fmt.is_none() {
            if let Some(path) = existing_path {
                if cur_fmt != DocFormat::Neutral {
                    if let Ok(mut st) = cell.try_borrow_mut() {
                        let ok = match st.editor.export_tab_to_path(tab_idx, &path, cur_fmt) {
                            Ok(()) => {
                                st.editor.set_status_toast("Saved document.", false, 3);
                                true
                            }
                            Err(e) => {
                                st.editor.set_status_toast(format!("Save failed: {e}"), true, 5);
                                false
                            }
                        };
                        st.watch_background_until = Instant::now() + Duration::from_secs(6);
                        st.mark_active();
                        return ok;
                    }
                    return false;
                }
            }
        }

        let target_fmt = forced_fmt.unwrap_or_else(|| {
            if cur_fmt == DocFormat::Neutral {
                DocFormat::VaultCodex
            } else {
                cur_fmt
            }
        });
        let ext = target_fmt.extension().unwrap_or("tscr");
        let stem = Path::new(&title)
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&title);
        let suggested_name = format!("{stem}.{ext}");

        let filter = if forced_fmt.is_some() {
            format!("Export (*.{ext})\0*.{ext}\0All Files (*.*)\0*.*\0\0")
        } else {
            "Scribe Codex (*.tscr)\0*.tscr\0PDF/A-3b (*.pdf)\0*.pdf\0Word (*.docx)\0*.docx\0OpenDoc (*.odt)\0*.odt\0LaTeX (*.tex)\0*.tex\0Markdown (*.md)\0*.md\0Text (*.txt)\0*.txt\0\0".to_string()
        };
        let dialog_title = format!("The Scribe // Save .{ext}");

        let picked = pick_file_dialog(
            hwnd,
            true,
            &dialog_title,
            &filter,
            Some(&suggested_name),
            Some(ext),
        );
        if let Ok(mut st) = cell.try_borrow_mut() {
            st.editor.last_frame_time = Instant::now();
            st.mark_active();
            if let Some(path) = picked {
                let final_fmt = if forced_fmt.is_some() {
                    target_fmt
                } else {
                    codec::detect_format_from_path(&path).unwrap_or(target_fmt)
                };
                let ok = match st.editor.export_tab_to_path(tab_idx, &path, final_fmt) {
                    Ok(()) => {
                        st.editor.set_status_toast(format!("Exported .{ext}"), false, 3);
                        true
                    }
                    Err(e) => {
                        st.editor.set_status_toast(format!("Export failed: {e}"), true, 5);
                        false
                    }
                };
                st.watch_background_until = Instant::now() + Duration::from_secs(6);
                return ok;
            }
        }
        false
    }

    fn dispatch_action_win(hwnd: HWND, action: EditorAction) {
        let Some(cell) = (unsafe { get_app_state(hwnd) }) else { return };
        match action {
            EditorAction::MinimizeWindow => {
                unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
            }
            EditorAction::QuitApplication => unsafe {
                DestroyWindow(hwnd);
                PostQuitMessage(0);
            },
            EditorAction::OpenImagePlatePicker => {
                let picked = pick_file_dialog(
                    hwnd,
                    false,
                    "The Scribe // Ingest Illumination Plate (PNG, JPEG - Max 5 MB)",
                    "Prepress Images (*.png;*.jpg;*.jpeg)\0*.png;*.jpg;*.jpeg\0All Files (*.*)\0*.*\0\0",
                    None,
                    None,
                );
                if let Ok(mut st) = cell.try_borrow_mut() {
                    st.editor.last_frame_time = Instant::now();
                    st.mark_active();
                    if let Some(path) = picked {
                        if let Err(err) = st.editor.import_image_plate(&path) {
                            st.editor.set_status_toast(err, true, 5);
                            st.watch_background_until = Instant::now() + Duration::from_secs(6);
                        }
                    }
                }
            }
            EditorAction::OpenFilePicker => {
                let picked = pick_file_dialog(
                    hwnd,
                    false,
                    "The Scribe // Open Codex Document",
                    "Codex Documents (*.tscr;*.md;*.tex;*.txt;*.docx;*.odt;*.pdf)\0*.tscr;*.md;*.tex;*.txt;*.docx;*.odt;*.pdf\0All Files (*.*)\0*.*\0\0",
                    None,
                    None,
                );
                if let Ok(mut st) = cell.try_borrow_mut() {
                    st.editor.last_frame_time = Instant::now();
                    st.mark_active();
                    if let Some(path) = picked {
                        match codec::open_from_path(&path) {
                            Ok(doc) => st.editor.open_decoded_document(doc, Some(path)),
                            Err(err) => {
                                st.editor.set_status_toast(format!("{err}"), true, 6);
                                st.watch_background_until =
                                    Instant::now() + Duration::from_secs(7);
                            }
                        }
                    }
                }
            }
            EditorAction::ExportDocument(fmt) => {
                let active_idx = cell
                    .try_borrow()
                    .map(|st| st.editor.session.active_tab_idx)
                    .unwrap_or(0);
                let _ = save_or_export_win(hwnd, cell, active_idx, Some(fmt));
            }
            EditorAction::SaveActiveTab => {
                let active_idx = cell
                    .try_borrow()
                    .map(|st| st.editor.session.active_tab_idx)
                    .unwrap_or(0);
                let _ = save_or_export_win(hwnd, cell, active_idx, None);
            }
            EditorAction::GuardSaveTab(idx) => {
                if save_or_export_win(hwnd, cell, idx, None) {
                    if let Ok(mut st) = cell.try_borrow_mut() {
                        st.editor.continue_exit_guard();
                        st.mark_active();
                    }
                }
            }
            EditorAction::OpenCitadelVault => {
                if let Ok(mut st) = cell.try_borrow_mut() {
                    st.editor.open_citadel_catalog(None);
                    st.mark_active();
                }
            }
            EditorAction::SealCitadelVault => {
                if let Ok(mut st) = cell.try_borrow_mut() {
                    st.editor.trigger_seal_active_tab();
                    st.watch_background_until = Instant::now() + Duration::from_secs(8);
                    st.mark_active();
                }
            }
            EditorAction::RequestShutdown | EditorAction::None => {}
        }
    }

    pub fn run() {
        unsafe { timeBeginPeriod(1) };

        let instance = unsafe { GetModuleHandleW(null_mut()) };
        let class_name: Vec<u16> = "TheScribeSovereignClass\0".encode_utf16().collect();
        let app_icon = unsafe { LoadIconW(instance, 1usize as *const u16) };

        let wnd_class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: app_icon,
            hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
            hbrBackground: null_mut(),
            lpszMenuName: null_mut(),
            lpszClassName: class_name.as_ptr(),
        };

        unsafe { RegisterClassW(&wnd_class) };

        let mut work_area: RECT = unsafe { std::mem::zeroed() };
        unsafe {
            SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                &mut work_area as *mut RECT as *mut c_void,
                0,
            );
        }
        let init_w = ((work_area.right - work_area.left) as usize).max(640);
        let init_h = ((work_area.bottom - work_area.top) as usize).max(400);

        let mut editor = EditorState::new();
        editor.chrome.is_maximized = true;

        let startup_paths: Vec<PathBuf> = std::env::args_os()
            .skip(1)
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .collect();
        let mut startup_err_toast = false;
        if !startup_paths.is_empty() {
            editor.splash.is_finished = true;
            editor.assets.release_splash_blur();
            for path in &startup_paths {
                match codec::open_from_path(path) {
                    Ok(doc) => editor.open_decoded_document(doc, Some(path.clone())),
                    Err(err) => {
                        editor.set_status_toast(format!("{err}"), true, 6);
                        startup_err_toast = true;
                    }
                }
            }
        }

        let now = Instant::now();
        let boxed_state = Box::new(RefCell::new(WinAppState {
            editor,
            framebuffer: vec![0u32; init_w * init_h],
            fb_w: init_w,
            fb_h: init_h,
            mouse_x: 0,
            mouse_y: 0,
            needs_paint: true,
            active_until: now + Duration::from_millis(ACTIVE_BURST_MS),
            watch_background_until: if startup_err_toast {
                now + Duration::from_secs(7)
            } else {
                now
            },
        }));
        let state_ptr = Box::into_raw(boxed_state);

        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                windows_sys::core::w!("The Scribe // Scriptorium"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                work_area.left,
                work_area.top,
                (work_area.right - work_area.left) as i32,
                (work_area.bottom - work_area.top) as i32,
                null_mut(),
                null_mut(),
                instance,
                state_ptr as *const c_void,
            )
        };

        if hwnd.is_null() {
            unsafe {
                drop(Box::from_raw(state_ptr));
                timeEndPeriod(1);
            }
            return;
        }

        unsafe {
            ShowWindow(hwnd, SW_MAXIMIZE);
            UpdateWindow(hwnd);
        }

        let mut msg: MSG = unsafe { std::mem::zeroed() };
        let mut last_blink_on = true;
        let mut timer_armed = false;

        loop {
            let frame_start = Instant::now();

            while unsafe { PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) } != 0 {
                if msg.message == WM_QUIT {
                    if timer_armed {
                        unsafe { KillTimer(hwnd, IDLE_TIMER_ID) };
                    }
                    unsafe { timeEndPeriod(1) };
                    return;
                }
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }

            let (should_quit, is_continuous, should_paint, next_wake_ms) = {
                let Some(cell) = (unsafe { get_app_state(hwnd) }) else {
                    break;
                };
                let Ok(mut st) = cell.try_borrow_mut() else {
                    pace_frame(frame_start);
                    continue;
                };

                if st.editor.shutdown.is_terminated() {
                    (true, false, false, 0)
                } else {
                    let now = Instant::now();
                    let dragging = st.editor.is_selecting_text
                        || st.editor.richtext.is_moving_plate
                        || st.editor.richtext.resizing_handle.is_some()
                        || !matches!(st.editor.desk.drag_target, DragTarget::None);
                    let continuous = !st.editor.splash.is_finished
                        || st.editor.shutdown.is_active()
                        || dragging
                        || now < st.active_until;

                    let elapsed_ms = st.editor.richtext.caret_timer.elapsed().as_millis() as u64;
                    let blink_on = (elapsed_ms / 500) % 2 == 0;
                    if blink_on != last_blink_on {
                        last_blink_on = blink_on;
                        st.needs_paint = true;
                    }

                    let watching_bg = now < st.watch_background_until;
                    if watching_bg {
                        st.needs_paint = true;
                    }

                    let do_paint = continuous || st.needs_paint;
                    st.needs_paint = false;

                    let ms_to_blink = (500 - (elapsed_ms % 500)).clamp(16, 500) as u32;
                    let wake_ms = if watching_bg {
                        ms_to_blink.min(80)
                    } else {
                        ms_to_blink
                    };
                    (false, continuous, do_paint, wake_ms)
                }
            };

            if should_quit {
                if timer_armed {
                    unsafe { KillTimer(hwnd, IDLE_TIMER_ID) };
                }
                unsafe {
                    DestroyWindow(hwnd);
                    PostQuitMessage(0);
                    timeEndPeriod(1);
                }
                return;
            }

            if should_paint {
                unsafe {
                    InvalidateRect(hwnd, null_mut(), 0);
                    UpdateWindow(hwnd);
                }
            }

            if is_continuous {
                if timer_armed {
                    unsafe { KillTimer(hwnd, IDLE_TIMER_ID) };
                    timer_armed = false;
                }
                pace_frame(frame_start);
            } else {
                unsafe {
                    SetTimer(hwnd, IDLE_TIMER_ID, next_wake_ms, None);
                    timer_armed = true;
                    WaitMessage();
                }
            }
        }

        unsafe { timeEndPeriod(1) };
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_NCCREATE => {
                let cs = unsafe { &*(lparam as *const CREATESTRUCTW) };
                if !cs.lpCreateParams.is_null() {
                    unsafe {
                        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
                    }
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }

            WM_NCCALCSIZE => {
                if wparam != 0 && unsafe { IsZoomed(hwnd) } != 0 {
                    let params = unsafe { &mut *(lparam as *mut NCCALCSIZE_PARAMS) };
                    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
                    let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
                    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                    if unsafe { GetMonitorInfoW(monitor, &mut mi) } != 0 {
                        params.rgrc[0] = mi.rcWork;
                    }
                }
                0
            }

            WM_GETMINMAXINFO => {
                let mmi = lparam as *mut MINMAXINFO;
                if !mmi.is_null() {
                    unsafe {
                        (*mmi).ptMinTrackSize.x = 640;
                        (*mmi).ptMinTrackSize.y = 400;
                    }
                }
                0
            }

            WM_SIZE => {
                let w = (lparam & 0xFFFF) as usize;
                let h = ((lparam >> 16) & 0xFFFF) as usize;
                if let Some(cell) = unsafe { get_app_state(hwnd) } {
                    if let Ok(mut st) = cell.try_borrow_mut() {
                        if w > 0 && h > 0 {
                            st.fb_w = w;
                            st.fb_h = h;
                            st.framebuffer.resize(w * h, 0);
                        }
                        st.editor.chrome.is_maximized = wparam == SIZE_MAXIMIZED as usize;
                        st.mark_active();
                    }
                }
                0
            }

            WM_TIMER => 0,

            WM_MOUSEMOVE => {
                let mx = (lparam as i16) as isize;
                let my = ((lparam >> 16) as i16) as isize;
                if let Some(cell) = unsafe { get_app_state(hwnd) } {
                    if let Ok(mut st) = cell.try_borrow_mut() {
                        if st.mouse_x != mx || st.mouse_y != my {
                            st.mouse_x = mx;
                            st.mouse_y = my;
                            st.editor.handle_mouse_move(mx, my);
                            st.mark_active();
                        }
                    }
                }
                0
            }

            WM_MOUSEWHEEL => {
                let delta = ((wparam >> 16) as i16) as f32 / 120.0;
                if let Some(cell) = unsafe { get_app_state(hwnd) } {
                    if let Ok(mut st) = cell.try_borrow_mut() {
                        st.editor.handle_mouse_wheel(delta);
                        st.mark_active();
                    }
                }
                0
            }

            WM_LBUTTONDOWN => {
                let mx = (lparam as i16) as isize;
                let my = ((lparam >> 16) as i16) as isize;
                let mut start_drag = false;

                if let Some(cell) = unsafe { get_app_state(hwnd) } {
                    if let Ok(mut st) = cell.try_borrow_mut() {
                        let action = st.editor.handle_mouse_down(mx, my);
                        st.mark_active();
                        let is_on_desk = mx >= st.editor.desk.desk_x
                            && mx < st.editor.desk.desk_x + st.editor.desk.desk_w as isize
                            && my >= st.editor.desk.desk_y
                            && my < st.editor.desk.desk_y + st.editor.desk.desk_h as isize;
                        let is_on_chrome = st
                            .editor
                            .chrome
                            .hit_test(mx, my, st.fb_w, st.fb_h)
                            .is_some();

                        if action == EditorAction::None
                            && !st.editor.active_modal.is_open()
                            && !is_on_desk
                            && !is_on_chrome
                            && st.editor.splash.is_finished
                            && !st.editor.chrome.is_maximized
                        {
                            start_drag = true;
                        }
                    }
                }

                if start_drag {
                    unsafe { PostMessageW(hwnd, WM_SYSCOMMAND, SC_DRAG_MOVE, 0) };
                }
                0
            }

            WM_LBUTTONUP => {
                let mx = (lparam as i16) as isize;
                let my = ((lparam >> 16) as i16) as isize;

                let mut pending_action = EditorAction::None;
                if let Some(cell) = unsafe { get_app_state(hwnd) } {
                    if let Ok(mut st) = cell.try_borrow_mut() {
                        pending_action = st.editor.handle_mouse_up(mx, my);
                        st.mark_active();
                    }
                }

                dispatch_action_win(hwnd, pending_action);
                0
            }

            WM_CHAR => {
                let is_ctrl = key_down(VK_CONTROL);
                let is_alt = key_down(VK_MENU);
                if is_ctrl && !is_alt {
                    return 0;
                }

                let ch = char::from_u32(wparam as u32).unwrap_or('\0');
                if ch < ' ' && ch != '\x08' && ch != '\r' && ch != '\n' && ch != '\t' {
                    return 0;
                }

                if let Some(cell) = unsafe { get_app_state(hwnd) } {
                    if let Ok(mut st) = cell.try_borrow_mut() {
                        if ch == '\x08' {
                            st.editor.handle_backspace();
                        } else if ch == '\r' || ch == '\n' {
                            st.editor.handle_char('\n');
                        } else if ch != '\u{1b}' {
                            st.editor.handle_char(ch);
                        }
                        st.mark_active();
                    }
                }
                0
            }

            WM_KEYDOWN => {
                let is_ctrl = key_down(VK_CONTROL);
                let is_alt = key_down(VK_MENU);
                let is_shift = key_down(VK_SHIFT);
                let vk = wparam as u16;
                let mut pending_action = EditorAction::None;

                if let Some(cell) = unsafe { get_app_state(hwnd) } {
                    if let Ok(mut st) = cell.try_borrow_mut() {
                        if is_ctrl && !is_alt {
                            match vk {
                                0x4F if !st.editor.active_modal.is_open() => {
                                    pending_action = EditorAction::OpenFilePicker;
                                }
                                0x53 if !st.editor.active_modal.is_open() => {
                                    pending_action = EditorAction::SaveActiveTab;
                                }
                                0x42 => st.editor.handle_toggle_bold(),
                                0x49 => st.editor.handle_toggle_italic(),
                                0x41 => st.editor.handle_select_all(),
                                0x43 => {
                                    if let Some(plain) = st.editor.handle_copy() {
                                        clipboard::write_text(hwnd, &plain);
                                    }
                                }
                                0x58 => {
                                    if let Some(plain) = st.editor.handle_cut() {
                                        clipboard::write_text(hwnd, &plain);
                                    }
                                }
                                0x56 => {
                                    let os_text = clipboard::read_text(hwnd);
                                    st.editor.handle_paste(os_text.as_deref());
                                }
                                0x5A => st.editor.handle_undo(),
                                0x59 => st.editor.handle_redo(),
                                _ => {}
                            }
                        } else if !is_ctrl && !is_alt {
                            if st.editor.active_modal.is_open() {
                                match vk {
                                    VK_UP => st.editor.handle_modal_arrow(-1),
                                    VK_DOWN => st.editor.handle_modal_arrow(1),
                                    VK_ESCAPE => st.editor.handle_escape(),
                                    _ => {}
                                }
                            } else {
                                match vk {
                                    VK_LEFT => st.editor.handle_move_cursor(-1, is_shift),
                                    VK_RIGHT => st.editor.handle_move_cursor(1, is_shift),
                                    VK_HOME => st.editor.handle_home_end(false, is_shift),
                                    VK_END => st.editor.handle_home_end(true, is_shift),
                                    VK_DELETE => st.editor.handle_delete(),
                                    VK_ESCAPE => st.editor.handle_escape(),
                                    _ => {}
                                }
                            }
                        }
                        st.mark_active();
                    }
                }

                if pending_action != EditorAction::None {
                    dispatch_action_win(hwnd, pending_action);
                }
                0
            }

            WM_PAINT => {
                let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
                let hdc = unsafe { BeginPaint(hwnd, &mut ps) };

                let mut terminated = false;
                if let Some(cell) = unsafe { get_app_state(hwnd) } {
                    if let Ok(mut st) = cell.try_borrow_mut() {
                        let WinAppState {
                            editor,
                            framebuffer,
                            fb_w,
                            fb_h,
                            mouse_x,
                            mouse_y,
                            ..
                        } = &mut *st;
                        let w = *fb_w;
                        let h = *fb_h;
                        let mx = *mouse_x;
                        let my = *mouse_y;

                        terminated = editor.render(framebuffer, w, h, mx, my);

                        if !terminated && w > 0 && h > 0 && framebuffer.len() >= w * h {
                            let bmi = BITMAPINFO {
                                bmiHeader: BITMAPINFOHEADER {
                                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                                    biWidth: w as i32,
                                    biHeight: -(h as i32),
                                    biPlanes: 1,
                                    biBitCount: 32,
                                    biCompression: BI_RGB,
                                    biSizeImage: 0,
                                    biXPelsPerMeter: 0,
                                    biYPelsPerMeter: 0,
                                    biClrUsed: 0,
                                    biClrImportant: 0,
                                },
                                bmiColors: [RGBQUAD {
                                    rgbBlue: 0,
                                    rgbGreen: 0,
                                    rgbRed: 0,
                                    rgbReserved: 0,
                                }],
                            };

                            unsafe {
                                StretchDIBits(
                                    hdc,
                                    0,
                                    0,
                                    w as i32,
                                    h as i32,
                                    0,
                                    0,
                                    w as i32,
                                    h as i32,
                                    framebuffer.as_ptr() as *const c_void,
                                    &bmi,
                                    DIB_RGB_COLORS,
                                    SRCCOPY,
                                );
                            }
                        }
                    }
                }

                unsafe { EndPaint(hwnd, &ps) };

                if terminated {
                    unsafe {
                        DestroyWindow(hwnd);
                        PostQuitMessage(0);
                    }
                }
                0
            }

            WM_CLOSE => {
                let mut should_def_close = true;
                if let Some(cell) = unsafe { get_app_state(hwnd) } {
                    if let Ok(mut st) = cell.try_borrow_mut() {
                        st.mark_active();
                        if !st.editor.shutdown.is_terminated() {
                            st.editor.request_shutdown();
                            should_def_close = false;
                        }
                    }
                }
                if should_def_close {
                    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
                } else {
                    0
                }
            }

            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                0
            }

            WM_NCDESTROY => {
                let raw = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) }
                    as *mut RefCell<WinAppState>;
                if !raw.is_null() {
                    unsafe { drop(Box::from_raw(raw)) };
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }

            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }
}

#[cfg(target_os = "linux")]
mod runner {
    use super::pace_frame;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};
    use the_scribe::nodes::codec;
    use the_scribe::nodes::editor::{DocFormat, DragTarget, EditorAction, EditorState};
    use x11rb::COPY_DEPTH_FROM_PARENT;
    use x11rb::connection::Connection;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::*;
    use x11rb::rust_connection::RustConnection;

    const MAX_STRIP_BYTES: usize = 192 * 1024;

    struct KeyMap {
        min_keycode: u8,
        syms_per_code: usize,
        keysyms: Vec<u32>,
    }

    impl KeyMap {
        fn fetch(conn: &RustConnection) -> Option<Self> {
            let setup = conn.setup();
            let min = setup.min_keycode;
            let count = setup.max_keycode.saturating_sub(min) + 1;
            let reply = conn.get_keyboard_mapping(min, count).ok()?.reply().ok()?;
            Some(Self {
                min_keycode: min,
                syms_per_code: (reply.keysyms_per_keycode as usize).max(1),
                keysyms: reply.keysyms,
            })
        }

        fn lookup(&self, keycode: u8, shift: bool, altgr: bool) -> u32 {
            if keycode < self.min_keycode {
                return 0;
            }
            let row = (keycode - self.min_keycode) as usize * self.syms_per_code;
            if row >= self.keysyms.len() {
                return 0;
            }
            let col = match (altgr, shift) {
                (false, false) => 0,
                (false, true) => 1,
                (true, false) => 2,
                (true, true) => 3,
            };
            let idx = row + col.min(self.syms_per_code - 1);
            let sym = self.keysyms[idx];
            if sym == 0 && col != 0 {
                self.keysyms[row]
            } else {
                sym
            }
        }
    }

    #[inline]
    fn keysym_to_char(sym: u32) -> Option<char> {
        if (0x0020..=0x007E).contains(&sym) || (0x00A0..=0x00FF).contains(&sym) {
            char::from_u32(sym)
        } else if (0x0100_0000..=0x0110_FFFF).contains(&sym) {
            char::from_u32(sym - 0x0100_0000)
        } else {
            None
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_framebuffer(
        conn: &RustConnection,
        win: Window,
        gc: Gcontext,
        depth: u8,
        fb: &[u32],
        w: usize,
        h: usize,
        #[allow(unused_variables)] scratch: &mut Vec<u8>,
    ) {
        if w == 0 || h == 0 || fb.len() < w * h {
            return;
        }
        let row_bytes = w * 4;
        let rows_per_strip = (MAX_STRIP_BYTES / row_bytes.max(1)).max(1).min(h);

        let mut y = 0usize;
        while y < h {
            let strip_h = (h - y).min(rows_per_strip);
            let start = y * w;
            let end = start + strip_h * w;

            #[cfg(target_endian = "little")]
            let payload: &[u8] = unsafe {
                std::slice::from_raw_parts(
                    fb[start..end].as_ptr() as *const u8,
                    (end - start) * 4,
                )
            };

            #[cfg(not(target_endian = "little"))]
            let payload: &[u8] = {
                scratch.clear();
                scratch.reserve(strip_h * row_bytes);
                for &px in &fb[start..end] {
                    scratch.extend_from_slice(&px.to_le_bytes());
                }
                scratch.as_slice()
            };

            let _ = conn.put_image(
                ImageFormat::Z_PIXMAP,
                win,
                gc,
                w as u16,
                strip_h as u16,
                0,
                y as i16,
                0,
                depth,
                payload,
            );
            y += strip_h;
        }
    }

    fn pick_linux_image_file() -> Option<PathBuf> {
        let output = std::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--title=The Scribe // Ingest Illumination Plate (PNG, JPEG - Max 5 MB)",
                "--file-filter=Prepress Images | *.png *.jpg *.jpeg",
            ])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let path_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if path_str.is_empty() {
            None
        } else {
            Some(PathBuf::from(path_str))
        }
    }

    fn pick_linux_open_file() -> Option<PathBuf> {
        let output = std::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--title=The Scribe // Open Codex Document",
                "--file-filter=Codex Documents | *.tscr *.md *.tex *.txt *.docx *.odt *.pdf",
                "--file-filter=All Files | *",
            ])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let path_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if path_str.is_empty() {
            None
        } else {
            Some(PathBuf::from(path_str))
        }
    }

    fn pick_linux_save_file(default_name: &str, ext: &str) -> Option<PathBuf> {
        let stem = Path::new(default_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(default_name);
        let suggested = format!("{stem}.{ext}");
        let fname_arg = format!("--filename={suggested}");
        let title_arg = format!("--title=The Scribe // Export .{ext}");
        let filter_arg = format!("--file-filter=Export (*.{ext}) | *.{ext}");
        let output = std::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--save",
                "--confirm-overwrite",
                &title_arg,
                &fname_arg,
                &filter_arg,
                "--file-filter=All Files | *",
            ])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let path_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if path_str.is_empty() {
            return None;
        }
        let mut pb = PathBuf::from(path_str);
        if pb.extension().is_none() {
            pb.set_extension(ext);
        }
        Some(pb)
    }

    fn save_or_export_linux(
        editor: &mut EditorState,
        tab_idx: usize,
        forced_fmt: Option<DocFormat>,
    ) -> bool {
        let Some(tab) = editor.session.tabs.get(tab_idx) else { return false };
        let existing_path = tab.file_path.clone();
        let cur_fmt = tab.format;
        let title = tab.title.clone();

        if forced_fmt.is_none() {
            if let Some(path) = existing_path {
                if cur_fmt != DocFormat::Neutral {
                    return match editor.export_tab_to_path(tab_idx, &path, cur_fmt) {
                        Ok(()) => {
                            editor.set_status_toast("Saved document.", false, 3);
                            true
                        }
                        Err(e) => {
                            editor.set_status_toast(format!("Save failed: {e}"), true, 5);
                            false
                        }
                    };
                }
            }
        }

        let target_fmt = forced_fmt.unwrap_or_else(|| {
            if cur_fmt == DocFormat::Neutral {
                DocFormat::VaultCodex
            } else {
                cur_fmt
            }
        });
        let ext = target_fmt.extension().unwrap_or("tscr");
        let picked = pick_linux_save_file(&title, ext);
        editor.last_frame_time = Instant::now();
        if let Some(path) = picked {
            let final_fmt = if forced_fmt.is_some() {
                target_fmt
            } else {
                codec::detect_format_from_path(&path).unwrap_or(target_fmt)
            };
            return match editor.export_tab_to_path(tab_idx, &path, final_fmt) {
                Ok(()) => {
                    editor.set_status_toast(format!("Exported .{ext}"), false, 3);
                    true
                }
                Err(e) => {
                    editor.set_status_toast(format!("Export failed: {e}"), true, 5);
                    false
                }
            };
        }
        false
    }

    fn dispatch_linux_action(
        conn: &RustConnection,
        win: Window,
        editor: &mut EditorState,
        action: EditorAction,
    ) -> bool {
        match action {
            EditorAction::MinimizeWindow => {
                let _ = conn.unmap_window(win);
                let _ = conn.map_window(win);
            }
            EditorAction::QuitApplication => return true,
            EditorAction::OpenImagePlatePicker => {
                if let Some(path) = pick_linux_image_file() {
                    if let Err(err) = editor.import_image_plate(&path) {
                        editor.set_status_toast(err, true, 5);
                    }
                }
                editor.last_frame_time = Instant::now();
            }
            EditorAction::OpenFilePicker => {
                if let Some(path) = pick_linux_open_file() {
                    match codec::open_from_path(&path) {
                        Ok(doc) => editor.open_decoded_document(doc, Some(path)),
                        Err(err) => editor.set_status_toast(format!("{err}"), true, 6),
                    }
                }
                editor.last_frame_time = Instant::now();
            }
            EditorAction::ExportDocument(fmt) => {
                let idx = editor.session.active_tab_idx;
                let _ = save_or_export_linux(editor, idx, Some(fmt));
            }
            EditorAction::SaveActiveTab => {
                let idx = editor.session.active_tab_idx;
                let _ = save_or_export_linux(editor, idx, None);
            }
            EditorAction::GuardSaveTab(idx) => {
                if save_or_export_linux(editor, idx, None) {
                    editor.continue_exit_guard();
                }
            }
            EditorAction::OpenCitadelVault => editor.open_citadel_catalog(None),
            EditorAction::SealCitadelVault => editor.trigger_seal_active_tab(),
            EditorAction::RequestShutdown | EditorAction::None => {}
        }
        false
    }

    pub fn run() {
        let Ok((conn, screen_num)) = RustConnection::connect(None) else {
            return;
        };
        let screen = &conn.setup().roots[screen_num];
        let mut fb_w = (screen.width_in_pixels as usize).max(640);
        let mut fb_h = (screen.height_in_pixels as usize).max(400);
        let root_depth = screen.root_depth;

        let Ok(win) = conn.generate_id() else { return };
        let Ok(gc) = conn.generate_id() else { return };

        let win_aux = CreateWindowAux::new()
            .background_pixel(screen.black_pixel)
            .event_mask(
                EventMask::EXPOSURE
                    | EventMask::STRUCTURE_NOTIFY
                    | EventMask::POINTER_MOTION
                    | EventMask::BUTTON_PRESS
                    | EventMask::BUTTON_RELEASE
                    | EventMask::KEY_PRESS,
            );

        if conn
            .create_window(
                COPY_DEPTH_FROM_PARENT,
                win,
                screen.root,
                0,
                0,
                fb_w as u16,
                fb_h as u16,
                0,
                WindowClass::INPUT_OUTPUT,
                screen.root_visual,
                &win_aux,
            )
            .is_err()
        {
            return;
        }

        let _ = conn.create_gc(gc, win, &CreateGCAux::new());

        let wm_protocols = conn
            .intern_atom(false, b"WM_PROTOCOLS")
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom);
        let wm_delete = conn
            .intern_atom(false, b"WM_DELETE_WINDOW")
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom);

        if let (Some(proto), Some(del)) = (wm_protocols, wm_delete) {
            let _ = conn.change_property(
                PropMode::REPLACE,
                win,
                proto,
                AtomEnum::ATOM,
                32,
                1,
                &del.to_ne_bytes(),
            );
        }

        if let Ok(c) = conn.intern_atom(false, b"_MOTIF_WM_HINTS") {
            if let Ok(r) = c.reply() {
                let hints: [u32; 5] = [2, 0, 0, 0, 0];
                let mut raw = [0u8; 20];
                for (i, val) in hints.iter().enumerate() {
                    raw[i * 4..(i + 1) * 4].copy_from_slice(&val.to_ne_bytes());
                }
                let _ = conn.change_property(
                    PropMode::REPLACE,
                    win,
                    r.atom,
                    r.atom,
                    32,
                    5,
                    &raw,
                );
            }
        }

        let title = b"The Scribe // Scriptorium";
        let _ = conn.change_property(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, 8, title.len() as u32, title);
        if let (Ok(na), Ok(ua)) = (conn.intern_atom(false, b"_NET_WM_NAME"), conn.intern_atom(false, b"UTF8_STRING")) {
            if let (Ok(prop), Ok(ty)) = (na.reply(), ua.reply()) {
                let _ = conn.change_property(PropMode::REPLACE, win, prop.atom, ty.atom, 8, title.len() as u32, title);
            }
        }
        const ICON_RGBA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/scribe_icon.rgba"));
        if let Ok(c) = conn.intern_atom(false, b"_NET_WM_ICON") {
            if let Ok(r) = c.reply() {
                let mut raw = Vec::with_capacity((2 + 64 * 64) * 4);
                raw.extend_from_slice(&64u32.to_ne_bytes());
                raw.extend_from_slice(&64u32.to_ne_bytes());
                for px in ICON_RGBA.chunks_exact(4) {
                    let argb = ((px[3] as u32) << 24) | ((px[0] as u32) << 16) | ((px[1] as u32) << 8) | (px[2] as u32);
                    raw.extend_from_slice(&argb.to_ne_bytes());
                }
                let _ = conn.change_property(PropMode::REPLACE, win, r.atom, AtomEnum::CARDINAL, 32, (raw.len() / 4) as u32, &raw);
            }
        }

        let _ = conn.map_window(win);
        let _ = conn.flush();

        let mut keymap = KeyMap::fetch(&conn);
        let mut editor = EditorState::new();
        editor.chrome.is_maximized = true;

        let startup_paths: Vec<PathBuf> = std::env::args_os()
            .skip(1)
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .collect();
        let mut startup_err_toast = false;
        if !startup_paths.is_empty() {
            editor.splash.is_finished = true;
            editor.assets.release_splash_blur();
            for path in &startup_paths {
                match codec::open_from_path(path) {
                    Ok(doc) => editor.open_decoded_document(doc, Some(path.clone())),
                    Err(err) => {
                        editor.set_status_toast(format!("{err}"), true, 6);
                        startup_err_toast = true;
                    }
                }
            }
        }

        let mut framebuffer = vec![0u32; fb_w * fb_h];
        let mut byte_scratch = Vec::new();
        let mut mouse_x: isize = 0;
        let mut mouse_y: isize = 0;
        let mut needs_paint = true;
        let mut active_until = Instant::now() + Duration::from_millis(180);
        let mut watch_bg_until = if startup_err_toast {
            Instant::now() + Duration::from_secs(7)
        } else {
            Instant::now()
        };
        let mut last_blink_on = true;

        loop {
            let frame_start = Instant::now();
            let mut got_event = false;

            loop {
                match conn.poll_for_event() {
                    Ok(Some(ev)) => {
                        got_event = true;
                        match ev {
                            Event::Expose(_) => {
                                needs_paint = true;
                            }
                            Event::ConfigureNotify(cfg) => {
                                let nw = (cfg.width as usize).max(640);
                                let nh = (cfg.height as usize).max(400);
                                if nw != fb_w || nh != fb_h {
                                    fb_w = nw;
                                    fb_h = nh;
                                    framebuffer.resize(fb_w * fb_h, 0);
                                    needs_paint = true;
                                }
                            }
                            Event::MotionNotify(m) => {
                                mouse_x = m.event_x as isize;
                                mouse_y = m.event_y as isize;
                                editor.handle_mouse_move(mouse_x, mouse_y);
                            }
                            Event::ButtonPress(b) => {
                                mouse_x = b.event_x as isize;
                                mouse_y = b.event_y as isize;
                                match b.detail {
                                    1 => {
                                        editor.handle_mouse_down(mouse_x, mouse_y);
                                    }
                                    4 => editor.handle_mouse_wheel(1.0),
                                    5 => editor.handle_mouse_wheel(-1.0),
                                    _ => {}
                                }
                            }
                            Event::ButtonRelease(b) => {
                                if b.detail == 1 {
                                    mouse_x = b.event_x as isize;
                                    mouse_y = b.event_y as isize;
                                    let action = editor.handle_mouse_up(mouse_x, mouse_y);
                                    if matches!(
                                        action,
                                        EditorAction::SealCitadelVault
                                            | EditorAction::SaveActiveTab
                                            | EditorAction::ExportDocument(_)
                                    ) {
                                        watch_bg_until = Instant::now() + Duration::from_secs(8);
                                    }
                                    if dispatch_linux_action(&conn, win, &mut editor, action) {
                                        return;
                                    }
                                }
                            }
                            Event::MappingNotify(_) => {
                                keymap = KeyMap::fetch(&conn);
                            }
                            Event::KeyPress(k) => {
                                let is_ctrl = k.state.contains(KeyButMask::CONTROL);
                                let is_shift = k.state.contains(KeyButMask::SHIFT);
                                let is_alt = k.state.contains(KeyButMask::MOD1);
                                let is_altgr = k.state.contains(KeyButMask::MOD5);

                                if let Some(ref km) = keymap {
                                    let sym = km.lookup(k.detail, is_shift, is_altgr);
                                    let base_sym = km.lookup(k.detail, false, false);

                                    if is_ctrl && !is_alt {
                                        match base_sym | 0x20 {
                                            0x6F if !editor.active_modal.is_open() => {
                                                if dispatch_linux_action(
                                                    &conn,
                                                    win,
                                                    &mut editor,
                                                    EditorAction::OpenFilePicker,
                                                ) {
                                                    return;
                                                }
                                            }
                                            0x73 if !editor.active_modal.is_open() => {
                                                watch_bg_until =
                                                    Instant::now() + Duration::from_secs(6);
                                                if dispatch_linux_action(
                                                    &conn,
                                                    win,
                                                    &mut editor,
                                                    EditorAction::SaveActiveTab,
                                                ) {
                                                    return;
                                                }
                                            }
                                            0x62 => editor.handle_toggle_bold(),
                                            0x69 => editor.handle_toggle_italic(),
                                            0x61 => editor.handle_select_all(),
                                            0x63 => {
                                                let _ = editor.handle_copy();
                                            }
                                            0x78 => {
                                                let _ = editor.handle_cut();
                                            }
                                            0x76 => editor.handle_paste(None),
                                            0x7A => editor.handle_undo(),
                                            0x79 => editor.handle_redo(),
                                            _ => {}
                                        }
                                    } else if !is_ctrl && !is_alt {
                                        if editor.active_modal.is_open() {
                                            match sym {
                                                0xFF08 => editor.handle_backspace(),
                                                0xFF0D => editor.handle_char('\n'),
                                                0xFF1B => editor.handle_escape(),
                                                0xFF52 => editor.handle_modal_arrow(-1),
                                                0xFF54 => editor.handle_modal_arrow(1),
                                                _ => {
                                                    if let Some(ch) = keysym_to_char(sym) {
                                                        editor.handle_char(ch);
                                                    }
                                                }
                                            }
                                        } else {
                                            match sym {
                                                0xFF08 => editor.handle_backspace(),
                                                0xFF0D => editor.handle_char('\n'),
                                                0xFF1B => editor.handle_escape(),
                                                0xFFFF => editor.handle_delete(),
                                                0xFF50 => editor.handle_home_end(false, is_shift),
                                                0xFF51 => editor.handle_move_cursor(-1, is_shift),
                                                0xFF53 => editor.handle_move_cursor(1, is_shift),
                                                0xFF57 => editor.handle_home_end(true, is_shift),
                                                0xFF09 => editor.handle_char('\t'),
                                                _ => {
                                                    if let Some(ch) = keysym_to_char(sym) {
                                                        editor.handle_char(ch);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            Event::ClientMessage(cm) => {
                                if let Some(del) = wm_delete {
                                    if cm.data.as_data32()[0] == del {
                                        editor.request_shutdown();
                                    }
                                }
                            }
                            Event::DestroyNotify(_) => return,
                            _ => {}
                        }
                    }
                    Ok(None) => break,
                    Err(_) => return,
                }
            }

            if got_event {
                needs_paint = true;
                active_until = Instant::now() + Duration::from_millis(180);
            }

            if editor.shutdown.is_terminated() {
                return;
            }

            let now = Instant::now();
            let dragging = editor.is_selecting_text
                || editor.richtext.is_moving_plate
                || editor.richtext.resizing_handle.is_some()
                || !matches!(editor.desk.drag_target, DragTarget::None);
            let continuous =
                !editor.splash.is_finished || editor.shutdown.is_active() || dragging || now < active_until;

            let blink_on = (editor.richtext.caret_timer.elapsed().as_millis() / 500) % 2 == 0;
            if blink_on != last_blink_on {
                last_blink_on = blink_on;
                needs_paint = true;
            }
            if now < watch_bg_until {
                needs_paint = true;
            }

            if continuous || needs_paint {
                needs_paint = false;
                let terminated = editor.render(&mut framebuffer, fb_w, fb_h, mouse_x, mouse_y);
                if terminated {
                    return;
                }

                blit_framebuffer(
                    &conn,
                    win,
                    gc,
                    root_depth,
                    &framebuffer,
                    fb_w,
                    fb_h,
                    &mut byte_scratch,
                );
                let _ = conn.flush();
            }

            if continuous {
                pace_frame(frame_start);
            } else {
                std::thread::sleep(Duration::from_millis(16));
            }
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod runner {
    pub fn run() {
        println!("The Scribe sovereign runner targets Windows and Linux X11.");
    }
}

fn main() {
    runner::run();
}