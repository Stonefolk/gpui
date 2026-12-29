use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::Cell;
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT},
    Graphics::Gdi::ClientToScreen,
    UI::{
        Input::{KeyboardAndMouse::GetFocus, *},
        WindowsAndMessaging::*,
    },
};

thread_local! {
    static LOCK: Cell<Option<(HWND, [f32; 2])>> = const { Cell::new(None) };
}

pub struct PointerLock {
    hwnd: HWND,
    origin: POINT,
}

fn register(hwnd: HWND, flags: RAWINPUTDEVICE_FLAGS) -> windows::core::Result<()> {
    let mouse = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 2,
        dwFlags: flags,
        hwndTarget: hwnd,
    };
    unsafe { RegisterRawInputDevices(&[mouse], size_of::<RAWINPUTDEVICE>() as u32) }
}

impl PointerLock {
    pub fn acquire(window: &gpui::Window) -> Option<Self> {
        let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(window).ok()?.as_raw()
        else {
            return None;
        };
        let hwnd = HWND(raw.hwnd.get() as _);
        let mut origin = POINT::default();
        let mut client = RECT::default();
        unsafe {
            if LOCK.get().is_some() || GetFocus() != hwnd || GetForegroundWindow() != hwnd {
                return None;
            }
            GetCursorPos(&mut origin).ok()?;
            GetClientRect(hwnd, &mut client).ok()?;
            let mut center = POINT {
                x: client.right / 2,
                y: client.bottom / 2,
            };
            ClientToScreen(hwnd, &mut center).ok().ok()?;
            let clip = RECT {
                left: center.x,
                right: center.x + 1,
                top: center.y,
                bottom: center.y + 1,
            };
            register(hwnd, RAWINPUTDEVICE_FLAGS::default()).ok()?;
            if ClipCursor(Some(&clip)).is_err() {
                let _ = register(HWND::default(), RIDEV_REMOVE);
                return None;
            }
            ShowCursor(false);
        }
        LOCK.set(Some((hwnd, [0.; 2])));
        Some(Self { hwnd, origin })
    }

    pub fn take_motion(&self) -> Option<[f32; 2]> {
        let (hwnd, delta) = LOCK.get()?;
        if hwnd != self.hwnd {
            return None;
        }
        LOCK.set(Some((hwnd, [0.; 2])));
        Some(delta)
    }
}

pub(crate) fn motion(hwnd: HWND, lparam: LPARAM) {
    let Some((owner, [x, y])) = LOCK.get() else {
        return;
    };
    if hwnd != owner {
        return;
    }
    let mut input = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    unsafe {
        let read = GetRawInputData(
            HRAWINPUT(lparam.0 as _),
            RID_INPUT,
            Some((&raw mut input).cast()),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        );
        if read != size_of::<RAWINPUT>() as u32 || input.header.dwType != RIM_TYPEMOUSE.0 {
            return;
        }
        let mouse = input.data.mouse;
        if mouse.usFlags.0 & MOUSE_MOVE_ABSOLUTE.0 == 0 {
            LOCK.set(Some((
                hwnd,
                [x + mouse.lLastX as f32, y + mouse.lLastY as f32],
            )));
        }
    }
}

pub(crate) fn release(hwnd: HWND) {
    if LOCK.get().is_some_and(|(owner, _)| owner == hwnd) {
        LOCK.set(None);
        let _ = register(HWND::default(), RIDEV_REMOVE);
        unsafe {
            let _ = ClipCursor(None);
            ShowCursor(true);
        }
    }
}

impl Drop for PointerLock {
    fn drop(&mut self) {
        if LOCK.get().is_some_and(|(owner, _)| owner == self.hwnd) {
            release(self.hwnd);
            unsafe {
                let _ = SetCursorPos(self.origin.x, self.origin.y);
            }
        }
    }
}
