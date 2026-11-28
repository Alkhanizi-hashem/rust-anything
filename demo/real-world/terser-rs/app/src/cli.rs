use std::ffi::OsString;

use clap::{Arg, ArgAction, Command, value_parser};

/// The command `units::dispatch` gets when argv names no subcommand.
pub const ROOT: &str = "terser";

fn rest() -> Arg {
    Arg::new("args")
        .num_args(0..)
        .trailing_var_arg(true)
        .allow_hyphen_values(true)
        .value_parser(value_parser!(OsString))
}

/// Routes argv to a command. Anything this parser rejects runs the original, so it never
/// has to match every way the original accepts its arguments.
pub fn command() -> Command {
    Command::new(ROOT)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            Arg::new("comments")
                .long("comments")
                .action(ArgAction::Count),
        )
        .arg(Arg::new("ecma").long("ecma").action(ArgAction::Count))
        .arg(Arg::new("format").long("format").action(ArgAction::Count))
        .arg(Arg::new("help").long("help").action(ArgAction::Count))
        .arg(
            Arg::new("keep-fnames")
                .long("keep-fnames")
                .action(ArgAction::Count),
        )
        .arg(
            Arg::new("mangle-props")
                .long("mangle-props")
                .action(ArgAction::Count),
        )
        .arg(Arg::new("module").long("module").action(ArgAction::Count))
        .arg(
            Arg::new("safari10")
                .long("safari10")
                .action(ArgAction::Count),
        )
        .arg(Arg::new("short-b").short('b').action(ArgAction::Count))
        .arg(Arg::new("short-c").short('c').action(ArgAction::Count))
        .arg(Arg::new("short-m").short('m').action(ArgAction::Count))
        .arg(Arg::new("timings").long("timings").action(ArgAction::Count))
        .arg(
            Arg::new("toplevel")
                .long("toplevel")
                .action(ArgAction::Count),
        )
        .arg(Arg::new("version").long("version").action(ArgAction::Count))
        .arg(rest())
}
