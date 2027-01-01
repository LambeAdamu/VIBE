//! Foreground-window tracking. Every TICK the focused window is checked; a
//! minute counts for a tool once that tool was in front for COUNT_AFTER
//! seconds of it, and nothing counts after IDLE_MS without keyboard or mouse
//! input.

use crate::db;
use rusqlite::Connection;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const TICK_SECS: u32 = 2;
const COUNT_AFTER: u32 = 20;
pub const IDLE_MS: u32 = 5 * 60_000;

const TERMINALS: [&str; 12] = [
    "windowsterminal.exe",
    "wt.exe",
    "openconsole.exe",
    "conhost.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "alacritty.exe",
    "wezterm-gui.exe",
    "mintty.exe",
    "tabby.exe",
    "warp.exe",
];

/// Which tool, if any, a focused window belongs to.
pub fn classify(exe: &str, title: &str) -> Option<&'static str> {
    match exe {
        "claude.exe" => Some("claude"),
        "grok bot.exe" => Some("grokbot"),
        e if TERMINALS.contains(&e) => {
            let t = title.to_lowercase();
            if t.contains("opencode") {
                Some("opencode")
            } else if t.contains("claude") || title.starts_with('\u{2733}') {
                // Claude Code titles its terminal with a ✳ prefix.
                Some("claude")
            } else {
                None
            }
        }
        _ => None,
    }
}

#[cfg(windows)]
mod win {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId};

    /// (lower-case exe name, window title) of the focused window.
    pub fn foreground() -> Option<(String, String)> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() {
                return None;
            }
            let mut tbuf = [0u16; 512];
            let n = GetWindowTextW(hwnd, tbuf.as_mut_ptr(), tbuf.len() as i32);
            let title = String::from_utf16_lossy(&tbuf[..n.max(0) as usize]);

            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 {
                return None;
            }
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return Some((String::new(), title));
            }
            let mut pbuf = [0u16; 1024];
            let mut len = pbuf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, pbuf.as_mut_ptr(), &mut len);
            CloseHandle(h);
            let path = if ok != 0 { String::from_utf16_lossy(&pbuf[..len as usize]) } else { String::new() };
            let exe = path.rsplit('\\').next().unwrap_or("").to_lowercase();
            Some((exe, title))
        }
    }

    pub fn idle_ms() -> u32 {
        unsafe {
            let mut lii = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
            if GetLastInputInfo(&mut lii) == 0 {
                return 0;
            }
            GetTickCount().wrapping_sub(lii.dwTime)
        }
    }
}

#[cfg(not(windows))]
mod win {
    pub fn foreground() -> Option<(String, String)> {
        None
    }
    pub fn idle_ms() -> u32 {
        0
    }
}

pub fn run(db: Arc<Mutex<Connection>>, current: Arc<Mutex<Option<&'static str>>>) {
    let mut seconds: HashMap<(&'static str, i64), u32> = HashMap::new();
    loop {
        std::thread::sleep(Duration::from_secs(TICK_SECS as u64));
        let tool = if win::idle_ms() < IDLE_MS {
            win::foreground().and_then(|(exe, title)| classify(&exe, &title))
        } else {
            None
        };
        *current.lock().unwrap() = tool;

        let minute = chrono::Utc::now().timestamp() / 60;
        if let Some(tool) = tool {
            let s = seconds.entry((tool, minute)).or_insert(0);
            let before = *s;
            *s += TICK_SECS;
            if before < COUNT_AFTER && *s >= COUNT_AFTER {
                let mut c = db.lock().unwrap();
                let _ = db::mark_spans(&mut c, tool, &[(minute, minute)]);
            }
        }
        seconds.retain(|&(_, m), _| m >= minute - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::classify;

    #[test]
    fn recognises_tools() {
        assert_eq!(classify("claude.exe", "Claude"), Some("claude"));
        assert_eq!(classify("cursor.exe", "main.rs - vibe - Cursor"), None);
        assert_eq!(classify("grok bot.exe", "Grok Bot"), Some("grokbot"));
        assert_eq!(classify("windowsterminal.exe", "opencode"), Some("opencode"));
        assert_eq!(classify("pwsh.exe", "\u{2733} Fix login bug"), Some("claude"));
        assert_eq!(classify("windowsterminal.exe", "PowerShell"), None);
        assert_eq!(classify("chrome.exe", "Claude - Google Chrome"), None);
    }
}
