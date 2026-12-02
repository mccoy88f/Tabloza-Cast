use cast_core::{CastError, ErrorCode};
use std::ffi::OsStr;
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const USAGE: &str = "Uso: unycast discover --json [--protocol google-cast|dlna|airplay|all]\n     unycast media probe ENDPOINT_ID --json\n     unycast media play ENDPOINT_ID URL_MEDIA --mime TIPO --duration SECONDI --json\n     unycast dlna probe URL --json\n     unycast dlna play URL_DESCRITTORE URL_MEDIA --duration SECONDI [--mime TIPO] --json\n     unycast --help";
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
                Some("airplay" | "air-play") => {
                    print_json(cast_discovery::discover_airplay(DISCOVERY_TIMEOUT))
                }
                Some("all") => print_json(Ok(unycast::discover(DISCOVERY_TIMEOUT))),
                _ => usage_error(),
            }
        }
        [media, probe, id, format]
            if media == "media" && probe == "probe" && format == "--json" =>
        {
            match id.to_str() {
                Some(id) => print_json(find_endpoint(id).and_then(|endpoint| {
                    unycast::probe_media(&endpoint)?;
                    Ok(serde_json::json!({"reachable": true, "protocol": endpoint.protocol}))
                })),
                None => usage_error(),
            }
        }
        [
            media,
            play,
            id,
            url,
            mime_flag,
            mime,
            duration_flag,
            duration,
            format,
        ] if media == "media"
            && play == "play"
            && mime_flag == "--mime"
            && duration_flag == "--duration"
            && format == "--json" =>
        {
            match (
                id.to_str(),
                url.to_str(),
                mime.to_str(),
                parse_duration(duration),
            ) {
                (Some(id), Some(url), Some(mime), Some(duration)) => {
                    print_json(play_media(id, url, mime, duration))
                }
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
    match (
        descriptor.to_str(),
        media.to_str(),
        parse_duration(duration),
    ) {
        (Some(descriptor), Some(media), Some(duration)) => {
            print_json(play_for(descriptor, media, duration, mime))
        }
        _ => usage_error(),
    }
}

fn parse_duration(duration: &OsStr) -> Option<Duration> {
    duration
        .to_str()?
        .parse::<u64>()
        .ok()
        .filter(|seconds| (1..=3600).contains(seconds))
        .map(Duration::from_secs)
}

fn interrupt_signal() -> Result<mpsc::Receiver<()>, CastError> {
    let (interrupt, signal) = mpsc::sync_channel(1);
    ctrlc::set_handler(move || {
        let _ = interrupt.try_send(());
    })
    .map_err(|_| CastError {
        code: ErrorCode::Internal,
        message: "Impossibile registrare l’handler di Ctrl+C.",
    })?;
    Ok(signal)
}

fn find_endpoint(id: &str) -> Result<unycast::Endpoint, CastError> {
    let snapshot = unycast::discover(DISCOVERY_TIMEOUT);
    for failure in snapshot.errors {
        eprintln!("{:?}: {}", failure.protocol, failure.error);
    }
    snapshot
        .devices
        .into_iter()
        .flat_map(|device| device.endpoints)
        .find(|endpoint| endpoint.id == id)
        .ok_or(CastError {
            code: ErrorCode::InvalidEndpoint,
            message: "L’endpoint selezionato non è presente nella discovery corrente.",
        })
}

fn play_media(
    id: &str,
    url: &str,
    mime: &str,
    duration: Duration,
) -> Result<unycast::StopOutcome, CastError> {
    let media = unycast::MediaSource::new(url, mime)?;
    let signal = interrupt_signal()?;
    let endpoint = find_endpoint(id)?;
    if signal.try_recv().is_ok() {
        return Ok(unycast::StopOutcome::AlreadyIdle);
    }
    let mut session = unycast::play(&endpoint, &media)?;
    let deadline = Instant::now() + duration;
    let mut last_status = None;
    let mut last_error = None;
    loop {
        if signal.try_recv().is_ok() || Instant::now() >= deadline {
            break;
        }
        match session.status() {
            Ok(status) => {
                last_error = None;
                if last_status != Some(status) {
                    let state =
                        serde_json::to_value(status).expect("playback state is serializable");
                    eprintln!(
                        "Stato riproduzione: {}",
                        state.as_str().unwrap_or("unknown")
                    );
                    last_status = Some(status);
                }
            }
            Err(error) if last_error != Some(error.code) => {
                eprintln!("{:?}: {error}", error.code);
                last_error = Some(error.code);
            }
            Err(_) => {}
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if signal
            .recv_timeout(remaining.min(Duration::from_secs(1)))
            .is_ok()
        {
            break;
        }
    }
    session.stop()
}

fn play_for(
    descriptor: &str,
    media: &str,
    duration: Duration,
    mime: Option<&str>,
) -> Result<cast_dlna::StopOutcome, CastError> {
    let signal = interrupt_signal()?;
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
