//! `tag_check < tags.txt`: one line per tag, `1` when `is_structurally_valid_language_tag` accepts it.
use std::io::BufRead;
fn main() {
    for l in std::io::stdin().lock().lines().map_while(Result::ok) {
        println!(
            "{}",
            u8::from(terser_core::js_builtins::is_structurally_valid_language_tag(&l))
        );
    }
}
