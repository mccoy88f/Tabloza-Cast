use cast_core::{CastError, ErrorCode};
use std::ffi::OsStr;
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::Duration;

const USAGE: &str = "Uso: unycast discover --json [--protocol google-cast|dlna] | unycast dlna probe URL --json\n     unycast dlna play URL_DESCRITTORE URL_MEDIA --duration SECONDI [--mime TIPO] --json\n     unycast --help";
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
        [
            protocol,
            command,
            descriptor,
            media,
            option,
            duration,
            rest @ ..,
        ] if protocol == "dlna" && command == "play" && option == "--duration" => match rest {
            [format] if format == "--json" => run_play(descriptor, media, duration, None),
            [mime_option, mime, format] if mime_option == "--mime" && format == "--json" => {
                let Some(mime) = mime.to_str() else {
                    return usage_error();
                };
                run_play(descriptor, media, duration, Some(mime))
            }
            _ => usage_error(),
        },
        _ => usage_error(),
    }
}

fn run_play(descriptor: &OsStr, media: &OsStr, duration: &OsStr, mime: Option<&str>) -> ExitCode {
    let seconds = duration
        .to_str()
        .and_then(|duration| duration.parse::<u64>().ok())
        .filter(|seconds| (1..=3600).contains(seconds));
    match (descriptor.to_str(), media.to_str(), seconds) {
        (Some(descriptor), Some(media), Some(seconds)) => print_json(play_for(
            descriptor,
            media,
            Duration::from_secs(seconds),
            mime,
        )),
        _ => usage_error(),
    }
}

fn play_for(
    descriptor: &str,
    media: &str,
    duration: Duration,
    mime: Option<&str>,
) -> Result<cast_dlna::StopOutcome, CastError> {
    let (interrupt, signal) = mpsc::sync_channel(1);
    ctrlc::set_handler(move || {
        let _ = interrupt.try_send(());
    })
    .map_err(|_| CastError {
        code: ErrorCode::Internal,
        message: "Impossibile registrare l’handler di Ctrl+C.",
    })?;

    let mut playback = match mime {
        Some(mime) => cast_dlna::play_with_mime(descriptor, media, mime)?,
        None => cast_dlna::play(descriptor, media)?,
    };
    eprintln!(
        "Comando Play accettato. Controllo stop tra {} secondi o con Ctrl+C.",
        duration.as_secs()
    );
    let _ = signal.recv_timeout(duration);
    playback.stop()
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
