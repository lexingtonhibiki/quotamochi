#![cfg(windows)]

use std::{ffi::OsStr, os::windows::ffi::OsStrExt};

pub mod dialog;
pub mod fonts;
pub mod ipc;
pub mod overlay;
pub mod snap;
pub mod tray;
pub mod web;
pub mod window;

fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain([0]).collect()
}
