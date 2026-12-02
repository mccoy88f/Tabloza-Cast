# Stato del progetto

**2 dicembre 2026 · Primo incremento M0–M1**

| Area | Stato | Evidenza |
| --- | --- | --- |
| API Rust | Disponibile | Il crate `unycast` espone ricerca, snapshot periodici, scelta dell’endpoint, sonda e sessioni media. |
| Discovery Google Cast | Verificata sulla LAN | La CLI rileva la BRAVIA e i ricevitori Google Home via mDNS IPv4. |
| SSDP / DLNA | Discovery, sonda e riproduzione sperimentale implementate, hardware `not-tested` | Test UDP e SOAP su loopback, inclusi avvio, metadati DIDL-Lite, stop idempotente e cambio sorgente. |
| Google Cast media | Sperimentale | Sonda verificata sulla BRAVIA. Il ciclo LOAD, stato e STOP è coperto da una prova TLS su loopback. |
| AirPlay | Discovery mDNS IPv4 | Rilevato il ricevitore del Mac. La riproduzione e il mirroring AirPlay restano aperti. |
| npm ed Electron | Binding e pipeline disponibili | Il pacchetto espone ESM, CommonJS e TypeScript. La [guida di integrazione](integrazione.md) descrive compilazione, installazione e IPC. |

Verifica locale su Linux x86_64 con Rust 1.91.1. Formattazione, Clippy, build con lockfile e tre test passati. La CLI ha chiuso correttamente la finestra di ricerca e prodotto un array JSON vuoto nel cloud. La scadenza TTL sulla rete reale e il supporto su Windows, macOS e TV restano da verificare.

Il repository GitHub esistente è `mccoy88f/Tabloza-UnyCast`. La licenza MIT è proposta e resta da confermare il titolare per l’avviso di copyright.

## Prototipo pagina evento

Il repository contiene un sender Chrome e un Custom Web Receiver con una pagina evento demo isolata. I test del contratto usano un canale simulato. Il percorso su TV e l’arresto di una sessione reale restano `not-tested`, in attesa di App ID, hosting e ricevitore fisico. Electron resta da integrare.

Verificati tre test Rust e cinque test JavaScript, incluso lo stop della sola sessione avviata dal controller simulato.

## Build release e discovery SSDP

Su Linux x86_64 sono passati formattazione, Clippy, sei test Rust e cinque test JavaScript. La build release con lockfile ha prodotto la CLI `unycast`. Lo smoke test mDNS e SSDP ha restituito due array JSON vuoti nell’ambiente cloud. La prova UDP automatica usa un ricevitore simulato su loopback.

## Media DLNA sperimentale

Su Linux x86_64 sono passati formattazione, Clippy, 15 test Rust e 5 JavaScript. La build release ha eseguito il ciclo a tempo su un ricevitore HTTP/SOAP simulato e ha restituito `"stopped"`. La prova di riproduzione su un ricevitore fisico resta aperta.

## Metadati DLNA e stop anticipato

Su Linux x86_64 sono passati formattazione, Clippy, 17 test Rust e 5 JavaScript. La build release ha inviato DIDL-Lite a un ricevitore simulato e ha restituito `"stopped"` prima della scadenza dopo SIGINT. La gestione del tasto Ctrl+C su Windows e la riproduzione su una TV fisica restano da verificare.

## API di integrazione e sessioni Google Cast

Su macOS arm64, la discovery combinata ha rilevato Google Cast e AirPlay sulla LAN. La sonda Cast ha raggiunto la Sony KD‑65XE8596. La prova di riproduzione ha restituito `SessionConflict` perché la TV riportava Spotify come app attiva. Il provider ha preservato la sessione esistente. La riproduzione DLNA su hardware resta da verificare su un ricevitore che annunci AVTransport.

## Pacchetto npm

Gli archivi locali di `@tabloza/unycast` hanno superato installazione, import ESM e CommonJS, discovery, arresto del monitor e un ciclo DLNA simulato su macOS arm64 e Linux arm64 con glibc e musl. Le dichiarazioni TypeScript sono state compilate in modalità NodeNext con entrambi i formati di modulo. Il pacchetto installato su macOS ha rilevato la BRAVIA e raggiunto il suo servizio Google Cast. Gli altri target e l’esecuzione in Electron restano da verificare. Il pacchetto resta da pubblicare sul registro npm.
