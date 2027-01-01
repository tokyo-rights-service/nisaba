#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
#[macro_use]
extern crate nisaba;

#[cfg_attr(target_os = "macos", allow(dead_code))]
mod bridge;
mod destination;
mod file_ops;
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod metrics;
#[cfg(target_os = "macos")]
#[path = "input/multi.rs"]
#[allow(dead_code)]
mod multi;
mod profile;
#[cfg(target_os = "macos")]
use profile as placement;
#[cfg(target_os = "macos")]
use profile as settings;
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod find_scan;
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod folders;
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod grep;
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod key_store;
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod keymap;
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod macro_store;
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod rows;
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod transfer;

#[cfg_attr(target_os = "macos", allow(dead_code))]
// Retain the original name separately from any translated label. A real file
// can have exactly the same name as the default title in any language.
enum TabTitle {
    File(String),
    Recovered(String),
    Untitled,
}

impl std::fmt::Display for TabTitle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::File(name) => f.write_str(name),
            Self::Untitled => f.write_str(tr!("新規メモ", "New note", "新建笔记", "새 메모")),
            Self::Recovered(n) => f.write_str(&trf!(
                "救出・{n}",
                "Recovered · {n}",
                "已恢复 · {n}",
                "복구됨 · {n}"
            )),
        }
    }
}

fn bridge_hmac(key: &[u8], data: &[u8]) -> [u8; 32] {
    use hmac::{Hmac, KeyInit, Mac};
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().into()
}

#[cfg(not(target_os = "macos"))]
include!("main.rs");

#[cfg(target_os = "macos")]
#[path = "../macos/backend.rs"]
mod backend;

#[cfg(target_os = "macos")]
fn main() {
    unsafe extern "C" {
        fn nisaba_run();
    }
    // SAFETY: the executable starts AppKit once, on the process main thread.
    unsafe { nisaba_run() }
}
