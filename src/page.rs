//! `files` in a web page. There are no files, so reading and writing fail with a reason. Rust's own library stops the whole
//! program where a page has no answer at all, so these few are given here.
pub use crate::files::*;

pub fn temp_folder() -> String {
    "/tmp".into()
}
pub fn process_id() -> i64 {
    1
}
/// Without the file beside it, whose name needs the number of the process
pub fn save_bytes(path: &str, b: &[u8]) -> Result<(), String> {
    write_bytes(path, b)
}
