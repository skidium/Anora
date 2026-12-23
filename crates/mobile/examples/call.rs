//! Runs one bridge command and prints its answer:
//! `cargo run -p mobile --example call -- '{"cmd":"search","q":"radiohead"}'`
use std::ffi::{CStr, CString};

fn main() {
    let request = CString::new(std::env::args().nth(1).unwrap_or_default()).unwrap();
    let answer = unsafe { anora_mobile::anora_call(request.as_ptr()) };
    println!("{}", unsafe { CStr::from_ptr(answer) }.to_string_lossy());
    unsafe { anora_mobile::anora_free(answer) };
}
