//! Own the hidden Win32 notification window on a dedicated message loop.
use std::{
    cell::RefCell,
    mem::{size_of, zeroed},
    ptr::null_mut,
    sync::mpsc::{Receiver, Sender, channel},
};
use windows_sys::Win32::{
    Foundation::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Input::KeyboardAndMouse::GetAsyncKeyState, Shell::*, WindowsAndMessaging::*},
};
const MSG_TRAY: u32 = WM_APP + 10;
type Bridge = (Sender<u32>, eframe::egui::Context);
thread_local! {static UI:RefCell<Option<Bridge>>=const{RefCell::new(None)};}
pub struct Tray {
    pub rx: Receiver<u32>,
    window: usize,
}
pub fn held(vk: i32) -> bool {
    // Only read the high (currently held) bit of the configured PTT key.
    unsafe { GetAsyncKeyState(vk) < 0 }
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn send(cmd: u32) {
    UI.with(|ui| {
        if let Some((tx, ctx)) = ui.borrow().as_ref() {
            let _ = tx.send(cmd);
            ctx.request_repaint();
        }
    });
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // All handles belong to this window's message thread. Menu strings remain
    // valid throughout each call and Windows copies them when adding the item.
    unsafe {
        if msg == MSG_TRAY {
            match l as u32 {
                WM_LBUTTONUP => send(1),
                WM_RBUTTONUP => {
                    let menu = CreatePopupMenu();
                    if menu.is_null() {
                        return 0;
                    }
                    for (n, title) in [
                        (1, "Show Nakamas"),
                        (2, "Mute microphone"),
                        (3, "Leave room"),
                    ] {
                        AppendMenuW(menu, MF_STRING, n, wide(title).as_ptr());
                    }
                    let mut pos: POINT = zeroed();
                    GetCursorPos(&mut pos);
                    SetForegroundWindow(hwnd);
                    let command = TrackPopupMenu(
                        menu,
                        TPM_RETURNCMD | TPM_RIGHTBUTTON,
                        pos.x,
                        pos.y,
                        0,
                        hwnd,
                        null_mut(),
                    );
                    DestroyMenu(menu);
                    if command > 0 {
                        send(command as u32);
                    }
                }
                _ => {}
            }
            return 0;
        }
        if msg == WM_DESTROY {
            let icon = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                ..zeroed()
            };
            Shell_NotifyIconW(NIM_DELETE, &icon);
            PostQuitMessage(0);
            return 0;
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
}
impl Tray {
    pub fn new(ctx: eframe::egui::Context) -> Self {
        let (tx, rx) = channel();
        let (ready, handle) = channel();
        std::thread::spawn(move || {
            UI.with(|ui| *ui.borrow_mut() = Some((tx, ctx)));
            // Win32 class name and callback outlive the window, and the HWND is sent
            // to the owner only for posting WM_CLOSE during shutdown.
            unsafe {
                let name = wide("NakamasNotification");
                let module = GetModuleHandleW(null_mut());
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(proc),
                    hInstance: module,
                    lpszClassName: name.as_ptr(),
                    ..zeroed()
                };
                RegisterClassW(&wc);
                let window = CreateWindowExW(
                    0,
                    name.as_ptr(),
                    name.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    module,
                    null_mut(),
                );
                if window.is_null() {
                    return;
                }
                let mut icon = NOTIFYICONDATAW {
                    cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: window,
                    uID: 1,
                    uCallbackMessage: MSG_TRAY,
                    uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                    hIcon: LoadIconW(module, 1usize as *const u16),
                    ..zeroed()
                };
                icon.szTip[..8].copy_from_slice(&wide("Nakamas"));
                Shell_NotifyIconW(NIM_ADD, &icon);
                let _ = ready.send(window as usize);
                let mut msg: MSG = zeroed();
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        });
        Self {
            rx,
            window: handle.recv().unwrap_or_default(),
        }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        if self.window != 0 {
            unsafe {
                PostMessageW(self.window as HWND, WM_CLOSE, 0, 0);
            }
        }
    }
}
