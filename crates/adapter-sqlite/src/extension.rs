use std::ffi::{c_char, c_int};
use std::sync::Once;

use rusqlite::ffi::{sqlite3, sqlite3_api_routines, sqlite3_auto_extension};

type EntryPoint = unsafe extern "C" fn(*mut sqlite3, *mut *mut c_char, *const sqlite3_api_routines) -> c_int;

// Every connection opened afterwards has sqlite-vec, so this comes before any of them.
#[allow(unsafe_code)]
pub(crate) fn register() {
    static REGISTERED: Once = Once::new();
    REGISTERED.call_once(|| {
        // SAFETY: the symbol is SQLite's extension entry point, declared without arguments by the binding.
        unsafe {
            let init = std::mem::transmute::<*const (), EntryPoint>(sqlite_vec::sqlite3_vec_init as *const ());
            sqlite3_auto_extension(Some(init));
        }
    });
}
