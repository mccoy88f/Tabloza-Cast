# Integrare UnyCast

UnyCast è una libreria Rust per applicazioni che cercano ricevitori sulla LAN e controllano la riproduzione. L'applicazione decide quando fare la ricerca, presenta i risultati e passa alla libreria l'endpoint selezionato. La CLI serve per verifiche e diagnosi.

## Dipendenza Rust

Aggiungi il crate a un progetto che ha accesso al checkout. Per distribuire l'integrazione a un team, usa una revisione Git fissata invece del percorso locale.

```toml
[dependencies]
unycast = { path = "../tabloza-unycast/crates/unycast" }
```

| Operazione | API | Risultato |
|---|---|---|
| Ricerca | `discover(timeout)` | Snapshot con `devices` ed errori per protocollo. |
| Aggiornamenti | `watch(scan_timeout, interval)` | Worker che pubblica snapshot completi. `next_timeout` legge l'ultimo disponibile e `stop` chiude il worker. |
| Scelta | `options(device, Mode::Media)` | Endpoint e disponibilità del provider nella build corrente. |
| Verifica | `probe_media(endpoint)` | Esito del contatto con il servizio di controllo del ricevitore. |
| Avvio | `MediaSource::new(url, mime)`, `play(endpoint, &source)` | Handle `Session` legato all'endpoint e alla riproduzione avviata. |
| Controllo | `session.status()`, `session.stop()` | Stato corrente ed esito dell'arresto. |

Le operazioni di rete sono bloccanti e vanno eseguite su un worker dell'applicazione. Una `Session` può essere trasferita tra thread. Conserva l'handle fino alla chiusura e serializza i comandi che riguardano lo stesso ricevitore. Chiamare `stop()` è un'operazione esplicita. Il rilascio dell'handle non genera traffico di rete.

## Selezionare un endpoint e avviare un media

Mostra `device.name` e associa l'ID del singolo endpoint all'opzione scelta. `options` restituisce `Experimental` per i provider media disponibili e `Unsupported` per le modalità che UnyCast non può eseguire. Una sonda riuscita conferma il canale di controllo. La compatibilità di un file specifico si verifica con la riproduzione.

```rust
use std::time::Duration;
use unycast::{CastError, ErrorCode, MediaSource, Session};

fn start_selected(
    endpoint_id: &str,
    media_url: &str,
) -> Result<Session, CastError> {
    let snapshot = unycast::discover(Duration::from_secs(4));
    let endpoint = snapshot.devices.iter()
        .flat_map(|device| &device.endpoints)
        .find(|endpoint| endpoint.id == endpoint_id)
        .ok_or(CastError {
            code: ErrorCode::InvalidEndpoint,
            message: "Ricevitore non più presente",
        })?;
    let source = MediaSource::new(media_url, "video/mp4")?;
    unycast::play(endpoint, &source)
}
```

Usa `session.status()` per distinguere caricamento, riproduzione, pausa, fine, sostituzione e errore. All'arresto, `Stopped` indica un comando accettato, `AlreadyIdle` una sessione già inattiva e `SourceChanged` una sorgente o sessione sostituita. Un arresto riuscito è idempotente. Il ricevitore scarica il contenuto dall'URL HTTP(S) ricevuto. Usa un URL direttamente riproducibile, raggiungibile anche dalla TV, e passa il tipo MIME del file. Il provider Cast attuale invia media con tipo di flusso `BUFFERED`.

## Discovery e disponibilità

| Protocollo | Discovery combinata | Riproduzione tramite UnyCast |
|---|---|---|
| Google Cast | mDNS IPv4 | Default Media Receiver, file multimediali HTTP(S). |
| DLNA | SSDP IPv4 | MediaRenderer con AVTransport e descrittore HTTP su IPv4 locale. |
| AirPlay | mDNS IPv4 | Nessun provider media o mirroring in questa build. |

L'unione degli endpoint per IPv4 condiviso è un'euristica uno a uno valida nello snapshot. Gli endpoint con corrispondenze ambigue rimangono in voci distinte. Tratta gli ID come identificatori opachi e ricontrolla la presenza dell'endpoint prima di iniziare. Per ogni scansione, considera autorevoli le sparizioni solo per i protocolli che hanno risposto senza errori. Il monitor ripete scansioni periodiche. Gli aggiornamenti seguono la frequenza e la durata configurate.

Sulla LAN il provider Cast usa TLS, con prova di possesso della chiave nella connessione. L'identità del ricevitore Cast non è ancora autenticata dal provider. Usa questo percorso sperimentale su reti fidate, verso un ricevitore esplicitamente selezionato, con media privi di credenziali o token. Per DLNA, l'istanza AVTransport è condivisa e il controllo della sorgente si basa sull'URL corrente. Due controller che usano lo stesso URL possono risultare indistinguibili.

## CLI di diagnosi

```sh
cargo run --locked -p cast-cli -- discover --json --protocol all
cargo run --locked -p cast-cli -- media probe 'ENDPOINT_ID' --json
cargo run --locked -p cast-cli -- media play 'ENDPOINT_ID' 'https://example.org/demo.mp4' --mime video/mp4 --duration 15 --json
```

Copia `ENDPOINT_ID` da `devices[].endpoints[].id` e sostituisci l'URL di esempio con un file raggiungibile. `media play` stampa i cambi di stato su stderr e il risultato dello stop su stdout. Ctrl+C richiede lo stop della sessione della CLI. Se una richiesta di rete è in corso, lo stop viene eseguito appena termina.

## Node.js ed Electron

Il pacchetto `@tabloza/unycast` espone l’API tramite Node‑API, con import ESM, `require` CommonJS e dichiarazioni TypeScript. Le operazioni di rete del binding restituiscono Promise e vengono eseguite su worker. La [documentazione del pacchetto](../npm/README.md) include esempi di discovery, selezione, sessioni e monitoraggio.

In Electron, carica il binding nel main process o in un utility process con Node.js 22 o successivo. Comunica con il renderer tramite IPC e conserva gli handle `Session` nel processo che li ha creati. Se distribuisci l’app in un archivio ASAR, includi il pacchetto nativo della piattaforma e configura l’estrazione del file `.node`.

### Costruire e installare

Dalla radice del repository, con Node.js 22 o successivo, Rust e gli strumenti di compilazione della piattaforma:

```sh
npm --prefix npm run artifacts
```

Il comando compila l’addon, crea il pacchetto portabile e quello nativo in `target/npm/artifacts/<target>` e prova l’installazione con entrambi gli archivi. Per esempio, da un progetto che usa Node.js su macOS arm64:

```sh
npm install /percorso/tabloza-unycast-0.1.0.tgz /percorso/tabloza-unycast-darwin-arm64-0.1.0.tgz
```

Il workflow [npm packages](../.github/workflows/npm-packages.yml) costruisce e prova gli otto binari x64 e arm64 per macOS, Windows e Linux, con glibc e musl per Linux. L’artefatto aggregato `unycast-npm-distribution` contiene il pacchetto portabile e i pacchetti nativi. Per un rilascio, conferma licenza e accesso allo scope npm `@tabloza`, usa la stessa versione per tutti gli archivi e pubblica prima i pacchetti nativi. Il workflow produce gli archivi senza pubblicarli.
