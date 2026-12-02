use std::process::ExitCode;
use std::time::Duration;

const USAGE: &str = "Uso: tabloza-cast discover --json | tabloza-cast --help";

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [help] if help == "--help" || help == "-h" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        [command, format] if command == "discover" && format == "--json" => {
            match cast_discovery::discover_google_cast(Duration::from_secs(4)) {
                Ok(devices) => match serde_json::to_string_pretty(&devices) {
                    Ok(json) => {
                        println!("{json}");
                        ExitCode::SUCCESS
                    }
                    Err(_) => {
                        eprintln!("Impossibile serializzare i risultati.");
                        ExitCode::FAILURE
                    }
                },
                Err(error) => {
                    eprintln!("{:?}: {error}", error.code);
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
