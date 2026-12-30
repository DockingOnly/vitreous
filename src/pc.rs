//! What this PC and the Claude sessions on it are doing.

use std::{
    env, fs, mem, ptr,
    path::Path,
    time::{Duration, SystemTime},
};
use windows_sys::{Win32::{
    Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError},
    System::{
        SystemInformation::GetTickCount,
        Threading::{
            CreateMutexW, GetCurrentProcess, NORMAL_PRIORITY_CLASS, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, SetPriorityClass,
        },
    },
    UI::{
        Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
        Shell::{QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState},
    },
}, w};

/// The most urgent first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Claude {
    NeedsYou,
    /// A session finished less than 20 seconds ago.
    Done,
    Working,
    Quiet,
}

/// Claude Code keeps a file for each running session, named after its process, with the same status
/// that `claude agents --json` prints: busy, waiting (for an answer or an approval) or idle.
pub fn claude() -> Claude {
    let sessions = Path::new(&env::var_os("USERPROFILE").unwrap()).join(r".claude\sessions");
    let files = fs::read_dir(sessions).into_iter().flatten().flatten();
    files.filter_map(|file| session(&file.path())).min().unwrap_or(Claude::Quiet)
}

fn session(file: &Path) -> Option<Claude> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, file.file_stem()?.to_str()?.parse().ok()?) };
    if process.is_null() {
        return None; // a session that crashed leaves its file
    }
    unsafe { CloseHandle(process) };
    let text = fs::read_to_string(file).ok()?;
    Some(match field(&text, "status")? {
        "waiting" => Claude::NeedsYou,
        "busy" => Claude::Working,
        _ => {
            let since = Duration::from_millis(field(&text, "statusUpdatedAt")?.parse().ok()?);
            let ago = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH + since).unwrap_or_default();
            if ago < Duration::from_secs(20) { Claude::Done } else { Claude::Quiet }
        }
    })
}

fn field<'a>(json: &'a str, name: &str) -> Option<&'a str> {
    let value = json.split_once(&format!("\"{name}\":"))?.1;
    Some(value.split([',', '}']).next()?.trim().trim_matches('"'))
}

/// Whether this is the only player. Windows takes the mark away when it ends.
pub fn first() -> bool {
    unsafe {
        CreateMutexW(ptr::null(), 0, w!("Vitreous"));
        GetLastError() != ERROR_ALREADY_EXISTS
    }
}

/// Task Scheduler starts programs below normal, where pictures come late whenever something else is busy.
pub fn keep_up() {
    assert!(unsafe { SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS) } != 0, "{}", std::io::Error::last_os_error());
}

/// Whether a game or anything else fills the screen.
pub fn full_screen() -> bool {
    let mut state = 0;
    unsafe { SHQueryUserNotificationState(&mut state) };
    state == QUNS_BUSY || state == QUNS_RUNNING_D3D_FULL_SCREEN
}

/// How long nobody has touched the mouse or keyboard.
pub fn untouched() -> Duration {
    let mut last = LASTINPUTINFO { cbSize: mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe {
        GetLastInputInfo(&mut last);
        Duration::from_millis(GetTickCount().wrapping_sub(last.dwTime).into())
    }
}
