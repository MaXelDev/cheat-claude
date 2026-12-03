// Sans console sous Windows (appli de fond).
#![cfg_attr(windows, windows_subsystem = "windows")]

mod claude;
mod common;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
fn main() -> gtk::glib::ExitCode {
    linux::main()
}

#[cfg(windows)]
fn main() {
    windows::main()
}
