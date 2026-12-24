//! Serves a project's story tools to an outside agent over standard input.
use std::io::Write;
use std::process::ExitCode;

const USAGE: &str = "Usage: eidetic-story-mcp <project file> [--allow-writes]

Serves an Eidetic project's story memory over MCP on standard input and output.
It only reads unless --allow-writes is given. Writes made while Eidetic has the
project open are saved safely, but Eidetic does not show them until it next
loads the story's facts.";

fn main() -> ExitCode {
    let mut allow_writes = false;
    let mut project = None;
    for argument in std::env::args_os().skip(1) {
        match argument.to_str() {
            Some("--allow-writes") => allow_writes = true,
            Some(flag) if flag.starts_with('-') => return fail(USAGE),
            _ if project.is_none() => project = Some(std::path::PathBuf::from(argument)),
            _ => return fail(USAGE),
        }
    }
    let Some(project) = project else {
        return fail(USAGE);
    };
    let served = eidetic_server::story_memory::mcp::serve(
        &project,
        allow_writes,
        std::io::stdin().lock(),
        std::io::stdout().lock(),
    );
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => fail(&message),
    }
}

// Standard output carries the protocol, so everything else goes to the other.
fn fail(message: &str) -> ExitCode {
    let _ = writeln!(std::io::stderr(), "{message}");
    ExitCode::FAILURE
}
