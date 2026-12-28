use crate::config;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VK_F23, VK_LSHIFT, VK_LWIN, VK_RCONTROL};
use windows_sys::Win32::UI::WindowsAndMessaging::{CallNextHookEx, GetMessageW, SetWindowsHookExW, UnhookWindowsHookEx, KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLKHF_UP, MSG, WH_KEYBOARD_LL};

static TEST_LOG: Mutex<Option<std::fs::File>> = Mutex::new(None);

unsafe extern "system" fn test_proc(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        let k = &*(l as *const KBDLLHOOKSTRUCT);
        if let Ok(mut g) = TEST_LOG.lock() {
            if let Some(f) = g.as_mut() {
                let _ = write!(
                    f,
                    "{}  vk=0x{:02X} scan=0x{:02X} {} {}{}\r\n",
                    chrono::Local::now().format("%H:%M:%S%.3f"),
                    k.vkCode,
                    k.scanCode,
                    if k.flags & LLKHF_UP != 0 { "up  " } else { "down" },
                    if k.flags & 1 != 0 { "extended " } else { "" },
                    if k.flags & LLKHF_INJECTED != 0 { "injected" } else { "" },
                );
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, w, l)
}

/// Logs every key event for `secs` seconds to keytest.log, to see what a special key (like Copilot) sends.
pub fn keytest(secs: u64) {
    let path = config::data_dir().join("keytest.log");
    *TEST_LOG.lock().unwrap() = std::fs::File::create(&path).ok();
    let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(test_proc), std::ptr::null_mut(), 0) };
    if hook.is_null() {
        return;
    }
    let end = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    while std::time::Instant::now() < end {
        crate::tray::pump_messages();
        crate::tray::wait_for_messages(50);
    }
    unsafe { UnhookWindowsHookEx(hook) };
    *TEST_LOG.lock().unwrap() = None;
}

pub static REMAP_ON: AtomicBool = AtomicBool::new(false);

// Marks our own SendInput events so the hook lets them through untouched.
const MARK: usize = 0x5744_4F47;
// An unassigned key, pressed before Win is released so Windows doesn't open Start.
const MASK_VK: u16 = 0xE8;

struct Remap {
    win_down: bool,
    shift_down: bool,
    active: bool,
    swallow_win_up: bool,
    swallow_shift_up: bool,
}

static REMAP: Mutex<Remap> = Mutex::new(Remap { win_down: false, shift_down: false, active: false, swallow_win_up: false, swallow_shift_up: false });

fn key(vk: u16, scan: u16, up: bool, extended: bool) -> INPUT {
    let mut flags = 0;
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: MARK } } }
}

fn send(inputs: &[INPUT]) {
    unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
}

/// The Copilot key sends Win+Shift+F23. While it's held, this releases the Win and Shift it pressed
/// and holds Right Ctrl instead, then drops the Win/Shift releases the key sends at the end.
unsafe extern "system" fn remap_proc(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code < 0 {
        return CallNextHookEx(std::ptr::null_mut(), code, w, l);
    }
    let k = &*(l as *const KBDLLHOOKSTRUCT);
    if k.flags & LLKHF_INJECTED != 0 && k.dwExtraInfo == MARK {
        return CallNextHookEx(std::ptr::null_mut(), code, w, l);
    }
    let up = k.flags & LLKHF_UP != 0;
    let vk = k.vkCode as u16;
    let Ok(mut s) = REMAP.lock() else { return CallNextHookEx(std::ptr::null_mut(), code, w, l) };
    let enabled = REMAP_ON.load(Ordering::Relaxed);

    match vk {
        VK_LWIN => {
            if up && s.swallow_win_up {
                s.swallow_win_up = false;
                s.win_down = false;
                return 1;
            }
            s.win_down = !up;
        }
        VK_LSHIFT => {
            if up && s.swallow_shift_up {
                s.swallow_shift_up = false;
                s.shift_down = false;
                return 1;
            }
            s.shift_down = !up;
        }
        VK_F23 if enabled || s.active => {
            if up {
                s.active = false;
                send(&[key(VK_RCONTROL, 0x1D, true, true)]);
            } else {
                let mut out = vec![];
                if !s.active {
                    s.active = true;
                    if s.shift_down {
                        out.push(key(VK_LSHIFT, 0x2A, true, false));
                        s.swallow_shift_up = true;
                    }
                    if s.win_down {
                        out.push(key(MASK_VK, 0, false, false));
                        out.push(key(MASK_VK, 0, true, false));
                        out.push(key(VK_LWIN, 0x5B, true, true));
                        s.swallow_win_up = true;
                    }
                }
                out.push(key(VK_RCONTROL, 0x1D, false, true));
                send(&out);
            }
            return 1;
        }
        _ => {}
    }
    CallNextHookEx(std::ptr::null_mut(), code, w, l)
}

/// Starts the hook on its own thread. A low-level hook is skipped by Windows if its thread is slow
/// to answer, so it can't share the tray thread, which waits on check runs and file reads.
pub fn start_remap_thread() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| unsafe {
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(remap_proc), std::ptr::null_mut(), 0);
        if hook.is_null() {
            crate::state::log("ERROR", "Copilot key remap could not start (keyboard hook refused)");
            STARTED.store(false, Ordering::SeqCst);
            return;
        }
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {}
        UnhookWindowsHookEx(hook);
    });
}
