//! What is on the pump, for Vitreous's window: a pipe that hands on every picture.

use std::{fs::File, io::Write, os::windows::io::FromRawHandle, ptr, sync::mpsc::Receiver};
use windows_sys::{
    Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_OUTBOUND},
        System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
        },
    },
    w,
};

/// The choice, the scene it makes now and its title, each after its length in 2 bytes; then the JPEG after its length in 4.
pub fn message(about: [&str; 3], jpeg: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(jpeg.len() + 256);
    for text in about {
        message.extend((text.len() as u16).to_le_bytes());
        message.extend(text.as_bytes());
    }
    message.extend((jpeg.len() as u32).to_le_bytes());
    message.extend(jpeg);
    message
}

/// To one window after another.
pub fn serve(messages: Receiver<Vec<u8>>) {
    let pipe = unsafe {
        CreateNamedPipeW(
            w!(r"\\.\pipe\Vitreous"),
            PIPE_ACCESS_OUTBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            1 << 18,
            0,
            0,
            ptr::null(),
        )
    };
    assert!(pipe != INVALID_HANDLE_VALUE, "{}", std::io::Error::last_os_error());
    let mut window = unsafe { File::from_raw_handle(pipe) };
    loop {
        unsafe { ConnectNamedPipe(pipe, ptr::null_mut()) }; // fails when a window was quicker, which is as good
        let _ = messages.try_recv(); // one from before
        while messages.recv().is_ok_and(|message| window.write_all(&message).is_ok()) {}
        unsafe { DisconnectNamedPipe(pipe) };
    }
}
