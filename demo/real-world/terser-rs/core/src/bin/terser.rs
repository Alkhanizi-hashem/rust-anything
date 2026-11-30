//! `bin/terser`: reads files or stdin, writes stdout or `-o`, exits like the original.
use terser_core::commander::Io;

#[cfg(feature = "mimalloc")]
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    // `run_cli`'s `match` over every option needs more than a Windows main thread's 1 MB when
    // unoptimized, so it runs on a thread with a stack of its own (docs/pitfalls.md); the large size
    // lets the recursive walkers of the compressor take a 20,000-term `a+a+...` that Terser itself
    // rejects with a RangeError.
    let child = std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(|| {
            // the process exits when the command is done: no need to take the trees apart
            terser_core::scope::set_release_enabled(false);
            if std::env::var_os("TERSER_RS_TRACE_FILE").is_some() {
                terser_core::jsvalue::trace_start();
            }
            let io = Io::real();
            let args = terser_core::cli::argv_from_os();
            let code = terser_core::cli::run_cli(&io, &args);
            if let Ok(path) = std::env::var("TERSER_RS_TRACE_FILE") {
                let lines = terser_core::jsvalue::trace_take();
                // the original's hook appends line by line, so no line means no file
                if !lines.is_empty() {
                    let _ = std::fs::write(path, lines.join("\n"));
                }
            }
            code
        });
    let code = match child {
        Ok(h) => h.join().unwrap_or(1),
        Err(_) => 1,
    };
    std::process::exit(code);
}
