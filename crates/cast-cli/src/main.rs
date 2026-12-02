use cast_core::CastError;
use std::process::ExitCode;
use std::time::Duration;

const USAGE: &str = "Uso: unycast discover --json [--protocol google-cast|dlna] | unycast dlna probe URL --json | unycast --help";
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(4);

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [help] if help == "--help" || help == "-h" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        [command, format] if command == "discover" && format == "--json" => {
            print_json(cast_discovery::discover_google_cast(DISCOVERY_TIMEOUT))
        }
        [command, format, option, protocol]
            if command == "discover" && format == "--json" && option == "--protocol" =>
        {
            match protocol.to_str() {
                Some("google-cast") => {
                    print_json(cast_discovery::discover_google_cast(DISCOVERY_TIMEOUT))
                }
                Some("dlna") => print_json(cast_discovery::discover_dlna(DISCOVERY_TIMEOUT)),
                _ => usage_error(),
            }
        }
        [protocol, command, url, format]
            if protocol == "dlna" && command == "probe" && format == "--json" =>
        {
            match url.to_str() {
                Some(url) => print_json(cast_dlna::probe(url)),
                None => usage_error(),
            }
        }
        _ => usage_error(),
    }
}

fn usage_error() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

fn print_json(result: Result<impl serde::Serialize, CastError>) -> ExitCode {
    match result {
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
